//! Three-layer ticket report and owner feedback (always-on spec, section 7, step 10).
//!
//! 1. **Result:** `Pass` / `Exception` / still running, with a link to the product (worktree).
//! 2. **Trace:** runs, corrective retries and their root causes, questions Vivy answered, the
//!    last audit / worker summary.
//! 3. **Feedback:** the owner's score (1-5) and note. Stored on the ticket as a context-only
//!    input (it never wakes the worker) and turned into a lesson in `dsh_distilled_lesson`
//!    (origin `human`), next to the distilled playbooks.
//!
//! Everything is read from the ticket itself, so the report is the same wherever it is shown.

use crate::dsh_store::{
    DistilledLessonRowSpec, DshAssignmentState, DshDomainStore, DshTicket,
};
use crate::self_correction::CORRECTIVE_DELTA_KIND;
use crate::worker_question::VIVY_REPLY_KIND;
use serde::{Deserialize, Serialize};

/// `DshTicketInput.kind` of the owner's feedback.
pub const OWNER_FEEDBACK_KIND: &str = "owner_feedback";

/// Layer 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportResult {
    /// Closed as completed (the Audit Gate passed when there is a contract).
    Pass,
    /// Waiting for the owner (breaker tripped, Red question) or closed without completion.
    Exception,
    /// Still being worked on.
    InProgress,
    /// Closed by a stop (by the owner or the executor), nothing waits on anyone.
    Stopped,
}

/// Layer 2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTrace {
    pub runs: usize,
    pub corrective_retries: usize,
    pub root_causes: Vec<String>,
    pub vivy_answers: usize,
    pub last_summary: String,
}

/// Layer 3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerFeedback {
    pub score: u8,
    pub note: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketReport {
    pub ticket_id: String,
    pub title: String,
    pub result: ReportResult,
    /// Where the product is (the ticket's worktree), if any.
    pub artifact: Option<String>,
    pub trace: ReportTrace,
    pub feedback: Vec<OwnerFeedback>,
}

fn feedback_text(score: u8, note: &str) -> String {
    format!("[Owner Feedback {score}/5]: {}", note.trim())
}

fn parse_feedback(text: &str, at_ms: i64) -> Option<OwnerFeedback> {
    let rest = text.strip_prefix("[Owner Feedback ")?;
    let (score, note) = rest.split_once("/5]:")?;
    Some(OwnerFeedback { score: score.trim().parse().ok()?, note: note.trim().to_string(), at_ms })
}

/// Build the report from the ticket.
pub fn build_report(ticket: &DshTicket) -> TicketReport {
    let last_report = ticket.assignments.iter().rev().find_map(|a| a.report.as_ref());
    let result = match (&ticket.ended, last_report) {
        (Some(end), _) if end.outcome == "completed" => ReportResult::Pass,
        (Some(end), _) if end.outcome == "stopped" => ReportResult::Stopped,
        (Some(_), _) => ReportResult::Exception,
        (None, _) if ticket.is_waiting_for_human() => ReportResult::Exception,
        (None, _) => ReportResult::InProgress,
    };
    let deltas: Vec<&str> = ticket
        .inputs
        .iter()
        .filter(|i| i.kind == CORRECTIVE_DELTA_KIND)
        .map(|i| i.text.as_str())
        .collect();
    let root_causes = deltas
        .iter()
        .filter_map(|t| t.split("Gốc lỗi: ").nth(1))
        .map(|rest| rest.lines().next().unwrap_or("").trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    let trace = ReportTrace {
        runs: ticket
            .assignments
            .iter()
            .filter(|a| a.state != DshAssignmentState::Pending)
            .count(),
        corrective_retries: deltas.len(),
        root_causes,
        vivy_answers: ticket.inputs.iter().filter(|i| i.kind == VIVY_REPLY_KIND).count(),
        last_summary: last_report.map(|r| r.summary.clone()).unwrap_or_default(),
    };
    let feedback = ticket
        .inputs
        .iter()
        .filter(|i| i.kind == OWNER_FEEDBACK_KIND)
        .filter_map(|i| parse_feedback(&i.text, i.at_ms))
        .collect();
    TicketReport {
        ticket_id: ticket.id.clone(),
        title: ticket.title.clone(),
        result,
        artifact: ticket.worktree_dir.clone(),
        trace,
        feedback,
    }
}

impl TicketReport {
    /// The three layers as one message for the owner (no ticket codes in it).
    pub fn owner_text(&self) -> String {
        let head = match self.result {
            ReportResult::Pass => "✅ Xong",
            ReportResult::Exception => "⚠️ Cần @OWNER@ xem",
            ReportResult::InProgress => "⏳ Đang làm",
            ReportResult::Stopped => "⏹️ Đã dừng",
        };
        let causes = if self.trace.root_causes.is_empty() {
            String::new()
        } else {
            format!(" (gốc lỗi: {})", self.trace.root_causes.join(", "))
        };
        let summary: String = self.trace.last_summary.chars().take(600).collect();
        let feedback = match self.feedback.last() {
            Some(f) => format!("Đã có phản hồi {}/5: {}", f.score, f.note),
            None => "@OWNER@ chấm điểm 1-5 kèm ghi chú để em rút bài học.".to_string(),
        };
        format!(
            "{head}: **{}**\n• Kết quả: {}\n• Dấu vết: {} lượt chạy, {} lần tự sửa{}, {} câu Vivy tự trả lời\n• Phản hồi: {}",
            self.title,
            if summary.trim().is_empty() { "(chưa có tóm tắt)".to_string() } else { summary },
            self.trace.runs,
            self.trace.corrective_retries,
            causes,
            self.trace.vivy_answers,
            feedback,
        )
    }
}

/// Record the owner's feedback on a ticket and turn it into a lesson. Score 1-5, note required.
pub fn record_feedback(
    store: &mut DshDomainStore,
    ticket_id: &str,
    score: u8,
    note: &str,
    now_ms: i64,
) -> Result<TicketReport, String> {
    if !(1..=5).contains(&score) {
        return Err("FEEDBACK_BAD_SCORE: 1-5".to_string());
    }
    let note = note.trim();
    if note.is_empty() || note.chars().count() > 2_000 {
        return Err("FEEDBACK_BAD_NOTE: 1-2000 chars".to_string());
    }
    // A pasted key must not reach the ticket, the lesson or the recall index.
    let note = crate::audit_gate::redact_secrets(note);
    let note = note.as_str();
    let ticket = store.add_context_input(ticket_id, OWNER_FEEDBACK_KIND, &feedback_text(score, note), now_ms)?;
    let report = build_report(&ticket);
    let lesson_id = format!("fb_{}_{}", ticket.id, now_ms);
    // One lesson per feedback: a later one never replaces (and orphans) an earlier one.
    let tag = format!("owner_feedback:{}:{}", ticket.id, now_ms);
    let title = format!("Phản hồi của chủ sở hữu: {}", ticket.title);
    let body = format!(
        "Việc \"{}\" ({:?}) được chấm {score}/5. Ghi chú của chủ sở hữu: {note}",
        ticket.title, report.result
    );
    // Only the owner's own words go into a lesson tagged `human` (no worker text).
    let value = serde_json::json!({
        "ticket_id": ticket.id,
        "result": report.result,
        "score": score,
        "note": note,
    })
    .to_string();
    store.save_distilled_lesson(DistilledLessonRowSpec {
        lesson_id: &lesson_id,
        source_ticket_id: &ticket.id,
        skill_tag: &tag,
        domain_scope: &ticket.mandate.scope,
        status: "owner_feedback",
        baseline_rounds: report.trace.runs,
        candidate_rounds: report.trace.runs,
        baseline_tokens: 0,
        candidate_tokens: 0,
        verify_exit_code: if report.result == ReportResult::Pass { 0 } else { 1 },
        vskill_id: 0,
        fts_title: &title,
        fts_verified_body: Some(&body),
        created_ms: now_ms,
        value_json: &value,
    })?;
    // The lesson is the owner's word, whatever the trajectory's origin was.
    store.tag_memory_origin("playbook", &lesson_id, "human", Some(&ticket.id))?;
    Ok(report)
}

/// Owner HTTP API, behind the same auth gate as the rest of the API:
/// `GET /api/v1/dsh/report?ticket=<id>` and `POST /api/v1/dsh/feedback`
/// (body `{"ticket_id": "...", "score": 1-5, "note": "..."}`).
pub fn handle_report_http(
    first_line: &str,
    body: &str,
    sqlite_path: &std::path::Path,
) -> Option<(&'static str, String)> {
    let mut parts = first_line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let is_report = method == "GET" && path == "/api/v1/dsh/report";
    let is_feedback = method == "POST" && path == "/api/v1/dsh/feedback";
    if !(is_report || is_feedback) {
        return None;
    }
    const BAD: &str = "HTTP/1.1 400 Bad Request";
    const MISSING: &str = "HTTP/1.1 404 Not Found";
    const FAIL: &str = "HTTP/1.1 500 Internal Server Error";
    const OK: &str = "HTTP/1.1 200 OK";
    let err = |status: &'static str, e: &str| {
        Some((status, serde_json::json!({"status": "error", "error": e}).to_string()))
    };
    let mut store = match DshDomainStore::open(sqlite_path) {
        Ok(s) => s,
        Err(e) => return err(FAIL, &e),
    };
    if is_report {
        let Some(id) = query.split('&').find_map(|kv| kv.strip_prefix("ticket=")) else {
            return err(BAD, "thiếu ticket");
        };
        return match store.get_ticket(id) {
            Ok(Some(t)) => {
                let r = build_report(&t);
                let text = crate::brain_router::personalize(&r.owner_text());
                Some((OK, serde_json::json!({"status": "ok", "report": r, "text": text}).to_string()))
            }
            Ok(None) => err(MISSING, "không có ticket này"),
            Err(e) => err(FAIL, &e),
        };
    }
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let (Some(id), Some(score), Some(note)) = (
        v.get("ticket_id").and_then(|x| x.as_str()),
        v.get("score").and_then(|x| x.as_u64()),
        v.get("note").and_then(|x| x.as_str()),
    ) else {
        return err(BAD, "cần ticket_id, score, note");
    };
    let score = u8::try_from(score).unwrap_or(0);
    match record_feedback(&mut store, id, score, note, crate::dsh_store::now_epoch_ms()) {
        Ok(r) => Some((OK, serde_json::json!({"status": "ok", "report": r}).to_string())),
        Err(e) if e.starts_with("FEEDBACK_") => err(BAD, &e),
        Err(e) if e.contains("not found") => err(MISSING, &e),
        Err(e) => err(FAIL, &e),
    }
}

/// Owner HTTP API, behind the auth gate: `POST /api/v1/dsh/tickets/reply`
/// (body `{"ticket_id", "reply"}`) and `POST /api/v1/dsh/tickets/stop`
/// (body `{"ticket_id", "reason"?}`). Calls the pool directly, so no model request is spent.
pub fn handle_ticket_control_http(
    first_line: &str,
    body: &str,
    pool: &crate::dsh_worker_pool::DshAsyncWorkerPool,
) -> Option<(&'static str, String)> {
    let mut parts = first_line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let path = target.split_once('?').map_or(target, |(p, _)| p);
    let is_reply = method == "POST" && path == "/api/v1/dsh/tickets/reply";
    let is_stop = method == "POST" && path == "/api/v1/dsh/tickets/stop";
    if !(is_reply || is_stop) {
        return None;
    }
    let err = |status: &'static str, e: &str| {
        Some((status, serde_json::json!({"status": "error", "error": e}).to_string()))
    };
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let Some(id) = v.get("ticket_id").and_then(|x| x.as_str()).filter(|x| !x.is_empty()) else {
        return err("HTTP/1.1 400 Bad Request", "thiếu ticket_id");
    };
    let fail = |e: String| {
        let status = if e.contains("not found") {
            "HTTP/1.1 404 Not Found"
        } else {
            "HTTP/1.1 409 Conflict"
        };
        Some((status, serde_json::json!({"status": "error", "error": e}).to_string()))
    };
    if is_reply {
        let Some(reply) = v.get("reply").and_then(|x| x.as_str()).filter(|x| !x.trim().is_empty())
        else {
            return err("HTTP/1.1 400 Bad Request", "thiếu reply");
        };
        return match pool.reply_ticket(id, reply, "owner") {
            Ok((t, resumed)) => Some((
                "HTTP/1.1 200 OK",
                serde_json::json!({"status": "ok", "ticket_id": t.id, "resumed": resumed}).to_string(),
            )),
            Err(e) => fail(e),
        };
    }
    let reason = v.get("reason").and_then(|x| x.as_str()).unwrap_or("owner_http_stop");
    match pool.stop_ticket(id, reason) {
        Ok((t, killed)) => Some((
            "HTTP/1.1 200 OK",
            serde_json::json!({"status": "ok", "ticket_id": t.id, "killed_bg_jobs": killed}).to_string(),
        )),
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsh_store::{now_epoch_ms, DshAssignmentReport, DshReportState};

    fn setup(tag: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("vivy_report_{tag}_{}_{}", std::process::id(), now_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("r.sqlite3");
        let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(1, &db, &dir);
        let t = pool
            .enqueue_background_ticket("Sửa parser", "Sửa lỗi parse", "scope_x", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        (db, t.id)
    }

    #[test]
    fn ticket_control_http_stops_and_rejects_bad_input() {
        let dir = std::env::temp_dir().join(format!("vivy_ctl_{}_{}", std::process::id(), now_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(1, dir.join("c.sqlite3"), &dir);
        let t = pool
            .enqueue_background_ticket("Việc", "Mô tả", "scope_x", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        assert!(handle_ticket_control_http("GET /api/v1/dsh/tickets/stop HTTP/1.1", "{}", &pool).is_none());
        let (st, _) = handle_ticket_control_http("POST /api/v1/dsh/tickets/stop HTTP/1.1", "{}", &pool).unwrap();
        assert!(st.contains("400"));
        let (st, _) = handle_ticket_control_http("POST /api/v1/dsh/tickets/reply HTTP/1.1", &format!("{{\"ticket_id\":\"{}\"}}", t.id), &pool).unwrap();
        assert!(st.contains("400"));
        let (st, _) = handle_ticket_control_http("POST /api/v1/dsh/tickets/stop HTTP/1.1", "{\"ticket_id\":\"nope\"}", &pool).unwrap();
        assert!(st.contains("404"), "{st}");
        let (st, j) = handle_ticket_control_http("POST /api/v1/dsh/tickets/stop HTTP/1.1", &format!("{{\"ticket_id\":\"{}\"}}", t.id), &pool).unwrap();
        assert!(st.contains("200"), "{st} {j}");
        let db = DshDomainStore::open(dir.join("c.sqlite3")).unwrap();
        assert!(db.get_ticket(&t.id).unwrap().unwrap().ended.is_some());
    }

    #[test]
    fn report_has_three_layers_and_feedback_becomes_a_human_lesson() {
        let (db, id) = setup("pass");
        let mut s = DshDomainStore::open(&db).unwrap();
        let now = now_epoch_ms();
        s.start_ticket_assignment_lease(&id, "w#1", Some("worktrees/wt_x"), 60_000, now).unwrap();
        let fail = DshAssignmentReport {
            state: DshReportState::Failed,
            summary: "chưa đạt".into(),
            human_question: None,
            verified_receipts_count: 0,
            at_ms: now,
        };
        s.complete_ticket_assignment(&id, fail, None, now).unwrap();
        s.add_corrective_delta(&id, "[Corrective Delta #1] Gốc lỗi: lỗi kỹ thuật cục bộ\n- Điểm lỗi: x", now).unwrap();
        s.reply_to_ticket_from_vivy(&id, "dùng decode", now).unwrap();
        s.start_ticket_assignment_lease(&id, "w#2", None, 60_000, now).unwrap();
        let ok = DshAssignmentReport {
            state: DshReportState::Ready,
            summary: "Đã sửa parser, test xanh".into(),
            human_question: None,
            verified_receipts_count: 2,
            at_ms: now,
        };
        s.complete_ticket_assignment(&id, ok, Some(("worker", "completed")), now).unwrap();

        let r = build_report(&s.get_ticket(&id).unwrap().unwrap());
        assert_eq!(r.result, ReportResult::Pass);
        assert_eq!(r.artifact.as_deref(), Some("worktrees/wt_x"));
        assert_eq!((r.trace.runs, r.trace.corrective_retries, r.trace.vivy_answers), (2, 1, 1));
        assert_eq!(r.trace.root_causes, vec!["lỗi kỹ thuật cục bộ".to_string()]);
        let text = r.owner_text();
        assert!(text.starts_with("✅ Xong") && text.contains("test xanh") && text.contains("chấm điểm"));
        assert!(!text.contains(&id), "no ticket code in the owner text");

        let before = s.get_ticket(&id).unwrap().unwrap();
        let r = record_feedback(&mut s, &id, 4, "Tốt, lần sau chạy test trước khi báo", now + 1).unwrap();
        assert_eq!(r.feedback.len(), 1);
        assert_eq!(r.feedback[0].score, 4);
        let after = s.get_ticket(&id).unwrap().unwrap();
        assert_eq!(after.undelivered_input_ids, before.undelivered_input_ids, "feedback never wakes the worker");
        assert!(after.ended.is_some(), "a closed ticket stays closed");
        let lesson_id = format!("fb_{id}_{}", now + 1);
        let lesson = s.get_distilled_lesson_json(&lesson_id).unwrap().expect("lesson saved");
        assert!(lesson.contains("chạy test trước khi báo"));
        assert_eq!(s.memory_origin("playbook", &lesson_id).unwrap().map(|(o, _)| o).as_deref(), Some("human"));
        assert!(r.owner_text().contains("Đã có phản hồi 4/5"));

        let r = record_feedback(&mut s, &id, 2, "lộ khóa sk-abcdefghijklmnop rồi", now + 2).unwrap();
        assert_eq!(r.feedback.len(), 2, "every feedback is kept");
        assert!(!r.feedback[1].note.contains("sk-abcdefghijklmnop"), "{}", r.feedback[1].note);
        assert!(s.get_distilled_lesson_json(&lesson_id).unwrap().is_some(), "the first lesson survives");
        let second = s.get_distilled_lesson_json(&format!("fb_{id}_{}", now + 2)).unwrap().unwrap();
        assert!(!second.contains("sk-abcdefghijklmnop") && !second.contains("test xanh"), "{second}");
        assert!(record_feedback(&mut s, &id, 6, "x", now).unwrap_err().starts_with("FEEDBACK_BAD_SCORE"));
        assert!(record_feedback(&mut s, &id, 3, "  ", now).unwrap_err().starts_with("FEEDBACK_BAD_NOTE"));
    }

    #[test]
    fn http_report_and_feedback() {
        let (db, id) = setup("http");
        let (st, j) = handle_report_http(&format!("GET /api/v1/dsh/report?ticket={id} HTTP/1.1"), "", &db).unwrap();
        assert_eq!(st, "HTTP/1.1 200 OK", "{j}");
        assert!(j.contains("\"in_progress\""), "{j}");
        let (st, _) = handle_report_http("GET /api/v1/dsh/report?ticket=nope HTTP/1.1", "", &db).unwrap();
        assert_eq!(st, "HTTP/1.1 404 Not Found");
        let body = format!(r#"{{"ticket_id":"{id}","score":5,"note":"Rất tốt"}}"#);
        let (st, j) = handle_report_http("POST /api/v1/dsh/feedback HTTP/1.1", &body, &db).unwrap();
        assert_eq!(st, "HTTP/1.1 200 OK", "{j}");
        let (st, _) = handle_report_http("POST /api/v1/dsh/feedback HTTP/1.1", r#"{"ticket_id":"x"}"#, &db).unwrap();
        assert_eq!(st, "HTTP/1.1 400 Bad Request");
        assert!(handle_report_http("GET /api/v1/dsh/reports HTTP/1.1", "", &db).is_none());
    }
}
