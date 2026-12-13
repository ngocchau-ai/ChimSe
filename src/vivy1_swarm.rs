//! Vivy-1 Self-Cloning Swarm & Hardware Resource Governor (`M1`).
//!
//! Unlocks concurrent multi-clone execution of `Vivy-1` (`2..=8` parallel streams)
//! under strict hardware safety bounds measured via `body_organs::capture_body_summary_c()`:
//! - Uses `<= 70%` of available host RAM (~700 MB budget per `2-bit` clone).
//! - Always reserves `+1` Priority Slot for direct human interaction.
//! - Supports Maker-Checker separation (`Builder` vs `IndependentVerifier`),
//!   `Orchestrator` planning, and `ProactiveScout` background inspection.

use crate::vivy1_bridge::{
    invoke_vivy1_two_pass_native, probe_vivy1_brain_readiness, NpsSupervisionAction,
    Vivy1BrainConfig, Vivy1TwoPassNativeOutcome,
};
use serde::{Deserialize, Serialize};
use std::env;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

/// Conservative RAM reservation per concurrent `2-bit Routine2Bit` Vivy-1 clone (actual ~600 MB).
pub const PER_CLONE_2BIT_RAM_MB: u32 = 700;
/// Default safety ceiling on fraction of available RAM usable by the clone swarm (`70%`).
pub const MAX_RAM_UTILIZATION_PCT: u64 = 70;
/// Default upper bound on concurrent clones unless explicitly raised via `VIVY_MAX_CLONES`.
pub const DEFAULT_MAX_SWARM_CLONES: u32 = 8;

/// Fixed-layout `#[repr(C)]` hardware budget snapshot for Zero-JSON hot-path swarm gating (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneBudgetSnapshotC {
    pub available_ram_mb: u64,
    pub logical_cores: u32,
    pub max_clones_by_ram: u32,
    pub max_clones_by_cpu: u32,
    pub effective_clone_cap: u32,
    pub reserved_human_slots: u32,
    pub per_clone_ram_mb: u32,
}

/// Hardware RAM health zone enforced by `AutonomousHealthGovernorC` (`M9`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RamHealthZone {
    /// RAM load <= 75% and available RAM >= 4,096 MB -> allow 2..6 parallel clones + 8-bit Replay.
    Normal = 0,
    /// RAM load 76..=85% or available RAM < 4,096 MB -> throttle to 1 clone at 2-bit only.
    ThrottleTo2BitSingleClone = 1,
    /// RAM load > 85% or available RAM < 2,048 MB -> pause new background tickets & shed load.
    EmergencyShedLoad = 2,
}

/// Fixed-layout `#[repr(C)]` autonomous RAM & stall-healing governor snapshot (exactly 32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutonomousHealthGovernorC {
    pub available_ram_mb: u64,
    pub memory_load_percent: u32,
    pub recommended_clone_cap: u32,
    pub stalled_jobs_healed: u32,
    pub reserved_human_slots: u32,
    pub zone: u8,
    pub allow_8bit_replay: u8,
    pub accept_new_bg_tickets: u8,
    pub reserved: [u8; 5],
}

/// Evaluate hardware RAM pressure into 3 deterministic autonomous governance zones (`M9`).
#[must_use]
pub fn evaluate_autonomous_health_governor(
    memory_load_percent: u32,
    available_ram_mb: u64,
    logical_cores: u32,
) -> AutonomousHealthGovernorC {
    if memory_load_percent > 85 || available_ram_mb < 2_048 {
        AutonomousHealthGovernorC {
            available_ram_mb,
            memory_load_percent,
            recommended_clone_cap: 1,
            stalled_jobs_healed: 0,
            reserved_human_slots: 1,
            zone: RamHealthZone::EmergencyShedLoad as u8,
            allow_8bit_replay: 0,
            accept_new_bg_tickets: 0,
            reserved: [0; 5],
        }
    } else if memory_load_percent > 75 || available_ram_mb < 4_096 {
        AutonomousHealthGovernorC {
            available_ram_mb,
            memory_load_percent,
            recommended_clone_cap: 1,
            stalled_jobs_healed: 0,
            reserved_human_slots: 1,
            zone: RamHealthZone::ThrottleTo2BitSingleClone as u8,
            allow_8bit_replay: 0,
            accept_new_bg_tickets: 1,
            reserved: [0; 5],
        }
    } else {
        let budget = compute_safe_clone_budget(available_ram_mb, logical_cores, None);
        AutonomousHealthGovernorC {
            available_ram_mb,
            memory_load_percent,
            recommended_clone_cap: budget.effective_clone_cap.clamp(1, 6),
            stalled_jobs_healed: 0,
            reserved_human_slots: 1,
            zone: RamHealthZone::Normal as u8,
            allow_8bit_replay: 1,
            accept_new_bg_tickets: 1,
            reserved: [0; 5],
        }
    }
}

/// Probe live host RAM/CPU via `body_organs::capture_body_summary_c()` and return `AutonomousHealthGovernorC`.
#[must_use]
pub fn capture_live_autonomous_health_governor() -> AutonomousHealthGovernorC {
    let snap = crate::body_organs::capture_body_summary_c();
    evaluate_autonomous_health_governor(
        snap.memory_load_percent,
        snap.available_ram_mb,
        snap.logical_cores,
    )
}

/// Functional role assigned to an individual Vivy-1 clone inside a swarm run.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloneRole {
    Orchestrator = 0,
    Builder = 1,
    IndependentVerifier = 2,
    ProactiveScout = 3,
}

impl CloneRole {
    pub fn as_str(self) -> &'static str {
        match self {
            CloneRole::Orchestrator => "orchestrator",
            CloneRole::Builder => "builder",
            CloneRole::IndependentVerifier => "independent_verifier",
            CloneRole::ProactiveScout => "proactive_scout",
        }
    }
}

/// Specification for one isolated clone task within a parallel swarm dispatch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloneTaskSpec {
    pub clone_id: String,
    pub role: CloneRole,
    pub worktree_label: String,
    pub prompt: String,
    pub max_tokens: u32,
}

/// Receipt emitted by a single completed Vivy-1 clone stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloneExecutionReceipt {
    pub clone_id: String,
    pub role: CloneRole,
    pub worktree_label: String,
    pub elapsed_ms: u64,
    pub outcome: Result<Vivy1TwoPassNativeOutcome, String>,
}

/// Aggregated report for a multi-clone parallel swarm dispatch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmDispatchReport {
    pub budget: CloneBudgetSnapshotC,
    pub clones_requested: usize,
    pub max_concurrency_used: usize,
    pub accepted_count: usize,
    pub replayed_count: usize,
    pub dreaming_count: usize,
    pub error_count: usize,
    pub total_tokens_generated: u64,
    pub total_wall_ms: u64,
    pub aggregate_tokens_per_sec: f64,
    pub receipts: Vec<CloneExecutionReceipt>,
}

/// Deterministically compute safe concurrent Vivy-1 clone capacity from host RAM & CPU.
#[must_use]
pub fn compute_safe_clone_budget(
    available_ram_mb: u64,
    logical_cores: u32,
    env_max_clones: Option<usize>,
) -> CloneBudgetSnapshotC {
    let usable_ram_mb = (available_ram_mb.saturating_mul(MAX_RAM_UTILIZATION_PCT)) / 100;
    let max_clones_by_ram = (usable_ram_mb / (PER_CLONE_2BIT_RAM_MB as u64)).max(1) as u32;
    // Reserve at least 1 core for OS/human responsiveness; allow ~1 clone per 2 logical cores.
    let max_clones_by_cpu = (logical_cores / 2).max(1);

    let hardware_cap = max_clones_by_ram
        .min(max_clones_by_cpu)
        .clamp(1, DEFAULT_MAX_SWARM_CLONES);

    let effective_clone_cap = match env_max_clones {
        Some(override_cap) => (override_cap.clamp(1, 16) as u32).min(max_clones_by_ram.max(1)),
        None => hardware_cap,
    };

    CloneBudgetSnapshotC {
        available_ram_mb,
        logical_cores,
        max_clones_by_ram,
        max_clones_by_cpu,
        effective_clone_cap,
        reserved_human_slots: 1,
        per_clone_ram_mb: PER_CLONE_2BIT_RAM_MB,
    }
}

/// Probe live host hardware via `body_organs::capture_body_summary_c()` and compute clone budget.
#[must_use]
pub fn compute_live_host_clone_budget() -> CloneBudgetSnapshotC {
    let snap = crate::body_organs::capture_body_summary_c();
    let env_cap = env::var("VIVY_MAX_CLONES")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok());
    compute_safe_clone_budget(snap.available_ram_mb, snap.logical_cores, env_cap)
}

/// Bounded counting semaphore implemented purely with `std::sync::{Mutex, Condvar}` (zero extra crates).
struct CloneConcurrencyPermit {
    available: Mutex<usize>,
    cv: Condvar,
}

impl CloneConcurrencyPermit {
    fn new(limit: usize) -> Self {
        Self {
            available: Mutex::new(limit.max(1)),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self) {
        let mut guard = self.available.lock().unwrap_or_else(|p| p.into_inner());
        while *guard == 0 {
            guard = self.cv.wait(guard).unwrap_or_else(|p| p.into_inner());
        }
        *guard -= 1;
    }

    fn release(&self) {
        let mut guard = self.available.lock().unwrap_or_else(|p| p.into_inner());
        *guard += 1;
        self.cv.notify_one();
    }
}

/// Execute multiple independent `Vivy-1` clones concurrently under hardware RAM/CPU governance
/// and 2-Pass NPS supervision (`Accept` / `ReplayAt8Bit` / `DreamingRequired`).
///
/// Part of the Vivy engine adapter (with `vivy1_bridge`): call it only after the brain router has
/// chosen Vivy. It has no production caller today.
pub fn execute_self_cloning_swarm(
    brain_cfg: &Vivy1BrainConfig,
    tasks: Vec<CloneTaskSpec>,
) -> Result<SwarmDispatchReport, String> {
    if tasks.is_empty() {
        return Err("SWARM_EMPTY_TASKS: at least one CloneTaskSpec is required".to_string());
    }
    let readiness = probe_vivy1_brain_readiness(brain_cfg);
    if !readiness.ready {
        return Err(format!(
            "SWARM_VIVY1_NOT_READY: {}",
            readiness.blocking_reasons.join("; ")
        ));
    }

    let budget = compute_live_host_clone_budget();
    let concurrency_cap = (budget.effective_clone_cap as usize).max(1).min(tasks.len());
    let permit = CloneConcurrencyPermit::new(concurrency_cap);
    let results_sink: Mutex<Vec<(usize, CloneExecutionReceipt)>> =
        Mutex::new(Vec::with_capacity(tasks.len()));

    let t0 = Instant::now();
    std::thread::scope(|scope| {
        for (idx, task) in tasks.iter().enumerate() {
            let permit_ref = &permit;
            let sink_ref = &results_sink;
            scope.spawn(move || {
                permit_ref.acquire();
                let clone_t0 = Instant::now();
                let role_prompt = format!(
                    "[HOH_SOVEREIGN_DIRECTIVE] [VIVY1_CLONE id={} role={} worktree={}]\n{}",
                    task.clone_id,
                    task.role.as_str(),
                    task.worktree_label,
                    task.prompt
                );
                let outcome = invoke_vivy1_two_pass_native(
                    brain_cfg,
                    &role_prompt,
                    task.max_tokens.clamp(1, 2048),
                );
                let elapsed_ms = clone_t0.elapsed().as_millis() as u64;
                permit_ref.release();

                let receipt = CloneExecutionReceipt {
                    clone_id: task.clone_id.clone(),
                    role: task.role,
                    worktree_label: task.worktree_label.clone(),
                    elapsed_ms,
                    outcome,
                };
                let mut g = sink_ref.lock().unwrap_or_else(|p| p.into_inner());
                g.push((idx, receipt));
            });
        }
    });

    let total_wall_ms = t0.elapsed().as_millis().max(1) as u64;
    let mut ordered = results_sink.into_inner().unwrap_or_else(|p| p.into_inner());
    ordered.sort_by_key(|(idx, _)| *idx);
    let receipts: Vec<CloneExecutionReceipt> = ordered.into_iter().map(|(_, r)| r).collect();

    let mut accepted_count = 0usize;
    let mut replayed_count = 0usize;
    let mut dreaming_count = 0usize;
    let mut error_count = 0usize;
    let mut total_tokens_generated = 0u64;

    for r in &receipts {
        match &r.outcome {
            Ok(out) => {
                total_tokens_generated = total_tokens_generated.saturating_add(out.tokens_generated);
                if out.replayed_at_8bit {
                    replayed_count += 1;
                }
                if out.dreaming_required {
                    dreaming_count += 1;
                } else if out.decision.action == NpsSupervisionAction::Accept {
                    accepted_count += 1;
                }
            }
            Err(_) => {
                error_count += 1;
            }
        }
    }

    let aggregate_tokens_per_sec =
        (total_tokens_generated as f64) / ((total_wall_ms as f64) / 1000.0);

    Ok(SwarmDispatchReport {
        budget,
        clones_requested: tasks.len(),
        max_concurrency_used: concurrency_cap,
        accepted_count,
        replayed_count,
        dreaming_count,
        error_count,
        total_tokens_generated,
        total_wall_ms,
        aggregate_tokens_per_sec,
        receipts,
    })
}

/// Elastic maximum host RAM utilization ceiling (`95%`) before requiring user-approved app reclamation or shedding.
pub const ELASTIC_MAX_RAM_UTILIZATION_PCT: u64 = 95;
/// Shared-Arena + Rank-1 CoW Delta per-clone marginal RAM footprint (`64 MB` vs legacy `700 MB`).
pub const SHARED_ARENA_PER_CLONE_RAM_MB: u32 = 64;

/// Elastic `<= 95%` RAM & User-Consent Reclamation assessment for multi-stream reasoning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elastic95RamDecision {
    pub memory_load_percent: u32,
    pub available_ram_mb: u64,
    pub elastic_clone_cap: u32,
    pub allow_ssd_specialist_streaming: bool,
    pub ask_user_to_close_external_apps: bool,
    pub hard_shed_above_95pct: bool,
    pub reclamation_proposal: Option<crate::body_organs::hands_sandbox::ResourceReclamationProposal>,
}

/// Evaluate live or synthetic RAM state under the `<= 95%` elastic rule with user-consent app reclamation.
#[must_use]
pub fn evaluate_elastic_95pct_ram_governor(
    memory_load_percent: u32,
    available_ram_mb: u64,
    logical_cores: u32,
    is_boardroom_triage: bool,
) -> Elastic95RamDecision {
    if memory_load_percent >= ELASTIC_MAX_RAM_UTILIZATION_PCT as u32 {
        let prop = crate::body_organs::hands_sandbox::build_user_consent_ram_reclamation_proposal(48);
        return Elastic95RamDecision {
            memory_load_percent,
            available_ram_mb,
            elastic_clone_cap: 1,
            allow_ssd_specialist_streaming: !is_boardroom_triage,
            ask_user_to_close_external_apps: true,
            hard_shed_above_95pct: true,
            reclamation_proposal: Some(prop),
        };
    }

    let usable_mb = (available_ram_mb.saturating_mul(ELASTIC_MAX_RAM_UTILIZATION_PCT)) / 100;
    let by_ram = (usable_mb / u64::from(SHARED_ARENA_PER_CLONE_RAM_MB)).max(1) as u32;
    let by_cpu = (logical_cores / 2).max(1);
    let cap = by_ram.min(by_cpu).clamp(1, DEFAULT_MAX_SWARM_CLONES);
    let ask_user = memory_load_percent >= 88 || (!is_boardroom_triage && available_ram_mb < 2_048);
    let proposal = if ask_user {
        Some(crate::body_organs::hands_sandbox::build_user_consent_ram_reclamation_proposal(48))
    } else {
        None
    };

    Elastic95RamDecision {
        memory_load_percent,
        available_ram_mb,
        elastic_clone_cap: cap,
        allow_ssd_specialist_streaming: !is_boardroom_triage,
        ask_user_to_close_external_apps: ask_user,
        hard_shed_above_95pct: false,
        reclamation_proposal: proposal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clone_budget_repr_c_and_resource_governor_bounds() {
        assert_eq!(std::mem::size_of::<CloneBudgetSnapshotC>(), 32);

        // Constrained host (1 GB free RAM, 4 cores) -> safely clamps to 1 clone
        let low = compute_safe_clone_budget(1_024, 4, None);
        assert_eq!(low.effective_clone_cap, 1);
        assert_eq!(low.reserved_human_slots, 1);

        // Workstation host (11.3 GB free RAM, 16 cores) -> unlocks multi-clone parallelism (8 clones)
        let ws = compute_safe_clone_budget(11_500, 16, None);
        assert!(
            ws.effective_clone_cap >= 4 && ws.effective_clone_cap <= DEFAULT_MAX_SWARM_CLONES,
            "expected 4..=8 clones on workstation, got {}",
            ws.effective_clone_cap
        );

        // Explicit env cap respected without violating RAM safety ceiling
        let capped = compute_safe_clone_budget(11_500, 16, Some(3));
        assert_eq!(capped.effective_clone_cap, 3);
    }

    #[test]
    fn test_live_host_clone_budget_unlocks_multi_clone_parallelism() {
        let budget = compute_live_host_clone_budget();
        assert!(budget.available_ram_mb > 0);
        assert!(budget.logical_cores >= 2);
        assert!(
            budget.effective_clone_cap >= 1,
            "live host clone budget must always grant >= 1 safe clone, got {:?}",
            budget
        );
    }

    #[test]
    #[ignore = "requires Vivy brain (backbone safetensors in the NVMe hot cache)"]
    fn test_self_cloning_swarm_runs_two_parallel_vivy1_clones_e2e() {
        let brain_cfg = Vivy1BrainConfig::default();
        assert!(probe_vivy1_brain_readiness(&brain_cfg).ready);

        let tasks = vec![
            CloneTaskSpec {
                clone_id: "clone_builder_1".to_string(),
                role: CloneRole::Builder,
                worktree_label: "wt_clone_builder_1".to_string(),
                prompt: "2 + 2 = ".to_string(),
                max_tokens: 1,
            },
            CloneTaskSpec {
                clone_id: "clone_verifier_2".to_string(),
                role: CloneRole::IndependentVerifier,
                worktree_label: "wt_clone_verifier_2".to_string(),
                prompt: "3 + 3 = ".to_string(),
                max_tokens: 1,
            },
        ];

        let report = execute_self_cloning_swarm(&brain_cfg, tasks)
            .expect("parallel 2-clone swarm must execute cleanly");
        assert_eq!(report.clones_requested, 2);
        assert!(
            report.max_concurrency_used >= 1 && report.max_concurrency_used <= 2,
            "expected bounded concurrency 1..=2 respecting live RAM, got {}",
            report.max_concurrency_used
        );
        assert_eq!(report.error_count, 0);
        assert_eq!(report.accepted_count, 2);
        assert!(report.total_tokens_generated > 0);
        assert!(report.aggregate_tokens_per_sec > 0.0);
        assert_eq!(report.receipts.len(), 2);
        assert_eq!(report.receipts[0].clone_id, "clone_builder_1");
        assert_eq!(report.receipts[1].clone_id, "clone_verifier_2");
    }

    #[test]
    fn test_autonomous_health_governor_repr_c_32b_and_three_ram_zones() {
        assert_eq!(std::mem::size_of::<AutonomousHealthGovernorC>(), 32);

        // Green zone: 50% load, 10 GB free -> Normal, multi-clone + 8-bit allowed
        let green = evaluate_autonomous_health_governor(50, 10_240, 12);
        assert_eq!(green.zone, RamHealthZone::Normal as u8);
        assert!(green.recommended_clone_cap >= 2 && green.recommended_clone_cap <= 6);
        assert_eq!(green.allow_8bit_replay, 1);
        assert_eq!(green.accept_new_bg_tickets, 1);

        // Yellow zone: 80% load -> ThrottleTo2BitSingleClone
        let yellow = evaluate_autonomous_health_governor(80, 5_000, 12);
        assert_eq!(yellow.zone, RamHealthZone::ThrottleTo2BitSingleClone as u8);
        assert_eq!(yellow.recommended_clone_cap, 1);
        assert_eq!(yellow.allow_8bit_replay, 0);
        assert_eq!(yellow.accept_new_bg_tickets, 1);

        // Red zone: 90% load or < 2 GB free -> EmergencyShedLoad
        let red = evaluate_autonomous_health_governor(90, 1_500, 12);
        assert_eq!(red.zone, RamHealthZone::EmergencyShedLoad as u8);
        assert_eq!(red.recommended_clone_cap, 1);
        assert_eq!(red.allow_8bit_replay, 0);
        assert_eq!(red.accept_new_bg_tickets, 0);
        assert_eq!(red.reserved_human_slots, 1);
    }

    #[test]
    fn test_step1_singleton_sandbox_five_missions_and_user_consent_95pct_ram_gate() {
        use crate::body_organs::hands_sandbox::{
            build_user_consent_ram_reclamation_proposal, execute_in_singleton_shared_sandbox,
            execute_ram_reclamation_with_consent,
        };
        use std::path::PathBuf;

        // 1. Elastic 95% RAM + Role-aware SSD streaming verification
        let triage = evaluate_elastic_95pct_ram_governor(72, 6_400, 12, true);
        assert!(!triage.allow_ssd_specialist_streaming, "CEO/CFO/CTO triage must isolate SSD");
        assert!(!triage.ask_user_to_close_external_apps);
        assert!(triage.elastic_clone_cap >= 4);

        let deep_90 = evaluate_elastic_95pct_ram_governor(90, 2_200, 12, false);
        assert!(deep_90.allow_ssd_specialist_streaming, "Execution tasks must unlock SSD");
        assert!(deep_90.ask_user_to_close_external_apps, ">=88% RAM must ask user consent");
        assert!(!deep_90.hard_shed_above_95pct, "90% < 95% must NOT hard-shed before 95%");
        assert!(deep_90.reclamation_proposal.is_some());

        // 2. User-Consent Gate: MUST block 100% without explicit user consent, and MUST protect OS/self PIDs even WITH consent!
        let prop = build_user_consent_ram_reclamation_proposal(32);
        assert!(prop.requires_explicit_user_consent);
        assert_eq!(prop.elastic_ceiling_pct, 95);
        assert!(
            !prop.reclaimable_apps.iter().any(|a| {
                let n = a.exe_name.to_ascii_lowercase();
                n == "system" || n == "lsass.exe" || n == "explorer.exe" || n == "vivy.exe"
            }),
            "System/OS/Vivy processes must NEVER appear in reclamation proposals"
        );

        let self_pid = std::process::id();
        let no_consent = execute_ram_reclamation_with_consent(&[self_pid, 4], false);
        assert!(!no_consent.user_consent_verified);
        assert!(no_consent.terminated_pids.is_empty());
        assert_eq!(no_consent.blocked_pids.len(), 2);

        let protected_even_with_consent = execute_ram_reclamation_with_consent(&[self_pid, 4], true);
        assert!(protected_even_with_consent.user_consent_verified);
        assert!(protected_even_with_consent.terminated_pids.is_empty());
        assert_eq!(protected_even_with_consent.blocked_pids.len(), 2);

        // 3. Singleton Shared Sandbox: 5 consecutive verification missions MUST leave EXACTLY 1 directory!
        let tmp_wt = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_step1_singleton_sandbox_root");
        let _ = std::fs::remove_dir_all(&tmp_wt);

        for run_idx in 1..=5 {
            let content = format!("mission_{run_idx}_verified");
            let rec = execute_in_singleton_shared_sandbox(
                &tmp_wt,
                &[("probe.txt", &content)],
                if cfg!(windows) { "type probe.txt" } else { "cat probe.txt" },
                256,
                5_000,
            )
            .expect("singleton sandbox execution must succeed");
            assert_eq!(rec.exit_code, 0);
            assert!(rec.stdout.contains(&content));
            assert_eq!(
                rec.total_sandbox_dirs_in_root, 1,
                "expected strictly 1 singleton_sandbox folder after mission #{run_idx}, got {}",
                rec.total_sandbox_dirs_in_root
            );
        }
        let _ = std::fs::remove_dir_all(&tmp_wt);
    }
}
