//! Idle autonomy (audit A6, decision D1 as changed by the owner on 2026-12-07: idle work may run
//! on the API brain).
//!
//! When no API ticket is open, the daemon opens one real background ticket of tier 5 (draft
//! mission synthesis): a worker writes a proposal file in its own worktree and a mechanical check
//! proves the file exists with sections. Nothing is merged; the owner reads the proposals.
//!
//! Limits: the owner switch (`idle_autonomy.enabled`), a minimum interval between two idle
//! tickets, a maximum per UTC day, and the existing per-task token cap on each ticket. Tiers 1–4
//! of the cascade are not run here (they stay labelled as simulation in `perpetual_vps`).

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// Owner switch and pacing for idle autonomy (part of the brain policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleAutonomyPolicy {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Minutes between two idle tickets.
    #[serde(default = "default_interval_min")]
    pub min_interval_min: u32,
    /// Idle tickets per UTC day.
    #[serde(default = "default_max_per_day")]
    pub max_per_day: u32,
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
        }
    }
}

/// Scope tag of idle tickets.
pub const IDLE_SCOPE: &str = "idle_autonomy";

/// One idle ticket to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleMission {
    pub title: String,
    pub prompt: String,
    pub verify_cmd: String,
}

/// Why no idle ticket is opened now (for logs and tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleSkip {
    Disabled,
    QueueBusy,
    TooSoon,
    DailyLimit,
}

/// Pure decision. `busy_api_tickets` counts API tickets with a pending or running assignment;
/// `runs_today` and `last_run_ms` come from the idle run log.
pub fn decide(
    policy: &IdleAutonomyPolicy,
    busy_api_tickets: usize,
    runs_today: u32,
    last_run_ms: Option<i64>,
    now_ms: i64,
) -> Result<IdleMission, IdleSkip> {
    if !policy.enabled {
        return Err(IdleSkip::Disabled);
    }
    if busy_api_tickets > 0 {
        return Err(IdleSkip::QueueBusy);
    }
    if runs_today >= policy.max_per_day {
        return Err(IdleSkip::DailyLimit);
    }
    let interval_ms = i64::from(policy.min_interval_min.max(1)) * 60_000;
    if last_run_ms.is_some_and(|last| now_ms - last < interval_ms) {
        return Err(IdleSkip::TooSoon);
    }
    let n = runs_today + 1;
    let file = format!("proposals/idle_{}_{n}.md", utc_day(now_ms));
    let win_file = file.replace('/', "\\");
    Ok(IdleMission {
        title: format!("Tu tri (nac 5): de xuat viec tiep theo #{n}"),
        prompt: format!(
            "Viec tu tri khi hang doi trong (nac 5, soan de xuat). Doc README.md, \
             COMPONENT_STATE_CARD.md va docs/00_CURRENT_ARCHITECTURE.md trong worktree. \
             Viet file `{file}` gom dung 3 muc, moi muc bat dau bang dong `## ` va neu: viec nen lam, \
             vi sao, cach kiem chung co hoc. Khong sua file nao khac, khong chay lenh build."
        ),
        verify_cmd: format!("findstr /b /c:\"## \" {win_file}"),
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
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_idle_autonomy_run (ticket_id TEXT PRIMARY KEY, day TEXT NOT NULL, at_ms INTEGER NOT NULL)",
        [],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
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
pub fn record_run(conn: &Connection, ticket_id: &str, now_ms: i64) -> Result<(), String> {
    ensure_table(conn)?;
    conn.execute(
        "INSERT OR IGNORE INTO dsh_idle_autonomy_run (ticket_id, day, at_ms) VALUES (?1, ?2, ?3)",
        params![ticket_id, utc_day(now_ms), now_ms],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    // 2026-12-07 10:00 UTC
    const NOW: i64 = 1_796_637_600_000;

    #[test]
    fn utc_day_formats_civil_dates() {
        assert_eq!(utc_day(0), "19700101");
        assert_eq!(utc_day(NOW), "20261207");
        assert_eq!(utc_day(NOW + DAY), "20261208");
    }

    #[test]
    fn decide_respects_switch_queue_interval_and_daily_limit() {
        let p = IdleAutonomyPolicy::default();
        assert_eq!(decide(&IdleAutonomyPolicy { enabled: false, ..p }, 0, 0, None, NOW), Err(IdleSkip::Disabled));
        assert_eq!(decide(&p, 1, 0, None, NOW), Err(IdleSkip::QueueBusy));
        assert_eq!(decide(&p, 0, 4, None, NOW), Err(IdleSkip::DailyLimit));
        assert_eq!(decide(&p, 0, 1, Some(NOW - 59 * 60_000), NOW), Err(IdleSkip::TooSoon));
        let m = decide(&p, 0, 1, Some(NOW - 61 * 60_000), NOW).unwrap();
        assert!(m.prompt.contains("proposals/idle_20261207_2.md"), "{}", m.prompt);
        assert_eq!(m.verify_cmd, "findstr /b /c:\"## \" proposals\\idle_20261207_2.md");
        // The check is a real one: the contract would accept it.
        assert!(!crate::task_contract::is_trivial_verify_cmd(&m.verify_cmd));
    }

    #[test]
    fn run_log_counts_per_utc_day() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(run_stats(&c, NOW).unwrap(), (0, None));
        record_run(&c, "T1", NOW - DAY).unwrap();
        record_run(&c, "T2", NOW - 1_000).unwrap();
        record_run(&c, "T2", NOW).unwrap(); // same ticket logged once
        assert_eq!(run_stats(&c, NOW).unwrap(), (1, Some(NOW - 1_000)));
    }
}
