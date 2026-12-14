//! Agent layer: several agents on one worker pool, each with its own profile, handing work to
//! each other along a short chain, with a checker that never wrote the code it checks.
//!
//! - A **profile** is data, not a persona: role (one paragraph), brain (`api` or `vivy`), the
//!   tools it may call (enforced by the task contract) and its own memory area
//!   (`memory/agents/<id>.md`, one line per job; the last few go into its next prompt).
//! - An agent is not a process. Each step is an ordinary pool ticket, so an agent costs one
//!   ticket's state while it works and nothing while it waits; all agents share the pool's model
//!   endpoint, Audit Gate, leases and RAM governor.
//! - **Handoff** is git: when a maker finishes, its worktree is committed on its branch and the
//!   next agent's worktree starts from that branch, with the previous report in its prompt.
//! - A **checker** has no write tools. It works in a fresh worktree made from the maker's commit
//!   and its ticket passes only when the Audit Gate re-runs the job's check there. A failed check
//!   goes back to the maker `max_returns` times (default once) with the checker's findings, then
//!   the job stops for the owner. No other loop.
//! - The team is `config/agents.json` (missing or invalid: the seed, a coder and a checker).
//!   Jobs and steps are rows in `dsh_agent_job` / `dsh_agent_step`.
//!
//! `boardroom_workflow` plans a role chain on paper (simulated outcomes); this module runs one.

use crate::brain_router::{BrainPolicy, TaskBrain};
use crate::dsh_store::DshReportState;
use crate::dsh_worker_pool::DshAsyncWorkerPool;
use crate::task_contract::{AcceptanceCheck, TaskBudget, TaskContract, ValidatedContract};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Owner's team, relative to the workspace root.
pub const TEAM_REL_PATH: &str = "config/agents.json";
/// Lines of an agent's own notes that go into its next prompt.
pub const NOTES_IN_PROMPT: usize = 5;
/// Ticket scope of agent steps.
pub const AGENT_SCOPE: &str = "agent_team";
/// Tools that change files; a checker may have none of them.
const WRITE_TOOLS: [&str; 2] = ["write_worktree_file", "patch_worktree_file"];

pub fn is_write_tool(name: &str) -> bool {
    WRITE_TOOLS.contains(&name)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentProfile {
    pub id: String,
    /// What this agent does, in one paragraph. It goes into the agent's prompt.
    pub role: String,
    /// `api` or `vivy`.
    #[serde(default = "default_brain")]
    pub brain: String,
    /// Worker tools this agent may call.
    pub tools: Vec<String>,
    /// Agent that takes over when this one passes. `None`: the job ends here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// A checker reviews the last maker's commit and may send it back. It has no write tools.
    #[serde(default)]
    pub checker: bool,
    /// Tool rounds this agent gets per step. `None`: the contract maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
}

impl AgentProfile {
    pub fn steps(&self) -> u32 {
        self.max_steps.unwrap_or(crate::task_contract::MAX_CONTRACT_STEPS)
    }
}

fn default_brain() -> String {
    "api".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    /// The first agent takes every new job.
    pub agents: Vec<AgentProfile>,
    /// How often a checker may send work back before the job stops for the owner.
    #[serde(default = "default_returns")]
    pub max_returns: u32,
}

fn default_returns() -> u32 {
    1
}

fn tools(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

impl Team {
    /// A coder and a checker: the smallest team where the maker is not the checker.
    pub fn seed() -> Self {
        Team {
            agents: vec![
                AgentProfile {
                    id: "coder".into(),
                    role: "Bạn là agent làm việc (coder). Đọc file liên quan, sửa bằng công cụ, chạy lệnh kiểm \
                           cho tới khi qua. Báo cáo cuối ghi ngắn: đã đổi gì, ở file nào."
                        .into(),
                    brain: "api".into(),
                    tools: tools(&[
                        "list_workspace_files",
                        "read_workspace_file",
                        "search_workspace_text",
                        "write_worktree_file",
                        "patch_worktree_file",
                        "exec_worktree_cmd",
                        "report_worker_state",
                    ]),
                    next: Some("checker".into()),
                    checker: false,
                    max_steps: None,
                },
                AgentProfile {
                    id: "checker".into(),
                    role: "Bạn là checker: không sửa file, chỉ kết luận. Thay đổi cần xét có ở cuối lời nhắn này. \
                           Làm đúng hai việc: (1) chạy lệnh kiểm; (2) thử một trường hợp mà Việc đòi nhưng lệnh kiểm \
                           chưa thử, bằng một lệnh ngắn (lệnh shell không được có `$`, `[`, `]`, `*`: bị chặn; viết \
                           list() thay cho []). Rồi gọi report_worker_state: có lỗi thì state=failed và ghi lỗi ở \
                           summary, không thì state=ready."
                        .into(),
                    brain: "api".into(),
                    tools: tools(&[
                        "list_workspace_files",
                        "read_workspace_file",
                        "search_workspace_text",
                        "exec_worktree_cmd",
                        "report_worker_state",
                    ]),
                    next: None,
                    checker: true,
                    max_steps: Some(8),
                },
            ],
            max_returns: 1,
        }
    }

    pub fn agent(&self, id: &str) -> Option<&AgentProfile> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// Every problem at once, so an owner can fix a team file in one go.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let known = crate::task_contract::worker_tool_names();
        let mut issues = Vec::new();
        if self.agents.is_empty() {
            issues.push("no agents".to_string());
        }
        let mut ids = BTreeSet::new();
        for a in &self.agents {
            if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                issues.push(format!("agent id `{}`: use letters, digits, _ or -", a.id));
            }
            if !ids.insert(a.id.as_str()) {
                issues.push(format!("agent `{}` appears twice", a.id));
            }
            if a.role.trim().is_empty() {
                issues.push(format!("agent `{}` has no role", a.id));
            }
            if TaskBrain::parse(&a.brain).is_none() {
                issues.push(format!("agent `{}`: brain must be api or vivy", a.id));
            }
            if a.tools.is_empty() {
                issues.push(format!("agent `{}` has no tools", a.id));
            }
            for t in &a.tools {
                if !known.contains(t) {
                    issues.push(format!("agent `{}`: unknown tool `{t}`", a.id));
                }
            }
            if a.max_steps.is_some_and(|n| n == 0 || n > crate::task_contract::MAX_CONTRACT_STEPS) {
                issues.push(format!(
                    "agent `{}`: max_steps must be 1..={}",
                    a.id,
                    crate::task_contract::MAX_CONTRACT_STEPS
                ));
            }
            if a.checker && a.tools.iter().any(|t| is_write_tool(t)) {
                issues.push(format!("checker `{}` may not have write tools", a.id));
            }
            if let Some(n) = &a.next {
                if !self.agents.iter().any(|b| &b.id == n) {
                    issues.push(format!("agent `{}`: next `{n}` does not exist", a.id));
                }
            }
        }
        if let Some(first) = self.agents.first() {
            if first.checker {
                issues.push("the first agent cannot be a checker: there is nothing to check yet".into());
            }
            let mut seen = BTreeSet::new();
            let mut cur = Some(first);
            while let Some(a) = cur {
                if !seen.insert(a.id.as_str()) {
                    issues.push(format!("the chain loops at `{}`", a.id));
                    break;
                }
                cur = a.next.as_deref().and_then(|n| self.agent(n));
            }
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    /// The owner's team, or the seed when the file is missing or invalid (the reason is logged).
    pub fn load(workspace_root: &Path) -> Self {
        let path = workspace_root.join(TEAM_REL_PATH);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::seed();
        };
        match serde_json::from_str::<Self>(&raw)
            .map_err(|e| vec![e.to_string()])
            .and_then(|t| t.validate().map(|_| t))
        {
            Ok(t) => t,
            Err(issues) => {
                eprintln!("[agents] {} ignored, using the seed team: {}", path.display(), issues.join("; "));
                Self::seed()
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Memory area: one short line per job, newest last.

pub fn notes_path(workspace_root: &Path, agent_id: &str) -> PathBuf {
    workspace_root.join("memory/agents").join(format!("{agent_id}.md"))
}

pub fn recent_notes(workspace_root: &Path, agent_id: &str, n: usize) -> Vec<String> {
    let text = std::fs::read_to_string(notes_path(workspace_root, agent_id)).unwrap_or_default();
    let lines: Vec<String> = text.lines().filter(|l| l.starts_with("- ")).map(str::to_string).collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

fn add_note(workspace_root: &Path, agent_id: &str, line: &str) {
    use std::io::Write;
    let path = notes_path(workspace_root, agent_id);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let one_line: String = line.replace(['\n', '\r'], " ").chars().take(300).collect();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "- {one_line}");
    }
}

// ---------------------------------------------------------------------------------------------
// Jobs.

pub fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dsh_agent_job (
            job_id TEXT PRIMARY KEY, title TEXT NOT NULL, task TEXT NOT NULL,
            verify_cmd TEXT NOT NULL, status TEXT NOT NULL, returns INTEGER NOT NULL DEFAULT 0,
            agent_id TEXT NOT NULL, ticket_id TEXT NOT NULL, result_branch TEXT,
            created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dsh_agent_step (
            job_id TEXT NOT NULL, seq INTEGER NOT NULL, agent_id TEXT NOT NULL,
            ticket_id TEXT NOT NULL, outcome TEXT NOT NULL, summary TEXT NOT NULL,
            branch TEXT, at_ms INTEGER NOT NULL, PRIMARY KEY (job_id, seq));",
    )
    .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobEvent {
    pub job_id: String,
    pub agent_id: String,
    pub ticket_id: String,
    /// `handed_to:<agent>` | `returned_to:<agent>` | `passed` | `failed`
    pub what: String,
}

fn open_db(pool: &DshAsyncWorkerPool) -> Result<Connection, String> {
    let c = Connection::open(&pool.sqlite_path).map_err(|e| e.to_string())?;
    c.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
    ensure_tables(&c)?;
    Ok(c)
}

fn contract_for(agent: &AgentProfile, task: &str, verify_cmd: &str, policy: &BrainPolicy) -> Result<ValidatedContract, String> {
    TaskContract {
        objective: task.trim().chars().take(crate::task_contract::MAX_OBJECTIVE_CHARS).collect(),
        negative_scope: Vec::new(),
        allowed_tools: agent.tools.clone(),
        acceptance: vec![AcceptanceCheck {
            text: "The check command exits with code 0.".to_string(),
            verify_cmd: Some(verify_cmd.trim().to_string()),
        }],
        budget: TaskBudget {
            max_steps: agent.steps(),
            max_tokens: policy.token_cap_per_task,
        },
    }
    .validate_for_worker(policy)
    .map_err(|issues| issues.iter().map(|i| i.code()).collect::<Vec<_>>().join(","))
}

/// What an agent is told: its role, the job, the report it takes over, its own recent notes.
pub fn agent_prompt(
    workspace_root: &Path,
    agent: &AgentProfile,
    task: &str,
    verify_cmd: &str,
    handoff: Option<(&str, &str)>,
    change: Option<&str>,
) -> String {
    let mut p = format!(
        "{}\nBạn có tối đa {} lượt gọi công cụ.\n\nViệc: {}\nLệnh kiểm: `{}`",
        agent.role.trim(),
        agent.steps(),
        task.trim(),
        verify_cmd.trim()
    );
    if let Some((from, report)) = handoff {
        p.push_str(&format!(
            "\n\nAgent `{from}` đã làm trước bạn; phần việc đó đã có sẵn trong worktree của bạn (commit cuối). Báo cáo của `{from}`:\n{}",
            report.trim()
        ));
    }
    let notes = recent_notes(workspace_root, &agent.id, NOTES_IN_PROMPT);
    if !notes.is_empty() {
        p.push_str("\n\nGhi chú của bạn từ các việc trước (mới nhất cuối):\n");
        p.push_str(&notes.join("\n"));
    }
    if let Some(d) = change {
        p.push_str(&format!("\n\nThay đổi cần xét (commit cuối, `git diff`):\n```diff\n{}\n```", d.trim_end()));
    }
    p
}

/// Largest diff put in a checker's prompt.
const DIFF_IN_PROMPT: usize = 6_000;

/// The last commit on `branch`, without the private memory area, for a checker's prompt. A
/// checker's shell may not print history (the memory gate blocks `git diff <rev>`), so it gets
/// the change up front and spends its steps on checking.
fn last_change(workspace_root: &Path, branch: &str) -> Option<String> {
    let plain = !branch.starts_with('-')
        && !branch.contains("..")
        && branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'));
    if !plain {
        return None;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(workspace_root)
        .args(["diff", "--no-color", &format!("{branch}~1"), branch, "--", ".", ":(exclude)memory"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let d = String::from_utf8_lossy(&out.stdout);
    if d.trim().is_empty() {
        return Some("(commit trống: không có thay đổi)".into());
    }
    if d.len() <= DIFF_IN_PROMPT {
        return Some(d.into_owned());
    }
    let mut cut = DIFF_IN_PROMPT;
    while !d.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!("{}\n… (cắt bớt, diff dài {} byte; đọc file để xem phần còn lại)", &d[..cut], d.len()))
}

struct Step<'a> {
    agent_id: &'a str,
    title: &'a str,
    task: &'a str,
    verify_cmd: &'a str,
    handoff: Option<(&'a str, &'a str)>,
    base_branch: Option<&'a str>,
}

fn open_step(pool: &DshAsyncWorkerPool, team: &Team, s: Step<'_>) -> Result<String, String> {
    let agent = team.agent(s.agent_id).ok_or_else(|| format!("no agent `{}`", s.agent_id))?;
    let policy = BrainPolicy::load(&pool.workspace_root)?;
    let contract = contract_for(agent, s.task, s.verify_cmd, &policy)?;
    let brain = TaskBrain::parse(&agent.brain).unwrap_or(TaskBrain::Api);
    let change = if agent.checker { s.base_branch.and_then(|b| last_change(&pool.workspace_root, b)) } else { None };
    let prompt = agent_prompt(&pool.workspace_root, agent, s.task, s.verify_cmd, s.handoff, change.as_deref());
    let t = pool.enqueue_ticket_on_branch(
        &format!("{} [{}]", s.title, agent.id),
        &prompt,
        AGENT_SCOPE,
        &format!("agent:{}", agent.id),
        brain,
        Some(contract),
        s.base_branch,
    )?;
    Ok(t.id)
}

/// Start a job with the team's first agent. Returns the job id.
pub fn start_job(pool: &DshAsyncWorkerPool, title: &str, task: &str, verify_cmd: &str) -> Result<String, String> {
    if title.trim().is_empty() || task.trim().is_empty() || verify_cmd.trim().is_empty() {
        return Err("title, task and verify_cmd are required".into());
    }
    let team = Team::load(&pool.workspace_root);
    let first = team.agents[0].id.clone();
    let conn = open_db(pool)?;
    let ticket = open_step(
        pool,
        &team,
        Step { agent_id: &first, title, task, verify_cmd, handoff: None, base_branch: None },
    )?;
    let job_id = format!("job_{ticket}");
    let now = crate::dsh_store::now_epoch_ms();
    conn.execute(
        "INSERT INTO dsh_agent_job (job_id, title, task, verify_cmd, status, agent_id, ticket_id, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7, ?7)",
        params![job_id, title, task, verify_cmd, first, ticket, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(job_id)
}

/// Start a job at `agent_id` on an existing branch, as if the agent before it had handed that
/// branch over with `report`. A checker started this way can send the work back to that agent.
pub fn start_job_at(
    pool: &DshAsyncWorkerPool,
    title: &str,
    task: &str,
    verify_cmd: &str,
    agent_id: &str,
    base_branch: &str,
    report: &str,
) -> Result<String, String> {
    if title.trim().is_empty() || task.trim().is_empty() || verify_cmd.trim().is_empty() {
        return Err("title, task and verify_cmd are required".into());
    }
    let team = Team::load(&pool.workspace_root);
    let agent = team.agent(agent_id).ok_or_else(|| format!("no agent `{agent_id}`"))?;
    let before: Option<String> = team
        .agents
        .iter()
        .find(|a| a.next.as_deref() == Some(agent_id))
        .map(|a| a.id.clone())
        .or_else(|| (team.agents[0].id != agent_id).then(|| team.agents[0].id.clone()));
    if agent.checker && before.is_none() {
        return Err(format!("checker `{agent_id}` needs an agent before it to send work back to"));
    }
    let conn = open_db(pool)?;
    let report = report.trim();
    let ticket = open_step(
        pool,
        &team,
        Step {
            agent_id,
            title,
            task,
            verify_cmd,
            handoff: before.as_deref().map(|b| (b, report)),
            base_branch: Some(base_branch),
        },
    )?;
    let job_id = format!("job_{ticket}");
    let now = crate::dsh_store::now_epoch_ms();
    conn.execute(
        "INSERT INTO dsh_agent_job (job_id, title, task, verify_cmd, status, agent_id, ticket_id, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7, ?7)",
        params![job_id, title, task, verify_cmd, agent_id, ticket, now],
    )
    .map_err(|e| e.to_string())?;
    if let Some(b) = before {
        // Step 0: the branch came from outside the pool; it stands for `b`'s hand-over.
        conn.execute(
            "INSERT INTO dsh_agent_step (job_id, seq, agent_id, ticket_id, outcome, summary, branch, at_ms)
             VALUES (?1, 0, ?2, '', 'external', ?3, ?4, ?5)",
            params![job_id, b, report, base_branch, now],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(job_id)
}

/// Commit everything in a worktree on its branch (an empty commit is fine). Returns the branch.
fn commit_worktree(wt: &Path, message: &str) -> Result<String, String> {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(wt)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())
    };
    git(&["add", "-A"])?;
    let out = git(&[
        "-c",
        "user.name=ChimSe agents",
        "-c",
        "user.email=agents@chimse.invalid",
        "commit",
        "-q",
        "--allow-empty",
        "--no-verify",
        "-m",
        message,
    ])?;
    if !out.status.success() {
        return Err(format!("commit in {}: {}", wt.display(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    let b = git(&["rev-parse", "--abbrev-ref", "HEAD"])?;
    let branch = String::from_utf8_lossy(&b.stdout).trim().to_string();
    if !b.status.success() || branch.is_empty() || branch == "HEAD" {
        return Err(format!("{} is not on a branch", wt.display()));
    }
    Ok(branch)
}

/// Who takes the job next, with which report, from which branch.
struct NextStep {
    agent: String,
    report: String,
    base: Option<String>,
    returns: u32,
}

struct JobRow {
    job_id: String,
    title: String,
    task: String,
    verify_cmd: String,
    returns: u32,
    agent_id: String,
    ticket_id: String,
}

/// Move every running job whose current ticket has ended. Called on each daemon tick.
pub fn advance_jobs(pool: &DshAsyncWorkerPool) -> Result<Vec<JobEvent>, String> {
    let conn = open_db(pool)?;
    let jobs: Vec<JobRow> = {
        let mut st = conn
            .prepare("SELECT job_id, title, task, verify_cmd, returns, agent_id, ticket_id FROM dsh_agent_job WHERE status = 'running'")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                Ok(JobRow {
                    job_id: r.get(0)?,
                    title: r.get(1)?,
                    task: r.get(2)?,
                    verify_cmd: r.get(3)?,
                    returns: r.get(4)?,
                    agent_id: r.get(5)?,
                    ticket_id: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let team = Team::load(&pool.workspace_root);
    let mut events = Vec::new();
    for job in jobs {
        let Some(mut t) = pool.inspect_ticket(&job.ticket_id)? else { continue };
        let agent = team.agent(&job.agent_id).cloned();
        let is_checker = agent.as_ref().is_some_and(|a| a.checker);
        let idle_open = t.ended.is_none() && !t.has_pending_or_running_assignment();
        let last_state = t.assignments.last().and_then(|a| a.report.as_ref()).map(|r| r.state);
        // A `failed` report leaves a ticket open for the owner; in a job the next move is ours.
        let reported_failed = idle_open && last_state == Some(DshReportState::Failed);
        // A checker that asks instead of judging has given no verdict.
        let checker_asked =
            idle_open && is_checker && matches!(last_state, Some(DshReportState::Blocked | DshReportState::Waiting));
        if reported_failed || checker_asked {
            t = pool.stop_ticket(&t.id, &format!("agent `{}` ended without passing", job.agent_id))?.0;
        }
        let Some(end) = t.ended.as_ref() else { continue };
        let summary = t
            .assignments
            .iter()
            .rev()
            .find_map(|a| a.report.as_ref().map(|r| r.summary.clone()))
            .unwrap_or_default();
        let passed = end.outcome == "completed";
        let now = crate::dsh_store::now_epoch_ms();
        // No verdict (out of steps, or a question): sending the work back would act on nothing.
        let no_verdict = is_checker && (checker_asked || end.outcome == "dropped");

        // A maker that passed hands over a commit; a checker's tree already is the maker's commit.
        let branch = match (t.worktree_dir.as_deref(), passed && !is_checker) {
            (Some(w), true) => Some(commit_worktree(Path::new(w), &format!("agent {}: {}", job.agent_id, job.title))?),
            _ => None,
        };
        let seq: i64 = conn
            .query_row("SELECT COUNT(*) FROM dsh_agent_step WHERE job_id = ?1", [&job.job_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR IGNORE INTO dsh_agent_step (job_id, seq, agent_id, ticket_id, outcome, summary, branch, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![job.job_id, seq, job.agent_id, job.ticket_id, end.outcome, summary, branch, now],
        )
        .map_err(|e| e.to_string())?;
        let short: String = summary.chars().take(160).collect();
        add_note(
            &pool.workspace_root,
            &job.agent_id,
            &format!("{} · {} · {}", job.title, if passed { "đạt" } else { "không đạt" }, short),
        );

        // The last commit a maker handed over in this job: what a checker checks and what a pass delivers.
        let last_maker: Option<(String, String)> = conn
            .query_row(
                "SELECT agent_id, branch FROM dsh_agent_step WHERE job_id = ?1 AND branch IS NOT NULL ORDER BY seq DESC LIMIT 1",
                [&job.job_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let next_agent = agent.as_ref().and_then(|a| a.next.clone());
        let plan: (String, Option<NextStep>) = match (passed, is_checker, next_agent) {
            (true, _, Some(n)) => {
                let base = branch.clone().or_else(|| last_maker.as_ref().map(|m| m.1.clone()));
                let next = NextStep { agent: n.clone(), report: summary.clone(), base, returns: job.returns };
                (format!("handed_to:{n}"), Some(next))
            }
            (true, _, None) => ("passed".into(), None),
            (false, true, _) if no_verdict => (format!("no_verdict:{}", job.agent_id), None),
            (false, true, _) if job.returns < team.max_returns && last_maker.is_some() => {
                let (maker, br) = last_maker.clone().unwrap_or_default();
                let findings = format!("Chưa đạt, sửa lại theo nhận xét này:\n{summary}");
                let next = NextStep { agent: maker.clone(), report: findings, base: Some(br), returns: job.returns + 1 };
                (format!("returned_to:{maker}"), Some(next))
            }
            _ => ("failed".into(), None),
        };
        let (what, next) = plan;
        match next {
            Some(NextStep { agent: next_id, report, base, returns }) => {
                let ticket = open_step(
                    pool,
                    &team,
                    Step {
                        agent_id: &next_id,
                        title: &job.title,
                        task: &job.task,
                        verify_cmd: &job.verify_cmd,
                        handoff: Some((&job.agent_id, &report)),
                        base_branch: base.as_deref(),
                    },
                )?;
                conn.execute(
                    "UPDATE dsh_agent_job SET agent_id = ?2, ticket_id = ?3, returns = ?4, updated_ms = ?5 WHERE job_id = ?1",
                    params![job.job_id, next_id, ticket, returns, now],
                )
                .map_err(|e| e.to_string())?;
            }
            None => {
                let status = if what == "passed" { "passed" } else { "failed" };
                let result = if status == "passed" { last_maker.map(|m| m.1) } else { None };
                conn.execute(
                    "UPDATE dsh_agent_job SET status = ?2, result_branch = ?3, updated_ms = ?4 WHERE job_id = ?1",
                    params![job.job_id, status, result, now],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        events.push(JobEvent { job_id: job.job_id, agent_id: job.agent_id, ticket_id: job.ticket_id, what });
    }
    Ok(events)
}

/// Where one job stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobView {
    pub status: String,
    pub agent_id: String,
    pub ticket_id: String,
    pub returns: u32,
    pub result_branch: Option<String>,
}

pub fn job(pool: &DshAsyncWorkerPool, job_id: &str) -> Result<Option<JobView>, String> {
    open_db(pool)?
        .query_row(
            "SELECT status, agent_id, ticket_id, returns, result_branch FROM dsh_agent_job WHERE job_id = ?1",
            [job_id],
            |r| {
                Ok(JobView {
                    status: r.get(0)?,
                    agent_id: r.get(1)?,
                    ticket_id: r.get(2)?,
                    returns: r.get(3)?,
                    result_branch: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
}

/// Team, recent jobs and their steps, for `GET /api/v1/dsh/agents`.
pub fn render_json(pool: &DshAsyncWorkerPool) -> String {
    let team = Team::load(&pool.workspace_root);
    let jobs = open_db(pool).and_then(|c| list_jobs(&c)).unwrap_or_default();
    serde_json::json!({"status": "ok", "team": team, "jobs": jobs}).to_string()
}

fn list_jobs(c: &Connection) -> Result<Vec<serde_json::Value>, String> {
    let mut st = c
        .prepare("SELECT job_id, title, status, agent_id, returns, result_branch FROM dsh_agent_job ORDER BY created_ms DESC LIMIT 20")
        .map_err(|e| e.to_string())?;
    let mut jobs: Vec<serde_json::Value> = st
        .query_map([], |r| {
            Ok(serde_json::json!({
                "job_id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?,
                "status": r.get::<_, String>(2)?, "agent": r.get::<_, String>(3)?,
                "returns": r.get::<_, i64>(4)?, "result_branch": r.get::<_, Option<String>>(5)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    let mut st = c
        .prepare("SELECT agent_id, outcome, summary FROM dsh_agent_step WHERE job_id = ?1 ORDER BY seq")
        .map_err(|e| e.to_string())?;
    for j in &mut jobs {
        let id = j["job_id"].as_str().unwrap_or_default().to_string();
        let steps: Vec<serde_json::Value> = st
            .query_map([&id], |r| {
                Ok(serde_json::json!({"agent": r.get::<_, String>(0)?, "outcome": r.get::<_, String>(1)?,
                    "summary": r.get::<_, String>(2)?.chars().take(300).collect::<String>()}))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        j["steps"] = serde_json::Value::Array(steps);
    }
    Ok(jobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_team_is_valid() {
        assert_eq!(Team::seed().validate(), Ok(()));
    }

    #[test]
    fn a_checker_with_write_tools_an_unknown_tool_a_loop_and_a_dangling_next_are_refused() {
        let mut t = Team::seed();
        t.agents[1].tools.push("write_worktree_file".into());
        t.agents[1].next = Some("coder".into());
        t.agents[0].tools.push("teleport".into());
        let issues = t.validate().unwrap_err().join("\n");
        assert!(issues.contains("may not have write tools"), "{issues}");
        assert!(issues.contains("unknown tool `teleport`"), "{issues}");
        assert!(issues.contains("loops"), "{issues}");
        let mut t = Team::seed();
        t.agents[0].next = Some("nobody".into());
        assert!(t.validate().unwrap_err()[0].contains("does not exist"));
    }

    #[test]
    fn an_invalid_owner_file_falls_back_to_the_seed() {
        let ws = std::env::temp_dir().join(format!("agents_load_{}", std::process::id()));
        std::fs::create_dir_all(ws.join("config")).unwrap();
        std::fs::write(ws.join(TEAM_REL_PATH), r#"{"agents":[{"id":"x","role":"r","tools":[],"checker":true}]}"#).unwrap();
        assert_eq!(Team::load(&ws), Team::seed());
        let _ = std::fs::remove_dir_all(ws);
    }

    #[test]
    fn the_prompt_carries_role_handoff_and_only_the_agents_own_recent_notes() {
        let ws = std::env::temp_dir().join(format!("agents_notes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        for i in 0..7 {
            add_note(&ws, "coder", &format!("việc {i}\nhai dòng"));
        }
        add_note(&ws, "checker", "của checker");
        let team = Team::seed();
        let p = agent_prompt(&ws, &team.agents[0], "Sửa hàm mean", "python3 t.py", Some(("lead", "kế hoạch")), Some("+x"));
        assert!(p.starts_with("Bạn là agent làm việc"));
        assert!(p.contains("Báo cáo của `lead`:\nkế hoạch"));
        assert!(p.contains("- việc 6 hai dòng") && p.contains("- việc 2") && !p.contains("- việc 1"));
        assert!(!p.contains("của checker"), "an agent reads only its own memory area");
        assert!(p.ends_with("```diff\n+x\n```"), "the change under review comes last");
        let _ = std::fs::remove_dir_all(ws);
    }
}
