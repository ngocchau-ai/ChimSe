//! Idle autonomy (audit A6, decision D1 as changed by the owner on 2026-12-07: idle work may run
//! on the API brain).
//!
//! When no API ticket is active, the body climbs the ladder of `docs/00_CURRENT_ARCHITECTURE.md`
//! §4.2 and does the lowest tier that has something to work on:
//!
//! - **Tier 2, review.** The latest finished ticket that nobody reviewed yet: its measured
//!   trajectory (rounds, tokens, failed and slow tool calls, dead ends) goes into a ticket that
//!   writes `proposals/review_<ticket>.md` with one concrete change and how to measure it.
//! - **Tier 3, A/B experiment.** Needs the owner's measuring command
//!   (`idle_autonomy.experiment_gate_cmd`). A reviewed proposal is tried in an isolated worktree;
//!   when the ticket ends, the body runs the measuring command on the base commit and on the
//!   experiment branch and stores both results (`dsh_idle_ab`, `proposals/ab_result.md`).
//! - **Tier 4, dreaming.** Mechanical, no model call: verified trajectories are distilled into
//!   playbooks (`dsh_distiller`).
//! - **Tier 5, draft.** Nothing else to do: write a proposal file for the owner.
//!
//! Every model tier is a real ticket judged by its mechanical check. Nothing is merged; the owner
//! reads the worktree branches. Limits: the owner switch, a minimum interval between two idle
//! tickets, a maximum per UTC day, and the per-task token cap on each ticket.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// Owner switch and pacing for idle autonomy (part of the brain policy).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleAutonomyPolicy {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Minutes between two idle tickets.
    #[serde(default = "default_interval_min")]
    pub min_interval_min: u32,
    /// Idle tickets per UTC day.
    #[serde(default = "default_max_per_day")]
    pub max_per_day: u32,
    /// Command that measures the workspace for tier 3 (for example `cargo test --lib`). Unset:
    /// tier 3 is skipped, since an experiment without a measure proves nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment_gate_cmd: Option<String>,
}

fn default_enabled() -> bool {
    true
}
fn default_interval_min() -> u32 {
    60
}
fn default_max_per_day() -> u32 {
    4
}

impl Default for IdleAutonomyPolicy {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            min_interval_min: default_interval_min(),
            max_per_day: default_max_per_day(),
            experiment_gate_cmd: None,
        }
    }
}

/// Scope tag of idle tickets. Idle tickets are never reviewed themselves.
pub const IDLE_SCOPE: &str = "idle_autonomy";

/// Trajectories older than this are not reviewed.
pub const REVIEW_WINDOW_MS: i64 = 7 * 86_400_000;

/// Longest proposal text carried into a tier-3 prompt.
const MAX_REVIEW_CHARS: usize = 1_200;

/// One idle ticket to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleMission {
    pub tier: u8,
    pub title: String,
    pub prompt: String,
    pub verify_cmd: String,
    /// Ticket the mission works from (tier 2: the reviewed ticket; tier 3: the review ticket).
    pub source_ticket: Option<String>,
}

/// Why no idle ticket is opened now (for logs and tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleSkip {
    Disabled,
    QueueBusy,
    TooSoon,
    DailyLimit,
}

/// Measured numbers of one ticket's trajectory, as the tier-2 review receives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrajectoryMetrics {
    pub rounds: usize,
    pub tokens: u64,
    pub tool_calls: usize,
    pub failed_calls: usize,
    pub tool_ms: u64,
    /// Up to three slowest tool calls: `(tool, ms)`.
    pub slowest: Vec<(String, u64)>,
    /// Tools that failed twice or more: `(tool, failures)`.
    pub repeated_failures: Vec<(String, usize)>,
    /// Up to three dead ends the loop recorded, cut to 120 characters.
    pub deadends: Vec<String>,
}

impl TrajectoryMetrics {
    pub fn from_trajectory(t: &crate::dsh_distiller::RecordedTicketTrajectory) -> Self {
        let mut slowest: Vec<(String, u64)> =
            t.tool_traces.iter().map(|s| (s.tool_name.clone(), s.elapsed_ms)).collect();
        slowest.sort_by_key(|x| std::cmp::Reverse(x.1));
        slowest.truncate(3);
        let mut fails: Vec<(String, usize)> = Vec::new();
        for s in t.tool_traces.iter().filter(|s| !s.ok) {
            match fails.iter_mut().find(|(n, _)| *n == s.tool_name) {
                Some(e) => e.1 += 1,
                None => fails.push((s.tool_name.clone(), 1)),
            }
        }
        fails.retain(|(_, n)| *n >= 2);
        fails.sort_by_key(|x| std::cmp::Reverse(x.1));
        Self {
            rounds: t.rounds_executed,
            tokens: t.total_tokens,
            tool_calls: t.tool_traces.len(),
            failed_calls: t.tool_traces.iter().filter(|s| !s.ok).count(),
            tool_ms: t.tool_traces.iter().map(|s| s.elapsed_ms).sum(),
            slowest,
            repeated_failures: fails,
            deadends: t
                .deadend_traps
                .iter()
                .take(3)
                .map(|d| d.chars().take(120).collect())
                .collect(),
        }
    }

    fn render(&self) -> String {
        let pairs = |v: &[(String, u64)]| {
            v.iter().map(|(n, ms)| format!("{n} {ms} ms")).collect::<Vec<_>>().join(", ")
        };
        let mut out = format!(
            "- vong: {}, token: {}, lenh cong cu: {} (hong {}), tong thoi gian cong cu: {} ms\n",
            self.rounds, self.tokens, self.tool_calls, self.failed_calls, self.tool_ms
        );
        if !self.slowest.is_empty() {
            out.push_str(&format!("- cham nhat: {}\n", pairs(&self.slowest)));
        }
        if !self.repeated_failures.is_empty() {
            let r: Vec<String> =
                self.repeated_failures.iter().map(|(n, c)| format!("{n} hong {c} lan")).collect();
            out.push_str(&format!("- loi lap: {}\n", r.join(", ")));
        }
        for d in &self.deadends {
            out.push_str(&format!("- nhanh cut: {d}\n"));
        }
        out
    }
}

/// A finished ticket waiting for its tier-2 review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSource {
    pub ticket_id: String,
    pub title: String,
    pub metrics: TrajectoryMetrics,
}

/// A passed review waiting for its tier-3 experiment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentSource {
    pub review_ticket_id: String,
    pub review_text: String,
}

/// What the ladder sees when it decides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdleState {
    /// API tickets with a pending or running assignment.
    pub busy_api_tickets: usize,
    pub runs_today: u32,
    pub last_run_ms: Option<i64>,
    pub review: Option<ReviewSource>,
    pub experiment: Option<ExperimentSource>,
}

/// File a tier-2 review writes, relative to its worktree.
pub fn review_file(source_ticket: &str) -> String {
    format!("proposals/review_{}.md", file_slug(source_ticket))
}

fn file_slug(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(48)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Mechanical check that `file` exists and has at least one `## ` section line.
pub fn sections_check_cmd(file: &str) -> String {
    if cfg!(windows) {
        format!("findstr /b /c:\"## \" {}", file.replace('/', "\\"))
    } else {
        format!("grep -q '^## ' {file}")
    }
}

/// Count of `## ` section lines in `text`.
pub fn section_count(text: &str) -> usize {
    text.lines().filter(|l| l.starts_with("## ")).count()
}

/// Pure decision: the lowest tier with work wins (2, then 3, then 5). Tier 4 runs outside this
/// function because it needs no model call.
pub fn decide(
    policy: &IdleAutonomyPolicy,
    state: &IdleState,
    now_ms: i64,
) -> Result<IdleMission, IdleSkip> {
    if !policy.enabled {
        return Err(IdleSkip::Disabled);
    }
    if state.busy_api_tickets > 0 {
        return Err(IdleSkip::QueueBusy);
    }
    if state.runs_today >= policy.max_per_day {
        return Err(IdleSkip::DailyLimit);
    }
    let interval_ms = i64::from(policy.min_interval_min.max(1)) * 60_000;
    if state.last_run_ms.is_some_and(|last| now_ms - last < interval_ms) {
        return Err(IdleSkip::TooSoon);
    }

    if let Some(src) = &state.review {
        let file = review_file(&src.ticket_id);
        let title: String = src.title.chars().take(60).collect();
        return Ok(IdleMission {
            tier: 2,
            title: format!("Tu tri (nac 2): ra soat \"{title}\""),
            prompt: format!(
                "Viec tu tri nac 2: ra soat viec vua lam \"{title}\". So do co hoc cua lan chay do:\n{}\
                 Doc ma nguon trong worktree neu can. Viet file `{file}` gom dung 3 muc, moi muc bat dau \
                 bang dong `## `: (1) dieu lam cham hoac ton buoc, dua tren so do tren; (2) loi lap lai va \
                 nguyen nhan; (3) mot thay doi cu the, nho, kem cach do bang mot lenh. Khong sua file nao khac.",
                src.metrics.render()
            ),
            verify_cmd: sections_check_cmd(&file),
            source_ticket: Some(src.ticket_id.clone()),
        });
    }

    if let (Some(src), Some(gate)) = (&state.experiment, policy.experiment_gate_cmd.as_deref()) {
        let review: String = src.review_text.chars().take(MAX_REVIEW_CHARS).collect();
        return Ok(IdleMission {
            tier: 3,
            title: "Tu tri (nac 3): thu nghiem A/B tu ban ra soat".to_string(),
            prompt: format!(
                "Viec tu tri nac 3: thu nghiem A/B. Worktree nay la nhanh rieng, khong merge. Lam thay doi nho \
                 nhat cho muc 3 cua ban ra soat duoi day. Neu muc 3 khong ap dung duoc cho ma nguon nay, viet ly \
                 do vao `proposals/ab_skip.md` va khong sua gi khac. Lenh do la `{gate}`: chay no truoc khi bao xong. \
                 Sau khi ban xong, than the tu chay lenh do tren ban goc va tren nhanh nay de so sanh.\n\
                 --- ban ra soat ---\n{review}"
            ),
            verify_cmd: gate.to_string(),
            source_ticket: Some(src.review_ticket_id.clone()),
        });
    }

    let n = state.runs_today + 1;
    let file = format!("proposals/idle_{}_{n}.md", utc_day(now_ms));
    Ok(IdleMission {
        tier: 5,
        title: format!("Tu tri (nac 5): de xuat viec tiep theo #{n}"),
        prompt: format!(
            "Viec tu tri khi hang doi trong (nac 5, soan de xuat). Doc README va tai lieu trong worktree \
             neu co (vi du docs/00_CURRENT_ARCHITECTURE.md); neu khong co thi doc thang ma nguon. \
             Viet file `{file}` gom dung 3 muc, moi muc bat dau bang dong `## ` va neu: viec nen lam, \
             vi sao, cach kiem chung co hoc. Khong sua file nao khac, khong chay lenh build."
        ),
        verify_cmd: sections_check_cmd(&file),
        source_ticket: None,
    })
}

/// `YYYYMMDD` of a unix-ms time, in UTC.
pub fn utc_day(now_ms: i64) -> String {
    let days = now_ms.div_euclid(86_400_000);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

fn ensure_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dsh_idle_autonomy_run (ticket_id TEXT PRIMARY KEY, day TEXT NOT NULL, at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dsh_idle_ab (exp_ticket TEXT PRIMARY KEY, base_rev TEXT NOT NULL, base_exit INTEGER NOT NULL,
             base_ms INTEGER NOT NULL, exp_exit INTEGER NOT NULL, exp_ms INTEGER NOT NULL, diff_stat TEXT NOT NULL, at_ms INTEGER NOT NULL);",
    )
    .map_err(|e| e.to_string())?;
    // Columns added with the ladder; older logs only held tier-5 runs.
    for col in ["tier INTEGER NOT NULL DEFAULT 5", "source_ticket TEXT"] {
        let _ = conn.execute(&format!("ALTER TABLE dsh_idle_autonomy_run ADD COLUMN {col}"), []);
    }
    Ok(())
}

/// `(runs on the UTC day of now_ms, last run time)` from the idle run log.
pub fn run_stats(conn: &Connection, now_ms: i64) -> Result<(u32, Option<i64>), String> {
    ensure_table(conn)?;
    let today: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM dsh_idle_autonomy_run WHERE day = ?1",
            params![utc_day(now_ms)],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let last: Option<i64> = conn
        .query_row("SELECT MAX(at_ms) FROM dsh_idle_autonomy_run", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok((today, last))
}

/// Log an idle ticket that was opened.
pub fn record_run(
    conn: &Connection,
    ticket_id: &str,
    tier: u8,
    source_ticket: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    ensure_table(conn)?;
    conn.execute(
        "INSERT OR IGNORE INTO dsh_idle_autonomy_run (ticket_id, day, at_ms, tier, source_ticket) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ticket_id, utc_day(now_ms), now_ms, i64::from(tier), source_ticket],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Latest trajectory of a non-idle ticket, newer than [`REVIEW_WINDOW_MS`], with no review yet.
pub fn review_candidate(conn: &Connection, now_ms: i64) -> Result<Option<ReviewSource>, String> {
    ensure_table(conn)?;
    let has_traces: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'dsh_trajectory_trace'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())?
        > 0;
    if !has_traces {
        return Ok(None);
    }
    let row: Option<String> = match conn.query_row(
        "SELECT value_json FROM dsh_trajectory_trace
         WHERE scope <> ?1 AND created_ms >= ?2
           AND ticket_id NOT IN (SELECT source_ticket FROM dsh_idle_autonomy_run WHERE tier = 2 AND source_ticket IS NOT NULL)
         ORDER BY created_ms DESC LIMIT 1",
        params![IDLE_SCOPE, now_ms - REVIEW_WINDOW_MS],
        |r| r.get(0),
    ) {
        Ok(v) => Some(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e.to_string()),
    };
    let Some(json) = row else { return Ok(None) };
    let traj: crate::dsh_distiller::RecordedTicketTrajectory =
        serde_json::from_str(&json).map_err(|e| format!("bad trajectory json: {e}"))?;
    Ok(Some(ReviewSource {
        ticket_id: traj.ticket_id.clone(),
        title: traj.title.clone(),
        metrics: TrajectoryMetrics::from_trajectory(&traj),
    }))
}

/// Tier-2 runs with no tier-3 experiment yet, newest first: `(review ticket, reviewed ticket)`.
pub fn reviews_without_experiment(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    ensure_table(conn)?;
    let mut st = conn
        .prepare(
            "SELECT ticket_id, source_ticket FROM dsh_idle_autonomy_run
             WHERE tier = 2 AND source_ticket IS NOT NULL
               AND ticket_id NOT IN (SELECT source_ticket FROM dsh_idle_autonomy_run WHERE tier = 3 AND source_ticket IS NOT NULL)
             ORDER BY at_ms DESC LIMIT 8",
        )
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// Tier-3 tickets with no A/B record yet.
pub fn experiments_without_ab(conn: &Connection) -> Result<Vec<String>, String> {
    ensure_table(conn)?;
    let mut st = conn
        .prepare(
            "SELECT ticket_id FROM dsh_idle_autonomy_run
             WHERE tier = 3 AND ticket_id NOT IN (SELECT exp_ticket FROM dsh_idle_ab)
             ORDER BY at_ms ASC LIMIT 4",
        )
        .map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// One side of an A/B measure: exit code (-1 on timeout or spawn failure) and the fastest run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GateRun {
    pub exit: i32,
    pub ms: u64,
}

/// Measured A/B of one experiment, stored in `dsh_idle_ab`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AbRecord {
    pub exp_ticket: String,
    pub base_rev: String,
    pub base: GateRun,
    pub exp: GateRun,
    pub diff_stat: String,
}

impl AbRecord {
    pub fn markdown(&self, gate: &str) -> String {
        let verdict = |g: &GateRun| if g.exit == 0 { "dat" } else { "khong dat" };
        format!(
            "## Ket qua A/B (than the tu do)\n\n- lenh do: `{gate}`\n- ban goc {}: {} (ma thoat {}), {} ms\n- nhanh thu nghiem: {} (ma thoat {}), {} ms\n- thay doi: {}\n\nKhong merge. Chu so huu quyet dinh.\n",
            short_rev(&self.base_rev),
            verdict(&self.base),
            self.base.exit,
            self.base.ms,
            verdict(&self.exp),
            self.exp.exit,
            self.exp.ms,
            if self.diff_stat.is_empty() { "khong co" } else { &self.diff_stat },
        )
    }
}

fn short_rev(rev: &str) -> &str {
    rev.get(..rev.len().min(10)).unwrap_or(rev)
}

pub fn save_ab(conn: &Connection, ab: &AbRecord, now_ms: i64) -> Result<(), String> {
    ensure_table(conn)?;
    conn.execute(
        "INSERT OR REPLACE INTO dsh_idle_ab (exp_ticket, base_rev, base_exit, base_ms, exp_exit, exp_ms, diff_stat, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            ab.exp_ticket,
            ab.base_rev,
            ab.base.exit,
            ab.base.ms as i64,
            ab.exp.exit,
            ab.exp.ms as i64,
            ab.diff_stat,
            now_ms
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn shell(cmd: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cmd);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    }
}

/// Run `cmd` in `dir`, killed after `timeout`. Returns exit code (-1 on timeout) and wall time.
pub fn run_timed(dir: &Path, cmd: &str, timeout: Duration) -> GateRun {
    let t0 = Instant::now();
    let child = shell(cmd)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .spawn();
    let Ok(mut child) = child else {
        return GateRun { exit: -1, ms: 0 };
    };
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                return GateRun { exit: st.code().unwrap_or(-1), ms: t0.elapsed().as_millis() as u64 };
            }
            Ok(None) if t0.elapsed() < timeout => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return GateRun { exit: -1, ms: t0.elapsed().as_millis() as u64 };
            }
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether the owner's work from a ticket's worktree is in the workspace now: every file the
/// worker changed or added (proposal notes aside) reads the same in the workspace, and every file
/// it deleted is gone there too. Workers leave their changes uncommitted, so content is compared,
/// not history. Tier 3 waits for this: until the owner takes the work, an experiment branched
/// from the workspace would only redo it. A worktree that is gone counts as not landed.
pub fn owner_work_landed(ws: &Path, owner_wt: &Path) -> bool {
    if !owner_wt.is_dir() {
        return false;
    }
    let (Ok(changed), Ok(added)) = (
        git(owner_wt, &["diff", "--name-only", "HEAD"]),
        git(owner_wt, &["ls-files", "--others", "--exclude-standard"]),
    ) else {
        return false;
    };
    changed
        .lines()
        .chain(added.lines())
        .map(str::trim)
        .filter(|f| !f.is_empty() && !f.starts_with("proposals/"))
        .all(|f| std::fs::read(owner_wt.join(f)).ok() == std::fs::read(ws.join(f)).ok())
}

/// Measure one experiment: the gate runs twice on each side (base commit in a fresh detached
/// worktree, then the experiment worktree), alternating, and the faster run of each side counts,
/// so a warm build cache does not favour one side. A side passes only if both its runs pass.
pub fn measure_ab(
    workspace_root: &Path,
    worktrees_root: &Path,
    exp_ticket: &str,
    exp_wt: &Path,
    gate: &str,
    timeout: Duration,
) -> Result<AbRecord, String> {
    let ws_head = git(workspace_root, &["rev-parse", "HEAD"])?;
    let base_rev = git(exp_wt, &["merge-base", "HEAD", &ws_head])?;
    let base_wt: PathBuf = worktrees_root.join(format!("ab_base_{}", file_slug(exp_ticket)));
    let base_wt_s = base_wt.to_string_lossy().to_string();
    if base_wt.exists() {
        let _ = git(workspace_root, &["worktree", "remove", "--force", &base_wt_s]);
    }
    git(workspace_root, &["worktree", "add", "--detach", &base_wt_s, &base_rev])?;
    let mut base = Vec::new();
    let mut exp = Vec::new();
    for _ in 0..2 {
        base.push(run_timed(&base_wt, gate, timeout));
        exp.push(run_timed(exp_wt, gate, timeout));
    }
    let _ = git(workspace_root, &["worktree", "remove", "--force", &base_wt_s]);
    let fold = |v: &[GateRun]| GateRun {
        exit: v.iter().map(|g| g.exit).find(|e| *e != 0).unwrap_or(0),
        ms: v.iter().map(|g| g.ms).min().unwrap_or(0),
    };
    // Untracked new files count as changes too.
    let _ = git(exp_wt, &["add", "-A", "-N"]);
    let diff_stat = git(exp_wt, &["diff", "--shortstat", &base_rev]).unwrap_or_default();
    Ok(AbRecord {
        exp_ticket: exp_ticket.to_string(),
        base_rev,
        base: fold(&base),
        exp: fold(&exp),
        diff_stat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_loop::AgentToolStepTrace;
    use crate::dsh_distiller::RecordedTicketTrajectory;

    const DAY: i64 = 86_400_000;
    // 2026-12-07 10:00 UTC
    const NOW: i64 = 1_796_637_600_000;

    fn state(runs_today: u32, last: Option<i64>) -> IdleState {
        IdleState { runs_today, last_run_ms: last, ..Default::default() }
    }

    fn step(tool: &str, ok: bool, ms: u64) -> AgentToolStepTrace {
        AgentToolStepTrace {
            round: 1,
            tool_name: tool.to_string(),
            ok,
            exit_code: if ok { 0 } else { 1 },
            verified_wal_seq: None,
            elapsed_ms: ms,
            summary: String::new(),
        }
    }

    fn traj(id: &str, scope: &str) -> RecordedTicketTrajectory {
        RecordedTicketTrajectory {
            ticket_id: id.to_string(),
            assignment_id: "a".into(),
            title: format!("Fix {id}"),
            scope: scope.to_string(),
            prompt_text: "p".into(),
            rounds_executed: 6,
            total_tokens: 9_000,
            verified_receipts: Vec::new(),
            winning_commands: Vec::new(),
            deadend_traps: vec!["x".repeat(300)],
            tool_traces: vec![
                step("run", false, 900),
                step("run", false, 50),
                step("patch", true, 10),
                step("read", true, 5_000),
            ],
            created_ms: NOW - 1_000,
        }
    }

    #[test]
    fn utc_day_formats_civil_dates() {
        assert_eq!(utc_day(0), "19700101");
        assert_eq!(utc_day(NOW), "20261207");
        assert_eq!(utc_day(NOW + DAY), "20261208");
    }

    #[test]
    fn decide_respects_switch_queue_interval_and_daily_limit() {
        let p = IdleAutonomyPolicy::default();
        let off = IdleAutonomyPolicy { enabled: false, ..p.clone() };
        assert_eq!(decide(&off, &state(0, None), NOW), Err(IdleSkip::Disabled));
        let busy = IdleState { busy_api_tickets: 1, ..state(0, None) };
        assert_eq!(decide(&p, &busy, NOW), Err(IdleSkip::QueueBusy));
        assert_eq!(decide(&p, &state(4, None), NOW), Err(IdleSkip::DailyLimit));
        assert_eq!(decide(&p, &state(1, Some(NOW - 59 * 60_000)), NOW), Err(IdleSkip::TooSoon));
        let m = decide(&p, &state(1, Some(NOW - 61 * 60_000)), NOW).unwrap();
        assert_eq!(m.tier, 5);
        assert!(m.prompt.contains("proposals/idle_20261207_2.md"), "{}", m.prompt);
        assert_eq!(m.verify_cmd, sections_check_cmd("proposals/idle_20261207_2.md"));
        // The check is a real one: the contract would accept it.
        assert!(!crate::task_contract::is_trivial_verify_cmd(&m.verify_cmd));
    }

    #[test]
    fn section_check_fits_the_host_shell() {
        let c = sections_check_cmd("proposals/a.md");
        if cfg!(windows) {
            assert_eq!(c, "findstr /b /c:\"## \" proposals\\a.md");
        } else {
            assert_eq!(c, "grep -q '^## ' proposals/a.md");
        }
    }

    #[test]
    fn metrics_come_from_the_trajectory() {
        let m = TrajectoryMetrics::from_trajectory(&traj("T1", "bench"));
        assert_eq!((m.rounds, m.tokens, m.tool_calls, m.failed_calls, m.tool_ms), (6, 9_000, 4, 2, 5_960));
        assert_eq!(m.slowest[0], ("read".to_string(), 5_000));
        assert_eq!(m.repeated_failures, vec![("run".to_string(), 2)]);
        assert_eq!(m.deadends[0].chars().count(), 120);
        assert!(m.render().contains("run hong 2 lan"));
    }

    #[test]
    fn ladder_prefers_review_then_experiment_then_draft() {
        let mut p = IdleAutonomyPolicy::default();
        let review = ReviewSource {
            ticket_id: "TKT_A".into(),
            title: "Fix A".into(),
            metrics: TrajectoryMetrics::from_trajectory(&traj("TKT_A", "bench")),
        };
        let exp = ExperimentSource { review_ticket_id: "TKT_R".into(), review_text: "## 3\nlam nhanh".into() };
        let s = IdleState { review: Some(review), experiment: Some(exp.clone()), ..Default::default() };
        let m = decide(&p, &s, NOW).unwrap();
        assert_eq!((m.tier, m.source_ticket.as_deref()), (2, Some("TKT_A")));
        assert!(m.prompt.contains("proposals/review_tkt_a.md") && m.prompt.contains("vong: 6"), "{}", m.prompt);
        assert_eq!(m.verify_cmd, sections_check_cmd("proposals/review_tkt_a.md"));

        // Without a measuring command, tier 3 is skipped.
        let s3 = IdleState { experiment: Some(exp), ..Default::default() };
        assert_eq!(decide(&p, &s3, NOW).unwrap().tier, 5);
        p.experiment_gate_cmd = Some("cargo test --lib".into());
        let m = decide(&p, &s3, NOW).unwrap();
        assert_eq!((m.tier, m.verify_cmd.as_str(), m.source_ticket.as_deref()), (3, "cargo test --lib", Some("TKT_R")));
        assert!(m.prompt.contains("lam nhanh"));
        // Every prompt fits a task contract objective.
        assert!(m.prompt.chars().count() <= crate::task_contract::MAX_OBJECTIVE_CHARS);
    }

    #[test]
    fn run_log_counts_per_utc_day() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(run_stats(&c, NOW).unwrap(), (0, None));
        record_run(&c, "T1", 5, None, NOW - DAY).unwrap();
        record_run(&c, "T2", 5, None, NOW - 1_000).unwrap();
        record_run(&c, "T2", 5, None, NOW).unwrap(); // same ticket logged once
        assert_eq!(run_stats(&c, NOW).unwrap(), (1, Some(NOW - 1_000)));
    }

    #[test]
    fn candidates_follow_the_run_log() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE dsh_trajectory_trace (ticket_id TEXT PRIMARY KEY, scope TEXT NOT NULL, created_ms INTEGER NOT NULL, value_json TEXT NOT NULL);",
        )
        .unwrap();
        for (id, scope, at) in [("T_OLD", "bench", NOW - 8 * DAY), ("T_IDLE", IDLE_SCOPE, NOW - 10), ("T_NEW", "bench", NOW - 20)] {
            let mut t = traj(id, scope);
            t.created_ms = at;
            c.execute(
                "INSERT INTO dsh_trajectory_trace VALUES (?1, ?2, ?3, ?4)",
                params![id, scope, at, serde_json::to_string(&t).unwrap()],
            )
            .unwrap();
        }
        // Idle tickets and old ones are not reviewed.
        assert_eq!(review_candidate(&c, NOW).unwrap().unwrap().ticket_id, "T_NEW");
        record_run(&c, "R1", 2, Some("T_NEW"), NOW).unwrap();
        assert_eq!(review_candidate(&c, NOW).unwrap(), None);
        assert_eq!(reviews_without_experiment(&c).unwrap(), vec![("R1".to_string(), "T_NEW".to_string())]);
        record_run(&c, "E1", 3, Some("R1"), NOW).unwrap();
        assert!(reviews_without_experiment(&c).unwrap().is_empty());
        assert_eq!(experiments_without_ab(&c).unwrap(), vec!["E1".to_string()]);
        let ab = AbRecord {
            exp_ticket: "E1".into(),
            base_rev: "abc".into(),
            base: GateRun { exit: 0, ms: 10 },
            exp: GateRun { exit: 1, ms: 8 },
            diff_stat: String::new(),
        };
        save_ab(&c, &ab, NOW).unwrap();
        assert!(experiments_without_ab(&c).unwrap().is_empty());
        assert!(ab.markdown("make test").contains("khong dat (ma thoat 1)"));
    }

    #[test]
    fn old_run_log_gains_the_ladder_columns() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE dsh_idle_autonomy_run (ticket_id TEXT PRIMARY KEY, day TEXT NOT NULL, at_ms INTEGER NOT NULL);
             INSERT INTO dsh_idle_autonomy_run VALUES ('OLD', '20261206', 1);",
        )
        .unwrap();
        record_run(&c, "NEW", 2, Some("X"), NOW).unwrap();
        let tier: i64 = c
            .query_row("SELECT tier FROM dsh_idle_autonomy_run WHERE ticket_id = 'OLD'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tier, 5);
    }

    #[cfg(unix)]
    #[test]
    fn owner_work_counts_as_landed_once_the_workspace_has_it() {
        let tmp = std::env::temp_dir().join(format!("idle_landed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ws = tmp.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let sh = |d: &Path, c: &str| assert!(shell(c).current_dir(d).status().unwrap().success(), "{c}");
        sh(&ws, "git init -q && echo 1 > v.txt && echo x > old.txt && git add -A && git -c user.name=t -c user.email=t@t commit -qm init");
        let wt = ws.join("worktrees/wt_o1");
        sh(&ws, &format!("git worktree add -q -B o1 {} HEAD", wt.display()));
        sh(&wt, "echo 2 > v.txt && echo new > n.txt && rm old.txt && mkdir proposals && echo r > proposals/r.md");
        assert!(!owner_work_landed(&ws, &wt), "nothing taken yet");
        sh(&ws, "echo 2 > v.txt && echo new > n.txt");
        assert!(!owner_work_landed(&ws, &wt), "the deletion is not in yet");
        sh(&ws, "rm old.txt");
        assert!(owner_work_landed(&ws, &wt), "proposal notes do not count");
        assert!(!owner_work_landed(&ws, &tmp.join("gone")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn measure_ab_runs_the_gate_on_base_and_branch() {
        let tmp = std::env::temp_dir().join(format!("idle_ab_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ws = tmp.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let sh = |d: &Path, c: &str| assert!(shell(c).current_dir(d).status().unwrap().success(), "{c}");
        sh(&ws, "git init -q && echo 1 > v.txt && git add -A && git -c user.name=t -c user.email=t@t commit -qm init");
        let wts = ws.join("worktrees");
        let exp = wts.join("wt_e1");
        sh(&ws, &format!("git worktree add -q -B exp {} HEAD", exp.display()));
        sh(&exp, "echo 2 > v.txt && echo new > n.txt");
        let ab = measure_ab(&ws, &wts, "E1", &exp, "grep -q 1 v.txt", Duration::from_secs(20)).unwrap();
        assert_eq!((ab.base.exit, ab.exp.exit), (0, 1));
        assert!(ab.diff_stat.contains("2 files changed"), "{}", ab.diff_stat);
        assert!(!wts.join("ab_base_e1").exists(), "baseline worktree removed");
        let slow = run_timed(&ws, "sleep 5", Duration::from_millis(300));
        assert_eq!(slow.exit, -1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
