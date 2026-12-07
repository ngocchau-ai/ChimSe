//! Timers and recurring jobs on `dsh_effect.due_ms` (always-on spec, step 8).
//!
//! A job is one `dsh_effect` row: `kind = "timer"`, `effect_key` = job id, `payload_json` = the
//! job, `due_ms` = next firing. The daemon only queries the queue; no model is called until a
//! job fires and its ticket is launched like any other.
//!
//! On firing, the next due time is written first by compare-and-swap on the row's generation,
//! so two daemons on one database cannot both fire the same slot; then the ticket is opened.
//! If opening fails, the job is retried a minute later. A crash between the two loses one
//! firing instead of opening the ticket twice. After downtime a recurring job fires once and
//! its next due time is the first one after now (no catch-up storm). A firing is skipped while
//! the job's previous ticket is still open (the caller checks), so a job never floods workers.

use crate::brain_router::TaskBrain;
use crate::dsh_store::DshDomainStore;
use serde::{Deserialize, Serialize};

/// `dsh_effect.kind` of a scheduled job.
pub const TIMER_KIND: &str = "timer";
/// Shortest period of a recurring job.
pub const MIN_PERIOD_MS: i64 = 5 * 60_000;
const DAY_MS: i64 = 86_400_000;
/// Longest period of a recurring job.
pub const MAX_PERIOD_MS: i64 = 366 * DAY_MS;
/// Latest time accepted (2200-01-01 UTC), which keeps all due arithmetic far from overflow.
pub const MAX_TIME_MS: i64 = 7_258_118_400_000;
/// Delay before retrying a job whose ticket could not be opened.
pub const RETRY_OPEN_MS: i64 = 60_000;
/// Tag put in the prompt of a job's ticket, used to find its open tickets.
pub fn job_tag(job_id: &str) -> String {
    format!("[Lịch `{job_id}`")
}

/// When a job fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Schedule {
    /// Once, at `at_ms` (epoch ms).
    Once { at_ms: i64 },
    /// Every `period_ms`, first at `start_ms`.
    Every { start_ms: i64, period_ms: i64 },
    /// Every day at `hour:minute` UTC.
    DailyUtc { hour: u8, minute: u8 },
}

impl Schedule {
    fn validate(&self) -> Result<(), String> {
        match *self {
            Self::Once { at_ms } if !(1..=MAX_TIME_MS).contains(&at_ms) => {
                Err("SCHEDULE_BAD_TIME".to_string())
            }
            Self::Every { period_ms, .. } if period_ms < MIN_PERIOD_MS => {
                Err(format!("SCHEDULE_PERIOD_TOO_SHORT: min {MIN_PERIOD_MS} ms"))
            }
            Self::Every { period_ms, .. } if period_ms > MAX_PERIOD_MS => {
                Err(format!("SCHEDULE_PERIOD_TOO_LONG: max {MAX_PERIOD_MS} ms"))
            }
            Self::Every { start_ms, .. } if !(1..=MAX_TIME_MS).contains(&start_ms) => {
                Err("SCHEDULE_BAD_TIME".to_string())
            }
            Self::DailyUtc { hour, minute } if hour > 23 || minute > 59 => {
                Err("SCHEDULE_BAD_CLOCK".to_string())
            }
            _ => Ok(()),
        }
    }

    /// First firing at or after `now_ms` (a past one-shot fires at once).
    pub fn first_due(&self, now_ms: i64) -> i64 {
        match *self {
            Self::Once { at_ms } => at_ms,
            Self::Every { start_ms, period_ms } => {
                if now_ms <= start_ms {
                    start_ms
                } else {
                    // Saturating: validated rows never come near the limits, and a bad row
                    // must not panic the daemon tick.
                    let k = now_ms
                        .saturating_sub(start_ms)
                        .saturating_add(period_ms - 1)
                        / period_ms.max(1);
                    start_ms.saturating_add(k.saturating_mul(period_ms))
                }
            }
            Self::DailyUtc { hour, minute } => {
                let offset = i64::from(hour) * 3_600_000 + i64::from(minute) * 60_000;
                let day_start = now_ms.div_euclid(DAY_MS).saturating_mul(DAY_MS);
                let today = day_start.saturating_add(offset);
                if today >= now_ms {
                    today
                } else {
                    today.saturating_add(DAY_MS)
                }
            }
        }
    }

    /// Next firing strictly after `now_ms`, once a firing has happened. `None` = no more.
    pub fn next_after(&self, now_ms: i64) -> Option<i64> {
        match self {
            Self::Once { .. } => None,
            _ => Some(self.first_due(now_ms.saturating_add(1))),
        }
    }
}

/// A job that opens a background ticket when it fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: String,
    pub title: String,
    pub description: String,
    pub workspace: String,
    pub actor_id: String,
    pub brain: TaskBrain,
    pub schedule: Schedule,
}

impl ScheduledJob {
    pub fn validate(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 64
            && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !id_ok {
            return Err("SCHEDULE_BAD_ID: 1-64 chars of [A-Za-z0-9_-]".to_string());
        }
        if self.title.trim().is_empty() || self.description.trim().is_empty() {
            return Err("SCHEDULE_EMPTY_TASK".to_string());
        }
        if self.title.chars().count() > 200 || self.description.chars().count() > 4_000 {
            return Err("SCHEDULE_TEXT_TOO_LONG: title <= 200, description <= 4000 chars".to_string());
        }
        let name_ok = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        if !name_ok(&self.workspace) || !name_ok(&self.actor_id) {
            return Err("SCHEDULE_BAD_NAME: workspace and actor_id are 1-64 chars of [A-Za-z0-9_-]".to_string());
        }
        self.schedule.validate()
    }
}

/// Add or replace a job. Returns its first due time.
pub fn schedule_job(store: &mut DshDomainStore, job: &ScheduledJob, now_ms: i64) -> Result<i64, String> {
    job.validate()?;
    let payload = serde_json::to_string(job).map_err(|e| e.to_string())?;
    let due = job.schedule.first_due(now_ms);
    store.enqueue_effect(TIMER_KIND, &job.id, &payload, due)?;
    Ok(due)
}

/// Remove a job. `true` if it existed.
pub fn cancel_job(store: &DshDomainStore, job_id: &str) -> Result<bool, String> {
    store.cancel_effect(TIMER_KIND, job_id)
}

/// Scheduled jobs with their next due time, soonest first. Rows that do not parse are skipped.
pub fn list_jobs(store: &DshDomainStore) -> Result<Vec<(ScheduledJob, i64)>, String> {
    Ok(store
        .list_effects(TIMER_KIND)?
        .into_iter()
        .filter_map(|r| serde_json::from_str(&r.payload_json).ok().map(|j| (j, r.due_ms)))
        .collect())
}

/// A job that fired: what to open as a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiredJob {
    pub job: ScheduledJob,
    pub due_ms: i64,
    /// Next due time written back, `None` if the job is done.
    pub next_due_ms: Option<i64>,
}

/// Take the jobs due at `now_ms`, write their next due time (or remove one-shot jobs), and
/// return them for the caller to open as tickets. Each row is taken by compare-and-swap on its
/// generation: a concurrent taker gets nothing. A row that does not parse or validate is
/// removed and reported in the error list; a per-row store error is reported there too, and
/// the jobs already taken are still returned.
pub fn take_due_jobs(
    store: &mut DshDomainStore,
    now_ms: i64,
    limit: usize,
) -> Result<(Vec<FiredJob>, Vec<String>), String> {
    let mut fired = Vec::new();
    let mut errors = Vec::new();
    for row in store.claim_due_effects(TIMER_KIND, now_ms, limit, false)? {
        let job = match serde_json::from_str::<ScheduledJob>(&row.payload_json)
            .map_err(|e| e.to_string())
            .and_then(|j| j.validate().map(|()| j))
        {
            Ok(j) => j,
            Err(e) => {
                errors.push(format!("{}: bad job removed: {e}", row.effect_key));
                if let Err(e) = store.take_claimed_effect(TIMER_KIND, &row.effect_key, row.generation, now_ms, None) {
                    errors.push(format!("{}: {e}", row.effect_key));
                }
                continue;
            }
        };
        let next_due_ms = job.schedule.next_after(now_ms);
        match store.take_claimed_effect(TIMER_KIND, &row.effect_key, row.generation, now_ms, next_due_ms) {
            Ok(true) => fired.push(FiredJob { job, due_ms: row.due_ms, next_due_ms }),
            Ok(false) => {} // another taker won this slot
            Err(e) => errors.push(format!("{}: {e}", row.effect_key)),
        }
    }
    Ok((fired, errors))
}

/// Retry a job whose ticket could not be opened, [`RETRY_OPEN_MS`] from now. For a recurring
/// job this replaces its next due time with an earlier one; the schedule resumes after.
pub fn retry_later(store: &mut DshDomainStore, job: &ScheduledJob, now_ms: i64) -> Result<(), String> {
    let payload = serde_json::to_string(job).map_err(|e| e.to_string())?;
    store
        .enqueue_effect(TIMER_KIND, &job.id, &payload, now_ms.saturating_add(RETRY_OPEN_MS))
        .map(|_| ())
}

/// Owner HTTP API, behind the same auth gate as the rest of the API:
/// `GET /api/v1/schedules`, `POST /api/v1/schedules` (body: a [`ScheduledJob`]),
/// `POST /api/v1/schedules/cancel` (body: `{"id": "..."}`). `None` if the route is not ours.
pub fn handle_schedules_http(
    first_line: &str,
    body: &str,
    sqlite_path: &std::path::Path,
) -> Option<(&'static str, String)> {
    let mut parts = first_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let path = path.split('?').next().unwrap_or("");
    let is_get = method == "GET" && path == "/api/v1/schedules";
    let is_cancel = method == "POST" && path == "/api/v1/schedules/cancel";
    let is_add = method == "POST" && path == "/api/v1/schedules";
    if !(is_get || is_cancel || is_add) {
        return None;
    }
    const BAD: &str = "HTTP/1.1 400 Bad Request";
    const FAIL: &str = "HTTP/1.1 500 Internal Server Error";
    const OK: &str = "HTTP/1.1 200 OK";
    let err = |status: &'static str, e: &str| {
        Some((status, serde_json::json!({"status": "error", "error": e}).to_string()))
    };
    let mut store = match DshDomainStore::open(sqlite_path) {
        Ok(s) => s,
        Err(e) => return err(FAIL, &e),
    };
    if is_get {
        return match list_jobs(&store) {
            Ok(jobs) => {
                let rows: Vec<_> = jobs
                    .into_iter()
                    .map(|(job, due)| serde_json::json!({"job": job, "next_due_ms": due}))
                    .collect();
                Some((OK, serde_json::json!({"status": "ok", "schedules": rows}).to_string()))
            }
            Err(e) => err(FAIL, &e),
        };
    }
    if is_cancel {
        let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        let Some(id) = v.get("id").and_then(|x| x.as_str()) else {
            return err(BAD, "thiếu id");
        };
        return match cancel_job(&store, id) {
            Ok(removed) => Some((OK, serde_json::json!({"status": "ok", "removed": removed}).to_string())),
            Err(e) => err(FAIL, &e),
        };
    }
    let job: ScheduledJob = match serde_json::from_str(body) {
        Ok(j) => j,
        Err(e) => return err(BAD, &format!("job không hợp lệ: {e}")),
    };
    match schedule_job(&mut store, &job, crate::dsh_store::now_epoch_ms()) {
        Ok(due) => Some((OK, serde_json::json!({"status": "ok", "id": job.id, "next_due_ms": due}).to_string())),
        Err(e) if e.starts_with("SCHEDULE_") => err(BAD, &e),
        Err(e) => err(FAIL, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn every_and_daily_due_times() {
        let every = Schedule::Every { start_ms: 1_000, period_ms: 10 * MIN };
        assert_eq!(every.first_due(0), 1_000);
        assert_eq!(every.first_due(1_000), 1_000);
        assert_eq!(every.first_due(1_001), 1_000 + 10 * MIN);
        // After long downtime: one firing, next is the first slot after now.
        let now = 1_000 + 55 * MIN;
        assert_eq!(every.next_after(now), Some(1_000 + 60 * MIN));

        let daily = Schedule::DailyUtc { hour: 2, minute: 30 };
        let day = 20_000 * DAY_MS;
        assert_eq!(daily.first_due(day), day + 150 * MIN);
        assert_eq!(daily.first_due(day + 150 * MIN), day + 150 * MIN);
        assert_eq!(daily.next_after(day + 150 * MIN), Some(day + DAY_MS + 150 * MIN));

        let once = Schedule::Once { at_ms: 5 };
        assert_eq!(once.first_due(100), 5, "a past one-shot fires at once");
        assert_eq!(once.next_after(100), None);
    }

    #[test]
    fn huge_values_are_rejected_and_never_panic() {
        let big = Schedule::Every { start_ms: 1, period_ms: i64::MAX };
        assert!(big.validate().unwrap_err().starts_with("SCHEDULE_PERIOD_TOO_LONG"));
        let _ = big.first_due(i64::MAX - 5);
        let _ = big.next_after(i64::MAX);
        let _ = Schedule::DailyUtc { hour: 23, minute: 59 }.next_after(i64::MAX);
        assert!(Schedule::Once { at_ms: i64::MAX }.validate().is_err());
    }

    #[test]
    fn two_stores_on_one_file_fire_a_slot_once() {
        let db = std::env::temp_dir().join(format!(
            "vivy_sched_race_{}_{}.sqlite3",
            std::process::id(),
            crate::dsh_store::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&db);
        let mut a = DshDomainStore::open(&db).unwrap();
        let mut b = DshDomainStore::open(&db).unwrap();
        let job = ScheduledJob {
            id: "race".into(),
            title: "t".into(),
            description: "d".into(),
            workspace: "w".into(),
            actor_id: "a".into(),
            brain: TaskBrain::Api,
            schedule: Schedule::Every { start_ms: 1_000, period_ms: MIN_PERIOD_MS },
        };
        schedule_job(&mut a, &job, 0).unwrap();
        // Both claim the same due row, then both try to take it: only one wins.
        let ra = a.claim_due_effects(TIMER_KIND, 2_000, 8, false).unwrap();
        let rb = b.claim_due_effects(TIMER_KIND, 2_000, 8, false).unwrap();
        assert_eq!((ra.len(), rb.len()), (1, 1));
        let next = Some(1_000 + MIN_PERIOD_MS);
        let wa = a.take_claimed_effect(TIMER_KIND, "race", ra[0].generation, 2_000, next).unwrap();
        let wb = b.take_claimed_effect(TIMER_KIND, "race", rb[0].generation, 2_000, next).unwrap();
        assert!(wa ^ wb, "exactly one taker wins");
        assert!(take_due_jobs(&mut b, 2_000, 8).unwrap().0.is_empty(), "slot already taken");
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn validation_rejects_bad_jobs() {
        let mut job = ScheduledJob {
            id: "daily-report".into(),
            title: "Báo cáo ngày".into(),
            description: "Tổng hợp việc đã xong".into(),
            workspace: "workspace_ops".into(),
            actor_id: "scheduler".into(),
            brain: TaskBrain::Api,
            schedule: Schedule::DailyUtc { hour: 1, minute: 0 },
        };
        assert!(job.validate().is_ok());
        job.workspace = "../etc".into();
        assert!(job.validate().unwrap_err().starts_with("SCHEDULE_BAD_NAME"));
        job.workspace = "workspace_ops".into();
        job.schedule = Schedule::Every { start_ms: 1, period_ms: 1_000 };
        assert!(job.validate().unwrap_err().starts_with("SCHEDULE_PERIOD_TOO_SHORT"));
        job.schedule = Schedule::DailyUtc { hour: 24, minute: 0 };
        assert!(job.validate().is_err());
        job.schedule = Schedule::Once { at_ms: 10 };
        job.id = "bad id; drop".into();
        assert!(job.validate().unwrap_err().starts_with("SCHEDULE_BAD_ID"));
        job.id = "ok".into();
        job.title = "  ".into();
        assert_eq!(job.validate().unwrap_err(), "SCHEDULE_EMPTY_TASK");
    }

    #[test]
    fn http_add_list_cancel_and_reject() {
        let db = std::env::temp_dir().join(format!(
            "vivy_sched_http_{}_{}.sqlite3",
            std::process::id(),
            crate::dsh_store::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&db);
        let _ = DshDomainStore::open(&db).unwrap();
        let body = r#"{"id":"daily","title":"Báo cáo","description":"Tổng hợp","workspace":"workspace_ops","actor_id":"owner","brain":"api","schedule":{"type":"daily_utc","hour":1,"minute":30}}"#;
        let (s, j) = handle_schedules_http("POST /api/v1/schedules HTTP/1.1", body, &db).unwrap();
        assert_eq!(s, "HTTP/1.1 200 OK", "{j}");
        let (_, j) = handle_schedules_http("GET /api/v1/schedules HTTP/1.1", "", &db).unwrap();
        assert!(j.contains("\"daily\""), "{j}");
        let bad = body.replace("\"minute\":30", "\"minute\":99");
        let (s, _) = handle_schedules_http("POST /api/v1/schedules HTTP/1.1", &bad, &db).unwrap();
        assert_eq!(s, "HTTP/1.1 400 Bad Request");
        let (s, _) = handle_schedules_http("POST /api/v1/schedules HTTP/1.1", "{oops", &db).unwrap();
        assert_eq!(s, "HTTP/1.1 400 Bad Request");
        let (_, j) = handle_schedules_http("POST /api/v1/schedules/cancel HTTP/1.1", r#"{"id":"daily"}"#, &db).unwrap();
        assert!(j.contains("\"removed\":true"), "{j}");
        assert!(handle_schedules_http("GET /api/v1/other HTTP/1.1", "", &db).is_none());
        assert!(handle_schedules_http("GET /api/v1/schedulesX HTTP/1.1", "", &db).is_none());
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn due_jobs_fire_once_and_reschedule_in_the_store() {
        let db = std::env::temp_dir().join(format!(
            "vivy_sched_{}_{}.sqlite3",
            std::process::id(),
            crate::dsh_store::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&db);
        let mut store = DshDomainStore::open(&db).unwrap();
        let mk = |id: &str, schedule| ScheduledJob {
            id: id.into(),
            title: format!("job {id}"),
            description: "làm việc định kỳ".into(),
            workspace: "workspace_ops".into(),
            actor_id: "scheduler".into(),
            brain: TaskBrain::Api,
            schedule,
        };
        let t0 = 10 * MIN;
        assert_eq!(schedule_job(&mut store, &mk("rec", Schedule::Every { start_ms: t0, period_ms: 5 * MIN }), 0).unwrap(), t0);
        assert_eq!(schedule_job(&mut store, &mk("one", Schedule::Once { at_ms: t0 + MIN }), 0).unwrap(), t0 + MIN);

        let (f, e) = take_due_jobs(&mut store, t0 - 1, 8).unwrap();
        assert!(f.is_empty() && e.is_empty(), "nothing before its time");

        let (f, _) = take_due_jobs(&mut store, t0 + 2 * MIN, 8).unwrap();
        let ids: Vec<_> = f.iter().map(|j| j.job.id.as_str()).collect();
        assert_eq!(ids, vec!["rec", "one"]);
        assert_eq!(f[0].next_due_ms, Some(t0 + 5 * MIN));
        assert_eq!(f[1].next_due_ms, None);

        let (f, _) = take_due_jobs(&mut store, t0 + 3 * MIN, 8).unwrap();
        assert!(f.is_empty(), "a job fires once per slot; the one-shot is gone");

        let (f, _) = take_due_jobs(&mut store, t0 + 60 * MIN, 8).unwrap();
        assert_eq!(f.len(), 1, "one firing after downtime, not a storm");
        assert_eq!(f[0].next_due_ms, Some(t0 + 65 * MIN));

        let jobs = list_jobs(&store).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].0.id.as_str(), jobs[0].1), ("rec", t0 + 65 * MIN));
        assert!(cancel_job(&store, "rec").unwrap());
        assert!(!cancel_job(&store, "rec").unwrap());
        assert!(take_due_jobs(&mut store, t0 + 999 * MIN, 8).unwrap().0.is_empty());
        let _ = std::fs::remove_file(&db);
    }
}
