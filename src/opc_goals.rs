//! Muc tieu dai han -> Ke hoach -> Nhiem vu cho Vivy OPC Desktop.
//!
//! Bang `opc_goal`, `opc_plan`, `opc_task` nam chung file `memory/dsh_state.sqlite3`.
//! Nhiem vu co the gan `ticket_id` (DshTicket) khi giao cho agent; khi ticket ket thuc,
//! `tree()` tu dong chuyen nhiem vu sang `done`.
//!
//! HTTP (sau gatekeeper xac thuc trong `main.rs`):
//! - `GET  /api/v1/opc/tree`
//! - `POST /api/v1/opc/goals`        `{title, deadline?}`
//! - `POST /api/v1/opc/plans`        `{goal_id, title}`
//! - `POST /api/v1/opc/tasks`        `{plan_id, title, due?}`
//! - `POST /api/v1/opc/tasks/status` `{id, status: todo|running|done}`
//! - `POST /api/v1/opc/assign`       `{task_id}` (xu ly trong `main.rs` vi can worker pool)

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_DB: &str = "memory/dsh_state.sqlite3";

const SCHEMA: &str = "
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS opc_goal (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    deadline TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    created_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS opc_plan (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    goal_id INTEGER NOT NULL REFERENCES opc_goal(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    created_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_opc_plan_goal ON opc_plan(goal_id);
CREATE TABLE IF NOT EXISTS opc_task (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plan_id INTEGER NOT NULL REFERENCES opc_plan(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','running','done')),
    due TEXT,
    ticket_id TEXT,
    updated_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_opc_task_plan ON opc_task(plan_id);
";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OpcTask {
    pub id: i64,
    pub plan_id: i64,
    pub title: String,
    pub status: String,
    pub due: Option<String>,
    pub ticket_id: Option<String>,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OpcPlan {
    pub id: i64,
    pub goal_id: i64,
    pub title: String,
    pub tasks: Vec<OpcTask>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OpcGoal {
    pub id: i64,
    pub title: String,
    pub deadline: Option<String>,
    pub status: String,
    pub plans: Vec<OpcPlan>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn open(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path).map_err(err)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(err)?;
    init(&conn)?;
    Ok(conn)
}

pub fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(SCHEMA).map_err(err)
}

fn clean(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(300).collect())
    }
}

pub fn add_goal(conn: &Connection, title: &str, deadline: Option<&str>) -> Result<i64, String> {
    let title = clean(title).ok_or("title rỗng")?;
    conn.execute(
        "INSERT INTO opc_goal (title, deadline, created_ms) VALUES (?1, ?2, ?3)",
        params![title, deadline.and_then(clean), crate::now_epoch_ms()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn add_plan(conn: &Connection, goal_id: i64, title: &str) -> Result<i64, String> {
    let title = clean(title).ok_or("title rỗng")?;
    conn.execute(
        "INSERT INTO opc_plan (goal_id, title, created_ms) VALUES (?1, ?2, ?3)",
        params![goal_id, title, crate::now_epoch_ms()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn add_task(conn: &Connection, plan_id: i64, title: &str, due: Option<&str>) -> Result<i64, String> {
    let title = clean(title).ok_or("title rỗng")?;
    conn.execute(
        "INSERT INTO opc_task (plan_id, title, due, updated_ms) VALUES (?1, ?2, ?3, ?4)",
        params![plan_id, title, due.and_then(clean), crate::now_epoch_ms()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn set_task_status(conn: &Connection, id: i64, status: &str) -> Result<(), String> {
    if !matches!(status, "todo" | "running" | "done") {
        return Err(format!("status không hợp lệ: {status}"));
    }
    let n = conn
        .execute(
            "UPDATE opc_task SET status = ?1, updated_ms = ?2 WHERE id = ?3",
            params![status, crate::now_epoch_ms(), id],
        )
        .map_err(err)?;
    if n == 0 {
        return Err(format!("không có nhiệm vụ id={id}"));
    }
    Ok(())
}

pub fn get_task_title(conn: &Connection, id: i64) -> Result<Option<String>, String> {
    conn.query_row("SELECT title FROM opc_task WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(err)
}

pub fn link_ticket(conn: &Connection, id: i64, ticket_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE opc_task SET ticket_id = ?1, status = 'running', updated_ms = ?2 WHERE id = ?3",
        params![ticket_id, crate::now_epoch_ms(), id],
    )
    .map_err(err)?;
    Ok(())
}

/// Quyet dinh cho `POST /api/v1/opc/assign`: co tao ticket moi hay khong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignDecision {
    /// Nhiem vu da co ticket con mo: khong tao ticket moi, tra 409 kem id cu.
    AlreadyAssigned(String),
    /// Chua co ticket, ticket cu da dong, hoac id cu khong con trong store: tao ticket moi.
    CreateNew,
}

/// `ticket_open(id)` tra `Ok(true)` neu ticket con mo, `Ok(false)` neu da dong hoac khong co.
/// Loi doc store duoc tra ra ngoai (khong tu y tao ticket trung).
pub fn decide_assign(
    conn: &Connection,
    task_id: i64,
    ticket_open: impl Fn(&str) -> Result<bool, String>,
) -> Result<AssignDecision, String> {
    let existing: Option<String> = conn
        .query_row("SELECT ticket_id FROM opc_task WHERE id = ?1", [task_id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .flatten();
    match existing {
        Some(tid) if ticket_open(&tid)? => Ok(AssignDecision::AlreadyAssigned(tid)),
        _ => Ok(AssignDecision::CreateNew),
    }
}

/// Ket qua cua [`assign_once`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignOutcome {
    /// Nhiem vu da co ticket con mo (khong tao moi).
    AlreadyAssigned(String),
    /// Ticket moi vua tao va da gan vao nhiem vu.
    Created(String),
}

/// Khoa chung cho moi lan giao: quyet dinh, tao ticket va gan id phai la mot buoc,
/// neu khong N yeu cau cung luc deu thay "chua co ticket" va tao N ticket.
static ASSIGN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Giao nhiem vu cho agent dung mot lan: [`decide_assign`], `create()` (tao ticket, tra id),
/// roi [`link_ticket`], tat ca duoi mot khoa. Gan that bai thi tra loi kem id ticket da tao.
pub fn assign_once(
    conn: &Connection,
    task_id: i64,
    ticket_open: impl Fn(&str) -> Result<bool, String>,
    create: impl FnOnce() -> Result<String, String>,
) -> Result<AssignOutcome, String> {
    let _guard = ASSIGN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match decide_assign(conn, task_id, ticket_open)? {
        AssignDecision::AlreadyAssigned(tid) => Ok(AssignOutcome::AlreadyAssigned(tid)),
        AssignDecision::CreateNew => {
            let tid = create()?;
            link_ticket(conn, task_id, &tid)
                .map_err(|e| format!("ticket {tid} da tao nhung chua gan duoc: {e}"))?;
            Ok(AssignOutcome::Created(tid))
        }
    }
}

/// Trang thai nhiem vu khi ticket da dong voi `outcome`: bi bo (`dropped`, gom ca loi vinh vien
/// cua worker) thi ve `todo` de giao lai; con lai la `done`.
pub fn task_status_for_ticket_end(outcome: &str) -> &'static str {
    if outcome == "dropped" {
        "todo"
    } else {
        "done"
    }
}

/// Toan bo cay. `ticket_end` tra `Some(outcome)` khi ticket da ket thuc, `None` khi con mo.
pub fn tree_with(conn: &Connection, ticket_end: impl Fn(&str) -> Option<String>) -> Result<Vec<OpcGoal>, String> {
    // Dong bo trang thai ticket -> nhiem vu
    let running: Vec<(i64, String)> = {
        let mut st = conn
            .prepare("SELECT id, ticket_id FROM opc_task WHERE status = 'running' AND ticket_id IS NOT NULL")
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, tid) in running {
        if let Some(outcome) = ticket_end(&tid) {
            set_task_status(conn, id, task_status_for_ticket_end(&outcome))?;
        }
    }

    let mut goals: Vec<OpcGoal> = {
        let mut st = conn
            .prepare("SELECT id, title, deadline, status FROM opc_goal ORDER BY id")
            .map_err(err)?;
        let rows = st
            .query_map([], |r| {
                Ok(OpcGoal { id: r.get(0)?, title: r.get(1)?, deadline: r.get(2)?, status: r.get(3)?, plans: Vec::new() })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let plans: Vec<OpcPlan> = {
        let mut st = conn.prepare("SELECT id, goal_id, title FROM opc_plan ORDER BY id").map_err(err)?;
        let rows = st
            .query_map([], |r| Ok(OpcPlan { id: r.get(0)?, goal_id: r.get(1)?, title: r.get(2)?, tasks: Vec::new() }))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let tasks: Vec<OpcTask> = {
        let mut st = conn
            .prepare("SELECT id, plan_id, title, status, due, ticket_id, updated_ms FROM opc_task ORDER BY id")
            .map_err(err)?;
        let rows = st
            .query_map([], |r| {
                Ok(OpcTask {
                    id: r.get(0)?,
                    plan_id: r.get(1)?,
                    title: r.get(2)?,
                    status: r.get(3)?,
                    due: r.get(4)?,
                    ticket_id: r.get(5)?,
                    updated_ms: r.get(6)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut plans = plans;
    for t in tasks {
        if let Some(p) = plans.iter_mut().find(|p| p.id == t.plan_id) {
            p.tasks.push(t);
        }
    }
    for p in plans {
        if let Some(g) = goals.iter_mut().find(|g| g.id == p.goal_id) {
            g.plans.push(p);
        }
    }
    Ok(goals)
}

fn ticket_end_in_store(db_path: &Path, ticket_id: &str) -> Option<String> {
    crate::dsh_store::DshDomainStore::open(db_path)
        .ok()
        .and_then(|s| s.get_ticket(ticket_id).ok().flatten())
        .and_then(|t| t.ended)
        .map(|e| e.outcome)
}

fn ok_json(v: serde_json::Value) -> (&'static str, String) {
    ("HTTP/1.1 200 OK", v.to_string())
}

fn bad(msg: &str) -> (&'static str, String) {
    ("HTTP/1.1 400 Bad Request", serde_json::json!({"status": "error", "error": msg}).to_string())
}

/// Bo dinh tuyen `/api/v1/opc/*` (tru `/assign`). Tra `None` neu khong phai route cua module nay.
pub fn handle_http(first_line: &str, body: &str, db_path: &Path) -> Option<(&'static str, String)> {
    let mut it = first_line.split_whitespace();
    let method = it.next()?;
    let path = it.next()?.split('?').next()?;
    if !path.starts_with("/api/v1/opc/") {
        return None;
    }
    let conn = match open(db_path) {
        Ok(c) => c,
        Err(e) => return Some(("HTTP/1.1 500 Internal Server Error", serde_json::json!({"status":"error","error":e}).to_string())),
    };
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|_| serde_json::json!({}));
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let n = |k: &str| v.get(k).and_then(|x| x.as_i64());

    let res: Result<serde_json::Value, String> = match (method, path) {
        ("GET", "/api/v1/opc/tree") => tree_with(&conn, |tid| ticket_end_in_store(db_path, tid))
            .map(|g| serde_json::json!({"status": "ok", "goals": g})),
        ("POST", "/api/v1/opc/goals") => {
            let dl = s("deadline");
            add_goal(&conn, &s("title"), Some(dl.as_str())).map(|id| serde_json::json!({"status": "ok", "id": id}))
        }
        ("POST", "/api/v1/opc/plans") => match n("goal_id") {
            Some(gid) => add_plan(&conn, gid, &s("title")).map(|id| serde_json::json!({"status": "ok", "id": id})),
            None => return Some(bad("thiếu goal_id")),
        },
        ("POST", "/api/v1/opc/tasks") => match n("plan_id") {
            Some(pid) => {
                let due = s("due");
                add_task(&conn, pid, &s("title"), Some(due.as_str())).map(|id| serde_json::json!({"status": "ok", "id": id}))
            }
            None => return Some(bad("thiếu plan_id")),
        },
        ("POST", "/api/v1/opc/tasks/status") => match n("id") {
            Some(id) => set_task_status(&conn, id, &s("status")).map(|_| serde_json::json!({"status": "ok"})),
            None => return Some(bad("thiếu id")),
        },
        _ => return None,
    };
    Some(match res {
        Ok(j) => ok_json(j),
        Err(e) => bad(&e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        init(&c).unwrap();
        c
    }

    #[test]
    fn parallel_assigns_create_one_ticket() {
        let dir = std::env::temp_dir().join(format!("opc_assign_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("opc.sqlite3");
        let c = open(&db).unwrap();
        let g = add_goal(&c, "g", None).unwrap();
        let p = add_plan(&c, g, "p").unwrap();
        let t = add_task(&c, p, "t", None).unwrap();
        drop(c);
        let created = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let db = db.clone();
                let created = created.clone();
                std::thread::spawn(move || {
                    let c = open(&db).unwrap();
                    assign_once(&c, t, |_| Ok(true), || {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        created.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        Ok(format!("TKT_{i}"))
                    })
                    .unwrap()
                })
            })
            .collect();
        let outs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(created.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(outs.iter().filter(|o| matches!(o, AssignOutcome::Created(_))).count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tree_roundtrip_and_status() {
        let c = mem();
        let g = add_goal(&c, "Giao diện mới", Some("2026-12-15")).unwrap();
        let p = add_plan(&c, g, "Dữ liệu và API").unwrap();
        let t1 = add_task(&c, p, "Viết bảng", None).unwrap();
        let _t2 = add_task(&c, p, "Thêm API", Some("2026-12-02")).unwrap();
        set_task_status(&c, t1, "done").unwrap();
        let tree = tree_with(&c, |_| None).unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].plans[0].tasks.len(), 2);
        assert_eq!(tree[0].plans[0].tasks[0].status, "done");
        assert_eq!(tree[0].plans[0].tasks[1].due.as_deref(), Some("2026-12-02"));
    }

    #[test]
    fn rejects_bad_input() {
        let c = mem();
        assert!(add_goal(&c, "   ", None).is_err());
        let g = add_goal(&c, "G", None).unwrap();
        let p = add_plan(&c, g, "P").unwrap();
        let t = add_task(&c, p, "T", None).unwrap();
        assert!(set_task_status(&c, t, "xong").is_err());
        assert!(set_task_status(&c, 9999, "done").is_err());
        assert!(add_plan(&c, 9999, "mồ côi").is_err(), "foreign key phải chặn plan không có goal");
    }

    #[test]
    fn ended_ticket_marks_task_done() {
        let c = mem();
        let g = add_goal(&c, "G", None).unwrap();
        let p = add_plan(&c, g, "P").unwrap();
        let t = add_task(&c, p, "Giao agent", None).unwrap();
        link_ticket(&c, t, "tkt-1").unwrap();
        let tree = tree_with(&c, |tid| (tid == "tkt-1").then(|| "completed".to_string())).unwrap();
        assert_eq!(tree[0].plans[0].tasks[0].status, "done");
    }

    #[test]
    fn dropped_ticket_returns_task_to_todo_and_allows_reassign() {
        let c = mem();
        let g = add_goal(&c, "G", None).unwrap();
        let p = add_plan(&c, g, "P").unwrap();
        let t = add_task(&c, p, "Giao agent", None).unwrap();
        link_ticket(&c, t, "tkt-fail").unwrap();
        let tree = tree_with(&c, |_| Some("dropped".to_string())).unwrap();
        assert_eq!(tree[0].plans[0].tasks[0].status, "todo", "loi vinh vien khong duoc ghi la xong");
        assert_eq!(tree[0].plans[0].tasks[0].ticket_id.as_deref(), Some("tkt-fail"));
        assert_eq!(decide_assign(&c, t, |_| Ok(false)).unwrap(), AssignDecision::CreateNew);
    }

    fn one_task(c: &Connection) -> i64 {
        let g = add_goal(c, "G", None).unwrap();
        let p = add_plan(c, g, "P").unwrap();
        add_task(c, p, "Giao agent", None).unwrap()
    }

    #[test]
    fn assign_open_ticket_is_not_reused() {
        let c = mem();
        let t = one_task(&c);
        link_ticket(&c, t, "tkt-open").unwrap();
        let d = decide_assign(&c, t, |tid| Ok(tid == "tkt-open")).unwrap();
        assert_eq!(d, AssignDecision::AlreadyAssigned("tkt-open".to_string()));
    }

    #[test]
    fn assign_closed_or_missing_ticket_creates_new() {
        let c = mem();
        let t = one_task(&c);
        link_ticket(&c, t, "tkt-closed").unwrap();
        // Ticket da dong, hoac khong con trong store: closure tra false.
        assert_eq!(decide_assign(&c, t, |_| Ok(false)).unwrap(), AssignDecision::CreateNew);
        // Loi doc store khong duoc bien thanh ticket moi.
        assert!(decide_assign(&c, t, |_| Err("store hỏng".to_string())).is_err());
    }

    #[test]
    fn assign_without_prior_ticket_creates_new() {
        let c = mem();
        let t = one_task(&c);
        let d = decide_assign(&c, t, |_| panic!("không có ticket thì không được tra store")).unwrap();
        assert_eq!(d, AssignDecision::CreateNew);
    }

    #[test]
    fn http_router() {
        let dir = std::env::temp_dir().join(format!("opc_goals_test_{}.sqlite3", crate::now_epoch_ms()));
        let (st, body) = handle_http("POST /api/v1/opc/goals HTTP/1.1", r#"{"title":"G1"}"#, &dir).unwrap();
        assert!(st.contains("200"), "{body}");
        let (st, body) = handle_http("GET /api/v1/opc/tree HTTP/1.1", "", &dir).unwrap();
        assert!(st.contains("200") && body.contains("G1"), "{body}");
        assert!(handle_http("POST /api/v1/opc/plans HTTP/1.1", "{}", &dir).unwrap().0.contains("400"));
        assert!(handle_http("GET /api/v1/dsh/tickets HTTP/1.1", "", &dir).is_none());
        let _ = std::fs::remove_file(&dir);
    }
}
