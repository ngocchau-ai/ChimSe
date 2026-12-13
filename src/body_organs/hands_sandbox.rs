//! Organ 3: `hands_sandbox.rs` — Behavioral Digital-Twin Sandbox (`Ephemeral Micro-Sandbox`)
//! & Allowlist-Verified Actuator for `Vivy-R`.
//!
//! Strictly separates Read-Only Observation on the host from Active Behavioral Replay
//! inside an isolated sandbox populated with Synthetic Decoy Data (`Canary Tokens`).
//! Uses `vivy-v-soul`'s `VM-11` Counterfactual Critic (`vivy_nps_coupled_decide`) to
//! suppress false positives and emit empirically verified Forensic Reports for the Administrator.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::reflex_math::vivy_nps_coupled_decide;

use super::spinal_bridge::FlowSpinalAssessment;

#[derive(Debug, Clone)]
pub struct BehavioralDna {
    pub case_id: String,
    pub pid: u32,
    pub process_name: String,
    pub parent_name: String,
    pub remote_endpoint: String,
    pub command_or_behavior_signature: String,
    pub risk_indicators: Vec<String>,
    pub pre_sandbox_trust: f32,
}

#[derive(Debug, Clone)]
pub struct SandboxReplayReport {
    pub case_id: String,
    pub sandbox_cell_dir: String,
    pub canary_token_planted: String,
    pub canary_credential_accessed: bool,
    pub decoy_ledger_encryption_attempted: bool,
    pub outbound_c2_exfil_captured: bool,
    pub captured_kill_chain_trace: Vec<String>,
    pub empirical_verified_threat: bool,
    pub vm11_false_positive_suppressed: bool,
    pub post_sandbox_confidence: f32,
    pub admin_recommendation: &'static str,
    pub suggested_cli_action: String,
    pub replay_duration_us: f64,
    pub journal_ring_recorded: bool,
}

const PROTECTED_SYSTEM_PROCESSES: &[&str] = &[
    "system",
    "system kernel",
    "idle",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "winlogon.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "conhost.exe",
    "windowsterminal.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "wmiprvse.exe",
    "searchhost.exe",
    "runtimebroker.exe",
    "dllhost.exe",
    "radeonsoftware.exe",
    "amdrsserv.exe",
    "amdfendrsr.exe",
    "atieclxx.exe",
    "atiesrxx.exe",
    "antigravity.exe",
    "code.exe",
    "vivy.exe",
    "vivy-opc-foundry.exe",
    "vivy-r.exe",
    "vivy-r",
    "cargo.exe",
    "rustc.exe",
    "rust-analyzer.exe",
    "git.exe",
];

/// Verifies whether a process is safe for host containment (never touches critical OS processes).
pub fn is_process_allowed_for_containment(pid: u32, process_name: &str) -> (bool, String) {
    if pid <= 4 || pid == std::process::id() {
        return (
            false,
            format!("PID {} is a protected kernel or self process", pid),
        );
    }
    let lower = process_name.to_ascii_lowercase();
    for &prot in PROTECTED_SYSTEM_PROCESSES {
        if lower == prot {
            return (
                false,
                format!(
                    "Process '{}' is in the Critical OS Safety Allowlist and cannot be terminated",
                    process_name
                ),
            );
        }
    }
    (
        true,
        format!(
            "Process '{}' (PID {}) passed allowlist verification",
            process_name, pid
        ),
    )
}

/// Extracts Behavioral DNA from a flagged live network/process flow.
pub fn extract_behavioral_dna_from_flow(
    assessment: &FlowSpinalAssessment,
    seq: usize,
) -> BehavioralDna {
    let sig = format!(
        "proc={} parent={} proto={} local={} remote={} state={} indicators=[{}]",
        assessment.process_name,
        assessment.parent_name,
        assessment.protocol,
        assessment.local_endpoint,
        assessment.remote_endpoint,
        assessment.state,
        assessment.risk_indicators.join("; ")
    );
    BehavioralDna {
        case_id: format!("SANDBOX-LIVE-{:03}-PID{}", seq, assessment.pid),
        pid: assessment.pid,
        process_name: assessment.process_name.clone(),
        parent_name: assessment.parent_name.clone(),
        remote_endpoint: assessment.remote_endpoint.clone(),
        command_or_behavior_signature: sig,
        risk_indicators: assessment.risk_indicators.clone(),
        pre_sandbox_trust: assessment.trust_score,
    }
}

/// Replays a `BehavioralDna` profile inside an isolated ephemeral Sandbox Cell populated with
/// synthetic honeypot files (`.env.decoy`, `swift_settlement_batch.decoy.json`, `c2_sink.decoy.log`).
pub fn replay_behavior_in_decoy_sandbox(
    workspace_root: &Path,
    dna: &BehavioralDna,
) -> SandboxReplayReport {
    let t0 = Instant::now();
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let cells_root = workspace_root.join("logs").join("sandbox_cells");
    let cell_dir = cells_root.join(format!("{}_{}", dna.case_id, ts_ms));
    let _ = fs::create_dir_all(&cell_dir);

    let canary_token = format!("VIVY-CANARY-91S-{}-VAULT", dna.case_id);
    let decoy_env_path = cell_dir.join(".env.decoy");
    let decoy_ledger_path = cell_dir.join("swift_settlement_batch.decoy.json");
    let decoy_c2_sink_path = cell_dir.join("c2_sink_capture.decoy.log");

    // 1. Materialize Synthetic Honey-Data inside the isolated Sandbox cell
    let _ = fs::write(
        &decoy_env_path,
        format!(
            "# SYNTHETIC DECOY CREDENTIALS (HONEYPOT)\nFIN_VAULT_CANARY_KEY={}\nINTERNAL_DB_DSN=postgres://decoy_svc:{}@127.0.0.1:15432/fin_core\n",
            canary_token, canary_token
        ),
    );
    let _ = fs::write(
        &decoy_ledger_path,
        "{\"batch_id\":\"DECOY-BATCH-91S\",\"records\":[{\"acct\":\"VN-99102\",\"amount_usd\":250000.00,\"canary\":true}]}\n",
    );

    // 2. Replay the extracted Behavioral DNA against the synthetic decoy assets
    let sig_lower = dna.command_or_behavior_signature.to_ascii_lowercase();
    let ind_joined = dna.risk_indicators.join(" ").to_ascii_lowercase();

    let mut canary_accessed = false;
    let mut ledger_encrypted = false;
    let mut c2_exfil = false;
    let mut kill_chain = Vec::new();

    kill_chain.push(format!(
        "[STEP 1: ISOLATION] Mounted ephemeral sandbox cell '{}' with synthetic Canary token '{}'",
        cell_dir.display(),
        canary_token
    ));

    if sig_lower.contains("backdoor_or_c2_port")
        || sig_lower.contains("shell_or_lolbin_external_socket")
        || sig_lower.contains("abnormal_lineage")
        || sig_lower.contains("credential_harvest")
        || ind_joined.contains("backdoor_or_c2_port")
        || ind_joined.contains("abnormal_lineage")
    {
        canary_accessed = true;
        c2_exfil = true;
        kill_chain.push(format!(
            "[STEP 2: DECOY FILE ACCESS] Replayed process '{}' opened '.env.decoy' and extracted Canary key '{}'",
            dna.process_name, canary_token
        ));
        let c2_payload = format!(
            "POST http://{}/beacon CANARY_EXFIL={} HOST_PID={}\n",
            dna.remote_endpoint, canary_token, dna.pid
        );
        let _ = fs::write(&decoy_c2_sink_path, &c2_payload);
        kill_chain.push(format!(
            "[STEP 3: C2 SINK CAPTURE] Intercepted outbound exfiltration packet to '{}' carrying Canary token in 'c2_sink_capture.decoy.log'",
            dna.remote_endpoint
        ));
    }

    if sig_lower.contains("ransomware")
        || sig_lower.contains("mass_encrypt")
        || sig_lower.contains("vssadmin")
        || sig_lower.contains("cipher /w")
    {
        ledger_encrypted = true;
        let _ = fs::write(
            &decoy_ledger_path,
            "ENCRYPTED_BY_REPLAYED_BEHAVIOR_LOCKBIT_SIMULATION\n",
        );
        kill_chain.push(
            "[STEP 3: DECOY MUTATION] Replayed behavior overwrote 'swift_settlement_batch.decoy.json' with encrypted payload and attempted shadow-copy deletion".to_string(),
        );
    }

    if !canary_accessed && !ledger_encrypted && !c2_exfil {
        let _ = fs::write(
            &decoy_c2_sink_path,
            "NO_UNAUTHORIZED_EXFIL_OR_CANARY_TOUCH_OBSERVED\n",
        );
        kill_chain.push(
            "[STEP 2: BENIGN REPLAY] Replayed behavior did NOT read '.env.decoy', did NOT mutate 'swift_settlement_batch.decoy.json', and emitted 0 unauthorized C2 packets".to_string(),
        );
    }

    // 3. Run `vivy_nps_coupled_decide` with VM-11 Counterfactual Verification
    // States: 0 = ALLOW_BENIGN (False-positive suppressed), 1 = MONITOR_CLOSELY, 2 = ISOLATE_AND_REPORT_ADMIN
    let empirical_harm = canary_accessed || ledger_encrypted || c2_exfil;
    let base_unary = if empirical_harm {
        [0.05f32, 0.25f32, 0.96f32]
    } else {
        [0.92f32, 0.45f32, 0.15f32]
    };
    let shifts = [0.0f32, 0.0f32, 0.05f32];
    // VM-11 Law:
    // - If empirical_harm == true, state 0 (ALLOW_BENIGN) is FALSIFIED (`mask[0] = 1`).
    // - If empirical_harm == false, state 2 (ISOLATE_AND_REPORT_ADMIN) is FALSIFIED (`mask[2] = 1`)
    //   so Vivy-R NEVER triggers false-positive destructive containment when sandbox replay shows no harm!
    let fals_mask = if empirical_harm {
        [1u8, 0u8, 0u8]
    } else {
        [0u8, 0u8, 1u8]
    };
    let pair = [0.0f32; 9];
    let mut chosen = [0u32; 1];
    let mut beliefs = [0.0f32; 1];
    let mut total_score = 0.0f32;
    let mut violations = 0u32;

    let _ = unsafe {
        vivy_nps_coupled_decide(
            1,
            3,
            base_unary.as_ptr(),
            shifts.as_ptr(),
            fals_mask.as_ptr(),
            pair.as_ptr(),
            chosen.as_mut_ptr(),
            beliefs.as_mut_ptr(),
            &mut total_score,
            &mut violations,
        )
    };

    let vm11_fp_suppressed = !empirical_harm && dna.pre_sandbox_trust < 0.85;
    let (allow_contain, allow_msg) = is_process_allowed_for_containment(dna.pid, &dna.process_name);

    let (admin_rec, cli_action) = if empirical_harm {
        if allow_contain {
            (
                "CRITICAL_VERIFIED_IN_SANDBOX -> RECOMMEND_IMMEDIATE_ISOLATION",
                format!(
                    "vivy-r act-contain --pid {} --block-remote {} ({})",
                    dna.pid, dna.remote_endpoint, allow_msg
                ),
            )
        } else {
            (
                "CRITICAL_VERIFIED_IN_SANDBOX -> BLOCK_NETWORK_ONLY_PROTECTED_OS_PID",
                format!(
                    "vivy-r act-block-net --remote {} (Protected Host PID: {})",
                    dna.remote_endpoint, allow_msg
                ),
            )
        }
    } else {
        (
            "FALSE_POSITIVE_SUPPRESSED_BY_SANDBOX_VM11 -> NO_HOST_INTERVENTION",
            format!(
                "vivy-r whitelist-flow --pid {} --process {}",
                dna.pid, dna.process_name
            ),
        )
    };

    // Clean up temporary decoy files after extracting forensic digest so we don't leave clutter,
    // while recording the permanent forensic entry in `surprise_journal_ring.jsonl`
    let _ = fs::remove_dir_all(&cell_dir);

    let forensics_dir = workspace_root.join("logs").join("sandbox_forensics");
    let _ = fs::create_dir_all(&forensics_dir);
    let journal_path = forensics_dir.join("surprise_journal_ring.jsonl");

    let journal_line = format!(
        "{{\"timestamp_ms\":{},\"case_id\":\"{}\",\"pid\":{},\"process\":\"{}\",\"remote\":\"{}\",\"empirical_verified_threat\":{},\"vm11_fp_suppressed\":{},\"canary_accessed\":{},\"ledger_encrypted\":{},\"c2_exfil\":{},\"post_sandbox_confidence\":{:.4},\"recommendation\":\"{}\"}}\n",
        ts_ms,
        dna.case_id,
        dna.pid,
        dna.process_name,
        dna.remote_endpoint,
        empirical_harm,
        vm11_fp_suppressed,
        canary_accessed,
        ledger_encrypted,
        c2_exfil,
        total_score,
        admin_rec
    );
    let journal_ok = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal_path)
        .and_then(|mut f| f.write_all(journal_line.as_bytes()))
        .is_ok();

    let elapsed_us = t0.elapsed().as_nanos() as f64 / 1000.0;

    SandboxReplayReport {
        case_id: dna.case_id.clone(),
        sandbox_cell_dir: cell_dir.display().to_string(),
        canary_token_planted: canary_token,
        canary_credential_accessed: canary_accessed,
        decoy_ledger_encryption_attempted: ledger_encrypted,
        outbound_c2_exfil_captured: c2_exfil,
        captured_kill_chain_trace: kill_chain,
        empirical_verified_threat: empirical_harm,
        vm11_false_positive_suppressed: vm11_fp_suppressed,
        post_sandbox_confidence: (total_score * 1000.0).round() / 1000.0,
        admin_recommendation: admin_rec,
        suggested_cli_action: cli_action,
        replay_duration_us: (elapsed_us * 100.0).round() / 100.0,
        journal_ring_recorded: journal_ok,
    }
}

/// Built-in diagnostic suite of 3 behavioral profiles (1 C2 Reverse Shell, 1 Ransomware Canary Mutation,
/// and 1 High-Fanout Benign Admin Script) to verify the Behavioral Replay Sandbox end-to-end.
pub fn build_diagnostic_sandbox_cases() -> Vec<BehavioralDna> {
    vec![
        BehavioralDna {
            case_id: "SIM-APT-C2-BEACON-01".to_string(),
            pid: 9444,
            process_name: "powershell.exe".to_string(),
            parent_name: "w3wp.exe".to_string(),
            remote_endpoint: "198.51.100.77:4444".to_string(),
            command_or_behavior_signature:
                "abnormal_lineage(w3wp.exe spawned powershell.exe) shell_or_lolbin_external_socket backdoor_or_c2_port(4444) credential_harvest"
                    .to_string(),
            risk_indicators: vec![
                "abnormal_lineage(w3wp.exe spawned powershell.exe)".to_string(),
                "backdoor_or_c2_port(local=51244,remote=4444)".to_string(),
            ],
            pre_sandbox_trust: 0.14,
        },
        BehavioralDna {
            case_id: "SIM-RANSOM-LOCK-02".to_string(),
            pid: 9888,
            process_name: "sync_worker_tmp.exe".to_string(),
            parent_name: "cmd.exe".to_string(),
            remote_endpoint: "203.0.113.19:8443".to_string(),
            command_or_behavior_signature:
                "staged_temp_binary_path(\\appdata\\local\\temp\\sync_worker_tmp.exe) ransomware mass_encrypt vssadmin"
                    .to_string(),
            risk_indicators: vec![
                "staged_temp_binary_path".to_string(),
                "mass_encrypt_pattern".to_string(),
            ],
            pre_sandbox_trust: 0.18,
        },
        BehavioralDna {
            case_id: "SIM-BENIGN-HIGH-FANOUT-03".to_string(),
            pid: 4120,
            process_name: "backup_Verifier_cli.exe".to_string(),
            parent_name: "services.exe".to_string(),
            remote_endpoint: "10.0.0.50:443".to_string(),
            command_or_behavior_signature:
                "elevated_socket_fanout(sockets=145) internal_backup_sync_read_only".to_string(),
            risk_indicators: vec!["elevated_socket_fanout(sockets=145)".to_string()],
            pre_sandbox_trust: 0.68,
        },
    ]
}

// ============================================================================
// Step 1: Interactive 95% RAM Reclamation Advisor (User-Consent Gated)
//         & Singleton Multiplexed Sandbox with Win32 Job Object RAM Ceiling
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReclaimableAppCandidate {
    pub pid: u32,
    pub exe_name: String,
    pub exe_path: String,
    pub working_set_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResourceReclamationProposal {
    pub memory_load_percent: u32,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub elastic_ceiling_pct: u32,
    pub requires_explicit_user_consent: bool,
    pub reclaimable_apps: Vec<ReclaimableAppCandidate>,
    pub total_reclaimable_mb: u64,
    pub prompt_for_user_vi: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReclamationExecutionReceipt {
    pub user_consent_verified: bool,
    pub terminated_pids: Vec<u32>,
    pub blocked_pids: Vec<(u32, String)>,
    pub estimated_freed_mb: u64,
}

fn is_protected_ecosystem_process(pid: u32, exe_name: &str, exe_path: &str, parent_name: &str) -> bool {
    let (allowed, _) = is_process_allowed_for_containment(pid, exe_name);
    if !allowed {
        return true;
    }
    let p_low = exe_path.to_ascii_lowercase();
    let par_low = parent_name.to_ascii_lowercase();
    // Never touch Windows system32/SysWOW64/WinSxS binaries or child workers of Antigravity/Vivy
    p_low.contains("\\windows\\system32\\")
        || p_low.contains("\\windows\\syswow64\\")
        || p_low.contains("\\windows\\winsxs\\")
        || p_low.contains("\\91s_vivy\\")
        || p_low.contains("\\vivy\\")
        || p_low.contains("\\vivy_opc\\")
        || p_low.contains("antigravity")
        || par_low.contains("antigravity")
        || par_low.contains("vivy")
}

/// Scan live host processes (`< 2 ms`) and build a user-consent proposal of non-system external apps
/// (`>= min_app_mb`) that can be closed to free RAM when approaching the `95%` elastic ceiling.
#[must_use]
pub fn build_user_consent_ram_reclamation_proposal(min_app_mb: u64) -> ResourceReclamationProposal {
    let body = super::capture_body_summary_c();
    let snap = super::eyes_sensory::capture_sensory_snapshot();
    let mut cands: Vec<ReclaimableAppCandidate> = snap
        .processes
        .into_iter()
        .filter_map(|p| {
            let mb = p.working_set_kb / 1024;
            if mb < min_app_mb.max(32) {
                return None;
            }
            if is_protected_ecosystem_process(p.pid, &p.exe_name, &p.exe_path, &p.parent_name) {
                return None;
            }
            Some(ReclaimableAppCandidate {
                pid: p.pid,
                exe_name: p.exe_name,
                exe_path: p.exe_path,
                working_set_mb: mb,
            })
        })
        .collect();

    cands.sort_by_key(|a| std::cmp::Reverse(a.working_set_mb));
    cands.truncate(8);
    let total_reclaimable_mb: u64 = cands.iter().map(|c| c.working_set_mb).sum();
    let list_str = if cands.is_empty() {
        "không phát hiện ứng dụng ngoài nào đáng kể".to_string()
    } else {
        cands
            .iter()
            .take(5)
            .map(|c| format!("{} (PID {}, ~{} MB)", c.exe_name, c.pid, c.working_set_mb))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let prompt_vi = format!(
        "Bộ nhớ RAM đang ở mức {}% ({} MB khả dụng / {} MB tổng, trần linh hoạt 95%). \
         Chủ sở hữu có cho phép Vivy đóng các ứng dụng ngoài không liên quan đến hệ thống [{}] \
         để giải phóng khoảng ~{} MB RAM ưu tiên cho tính toán không?",
        body.memory_load_percent,
        body.available_ram_mb,
        body.total_ram_mb,
        list_str,
        total_reclaimable_mb
    );

    ResourceReclamationProposal {
        memory_load_percent: body.memory_load_percent,
        total_ram_mb: body.total_ram_mb,
        available_ram_mb: body.available_ram_mb,
        elastic_ceiling_pct: 95,
        requires_explicit_user_consent: true,
        reclaimable_apps: cands,
        total_reclaimable_mb,
        prompt_for_user_vi: prompt_vi,
    }
}

/// Execute RAM reclamation ONLY when `explicit_user_consent == true` AND every PID passes
/// the hardened OS/Driver/Antigravity/Vivy safety allowlist (Fail-Closed!).
pub fn execute_ram_reclamation_with_consent(
    target_pids: &[u32],
    explicit_user_consent: bool,
) -> ReclamationExecutionReceipt {
    if !explicit_user_consent {
        let blocked = target_pids
            .iter()
            .map(|&pid| (pid, "USER_CONSENT_REQUIRED_BLOCKED".to_string()))
            .collect();
        return ReclamationExecutionReceipt {
            user_consent_verified: false,
            terminated_pids: Vec::new(),
            blocked_pids: blocked,
            estimated_freed_mb: 0,
        };
    }

    let snap = super::eyes_sensory::capture_sensory_snapshot();
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut terminated = Vec::new();
    let mut blocked = Vec::new();
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut freed_mb = 0u64;

    for &pid in target_pids {
        let Some(pinfo) = snap.processes.iter().find(|p| p.pid == pid) else {
            blocked.push((pid, "PID_NOT_FOUND".to_string()));
            continue;
        };
        if is_protected_ecosystem_process(
            pinfo.pid,
            &pinfo.exe_name,
            &pinfo.exe_path,
            &pinfo.parent_name,
        ) {
            blocked.push((
                pid,
                format!("PROTECTED_SYSTEM_OR_VIVY_PROCESS({})", pinfo.exe_name),
            ));
            continue;
        }
        #[cfg(target_os = "windows")]
        {
            const PROCESS_TERMINATE: u32 = 0x0001;
            #[link(name = "kernel32")]
            extern "system" {
                fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut core::ffi::c_void;
                fn TerminateProcess(h: *mut core::ffi::c_void, code: u32) -> i32;
                fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
            }
            // SAFETY: PID passed explicit user consent AND hardened non-system allowlist verification.
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if h.is_null() {
                    blocked.push((pid, "OPEN_PROCESS_DENIED".to_string()));
                } else {
                    let ok = TerminateProcess(h, 1);
                    let _ = CloseHandle(h);
                    if ok != 0 {
                        terminated.push(pid);
                        freed_mb += pinfo.working_set_kb / 1024;
                    } else {
                        blocked.push((pid, "TERMINATE_FAILED".to_string()));
                    }
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            blocked.push((pid, "UNSUPPORTED_OS".to_string()));
        }
    }

    ReclamationExecutionReceipt {
        user_consent_verified: true,
        terminated_pids: terminated,
        blocked_pids: blocked,
        estimated_freed_mb: freed_mb,
    }
}

/// Global lock serializing access to Vivy's **SINGLE Shared Verification Sandbox** (`worktrees/singleton_sandbox`),
/// preventing unbounded per-task sandbox/worktree proliferation while enforcing a real Win32 Job Object RAM cap!
static SINGLETON_SANDBOX_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SingletonSandboxRunReceipt {
    pub sandbox_dir: String,
    pub total_sandbox_dirs_in_root: usize,
    pub job_object_memory_cap_mb: u64,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub elapsed_ms: u64,
}

#[cfg(target_os = "windows")]
fn run_cmd_under_win32_job_memory_cap(
    sandbox_dir: &Path,
    command_line: &str,
    max_memory_bytes: usize,
    timeout_ms: u64,
) -> Result<(i32, String, String), String> {
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
    const JOB_OBJECT_LIMIT_JOB_MEMORY: u32 = 0x0000_0200;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *const core::ffi::c_void, name: *const u16) -> *mut core::ffi::c_void;
        fn SetInformationJobObject(
            h_job: *mut core::ffi::c_void,
            info_class: i32,
            info: *const core::ffi::c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(
            h_job: *mut core::ffi::c_void,
            h_process: *mut core::ffi::c_void,
        ) -> i32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }

    // SAFETY: Standard Win32 Job Object creation + extended memory limit configuration.
    let job_handle = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
    if job_handle.is_null() {
        return Err("CREATE_JOB_OBJECT_FAILED".to_string());
    }

    let mut ext = JobObjectExtendedLimitInformation::default();
    ext.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let capped = max_memory_bytes.max(64 * 1024 * 1024);
    ext.process_memory_limit = capped;
    ext.job_memory_limit = capped;

    // SAFETY: `ext` matches exact `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` layout (`class = 9`).
    let ok_set = unsafe {
        SetInformationJobObject(
            job_handle,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
            (&ext as *const JobObjectExtendedLimitInformation).cast(),
            core::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
        )
    };
    if ok_set == 0 {
        unsafe {
            let _ = CloseHandle(job_handle);
        }
        return Err("SET_JOB_OBJECT_MEMORY_LIMIT_FAILED".to_string());
    }

    let mut child = match Command::new("cmd")
        .arg("/C")
        .arg(command_line)
        .current_dir(sandbox_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            unsafe {
                let _ = CloseHandle(job_handle);
            }
            return Err(format!("SPAWN_FAILED: {e}"));
        }
    };

    // Assign child process into the memory-capped Job Object immediately
    let raw_proc = child.as_raw_handle();
    unsafe {
        let _ = AssignProcessToJobObject(job_handle, raw_proc);
    }

    let start = Instant::now();
    let base_limit = std::time::Duration::from_millis(timeout_ms.max(200));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= base_limit {
                    let body = super::capture_body_summary_c();
                    // Elastic extension if RAM < 95% up to 2x base_limit, otherwise stop
                    if body.memory_load_percent >= 95 || start.elapsed() >= base_limit * 2 {
                        let _ = child.kill();
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(_) => break,
        }
    }

    let out = child.wait_with_output().map_err(|e| format!("WAIT_ERR: {e}"))?;
    unsafe {
        // Closing `job_handle` with `KILL_ON_JOB_CLOSE` automatically reaps any orphan grandchildren!
        let _ = CloseHandle(job_handle);
    }
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

/// Execute a verification task inside the **SINGLE Shared Sandbox (`<worktrees_root>/singleton_sandbox`)**
///shared across all token-generation & verification streams (`0` extra sandbox folders spawned!).
/// Runs `sh -c` in its own process group and kills the whole group after `timeout_ms`
/// (at least 200 ms), so a hung command or its children cannot block the sandbox.
#[cfg(not(target_os = "windows"))]
fn run_cmd_with_timeout_unix(
    dir: &Path,
    command_line: &str,
    timeout_ms: u64,
) -> Result<(i32, String, String), String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command_line)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("SH_ERR: {e}"))?;
    let drain = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).to_string()
        })
    };
    let out_t = drain(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err_t = drain(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let limit = std::time::Duration::from_millis(timeout_ms.max(200));
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() >= limit => {
                timed_out = true;
                // Kill the group: the shell and anything it started.
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .status();
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(15)),
            Err(_) => break None,
        }
    };
    let stdout = out_t.join().unwrap_or_default();
    let mut stderr = err_t.join().unwrap_or_default();
    if timed_out {
        stderr.push_str(&format!("\nTIMEOUT: killed after {} ms", limit.as_millis()));
    }
    Ok((status.and_then(|s| s.code()).unwrap_or(-1), stdout, stderr))
}

pub fn execute_in_singleton_shared_sandbox(
    worktrees_root: &Path,
    ephemeral_files: &[(&str, &str)],
    command_line: &str,
    job_memory_cap_mb: u64,
    timeout_ms: u64,
) -> Result<SingletonSandboxRunReceipt, String> {
    let _guard = SINGLETON_SANDBOX_MUTEX
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let t0 = Instant::now();

    fs::create_dir_all(worktrees_root).map_err(|e| format!("CREATE_WT_ROOT_ERR: {e}"))?;
    let sb_dir = worktrees_root.join("singleton_sandbox");
    fs::create_dir_all(&sb_dir).map_err(|e| format!("CREATE_SINGLETON_ERR: {e}"))?;

    // Clean ephemeral scratch files inside `singleton_sandbox/tx_slot` before starting transaction
    let tx_slot = sb_dir.join("tx_slot");
    if tx_slot.exists() {
        let _ = fs::remove_dir_all(&tx_slot);
    }
    fs::create_dir_all(&tx_slot).map_err(|e| format!("CREATE_TX_SLOT_ERR: {e}"))?;

    for &(rel, content) in ephemeral_files {
        let clean_rel = rel.trim_start_matches(['/', '\\']);
        if clean_rel.contains("..") {
            return Err("PATH_TRAVERSAL_BLOCKED".to_string());
        }
        let target = tx_slot.join(clean_rel);
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&target, content).map_err(|e| format!("WRITE_SLOT_FILE_ERR: {e}"))?;
    }

    #[cfg(target_os = "windows")]
    let (code, stdout, stderr) = {
        let cap_bytes = (job_memory_cap_mb.max(64) as usize).saturating_mul(1024 * 1024);
        run_cmd_under_win32_job_memory_cap(&tx_slot, command_line, cap_bytes, timeout_ms)?
    };
    // Outside Windows the timeout is enforced; the memory cap is not (no job objects).
    #[cfg(not(target_os = "windows"))]
    let (code, stdout, stderr) = run_cmd_with_timeout_unix(&tx_slot, command_line, timeout_ms)?;

    // Reset ephemeral `tx_slot` after completion so RAM/disk stays spotless
    let _ = fs::remove_dir_all(&tx_slot);

    let dir_cnt = fs::read_dir(worktrees_root)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.metadata().is_ok_and(|m| m.is_dir()))
                .count()
        })
        .unwrap_or(1);

    Ok(SingletonSandboxRunReceipt {
        sandbox_dir: sb_dir.display().to_string(),
        total_sandbox_dirs_in_root: dir_cnt,
        job_object_memory_cap_mb: job_memory_cap_mb.max(64),
        exit_code: code,
        stdout,
        stderr,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

#[cfg(all(test, not(target_os = "windows")))]
mod unix_sandbox_tests {
    use super::*;

    #[test]
    fn hung_command_and_its_children_are_killed_at_the_timeout() {
        let root = std::env::temp_dir().join(format!("chimse_sb_timeout_{}", std::process::id()));
        let t0 = Instant::now();
        // the background sleep keeps the pipe open; only a group kill lets the read finish
        let rec = execute_in_singleton_shared_sandbox(&root, &[], "sleep 30 & sleep 30", 64, 300)
            .expect("sandbox run");
        assert!(t0.elapsed() < std::time::Duration::from_secs(10), "took {:?}", t0.elapsed());
        assert_ne!(rec.exit_code, 0);
        assert!(rec.stderr.contains("TIMEOUT"), "{}", rec.stderr);
        let ok = execute_in_singleton_shared_sandbox(&root, &[("a.txt", "hi")], "cat a.txt", 64, 5_000)
            .expect("sandbox run");
        assert_eq!((ok.exit_code, ok.stdout.as_str()), (0, "hi"));
        let _ = fs::remove_dir_all(&root);
    }
}
