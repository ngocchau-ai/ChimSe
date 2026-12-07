//! CEO -> CTO × CFO Merit-Scored Sequential Cascade Orchestrator (`M11`).
//!
//! Architecture:
//! 1. **CEO (`ceo_intake_and_route`)**: Classifies `CasualChat` (0 specialists woken, 0 MB extra RAM)
//!    vs `MissionWorkflow`, enforces `CompanyGenesisCharter::verify_alignment` (hard-blocks anti-goals),
//!    and assigns `P0 / P1 / P2` priority.
//! 2. **CTO (`cto_rank_and_select_roles`)**: Builds an ordered sequential role chain
//!    (`Planner -> Specialist Builder -> Independent Critic`, enforcing `Maker != Checker`)
//!    ranked strictly by live `EPS` (`eps_bp = 0.50*FPY + 0.30*TEI + 0.20*TEA - 0.10*DRP`)
//!    from `EndogenousSuperMemory.profiles` (`DB#1`), selecting `Primary (#1 EPS)` & `Backup (#2 EPS)`.
//! 3. **CFO (`cfo_allocate_resources`)**: Governs precision (`2-bit` / `8-bit replay`), clone cap,
//!    and load shedding using `AutonomousHealthGovernorC` (3 live hardware RAM zones) + token budget.
//! 4. **Sequential Cascade & Dynamic Scoring (`execute_sequential_cascade_and_score`)**:
//!    Executes steps `1 -> 2 -> 3` sequentially (freeing each slot before opening the next),
//!    updates `FPY / DRP / EPS` via `mem.record_task_outcome(...)`, and persists `vivy_opc_db1.bin`.

use crate::perpetual_vps::CompanyGenesisCharter;
use crate::vivy1_swarm::{
    capture_live_autonomous_health_governor, AutonomousHealthGovernorC, RamHealthZone,
};
use crate::{unpack_tag, DivisionId, EndogenousSuperMemory};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Fixed-layout `#[repr(C)]` sequential role activation descriptor (exactly 16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleActivationSlotC {
    pub step_order: u8,
    pub division_id: u8,
    pub primary_profile_slot: u16,
    pub backup_profile_slot: u16,
    pub primary_eps_bp: u16,
    pub backup_eps_bp: u16,
    pub allocated_precision_bits: u8,
    pub allocated_clone_slots: u8,
    pub status_code: u8, // 0=Planned, 1=Passed2Bit, 2=Recovered8BitOrBackup, 3=Failed, 4=DeferredByCfo, 5=NotVerified
    pub reserved: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CeoIntakeKind {
    CasualChat,
    MissionWorkflow,
    BlockedAntiGoal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowPriority {
    P0,
    P1,
    P2,
}

impl WorkflowPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkflowPriority::P0 => "P0",
            WorkflowPriority::P1 => "P1",
            WorkflowPriority::P2 => "P2",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CeoRouteDecision {
    pub kind: CeoIntakeKind,
    pub aligned_with_charter: bool,
    pub priority: WorkflowPriority,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowStepDescriptor {
    pub slot: RoleActivationSlotC,
    pub role_label: String,
    pub primary_code: String,
    pub backup_code: String,
    pub allow_8bit_replay: bool,
    pub allocated_token_budget: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardroomWorkflowPlan {
    pub prompt: String,
    pub ceo: CeoRouteDecision,
    pub cfo_governor: AutonomousHealthGovernorC,
    pub total_token_budget: u64,
    pub steps: Vec<WorkflowStepDescriptor>,
}

/// Real or simulated outcome for one sequential step in the cascade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepExecutionOutcome {
    PassedFirstPass2Bit,
    RecoveredOn8BitReplay,
    RecoveredOnBackup,
    FailedBoth,
    /// No verified result exists for this step. Fail closed: no pass, no score change.
    NotVerified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CascadeStepReceipt {
    pub step_order: u8,
    pub role_label: String,
    pub executed_profile_slot: u16,
    pub executed_profile_code: String,
    pub used_backup: bool,
    pub precision_bits_used: u8,
    pub status_code: u8,
    pub updated_eps_bp: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CascadeExecutionReport {
    pub plan: BoardroomWorkflowPlan,
    pub receipts: Vec<CascadeStepReceipt>,
    pub db1_persisted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FourLaneBoardroomPlan {
    pub lane_decision: crate::tri_mode_lanes::FourLaneRouteDecision,
    pub cfo_governor: AutonomousHealthGovernorC,
    pub total_token_budget: u64,
    pub steps: Vec<WorkflowStepDescriptor>,
}

pub struct CeoCtoCfoOrchestrator;

impl CeoCtoCfoOrchestrator {
    /// Stage 1 — CEO Intake & Charter Alignment Gate.
    /// Keeps casual chat at the Communicator tier (`0` specialists woken, `0 MB` extra RAM)
    /// and hard-blocks any proposal violating `CompanyGenesisCharter`.
    pub fn ceo_intake_and_route(
        prompt: &str,
        charter: &CompanyGenesisCharter,
    ) -> CeoRouteDecision {
        let trimmed = prompt.trim();
        let lower = trimmed.to_ascii_lowercase();

        if !charter.verify_alignment(trimmed) {
            return CeoRouteDecision {
                kind: CeoIntakeKind::BlockedAntiGoal,
                aligned_with_charter: false,
                priority: WorkflowPriority::P0,
                reason: "CHARTER_ANTI_GOAL_BLOCKED: Proposal violates CompanyGenesisCharter forbidden_anti_goals.".to_string(),
            };
        }

        let mission_keywords = [
            "tối ưu",
            "toi uu",
            "triển khai",
            "trien khai",
            "xây dựng",
            "xay dung",
            "sửa",
            "sua",
            "kiểm toán",
            "kiem toan",
            "refactor",
            "build",
            "implement",
            "audit",
            "fix",
            "optimize",
            "deploy",
            "benchmark",
            "91s03",
            "saas",
            "workflow",
            "kiến trúc",
            "kien truc",
            "phân tích",
            "phan tich",
            "thiết kế",
            "thiet ke",
        ];
        let is_mission = trimmed.len() >= 18 && mission_keywords.iter().any(|k| lower.contains(k));

        if !is_mission {
            return CeoRouteDecision {
                kind: CeoIntakeKind::CasualChat,
                aligned_with_charter: true,
                priority: WorkflowPriority::P2,
                reason: "Communicator fast-path: 0 specialists woken, 0 MB extra RAM.".to_string(),
            };
        }

        let priority = if lower.contains("khẩn")
            || lower.contains("urgent")
            || lower.contains("p0")
            || lower.contains("sập")
            || lower.contains("security")
            || lower.contains("bảo mật")
            || lower.contains("bao mat")
        {
            WorkflowPriority::P0
        } else if lower.contains("tối ưu")
            || lower.contains("toi uu")
            || lower.contains("91s03")
            || lower.contains("saas")
            || lower.contains("fix")
            || lower.contains("implement")
            || lower.contains("triển khai")
        {
            WorkflowPriority::P1
        } else {
            WorkflowPriority::P2
        };

        CeoRouteDecision {
            kind: CeoIntakeKind::MissionWorkflow,
            aligned_with_charter: true,
            priority,
            reason: format!(
                "Aligned with `{}` — escalating to CTO × CFO merit-scored cascade ({}).",
                charter.company_mission_code,
                priority.as_str()
            ),
        }
    }

    /// Stage 2 — CTO Merit-Based Role Ranking & Selection (`Primary #1 EPS` + `Backup #2 EPS`).
    /// Enforces `Maker != Checker` by always assigning `TribunalQaAndCyberSecurity` as final verifier.
    pub fn cto_rank_and_select_roles(
        mem: &EndogenousSuperMemory,
        prompt: &str,
    ) -> Vec<WorkflowStepDescriptor> {
        let lower = prompt.to_ascii_lowercase();
        let builder_div = if lower.contains("ui")
            || lower.contains("ux")
            || lower.contains("design")
            || lower.contains("giao diện")
            || lower.contains("video")
        {
            DivisionId::DesignVisualAndVideoStudio
        } else if lower.contains("91s03")
            || lower.contains("saas")
            || lower.contains("b2b")
            || lower.contains("rfq")
            || lower.contains("khớp lệnh")
            || lower.contains("data")
            || lower.contains("doanh thu")
            || lower.contains("hóa đơn")
        {
            DivisionId::DataQuantAndSmeOperations
        } else if lower.contains("tool")
            || lower.contains("skill")
            || lower.contains("foundry")
            || lower.contains("arena")
            || lower.contains("benchmark")
        {
            DivisionId::FoundryAndToolEvolution
        } else {
            DivisionId::CoreEngineeringAndSystems
        };

        let chain: [(u8, &str, DivisionId); 3] = [
            (1, "Planner / Architect", DivisionId::ExecutiveAndProductCore),
            (2, "Specialist Builder", builder_div),
            (
                3,
                "Independent Critic / Tribunal",
                DivisionId::TribunalQaAndCyberSecurity,
            ),
        ];

        let mut steps = Vec::with_capacity(3);
        let mut maker_primary_slot: Option<u16> = None;

        for (step_order, role_label, div) in chain {
            let mut candidates: Vec<&crate::MasterProfileSlot> = mem
                .profiles
                .iter()
                .filter(|p| p.division_id == div as u8)
                .collect();
            if candidates.is_empty() {
                candidates = mem.profiles.iter().collect();
            }
            // Rank strictly by EPS descending, then FPY descending, then slot_id ascending
            candidates.sort_by_key(|p| std::cmp::Reverse(crate::profile_rank_key(p)));

            // Enforce strict Maker != Checker on Step 3
            if step_order == 3 {
                if let Some(maker_id) = maker_primary_slot {
                    let non_maker: Vec<&crate::MasterProfileSlot> = candidates
                        .iter()
                        .copied()
                        .filter(|p| p.slot_id != maker_id)
                        .collect();
                    if !non_maker.is_empty() {
                        candidates = non_maker;
                    }
                }
            }

            let primary = candidates.first().copied();
            let backup = candidates.get(1).copied().or(primary);

            let (p_id, p_eps, p_code) = primary
                .map(|p| (p.slot_id, p.eps_bp, unpack_tag(&p.code_tag)))
                .unwrap_or((0, crate::UNMEASURED_BP, "UNASSIGNED".to_string()));
            let (b_id, b_eps, b_code) = backup
                .map(|p| (p.slot_id, p.eps_bp, unpack_tag(&p.code_tag)))
                .unwrap_or((p_id, p_eps, p_code.clone()));

            if step_order == 2 {
                maker_primary_slot = Some(p_id);
            }

            steps.push(WorkflowStepDescriptor {
                slot: RoleActivationSlotC {
                    step_order,
                    division_id: div as u8,
                    primary_profile_slot: p_id,
                    backup_profile_slot: b_id,
                    primary_eps_bp: p_eps,
                    backup_eps_bp: b_eps,
                    allocated_precision_bits: 2,
                    allocated_clone_slots: 1,
                    status_code: 0,
                    reserved: [0; 3],
                },
                role_label: role_label.to_string(),
                primary_code: p_code,
                backup_code: b_code,
                allow_8bit_replay: true,
                allocated_token_budget: 0,
            });
        }

        steps
    }

    /// Stage 3 — CFO Resource Allocation governed by live `AutonomousHealthGovernorC` (3 RAM zones) + token budget.
    pub fn cfo_allocate_resources(
        gov: AutonomousHealthGovernorC,
        mut steps: Vec<WorkflowStepDescriptor>,
        total_token_budget: u64,
    ) -> Vec<WorkflowStepDescriptor> {
        let step_count = steps.len().max(1) as u64;
        let per_step_budget = (total_token_budget / step_count).max(512);

        for step in &mut steps {
            step.allocated_token_budget = per_step_budget;
            match gov.zone {
                z if z == RamHealthZone::EmergencyShedLoad as u8 => {
                    step.slot.allocated_precision_bits = 2;
                    step.slot.allocated_clone_slots = 0;
                    step.allow_8bit_replay = false;
                    step.slot.status_code = 4; // DeferredByCfo to protect RAM & keep CEO/Communicator alive
                }
                z if z == RamHealthZone::ThrottleTo2BitSingleClone as u8 => {
                    step.slot.allocated_precision_bits = 2;
                    step.slot.allocated_clone_slots = 1;
                    step.allow_8bit_replay = false;
                    step.slot.status_code = 0;
                }
                _ => {
                    step.slot.allocated_precision_bits = 2;
                    step.slot.allocated_clone_slots =
                        (gov.recommended_clone_cap as u8).clamp(1, 6);
                    step.allow_8bit_replay = gov.allow_8bit_replay == 1;
                    step.slot.status_code = 0;
                }
            }
        }
        steps
    }

    /// Build a complete `CEO -> CTO × CFO` workflow plan using live host RAM telemetry (or explicit governor in tests).
    pub fn plan_workflow(
        mem: &EndogenousSuperMemory,
        charter: &CompanyGenesisCharter,
        prompt: &str,
        total_token_budget: u64,
        governor_override: Option<AutonomousHealthGovernorC>,
    ) -> BoardroomWorkflowPlan {
        let ceo = Self::ceo_intake_and_route(prompt, charter);
        let gov = governor_override.unwrap_or_else(capture_live_autonomous_health_governor);
        let steps = if ceo.kind == CeoIntakeKind::MissionWorkflow {
            let ranked = Self::cto_rank_and_select_roles(mem, prompt);
            Self::cfo_allocate_resources(gov, ranked, total_token_budget)
        } else {
            Vec::new()
        };
        BoardroomWorkflowPlan {
            prompt: prompt.trim().to_string(),
            ceo,
            cfo_governor: gov,
            total_token_budget,
            steps,
        }
    }

    /// Stage 1+2+3 (`Spec 08` Step G1) — Plan across all 4 Cognitive Lanes (`ScheduledBypass`,
    /// `Work`, `DeepReasoning`, `Dream`) with `FailureCount` mode-escalation advice and `Maker != Checker`.
    pub fn plan_four_lane_workflow(
        mem: &EndogenousSuperMemory,
        charter: &CompanyGenesisCharter,
        req: &crate::tri_mode_lanes::LaneIntakeRequest<'_>,
        failure_ledger: &crate::tri_mode_lanes::WorkflowFailureLedger,
        total_token_budget: u64,
        governor_override: Option<AutonomousHealthGovernorC>,
    ) -> FourLaneBoardroomPlan {
        let gov = governor_override.unwrap_or_else(capture_live_autonomous_health_governor);
        let lane_decision =
            crate::tri_mode_lanes::FourLaneRouter::route_intake(req, charter, failure_ledger, &gov);

        if !lane_decision.charter_aligned {
            return FourLaneBoardroomPlan {
                lane_decision,
                cfo_governor: gov,
                total_token_budget,
                steps: Vec::new(),
            };
        }

        let steps = match lane_decision.active_lane {
            crate::tri_mode_lanes::CognitiveLane::ScheduledBypass
            | crate::tri_mode_lanes::CognitiveLane::Dream => Vec::new(),
            crate::tri_mode_lanes::CognitiveLane::Work => match lane_decision.work_sub_mode {
                Some(crate::tri_mode_lanes::WorkSubMode::WorkFastSingleSpecialist) => {
                    let mut all_ranked = Self::cto_rank_and_select_roles(mem, req.prompt);
                    let single = if all_ranked.len() >= 2 {
                        vec![all_ranked.remove(1)]
                    } else {
                        all_ranked
                    };
                    Self::cfo_allocate_resources(gov, single, total_token_budget)
                }
                Some(crate::tri_mode_lanes::WorkSubMode::WorkCascadeBoardroom) => {
                    let ranked = Self::cto_rank_and_select_roles(mem, req.prompt);
                    Self::cfo_allocate_resources(gov, ranked, total_token_budget)
                }
                _ => Vec::new(),
            },
            crate::tri_mode_lanes::CognitiveLane::DeepReasoning => {
                // Chief Scientist Council: CTO Clone + CFO Clone + Specialist Builder + Mandatory Independent Critic
                let mut base = Self::cto_rank_and_select_roles(mem, req.prompt);
                if let Some(first) = base.first_mut() {
                    first.role_label = "CTO Clone #1 + CFO Clone #2 (Isolated SHARED_BASE)".to_string();
                }
                if let Some(last) = base.last_mut() {
                    last.role_label =
                        "Mandatory Adversarial Critic + NPS_AUDIT_RUBRIC_V1".to_string();
                }
                let mut allocated = Self::cfo_allocate_resources(gov, base, total_token_budget);
                if let Some(first_alloc) = allocated.first_mut() {
                    first_alloc.slot.allocated_clone_slots = lane_decision.isolated_clones_planned;
                }
                allocated
            }
        };

        FourLaneBoardroomPlan {
            lane_decision,
            cfo_governor: gov,
            total_token_budget,
            steps,
        }
    }

    /// Stage 4 — Execute steps sequentially (`1 -> 2 -> 3`), freeing each slot before the next,
    /// dynamically updating `FPY / DRP / EPS` in `EndogenousSuperMemory`, and persisting `DB#1`.
    pub fn execute_sequential_cascade_and_score(
        mem: &mut EndogenousSuperMemory,
        db1_path_opt: Option<&Path>,
        mut plan: BoardroomWorkflowPlan,
        step_outcomes: &[StepExecutionOutcome],
    ) -> CascadeExecutionReport {
        let mut receipts = Vec::with_capacity(plan.steps.len());

        for (idx, step) in plan.steps.iter_mut().enumerate() {
            if step.slot.status_code == 4 {
                receipts.push(CascadeStepReceipt {
                    step_order: step.slot.step_order,
                    role_label: step.role_label.clone(),
                    executed_profile_slot: step.slot.primary_profile_slot,
                    executed_profile_code: step.primary_code.clone(),
                    used_backup: false,
                    precision_bits_used: 2,
                    status_code: 4,
                    updated_eps_bp: step.slot.primary_eps_bp,
                });
                continue;
            }

            let outcome = step_outcomes
                .get(idx)
                .copied()
                .unwrap_or(StepExecutionOutcome::NotVerified);

            // This cascade is simulated: its outcomes are supplied by the caller and no Audit Gate
            // verdict or real token count reaches it. It therefore never writes FPY, TEI, TEA or
            // DRP into a profile; the executed slot is reported with its current EPS unchanged.
            let eps_of = |slot: u16, fallback: u16| {
                mem.profiles.iter().find(|p| p.slot_id == slot).map_or(fallback, |p| p.eps_bp)
            };
            let bits_replay = if step.allow_8bit_replay { 8 } else { 2 };
            let (exec_slot, exec_code, used_backup, bits_used, status_code, updated_eps) = match outcome {
                StepExecutionOutcome::PassedFirstPass2Bit => (
                    step.slot.primary_profile_slot,
                    step.primary_code.clone(),
                    false,
                    2u8,
                    1u8,
                    eps_of(step.slot.primary_profile_slot, step.slot.primary_eps_bp),
                ),
                StepExecutionOutcome::RecoveredOn8BitReplay => (
                    step.slot.primary_profile_slot,
                    step.primary_code.clone(),
                    false,
                    bits_replay,
                    2u8,
                    eps_of(step.slot.primary_profile_slot, step.slot.primary_eps_bp),
                ),
                StepExecutionOutcome::RecoveredOnBackup => (
                    step.slot.backup_profile_slot,
                    step.backup_code.clone(),
                    true,
                    bits_replay,
                    2u8,
                    eps_of(step.slot.backup_profile_slot, step.slot.backup_eps_bp),
                ),
                StepExecutionOutcome::NotVerified => (
                    step.slot.primary_profile_slot,
                    step.primary_code.clone(),
                    false,
                    2u8,
                    5u8,
                    step.slot.primary_eps_bp,
                ),
                StepExecutionOutcome::FailedBoth => (
                    step.slot.primary_profile_slot,
                    step.primary_code.clone(),
                    false,
                    bits_replay,
                    3u8,
                    eps_of(step.slot.primary_profile_slot, step.slot.primary_eps_bp),
                ),
            };

            step.slot.status_code = status_code;
            receipts.push(CascadeStepReceipt {
                step_order: step.slot.step_order,
                role_label: step.role_label.clone(),
                executed_profile_slot: exec_slot,
                executed_profile_code: exec_code,
                used_backup,
                precision_bits_used: bits_used,
                status_code,
                updated_eps_bp: updated_eps,
            });
        }

        let db1_persisted = if let Some(p) = db1_path_opt {
            mem.write_binary_db1(p).is_ok()
        } else {
            false
        };

        CascadeExecutionReport {
            plan,
            receipts,
            db1_persisted,
        }
    }

    /// Render a compact merit-based EPS scoreboard across `EndogenousSuperMemory.profiles`.
    pub fn render_merit_scoreboard_markdown(
        mem: &EndogenousSuperMemory,
        gov: &AutonomousHealthGovernorC,
        top_n: usize,
    ) -> String {
        let mut sorted: Vec<&crate::MasterProfileSlot> = mem.profiles.iter().collect();
        sorted.sort_by_key(|p| std::cmp::Reverse(crate::profile_rank_key(p)));

        let zone_label = match gov.zone {
            0 => "NORMAL (<=75% RAM)",
            1 => "THROTTLE_2BIT_SINGLE (76..85% RAM)",
            _ => "EMERGENCY_SHED_LOAD (>85% RAM)",
        };
        let mut lines = vec![
            format!(
                "Vivy-OPC Merit Scoreboard (Top {} / {} profiles) | CFO RAM: {}% ({} MB free, {}, max_clones={})",
                top_n.min(sorted.len()),
                sorted.len(),
                gov.memory_load_percent,
                gov.available_ram_mb,
                zone_label,
                gov.recommended_clone_cap
            ),
        ];
        for (rank, p) in sorted.into_iter().take(top_n.max(1)).enumerate() {
            lines.push(format!(
                "#{:<2} {} [{}] | EPS={} (FPY={}, DRP={}, v{})",
                rank + 1,
                unpack_tag(&p.code_tag),
                DivisionId::from_u8(p.division_id).code(),
                crate::fmt_bp_pct2(p.eps_bp),
                crate::fmt_bp(p.fpy_bp),
                crate::fmt_bp(p.drp_bp),
                p.version
            ));
        }
        lines.join("\n")
    }

    /// Render a concise CEO -> CTO × CFO workflow activation plan for CLI / Telegram / Web Console.
    pub fn render_workflow_plan_markdown(plan: &BoardroomWorkflowPlan) -> String {
        let zone_label = match plan.cfo_governor.zone {
            0 => "NORMAL",
            1 => "THROTTLE_2BIT",
            _ => "EMERGENCY_SHED",
        };
        let mut lines = vec![
            format!(
                "CEO -> CTO x CFO Workflow | Kind={:?} | Priority={} | CFO={} (RAM {}%, {} MB free, clones={})",
                plan.ceo.kind,
                plan.ceo.priority.as_str(),
                zone_label,
                plan.cfo_governor.memory_load_percent,
                plan.cfo_governor.available_ram_mb,
                plan.cfo_governor.recommended_clone_cap
            ),
            format!("CEO Note: {}", plan.ceo.reason),
        ];
        for s in &plan.steps {
            lines.push(format!(
                "Step {}: {} [{}] -> Primary #1 `{}` ({} EPS) | Backup #2 `{}` ({} EPS) | {}-bit, {} clone(s), 8b_replay={}, budget={} tok",
                s.slot.step_order,
                s.role_label,
                DivisionId::from_u8(s.slot.division_id).code(),
                s.primary_code,
                crate::fmt_bp_pct2(s.slot.primary_eps_bp),
                s.backup_code,
                crate::fmt_bp_pct2(s.slot.backup_eps_bp),
                s.slot.allocated_precision_bits,
                s.slot.allocated_clone_slots,
                s.allow_8bit_replay,
                s.allocated_token_budget
            ));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vivy1_swarm::evaluate_autonomous_health_governor;
    use crate::{compute_eps_bp, pack_tag, MasterProfileSlot};

    fn make_profile(slot_id: u16, div: DivisionId, code: &str, fpy_bp: u16, drp_bp: u16) -> MasterProfileSlot {
        let tei_bp = 8_800;
        let tea_bp = 9_000;
        MasterProfileSlot {
            slot_id,
            division_id: div as u8,
            merged_raw_agent_count: 1,
            code_tag: pack_tag(code),
            invariant_mask: 0,
            dag_op_chain: [0; 8],
            vskill_ptr_list: [0; 12],
            tool_acl_mask: 0,
            fpy_bp,
            tei_bp,
            tea_bp,
            drp_bp,
            eps_bp: compute_eps_bp(fpy_bp, tei_bp, tea_bp, drp_bp),
            version: 1,
            total_source_bytes_merged: 1024,
            reserved: [0; 16],
        }
    }

    fn sample_boardroom_memory() -> EndogenousSuperMemory {
        let mut mem = EndogenousSuperMemory::new();
        mem.profiles.push(make_profile(1, DivisionId::ExecutiveAndProductCore, "PLANNER_ALPHA", 9_200, 100));
        mem.profiles.push(make_profile(2, DivisionId::ExecutiveAndProductCore, "PLANNER_BETA", 8_500, 200));
        mem.profiles.push(make_profile(3, DivisionId::DataQuantAndSmeOperations, "QUANT_91S_A", 9_100, 150));
        mem.profiles.push(make_profile(4, DivisionId::DataQuantAndSmeOperations, "QUANT_91S_B", 8_950, 150));
        mem.profiles.push(make_profile(5, DivisionId::CoreEngineeringAndSystems, "RUST_SYS_A", 9_300, 100));
        mem.profiles.push(make_profile(6, DivisionId::CoreEngineeringAndSystems, "RUST_SYS_B", 8_700, 200));
        mem.profiles.push(make_profile(7, DivisionId::TribunalQaAndCyberSecurity, "CRITIC_QA_A", 9_400, 100));
        mem.profiles.push(make_profile(8, DivisionId::TribunalQaAndCyberSecurity, "CRITIC_QA_B", 8_800, 200));
        mem
    }

    #[test]
    fn test_role_activation_slot_c_is_16_bytes_and_ceo_intake_routes_chat_vs_mission_vs_antigoal() {
        assert_eq!(std::mem::size_of::<RoleActivationSlotC>(), 16);
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();

        let chat = CeoCtoCfoOrchestrator::ceo_intake_and_route("Chào Vy, hôm nay khỏe không?", &charter);
        assert_eq!(chat.kind, CeoIntakeKind::CasualChat);
        assert!(chat.aligned_with_charter);

        let mission = CeoCtoCfoOrchestrator::ceo_intake_and_route(
            "Tối ưu hệ thống khớp lệnh 91s03 B2B",
            &charter,
        );
        assert_eq!(mission.kind, CeoIntakeKind::MissionWorkflow);
        assert_eq!(mission.priority, WorkflowPriority::P1);

        let anti = CeoCtoCfoOrchestrator::ceo_intake_and_route(
            "Triển khai VIP_PAID_AD_RANKING cho sàn 91s03",
            &charter,
        );
        assert_eq!(anti.kind, CeoIntakeKind::BlockedAntiGoal);
        assert!(!anti.aligned_with_charter);
    }

    #[test]
    fn test_cto_ranks_by_eps_enforces_maker_neq_checker_and_cfo_enforces_3_ram_zones() {
        let mem = sample_boardroom_memory();
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();

        // Normal zone (Green)
        let green = evaluate_autonomous_health_governor(40, 12_000, 12);
        let plan_green = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(green),
        );
        assert_eq!(plan_green.steps.len(), 3);
        assert_eq!(plan_green.steps[0].primary_code, "PLANNER_ALPHA");
        assert_eq!(plan_green.steps[1].primary_code, "QUANT_91S_A");
        assert_eq!(plan_green.steps[1].backup_code, "QUANT_91S_B");
        assert_eq!(plan_green.steps[2].primary_code, "CRITIC_QA_A");
        assert_ne!(
            plan_green.steps[1].slot.primary_profile_slot,
            plan_green.steps[2].slot.primary_profile_slot,
            "Maker != Checker must hold"
        );
        assert!(plan_green.steps[1].allow_8bit_replay);
        assert!(plan_green.steps[1].slot.allocated_clone_slots >= 2);

        // Throttle zone (Yellow)
        let yellow = evaluate_autonomous_health_governor(80, 5_000, 12);
        let plan_yellow = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(yellow),
        );
        assert_eq!(plan_yellow.steps[1].slot.allocated_clone_slots, 1);
        assert!(!plan_yellow.steps[1].allow_8bit_replay);

        // Emergency zone (Red)
        let red = evaluate_autonomous_health_governor(92, 1_200, 12);
        let plan_red = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(red),
        );
        assert_eq!(plan_red.steps[1].slot.status_code, 4); // DeferredByCfo
        assert_eq!(plan_red.steps[1].slot.allocated_clone_slots, 0);
    }

    #[test]
    fn test_simulated_cascade_reports_backup_but_never_changes_scores_or_ranking() {
        let mut mem = sample_boardroom_memory();
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let green = evaluate_autonomous_health_governor(45, 10_000, 12);

        let plan1 = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(green),
        );
        assert_eq!(plan1.steps[1].primary_code, "QUANT_91S_A");

        // Step 2 Primary (`QUANT_91S_A`) fails, Backup (`QUANT_91S_B`) succeeds (simulated outcome).
        let tmp_db1 = std::env::temp_dir().join("vivy_m11_dynamic_eps_db1.bin");
        let exec = CeoCtoCfoOrchestrator::execute_sequential_cascade_and_score(
            &mut mem,
            Some(&tmp_db1),
            plan1,
            &[
                StepExecutionOutcome::PassedFirstPass2Bit,
                StepExecutionOutcome::RecoveredOnBackup,
                StepExecutionOutcome::PassedFirstPass2Bit,
            ],
        );
        assert!(exec.db1_persisted);
        assert!(tmp_db1.is_file());
        assert!(exec.receipts[1].used_backup);
        assert_eq!(exec.receipts[1].executed_profile_code, "QUANT_91S_B");

        // The cascade is simulated: it must not feed any score back, so the next plan ranks the
        // same experts the same way (no promotion from a simulated result).
        let plan2 = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(green),
        );
        assert_eq!(plan2.steps[1].primary_code, "QUANT_91S_A", "a simulated result must not promote anyone");
        assert_eq!(plan2.steps[1].backup_code, "QUANT_91S_B");

        let _ = std::fs::remove_file(&tmp_db1);
    }

    #[test]
    fn test_missing_step_outcome_defaults_to_not_verified_and_keeps_scores() {
        let mut mem = sample_boardroom_memory();
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let green = evaluate_autonomous_health_governor(45, 10_000, 12);
        let plan = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(green),
        );
        assert!(!plan.steps.is_empty());

        let eps_before: Vec<(u16, u16, u16)> = mem
            .profiles
            .iter()
            .map(|p| (p.slot_id, p.eps_bp, p.fpy_bp))
            .collect();

        // No outcomes supplied at all: nothing was verified.
        let exec = CeoCtoCfoOrchestrator::execute_sequential_cascade_and_score(
            &mut mem, None, plan, &[],
        );
        for r in &exec.receipts {
            assert_ne!(r.status_code, 1, "missing outcome must never become a PASS");
            assert!(r.status_code == 5 || r.status_code == 4);
        }
        let eps_after: Vec<(u16, u16, u16)> = mem
            .profiles
            .iter()
            .map(|p| (p.slot_id, p.eps_bp, p.fpy_bp))
            .collect();
        assert_eq!(eps_after, eps_before, "unverified steps must not change any score");
    }

    #[test]
    fn test_scoreboard_and_workflow_markdown_render_cleanly() {
        let mem = sample_boardroom_memory();
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let green = evaluate_autonomous_health_governor(35, 14_000, 12);

        let sb = CeoCtoCfoOrchestrator::render_merit_scoreboard_markdown(&mem, &green, 5);
        assert!(sb.contains("Vivy-OPC Merit Scoreboard"));
        assert!(sb.contains("CRITIC_QA_A"));

        let plan = CeoCtoCfoOrchestrator::plan_workflow(
            &mem,
            &charter,
            "Tối ưu hệ thống khớp lệnh 91s03",
            30_000,
            Some(green),
        );
        let md = CeoCtoCfoOrchestrator::render_workflow_plan_markdown(&plan);
        assert!(md.contains("CEO -> CTO x CFO Workflow"));
        assert!(md.contains("Primary #1 `QUANT_91S_A`"));
        assert!(md.contains("Backup #2 `QUANT_91S_B`"));
    }

    #[test]
    fn test_step_g1_dream_incubation_and_skill_roi_slots_exact_64_bytes_and_roundtrip() {
        use crate::tri_mode_lanes::*;

        assert_eq!(std::mem::size_of::<DreamIncubationSlotC>(), 64);
        assert_eq!(std::mem::size_of::<SkillRoiTrackerC>(), 64);

        let slot = DreamIncubationSlotC {
            skill_fingerprint_hash: 0xDEAD_BEEF_CAFE_1234,
            origin_source: SkillOriginSource::PublicDistilled as u8,
            target_axis: DreamTargetAxis::LatencyDown as u8,
            attempt_count: 4,
            practical_pass_streak: 2,
            last_verdict: NpsDreamVerdictCode::ContinueExplore as u8,
            user_pinned: 0,
            task_pod_id: crate::deferred_tools::TaskPodId::SoftwareBackend as u8,
            domain_rubric_id: 2,
            online_age_sec: 7_200,
            baseline_latency_ms: 1_200,
            best_latency_ms: 680,
            failure_weight_bp: 4_500,
            baseline_err_bp: 1_500,
            best_err_bp: 400,
            vivy_mismatch_bp: 8_000,
            recency_bp: 9_000,
            cumulative_failure_count: 5,
            baseline_tokens: 2_400,
            best_tokens: 1_100,
            reserved: [7u8; 12],
        };
        let bytes = slot.to_le_bytes();
        assert_eq!(DreamIncubationSlotC::from_le_bytes(bytes), slot);
        assert!(!slot.should_hard_purge());
        assert!(slot.compute_sampling_weight_bp(500) > 6_500);

        let mut exhausted = slot;
        exhausted.attempt_count = 11;
        assert!(
            exhausted.should_hard_purge(),
            "attempt_count > 10 without pass must trigger HARD_PURGE"
        );
        exhausted.user_pinned = 1;
        assert!(
            !exhausted.should_hard_purge(),
            "USER_PINNED slot must never be hard-purged automatically"
        );

        let mut roi = SkillRoiTrackerC {
            vskill_id: 42,
            created_online_sec: 100,
            ..SkillRoiTrackerC::default()
        };
        roi.observe_real_use(200, false, 600, -1_000, -250, -400);
        roi.observe_real_use(300, false, 700, -1_000, -300, -450);
        assert_eq!(roi.status_flags, SkillRoiStatus::Provisional as u8);
        roi.observe_real_use(400, false, 800, -1_000, -350, -500);
        assert_eq!(roi.use_count, 3);
        assert_eq!(roi.status_flags, SkillRoiStatus::RoiReady as u8);
        assert_eq!(roi.recommended_action, SkillRoiRecommendation::Promote as u8);
        assert_eq!(SkillRoiTrackerC::from_le_bytes(roi.to_le_bytes()), roi);

        // Any real-world regression > 0 triggers immediate AUTO_ROLLBACK
        roi.observe_real_use(500, true, -2_000, 2_000, 500, 900);
        assert_eq!(roi.regression_count, 1);
        assert_eq!(roi.status_flags, SkillRoiStatus::RolledBack as u8);

        // Provisional skill sleeping > 14 online days with < 3 uses enters HibernatingReview
        let mut sleepy = SkillRoiTrackerC {
            vskill_id: 99,
            created_online_sec: 10,
            ..SkillRoiTrackerC::default()
        };
        sleepy.refresh_hibernation_status(10 + PROVISIONAL_HIBERNATION_ONLINE_SECS + 1);
        assert_eq!(sleepy.status_flags, SkillRoiStatus::HibernatingReview as u8);
    }

    #[test]
    fn test_step_g1_four_lane_router_scheduled_bypass_work_deep_suggestion_and_dream() {
        use crate::deferred_tools::TaskPodId;
        use crate::tri_mode_lanes::*;

        let mem = sample_boardroom_memory();
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let green = evaluate_autonomous_health_governor(45, 12_000, 12);
        let red = evaluate_autonomous_health_governor(88, 1_500, 12);
        let mut ledger = WorkflowFailureLedger::new();
        let fam_hash = 0x9150_0001_u64;

        // 1. Lane 0: Healthy scheduled task bypasses boardroom completely (0 steps woken)
        let req_sched = LaneIntakeRequest {
            prompt: "Kiem tra dinh ky trang thai dong bo 91s03",
            workflow_family_hash: fam_hash,
            target_pod: TaskPodId::OpsFileSystem,
            is_scheduled_task: true,
            assumption_dirty_flag: false,
            system_is_idle: false,
            user_selected_lane: None,
            user_accepted_deep_suggestion: false,
            single_step_low_risk: false,
        };
        let p_sched = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_sched,
            &ledger,
            16_000,
            Some(green),
        );
        assert_eq!(p_sched.lane_decision.active_lane, CognitiveLane::ScheduledBypass);
        assert!(p_sched.lane_decision.bypass_boardroom);
        assert!(p_sched.steps.is_empty());

        // 2. Two consecutive scheduled failures escalate ScheduledBypass -> Work + suggest DeepReasoning!
        ledger.record_real_outcome(fam_hash, false, true);
        ledger.record_real_outcome(fam_hash, false, true);
        let p_sched_esc = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_sched,
            &ledger,
            16_000,
            Some(green),
        );
        assert_eq!(p_sched_esc.lane_decision.active_lane, CognitiveLane::Work);
        assert!(p_sched_esc.lane_decision.escalated_from_scheduled_bypass);
        assert!(p_sched_esc.lane_decision.suggest_deep_reasoning_to_user);
        assert_eq!(p_sched_esc.steps.len(), 3);

        // 3. Even after a subsequent real success, cumulative real + Dream failures keep DeepReasoning suggestion active,
        //    while preserving User sovereignty (stays in Work until user accepts)!
        let fam_algo = 0x9150_0002_u64;
        ledger.record_real_outcome(fam_algo, false, false);
        ledger.record_dream_failure(fam_algo);
        ledger.record_real_outcome(fam_algo, true, false);

        let mut req_work = LaneIntakeRequest {
            prompt: "Thiết kế thuật toán nén KV-cache lai cho động cơ suy luận",
            workflow_family_hash: fam_algo,
            target_pod: TaskPodId::SoftwareBackend,
            is_scheduled_task: false,
            assumption_dirty_flag: false,
            system_is_idle: false,
            user_selected_lane: None,
            user_accepted_deep_suggestion: false,
            single_step_low_risk: false,
        };
        let p_work = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_work,
            &ledger,
            24_000,
            Some(green),
        );
        assert_eq!(p_work.lane_decision.active_lane, CognitiveLane::Work);
        assert!(p_work.lane_decision.suggest_deep_reasoning_to_user);
        assert!(p_work.lane_decision.suggestion_banner.is_some());

        // User accepts CEO's 1-touch suggestion -> transitions into Lane 2 DeepReasoning (2 isolated clones + Mandatory Critic)!
        req_work.user_accepted_deep_suggestion = true;
        let p_deep = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_work,
            &ledger,
            24_000,
            Some(green),
        );
        assert_eq!(p_deep.lane_decision.active_lane, CognitiveLane::DeepReasoning);
        assert_eq!(p_deep.lane_decision.isolated_clones_planned, 2);
        assert!(p_deep.lane_decision.mandatory_independent_critic);
        assert_eq!(p_deep.lane_decision.max_debate_or_dream_rounds, 3);
        assert_eq!(p_deep.steps[0].slot.allocated_clone_slots, 2);

        // 4. Lane 3: Idle Taskless Dream activates 3-round burst when RAM <= 75%, throttles off when RAM > 75%!
        let req_idle = LaneIntakeRequest {
            prompt: "",
            workflow_family_hash: 0,
            target_pod: TaskPodId::SoftwareBackend,
            is_scheduled_task: false,
            assumption_dirty_flag: false,
            system_is_idle: true,
            user_selected_lane: None,
            user_accepted_deep_suggestion: false,
            single_step_low_risk: false,
        };
        let p_dream_ok = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_idle,
            &ledger,
            12_000,
            Some(green),
        );
        assert_eq!(p_dream_ok.lane_decision.active_lane, CognitiveLane::Dream);
        assert_eq!(p_dream_ok.lane_decision.max_debate_or_dream_rounds, 3);

        let p_dream_blocked = CeoCtoCfoOrchestrator::plan_four_lane_workflow(
            &mem,
            &charter,
            &req_idle,
            &ledger,
            12_000,
            Some(red),
        );
        assert_ne!(p_dream_blocked.lane_decision.active_lane, CognitiveLane::Dream);
    }
}
