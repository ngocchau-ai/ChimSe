//! Expert map (docs §4.1): which worker setup takes which kind of task, chosen from measured
//! results and never from a persona.
//!
//! - A **department** groups tasks by domain. A ticket lands in the one the chat router chose
//!   for it, or else in the one whose keywords its text matches best.
//! - An **expert** is one worker setup inside a department. The seed setups differ in how many
//!   verified playbooks the worker is given (`playbook_limit`), the one knob whose worth nobody
//!   has measured yet; an owner can add others in `config/expert_map.json`.
//! - The checker is the Audit Gate: it runs Vivy-written commands in its own processes, so the
//!   expert that made the change never accepts it.
//! - Scores come only from each ticket's first Audit Gate verdict, its tool results, dead ends and
//!   tokens, kept per expert and per model.
//! - The map starts static (the seed or the owner's file). Only [`rebalance`] changes it, from
//!   measured scores, and every change is a numbered row in `dsh_expert_ledger`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Owner's map, relative to the workspace root. Missing or invalid: the seed is used.
pub const MAP_REL_PATH: &str = "config/expert_map.json";
/// Tickets an expert needs, per model, before its score counts.
pub const DEFAULT_MIN_SAMPLES: u32 = 5;
/// An expert this far (in EPS basis points) below the best of its department is retired.
pub const RETIRE_MARGIN_BP: u16 = 1_500;
/// Playbooks a worker gets when no expert could be assigned (the behaviour before the map).
pub const FALLBACK_PLAYBOOK_LIMIT: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Department {
    pub code: String,
    #[serde(default)]
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expert {
    pub id: String,
    pub department: String,
    /// Verified playbooks recalled into the worker's prompt (0 = none).
    pub playbook_limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpertMap {
    pub departments: Vec<Department>,
    pub experts: Vec<Expert>,
    /// Department for a ticket no keyword matches.
    pub default_department: String,
    #[serde(default = "default_min_samples")]
    pub min_samples: u32,
}

fn default_min_samples() -> u32 {
    DEFAULT_MIN_SAMPLES
}

impl ExpertMap {
    /// Static first map: the six departments ChimSe already routes to, two experts each.
    pub fn seed() -> Self {
        let depts: [(&str, &[&str]); 6] = [
            (
                "DIV01_EXEC_PROD",
                &[
                    "plan",
                    "kế hoạch",
                    "roadmap",
                    "spec",
                    "đặc tả",
                    "docs",
                    "tài liệu",
                    "readme",
                    "mục tiêu",
                ],
            ),
            (
                "DIV02_CORE_ENG",
                &[
                    "bug",
                    "lỗi",
                    "fix",
                    "sửa",
                    "test",
                    "build",
                    "compile",
                    "refactor",
                    "rename",
                    "đổi tên",
                    "function",
                    "hàm",
                    "api",
                    "rust",
                    "python",
                    ".py",
                    ".rs",
                ],
            ),
            (
                "DIV03_DESIGN_MEDIA",
                &[
                    "ui",
                    "css",
                    "html",
                    "design",
                    "thiết kế",
                    "giao diện",
                    "ảnh",
                    "image",
                    "video",
                    "icon",
                ],
            ),
            (
                "DIV04_TRIBUNAL_SEC",
                &[
                    "security",
                    "bảo mật",
                    "auth",
                    "secret",
                    "token",
                    "permission",
                    "quyền",
                    "vulnerab",
                    "audit",
                    "kiểm định",
                ],
            ),
            (
                "DIV05_DATA_SME_OPS",
                &[
                    "data",
                    "dữ liệu",
                    "csv",
                    "sql",
                    "excel",
                    "report",
                    "báo cáo",
                    "số liệu",
                    "tài chính",
                    "thống kê",
                ],
            ),
            (
                "DIV06_FOUNDRY_EVO",
                &[
                    "tool",
                    "công cụ",
                    "playbook",
                    "benchmark",
                    "đo",
                    "tối ưu",
                    "optimi",
                    "workflow",
                    "agent",
                ],
            ),
        ];
        let departments = depts
            .iter()
            .map(|(c, k)| Department {
                code: (*c).to_string(),
                keywords: k.iter().map(|s| (*s).to_string()).collect(),
            })
            .collect::<Vec<_>>();
        let experts = depts
            .iter()
            .flat_map(|(c, _)| {
                [
                    Expert {
                        id: format!("{c}.playbooks"),
                        department: (*c).to_string(),
                        playbook_limit: 2,
                    },
                    Expert {
                        id: format!("{c}.lean"),
                        department: (*c).to_string(),
                        playbook_limit: 0,
                    },
                ]
            })
            .collect();
        Self {
            departments,
            experts,
            default_department: "DIV02_CORE_ENG".to_string(),
            min_samples: DEFAULT_MIN_SAMPLES,
        }
    }

    /// Errors that make a map unusable.
    pub fn validate(&self) -> Result<(), String> {
        if self.min_samples == 0 {
            return Err("min_samples must be at least 1".into());
        }
        let mut seen = std::collections::HashSet::new();
        for d in &self.departments {
            if !seen.insert(d.code.as_str()) {
                return Err(format!("department {} listed twice", d.code));
            }
            if !self.experts.iter().any(|e| e.department == d.code) {
                return Err(format!("department {} has no expert", d.code));
            }
        }
        if !seen.contains(self.default_department.as_str()) {
            return Err(format!(
                "default_department {} is not a department",
                self.default_department
            ));
        }
        let mut ids = std::collections::HashSet::new();
        for e in &self.experts {
            if !ids.insert(e.id.as_str()) {
                return Err(format!("expert {} listed twice", e.id));
            }
            if !seen.contains(e.department.as_str()) {
                return Err(format!(
                    "expert {} names unknown department {}",
                    e.id, e.department
                ));
            }
        }
        Ok(())
    }

    /// The owner's map when it is present and valid, otherwise the seed.
    pub fn load(workspace_root: &Path) -> Self {
        let path = workspace_root.join(MAP_REL_PATH);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::seed();
        };
        match serde_json::from_str::<Self>(&raw)
            .map_err(|e| e.to_string())
            .and_then(|m| m.validate().map(|()| m))
        {
            Ok(m) => m,
            Err(e) => {
                eprintln!(
                    "[expert_map] {} ignored, using the seed: {e}",
                    path.display()
                );
                Self::seed()
            }
        }
    }

    pub fn has_department(&self, code: &str) -> bool {
        self.departments.iter().any(|d| d.code == code)
    }

    /// Department whose keywords the text matches most often; ties go to the first listed.
    pub fn classify(&self, text: &str) -> &str {
        let lower = text.to_lowercase();
        let mut best: Option<(&str, usize)> = None;
        for d in &self.departments {
            let hits = d
                .keywords
                .iter()
                .filter(|k| !k.is_empty() && lower.contains(&k.to_lowercase()))
                .count();
            if hits > 0 && best.is_none_or(|(_, h)| hits > h) {
                best = Some((&d.code, hits));
            }
        }
        best.map_or(self.default_department.as_str(), |(c, _)| c)
    }

    fn expert(&self, id: &str) -> Option<&Expert> {
        self.experts.iter().find(|e| e.id == id)
    }
}

/// Open the store for the map's reads and writes, waiting (as the domain store does) while
/// another connection writes.
pub fn open(sqlite_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(sqlite_path).map_err(|e| e.to_string())?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

/// Create the tables if missing. The worker pool calls this once at start: creating a table
/// while another connection is mid-transaction makes that transaction fail as locked.
pub fn ensure_tables(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dsh_expert_department (
            ticket_id TEXT PRIMARY KEY, department TEXT NOT NULL, at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dsh_expert_assignment (
            ticket_id TEXT PRIMARY KEY, expert_id TEXT NOT NULL, model TEXT NOT NULL,
            department TEXT NOT NULL, source TEXT NOT NULL, at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dsh_expert_outcome (
            ticket_id TEXT PRIMARY KEY, expert_id TEXT NOT NULL, model TEXT NOT NULL,
            department TEXT NOT NULL, first_pass INTEGER NOT NULL, tool_ok INTEGER NOT NULL,
            tool_total INTEGER NOT NULL, deadends INTEGER NOT NULL, tokens INTEGER NOT NULL,
            at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dsh_expert_state (
            expert_id TEXT NOT NULL, model TEXT NOT NULL, retired INTEGER NOT NULL DEFAULT 0,
            preferred INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (expert_id, model));
         CREATE TABLE IF NOT EXISTS dsh_expert_ledger (
            version INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL,
            department TEXT NOT NULL, model TEXT NOT NULL, expert_id TEXT NOT NULL,
            change TEXT NOT NULL, evidence TEXT NOT NULL);",
    )
    .map_err(|e| e.to_string())
}

/// The chat router's choice of department for a ticket it opened. The first note wins.
pub fn note_router_department(
    conn: &Connection,
    ticket_id: &str,
    department: &str,
    at_ms: i64,
) -> Result<(), String> {
    ensure_tables(conn)?;
    conn.execute(
        "INSERT OR IGNORE INTO dsh_expert_department (ticket_id, department, at_ms) VALUES (?1, ?2, ?3)",
        params![ticket_id, department, at_ms],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Who works a ticket, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Assignment {
    pub expert: Expert,
    pub department: String,
    /// `router` or `keywords` (where the department came from), then `explore` or `measured`.
    pub source: String,
}

fn is_retired(conn: &Connection, expert_id: &str, model: &str) -> bool {
    conn.query_row(
        "SELECT retired FROM dsh_expert_state WHERE expert_id = ?1 AND model = ?2",
        params![expert_id, model],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|v| v != 0)
}

fn preferred(conn: &Connection, ids: &[&str], model: &str) -> Option<String> {
    ids.iter()
        .find(|id| {
            conn.query_row(
                "SELECT preferred FROM dsh_expert_state WHERE expert_id = ?1 AND model = ?2",
                params![id, model],
                |r| r.get::<_, i64>(0),
            )
            .is_ok_and(|v| v != 0)
        })
        .map(|s| (*s).to_string())
}

fn sample_count(conn: &Connection, expert_id: &str, model: &str) -> u32 {
    conn.query_row(
        "SELECT COUNT(*) FROM dsh_expert_outcome WHERE expert_id = ?1 AND model = ?2",
        params![expert_id, model],
        |r| r.get::<_, i64>(0),
    )
    .map_or(0, |n| n.max(0) as u32)
}

fn assigned_count(conn: &Connection, expert_id: &str, model: &str) -> u32 {
    conn.query_row(
        "SELECT COUNT(*) FROM dsh_expert_assignment WHERE expert_id = ?1 AND model = ?2",
        params![expert_id, model],
        |r| r.get::<_, i64>(0),
    )
    .map_or(0, |n| n.max(0) as u32)
}

/// Pick the expert for a ticket and remember it, so retries of the ticket keep the same one.
///
/// While an active expert of the department has fewer than `min_samples` verdicts for this model
/// the least measured one works (so every expert gets measured); after that the map's preferred
/// expert does, or the best scored one if the map has none yet.
pub fn assign(
    conn: &Connection,
    map: &ExpertMap,
    ticket_id: &str,
    model: &str,
    text: &str,
    at_ms: i64,
) -> Result<Assignment, String> {
    ensure_tables(conn)?;
    let earlier: Option<(String, String, String)> = conn
        .query_row(
            "SELECT expert_id, department, source FROM dsh_expert_assignment WHERE ticket_id = ?1",
            params![ticket_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((id, department, source)) = earlier {
        if let Some(expert) = map.expert(&id) {
            return Ok(Assignment {
                expert: expert.clone(),
                department,
                source,
            });
        }
    }

    let routed: Option<String> = conn
        .query_row(
            "SELECT department FROM dsh_expert_department WHERE ticket_id = ?1",
            params![ticket_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .filter(|d: &String| map.has_department(d));
    let (department, dept_source) = match routed {
        Some(d) => (d, "router"),
        None => (map.classify(text).to_string(), "keywords"),
    };

    let all: Vec<&Expert> = map
        .experts
        .iter()
        .filter(|e| e.department == department)
        .collect();
    let active: Vec<&Expert> = all
        .iter()
        .copied()
        .filter(|e| !is_retired(conn, &e.id, model))
        .collect();
    let pool = if active.is_empty() { all } else { active };
    let counts: Vec<u32> = pool
        .iter()
        .map(|e| sample_count(conn, &e.id, model))
        .collect();
    // Tickets still running have no verdict yet: spread new ones by assignments, not verdicts.
    let given: Vec<u32> = pool
        .iter()
        .map(|e| assigned_count(conn, &e.id, model))
        .collect();
    // Ties go by a hash of the ticket id, not list order: with list order a repeating
    // stream of tasks lines up with the experts (the live Qwen4 run gave one expert every
    // costly rename and the other every cheap bug fix, so the score measured the tasks).
    let open: Vec<usize> = (0..pool.len())
        .filter(|&i| counts[i] < map.min_samples)
        .collect();
    let least = open.iter().map(|&i| given[i]).min();
    let tied: Vec<usize> = open
        .into_iter()
        .filter(|&i| Some(given[i]) == least)
        .collect();
    let (expert, how) = if !tied.is_empty() {
        (
            pool[tied[spread_hash(ticket_id) as usize % tied.len()]],
            "explore",
        )
    } else {
        let ids: Vec<&str> = pool.iter().map(|e| e.id.as_str()).collect();
        let pick = preferred(conn, &ids, model).or_else(|| {
            scores(conn, map, Some(model))
                .ok()?
                .into_iter()
                .filter(|s| ids.contains(&s.expert_id.as_str()))
                .filter_map(|s| s.eps_bp.map(|e| (e, s.expert_id)))
                .max_by_key(|(e, _)| *e)
                .map(|(_, id)| id)
        });
        (
            pick.and_then(|id| pool.iter().copied().find(|e| e.id == id))
                .unwrap_or(pool[0]),
            "measured",
        )
    };
    let source = format!("{dept_source}+{how}");
    conn.execute(
        "INSERT OR IGNORE INTO dsh_expert_assignment (ticket_id, expert_id, model, department, source, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![ticket_id, expert.id, model, department, source, at_ms],
    )
    .map_err(|e| e.to_string())?;
    Ok(Assignment {
        expert: expert.clone(),
        department,
        source,
    })
}

/// A stable hash for spreading ties, identical on every platform and release: FNV-1a over
/// the bytes, then the MurmurHash3 finaliser, because FNV alone barely moves when only the
/// last digit of a ticket id changes.
fn spread_hash(text: &str) -> u64 {
    let mut h = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

/// One ticket's mechanically checked result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicketOutcome {
    pub first_pass: bool,
    pub tool_ok: u32,
    pub tool_total: u32,
    pub deadends: u32,
    pub tokens: u64,
}

/// File the FIRST Audit Gate verdict of a ticket under the expert that worked it. Later verdicts
/// of the same ticket record nothing. Returns whether a row was written.
pub fn record_outcome(
    conn: &Connection,
    ticket_id: &str,
    o: TicketOutcome,
    at_ms: i64,
) -> Result<bool, String> {
    ensure_tables(conn)?;
    let n = conn
        .execute(
            "INSERT OR IGNORE INTO dsh_expert_outcome
               (ticket_id, expert_id, model, department, first_pass, tool_ok, tool_total, deadends, tokens, at_ms)
             SELECT ticket_id, expert_id, model, department, ?2, ?3, ?4, ?5, ?6, ?7
               FROM dsh_expert_assignment WHERE ticket_id = ?1",
            params![
                ticket_id,
                i64::from(o.first_pass),
                i64::from(o.tool_ok),
                i64::from(o.tool_total),
                i64::from(o.deadends),
                o.tokens.min(i64::MAX as u64) as i64,
                at_ms
            ],
        )
        .map_err(|e| e.to_string())?;
    Ok(n == 1)
}

/// Measured score of one expert for one model. EPS is `None` until `min_samples` verdicts exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpertScore {
    pub expert_id: String,
    pub department: String,
    pub model: String,
    pub samples: u32,
    pub fpy_bp: u16,
    pub tea_bp: u16,
    pub drp_bp: u16,
    pub tei_bp: u16,
    pub median_tokens: u64,
    pub eps_bp: Option<u16>,
}

fn median(v: &mut [u64]) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    let m = v.len() / 2;
    if v.len() % 2 == 1 {
        v[m]
    } else {
        (v[m - 1] + v[m]) / 2
    }
}

/// Scores of every expert with at least one verdict (optionally for one model only).
///
/// - FPY: share of tickets whose first Audit Gate verdict passed.
/// - TEA: share of tool calls that succeeded.
/// - DRP: dead ends per ticket, 5 or more counting as the full penalty.
/// - TEI: the department's median tokens per passed ticket over this expert's (capped at 1).
/// - EPS: [`crate::compute_eps_bp`] of those, the same formula the profile slots use.
pub fn scores(
    conn: &Connection,
    map: &ExpertMap,
    model: Option<&str>,
) -> Result<Vec<ExpertScore>, String> {
    ensure_tables(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT expert_id, department, model, first_pass, tool_ok, tool_total, deadends, tokens
               FROM dsh_expert_outcome WHERE ?1 IS NULL OR model = ?1",
        )
        .map_err(|e| e.to_string())?;
    type Row = (String, String, String, i64, i64, i64, i64, i64);
    let rows: Vec<Row> = stmt
        .query_map(params![model], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    #[derive(Default)]
    struct Acc {
        department: String,
        n: u32,
        pass: u32,
        ok: u64,
        total: u64,
        dead: u64,
        pass_tokens: Vec<u64>,
    }
    let mut by: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut dept_tokens: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
    for (id, dept, m, pass, ok, total, dead, tokens) in rows {
        let a = by.entry((id, m.clone())).or_default();
        a.department = dept.clone();
        a.n += 1;
        a.ok += ok.max(0) as u64;
        a.total += total.max(0) as u64;
        a.dead += dead.clamp(0, 5) as u64;
        if pass != 0 {
            a.pass += 1;
            if tokens > 0 {
                a.pass_tokens.push(tokens as u64);
                dept_tokens
                    .entry((dept, m))
                    .or_default()
                    .push(tokens as u64);
            }
        }
    }
    let dept_median: BTreeMap<(String, String), u64> = dept_tokens
        .into_iter()
        .map(|(k, mut v)| (k, median(&mut v)))
        .collect();

    Ok(by
        .into_iter()
        .map(|((expert_id, model), mut a)| {
            let fpy_bp = (u64::from(a.pass) * 10_000 / u64::from(a.n)) as u16;
            let tea_bp = (a.ok * 10_000).checked_div(a.total).unwrap_or(0) as u16;
            let drp_bp = (a.dead * 2_000 / u64::from(a.n)).min(10_000) as u16;
            let mine = median(&mut a.pass_tokens);
            let dept = dept_median
                .get(&(a.department.clone(), model.clone()))
                .copied()
                .unwrap_or(0);
            // No passed ticket: nothing to compare tokens against, so no token credit.
            let tei_bp = (dept * 10_000).checked_div(mine).unwrap_or(0).min(10_000) as u16;
            let eps_bp = (a.n >= map.min_samples)
                .then(|| crate::compute_eps_bp(fpy_bp, tei_bp, tea_bp, drp_bp));
            ExpertScore {
                expert_id,
                department: a.department,
                model,
                samples: a.n,
                fpy_bp,
                tea_bp,
                drp_bp,
                tei_bp,
                median_tokens: mine,
                eps_bp,
            }
        })
        .collect())
}

/// One change to the map, as written to the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LedgerRow {
    pub version: i64,
    pub department: String,
    pub model: String,
    pub expert_id: String,
    /// `prefer` or `retire`.
    pub change: String,
    pub evidence: String,
}

fn write_ledger(
    conn: &Connection,
    at_ms: i64,
    s: &ExpertScore,
    change: &str,
    evidence: String,
) -> Result<LedgerRow, String> {
    conn.execute(
        "INSERT INTO dsh_expert_ledger (at_ms, department, model, expert_id, change, evidence) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![at_ms, s.department, s.model, s.expert_id, change, evidence],
    )
    .map_err(|e| e.to_string())?;
    Ok(LedgerRow {
        version: conn.last_insert_rowid(),
        department: s.department.clone(),
        model: s.model.clone(),
        expert_id: s.expert_id.clone(),
        change: change.to_string(),
        evidence,
    })
}

fn evidence(s: &ExpertScore) -> String {
    format!(
        "{}: eps {} fpy {} tea {} tei {} drp {} over {} tickets",
        s.expert_id,
        s.eps_bp.unwrap_or(0),
        s.fpy_bp,
        s.tea_bp,
        s.tei_bp,
        s.drp_bp,
        s.samples
    )
}

/// Update the map from measured scores, per department and model:
/// - the best measured active expert becomes the preferred one;
/// - an active expert at least [`RETIRE_MARGIN_BP`] below it is retired (never the last active).
///
/// Unmeasured experts are left alone. Each change is one ledger row; nothing changes without one.
pub fn rebalance(conn: &Connection, map: &ExpertMap, at_ms: i64) -> Result<Vec<LedgerRow>, String> {
    ensure_tables(conn)?;
    let all = scores(conn, map, None)?;
    let mut groups: BTreeMap<(String, String), Vec<ExpertScore>> = BTreeMap::new();
    for s in all {
        if map.expert(&s.expert_id).is_some() && !is_retired(conn, &s.expert_id, &s.model) {
            groups
                .entry((s.department.clone(), s.model.clone()))
                .or_default()
                .push(s);
        }
    }
    let mut out = Vec::new();
    for ((department, model), group) in groups {
        let measured: Vec<&ExpertScore> = group.iter().filter(|s| s.eps_bp.is_some()).collect();
        // Ties keep the earlier expert of the map.
        let order = |id: &str| {
            map.experts
                .iter()
                .position(|e| e.id == id)
                .unwrap_or(usize::MAX)
        };
        let Some(best) = measured
            .iter()
            .copied()
            .max_by_key(|s| (s.eps_bp, std::cmp::Reverse(order(&s.expert_id))))
        else {
            continue;
        };
        let ids: Vec<&str> = map
            .experts
            .iter()
            .filter(|e| e.department == department)
            .map(|e| e.id.as_str())
            .collect();
        if preferred(conn, &ids, &model).as_deref() != Some(best.expert_id.as_str()) {
            for id in &ids {
                conn.execute(
                    "UPDATE dsh_expert_state SET preferred = 0 WHERE expert_id = ?1 AND model = ?2",
                    params![id, model],
                )
                .map_err(|e| e.to_string())?;
            }
            conn.execute(
                "INSERT INTO dsh_expert_state (expert_id, model, preferred) VALUES (?1, ?2, 1)
                 ON CONFLICT(expert_id, model) DO UPDATE SET preferred = 1",
                params![best.expert_id, model],
            )
            .map_err(|e| e.to_string())?;
            out.push(write_ledger(conn, at_ms, best, "prefer", evidence(best))?);
        }
        let best_eps = best.eps_bp.unwrap_or(0);
        let mut active = ids
            .iter()
            .filter(|id| !is_retired(conn, id, &model))
            .count();
        for s in measured {
            if s.expert_id == best.expert_id || active <= 1 {
                continue;
            }
            if s.eps_bp.unwrap_or(0).saturating_add(RETIRE_MARGIN_BP) <= best_eps {
                conn.execute(
                    "INSERT INTO dsh_expert_state (expert_id, model, retired) VALUES (?1, ?2, 1)
                     ON CONFLICT(expert_id, model) DO UPDATE SET retired = 1, preferred = 0",
                    params![s.expert_id, model],
                )
                .map_err(|e| e.to_string())?;
                active -= 1;
                out.push(write_ledger(
                    conn,
                    at_ms,
                    s,
                    "retire",
                    format!("{}; best {}", evidence(s), evidence(best)),
                )?);
            }
        }
    }
    Ok(out)
}

/// JSON for `GET /api/v1/dsh/experts`: the map, each expert's state and scores, the last ledger rows.
pub fn render_json(conn: &Connection, map: &ExpertMap) -> String {
    let scores = scores(conn, map, None).unwrap_or_default();
    let ledger: Vec<serde_json::Value> = conn
        .prepare(
            "SELECT version, at_ms, department, model, expert_id, change, evidence FROM dsh_expert_ledger ORDER BY version DESC LIMIT 20",
        )
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok(serde_json::json!({
                    "version": r.get::<_, i64>(0)?, "at_ms": r.get::<_, i64>(1)?, "department": r.get::<_, String>(2)?,
                    "model": r.get::<_, String>(3)?, "expert_id": r.get::<_, String>(4)?, "change": r.get::<_, String>(5)?,
                    "evidence": r.get::<_, String>(6)?,
                }))
            })
            .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();
    let state: Vec<serde_json::Value> = conn
        .prepare("SELECT expert_id, model, retired, preferred FROM dsh_expert_state")
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok(serde_json::json!({
                    "expert_id": r.get::<_, String>(0)?, "model": r.get::<_, String>(1)?,
                    "retired": r.get::<_, i64>(2)? != 0, "preferred": r.get::<_, i64>(3)? != 0,
                }))
            })
            .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();
    serde_json::json!({ "status": "ok", "map": map, "state": state, "scores": scores, "ledger": ledger }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        ensure_tables(&c).unwrap();
        c
    }

    fn small_map() -> ExpertMap {
        ExpertMap {
            departments: vec![
                Department {
                    code: "ENG".into(),
                    keywords: vec!["bug".into(), "test".into()],
                },
                Department {
                    code: "DATA".into(),
                    keywords: vec!["csv".into()],
                },
            ],
            experts: vec![
                Expert {
                    id: "ENG.playbooks".into(),
                    department: "ENG".into(),
                    playbook_limit: 2,
                },
                Expert {
                    id: "ENG.lean".into(),
                    department: "ENG".into(),
                    playbook_limit: 0,
                },
                Expert {
                    id: "DATA.playbooks".into(),
                    department: "DATA".into(),
                    playbook_limit: 2,
                },
            ],
            default_department: "ENG".into(),
            min_samples: 2,
        }
    }

    fn work(c: &Connection, m: &ExpertMap, id: &str, pass: bool, tokens: u64) -> Assignment {
        work_as(c, m, id, |_| (pass, tokens))
    }

    /// Like `work`, but the result depends on which expert took the ticket.
    fn work_as(
        c: &Connection,
        m: &ExpertMap,
        id: &str,
        result: impl Fn(&str) -> (bool, u64),
    ) -> Assignment {
        let a = assign(c, m, id, "q4", "fix the bug", 1).unwrap();
        let (pass, tokens) = result(&a.expert.id);
        record_outcome(
            c,
            id,
            TicketOutcome {
                first_pass: pass,
                tool_ok: 4,
                tool_total: 4,
                deadends: 0,
                tokens,
            },
            2,
        )
        .unwrap();
        a
    }

    #[test]
    fn the_seed_is_valid_and_has_two_experts_per_department() {
        let m = ExpertMap::seed();
        m.validate().unwrap();
        assert_eq!(m.experts.len(), m.departments.len() * 2);
    }

    #[test]
    fn a_bad_owner_map_falls_back_to_the_seed() {
        let dir = std::env::temp_dir().join(format!("expert_map_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::write(
            dir.join(MAP_REL_PATH),
            r#"{"departments":[],"experts":[],"default_department":"X"}"#,
        )
        .unwrap();
        assert_eq!(ExpertMap::load(&dir), ExpertMap::seed());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keywords_pick_the_department_and_nothing_falls_to_the_default() {
        let m = small_map();
        assert_eq!(m.classify("Load the CSV file"), "DATA");
        assert_eq!(m.classify("write a poem"), "ENG");
    }

    #[test]
    fn the_router_choice_beats_the_keywords() {
        let (c, m) = (db(), small_map());
        note_router_department(&c, "t1", "DATA", 0).unwrap();
        let a = assign(&c, &m, "t1", "q4", "fix the bug", 1).unwrap();
        assert_eq!(a.department, "DATA");
        assert!(a.source.starts_with("router"));
    }

    #[test]
    fn every_expert_is_measured_before_the_scores_decide() {
        let (c, m) = (db(), small_map());
        let picks: Vec<String> = (0..4)
            .map(|i| work(&c, &m, &format!("t{i}"), true, 100).expert.id)
            .collect();
        assert_eq!(picks.iter().filter(|p| *p == "ENG.lean").count(), 2);
        assert_eq!(picks.iter().filter(|p| *p == "ENG.playbooks").count(), 2);
    }

    #[test]
    fn tickets_still_running_are_spread_over_the_experts() {
        let (c, m) = (db(), small_map());
        let a = assign(&c, &m, "t1", "q4", "bug", 1).unwrap();
        let b = assign(&c, &m, "t2", "q4", "bug", 1).unwrap();
        assert_ne!(a.expert.id, b.expert.id);
    }

    #[test]
    fn a_retry_keeps_the_expert_and_only_the_first_verdict_counts() {
        let (c, m) = (db(), small_map());
        let a = assign(&c, &m, "t1", "q4", "bug", 1).unwrap();
        let o = TicketOutcome {
            first_pass: false,
            tool_ok: 1,
            tool_total: 2,
            deadends: 1,
            tokens: 50,
        };
        assert!(record_outcome(&c, "t1", o, 2).unwrap());
        assert!(!record_outcome(
            &c,
            "t1",
            TicketOutcome {
                first_pass: true,
                ..o
            },
            3
        )
        .unwrap());
        assert_eq!(
            assign(&c, &m, "t1", "q4", "bug", 4).unwrap().expert,
            a.expert
        );
        assert!(!record_outcome(&c, "unassigned", o, 5).unwrap());
    }

    #[test]
    fn rebalance_prefers_the_better_expert_retires_the_worse_and_logs_both() {
        let (c, m) = (db(), small_map());
        for i in 0..4 {
            work_as(&c, &m, &format!("t{i}"), |e| (e == "ENG.playbooks", 100));
        }
        let rows = rebalance(&c, &m, 10).unwrap();
        let changes: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.expert_id.as_str(), r.change.as_str()))
            .collect();
        assert_eq!(
            changes,
            vec![("ENG.playbooks", "prefer"), ("ENG.lean", "retire")]
        );
        assert_eq!(rows[0].version + 1, rows[1].version);
        // A second pass changes nothing, so it writes nothing.
        assert!(rebalance(&c, &m, 11).unwrap().is_empty());
        // The retired expert gets no more work.
        assert_eq!(
            assign(&c, &m, "t9", "q4", "bug", 12).unwrap().expert.id,
            "ENG.playbooks"
        );
        // Other models are measured on their own.
        assert_eq!(
            assign(&c, &m, "t10", "api", "bug", 12).unwrap().source,
            "keywords+explore"
        );
    }

    #[test]
    fn close_scores_keep_both_experts() {
        let (c, m) = (db(), small_map());
        for i in 0..4 {
            work(&c, &m, &format!("t{i}"), true, 100 + i);
        }
        let rows = rebalance(&c, &m, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].change, "prefer");
    }

    #[test]
    fn exploration_ties_do_not_follow_a_repeating_task_order() {
        // Two experts and a stream of two alternating tasks: list-order ties would give one
        // expert only task A. The hash spreads each task over both experts.
        let (c, m) = (db(), small_map());
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..8 {
            let a = assign(&c, &m, &format!("TKT_BG_{i}"), "q4", "fix the bug", 1).unwrap();
            seen.insert((i % 2, a.expert.id));
        }
        assert!(seen.len() > 2, "{seen:?}");
    }

    #[test]
    fn fewer_tokens_for_the_same_pass_rate_scores_higher() {
        let (c, m) = (db(), small_map());
        for i in 0..4 {
            work_as(&c, &m, &format!("t{i}"), |e| {
                (true, if e == "ENG.playbooks" { 100 } else { 400 })
            });
        }
        let s = scores(&c, &m, Some("q4")).unwrap();
        let eps = |id: &str| {
            s.iter()
                .find(|x| x.expert_id == id)
                .unwrap()
                .eps_bp
                .unwrap()
        };
        assert!(eps("ENG.playbooks") > eps("ENG.lean"));
        assert!(render_json(&c, &m).contains("\"ENG.lean\""));
    }
}
