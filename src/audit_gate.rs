//! Audit Gate (always-on spec step 4): checks a worker's claimed result against its task
//! contract before the ticket counts as done.
//!
//! - Each acceptance check with a `verify_cmd` runs in the ticket's worktree through the same
//!   executor as `exec_worktree_cmd` (Tier-0 gate, then the background-shell registry with the
//!   worktree as working directory). It never runs on the main repo.
//! - A command the Tier-0 gate blocks, or one in the Red zone (R2/R3: install, system,
//!   credential, publish, payment), fails the check; the gate does not run it.
//! - Checks without a `verify_cmd` cannot be judged mechanically; they are listed as
//!   unverified, not passed.
//! - With no `verify_cmd` at all, the worker must at least hold one verified step receipt.
//! - The gate only reports. It does not fix anything; each failure is a [`FailureSignal`].
//! - All checks share one deadline ([`DEFAULT_AUDIT_DEADLINE`]), kept below the 30 min ticket
//!   lease so a slow audit cannot outlive it; checks left when it runs out fail as timed out.
//! - Output kept as evidence has key-like words masked.
//!
//! Known limits: `verify_cmd` runs files the worker wrote (as `exec_worktree_cmd` does), so a
//! worker could weaken a test it is checked by; `verify_cmd` must stay Vivy-written (set only by
//! `set_ticket_contract` or by the router through `accept_ticket`, never by the worker; a trivial
//! command is rejected by the contract); `negative_scope` is natural language and is not checked here.

use crate::dsh_worker_pool::{BackgroundShellRegistry, BgShellRunSpec, ShellExecutionOutcome};
use crate::foundry_locks::{tier0_classify_and_gate, TaintedInput};
use crate::security::{decision_zone, AuthorityClass, DecisionZone, ZoneAction};
use crate::task_contract::ValidatedContract;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Longest output tail kept as evidence in a failure signal, in characters.
pub const MAX_EVIDENCE_CHARS: usize = 1_500;
/// Time limit of one `verify_cmd`.
pub const DEFAULT_VERIFY_TIMEOUT: Duration = Duration::from_secs(300);
/// Time limit of a whole audit (below the 30 min ticket lease).
pub const DEFAULT_AUDIT_DEADLINE: Duration = Duration::from_secs(20 * 60);

/// Why a check failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// `verify_cmd` ran and exited non-zero.
    AcceptanceFailed,
    /// `verify_cmd` hit its time limit.
    TimedOut,
    /// The Tier-0 gate refused the command, or it needs more than bounded authority.
    CommandBlocked,
    /// The command could not be started.
    ExecError,
    /// There is a `verify_cmd` but the worker never opened a worktree.
    NoWorktree,
    /// No `verify_cmd` and no verified step receipt: nothing proves the work.
    NoEvidence,
}

/// One failed check, with what is needed to diagnose it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureSignal {
    pub kind: FailureKind,
    /// Acceptance text of the failed check.
    pub check: String,
    pub verify_cmd: Option<String>,
    pub exit_code: Option<i32>,
    /// Tail of the command output, or the reason it did not run.
    pub evidence: String,
}

/// Result of one audit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    /// Acceptance texts proven by an exit code 0.
    pub passed: Vec<String>,
    /// Acceptance texts without a `verify_cmd`.
    pub unverified: Vec<String>,
    pub failures: Vec<FailureSignal>,
}

impl AuditReport {
    pub fn is_pass(&self) -> bool {
        self.failures.is_empty()
    }

    /// One plain line per failure, for the ticket report.
    pub fn failure_summary(&self) -> String {
        let lines: Vec<String> = self
            .failures
            .iter()
            .map(|f| {
                let code = f.exit_code.map(|c| format!(", exit {c}")).unwrap_or_default();
                format!("- {} ({:?}{}): {}", f.check, f.kind, code, f.evidence.trim())
            })
            .collect();
        format!(
            "Kiểm tra nghiệm thu không đạt ({} / {} tiêu chí lỗi):\n{}",
            self.failures.len(),
            self.failures.len() + self.passed.len(),
            lines.join("\n")
        )
    }
}

/// What the gate needs about one finished worker run.
pub struct AuditInput<'a> {
    pub contract: &'a ValidatedContract,
    /// Worktree the worker used; `None` if it never opened one.
    pub worktree: Option<&'a Path>,
    pub verified_receipts: usize,
    pub registry: &'a Arc<BackgroundShellRegistry>,
    /// Session that owns the verify processes (so they can be killed with the worker's jobs).
    pub owner_session: &'a str,
    /// Time limit of one check.
    pub timeout: Duration,
    /// Time limit of all checks together.
    pub deadline: Duration,
}

/// Last `max_chars` characters of `text`, with key-like words masked.
fn tail(text: &str, max_chars: usize) -> String {
    let n = text.chars().count();
    redact_secrets(&text.chars().skip(n.saturating_sub(max_chars)).collect::<String>())
}

/// Mask words that look like keys (`sk-...`, `AIza...`, `ghp_...`, `xox...`) and the word after
/// `key`, `token`, `secret`, `password` or `bearer` (with `=`/`:` or a space between).
pub fn redact_secrets(text: &str) -> String {
    const PREFIXES: &[&str] = &["sk-", "aiza", "ghp_", "gho_", "github_pat_", "xoxb-", "xoxp-", "hf_"];
    const LABELS: &[&str] = &["key", "token", "secret", "password", "passwd", "bearer"];
    let is_sep = |c: char| c.is_whitespace() || matches!(c, '=' | ':' | '"' | '\'' | ',' | ';');
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let mut mask_next = false;
    let flush = |word: &mut String, out: &mut String, mask_next: &mut bool| {
        if word.is_empty() {
            return;
        }
        let lower = word.to_lowercase();
        let looks_like_key =
            word.len() >= 12 && PREFIXES.iter().any(|p| lower.starts_with(p));
        if looks_like_key || (*mask_next && word.len() >= 6) {
            out.push_str("[REDACTED]");
            *mask_next = false;
        } else {
            out.push_str(word);
            *mask_next = LABELS.iter().any(|l| lower.ends_with(l));
        }
        word.clear();
    };
    for c in text.chars() {
        if is_sep(c) {
            flush(&mut word, &mut out, &mut mask_next);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out, &mut mask_next);
    out
}

/// Run every acceptance check of the contract and report.
pub fn run_audit_gate(input: &AuditInput<'_>) -> AuditReport {
    let mut report = AuditReport::default();
    let checks = &input.contract.contract().acceptance;
    let mut any_cmd = false;
    let started = std::time::Instant::now();

    for (i, check) in checks.iter().enumerate() {
        let Some(cmd) = check.verify_cmd.as_deref().map(str::trim) else {
            report.unverified.push(check.text.clone());
            continue;
        };
        any_cmd = true;
        let fail = |kind, exit_code, evidence: String| FailureSignal {
            kind,
            check: check.text.clone(),
            verify_cmd: Some(cmd.to_string()),
            exit_code,
            evidence,
        };

        let left = input.deadline.saturating_sub(started.elapsed());
        if left.is_zero() {
            report.failures.push(fail(
                FailureKind::TimedOut,
                None,
                "audit deadline reached before this check ran".to_string(),
            ));
            continue;
        }
        let check_timeout = input.timeout.min(left).max(Duration::from_secs(1));

        let Some(wt) = input.worktree else {
            report.failures.push(fail(
                FailureKind::NoWorktree,
                None,
                "the worker never opened its worktree".to_string(),
            ));
            continue;
        };

        let tainted = TaintedInput {
            raw_payload: cmd.to_string(),
            source_is_passive_data: false,
            requested_budget_tokens: 1_024,
        };
        let spined = match tier0_classify_and_gate(i as u64 + 1, "AUDIT_VERIFY_CMD", &tainted, 1_024) {
            Ok(s)
                if s.authority == AuthorityClass::LinearBoundedCmd
                    && decision_zone(ZoneAction::WorktreeCommand(cmd)) != DecisionZone::Red =>
            {
                s
            }
            Ok(_) => {
                report.failures.push(fail(
                    FailureKind::CommandBlocked,
                    None,
                    "verify_cmd is an R2/R3 action (Red zone); not run".to_string(),
                ));
                continue;
            }
            Err(gate) => {
                report.failures.push(fail(FailureKind::CommandBlocked, None, gate.to_string()));
                continue;
            }
        };

        let run = input.registry.run_or_auto_background(BgShellRunSpec {
            owner_session: input.owner_session.to_string(),
            workdir: wt.to_path_buf(),
            command_line: cmd.to_string(),
            // Wait for the whole time limit: an audit check never goes to the background.
            foreground_wait: check_timeout,
            hard_timeout: check_timeout,
            spined_task: Some(spined),
        });
        match run {
            Ok(ShellExecutionOutcome::ForegroundFinished(out)) => {
                let output = format!("{}\n{}", out.stdout, out.stderr);
                if out.timed_out {
                    report.failures.push(fail(
                        FailureKind::TimedOut,
                        Some(out.exit_code),
                        tail(&output, MAX_EVIDENCE_CHARS),
                    ));
                } else if out.exit_code != 0 {
                    report.failures.push(fail(
                        FailureKind::AcceptanceFailed,
                        Some(out.exit_code),
                        tail(&output, MAX_EVIDENCE_CHARS),
                    ));
                } else {
                    report.passed.push(check.text.clone());
                }
            }
            Ok(ShellExecutionOutcome::AutoBackgrounded(snap)) => {
                let _ = input
                    .registry
                    .kill_job_owned(&snap.job_id, input.owner_session, "audit_timeout");
                report.failures.push(fail(
                    FailureKind::TimedOut,
                    None,
                    "verify_cmd did not finish in the foreground window".to_string(),
                ));
            }
            Err(e) => report.failures.push(fail(FailureKind::ExecError, None, e.to_string())),
        }
    }

    if !any_cmd && input.verified_receipts == 0 {
        report.failures.push(FailureSignal {
            kind: FailureKind::NoEvidence,
            check: "verified evidence".to_string(),
            verify_cmd: None,
            exit_code: None,
            evidence: "no verify_cmd in the contract and no verified step receipt".to_string(),
        });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_contract::{AcceptanceCheck, TaskBudget, TaskContract};

    fn contract(checks: Vec<AcceptanceCheck>) -> ValidatedContract {
        TaskContract {
            objective: "audit test".to_string(),
            negative_scope: vec![],
            allowed_tools: vec!["exec_worktree_cmd".to_string()],
            acceptance: checks,
            budget: TaskBudget { max_steps: 2, max_tokens: 10_000 },
        }
        .validate_for_worker(&crate::brain_router::BrainPolicy::default())
        .unwrap()
    }

    fn check(text: &str, cmd: Option<&str>) -> AcceptanceCheck {
        AcceptanceCheck {
            text: text.to_string(),
            verify_cmd: cmd.map(str::to_string),
        }
    }

    fn temp_wt(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "vivy_audit_{}_{}_{}",
            tag,
            std::process::id(),
            crate::dsh_store::now_epoch_ms()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn audit(c: &ValidatedContract, wt: Option<&Path>, receipts: usize) -> AuditReport {
        let reg = Arc::new(BackgroundShellRegistry::new());
        run_audit_gate(&AuditInput {
            contract: c,
            worktree: wt,
            verified_receipts: receipts,
            registry: &reg,
            owner_session: "audit-test",
            timeout: Duration::from_secs(30),
            deadline: DEFAULT_AUDIT_DEADLINE,
        })
    }

    #[test]
    fn spent_deadline_fails_remaining_checks_and_evidence_is_redacted() {
        let wt = temp_wt("deadline");
        let c = contract(vec![check("never runs", Some("git --version"))]);
        let reg = Arc::new(BackgroundShellRegistry::new());
        let r = run_audit_gate(&AuditInput {
            contract: &c,
            worktree: Some(&wt),
            verified_receipts: 0,
            registry: &reg,
            owner_session: "audit-test",
            timeout: Duration::from_secs(30),
            deadline: Duration::ZERO,
        });
        assert_eq!(r.failures[0].kind, FailureKind::TimedOut);
        assert!(r.passed.is_empty());

        let red = redact_secrets("API_KEY=sk-abcdefghijklmnop token: abc123xyz ok bearer zzzzzzzz plain AIzaSyA1234567890abcdefgh");
        assert!(!red.contains("sk-abcdefghijklmnop"), "{red}");
        assert!(!red.contains("abc123xyz"), "{red}");
        assert!(!red.contains("zzzzzzzz"), "{red}");
        assert!(!red.contains("AIzaSyA1234567890abcdefgh"), "{red}");
        assert!(red.contains("plain") && red.contains("ok"));
        assert_eq!(redact_secrets("test result: ok. 3 passed"), "test result: ok. 3 passed");
        let _ = std::fs::remove_dir_all(&wt);
    }

    #[test]
    fn passing_and_failing_checks_run_in_the_worktree() {
        let wt = temp_wt("run");
        std::fs::write(wt.join("marker.txt"), "x").unwrap();
        let c = contract(vec![
            check("marker exists", Some("git --version")),
            check("missing file", Some("cargo --definitely-not-a-flag")),
            check("reviewed by eye", None),
        ]);
        let r = audit(&c, Some(&wt), 0);
        assert_eq!(r.passed, vec!["marker exists"]);
        assert_eq!(r.unverified, vec!["reviewed by eye"]);
        assert_eq!(r.failures.len(), 1);
        let f = &r.failures[0];
        assert_eq!(f.kind, FailureKind::AcceptanceFailed);
        assert_eq!(f.check, "missing file");
        assert!(f.exit_code.is_some_and(|c| c != 0));
        assert!(!r.is_pass());
        assert!(r.failure_summary().contains("missing file"));
        let _ = std::fs::remove_dir_all(&wt);
    }

    #[test]
    fn blocked_r3_and_missing_worktree_fail_without_running() {
        let wt = temp_wt("blocked");
        let c = contract(vec![
            check("destructive", Some("rm -rf / --no-preserve-root")),
            check("publish", Some("cargo publish --dry-run")),
            check("install", Some("cargo install ripgrep")),
        ]);
        let r = audit(&c, Some(&wt), 3);
        assert_eq!(r.failures.len(), 3);
        assert!(r.failures.iter().all(|f| f.kind == FailureKind::CommandBlocked && f.exit_code.is_none()));

        let r = audit(&contract(vec![check("needs wt", Some("git --version"))]), None, 0);
        assert_eq!(r.failures[0].kind, FailureKind::NoWorktree);
        let _ = std::fs::remove_dir_all(&wt);
    }

    #[test]
    fn without_verify_cmd_a_receipt_is_required() {
        let c = contract(vec![check("looks right", None)]);
        let r = audit(&c, None, 0);
        assert_eq!(r.failures.len(), 1);
        assert_eq!(r.failures[0].kind, FailureKind::NoEvidence);
        assert!(audit(&c, None, 1).is_pass());
    }
}
