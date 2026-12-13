//! Self-correction after a failed audit (always-on spec, section 6, step 6).
//!
//! 1. [`diagnose`] maps the Audit Gate failures to one of four root causes. It is mechanical
//!    (failure kinds and evidence text), so the same failure always gets the same diagnosis.
//! 2. [`corrective_delta`] turns the cause into a [`CorrectiveDelta`]: what failed, what not to
//!    do again, what to do instead. The delta is stored as a ticket input and the retry starts
//!    from a fresh `[system, user]` context, never from the failed conversation.
//! 3. [`next_step`] is the 3-step circuit breaker, counted since the owner's last word:
//!    1st failure → send the delta; 2nd → the delta demands a different strategy;
//!    3rd → trip: an exception report (three directions tried, the bottleneck) goes to the
//!    owner as urgent, and no further retry is scheduled.
//!
//! Known limits: the cause does not yet change the contract or grants on its own (tighten
//! `objective`, grant memory, split the ticket, change role); those stay Vivy/owner actions and
//! are written into `required_direction` for the next attempt.

use crate::audit_gate::{AuditReport, FailureKind, FailureSignal};
use serde::{Deserialize, Serialize};

/// `DshTicketInput.kind` of a stored corrective delta.
pub const CORRECTIVE_DELTA_KIND: &str = "corrective_delta";
/// Failed audits allowed before the breaker trips (the 3rd failure trips).
pub const MAX_CORRECTIONS: usize = 2;

/// The four root causes of section 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootCause {
    /// Local technical fault: keep the contract, point at the exact spot.
    LocalTechnical,
    /// Missing context: a file, module, tool or data the worker did not have.
    MissingContext,
    /// Capability mismatch: too big or needs more authority than the role has.
    CapabilityMismatch,
    /// Misunderstood task: the work does not answer the objective.
    Misunderstood,
}

impl RootCause {
    pub fn label(self) -> &'static str {
        match self {
            Self::LocalTechnical => "lỗi kỹ thuật cục bộ",
            Self::MissingContext => "thiếu ngữ cảnh",
            Self::CapabilityMismatch => "lệch năng lực",
            Self::Misunderstood => "hiểu sai đề",
        }
    }
}

/// What the next attempt must know (section 6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectiveDelta {
    pub root_cause: RootCause,
    pub failed_point: String,
    pub forbidden_approach: String,
    pub required_direction: String,
}

/// Breaker decision for one failed audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BreakerStep {
    /// 1st failure: retry with the delta.
    SendDelta(CorrectiveDelta),
    /// 2nd failure: retry with the delta and a mandatory change of strategy.
    ChangeStrategy(CorrectiveDelta),
    /// 3rd failure: stop and report to the owner as urgent.
    Trip(ExceptionReport),
}

/// Urgent report when the breaker trips: what was tried and where it is stuck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExceptionReport {
    pub tried: Vec<String>,
    pub bottleneck: String,
    pub root_cause: RootCause,
}

impl ExceptionReport {
    /// Text for the owner.
    pub fn owner_text(&self, ticket_title: &str) -> String {
        let tried: Vec<String> = self
            .tried
            .iter()
            .enumerate()
            .map(|(i, t)| format!("  {}. {}", i + 1, one_line(t, 240)))
            .collect();
        format!(
            "🚨 Việc **{}** đã ngắt mạch sau {} lần kiểm tra nghiệm thu không đạt.\n• Gốc lỗi: {}\n• Đã thử:\n{}\n• Điểm nghẽn: {}\n*(@OWNER@ nhắn chỉ đạo bên dưới để em chạy lại từ đầu với hướng mới.)*",
            ticket_title,
            MAX_CORRECTIONS + 1,
            self.root_cause.label(),
            tried.join("\n"),
            one_line(&self.bottleneck, 400),
        )
    }
}

fn mentions_missing(evidence: &str) -> bool {
    let e = evidence.to_lowercase();
    [
        "no such file",
        "not found",
        "cannot find",
        "could not find",
        "unresolved import",
        "no module named",
        "is not recognized",
        "không tìm thấy",
    ]
    .iter()
    .any(|m| e.contains(m))
}

fn cause_of(f: &FailureSignal) -> RootCause {
    match f.kind {
        FailureKind::NoWorktree | FailureKind::NoEvidence => RootCause::Misunderstood,
        FailureKind::TimedOut | FailureKind::CommandBlocked => RootCause::CapabilityMismatch,
        FailureKind::ExecError => RootCause::MissingContext,
        FailureKind::AcceptanceFailed if mentions_missing(&f.evidence) => RootCause::MissingContext,
        FailureKind::AcceptanceFailed => RootCause::LocalTechnical,
    }
}

/// Root cause of a failed audit: the most fundamental cause among its failures
/// (misunderstood > capability > context > local). `None` if the audit passed.
pub fn diagnose(report: &AuditReport) -> Option<(RootCause, &FailureSignal)> {
    report.failures.iter().map(|f| (cause_of(f), f)).max_by_key(|(c, _)| *c)
}

/// The delta for a diagnosed failure.
pub fn corrective_delta(cause: RootCause, failure: &FailureSignal) -> CorrectiveDelta {
    let cmd = failure.verify_cmd.as_deref().unwrap_or("(không có lệnh kiểm)");
    let code = failure.exit_code.map(|c| format!(", exit {c}")).unwrap_or_default();
    // Contract text can hold a key too (e.g. a header in verify_cmd): mask the whole line.
    let failed_point = crate::audit_gate::redact_secrets(&format!(
        "Tiêu chí \"{}\" không đạt ({:?}{}) khi chạy `{}`: {}",
        failure.check,
        failure.kind,
        code,
        cmd,
        one_line(&failure.evidence, 1_500)
    ));
    let (forbidden_approach, required_direction) = match cause {
        RootCause::Misunderstood => (
            "Báo xong khi chưa có bằng chứng, hoặc làm ngoài mục tiêu.".to_string(),
            "Đọc lại mục tiêu và negative_scope. Làm trong worktree của ticket và chạy đúng lệnh kiểm của tiêu chí trước khi báo xong.".to_string(),
        ),
        RootCause::CapabilityMismatch => (
            "Làm cả khối lớn trong một lần, hoặc dùng lệnh cần quyền vượt vai.".to_string(),
            "Chia thành bước nhỏ nhất kiểm được; mỗi bước chạy lệnh kiểm riêng. Việc cần quyền ngoài worktree thì báo blocked.".to_string(),
        ),
        RootCause::MissingContext => (
            "Giả định file, module hay công cụ có sẵn mà không kiểm.".to_string(),
            "Liệt kê và đọc file liên quan trong worktree trước; thiếu dữ liệu hay quyền thì báo blocked kèm câu hỏi cụ thể.".to_string(),
        ),
        RootCause::LocalTechnical => (
            "Sửa lan ra ngoài chỗ lỗi hoặc đổi tiêu chí kiểm.".to_string(),
            "Giữ nguyên contract, chỉ sửa đúng chỗ lệnh kiểm báo lỗi rồi chạy lại lệnh kiểm.".to_string(),
        ),
    };
    CorrectiveDelta { root_cause: cause, failed_point, forbidden_approach, required_direction }
}

/// Breaker decision. `prior` = corrective deltas already sent since the owner's last word;
/// `tried` = their stored texts (oldest first), used for the exception report.
pub fn next_step(prior: usize, delta: CorrectiveDelta, tried: &[String]) -> BreakerStep {
    match prior {
        0 => BreakerStep::SendDelta(delta),
        n if n < MAX_CORRECTIONS => BreakerStep::ChangeStrategy(delta),
        _ => {
            let mut all: Vec<String> = tried.to_vec();
            all.push(delta.failed_point.clone());
            BreakerStep::Trip(ExceptionReport {
                tried: all,
                bottleneck: delta.failed_point,
                root_cause: delta.root_cause,
            })
        }
    }
}

/// Full breaker decision for a failed audit. A blocked `verify_cmd` (Tier-0 or Red) is the
/// contract's fault, which the worker cannot fix, so it trips at once. `None` only when the
/// report has no failure (the caller must still not go silent).
pub fn decide(report: &AuditReport, prior_texts: &[String]) -> Option<BreakerStep> {
    let (cause, failure) = diagnose(report)?;
    let delta = corrective_delta(cause, failure);
    if report.failures.iter().any(|f| f.kind == FailureKind::CommandBlocked) {
        let blocked = report
            .failures
            .iter()
            .find(|f| f.kind == FailureKind::CommandBlocked)
            .map(|f| corrective_delta(RootCause::CapabilityMismatch, f).failed_point)
            .unwrap_or_else(|| delta.failed_point.clone());
        let mut tried = prior_texts.to_vec();
        tried.push(delta.failed_point.clone());
        return Some(BreakerStep::Trip(ExceptionReport {
            tried,
            bottleneck: format!("Lệnh kiểm của contract bị chặn, cần sửa contract: {blocked}"),
            root_cause: RootCause::CapabilityMismatch,
        }));
    }
    Some(next_step(prior_texts.len(), delta, prior_texts))
}

/// Text stored as the ticket input for a retry.
pub fn delta_input_text(attempt: usize, delta: &CorrectiveDelta, change_strategy: bool) -> String {
    let strategy = if change_strategy {
        "\n- BẮT BUỘC ĐỔI CHIẾN LƯỢC: cách của lần trước đã thất bại hai lần, không lặp lại."
    } else {
        ""
    };
    format!(
        "[Corrective Delta #{attempt}] Gốc lỗi: {}\n- Điểm lỗi: {}\n- Không làm lại: {}\n- Hướng bắt buộc: {}{}",
        delta.root_cause.label(),
        delta.failed_point,
        delta.forbidden_approach,
        delta.required_direction,
        strategy
    )
}

/// Count corrective deltas after the owner's latest reply, and return their texts.
/// `inputs` yields `(kind, human, text)` in ticket order.
pub fn deltas_since_owner<'a, I>(inputs: I) -> Vec<&'a str>
where
    I: IntoIterator<Item = (&'a str, bool, &'a str)>,
{
    let mut out = Vec::new();
    for (kind, human, text) in inputs {
        if human {
            out.clear();
        } else if kind == CORRECTIVE_DELTA_KIND {
            out.push(text);
        }
    }
    out
}

fn one_line(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let mut out: String = flat.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(kind: FailureKind, evidence: &str) -> FailureSignal {
        FailureSignal {
            kind,
            check: "cargo test pass".to_string(),
            verify_cmd: Some("cargo test".to_string()),
            exit_code: Some(101),
            evidence: evidence.to_string(),
        }
    }

    fn report(failures: Vec<FailureSignal>) -> AuditReport {
        AuditReport { passed: vec![], unverified: vec![], failures }
    }

    #[test]
    fn each_failure_kind_maps_to_one_of_the_four_causes() {
        let cases = [
            (FailureKind::NoWorktree, "", RootCause::Misunderstood),
            (FailureKind::NoEvidence, "", RootCause::Misunderstood),
            (FailureKind::TimedOut, "", RootCause::CapabilityMismatch),
            (FailureKind::CommandBlocked, "", RootCause::CapabilityMismatch),
            (FailureKind::ExecError, "", RootCause::MissingContext),
            (FailureKind::AcceptanceFailed, "error[E0432]: unresolved import `foo`", RootCause::MissingContext),
            (FailureKind::AcceptanceFailed, "assertion failed: left == right", RootCause::LocalTechnical),
        ];
        for (kind, ev, want) in cases {
            let r = report(vec![fail(kind, ev)]);
            assert_eq!(diagnose(&r).map(|(c, _)| c), Some(want), "{kind:?} {ev}");
        }
        assert_eq!(diagnose(&report(vec![])), None);
    }

    #[test]
    fn the_most_fundamental_cause_wins() {
        let r = report(vec![
            fail(FailureKind::AcceptanceFailed, "assertion failed"),
            fail(FailureKind::NoEvidence, ""),
            fail(FailureKind::TimedOut, ""),
        ]);
        let (cause, f) = diagnose(&r).unwrap();
        assert_eq!(cause, RootCause::Misunderstood);
        assert_eq!(f.kind, FailureKind::NoEvidence);
    }

    #[test]
    fn delta_names_the_failed_point_and_a_direction() {
        let f = fail(FailureKind::AcceptanceFailed, "assertion failed:\n  left: 1\n  right: 2");
        let d = corrective_delta(RootCause::LocalTechnical, &f);
        assert!(d.failed_point.contains("cargo test pass"));
        assert!(d.failed_point.contains("exit 101"));
        assert!(d.failed_point.contains("left: 1 right: 2"), "evidence flattened: {}", d.failed_point);
        assert!(!d.forbidden_approach.is_empty() && !d.required_direction.is_empty());
        let text = delta_input_text(1, &d, false);
        assert!(text.starts_with("[Corrective Delta #1]"));
        assert!(!text.contains("ĐỔI CHIẾN LƯỢC"));
        assert!(delta_input_text(2, &d, true).contains("ĐỔI CHIẾN LƯỢC"));
    }

    #[test]
    fn breaker_sends_then_changes_strategy_then_trips() {
        let f = fail(FailureKind::AcceptanceFailed, "boom");
        let d = corrective_delta(RootCause::LocalTechnical, &f);
        assert!(matches!(next_step(0, d.clone(), &[]), BreakerStep::SendDelta(_)));
        assert!(matches!(next_step(1, d.clone(), &["a".into()]), BreakerStep::ChangeStrategy(_)));
        match next_step(2, d.clone(), &["a".into(), "b".into()]) {
            BreakerStep::Trip(rep) => {
                assert_eq!(rep.tried.len(), 3, "three directions tried");
                assert_eq!(rep.bottleneck, d.failed_point);
                let text = rep.owner_text("Sửa parser");
                assert!(text.contains("🚨") && text.contains("Sửa parser") && text.contains("Điểm nghẽn"));
            }
            other => panic!("expected trip, got {other:?}"),
        }
    }

    #[test]
    fn blocked_contract_command_trips_at_once_and_keys_are_masked() {
        let mut f = fail(FailureKind::CommandBlocked, "RED_ZONE");
        f.verify_cmd = Some("curl -H \"Authorization: Bearer sk-abcdefghijklmnop\" x".to_string());
        let r = report(vec![f]);
        match decide(&r, &[]) {
            Some(BreakerStep::Trip(rep)) => {
                assert!(rep.bottleneck.contains("contract"));
                assert!(!rep.bottleneck.contains("sk-abcdefghijklmnop"), "{}", rep.bottleneck);
            }
            other => panic!("expected trip, got {other:?}"),
        }
        assert!(decide(&report(vec![]), &[]).is_none());
        let ok = report(vec![fail(FailureKind::AcceptanceFailed, "assertion failed")]);
        assert!(matches!(decide(&ok, &[]), Some(BreakerStep::SendDelta(_))));
        // A file name with "missing" in it is not missing context.
        let r = report(vec![fail(FailureKind::AcceptanceFailed, "assert missing_note.txt == 2")]);
        assert_eq!(diagnose(&r).map(|(c, _)| c), Some(RootCause::LocalTechnical));
    }

    #[test]
    fn owner_reply_resets_the_count() {
        let inputs = vec![
            ("trigger", true, "giao việc"),
            (CORRECTIVE_DELTA_KIND, false, "d1"),
            (CORRECTIVE_DELTA_KIND, false, "d2"),
            ("human_reply", true, "làm theo hướng X"),
            (CORRECTIVE_DELTA_KIND, false, "d3"),
            ("vivy_reply", false, "dùng decode"),
        ];
        assert_eq!(deltas_since_owner(inputs), vec!["d3"]);
    }
}
