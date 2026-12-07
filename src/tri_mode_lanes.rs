//! Atomic Step G1 (`Spec 08`): 4-Lane Cognitive Router (`ScheduledBypass`, `Work`,
//! `DeepReasoning`, `Dream`), `#[repr(C)]` 64-Byte Binary Slots (`DreamIncubationSlotC`,
//! `SkillRoiTrackerC`), and `FailureCount`-Driven CEO Mode-Escalation Advisor.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::deferred_tools::TaskPodId;
use crate::perpetual_vps::CompanyGenesisCharter;
use crate::vivy1_swarm::AutonomousHealthGovernorC;

/// Minimum practical runs after skill admission before computing on-demand ROI (`>= 3`).
pub const SKILL_ROI_MIN_USES: u32 = 3;
/// Online runtime threshold (`14 days` in seconds) flagging provisional skills as hibernating for review.
pub const PROVISIONAL_HIBERNATION_ONLINE_SECS: u64 = 14 * 24 * 3_600;
/// Maximum Dream exploration bursts before `HARD_PURGE` (`10` attempts).
pub const DREAM_MAX_ATTEMPTS: u8 = 10;
/// Default cumulative failure threshold (`real + dream`) triggering CEO's `DeepReasoning` suggestion.
pub const DEFAULT_DEEP_SUGGEST_FAILURE_THRESHOLD: u32 = 2;

/// 4 Independent Operating Lanes (`Spec 08` §1.2).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CognitiveLane {
    ScheduledBypass = 0,
    Work = 1,
    DeepReasoning = 2,
    Dream = 3,
}

impl CognitiveLane {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            CognitiveLane::ScheduledBypass => "LANE0_SCHEDULED_BYPASS",
            CognitiveLane::Work => "LANE1_WORK",
            CognitiveLane::DeepReasoning => "LANE2_DEEP_REASONING",
            CognitiveLane::Dream => "LANE3_DREAM",
        }
    }
}

/// Sub-mode inside `CognitiveLane::Work`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkSubMode {
    CasualCommunicator = 0,
    WorkFastSingleSpecialist = 1,
    WorkCascadeBoardroom = 2,
}

/// Origin source of a skill candidate inside `DreamIncubationSlotC`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillOriginSource {
    FirstRunChain = 0,
    PublicDistilled = 1,
    TasklessSeed = 2,
}

/// Single optimization axis locked during a `Dream` burst (`Spec 08` §2.1.3).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DreamTargetAxis {
    ErrorRateDown = 0,
    LatencyDown = 1,
    TokenRamDown = 2,
    BoundaryHardening = 3,
}

/// `NPS_DREAM_EVAL` verdict codes stored in `DreamIncubationSlotC::last_verdict`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpsDreamVerdictCode {
    Pending = 0,
    FastPass = 1,
    AutoAdmit = 2,
    ContinueExplore = 3,
    HoldAskReview = 4,
    HardPurge = 5,
}

/// Lifecycle flags stored in `SkillRoiTrackerC::status_flags`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillRoiStatus {
    Provisional = 0,
    RoiReady = 1,
    HibernatingReview = 2,
    RolledBack = 3,
    UserPinnedKeep = 4,
}

/// On-demand recommendation stored in `SkillRoiTrackerC::recommended_action`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillRoiRecommendation {
    Observe = 0,
    Keep = 1,
    Promote = 2,
    ReDream = 3,
    Prune = 4,
}

/// Exact `64-Byte` `#[repr(C)]` Dream Incubation Slot (`Zero-JSON Hot-Path`, `Spec 08` §2.5.1).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamIncubationSlotC {
    pub skill_fingerprint_hash: u64,
    pub origin_source: u8,
    pub target_axis: u8,
    pub attempt_count: u8,
    pub practical_pass_streak: u8,
    pub last_verdict: u8,
    pub user_pinned: u8,
    pub task_pod_id: u8,
    pub domain_rubric_id: u8,
    pub online_age_sec: u32,
    pub baseline_latency_ms: u32,
    pub best_latency_ms: u32,
    pub failure_weight_bp: u32,
    pub baseline_err_bp: u16,
    pub best_err_bp: u16,
    pub vivy_mismatch_bp: u16,
    pub recency_bp: u16,
    pub cumulative_failure_count: u32,
    pub baseline_tokens: u32,
    pub best_tokens: u32,
    pub reserved: [u8; 12],
}

const _: () = assert!(std::mem::size_of::<DreamIncubationSlotC>() == 64);

impl Default for DreamIncubationSlotC {
    fn default() -> Self {
        Self {
            skill_fingerprint_hash: 0,
            origin_source: SkillOriginSource::FirstRunChain as u8,
            target_axis: DreamTargetAxis::ErrorRateDown as u8,
            attempt_count: 0,
            practical_pass_streak: 0,
            last_verdict: NpsDreamVerdictCode::Pending as u8,
            user_pinned: 0,
            task_pod_id: TaskPodId::SoftwareBackend as u8,
            domain_rubric_id: 2,
            online_age_sec: 0,
            baseline_latency_ms: 0,
            best_latency_ms: 0,
            failure_weight_bp: 0,
            baseline_err_bp: 0,
            best_err_bp: 0,
            vivy_mismatch_bp: 0,
            recency_bp: 10_000,
            cumulative_failure_count: 0,
            baseline_tokens: 0,
            best_tokens: 0,
            reserved: [0u8; 12],
        }
    }
}

impl DreamIncubationSlotC {
    /// Compute stochastic sampling priority weight in basis points (`Spec 08` §2.2):
    /// `W = 0.30 * Recency + 0.35 * VivyMismatch + 0.35 * FailureScore + epsilon_bp`.
    #[must_use]
    pub fn compute_sampling_weight_bp(&self, epsilon_bp: u16) -> u32 {
        let rec = u32::from(self.recency_bp.min(10_000));
        let mis = u32::from(self.vivy_mismatch_bp.min(10_000));
        let fail_capped = (self.cumulative_failure_count.min(10) * 1_000).max(self.failure_weight_bp.min(10_000));
        let weighted = (30 * rec + 35 * mis + 35 * fail_capped) / 100;
        weighted.saturating_add(u32::from(epsilon_bp.min(2_000)))
    }

    #[must_use]
    pub fn should_hard_purge(&self) -> bool {
        self.user_pinned == 0
            && self.attempt_count > DREAM_MAX_ATTEMPTS
            && self.last_verdict != NpsDreamVerdictCode::FastPass as u8
            && self.last_verdict != NpsDreamVerdictCode::AutoAdmit as u8
    }

    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0..8].copy_from_slice(&self.skill_fingerprint_hash.to_le_bytes());
        b[8] = self.origin_source;
        b[9] = self.target_axis;
        b[10] = self.attempt_count;
        b[11] = self.practical_pass_streak;
        b[12] = self.last_verdict;
        b[13] = self.user_pinned;
        b[14] = self.task_pod_id;
        b[15] = self.domain_rubric_id;
        b[16..20].copy_from_slice(&self.online_age_sec.to_le_bytes());
        b[20..24].copy_from_slice(&self.baseline_latency_ms.to_le_bytes());
        b[24..28].copy_from_slice(&self.best_latency_ms.to_le_bytes());
        b[28..32].copy_from_slice(&self.failure_weight_bp.to_le_bytes());
        b[32..34].copy_from_slice(&self.baseline_err_bp.to_le_bytes());
        b[34..36].copy_from_slice(&self.best_err_bp.to_le_bytes());
        b[36..38].copy_from_slice(&self.vivy_mismatch_bp.to_le_bytes());
        b[38..40].copy_from_slice(&self.recency_bp.to_le_bytes());
        b[40..44].copy_from_slice(&self.cumulative_failure_count.to_le_bytes());
        b[44..48].copy_from_slice(&self.baseline_tokens.to_le_bytes());
        b[48..52].copy_from_slice(&self.best_tokens.to_le_bytes());
        b[52..64].copy_from_slice(&self.reserved);
        b
    }

    #[must_use]
    pub fn from_le_bytes(b: [u8; 64]) -> Self {
        let mut reserved = [0u8; 12];
        reserved.copy_from_slice(&b[52..64]);
        Self {
            skill_fingerprint_hash: u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            origin_source: b[8],
            target_axis: b[9],
            attempt_count: b[10],
            practical_pass_streak: b[11],
            last_verdict: b[12],
            user_pinned: b[13],
            task_pod_id: b[14],
            domain_rubric_id: b[15],
            online_age_sec: u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
            baseline_latency_ms: u32::from_le_bytes([b[20], b[21], b[22], b[23]]),
            best_latency_ms: u32::from_le_bytes([b[24], b[25], b[26], b[27]]),
            failure_weight_bp: u32::from_le_bytes([b[28], b[29], b[30], b[31]]),
            baseline_err_bp: u16::from_le_bytes([b[32], b[33]]),
            best_err_bp: u16::from_le_bytes([b[34], b[35]]),
            vivy_mismatch_bp: u16::from_le_bytes([b[36], b[37]]),
            recency_bp: u16::from_le_bytes([b[38], b[39]]),
            cumulative_failure_count: u32::from_le_bytes([b[40], b[41], b[42], b[43]]),
            baseline_tokens: u32::from_le_bytes([b[44], b[45], b[46], b[47]]),
            best_tokens: u32::from_le_bytes([b[48], b[49], b[50], b[51]]),
            reserved,
        }
    }
}

/// Exact `64-Byte` `#[repr(C)]` Post-Admission Skill ROI Tracker (`Zero-JSON Hot-Path`, `Spec 08` §2.5.2).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRoiTrackerC {
    pub last_used_online_sec: u64,
    pub delta_tokens: i64,
    pub use_count: u32,
    pub delta_fpy_bp: i32,
    pub delta_rounds_milli: i32,
    pub delta_latency_ms: i32,
    pub vskill_id: u16,
    pub regression_count: u16,
    pub previous_stable_version: u16,
    pub status_flags: u8,
    pub recommended_action: u8,
    pub created_online_sec: u64,
    pub reserved: [u8; 16],
}

const _: () = assert!(std::mem::size_of::<SkillRoiTrackerC>() == 64);

impl Default for SkillRoiTrackerC {
    fn default() -> Self {
        Self {
            last_used_online_sec: 0,
            delta_tokens: 0,
            use_count: 0,
            delta_fpy_bp: 0,
            delta_rounds_milli: 0,
            delta_latency_ms: 0,
            vskill_id: 0,
            regression_count: 0,
            previous_stable_version: 1,
            status_flags: SkillRoiStatus::Provisional as u8,
            recommended_action: SkillRoiRecommendation::Observe as u8,
            created_online_sec: 0,
            reserved: [0u8; 16],
        }
    }
}

impl SkillRoiTrackerC {
    /// Record one real-world execution against baseline and update ROI / auto-rollback state (`Spec 08` §3.3 & §4.2).
    pub fn observe_real_use(
        &mut self,
        current_online_sec: u64,
        caused_regression: bool,
        run_delta_fpy_bp: i32,
        run_delta_rounds_milli: i32,
        run_delta_latency_ms: i32,
        run_delta_tokens: i64,
    ) {
        self.use_count = self.use_count.saturating_add(1);
        self.last_used_online_sec = current_online_sec;

        if caused_regression {
            self.regression_count = self.regression_count.saturating_add(1);
            self.status_flags = SkillRoiStatus::RolledBack as u8;
            self.recommended_action = SkillRoiRecommendation::Prune as u8;
            return;
        }

        let n = self.use_count as i64;
        self.delta_fpy_bp = (((i64::from(self.delta_fpy_bp) * (n - 1)) + i64::from(run_delta_fpy_bp)) / n) as i32;
        self.delta_rounds_milli =
            (((i64::from(self.delta_rounds_milli) * (n - 1)) + i64::from(run_delta_rounds_milli)) / n) as i32;
        self.delta_latency_ms =
            (((i64::from(self.delta_latency_ms) * (n - 1)) + i64::from(run_delta_latency_ms)) / n) as i32;
        self.delta_tokens = ((self.delta_tokens * (n - 1)) + run_delta_tokens) / n;

        if self.use_count >= SKILL_ROI_MIN_USES && self.status_flags != SkillRoiStatus::UserPinnedKeep as u8 {
            self.status_flags = SkillRoiStatus::RoiReady as u8;
            self.recommended_action = if self.delta_fpy_bp > 0
                || self.delta_latency_ms < 0
                || self.delta_tokens < 0
            {
                if self.delta_fpy_bp >= 500 || self.delta_latency_ms <= -200 {
                    SkillRoiRecommendation::Promote as u8
                } else {
                    SkillRoiRecommendation::Keep as u8
                }
            } else {
                SkillRoiRecommendation::ReDream as u8
            };
        }
    }

    /// Check if a provisional skill has slept `> 14 online days` with `< 3` uses (`Spec 08` §4.2).
    pub fn refresh_hibernation_status(&mut self, current_online_sec: u64) {
        if self.status_flags == SkillRoiStatus::Provisional as u8
            && self.use_count < SKILL_ROI_MIN_USES
            && current_online_sec.saturating_sub(self.created_online_sec)
                >= PROVISIONAL_HIBERNATION_ONLINE_SECS
        {
            self.status_flags = SkillRoiStatus::HibernatingReview as u8;
        }
    }

    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0..8].copy_from_slice(&self.last_used_online_sec.to_le_bytes());
        b[8..16].copy_from_slice(&self.delta_tokens.to_le_bytes());
        b[16..20].copy_from_slice(&self.use_count.to_le_bytes());
        b[20..24].copy_from_slice(&self.delta_fpy_bp.to_le_bytes());
        b[24..28].copy_from_slice(&self.delta_rounds_milli.to_le_bytes());
        b[28..32].copy_from_slice(&self.delta_latency_ms.to_le_bytes());
        b[32..34].copy_from_slice(&self.vskill_id.to_le_bytes());
        b[34..36].copy_from_slice(&self.regression_count.to_le_bytes());
        b[36..38].copy_from_slice(&self.previous_stable_version.to_le_bytes());
        b[38] = self.status_flags;
        b[39] = self.recommended_action;
        b[40..48].copy_from_slice(&self.created_online_sec.to_le_bytes());
        b[48..64].copy_from_slice(&self.reserved);
        b
    }

    #[must_use]
    pub fn from_le_bytes(b: [u8; 64]) -> Self {
        let mut reserved = [0u8; 16];
        reserved.copy_from_slice(&b[48..64]);
        Self {
            last_used_online_sec: u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            delta_tokens: i64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]),
            use_count: u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
            delta_fpy_bp: i32::from_le_bytes([b[20], b[21], b[22], b[23]]),
            delta_rounds_milli: i32::from_le_bytes([b[24], b[25], b[26], b[27]]),
            delta_latency_ms: i32::from_le_bytes([b[28], b[29], b[30], b[31]]),
            vskill_id: u16::from_le_bytes([b[32], b[33]]),
            regression_count: u16::from_le_bytes([b[34], b[35]]),
            previous_stable_version: u16::from_le_bytes([b[36], b[37]]),
            status_flags: b[38],
            recommended_action: b[39],
            created_online_sec: u64::from_le_bytes([b[40], b[41], b[42], b[43], b[44], b[45], b[46], b[47]]),
            reserved,
        }
    }
}

/// Cumulative workflow-family failure tracker (`real + dream` failures never erased by a single win, `Spec 08` §2.2).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowFailureStats {
    pub total_runs: u32,
    pub real_failures: u32,
    pub dream_failures: u32,
    pub consecutive_scheduled_failures: u32,
}

impl WorkflowFailureStats {
    #[must_use]
    pub const fn cumulative_failures(&self) -> u32 {
        self.real_failures.saturating_add(self.dream_failures)
    }

    #[must_use]
    pub fn historical_error_rate_bp(&self) -> u16 {
        let denom = self.total_runs.saturating_add(self.dream_failures);
        if denom == 0 {
            return 0;
        }
        ((u64::from(self.cumulative_failures()) * 10_000) / u64::from(denom)).min(10_000) as u16
    }
}

/// Ledger tracking cumulative failures per workflow family hash for CEO `DeepReasoning` advice & `ScheduledBypass` escalation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowFailureLedger {
    families: BTreeMap<u64, WorkflowFailureStats>,
    pub suggest_failure_threshold: u32,
}

impl WorkflowFailureLedger {
    #[must_use]
    pub fn new() -> Self {
        Self {
            families: BTreeMap::new(),
            suggest_failure_threshold: DEFAULT_DEEP_SUGGEST_FAILURE_THRESHOLD,
        }
    }

    pub fn record_real_outcome(&mut self, family_hash: u64, succeeded: bool, is_scheduled: bool) {
        let entry = self.families.entry(family_hash).or_default();
        entry.total_runs = entry.total_runs.saturating_add(1);
        if succeeded {
            if is_scheduled {
                entry.consecutive_scheduled_failures = 0;
            }
        } else {
            entry.real_failures = entry.real_failures.saturating_add(1);
            if is_scheduled {
                entry.consecutive_scheduled_failures =
                    entry.consecutive_scheduled_failures.saturating_add(1);
            }
        }
    }

    pub fn record_dream_failure(&mut self, family_hash: u64) {
        let entry = self.families.entry(family_hash).or_default();
        entry.dream_failures = entry.dream_failures.saturating_add(1);
    }

    #[must_use]
    pub fn stats_for(&self, family_hash: u64) -> WorkflowFailureStats {
        self.families.get(&family_hash).cloned().unwrap_or_default()
    }
}

/// Input signals evaluated by [`FourLaneRouter::route_intake`].
#[derive(Debug, Clone)]
pub struct LaneIntakeRequest<'a> {
    pub prompt: &'a str,
    pub workflow_family_hash: u64,
    pub target_pod: TaskPodId,
    pub is_scheduled_task: bool,
    pub assumption_dirty_flag: bool,
    pub system_is_idle: bool,
    pub user_selected_lane: Option<CognitiveLane>,
    pub user_accepted_deep_suggestion: bool,
    pub single_step_low_risk: bool,
}

/// Routing decision produced by [`FourLaneRouter::route_intake`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FourLaneRouteDecision {
    pub active_lane: CognitiveLane,
    pub work_sub_mode: Option<WorkSubMode>,
    pub charter_aligned: bool,
    pub bypass_boardroom: bool,
    pub escalated_from_scheduled_bypass: bool,
    pub suggest_deep_reasoning_to_user: bool,
    pub suggestion_banner: Option<String>,
    pub isolated_clones_planned: u8,
    pub mandatory_independent_critic: bool,
    pub max_debate_or_dream_rounds: u8,
    pub target_pod: TaskPodId,
    pub cumulative_family_failures: u32,
}

pub struct FourLaneRouter;

impl FourLaneRouter {
    /// Deterministic 4-Lane Router (`Spec 08` §1.2, §2.2, §4.1, §4.2):
    /// - Preserves 100% User mode sovereignty (`Work` never forces `DeepReasoning` without User selection/consent,
    ///   instead surfacing a 1-touch `suggest_deep_reasoning_to_user` banner when `FailureCount` is high).
    /// - `ScheduledBypass` skips all orchestration unless `consecutive_scheduled_failures >= 2` or `assumption_dirty_flag`.
    /// - `Dream` runs in 3-round bursts only when idle and `memory_load_percent <= 75%`.
    #[must_use]
    pub fn route_intake(
        req: &LaneIntakeRequest<'_>,
        charter: &CompanyGenesisCharter,
        failure_ledger: &WorkflowFailureLedger,
        health_gov: &AutonomousHealthGovernorC,
    ) -> FourLaneRouteDecision {
        let trimmed = req.prompt.trim();
        if !trimmed.is_empty() && !charter.verify_alignment(trimmed) {
            return FourLaneRouteDecision {
                active_lane: CognitiveLane::Work,
                work_sub_mode: None,
                charter_aligned: false,
                bypass_boardroom: true,
                escalated_from_scheduled_bypass: false,
                suggest_deep_reasoning_to_user: false,
                suggestion_banner: None,
                isolated_clones_planned: 0,
                mandatory_independent_critic: false,
                max_debate_or_dream_rounds: 0,
                target_pod: req.target_pod,
                cumulative_family_failures: 0,
            };
        }

        let fam = failure_ledger.stats_for(req.workflow_family_hash);
        let cum_fail = fam.cumulative_failures();
        let thresh = failure_ledger.suggest_failure_threshold.max(1);

        // 1. Explicit User mode selection always wins (User Sovereignty)
        if req.user_selected_lane == Some(CognitiveLane::DeepReasoning)
            || req.user_accepted_deep_suggestion
        {
            let clones = if health_gov.memory_load_percent <= 75 { 2 } else { 1 };
            return FourLaneRouteDecision {
                active_lane: CognitiveLane::DeepReasoning,
                work_sub_mode: None,
                charter_aligned: true,
                bypass_boardroom: false,
                escalated_from_scheduled_bypass: false,
                suggest_deep_reasoning_to_user: false,
                suggestion_banner: None,
                isolated_clones_planned: clones,
                mandatory_independent_critic: true,
                max_debate_or_dream_rounds: 3,
                target_pod: req.target_pod,
                cumulative_family_failures: cum_fail,
            };
        }

        // 2. Lane 0: Scheduled Bypass (unless >= 2 consecutive failures or Dirty Flag)
        if req.is_scheduled_task && req.user_selected_lane.is_none() {
            if fam.consecutive_scheduled_failures < 2 && !req.assumption_dirty_flag {
                return FourLaneRouteDecision {
                    active_lane: CognitiveLane::ScheduledBypass,
                    work_sub_mode: None,
                    charter_aligned: true,
                    bypass_boardroom: true,
                    escalated_from_scheduled_bypass: false,
                    suggest_deep_reasoning_to_user: false,
                    suggestion_banner: None,
                    isolated_clones_planned: 0,
                    mandatory_independent_critic: false,
                    max_debate_or_dream_rounds: 1,
                    target_pod: req.target_pod,
                    cumulative_family_failures: cum_fail,
                };
            }
            // Escalate broken/dirty scheduled job into Lane 1 Work!
            let suggest = cum_fail >= thresh || fam.historical_error_rate_bp() >= 2_500;
            return FourLaneRouteDecision {
                active_lane: CognitiveLane::Work,
                work_sub_mode: Some(WorkSubMode::WorkCascadeBoardroom),
                charter_aligned: true,
                bypass_boardroom: false,
                escalated_from_scheduled_bypass: true,
                suggest_deep_reasoning_to_user: suggest,
                suggestion_banner: suggest.then(|| {
                    format!(
                        "Tác vụ định kỳ bị lỗi lặp ({} lần tích lũy) hoặc lệch giả định nền — gợi ý bật chế độ DEEP REASONING để Hội đồng CTO×CFO + Phản biện kiểm toán sâu.",
                        cum_fail
                    )
                }),
                isolated_clones_planned: 1,
                mandatory_independent_critic: true,
                max_debate_or_dream_rounds: 1,
                target_pod: req.target_pod,
                cumulative_family_failures: cum_fail,
            };
        }

        // 3. Lane 3: Idle / Taskless Dream (only when idle, empty prompt, and RAM <= 75%)
        if (req.system_is_idle && trimmed.is_empty() && req.user_selected_lane.is_none())
            || req.user_selected_lane == Some(CognitiveLane::Dream)
        {
            if health_gov.memory_load_percent <= 75 {
                return FourLaneRouteDecision {
                    active_lane: CognitiveLane::Dream,
                    work_sub_mode: None,
                    charter_aligned: true,
                    bypass_boardroom: true,
                    escalated_from_scheduled_bypass: false,
                    suggest_deep_reasoning_to_user: false,
                    suggestion_banner: None,
                    isolated_clones_planned: 2,
                    mandatory_independent_critic: true,
                    max_debate_or_dream_rounds: 3,
                    target_pod: req.target_pod,
                    cumulative_family_failures: cum_fail,
                };
            }
            return FourLaneRouteDecision {
                active_lane: CognitiveLane::Work,
                work_sub_mode: Some(WorkSubMode::CasualCommunicator),
                charter_aligned: true,
                bypass_boardroom: true,
                escalated_from_scheduled_bypass: false,
                suggest_deep_reasoning_to_user: false,
                suggestion_banner: None,
                isolated_clones_planned: 0,
                mandatory_independent_critic: false,
                max_debate_or_dream_rounds: 0,
                target_pod: req.target_pod,
                cumulative_family_failures: cum_fail,
            };
        }

        // 4. Lane 1: Work (Default) + Proactive CEO `DeepReasoning` Suggestion when FailureCount is high
        let sub_mode = if trimmed.len() < 18 {
            WorkSubMode::CasualCommunicator
        } else if req.single_step_low_risk {
            WorkSubMode::WorkFastSingleSpecialist
        } else {
            WorkSubMode::WorkCascadeBoardroom
        };

        let suggest = sub_mode != WorkSubMode::CasualCommunicator
            && (cum_fail >= thresh || fam.historical_error_rate_bp() >= 2_500);
        let banner = suggest.then(|| {
            format!(
                "CEO Gợi ý: Họ tác vụ `{}` có {} lần thất bại tích lũy (tỷ lệ lỗi {:.1}%). Bạn có muốn chuyển sang chế độ DEEP REASONING (CTO + CFO + Lõi Phản biện độc lập) không?",
                req.target_pod.bundle_id(),
                cum_fail,
                f64::from(fam.historical_error_rate_bp()) / 100.0
            )
        });

        FourLaneRouteDecision {
            active_lane: CognitiveLane::Work,
            work_sub_mode: Some(sub_mode),
            charter_aligned: true,
            bypass_boardroom: sub_mode != WorkSubMode::WorkCascadeBoardroom,
            escalated_from_scheduled_bypass: false,
            suggest_deep_reasoning_to_user: suggest,
            suggestion_banner: banner,
            isolated_clones_planned: u8::from(sub_mode != WorkSubMode::CasualCommunicator),
            mandatory_independent_critic: sub_mode == WorkSubMode::WorkCascadeBoardroom,
            max_debate_or_dream_rounds: 1,
            target_pod: req.target_pod,
            cumulative_family_failures: cum_fail,
        }
    }
}
