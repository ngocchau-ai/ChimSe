//! Step 3 — `DSH` Observe-First Event Queue (`off` / `observe` / `auto` + `Event Batching`)
//! and `Transparent Context Purge` (`Hard Flush 0 bytes` residual context, flat `<= 2,048` token budget).

use crate::arena::rtk_compress_cli_output;
use crate::{fnv1a_64, pack_tag, AdmissionMode, DeadendRecord, DivisionId, EndogenousSuperMemory};
use std::ptr;

/// Strength of an incoming event trigger (distilled from `dsh-superagent-prototype/src/admission.ts`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerStrength {
    Explicit = 2,
    Inferred = 1,
    NotAdmitted = 0,
}

/// Incoming Event Signal arriving at the `Vivy-OPC` Edge Overlay.
#[derive(Debug, Clone)]
pub struct IncomingEvent {
    pub event_id: u64,
    pub source_scope: String, // e.g., "ceo_direct", "github_ci", "91s03_rfq", "saas_billing"
    pub target_module: String,
    pub sender_listed: bool,
    pub addressed_to_agent: bool,
    pub is_bot: bool,
    pub payload_summary: String,
    pub target_division: DivisionId,
}

/// Decision produced by the `DSH` Observe-First Admission Gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    /// Immediately admitted for execution (`Explicit` request or `Inferred` in `AutoBounded` mode).
    Accept {
        batch_id: u64,
        policy_version_hash: u64,
        target_division: DivisionId,
        merged_events_count: usize,
        goal_code: String,
    },
    /// Recorded in `OBSERVE` mode ("would accept if mode were auto", zero side effects on host).
    ObservedWouldAccept {
        batch_id: u64,
        policy_version_hash: u64,
        proposed_goal_code: String,
        merged_events_count: usize,
    },
    /// Rejected at the admission gate.
    Ignore { reason_code: &'static str },
}

/// Evaluate trigger strength per `dsh-superagent` `002-authorization.md` matrix.
pub fn classify_trigger_strength(ev: &IncomingEvent, mode: AdmissionMode) -> TriggerStrength {
    if ev.is_bot {
        if mode == AdmissionMode::Off {
            return TriggerStrength::NotAdmitted;
        }
        return if ev.addressed_to_agent {
            TriggerStrength::Inferred
        } else {
            TriggerStrength::NotAdmitted
        };
    }

    if ev.sender_listed && ev.addressed_to_agent {
        TriggerStrength::Explicit
    } else if ev.sender_listed && !ev.addressed_to_agent {
        if mode == AdmissionMode::Off {
            TriggerStrength::NotAdmitted
        } else {
            TriggerStrength::Inferred
        }
    } else {
        // Unlisted sender
        TriggerStrength::NotAdmitted
    }
}

/// Batch incoming events targeting the same module & division (`DSH Event Batching` — reduces
/// reasoning overhead by coalescing burst events into a single ticket), then evaluate admission.
pub fn evaluate_event_batch(
    events: &[IncomingEvent],
    mem: &EndogenousSuperMemory,
) -> Vec<AdmissionDecision> {
    if events.is_empty() {
        return Vec::new();
    }

    // Group events by (target_division, target_module)
    let mut batches: Vec<Vec<&IncomingEvent>> = Vec::new();
    for ev in events {
        if let Some(existing) = batches.iter_mut().find(|b| {
            b[0].target_division == ev.target_division && b[0].target_module == ev.target_module
        }) {
            existing.push(ev);
        } else {
            batches.push(vec![ev]);
        }
    }

    let mut decisions = Vec::with_capacity(batches.len());
    for batch in batches {
        let first = batch[0];
        // Highest strength in the batch wins
        let mut max_strength = TriggerStrength::NotAdmitted;
        for &ev in &batch {
            let st = classify_trigger_strength(ev, mem.admission_mode);
            if (st as u8) > (max_strength as u8) {
                max_strength = st;
            }
        }

        let goal_code = format!(
            "{}_{}",
            first.source_scope.to_uppercase(),
            first.target_module.to_uppercase()
        );
        let batch_id = fnv1a_64(goal_code.as_bytes()) ^ (batch.len() as u64);

        match max_strength {
            TriggerStrength::NotAdmitted => {
                decisions.push(AdmissionDecision::Ignore {
                    reason_code: "NOT_ADMITTED_BY_POLICY_MATRIX",
                });
            }
            TriggerStrength::Inferred => match mem.admission_mode {
                AdmissionMode::Off => {
                    decisions.push(AdmissionDecision::Ignore {
                        reason_code: "INFERRED_DISABLED_IN_OFF_MODE",
                    });
                }
                AdmissionMode::Observe => {
                    decisions.push(AdmissionDecision::ObservedWouldAccept {
                        batch_id,
                        policy_version_hash: mem.policy_version_hash,
                        proposed_goal_code: goal_code,
                        merged_events_count: batch.len(),
                    });
                }
                AdmissionMode::AutoBounded | AdmissionMode::HighRiskGated => {
                    decisions.push(AdmissionDecision::Accept {
                        batch_id,
                        policy_version_hash: mem.policy_version_hash,
                        target_division: first.target_division,
                        merged_events_count: batch.len(),
                        goal_code,
                    });
                }
            },
            TriggerStrength::Explicit => {
                decisions.push(AdmissionDecision::Accept {
                    batch_id,
                    policy_version_hash: mem.policy_version_hash,
                    target_division: first.target_division,
                    merged_events_count: batch.len(),
                    goal_code,
                });
            }
        }
    }

    decisions
}

/// Env override for the owner intake mode (`off` / `observe` / `auto`).
pub const INTAKE_MODE_ENV_VAR: &str = "VIVY_OPC_INTAKE_MODE";

/// Admission log for messages recorded in `observe` mode (JSON lines, relative to the workspace).
pub const ADMISSION_LOG_REL_PATH: &str = "memory/admission_log.jsonl";

/// Owner intake mode for incoming owner/channel messages. Default `auto` (owner, 2026-12-06):
/// `auto` launches work as before, `observe` records and launches nothing, `off` refuses intake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IntakeMode {
    Off,
    Observe,
    #[default]
    Auto,
}

impl IntakeMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "observe" => Some(Self::Observe),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Observe => "observe",
            Self::Auto => "auto",
        }
    }

    pub fn admission_mode(self) -> AdmissionMode {
        match self {
            Self::Off => AdmissionMode::Off,
            Self::Observe => AdmissionMode::Observe,
            Self::Auto => AdmissionMode::AutoBounded,
        }
    }
}

/// Valid `VIVY_OPC_INTAKE_MODE` value, if set. An invalid value is logged and ignored.
pub fn intake_mode_env_override() -> Option<IntakeMode> {
    let raw = std::env::var(INTAKE_MODE_ENV_VAR).ok()?;
    let mode = IntakeMode::parse(&raw);
    if mode.is_none() {
        eprintln!("[admission] ignoring invalid {INTAKE_MODE_ENV_VAR}={raw:?}");
    }
    mode
}

/// Effective mode: env override, else the mode in the loaded policy.
pub fn effective_intake_mode(policy_mode: IntakeMode) -> IntakeMode {
    intake_mode_env_override().unwrap_or(policy_mode)
}

/// Effective mode for a workspace: env override, else `config/brain_policy.json`; a missing or
/// unreadable policy gives `auto` (owner decision), logged.
pub fn resolve_intake_mode(workspace_root: &std::path::Path) -> IntakeMode {
    if let Some(m) = intake_mode_env_override() {
        return m;
    }
    match crate::brain_router::BrainPolicy::load(workspace_root) {
        Ok(p) => p.intake_mode,
        Err(e) => {
            eprintln!("[admission] {e}; intake mode defaults to auto");
            IntakeMode::Auto
        }
    }
}

/// Run one authenticated owner message through the admission gate. Owner messages are explicit
/// triggers, but the owner's intake mode decides whether they launch work:
/// `auto` -> `Accept`, `observe` -> `ObservedWouldAccept`, `off` -> `Ignore`.
pub fn admit_owner_message(mode: IntakeMode, channel: &str, message: &str) -> AdmissionDecision {
    let ev = IncomingEvent {
        event_id: fnv1a_64(message.as_bytes()),
        source_scope: channel.to_string(),
        target_module: "owner_intake".to_string(),
        sender_listed: true,
        addressed_to_agent: true,
        is_bot: false,
        payload_summary: message.chars().take(120).collect(),
        target_division: DivisionId::CoreEngineeringAndSystems,
    };
    if classify_trigger_strength(&ev, mode.admission_mode()) == TriggerStrength::NotAdmitted {
        return AdmissionDecision::Ignore {
            reason_code: "NOT_ADMITTED_BY_POLICY_MATRIX",
        };
    }
    let goal_code = format!("{}_OWNER_INTAKE", channel.to_uppercase());
    let batch_id = fnv1a_64(goal_code.as_bytes()) ^ ev.event_id;
    match mode {
        IntakeMode::Off => AdmissionDecision::Ignore {
            reason_code: "AUTO_INTAKE_OFF",
        },
        IntakeMode::Observe => AdmissionDecision::ObservedWouldAccept {
            batch_id,
            policy_version_hash: 0,
            proposed_goal_code: goal_code,
            merged_events_count: 1,
        },
        IntakeMode::Auto => AdmissionDecision::Accept {
            batch_id,
            policy_version_hash: 0,
            target_division: ev.target_division,
            merged_events_count: 1,
            goal_code,
        },
    }
}

/// Append an observed (not launched) owner message to the admission log, status
/// `PENDING_OWNER_APPROVAL`, so the owner can review and approve it later.
pub fn record_observed_intake(
    log_path: &std::path::Path,
    channel: &str,
    message: &str,
    decision: &AdmissionDecision,
) -> Result<(), String> {
    use std::io::Write;
    let (batch_id, goal_code) = match decision {
        AdmissionDecision::ObservedWouldAccept {
            batch_id,
            proposed_goal_code,
            ..
        } => (*batch_id, proposed_goal_code.as_str()),
        _ => return Err("only observed decisions are recorded".to_string()),
    };
    let line = serde_json::json!({
        "ts_ms": crate::now_epoch_ms(),
        "channel": channel,
        "mode": IntakeMode::Observe.code(),
        "batch_id": format!("{batch_id:016X}"),
        "goal_code": goal_code,
        "status": "PENDING_OWNER_APPROVAL",
        "message": message.chars().take(4_000).collect::<String>(),
    });
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| format!("cannot open {}: {e}", log_path.display()))?;
    writeln!(f, "{line}").map_err(|e| e.to_string())
}

/// Gate an owner message for a channel. `None` = launch work as before (`auto`); `Some(reply)` =
/// do not launch: in `observe` the message is recorded in the admission log, in `off` it is refused.
pub fn gate_owner_intake(
    mode: IntakeMode,
    channel: &str,
    message: &str,
    log_path: &std::path::Path,
) -> Option<String> {
    let decision = admit_owner_message(mode, channel, message);
    match decision {
        AdmissionDecision::Accept { .. } => None,
        AdmissionDecision::ObservedWouldAccept { .. } => {
            let saved = record_observed_intake(log_path, channel, message, &decision);
            if let Err(e) = &saved {
                eprintln!("[admission] observe record failed: {e}");
            }
            Some(match saved {
                Ok(()) => "Chế độ tiếp nhận đang là quan sát (observe): em đã ghi lại tin nhắn, chưa chạy việc. Anh duyệt thì chuyển sang auto rồi gửi lại.".to_string(),
                Err(_) => "Chế độ tiếp nhận đang là quan sát (observe): em chưa chạy việc, nhưng ghi lại tin nhắn bị lỗi.".to_string(),
            })
        }
        AdmissionDecision::Ignore { .. } => {
            Some("Tự động tiếp nhận việc đang tắt (off). Em không chạy việc này.".to_string())
        }
    }
}

/// Result of a Volatile Context Purge (`Hard Context Flush`) at the Single-API Gateway.
#[derive(Debug, Clone)]
pub struct PurgedContextWindow {
    pub raw_history_tokens_estimated: usize,
    pub wire_frame_tokens_estimated: usize,
    pub residual_scratch_bytes_after_flush: usize,
    pub wire_payload: String,
}

/// Perform `Transparent Context Purge` on a verbose `messages[]` array sent by the Rust Coding Agent:
/// 1. Extracts any failed intermediate steps into `@DEADENDS` inside `DB#1`.
/// 2. Compresses the latest tool observation via `rtk_compress_cli_output`.
/// 3. Zeroes out the temporary scratch buffer using `write_volatile` (`residual_scratch_bytes_after_flush == 0`).
/// 4. Emits a clean `<= 2,048` token Cognitive Bytecode wire payload for the Server API.
pub fn purge_and_rewrite_context_window(
    mem: &mut EndogenousSuperMemory,
    division: DivisionId,
    goal_code: &str,
    step_idx: u8,
    total_steps: u8,
    raw_messages_history: &[String],
    latest_cli_stdout: &str,
) -> PurgedContextWindow {
    // Estimate raw tokens (~4 chars per token)
    let total_raw_chars: usize = raw_messages_history.iter().map(|m| m.len()).sum::<usize>()
        + latest_cli_stdout.len();
    let raw_history_tokens_estimated = (total_raw_chars / 4).max(1);

    // 1. Copy intermediate history into a volatile scratch buffer, scan for deadends, then hard-flush
    let mut scratch_buf: Vec<u8> = raw_messages_history.join("\n").into_bytes();
    for msg in raw_messages_history {
        let lower = msg.to_lowercase();
        if lower.contains("error:") || lower.contains("failed:") || lower.contains("panic") {
            let sig = fnv1a_64(msg.as_bytes());
            if !mem.deadends.iter().any(|d| d.error_signature_hash == sig) {
                let next_id = (mem.deadends.len() + 1) as u16;
                let code = format!("!ERR_STEP_{:02X}", next_id);
                mem.deadends.push(DeadendRecord {
                    deadend_id: next_id,
                    profile_slot_id: 1,
                    error_signature_hash: sig,
                    deadend_code: pack_tag(&code),
                });
            }
        }
    }

    // Volatile Hard Flush: zero every byte in `scratch_buf` so 0 bytes of intermediate bloat remain
    for byte_ptr in scratch_buf.iter_mut() {
        unsafe {
            ptr::write_volatile(byte_ptr, 0u8);
        }
    }
    let residual_scratch_bytes_after_flush: usize =
        scratch_buf.iter().map(|&b| b as usize).sum();

    // 2. Compress latest observation with RTK filter
    let rtk_obs = rtk_compress_cli_output("agent_step_obs", latest_cli_stdout);

    // 3. Dereference highest-EPS Master Profile for the active division and build compact bytecode frame
    let prof_clone = mem
        .deref_best_profile(division)
        .copied()
        .unwrap_or_else(|| mem.profiles[0]);
    let header_frame =
        mem.emit_cognitive_bytecode_frame(goal_code, step_idx, total_steps, &prof_clone);

    let wire_payload = format!("{}\n@OBS_LATEST{{{}}}", header_frame, rtk_obs.digest);
    let wire_frame_tokens_estimated = (wire_payload.len() / 4).max(1);

    PurgedContextWindow {
        raw_history_tokens_estimated,
        wire_frame_tokens_estimated,
        residual_scratch_bytes_after_flush,
        wire_payload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distill_vendor_repos_into_db1;
    use std::path::PathBuf;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vivy_intake_{tag}_{}", crate::now_epoch_ms()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn intake_mode_defaults_to_auto_and_parses() {
        assert_eq!(IntakeMode::default(), IntakeMode::Auto);
        assert_eq!(crate::brain_router::BrainPolicy::default().intake_mode, IntakeMode::Auto);
        let old: crate::brain_router::BrainPolicy =
            serde_json::from_str(r#"{"chat_brain":"api"}"#).unwrap();
        assert_eq!(old.intake_mode, IntakeMode::Auto, "policy files without the key stay auto");
        let obs: crate::brain_router::BrainPolicy =
            serde_json::from_str(r#"{"intake_mode":"observe"}"#).unwrap();
        assert_eq!(obs.intake_mode, IntakeMode::Observe);
        assert_eq!(IntakeMode::parse(" OFF "), Some(IntakeMode::Off));
        assert_eq!(IntakeMode::parse("bogus"), None);
        if std::env::var(INTAKE_MODE_ENV_VAR).is_err() {
            let missing = tmp_dir("missing");
            assert_eq!(resolve_intake_mode(&missing), IntakeMode::Auto);
            let bad = tmp_dir("bad");
            std::fs::create_dir_all(bad.join("config")).unwrap();
            std::fs::write(bad.join(crate::brain_router::POLICY_REL_PATH), "{not json").unwrap();
            assert_eq!(resolve_intake_mode(&bad), IntakeMode::Auto, "unreadable policy -> auto");
            let _ = std::fs::remove_dir_all(&bad);
        }
    }

    #[test]
    fn owner_intake_auto_launches_observe_records_off_refuses() {
        let dir = tmp_dir("gate");
        let log = dir.join(ADMISSION_LOG_REL_PATH);

        assert!(matches!(
            admit_owner_message(IntakeMode::Auto, "http_chat", "sửa lỗi build"),
            AdmissionDecision::Accept { .. }
        ));
        assert_eq!(gate_owner_intake(IntakeMode::Auto, "http_chat", "sửa lỗi build", &log), None);
        assert!(!log.exists(), "auto writes no admission record");

        let off = gate_owner_intake(IntakeMode::Off, "telegram", "sửa lỗi build", &log)
            .expect("off refuses");
        assert!(off.contains("off"), "{off}");
        assert!(!log.exists(), "off records nothing");

        let obs = gate_owner_intake(IntakeMode::Observe, "telegram", "sửa lỗi build", &log)
            .expect("observe does not launch");
        assert!(obs.contains("observe"), "{obs}");
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1);
        let rec: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(rec["status"], "PENDING_OWNER_APPROVAL");
        assert_eq!(rec["channel"], "telegram");
        assert_eq!(rec["message"], "sửa lỗi build");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_dsh_observe_vs_auto_admission_and_event_batching() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        // Create 4 burst events targeting the same module (`91s03_matcher`)
        let burst_events = vec![
            IncomingEvent {
                event_id: 1,
                source_scope: "github_ci".to_string(),
                target_module: "91s03_matcher".to_string(),
                sender_listed: true,
                addressed_to_agent: false, // Inferred candidate!
                is_bot: false,
                payload_summary: "CI warning on matcher index".to_string(),
                target_division: DivisionId::CoreEngineeringAndSystems,
            },
            IncomingEvent {
                event_id: 2,
                source_scope: "github_ci".to_string(),
                target_module: "91s03_matcher".to_string(),
                sender_listed: true,
                addressed_to_agent: false,
                is_bot: false,
                payload_summary: "Second CI event on matcher index".to_string(),
                target_division: DivisionId::CoreEngineeringAndSystems,
            },
        ];

        // 1. In OBSERVE mode, inferred candidates must return ObservedWouldAccept (no execution)
        mem.admission_mode = AdmissionMode::Observe;
        let dec_observe = evaluate_event_batch(&burst_events, &mem);
        assert_eq!(dec_observe.len(), 1, "Burst events on same module must be batched into 1");
        match &dec_observe[0] {
            AdmissionDecision::ObservedWouldAccept {
                merged_events_count,
                ..
            } => assert_eq!(*merged_events_count, 2),
            other => panic!("Expected ObservedWouldAccept, got {:?}", other),
        }

        // 2. In AUTO_BOUNDED mode, the exact same batch is accepted for execution
        mem.admission_mode = AdmissionMode::AutoBounded;
        let dec_auto = evaluate_event_batch(&burst_events, &mem);
        assert_eq!(dec_auto.len(), 1);
        match &dec_auto[0] {
            AdmissionDecision::Accept {
                merged_events_count,
                ..
            } => assert_eq!(*merged_events_count, 2),
            other => panic!("Expected Accept, got {:?}", other),
        }
    }

    #[test]
    fn test_50_step_session_hard_context_purge_keeps_tokens_under_ceiling() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = distill_vendor_repos_into_db1(&root).expect("Distill DB#1");

        // Simulate a 50-step verbose agent session accumulating huge message history
        let mut bloated_history: Vec<String> = Vec::new();
        for step in 1..=50 {
            bloated_history.push(format!(
                "Step {}: Long natural language discussion and verbose tool trace repeating 500 chars... {}",
                step,
                "A".repeat(800)
            ));
            if step % 10 == 0 {
                bloated_history.push(format!("Step {} error: failed mutex lock contention", step));
            }
        }

        let noisy_stdout = "Compiling foo v0.1.0\ntest a ... ok\ntest b ... ok\ntest result: ok. 2 passed; 0 failed\n";
        let purged = purge_and_rewrite_context_window(
            &mut mem,
            DivisionId::CoreEngineeringAndSystems,
            "SCALE_91S03_B2B",
            50,
            50,
            &bloated_history,
            noisy_stdout,
        );

        assert_eq!(
            purged.residual_scratch_bytes_after_flush, 0,
            "Volatile Hard Flush must leave 0 residual scratch bytes"
        );
        assert!(
            purged.raw_history_tokens_estimated > 10_000,
            "Raw history was >10k tokens"
        );
        assert!(
            purged.wire_frame_tokens_estimated <= 250,
            "Purged Cognitive Bytecode wire frame must stay ultra-compact (<= 250 tokens), got {}",
            purged.wire_frame_tokens_estimated
        );
    }
}
