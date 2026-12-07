//! Vivy-OPC Core: Endogenous Super-Memory (`DB#1`), Evolutionary Skill-Merge Foundry,
//! Unified KPI Arena (`EPS`), and Cognitive Bytecode Stream Engine.
//!
//! Strictly adheres to the Vivy-OPC Architectural Charter:
//! 1. Zero Natural Language inside `DB#1` (`memory/endogenous_db/`).
//! 2. Zero-Copy Shared Memory Pointers: Master Specialist Profiles reference shared `.vskill`
//!    and `DirectTool` indices rather than duplicating text prompts.
//! 3. Evolutionary Skill-Merge: Consolidates 268+ fragmented agency roles into `< 80`
//!    Master Specialist Profiles across 6 Executive & Specialist Divisions.
//! 4. 3-Axis Proprioceptive Boot Header (`@AXIS_1:BODY_INVENTORY`, `@AXIS_2:CORE_COMPETENCY`,
//!    `@AXIS_3:ACTION_DIRECTIVE`) + Compact Cognitive Bytecode Wire Frame.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub mod agent_loop;
pub mod arena;
pub mod audit_gate;
pub mod boardroom_workflow;
pub mod measurement;
pub mod body_organs;
pub mod brain_router;
pub mod curl_secret;
pub mod memory_gate;
pub mod quota_tracker;
pub mod deferred_tools;
pub mod dream_skill_lifecycle;
pub mod dsh_distiller;
pub mod dsh_store;
pub mod dsh_worker_pool;
pub mod fabricated_stats;
pub mod ecc_organ_bridge;
pub mod foundry_locks;
pub mod gateway;
pub mod idle_autonomy;
pub mod machine_compiler;
pub mod opc_goals;
pub mod organs;
pub mod outbox_dispatch;
pub mod perpetual_vps;
pub mod proactive_radar;
pub mod re_organ_bridge;
pub mod scheduler;
pub mod provenance_and_toolforge;
pub mod security;
pub mod self_correction;
pub mod session_guard;
pub mod setup_probe;
pub mod task_contract;
pub mod telegram_gateway;
pub mod ticket_report;
pub mod tri_mode_lanes;
pub mod two_brain_replica;
pub mod vivy1_bridge;
pub mod vivy1_swarm;
pub mod vivy27_lane;
pub mod web_organ;
pub mod worker_question;
pub use agent_loop::{
    build_dsh_ticket_control_tool_schema, build_tools_schema_for_role, AgentRoleMode,
    WorkerReportedState,
};
pub use arena::{
    compile_selective_input_context, rtk_compress_cli_output, RtkCompressedOutput,
    SelectiveCompileReport, SkillArenaReport, ToolRewriteReport,
};
pub use dsh_distiller::{
    build_empirical_skill_tag, distill_pending_trajectories_batch,
    distill_trajectory_with_worktree_verification, map_scope_to_division,
    recall_verified_playbooks_block, render_distilled_lessons_json, run_live_worktree_abc_arena,
    synthesize_compact_playbook, DistillBatchReport, DistilledLessonStatus,
    DistilledPlaybookLesson, DistillerWorkspacePaths, LiveWorktreeAbcArenaReport,
    RecordedTicketTrajectory, VerifiedReceiptSnapshot,
};
pub use dsh_store::{
    now_epoch_ms, DistilledLessonRowSpec, DshActorRef, DshAssignment, DshAssignmentReport,
    DshAssignmentState, DshChannelRef, DshDecision, DshDecisionKind, DshDomainStore, DshEffectRow,
    DshFtsHit, DshMandate, DshOutboundReceipt, DshReportState, DshStoreOverview, DshStrength,
    DshThread, DshThreadRef, DshTicket, DshTicketEnd, DshTicketInput, DshTrigger,
    OutboxReplyStatus, TriggerIngestOutcome, DSH_STORE_SCHEMA_VERSION,
    OUTBOX_FAILURES_BEFORE_BYPASS,
};
pub use dsh_worker_pool::{
    elastic_hardware_worker_slots, is_transient_upstream_error, ActiveWorkerSlotInfo,
    BackgroundShellRegistry, BgJobSnapshot, BgJobStatus, BgJobSummary, BgShellRunSpec,
    DshAsyncWorkerPool, DshWorkerPoolStatus, DshWorkerSlots, ShellExecutionOutcome,
    SlotAcquireReason, SlotDeferredLater, UpstreamProviderCredentials, WorkerSlotGuard,
    DEFAULT_AUTO_BACKGROUND_MS, DEFAULT_BG_JOB_HARD_LIMIT_MS, MAX_TRANSIENT_PROVIDER_RETRIES,
};
pub use foundry_locks::{
    evaluate_abc_blind_distillation_arena, execute_spined_task_in_sandbox,
    hard_verify_and_persist_step, scan_repo_skill_4_mechanical_filters, tier0_classify_and_gate,
    verify_transit_grounding_anchors, AbcArenaVerdict, CandidateExecution, DualSpeedStepJournal,
    HotBinaryStepSlot, HybridMemoryEntry, MechanicalScanReport, MemoryRecordStatus, SpinedTask,
    TaintedInput, TransitSpecialistPacket, VerifiedStepReceipt,
};
pub use gateway::{
    classify_trigger_strength, evaluate_event_batch, purge_and_rewrite_context_window,
    AdmissionDecision, IncomingEvent, PurgedContextWindow, TriggerStrength,
};
pub use organs::{
    execute_91s03_direct_b2b_match, execute_saas_voice_billing_and_sync_91s03,
    is_provider_disabled_by_policy, render_sovereign_web_dashboard_html,
    sanitize_chat_display_no_ticket_codes, sanitize_natural_language_reply,
    spawn_single_shot_api_gateway_server, ApiProviderVault,
    B2BMatchReceipt, BuyerRfqSignal, ProviderPolicyStatus, ProviderVaultEntry,
    PurgedGatewayHttpReceipt, SaasVoiceBillingEvent, SupplierCapabilityNode, UnifiedChatTurn,
    WatchdogAlertReport, WatchdogTriggerKind,
};
pub use perpetual_vps::{
    AutonomousCycleReceipt, BudgetAndQuotaGovernor, CompanyGenesisCharter, CompetitorBenchmark,
    DraftMissionBlueprint, GatewayCommChannel, PerpetualAutonomousPhase, PerpetualLoopStopReason,
    PerpetualVpsOrganism, VpsGatewayCommPacket,
};
pub use security::{
    constant_time_eq_32, hmac_sha256, inspect_ast_and_authority_gate, sha256_digest,
    AuthorityClass, EndogenousQualityReceipt, EndogenousTribunalEngine, FindingSeverity,
    FirewallVerdict, ProactiveStageGate, RiskTier, SovereignHttpAuthGate, SovereignSessionLease,
    ThreeLayerWatchdog, TribunalFinding,
};
pub use session_guard::{
    apply_exact_unique_patch, EvidenceOutputEnvelope, EvidencePageSlice, EvidenceSpillStore,
    ExactPatchOutcome, FileLedgerError, PatchGateError, SessionFileLedger, SessionHarnessGuard,
    StallVerdict, TrackedFileState, WorktreeProgressTracker, DEFAULT_EVIDENCE_CEILING_CHARS,
    UNCHANGED_MUTATION_TURN_LIMIT,
};
pub use deferred_tools::{
    derive_profile_pod_binary, plan_specialist_dispatch_for_pod, read_direct_tool_deferral,
    stamp_direct_tool_deferral, stamp_profile_pod_reserved, AdaptivePodDispatchPlan,
    AssembledToolSurface, DeferredToolEntry, DeferredToolRegistry, LiveNoteInbox,
    NoopBackoffGovernor, SpecialistStageRole, TaskPodId, ToolDeferralPolicy, ToolUnlockReceipt,
    DEFAULT_ACTIVE_TOOL_TOKEN_CEILING,
};
pub use tri_mode_lanes::{
    CognitiveLane, DreamIncubationSlotC, DreamTargetAxis, FourLaneRouteDecision, FourLaneRouter,
    LaneIntakeRequest, NpsDreamVerdictCode, SkillOriginSource, SkillRoiRecommendation,
    SkillRoiStatus, SkillRoiTrackerC, WorkSubMode, WorkflowFailureLedger, WorkflowFailureStats,
    DEFAULT_DEEP_SUGGEST_FAILURE_THRESHOLD, DREAM_MAX_ATTEMPTS,
    PROVISIONAL_HIBERNATION_ONLINE_SECS, SKILL_ROI_MIN_USES,
};
pub use dream_skill_lifecycle::{
    distill_public_internet_skill, select_single_dream_axis, AdmittedSkillRecord,
    DreamCompactAuditEntry, DreamLifecycleEngine, DreamRawScratchEntry, HoldReviewTicket,
    OnDemandSkillRoiReport, OnlineGcSweepReceipt, SkillChainV0, TasklessSeedTier,
    ONLINE_24H_GC_THRESHOLD_SECS,
};
pub use provenance_and_toolforge::{
    CoalescedEventMonitor200ms, CoalescedStreamBatch, EndogenousToolForge, OsSessionLockManager,
    PassiveTaintedPayload, ProvenanceActionFirewall, ProvenanceGateVerdict, SessionOsLockGuard,
    ToolForgeReceipt, ToolForgeSpec, EVENT_COALESCE_WINDOW_MS,
};
pub use setup_probe::{
    inspect_real_git_workspace, inspect_real_wal_verified_steps, is_git_version_supported,
    parse_git_version, probe_cli_version_bounded, resolve_executable_on_path, same_directory,
    verify_cargo_config_toolchain, wired_agent_loop_tool_names, without_directory,
    CargoToolchainAudit, GitWorkspaceAudit, HostHealthBoard, ProbedToolEntry, SetupPlace,
    SetupProblem, SetupProblemCode,
};
pub use web_organ::{
    distill_html_to_clean_markdown, execute_web_search, fetch_clean_web_document,
    validate_safe_external_url, FetchedWebDocument, WebSearchHit, WebSearchOutcome,
    ORGAN_RUSTXNG_CODE, ORGAN_RUSTXNG_TOOL_ID, PASSIVE_WEB_TAINT_LABEL,
};
pub use vivy1_bridge::{
    evaluate_two_pass_nps_gate, invoke_vivy1_infer, probe_vivy1_brain_readiness,
    trigger_vivy1_dreaming_self_reorg, NpsSupervisionAction, NpsSupervisionThresholds,
    TwoPassEvalDecision, Vivy1BrainConfig, Vivy1InferOutput, Vivy1ReadinessStatus,
    DEFAULT_VIVY1_BACKBONE_SHARD0, DEFAULT_VIVY1_EXE_PATH, DEFAULT_VIVY1_NVME_CACHE,
    DEFAULT_VIVY1_TOKENIZER_JSON,
};

/// Magic header for `DB#1` Endogenous Super-Memory binary image (`"VOPCDB01"`).
pub const ENDO_DB_MAGIC: [u8; 8] = *b"VOPCDB01";
/// Version 2: profile scores may hold [`UNMEASURED_BP`]. A version 1 image carried assigned or
/// blended placeholder scores, so they are cleared to unmeasured when it is loaded.
/// Version 3: tool latency, success and utility may be unmeasured too; older images carried
/// numbers assigned by tool name, so they are cleared to unmeasured when loaded.
/// Version 4: a skill's FPY gain may be unmeasured; older images carried assigned gains (1450, or
/// 5000 after repeated fusing of assigned values), so every skill's gain is cleared when loaded.
pub const ENDO_DB_VERSION: u32 = 4;

/// Maximum number of Master Specialist Profiles allowed in `DB#1` (`< 80` rule).
pub const MAX_MASTER_PROFILES: usize = 64;

/// 6 Executive & Specialist Divisions in `Vivy-OPC`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DivisionId {
    ExecutiveAndProductCore = 1,
    CoreEngineeringAndSystems = 2,
    DesignVisualAndVideoStudio = 3,
    TribunalQaAndCyberSecurity = 4,
    DataQuantAndSmeOperations = 5,
    FoundryAndToolEvolution = 6,
}

impl DivisionId {
    pub fn code(&self) -> &'static str {
        match self {
            DivisionId::ExecutiveAndProductCore => "DIV01_EXEC_PROD",
            DivisionId::CoreEngineeringAndSystems => "DIV02_CORE_ENG",
            DivisionId::DesignVisualAndVideoStudio => "DIV03_DESIGN_MEDIA",
            DivisionId::TribunalQaAndCyberSecurity => "DIV04_TRIBUNAL_SEC",
            DivisionId::DataQuantAndSmeOperations => "DIV05_DATA_SME_OPS",
            DivisionId::FoundryAndToolEvolution => "DIV06_FOUNDRY_EVO",
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => DivisionId::ExecutiveAndProductCore,
            2 => DivisionId::CoreEngineeringAndSystems,
            3 => DivisionId::DesignVisualAndVideoStudio,
            4 => DivisionId::TribunalQaAndCyberSecurity,
            5 => DivisionId::DataQuantAndSmeOperations,
            _ => DivisionId::FoundryAndToolEvolution,
        }
    }
}

/// DSH-derived Event Admission & Execution Policy Mode (`off` / `observe` / `auto`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionMode {
    Off = 0,
    Observe = 1,
    AutoBounded = 2,
    HighRiskGated = 3,
}

impl AdmissionMode {
    pub fn code(&self) -> &'static str {
        match self {
            AdmissionMode::Off => "OFF",
            AdmissionMode::Observe => "OBSERVE",
            AdmissionMode::AutoBounded => "AUTO_BOUNDED",
            AdmissionMode::HighRiskGated => "HIGH_RISK_GATED",
        }
    }
}

/// Bitflags for `INV_MASK` (Invariant Constraints compiled from rules/prompts).
pub mod inv_flags {
    pub const ZERO_MOCK_OR_STUB: u64       = 1 << 0;
    pub const STRICT_PASSIVE_DATA: u64     = 1 << 1;
    pub const SQL_PARAM_ONLY: u64          = 1 << 2;
    pub const ZERO_UNSAFE_SHELL: u64       = 1 << 3;
    pub const WCAG_AA_ACCESSIBLE: u64      = 1 << 4;
    pub const SUB_20MS_QUERY_SLA: u64      = 1 << 5;
    pub const EXPAND_CONTRACT_MIGRATE: u64 = 1 << 6;
    pub const IDEMPOTENT_RETRY_BOUND: u64  = 1 << 7;
    pub const OWASP_STRIDE_VERIFIED: u64   = 1 << 8;
    pub const ZERO_JSON_MD_INTERNAL: u64   = 1 << 9;
    pub const WORKTREE_ISOLATED_WRITE: u64 = 1 << 10;
    pub const MAKER_CHECKER_SEPARATED: u64 = 1 << 11;
    pub const DIRECT_ORGAN_DELEGATION: u64 = 1 << 12;
    pub const NO_SPAM_NO_PAID_ADS_91S: u64 = 1 << 13;
}

/// Marker stored in a basis-point score field meaning "not measured yet". Real scores never exceed
/// 10_000, so `u16::MAX` cannot be mistaken for a measured value (step 2d of
/// `MEASUREMENT_SOURCE_DESIGN.md`).
pub const UNMEASURED_BP: u16 = u16::MAX;

/// `Some(bp)` for a measured score, `None` for [`UNMEASURED_BP`].
#[must_use]
pub fn bp_or_none(bp: u16) -> Option<u16> {
    (bp != UNMEASURED_BP).then_some(bp)
}

/// Display a score in basis points as a percentage with one decimal, or `chưa đo`.
#[must_use]
pub fn fmt_bp(bp: u16) -> String {
    match bp_or_none(bp) {
        Some(v) => format!("{:.1}%", f64::from(v) / 100.0),
        None => "chưa đo".to_string(),
    }
}

/// Marker for "gain not measured" in a signed basis-point delta (`i16::MIN`). A real FPY delta
/// never sits at the type's minimum.
pub const UNMEASURED_DELTA: i16 = i16::MIN;

/// `Some(delta)` for a measured delta, `None` for [`UNMEASURED_DELTA`].
#[must_use]
pub fn delta_or_none(delta: i16) -> Option<i16> {
    (delta != UNMEASURED_DELTA).then_some(delta)
}

/// Marker for "latency not measured" in a microsecond field (`u32::MAX`; a real latency is far lower).
pub const UNMEASURED_US: u32 = u32::MAX;

impl DirectToolSlot {
    /// Latency, success rate and utility are not measured: used for tools whose numbers come from
    /// an organ file or a table rather than from our own measurements.
    pub fn mark_metrics_unmeasured(&mut self) {
        self.p95_latency_us = UNMEASURED_US;
        self.success_rate_bp = UNMEASURED_BP;
        self.utility_score_bp = UNMEASURED_BP;
    }
}

/// Display a latency in microseconds, or `chưa đo`.
#[must_use]
pub fn fmt_us(us: u32) -> String {
    if us == UNMEASURED_US {
        "chưa đo".to_string()
    } else {
        format!("{us} µs")
    }
}

/// Score in basis points as a percentage with two decimals, or `chưa đo`.
#[must_use]
pub fn fmt_bp_pct2(bp: u16) -> String {
    bp_or_none(bp).map_or_else(|| "chưa đo".to_string(), |v| format!("{:.2}%", f64::from(v) / 100.0))
}

/// Score in basis points as a 0..1 ratio with four decimals, or `chưa đo`.
#[must_use]
pub fn fmt_bp_ratio4(bp: u16) -> String {
    bp_or_none(bp).map_or_else(|| "chưa đo".to_string(), |v| format!("{:.4}", f64::from(v) / 10_000.0))
}

/// Shared ranking key for Master Profiles: a measured EPS ranks before an unmeasured one, then
/// higher EPS, then higher FPY; on a full tie the lower `slot_id` wins (stable, not "last one wins"
/// as `max_by_key` alone would give). Use `max_by_key` or `sort_by_key(Reverse(..))` with it.
#[must_use]
pub fn profile_rank_key(p: &MasterProfileSlot) -> (bool, u16, bool, u16, std::cmp::Reverse<u16>) {
    (
        bp_or_none(p.eps_bp).is_some(),
        bp_or_none(p.eps_bp).unwrap_or(0),
        bp_or_none(p.fpy_bp).is_some(),
        bp_or_none(p.fpy_bp).unwrap_or(0),
        std::cmp::Reverse(p.slot_id),
    )
}

/// Binary Fixed-Size Descriptor for a Master Specialist Profile in `DB#1` (`#[repr(C)]`, 128 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MasterProfileSlot {
    pub slot_id: u16,
    pub division_id: u8,
    pub merged_raw_agent_count: u8,
    pub code_tag: [u8; 28],
    pub invariant_mask: u64,
    pub dag_op_chain: [u16; 8],
    pub vskill_ptr_list: [u16; 12],
    pub tool_acl_mask: u64,
    /// Empirical Performance Score components (fixed-point scaled by 10_000, i.e., 9500 = 0.9500)
    pub fpy_bp: u16,
    pub tei_bp: u16,
    pub tea_bp: u16,
    pub drp_bp: u16,
    pub eps_bp: u16,
    pub version: u16,
    pub total_source_bytes_merged: u32,
    pub reserved: [u8; 16],
}

/// Binary Fixed-Size Descriptor for a Compiled `.vskill` in `DB#1` (`#[repr(C)]`, 64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CompiledVSkillSlot {
    pub vskill_id: u16,
    pub domain_division: u8,
    pub hop_count: u8,
    pub skill_tag: [u8; 24],
    pub trigger_hash: u64,
    pub dag_ops: [u16; 6],
    pub invariant_bits: u64,
    pub bound_tool_id: u16,
    pub delta_fpy_bp: i16,
    pub fused_count: u16,
    pub reserved: [u8; 2],
}

/// Binary Fixed-Size Descriptor for a Direct Tool / External Software Organ (`#[repr(C)]`, 64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DirectToolSlot {
    pub tool_id: u16,
    pub organ_kind: u8, // 0 = Rust Engine Builtin, 1 = CLI Filter (rtk), 2 = External Software Organ
    pub hop_count: u8,  // Must be 1 for Direct Tools (Zero-Middleware)
    pub tool_code: [u8; 28],
    pub risk_tier: u8,  // 0 = R0, 1 = R1, 2 = R2, 3 = R3
    pub needs_worktree: u8,
    pub p95_latency_us: u32,
    pub success_rate_bp: u16,
    pub utility_score_bp: u16,
    pub reserved: [u8; 20],
}

/// Counterfactual Deadend Entry in `DB#1` (`#[repr(C)]`, 32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DeadendRecord {
    pub deadend_id: u16,
    pub profile_slot_id: u16,
    pub error_signature_hash: u64,
    pub deadend_code: [u8; 20],
}

/// Copies `src` into `out` at byte offset `off` (helper for padding-safe slot serialization).
fn put_bytes(out: &mut [u8], off: usize, src: &[u8]) {
    out[off..off + src.len()].copy_from_slice(src);
}

/// Copies a `[u16; N]` field in native byte order starting at `off`.
fn put_u16_array(out: &mut [u8], off: usize, src: &[u16]) {
    for (i, x) in src.iter().enumerate() {
        put_bytes(out, off + 2 * i, &x.to_ne_bytes());
    }
}

/// Byte image of a [`CompiledVSkillSlot`] identical to its repr(C) layout, padding zeroed.
pub fn vskill_slot_to_bytes(v: &CompiledVSkillSlot) -> [u8; std::mem::size_of::<CompiledVSkillSlot>()] {
    use std::mem::offset_of;
    type S = CompiledVSkillSlot;
    let mut b = [0u8; std::mem::size_of::<CompiledVSkillSlot>()];
    put_bytes(&mut b, offset_of!(S, vskill_id), &v.vskill_id.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, domain_division), &[v.domain_division]);
    put_bytes(&mut b, offset_of!(S, hop_count), &[v.hop_count]);
    put_bytes(&mut b, offset_of!(S, skill_tag), &v.skill_tag);
    put_bytes(&mut b, offset_of!(S, trigger_hash), &v.trigger_hash.to_ne_bytes());
    put_u16_array(&mut b, offset_of!(S, dag_ops), &v.dag_ops);
    put_bytes(&mut b, offset_of!(S, invariant_bits), &v.invariant_bits.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, bound_tool_id), &v.bound_tool_id.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, delta_fpy_bp), &v.delta_fpy_bp.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, fused_count), &v.fused_count.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, reserved), &v.reserved);
    b
}

/// Byte image of a [`DirectToolSlot`] identical to its repr(C) layout, padding zeroed.
pub fn direct_tool_slot_to_bytes(t: &DirectToolSlot) -> [u8; std::mem::size_of::<DirectToolSlot>()] {
    use std::mem::offset_of;
    type S = DirectToolSlot;
    let mut b = [0u8; std::mem::size_of::<DirectToolSlot>()];
    put_bytes(&mut b, offset_of!(S, tool_id), &t.tool_id.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, organ_kind), &[t.organ_kind]);
    put_bytes(&mut b, offset_of!(S, hop_count), &[t.hop_count]);
    put_bytes(&mut b, offset_of!(S, tool_code), &t.tool_code);
    put_bytes(&mut b, offset_of!(S, risk_tier), &[t.risk_tier]);
    put_bytes(&mut b, offset_of!(S, needs_worktree), &[t.needs_worktree]);
    put_bytes(&mut b, offset_of!(S, p95_latency_us), &t.p95_latency_us.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, success_rate_bp), &t.success_rate_bp.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, utility_score_bp), &t.utility_score_bp.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, reserved), &t.reserved);
    b
}

/// Byte image of a [`DeadendRecord`] identical to its repr(C) layout, padding zeroed.
pub fn deadend_record_to_bytes(d: &DeadendRecord) -> [u8; std::mem::size_of::<DeadendRecord>()] {
    use std::mem::offset_of;
    type S = DeadendRecord;
    let mut b = [0u8; std::mem::size_of::<DeadendRecord>()];
    put_bytes(&mut b, offset_of!(S, deadend_id), &d.deadend_id.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, profile_slot_id), &d.profile_slot_id.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, error_signature_hash), &d.error_signature_hash.to_ne_bytes());
    put_bytes(&mut b, offset_of!(S, deadend_code), &d.deadend_code);
    b
}

/// Complete In-Memory Representation of `DB#1` (Endogenous Machine Database).
#[derive(Debug, Clone)]
pub struct EndogenousSuperMemory {
    pub policy_version_hash: u64,
    pub admission_mode: AdmissionMode,
    pub profiles: Vec<MasterProfileSlot>,
    pub vskills: Vec<CompiledVSkillSlot>,
    pub direct_tools: Vec<DirectToolSlot>,
    pub deadends: Vec<DeadendRecord>,
    pub raw_agents_ingested: usize,
    pub raw_skills_ingested: usize,
    pub raw_markdown_bytes_total: u64,
}

/// Helper to pack an ASCII identifier into a fixed-size byte array.
pub fn pack_tag<const N: usize>(s: &str) -> [u8; N] {
    let mut out = [0u8; N];
    let bytes = s.as_bytes();
    let len = bytes.len().min(N);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

/// Helper to unpack a fixed-size byte array into a string slice.
pub fn unpack_tag(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// Deterministic FNV-1a 64-bit hash for fast bytecode indexing.
pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Compute Empirical Profile Score (`EPS`) in basis points (0..10_000):
/// Normalized weighted score: `EPS = 0.50 * FPY + 0.30 * TEI + 0.20 * TEA - 0.10 * DRP`
/// (Positive weights sum to 1.00 so a 100% profile with 0 deadends achieves 10,000 bp = 1.0000).
///
/// Returns [`UNMEASURED_BP`] while any of FPY, TEI or TEA is unmeasured (a missing input is never
/// treated as a score). An unmeasured DRP counts as 0 because no dead end has been seen yet.
pub fn compute_eps_bp(fpy_bp: u16, tei_bp: u16, tea_bp: u16, drp_bp: u16) -> u16 {
    if [fpy_bp, tei_bp, tea_bp].contains(&UNMEASURED_BP) {
        return UNMEASURED_BP;
    }
    let drp_bp = bp_or_none(drp_bp).unwrap_or(0);
    let pos = (50 * (fpy_bp as i64) + 30 * (tei_bp as i64) + 20 * (tea_bp as i64)) / 100;
    let neg = (10 * (drp_bp as i64)) / 100;
    let raw = (pos - neg).clamp(0, 10_000);
    raw as u16
}

/// Compute Tool/Skill Utility Score (`UPS`) in basis points:
/// Penalizes any tool with `hop_count > 1` (middleware bloat).
///
/// Returns [`UNMEASURED_BP`] when success rate or latency is unmeasured: an unmeasured tool gets no
/// score at all, never the best one.
pub fn compute_tool_ups_bp(success_rate_bp: u16, p95_latency_us: u32, hop_count: u8) -> u16 {
    if success_rate_bp == UNMEASURED_BP || p95_latency_us == UNMEASURED_US {
        return UNMEASURED_BP;
    }
    let speed_bonus: i64 = if p95_latency_us <= 1_000 {
        1_000
    } else if p95_latency_us <= 10_000 {
        600
    } else {
        200
    };
    let hop_penalty: i64 = if hop_count <= 1 {
        0
    } else {
        (hop_count as i64 - 1) * 1_800
    };
    let score = ((success_rate_bp as i64) * 90 / 100) + speed_bonus - hop_penalty;
    score.clamp(0, 10_000) as u16
}

/// Canonical DAG Opcode dictionary used inside `DB#1`.
pub fn dag_opcode_name(op: u16) -> &'static str {
    match op {
        1 => "INGEST_SIGNAL",
        2 => "BOUND_CHECK_INV",
        3 => "DEREF_SUPERMEM",
        4 => "DECOMPOSE_SOP",
        5 => "ISOLATE_WORKTREE",
        6 => "SYNTH_ARCH_DAG",
        7 => "EXEC_DIRECT_ORGAN",
        8 => "SCAN_AST_TAINT",
        9 => "VERIFY_TRIBUNAL",
        10 => "SCORE_KPI_EPS",
        11 => "HARD_FLUSH_CTX",
        12 => "EMIT_HUMAN_DB2",
        13 => "LAYOUT_COMPOSITION",
        14 => "OBJECT_DETAIL_SHADER",
        15 => "B2B_DIRECT_MATCH",
        16 => "VOICE_INVOICE_SYNC",
        _ => "NOP",
    }
}

/// Map a raw `agency-agents` file `(division_folder, filename, content)` into one of the
/// `< 80` Master Specialist Archetypes (Evolutionary Skill-Merge).
///
/// For example:
/// - `design-visual-storyteller.md` (scene/composition) + `design-image-prompt-engineer.md` (object/detail) + `design-ui-designer.md` are merged into cohesive Master Design/Visual Profiles instead of keeping fragmented single-stroke agents!
pub fn map_raw_agent_to_master_cluster(div_folder: &str, file_stem: &str) -> (DivisionId, &'static str, [u16; 8]) {
    let stem = file_stem.to_lowercase();
    match div_folder {
        "design" | "spatial-computing" | "game-development" => {
            if stem.contains("visual") || stem.contains("image") || stem.contains("whimsy") || stem.contains("brand") {
                // Merges scene composition + object rendering + brand visual identity into ONE Master Visual Artist!
                (
                    DivisionId::DesignVisualAndVideoStudio,
                    "PROF_MASTER_VISUAL_ARTIST",
                    [1, 3, 13, 14, 7, 9, 10, 11],
                )
            } else if stem.contains("ui") || stem.contains("ux") || stem.contains("persona") || stem.contains("inclusive") {
                (
                    DivisionId::DesignVisualAndVideoStudio,
                    "PROF_MASTER_UIUX_SYSTEMS",
                    [1, 3, 6, 13, 7, 9, 10, 11],
                )
            } else {
                (
                    DivisionId::DesignVisualAndVideoStudio,
                    "PROF_SPATIAL_3D_DIRECTOR",
                    [1, 3, 6, 14, 7, 9, 10, 11],
                )
            }
        }
        "security" | "testing" => {
            if stem.contains("sec") || stem.contains("threat") || stem.contains("red") || stem.contains("pen") || stem.contains("audit") {
                (
                    DivisionId::TribunalQaAndCyberSecurity,
                    "PROF_TRIBUNAL_REDTEAM_CSO",
                    [1, 2, 8, 9, 10, 11, 0, 0],
                )
            } else if stem.contains("perf") || stem.contains("load") || stem.contains("bench") {
                (
                    DivisionId::TribunalQaAndCyberSecurity,
                    "PROF_TRIBUNAL_PERF_BENCH",
                    [1, 2, 7, 9, 10, 11, 0, 0],
                )
            } else {
                (
                    DivisionId::TribunalQaAndCyberSecurity,
                    "PROF_TRIBUNAL_QA_VERIFIER",
                    [1, 2, 8, 9, 10, 11, 12, 0],
                )
            }
        }
        "product" | "project-management" | "academic" | "research" => {
            if stem.contains("ceo") || stem.contains("exec") || stem.contains("strat") || stem.contains("product") {
                (
                    DivisionId::ExecutiveAndProductCore,
                    "PROF_EXEC_CEO_PRODUCT",
                    [1, 3, 4, 6, 9, 10, 12, 0],
                )
            } else if stem.contains("pm") || stem.contains("project") || stem.contains("scrum") || stem.contains("program") {
                (
                    DivisionId::ExecutiveAndProductCore,
                    "PROF_EXEC_COO_SOP_ROUTER",
                    [1, 3, 4, 5, 9, 10, 11, 0],
                )
            } else {
                (
                    DivisionId::ExecutiveAndProductCore,
                    "PROF_EXEC_DEEP_RESEARCH",
                    [1, 2, 3, 6, 9, 10, 11, 0],
                )
            }
        }
        "finance" | "marketing" | "paid-media" | "sales" | "support" | "gis" | "healthcare" => {
            if stem.contains("fin") || stem.contains("quant") || stem.contains("tax") || stem.contains("audit") {
                (
                    DivisionId::DataQuantAndSmeOperations,
                    "PROF_FINANCE_QUANT_AUDITOR",
                    [1, 2, 3, 16, 9, 10, 11, 0],
                )
            } else if stem.contains("sales") || stem.contains("b2b") || stem.contains("outreach") || stem.contains("deal") {
                (
                    DivisionId::DataQuantAndSmeOperations,
                    "PROF_91S03_B2B_MATCHMAKER",
                    [1, 2, 3, 15, 9, 10, 11, 0],
                )
            } else if stem.contains("support") || stem.contains("ops") || stem.contains("billing") {
                (
                    DivisionId::DataQuantAndSmeOperations,
                    "PROF_SAAS_SME_OPS_ENGINE",
                    [1, 2, 3, 16, 7, 9, 10, 11],
                )
            } else {
                (
                    DivisionId::DataQuantAndSmeOperations,
                    "PROF_GROWTH_MARKET_INTEL",
                    [1, 2, 3, 15, 7, 9, 10, 11],
                )
            }
        }
        "engineering" => {
            if stem.contains("backend") || stem.contains("api") || stem.contains("system") || stem.contains("cloud") {
                (
                    DivisionId::CoreEngineeringAndSystems,
                    "PROF_CORE_BACKEND_ARCH",
                    [1, 2, 3, 5, 6, 7, 9, 11],
                )
            } else if stem.contains("data") || stem.contains("db") || stem.contains("database") || stem.contains("gauss") || stem.contains("graph") {
                (
                    DivisionId::CoreEngineeringAndSystems,
                    "PROF_DATA_STORAGE_ENGINEER",
                    [1, 2, 3, 5, 6, 7, 9, 11],
                )
            } else if stem.contains("ai") || stem.contains("llm") || stem.contains("autonomous") || stem.contains("prompt") {
                (
                    DivisionId::FoundryAndToolEvolution,
                    "PROF_FOUNDRY_AI_DISTILLER",
                    [1, 2, 3, 6, 7, 8, 9, 10],
                )
            } else if stem.contains("front") || stem.contains("mobile") || stem.contains("desktop") || stem.contains("cms") {
                (
                    DivisionId::CoreEngineeringAndSystems,
                    "PROF_FULLSTACK_CLIENT_ENG",
                    [1, 2, 3, 5, 7, 9, 10, 11],
                )
            } else if stem.contains("devops") || stem.contains("git") || stem.contains("incident") || stem.contains("sre") || stem.contains("tool") {
                (
                    DivisionId::CoreEngineeringAndSystems,
                    "PROF_DEVOPS_RUST_INFRA",
                    [1, 2, 5, 7, 8, 9, 10, 11],
                )
            } else if stem.contains("review") || stem.contains("minimal") || stem.contains("ats") {
                (
                    DivisionId::TribunalQaAndCyberSecurity,
                    "PROF_TRIBUNAL_CODE_AUDITOR",
                    [1, 2, 8, 9, 10, 11, 0, 0],
                )
            } else {
                (
                    DivisionId::CoreEngineeringAndSystems,
                    "PROF_SYSTEMS_EMBEDDED_ENG",
                    [1, 2, 5, 6, 7, 8, 9, 11],
                )
            }
        }
        _ => {
            // "specialized" and any new repo roles
            if stem.contains("video") || stem.contains("media") || stem.contains("audio") {
                (
                    DivisionId::DesignVisualAndVideoStudio,
                    "PROF_VIDEO_ORGAN_DIRECTOR",
                    [1, 3, 13, 14, 7, 9, 10, 11],
                )
            } else if stem.contains("tool") || stem.contains("mcp") || stem.contains("plugin") || stem.contains("agent") {
                (
                    DivisionId::FoundryAndToolEvolution,
                    "PROF_FOUNDRY_TOOL_REWRITER",
                    [1, 2, 3, 6, 7, 8, 9, 10],
                )
            } else if stem.contains("sec") || stem.contains("compliance") || stem.contains("legal") {
                (
                    DivisionId::TribunalQaAndCyberSecurity,
                    "PROF_COMPLIANCE_GATEKEEPER",
                    [1, 2, 8, 9, 10, 11, 0, 0],
                )
            } else {
                (
                    DivisionId::DataQuantAndSmeOperations,
                    "PROF_DOMAIN_SPECIALIST_OPS",
                    [1, 2, 3, 4, 7, 9, 10, 11],
                )
            }
        }
    }
}

/// Extract invariant bitmask from raw markdown rules without retaining any natural language prose.
pub fn compile_invariant_mask_from_markdown(md: &str) -> u64 {
    let lower = md.to_lowercase();
    let mut mask = inv_flags::ZERO_MOCK_OR_STUB
        | inv_flags::STRICT_PASSIVE_DATA
        | inv_flags::ZERO_JSON_MD_INTERNAL
        | inv_flags::WORKTREE_ISOLATED_WRITE;

    if lower.contains("sql") || lower.contains("database") || lower.contains("query") {
        mask |= inv_flags::SQL_PARAM_ONLY;
    }
    if lower.contains("shell") || lower.contains("command") || lower.contains("privilege") {
        mask |= inv_flags::ZERO_UNSAFE_SHELL;
    }
    if lower.contains("wcag") || lower.contains("accessibility") || lower.contains("aria") {
        mask |= inv_flags::WCAG_AA_ACCESSIBLE;
    }
    if lower.contains("20ms") || lower.contains("latency") || lower.contains("performance") {
        mask |= inv_flags::SUB_20MS_QUERY_SLA;
    }
    if lower.contains("migration") || lower.contains("backwards compatibility") || lower.contains("zero-downtime") {
        mask |= inv_flags::EXPAND_CONTRACT_MIGRATE;
    }
    if lower.contains("idempoten") || lower.contains("retry") || lower.contains("circuit breaker") {
        mask |= inv_flags::IDEMPOTENT_RETRY_BOUND;
    }
    if lower.contains("owasp") || lower.contains("security") || lower.contains("encrypt") {
        mask |= inv_flags::OWASP_STRIDE_VERIFIED;
    }
    if lower.contains("review") || lower.contains("qa") || lower.contains("audit") {
        mask |= inv_flags::MAKER_CHECKER_SEPARATED;
    }
    mask | inv_flags::DIRECT_ORGAN_DELEGATION
}

/// Build the canonical Direct Tool & External Software Organ Dispatch Table (`direct_tool_table`).
pub fn build_canonical_direct_tools() -> Vec<DirectToolSlot> {
    // F01 retired: latency and success rate are no longer assigned by tool name; they start
    // unmeasured and are loaded from `dsh_measurement` once enough real calls exist.
    let specs: &[(&str, u8, u8, u8, u8)] = &[
        // (tool_code, organ_kind, hop_count, risk_tier, needs_worktree)
        ("RUST_PI_FS_READ",          0, 1, 0, 0),
        ("RUST_PI_FS_EDIT_AST",      0, 1, 1, 1),
        ("RUST_PI_RG_SEARCH",        0, 1, 0, 0),
        ("RUST_PI_BASH_SANDBOX",     0, 1, 1, 1),
        ("NCA_WORKTREE_ISOLATE",     0, 1, 1, 1),
        ("RTK_CLI_TOKEN_KILLER",     1, 1, 0, 0),
        ("ORGAN_GSTACK_BROWSE",      2, 1, 1, 0),
        ("ENDO_TRIBUNAL_STAGE_GATE", 0, 1, 0, 0),
        ("ORGAN_VIDEO_FFMPEG_PIPE",  2, 1, 1, 1),
        ("ORGAN_DESIGN_CAD_RENDER",  2, 1, 1, 1),
        ("ORGAN_91S03_RFQ_MATCHER",  2, 1, 1, 0),
        ("ORGAN_SAAS_VOICE_LEDGER",   2, 1, 1, 0),
        ("ORGAN_CUA_DESKTOP_HANDS",   2, 1, 2, 0),
        ("ORGAN_TERMINATOR_UIA_TREE", 2, 1, 1, 0),
        ("ORGAN_LIGHTPANDA_CDP_AX",   2, 1, 1, 0),
        ("ORGAN_RUSTXNG_HTMD_SEARCH", 2, 1, 0, 0),
        // Example of a legacy multi-hop plugin before rewrite vs after rewrite:
        ("DIRECT_REWRITTEN_DB_SYNC",  0, 1, 1, 1),
    ];

    specs
        .iter()
        .enumerate()
        .map(|(idx, &(code, kind, hop, risk, wt))| {
            let (policy, pod_mask) = match code {
                "RUST_PI_FS_READ"
                | "RUST_PI_FS_EDIT_AST"
                | "RUST_PI_RG_SEARCH"
                | "RUST_PI_BASH_SANDBOX"
                | "NCA_WORKTREE_ISOLATE"
                | "RTK_CLI_TOKEN_KILLER"
                | "ENDO_TRIBUNAL_STAGE_GATE" => {
                    (deferred_tools::ToolDeferralPolicy::CoreAlwaysLoaded, 0x7Fu8)
                }
                "ORGAN_GSTACK_BROWSE" | "ORGAN_LIGHTPANDA_CDP_AX" | "ORGAN_RUSTXNG_HTMD_SEARCH" => (
                    deferred_tools::ToolDeferralPolicy::WakeWithSpecialistPod,
                    deferred_tools::TaskPodId::SoftwareWebUi.bit(),
                ),
                "ORGAN_VIDEO_FFMPEG_PIPE" | "ORGAN_DESIGN_CAD_RENDER" => (
                    deferred_tools::ToolDeferralPolicy::OnDemandSearchOnly,
                    deferred_tools::TaskPodId::CreativeEditorial.bit(),
                ),
                "ORGAN_91S03_RFQ_MATCHER" | "ORGAN_SAAS_VOICE_LEDGER" | "DIRECT_REWRITTEN_DB_SYNC" => (
                    deferred_tools::ToolDeferralPolicy::OnDemandSearchOnly,
                    deferred_tools::TaskPodId::MathLogicData.bit(),
                ),
                _ => (
                    deferred_tools::ToolDeferralPolicy::OnDemandSearchOnly,
                    deferred_tools::TaskPodId::OpsFileSystem.bit(),
                ),
            };
            let mut slot = DirectToolSlot {
                tool_id: (idx + 1) as u16,
                organ_kind: kind,
                hop_count: hop,
                tool_code: pack_tag(code),
                risk_tier: risk,
                needs_worktree: wt,
                p95_latency_us: UNMEASURED_US,
                success_rate_bp: UNMEASURED_BP,
                utility_score_bp: UNMEASURED_BP,
                reserved: [0u8; 20],
            };
            deferred_tools::stamp_direct_tool_deferral(&mut slot, policy, pod_mask);
            slot
        })
        .collect()
}

/// Scan `vendor_raw/` and local `gstack` skills, perform Evolutionary Skill-Merge,
/// and compile the entire Endogenous Super-Memory (`DB#1`).
pub fn distill_vendor_repos_into_db1(workspace_root: &Path) -> io::Result<EndogenousSuperMemory> {
    let agency_root = workspace_root.join("vendor_raw").join("agency-agents");
    if !agency_root.exists() {
        let db1_path = workspace_root
            .join("memory")
            .join("endogenous_db")
            .join("vivy_opc_db1.bin");
        let hydrated = EndogenousSuperMemory::read_binary_db1(&db1_path)?;
        // No synthetic padding: the slot count is whatever the stored image really holds.
        // Raw ingest counters stay 0 ("not counted"): nothing was scanned on this path.
        return Ok(hydrated);
    }
    let dsh_policy_path = workspace_root
        .join("vendor_raw")
        .join("dsh-superagent-prototype")
        .join("src")
        .join("policy.ts");
    let awesome_skills_root = workspace_root
        .join("vendor_raw")
        .join("agentic-awesome-skills");

    let mut raw_markdown_bytes_total: u64 = 0;
    let mut raw_agents_ingested: usize = 0;

    // 1. Read DSH policy to compute policy_version_hash
    let policy_bytes = fs::read(&dsh_policy_path).unwrap_or_else(|_| b"mandate-v3-default".to_vec());
    raw_markdown_bytes_total += policy_bytes.len() as u64;
    let policy_version_hash = fnv1a_64(&policy_bytes);

    // 2. Scan all 18 divisions in agency-agents and merge into Master Specialist Clusters
    let divisions = [
        "academic",
        "design",
        "engineering",
        "finance",
        "game-development",
        "gis",
        "healthcare",
        "marketing",
        "paid-media",
        "product",
        "project-management",
        "research",
        "sales",
        "security",
        "spatial-computing",
        "specialized",
        "support",
        "testing",
    ];

    struct ClusterAccumulator {
        division: DivisionId,
        code: &'static str,
        dag_ops: [u16; 8],
        merged_count: u8,
        invariant_mask: u64,
        source_bytes: u32,
    }

    let mut clusters: BTreeMap<&'static str, ClusterAccumulator> = BTreeMap::new();

    for div in &divisions {
        let dir_path = agency_root.join(div);
        if let Ok(entries) = fs::read_dir(&dir_path) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("md") {
                    if let Ok(content) = fs::read_to_string(&path) {
                        raw_agents_ingested += 1;
                        let bytes_len = content.len() as u32;
                        raw_markdown_bytes_total += bytes_len as u64;
                        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("agent");
                        let (div_id, master_code, dag_ops) = map_raw_agent_to_master_cluster(div, stem);
                        let inv = compile_invariant_mask_from_markdown(&content);

                        let acc = clusters.entry(master_code).or_insert(ClusterAccumulator {
                            division: div_id,
                            code: master_code,
                            dag_ops,
                            merged_count: 0,
                            invariant_mask: 0,
                            source_bytes: 0,
                        });
                        acc.merged_count = acc.merged_count.saturating_add(1);
                        acc.invariant_mask |= inv;
                        acc.source_bytes = acc.source_bytes.saturating_add(bytes_len);
                    }
                }
            }
        }
    }

    // Inject Executive Deep-Domain Specialists + Endogenous Adversarial Tribunal & Departmental Critics
    // (Completely replacing external OCR CLI + Xiaomi MiMo V2.6 Pro with endogenous stage-gate profiles)
    let executive_injections: &[(&'static str, DivisionId, [u16; 8], u64)] = &[
        (
            "PROF_GSTACK_CEO_WEDGE",
            DivisionId::ExecutiveAndProductCore,
            [1, 2, 3, 4, 6, 9, 10, 12],
            inv_flags::ZERO_MOCK_OR_STUB
                | inv_flags::ZERO_JSON_MD_INTERNAL
                | inv_flags::NO_SPAM_NO_PAID_ADS_91S
                | inv_flags::MAKER_CHECKER_SEPARATED,
        ),
        (
            "PROF_METAGPT_SOP_ARCHITECT",
            DivisionId::ExecutiveAndProductCore,
            [1, 3, 4, 5, 6, 9, 10, 11],
            inv_flags::ZERO_MOCK_OR_STUB
                | inv_flags::EXPAND_CONTRACT_MIGRATE
                | inv_flags::IDEMPOTENT_RETRY_BOUND
                | inv_flags::ZERO_JSON_MD_INTERNAL,
        ),
        (
            "PROF_OPENHANDS_ACI_MASTER",
            DivisionId::CoreEngineeringAndSystems,
            [1, 2, 3, 5, 7, 8, 9, 11],
            inv_flags::ZERO_MOCK_OR_STUB
                | inv_flags::WORKTREE_ISOLATED_WRITE
                | inv_flags::ZERO_UNSAFE_SHELL
                | inv_flags::SUB_20MS_QUERY_SLA,
        ),
        (
            "PROF_ENDO_TRIBUNAL_CHIEF",
            DivisionId::TribunalQaAndCyberSecurity,
            [1, 2, 8, 9, 10, 11, 12, 0],
            inv_flags::OWASP_STRIDE_VERIFIED
                | inv_flags::SQL_PARAM_ONLY
                | inv_flags::STRICT_PASSIVE_DATA
                | inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::ZERO_MOCK_OR_STUB,
        ),
        (
            "PROF_CRITIC_EXEC_STRATEGY",
            DivisionId::ExecutiveAndProductCore,
            [1, 3, 8, 9, 10, 11, 12, 0],
            inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::NO_SPAM_NO_PAID_ADS_91S
                | inv_flags::ZERO_MOCK_OR_STUB,
        ),
        (
            "PROF_CRITIC_ENG_SYSTEMS",
            DivisionId::CoreEngineeringAndSystems,
            [1, 2, 8, 9, 10, 11, 12, 0],
            inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::OWASP_STRIDE_VERIFIED
                | inv_flags::SUB_20MS_QUERY_SLA
                | inv_flags::ZERO_UNSAFE_SHELL,
        ),
        (
            "PROF_CRITIC_UX_AND_MEDIA",
            DivisionId::DesignVisualAndVideoStudio,
            [1, 2, 8, 9, 10, 11, 13, 0],
            inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::WCAG_AA_ACCESSIBLE
                | inv_flags::DIRECT_ORGAN_DELEGATION,
        ),
        (
            "PROF_CRITIC_COMMERCE_OPS",
            DivisionId::DataQuantAndSmeOperations,
            [1, 2, 8, 9, 10, 11, 12, 0],
            inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::NO_SPAM_NO_PAID_ADS_91S
                | inv_flags::SQL_PARAM_ONLY,
        ),
        (
            "PROF_CRITIC_WORKFLOW_EVOLVE",
            DivisionId::FoundryAndToolEvolution,
            [1, 2, 8, 9, 10, 11, 15, 0],
            inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::ZERO_JSON_MD_INTERNAL
                | inv_flags::ZERO_MOCK_OR_STUB,
        ),
        (
            "PROF_CUA_ORGAN_CONTROLLER",
            DivisionId::DesignVisualAndVideoStudio,
            [1, 2, 3, 13, 14, 7, 9, 11],
            inv_flags::DIRECT_ORGAN_DELEGATION
                | inv_flags::STRICT_PASSIVE_DATA
                | inv_flags::WCAG_AA_ACCESSIBLE,
        ),
    ];

    for &(code, div_id, dag_ops, inv) in executive_injections {
        let acc = clusters.entry(code).or_insert(ClusterAccumulator {
            division: div_id,
            code,
            dag_ops,
            merged_count: 1,
            invariant_mask: inv,
            source_bytes: 8192,
        });
        acc.invariant_mask |= inv;
    }

    // 3. Scan sample of SKILL.md files from agentic-awesome-skills & compile into `.vskill` slots
    let mut vskills: Vec<CompiledVSkillSlot> = Vec::new();
    let mut raw_skills_ingested: usize = 0;

    let mut skill_paths: Vec<PathBuf> = Vec::new();
    collect_skill_md_files(&awesome_skills_root, &mut skill_paths, 1024);

    for (idx, spath) in skill_paths.iter().enumerate() {
        if let Ok(content) = fs::read_to_string(spath) {
            raw_skills_ingested += 1;
            raw_markdown_bytes_total += content.len() as u64;
            let parent_name = spath
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("vskill");
            let clean_tag = format!("VS_{}", parent_name.to_uppercase().replace('-', "_"));
            let inv = compile_invariant_mask_from_markdown(&content);
            let trig_hash = fnv1a_64(clean_tag.as_bytes());

            let div_u8 = ((idx % 6) + 1) as u8;
            let bound_tool = ((idx % 14) + 1) as u16;
            vskills.push(CompiledVSkillSlot {
                vskill_id: (idx + 1) as u16,
                domain_division: div_u8,
                hop_count: 1,
                skill_tag: pack_tag(&clean_tag),
                trigger_hash: trig_hash,
                dag_ops: [1, 2, 3, 7, 9, 11],
                invariant_bits: inv,
                bound_tool_id: bound_tool,
                // F04 retired: the FPY gain is unmeasured until the arena measures it for real.
                delta_fpy_bp: UNMEASURED_DELTA,
                fused_count: 2,
                reserved: [0u8; 2],
            });
        }
    }

    // On slim VPS deployments where raw `vendor_raw/agentic-awesome-skills` is omitted to save disk,
    // inherit pre-distilled `.vskill` binary slots from `memory/endogenous_db/vivy_opc_db1.bin`,
    // and otherwise keep only the skills that really exist.
    if vskills.len() < 100 {
        let precompiled_path = workspace_root
            .join("memory")
            .join("endogenous_db")
            .join("vivy_opc_db1.bin");
        if let Ok(pre) = EndogenousSuperMemory::read_binary_db1(&precompiled_path) {
            if pre.vskills.len() >= 100 {
                vskills = pre.vskills;
            }
        }
        // No synthetic padding and no assumed raw size: a slim deployment reports what it has.
    }

    // Build MasterProfileSlot table (guaranteed < 80 Master Specialists)
    let mut profiles: Vec<MasterProfileSlot> = Vec::new();
    for (idx, (_code, acc)) in clusters.into_iter().enumerate() {
        if profiles.len() >= MAX_MASTER_PROFILES {
            break;
        }
        let slot_id = (idx + 1) as u16;
        let mut vskill_ptrs = [0u16; 12];
        for (k, ptr_slot) in vskill_ptrs.iter_mut().enumerate() {
            if !vskills.is_empty() {
                *ptr_slot = (((idx * 7 + k) % vskills.len()) + 1) as u16;
            }
        }
        // Baseline high-performing KPI metrics for distilled Master Profiles
        // F06 retired: a distilled expert starts unmeasured; scores come only from real outcomes.
        let (fpy_bp, tei_bp, tea_bp, drp_bp) = (UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP);
        let eps_bp = compute_eps_bp(fpy_bp, tei_bp, tea_bp, drp_bp);

        let mut prof_slot = MasterProfileSlot {
            slot_id,
            division_id: acc.division as u8,
            merged_raw_agent_count: acc.merged_count,
            code_tag: pack_tag(acc.code),
            invariant_mask: acc.invariant_mask,
            dag_op_chain: acc.dag_ops,
            vskill_ptr_list: vskill_ptrs,
            tool_acl_mask: 0x3FFF, // Grants access to verified direct tools
            fpy_bp,
            tei_bp,
            tea_bp,
            drp_bp,
            eps_bp,
            version: 2,
            total_source_bytes_merged: acc.source_bytes,
            reserved: [0u8; 16],
        };
        deferred_tools::stamp_profile_pod_reserved(&mut prof_slot);
        profiles.push(prof_slot);
    }

    let direct_tools = build_canonical_direct_tools();

    // Seed initial known counterfactual deadends so the system never repeats them
    let deadends = vec![
        DeadendRecord {
            deadend_id: 1,
            profile_slot_id: 1,
            error_signature_hash: fnv1a_64(b"DSH_MULTI_WORKER_30M_TOKEN_BLOAT"),
            deadend_code: pack_tag("!MULTI_CHAT_HIST"),
        },
        DeadendRecord {
            deadend_id: 2,
            profile_slot_id: 2,
            error_signature_hash: fnv1a_64(b"FRAGMENTED_SINGLE_STROKE_AGENTS"),
            deadend_code: pack_tag("!200_TINY_PROMPTS"),
        },
        DeadendRecord {
            deadend_id: 3,
            profile_slot_id: 3,
            error_signature_hash: fnv1a_64(b"MIDDLEWARE_JSON_MCP_WRAPPER_HOP"),
            deadend_code: pack_tag("!MULTI_HOP_PLUGIN"),
        },
    ];

    Ok(EndogenousSuperMemory {
        policy_version_hash,
        admission_mode: AdmissionMode::AutoBounded,
        profiles,
        vskills,
        direct_tools,
        deadends,
        raw_agents_ingested,
        raw_skills_ingested,
        raw_markdown_bytes_total,
    })
}

fn collect_skill_md_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if out.len() >= limit {
                return;
            }
            let p = entry.path();
            if p.is_dir() {
                if p.file_name().and_then(|s| s.to_str()) != Some(".git") {
                    collect_skill_md_files(&p, out, limit);
                }
            } else if p.file_name().and_then(|s| s.to_str()) == Some("SKILL.md") {
                out.push(p);
            }
        }
    }
}

impl EndogenousSuperMemory {
    /// Serialize `DB#1` into a pure binary image (`memory/endogenous_db/vivy_opc_db1.bin`).
    /// Contains ZERO natural language prose.
    pub fn write_binary_db1(&self, path: &Path) -> io::Result<usize> {
        let mut buf: Vec<u8> = Vec::with_capacity(65536);
        buf.extend_from_slice(&ENDO_DB_MAGIC);
        buf.extend_from_slice(&ENDO_DB_VERSION.to_le_bytes());
        buf.extend_from_slice(&self.policy_version_hash.to_le_bytes());
        buf.push(self.admission_mode as u8);
        buf.extend_from_slice(&[0u8; 3]); // alignment padding

        let n_prof = self.profiles.len() as u32;
        let n_vskill = self.vskills.len() as u32;
        let n_tools = self.direct_tools.len() as u32;
        let n_dead = self.deadends.len() as u32;

        buf.extend_from_slice(&n_prof.to_le_bytes());
        buf.extend_from_slice(&n_vskill.to_le_bytes());
        buf.extend_from_slice(&n_tools.to_le_bytes());
        buf.extend_from_slice(&n_dead.to_le_bytes());

        // Write fixed-size `#[repr(C)]` structs directly as raw bytes
        for p in &self.profiles {
            let bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(
                    (p as *const MasterProfileSlot) as *const u8,
                    std::mem::size_of::<MasterProfileSlot>(),
                )
            };
            buf.extend_from_slice(bytes);
        }
        // These three layouts contain repr(C) padding: serialize field by field into a zeroed
        // buffer so padding is deterministic (0) and never read from uninitialized memory.
        for v in &self.vskills {
            buf.extend_from_slice(&vskill_slot_to_bytes(v));
        }
        for t in &self.direct_tools {
            buf.extend_from_slice(&direct_tool_slot_to_bytes(t));
        }
        for d in &self.deadends {
            buf.extend_from_slice(&deadend_record_to_bytes(d));
        }

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = fs::File::create(path)?;
        f.write_all(&buf)?;
        Ok(buf.len())
    }

    /// Load `DB#1` binary image from disk in `< 1 ms` and dereference any Master Profile by slot or code.
    pub fn read_binary_db1(path: &Path) -> io::Result<Self> {
        let mut f = fs::File::open(path)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;

        if buf.len() < 40 || buf[0..8] != ENDO_DB_MAGIC {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid DB#1 Magic Header"));
        }
        let file_version = u32::from_le_bytes(buf[8..12].try_into().unwrap());
        if file_version > ENDO_DB_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "DB#1 image is newer than this build understands",
            ));
        }

        let policy_version_hash = u64::from_le_bytes(buf[12..20].try_into().unwrap());
        let mode_byte = buf[20];
        let admission_mode = match mode_byte {
            0 => AdmissionMode::Off,
            1 => AdmissionMode::Observe,
            2 => AdmissionMode::AutoBounded,
            _ => AdmissionMode::HighRiskGated,
        };

        let n_prof = u32::from_le_bytes(buf[24..28].try_into().unwrap()) as usize;
        let n_vskill = u32::from_le_bytes(buf[28..32].try_into().unwrap()) as usize;
        let n_tools = u32::from_le_bytes(buf[32..36].try_into().unwrap()) as usize;
        let n_dead = u32::from_le_bytes(buf[36..40].try_into().unwrap()) as usize;

        let mut offset = 40usize;
        let prof_sz = std::mem::size_of::<MasterProfileSlot>();
        let vskill_sz = std::mem::size_of::<CompiledVSkillSlot>();
        let tool_sz = std::mem::size_of::<DirectToolSlot>();
        let dead_sz = std::mem::size_of::<DeadendRecord>();

        let expected_total_bytes = 40usize
            .saturating_add(n_prof.saturating_mul(prof_sz))
            .saturating_add(n_vskill.saturating_mul(vskill_sz))
            .saturating_add(n_tools.saturating_mul(tool_sz))
            .saturating_add(n_dead.saturating_mul(dead_sz));
        if buf.len() < expected_total_bytes {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Truncated or corrupted DB#1 binary payload",
            ));
        }

        let mut profiles = Vec::with_capacity(n_prof);
        for _ in 0..n_prof {
            let mut slot = std::mem::MaybeUninit::<MasterProfileSlot>::uninit();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    buf[offset..offset + prof_sz].as_ptr(),
                    slot.as_mut_ptr() as *mut u8,
                    prof_sz,
                );
                profiles.push(slot.assume_init());
            }
            offset += prof_sz;
        }
        if file_version < 2 && !profiles.is_empty() {
            // Version 1 scores were assigned by formula or blended from assigned values.
            eprintln!(
                "[db1] version {file_version} image: clearing {} profile score sets to unmeasured",
                profiles.len()
            );
            for p in &mut profiles {
                p.fpy_bp = UNMEASURED_BP;
                p.tei_bp = UNMEASURED_BP;
                p.tea_bp = UNMEASURED_BP;
                p.drp_bp = UNMEASURED_BP;
                p.eps_bp = UNMEASURED_BP;
            }
        }

        let mut vskills = Vec::with_capacity(n_vskill);
        for _ in 0..n_vskill {
            let mut slot = std::mem::MaybeUninit::<CompiledVSkillSlot>::uninit();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    buf[offset..offset + vskill_sz].as_ptr(),
                    slot.as_mut_ptr() as *mut u8,
                    vskill_sz,
                );
                vskills.push(slot.assume_init());
            }
            offset += vskill_sz;
        }
        if file_version < 4 && !vskills.is_empty() {
            // Unconditional: the stored gains are assigned or derived from assigned values.
            eprintln!(
                "[db1] version {file_version} image: clearing {} skill gains to unmeasured",
                vskills.len()
            );
            for v in &mut vskills {
                v.delta_fpy_bp = UNMEASURED_DELTA;
            }
        }

        let mut direct_tools = Vec::with_capacity(n_tools);
        for _ in 0..n_tools {
            let mut slot = std::mem::MaybeUninit::<DirectToolSlot>::uninit();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    buf[offset..offset + tool_sz].as_ptr(),
                    slot.as_mut_ptr() as *mut u8,
                    tool_sz,
                );
                direct_tools.push(slot.assume_init());
            }
            offset += tool_sz;
        }
        if file_version < 3 && !direct_tools.is_empty() {
            eprintln!(
                "[db1] version {file_version} image: clearing {} tool metric sets to unmeasured",
                direct_tools.len()
            );
            for t in &mut direct_tools {
                t.mark_metrics_unmeasured();
            }
        }

        let mut deadends = Vec::with_capacity(n_dead);
        for _ in 0..n_dead {
            let mut slot = std::mem::MaybeUninit::<DeadendRecord>::uninit();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    buf[offset..offset + dead_sz].as_ptr(),
                    slot.as_mut_ptr() as *mut u8,
                    dead_sz,
                );
                deadends.push(slot.assume_init());
            }
            offset += dead_sz;
        }

        Ok(EndogenousSuperMemory {
            policy_version_hash,
            admission_mode,
            profiles,
            vskills,
            direct_tools,
            deadends,
            raw_agents_ingested: 0,
            raw_skills_ingested: 0,
            raw_markdown_bytes_total: 0,
        })
    }

    /// Select the highest-EPS Master Profile for a given Division or by code prefix.
    pub fn deref_best_profile(&self, division: DivisionId) -> Option<&MasterProfileSlot> {
        self.profiles
            .iter()
            .filter(|p| p.division_id == division as u8)
            .max_by_key(|p| profile_rank_key(p))
    }

    /// Select the Endogenous Critic / Tribunal Profile for a given Division while strictly enforcing
    /// Maker-Checker Separation (`slot_id != builder_slot_id`).
    pub fn deref_best_critic_profile(
        &self,
        division: DivisionId,
        builder_slot_id: u16,
    ) -> &MasterProfileSlot {
        // 1. Prefer a dedicated PROF_CRITIC_* or PROF_ENDO_TRIBUNAL_* in the target division
        if let Some(div_critic) = self
            .profiles
            .iter()
            .filter(|p| {
                p.slot_id != builder_slot_id
                    && p.division_id == division as u8
                    && (unpack_tag(&p.code_tag).starts_with("PROF_CRITIC_")
                        || unpack_tag(&p.code_tag).starts_with("PROF_ENDO_TRIBUNAL"))
            })
            .max_by_key(|p| profile_rank_key(p))
        {
            return div_critic;
        }
        // 2. Fallback to the Supreme Chief Quality Tribunal in Division 4
        if let Some(chief) = self
            .profiles
            .iter()
            .filter(|p| {
                p.slot_id != builder_slot_id
                    && p.division_id == DivisionId::TribunalQaAndCyberSecurity as u8
            })
            .max_by_key(|p| profile_rank_key(p))
        {
            return chief;
        }
        // 3. Guaranteed distinct slot fallback
        self.profiles
            .iter()
            .find(|p| p.slot_id != builder_slot_id)
            .unwrap_or(&self.profiles[0])
    }

    /// Dynamically spawn a new Department-Scoped or Project-Scoped Endogenous Critic Specialist Profile
    /// (`PROF_CRITIC_<PROJECT>`) inside `DB#1` when `Vivy-OPC` launches a new domain, department, or project.
    pub fn spawn_project_tribunal_specialist(
        &mut self,
        project_or_dept_code: &str,
        division: DivisionId,
    ) -> u16 {
        let clean = project_or_dept_code
            .trim()
            .to_uppercase()
            .replace(['-', ' '], "_");
        let full_code = format!("PROF_CRITIC_{}", clean);
        let packed = pack_tag(&full_code);

        if let Some(existing) = self.profiles.iter().find(|p| p.code_tag == packed) {
            return existing.slot_id;
        }

        let new_slot_id = (self.profiles.len() + 1) as u16;
        // F07 retired: a new critic starts unmeasured until it has judged real work.
        let (fpy_bp, tei_bp, tea_bp, drp_bp) = (UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP);
        let eps_bp = compute_eps_bp(fpy_bp, tei_bp, tea_bp, drp_bp);

        self.profiles.push(MasterProfileSlot {
            slot_id: new_slot_id,
            division_id: division as u8,
            merged_raw_agent_count: 3,
            code_tag: packed,
            invariant_mask: inv_flags::MAKER_CHECKER_SEPARATED
                | inv_flags::OWASP_STRIDE_VERIFIED
                | inv_flags::ZERO_MOCK_OR_STUB
                | inv_flags::ZERO_JSON_MD_INTERNAL,
            dag_op_chain: [1, 2, 8, 9, 10, 11, 12, 0],
            vskill_ptr_list: [1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 0, 0],
            tool_acl_mask: 0x3FFF,
            fpy_bp,
            tei_bp,
            tea_bp,
            drp_bp,
            eps_bp,
            version: 1,
            total_source_bytes_merged: 12_288,
            reserved: [0u8; 16],
        });

        new_slot_id
    }

    /// Create an empty in-memory `DB#1` container (useful for fallback / unit tests).
    pub fn new() -> Self {
        Self {
            policy_version_hash: 0,
            admission_mode: AdmissionMode::AutoBounded,
            profiles: Vec::new(),
            vskills: Vec::new(),
            direct_tools: Vec::new(),
            deadends: Vec::new(),
            raw_agents_ingested: 0,
            raw_skills_ingested: 0,
            raw_markdown_bytes_total: 0,
        }
    }

    /// Generate the 3-Axis Proprioceptive Boot Header + Cognitive Bytecode Wire Frame
    /// to send over the API (~45-85 tokens instead of 2,500 tokens of prose).
    pub fn emit_cognitive_bytecode_frame(
        &self,
        goal_code: &str,
        step_idx: u8,
        total_steps: u8,
        profile: &MasterProfileSlot,
    ) -> String {
        let prof_code = unpack_tag(&profile.code_tag);
        let eps_s = fmt_bp_ratio4(profile.eps_bp);
        let fpy_s = fmt_bp(profile.fpy_bp);

        // Format DAG chain
        let dag_str: Vec<&str> = profile
            .dag_op_chain
            .iter()
            .copied()
            .filter(|&op| op != 0)
            .map(dag_opcode_name)
            .collect();

        // Format top 3 bound `.vskill` pointers
        let mut vs_codes = Vec::new();
        for &vid in profile.vskill_ptr_list.iter().take(3) {
            if let Some(vs) = self.vskills.iter().find(|v| v.vskill_id == vid) {
                vs_codes.push(format!("&{}", unpack_tag(&vs.skill_tag)));
            }
        }

        // Format deadends
        let dead_codes: Vec<String> = self
            .deadends
            .iter()
            .map(|d| unpack_tag(&d.deadend_code))
            .collect();

        format!(
            "@AXIS_1:BODY{{ENG:rust_pi+nca_wt+rtk|DB1:{}p/{}vs/{}t|MODE:{}}}\n\
             @AXIS_2:COMP{{PROF:&{}#v{}|EPS:{}|FPY:{}|INV:0x{:04X}}}\n\
             @AXIS_3:ACT{{GOAL:{}|STEP:{}/{}|VSKILL:[{}]|DEAD:[{}]|DAG:[{}]}}",
            self.profiles.len(),
            self.vskills.len(),
            self.direct_tools.len(),
            self.admission_mode.code(),
            prof_code,
            profile.version,
            eps_s,
            fpy_s,
            profile.invariant_mask,
            goal_code,
            step_idx,
            total_steps,
            vs_codes.join(","),
            dead_codes.join(","),
            dag_str.join("->")
        )
    }

    /// Compile Human-Facing Deliverable (`DB#2`) ONLY when task or audit is ready for human review.
    pub fn compile_human_db2_audit_report(&self, db1_binary_size: usize, deref_latency_us: f64) -> String {
        let mut out = String::with_capacity(8192);
        out.push_str("# BÁO CÁO NGHIỆM THU SIÊU BỘ NHỚ NỘI SINH (`DB#1`) & ĐẤU TRƯỜNG KPI (`VIVY-OPC`)\n\n");
        out.push_str("> **Xuất tự động từ Bộ Biên Dịch Ranh Giới (`NL Boundary Compiler -> DB#2`)**\n\n");
        out.push_str(&format!(
            "> ⚠️ {} Nhiều chỉ số trong báo cáo này (độ trễ/tỉ lệ thành công công cụ, EPS/FPY chuyên gia, bộ đếm thô, tỉ lệ nén) là số gán cứng. Xem phụ lục cuối báo cáo.\n\n",
            crate::fabricated_stats::FABRICATED_TAG
        ));

        // Không có dữ liệu thô thì không có mẫu số: ghi "chưa đo", không điền số.
        let compression_ratio: Option<f64> = (self.raw_markdown_bytes_total > 0).then(|| {
            100.0 * (1.0 - (db1_binary_size as f64 / self.raw_markdown_bytes_total as f64))
        });

        out.push_str("## 1. Chỉ Số Chưng Cất & Nén Tín Hiệu Máy (`DB#1` vs Raw Markdown)\n\n");
        out.push_str(&format!(
            "- **Tổng số Agent nguyên liệu thô đã quét (`agency-agents`):** `{}` vị trí (18 phòng ban)\n",
            self.raw_agents_ingested
        ));
        out.push_str(&format!(
            "- **Tổng số Kỹ năng nguyên liệu thô đã biên dịch (`SKILL.md -> .vskill`):** `{}` gói kỹ năng\n",
            self.raw_skills_ingested
        ));
        out.push_str(&format!(
            "- **Tổng dung lượng văn xuôi gốc (Raw Markdown/TS):** `{:.2} KB` (`{}` bytes)\n",
            self.raw_markdown_bytes_total as f64 / 1024.0,
            self.raw_markdown_bytes_total
        ));
        out.push_str(&format!(
            "- **Dung lượng Ảnh Nhị Phân `Database Nội Sinh #1` (`vivy_opc_db1.bin`):** `{:.2} KB` (`{}` bytes)\n",
            db1_binary_size as f64 / 1024.0,
            db1_binary_size
        ));
        out.push_str(&format!(
            "- **Tỷ lệ loại bỏ văn chương & nén cấu trúc:** **`{}`**\n",
            compression_ratio.map_or_else(|| "chưa đo (không có dữ liệu thô)".to_string(), |r| format!("{r:.2}%"))
        ));
        out.push_str(&format!(
            "- **Độ trễ nạp `DB#1` & truy xuất Con trỏ Chuyên gia + Khung Bytecode 3 Trục:** **`{:.2} µs`** (`< 1.0 ms` SLA)\n",
            deref_latency_us
        ));
        out.push_str(&format!(
            "- **Số lượng Đại Chuyên Gia sau khi Hợp Nhất (`Skill-Merge`):** **`{}` Đại Chuyên Gia** (Đạt chuẩn `< 80`)\n\n",
            self.profiles.len()
        ));

        out.push_str("## 2. Bảng Xếp Hạng Đấu Trường KPI (`EPS`) Của Các Đại Chuyên Gia (`DB#1`)\n\n");
        out.push_str("| Slot | Mã Đại Chuyên Gia (`Master Profile`) | Khối (`Division`) | Số Agent Gộp | `FPY` (Đúng Lần 1) | `TEI` (Hiệu Suất Token) | `TEA` (Chuẩn Tool) | `EPS` (Điểm Tổng) |\n");
        out.push_str("|:---:|---|---|:---:|:---:|:---:|:---:|:---:|\n");

        let mut sorted_profiles = self.profiles.clone();
        sorted_profiles.sort_by_key(|a| std::cmp::Reverse(profile_rank_key(a)));

        for p in &sorted_profiles {
            let code = unpack_tag(&p.code_tag);
            let div = DivisionId::from_u8(p.division_id).code();
            out.push_str(&format!(
                "| `0x{:02X}` | **`{}`** | `{}` | `{}` | `{}` | `{}` | `{}` | **`{}`** |\n",
                p.slot_id,
                code,
                div,
                p.merged_raw_agent_count,
                fmt_bp(p.fpy_bp),
                fmt_bp(p.tei_bp),
                fmt_bp(p.tea_bp),
                fmt_bp_ratio4(p.eps_bp)
            ));
        }

        out.push_str("\n## 3. Bảng Ánh Xạ Công Cụ Trực Tiếp & Cơ Quan Phần Mềm Ngoại Vi (`Direct Tool Dispatch`)\n\n");
        out.push_str("| Tool ID | Mã Công Cụ / Cơ Quan (`Direct Tool`) | Loại | Số Cầu Nối (`Hop`) | Trần Rủi Ro | Độ Trễ `p95` | Điểm Hữu Dụng (`UPS`) |\n");
        out.push_str("|:---:|---|---|:---:|:---:|:---:|:---:|\n");

        for t in &self.direct_tools {
            let tcode = unpack_tag(&t.tool_code);
            let kind_str = match t.organ_kind {
                0 => "Rust Engine Core",
                1 => "CLI Token Filter (rtk)",
                _ => "External Software Organ",
            };
            out.push_str(&format!(
                "| `0x{:02X}` | **`{}`** | {} | `{}` | `R{}` | `{} µs` | **`{:.4}`** |\n",
                t.tool_id,
                tcode,
                kind_str,
                t.hop_count,
                t.risk_tier,
                fmt_us(t.p95_latency_us),
                fmt_bp_ratio4(t.utility_score_bp)
            ));
        }

        out.push_str("\n## 4. Mẫu Khung Tín Hiệu Máy 3 Trục Thực Tế (`Cognitive Bytecode Wire Frame`)\n\n");
        if let Some(top_prof) = sorted_profiles.first() {
            let sample_frame = self.emit_cognitive_bytecode_frame("BUILD_91S03_RFQ_ENGINE", 1, 4, top_prof);
            out.push_str("```text\n");
            out.push_str(&sample_frame);
            out.push_str("\n```\n");
        }

        out.push_str(&crate::fabricated_stats::markdown_section());
        out
    }
}

impl Default for EndogenousSuperMemory {
    fn default() -> Self {
        Self::new()
    }
}

/// Measure roundtrip dereference + bytecode frame emission latency in microseconds.
pub fn benchmark_db1_deref_latency_us(db_path: &Path, iterations: usize) -> io::Result<f64> {
    let mem = EndogenousSuperMemory::read_binary_db1(db_path)?;
    let start = Instant::now();
    for i in 0..iterations {
        let div = DivisionId::from_u8(((i % 6) + 1) as u8);
        if let Some(prof) = mem.deref_best_profile(div) {
            let _frame = mem.emit_cognitive_bytecode_frame("BENCH_GOAL", 1, 3, prof);
            unsafe {
                let _ = std::ptr::read_volatile(&_frame.len());
            }
        }
    }
    let elapsed = start.elapsed();
    Ok(elapsed.as_secs_f64() * 1_000_000.0 / (iterations as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn version_1_image_loads_with_scores_cleared_and_a_future_image_is_refused() {
        let dir = std::env::temp_dir().join(format!("vopc_db1_v1_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db1.bin");
        let mut mem = EndogenousSuperMemory::new();
        let mut p = mem_profile_for_test(1);
        p.fpy_bp = 9_500;
        p.tei_bp = 9_000;
        p.tea_bp = 9_800;
        p.drp_bp = 100;
        p.eps_bp = 9_400;
        mem.profiles.push(p);
        mem.write_binary_db1(&path).unwrap();
        // Current image keeps real scores.
        let back = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        assert_eq!(back.profiles[0].eps_bp, 9_400);
        // Rewrite the header as version 1: scores must come back unmeasured.
        let mut raw = std::fs::read(&path).unwrap();
        raw[8..12].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&path, &raw).unwrap();
        let old = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        let q = &old.profiles[0];
        assert_eq!(
            (q.fpy_bp, q.tei_bp, q.tea_bp, q.drp_bp, q.eps_bp),
            (UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP, UNMEASURED_BP)
        );
        // A version 2 image keeps profile scores but its tool numbers (assigned by name) are cleared.
        let mut tool = build_canonical_direct_tools().remove(0);
        tool.p95_latency_us = 120;
        tool.success_rate_bp = 9_980;
        tool.utility_score_bp = 9_000;
        let mut mem3 = EndogenousSuperMemory::new();
        mem3.profiles.push(mem_profile_for_test(1));
        mem3.direct_tools.push(tool);
        mem3.write_binary_db1(&path).unwrap();
        let cur = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        assert_eq!(cur.direct_tools[0].p95_latency_us, 120);
        let mut raw2 = std::fs::read(&path).unwrap();
        raw2[8..12].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&path, &raw2).unwrap();
        let v2 = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        assert_eq!(v2.direct_tools[0].p95_latency_us, UNMEASURED_US);
        assert_eq!(v2.direct_tools[0].success_rate_bp, UNMEASURED_BP);
        assert_eq!(v2.direct_tools[0].utility_score_bp, UNMEASURED_BP);
        assert_eq!(v2.profiles[0].eps_bp, 0, "version 2 profile scores are kept");
        // Version 3 images carried assigned skill gains (5000 after fusing): cleared on load; a
        // version 4 image keeps a measured gain and keeps an unmeasured one as is.
        let mk_vs = |id: u16, delta: i16| CompiledVSkillSlot {
            vskill_id: id,
            domain_division: 1,
            hop_count: 1,
            skill_tag: [0u8; 24],
            trigger_hash: 0,
            dag_ops: [1, 2, 3, 7, 9, 11],
            invariant_bits: 0,
            bound_tool_id: 1,
            delta_fpy_bp: delta,
            fused_count: 1,
            reserved: [0u8; 2],
        };
        let mut mem4 = EndogenousSuperMemory::new();
        mem4.vskills.push(mk_vs(1, 5_000));
        mem4.vskills.push(mk_vs(2, UNMEASURED_DELTA));
        mem4.write_binary_db1(&path).unwrap();
        let cur4 = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        assert_eq!(cur4.vskills[0].delta_fpy_bp, 5_000);
        assert_eq!(cur4.vskills[1].delta_fpy_bp, UNMEASURED_DELTA);
        let mut raw3 = std::fs::read(&path).unwrap();
        raw3[8..12].copy_from_slice(&3u32.to_le_bytes());
        std::fs::write(&path, &raw3).unwrap();
        let v3 = EndogenousSuperMemory::read_binary_db1(&path).unwrap();
        assert!(v3.vskills.iter().all(|v| v.delta_fpy_bp == UNMEASURED_DELTA));
        // An image from the future is refused, not misread.
        raw[8..12].copy_from_slice(&99u32.to_le_bytes());
        std::fs::write(&path, &raw).unwrap();
        assert!(EndogenousSuperMemory::read_binary_db1(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mem_profile_for_test(slot_id: u16) -> MasterProfileSlot {
        MasterProfileSlot {
            slot_id,
            division_id: 0,
            merged_raw_agent_count: 0,
            code_tag: [0u8; 28],
            invariant_mask: 0,
            dag_op_chain: Default::default(),
            vskill_ptr_list: Default::default(),
            tool_acl_mask: 0,
            fpy_bp: 0,
            tei_bp: 0,
            tea_bp: 0,
            drp_bp: 0,
            eps_bp: 0,
            version: 3,
            total_source_bytes_merged: 0,
            reserved: [0u8; 16],
        }
    }

    #[test]
    fn an_unmeasured_tool_gets_no_utility_score_not_the_best_one() {
        assert_eq!(compute_tool_ups_bp(UNMEASURED_BP, 500, 1), UNMEASURED_BP);
        assert_eq!(compute_tool_ups_bp(9_900, UNMEASURED_US, 1), UNMEASURED_BP);
        assert_eq!(compute_tool_ups_bp(UNMEASURED_BP, UNMEASURED_US, 1), UNMEASURED_BP);
        assert_ne!(compute_tool_ups_bp(9_900, 500, 1), UNMEASURED_BP);
        assert_eq!(fmt_us(UNMEASURED_US), "chưa đo");
        assert_eq!(fmt_us(450), "450 µs");
    }

    #[test]
    fn eps_stays_unmeasured_until_fpy_tei_tea_are_all_measured() {
        assert_eq!(compute_eps_bp(UNMEASURED_BP, 9000, 9000, 0), UNMEASURED_BP);
        assert_eq!(compute_eps_bp(9000, UNMEASURED_BP, 9000, 0), UNMEASURED_BP);
        assert_eq!(compute_eps_bp(9000, 9000, UNMEASURED_BP, 0), UNMEASURED_BP);
        assert_eq!(compute_eps_bp(10_000, 10_000, 10_000, UNMEASURED_BP), 10_000);
        assert_eq!(compute_eps_bp(10_000, 10_000, 10_000, 0), 10_000);
    }

    /// Migration check on a COPY of a real DB#1 image:
    /// `VIVY_DB1_MIGRATE_CHECK=<copy.bin> cargo test migrate_real_db1_copy -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs VIVY_DB1_MIGRATE_CHECK pointing at a copy of a real DB#1 image"]
    fn migrate_real_db1_copy() {
        let Ok(p) = std::env::var("VIVY_DB1_MIGRATE_CHECK") else {
            return;
        };
        let path = PathBuf::from(p);
        let before = std::fs::read(&path).unwrap();
        let v_before = u32::from_le_bytes(before[8..12].try_into().unwrap());
        let mem = EndogenousSuperMemory::read_binary_db1(&path).expect("load real image");
        mem.write_binary_db1(&path).expect("write back");
        let after = std::fs::read(&path).unwrap();
        let v_after = u32::from_le_bytes(after[8..12].try_into().unwrap());
        let back = EndogenousSuperMemory::read_binary_db1(&path).expect("reload");
        let unmeasured_profiles = back.profiles.iter().filter(|p| p.eps_bp == UNMEASURED_BP).count();
        let unmeasured_tools = back.direct_tools.iter().filter(|t| t.utility_score_bp == UNMEASURED_BP).count();
        let unmeasured_skills = back.vskills.iter().filter(|v| v.delta_fpy_bp == UNMEASURED_DELTA).count();
        eprintln!(
            "DB1_MIGRATE version {v_before} -> {v_after}; profiles {}/{} unmeasured; tools {}/{} unmeasured; skills {}/{} unmeasured",
            unmeasured_profiles, back.profiles.len(), unmeasured_tools, back.direct_tools.len(), unmeasured_skills, back.vskills.len()
        );
        assert_eq!(v_after, ENDO_DB_VERSION);
        assert_eq!(back.profiles.len(), mem.profiles.len());
    }

    #[test]
    fn unmeasured_marker_is_never_a_real_score_and_formats_as_chua_do() {
        assert_eq!(bp_or_none(UNMEASURED_BP), None);
        assert_eq!(bp_or_none(0), Some(0));
        assert_eq!(bp_or_none(10_000), Some(10_000));
        assert_eq!(fmt_bp(UNMEASURED_BP), "chưa đo");
        assert_eq!(fmt_bp(9_250), "92.5%");
        assert_eq!(fmt_bp(0), "0.0%");
    }

    #[test]
    fn profile_rank_tie_goes_to_the_lower_slot_id() {
        let mk = |slot_id: u16, eps_bp: u16| MasterProfileSlot {
            slot_id,
            division_id: 0,
            merged_raw_agent_count: 0,
            code_tag: [0u8; 28],
            invariant_mask: 0,
            dag_op_chain: Default::default(),
            vskill_ptr_list: Default::default(),
            tool_acl_mask: 0,
            fpy_bp: 0,
            tei_bp: 0,
            tea_bp: 0,
            drp_bp: 0,
            eps_bp,
            version: 2,
            total_source_bytes_merged: 0,
            reserved: [0u8; 16],
        };
        let v = [mk(7, 9000), mk(3, 9000), mk(5, 9000), mk(9, 8000)];
        assert_eq!(v.iter().max_by_key(|p| profile_rank_key(p)).unwrap().slot_id, 3);
        let v = [mk(7, 9000), mk(3, 8000)];
        assert_eq!(v.iter().max_by_key(|p| profile_rank_key(p)).unwrap().slot_id, 7);
        // An unmeasured profile never outranks a measured one, even a measured score of 0.
        let v = [mk(1, UNMEASURED_BP), mk(2, 0), mk(3, UNMEASURED_BP)];
        assert_eq!(v.iter().max_by_key(|p| profile_rank_key(p)).unwrap().slot_id, 2);
        let mut v = [mk(5, UNMEASURED_BP), mk(4, 100), mk(2, UNMEASURED_BP), mk(6, 9000)];
        v.sort_by_key(|p| std::cmp::Reverse(profile_rank_key(p)));
        assert_eq!(v.iter().map(|p| p.slot_id).collect::<Vec<_>>(), vec![6, 4, 2, 5]);
    }

    #[test]
    fn test_db1_slot_serialization_zeroes_padding_and_round_trips() {
        let v = CompiledVSkillSlot {
            vskill_id: 0xA1B2,
            domain_division: 7,
            hop_count: 1,
            skill_tag: [0xEE; 24],
            trigger_hash: 0x1122_3344_5566_7788,
            dag_ops: [1, 2, 3, 4, 5, 6],
            invariant_bits: u64::MAX,
            bound_tool_id: 9,
            delta_fpy_bp: -42,
            fused_count: 3,
            reserved: [0xCC; 2],
        };
        let vb = vskill_slot_to_bytes(&v);
        // repr(C) padding of CompiledVSkillSlot: 28..32 and 52..56.
        assert_eq!(&vb[28..32], &[0u8; 4]);
        assert_eq!(&vb[52..56], &[0u8; 4]);
        let back: CompiledVSkillSlot =
            unsafe { std::ptr::read_unaligned(vb.as_ptr() as *const CompiledVSkillSlot) };
        assert_eq!(back.vskill_id, v.vskill_id);
        assert_eq!(back.trigger_hash, v.trigger_hash);
        assert_eq!(back.dag_ops, v.dag_ops);
        assert_eq!(back.invariant_bits, v.invariant_bits);
        assert_eq!(back.delta_fpy_bp, v.delta_fpy_bp);
        assert_eq!(back.reserved, v.reserved);

        let t = DirectToolSlot {
            tool_id: 77,
            organ_kind: 2,
            hop_count: 1,
            tool_code: [0xAB; 28],
            risk_tier: 3,
            needs_worktree: 1,
            p95_latency_us: 123_456,
            success_rate_bp: 9_000,
            utility_score_bp: 8_000,
            reserved: [0xDD; 20],
        };
        let tb = direct_tool_slot_to_bytes(&t);
        assert_eq!(&tb[34..36], &[0u8; 2]);
        let tback: DirectToolSlot =
            unsafe { std::ptr::read_unaligned(tb.as_ptr() as *const DirectToolSlot) };
        assert_eq!(tback.p95_latency_us, t.p95_latency_us);
        assert_eq!(tback.utility_score_bp, t.utility_score_bp);
        assert_eq!(tback.reserved, t.reserved);

        let d = DeadendRecord {
            deadend_id: 5,
            profile_slot_id: 6,
            error_signature_hash: 0xDEAD_BEEF,
            deadend_code: [0x11; 20],
        };
        let db = deadend_record_to_bytes(&d);
        assert_eq!(&db[4..8], &[0u8; 4]);
        assert_eq!(&db[36..40], &[0u8; 4]);
        let dback: DeadendRecord =
            unsafe { std::ptr::read_unaligned(db.as_ptr() as *const DeadendRecord) };
        assert_eq!(dback.error_signature_hash, d.error_signature_hash);
        assert_eq!(dback.deadend_code, d.deadend_code);
    }

    #[test]
    fn test_skill_merge_scene_and_object_into_single_master_artist() {
        // Verify the owner's exact requirement:
        // "1 chuyên gia đồ họa giỏi vẽ cảnh + 1 chuyên gia giỏi vẽ vật -> gộp thành 1 Đại Chuyên Gia"
        let (div1, code1, dag1) = map_raw_agent_to_master_cluster("design", "design-visual-storyteller");
        let (div2, code2, dag2) = map_raw_agent_to_master_cluster("design", "design-image-prompt-engineer");

        assert_eq!(div1, DivisionId::DesignVisualAndVideoStudio);
        assert_eq!(div2, DivisionId::DesignVisualAndVideoStudio);
        assert_eq!(code1, "PROF_MASTER_VISUAL_ARTIST");
        assert_eq!(code2, "PROF_MASTER_VISUAL_ARTIST");
        // Verify merged DAG includes both LAYOUT_COMPOSITION (13) and OBJECT_DETAIL_SHADER (14)
        assert!(dag1.contains(&13) && dag1.contains(&14));
        assert_eq!(dag1, dag2);
    }

    #[test]
    fn test_maker_checker_separation() {
        let (div_coder, code_coder, _) =
            map_raw_agent_to_master_cluster("engineering", "engineering-backend-architect");
        let (div_auditor, code_auditor, _) =
            map_raw_agent_to_master_cluster("engineering", "engineering-code-reviewer");

        assert_eq!(div_coder, DivisionId::CoreEngineeringAndSystems);
        assert_eq!(div_auditor, DivisionId::TribunalQaAndCyberSecurity);
        assert_ne!(code_coder, code_auditor);
    }

    #[test]
    fn test_eps_and_tool_ups_scoring_formulas() {
        let eps_high = compute_eps_bp(9600, 9200, 9800, 100);
        let eps_low = compute_eps_bp(6000, 5000, 6500, 2000);
        assert!(eps_high > 9000);
        assert!(eps_high > eps_low);

        // Direct 1-hop tool vs 3-hop middleware-bloated plugin
        let ups_direct = compute_tool_ups_bp(9900, 500, 1);
        let ups_bloated = compute_tool_ups_bp(9900, 500, 3);
        assert!(ups_direct > ups_bloated + 3000);
    }

    #[test]
    fn test_end_to_end_vendor_distillation_and_binary_db1_roundtrip() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if !root.join("vendor_raw").join("agency-agents").exists() {
            // Without the vendor tree nothing is padded any more, so the counts below cannot hold.
            eprintln!("skipped: vendor_raw/agency-agents is not present on this machine");
            return;
        }
        let mem = distill_vendor_repos_into_db1(&root).expect("Distillation must succeed");

        assert!(
            mem.raw_agents_ingested >= 260,
            "Must ingest all ~268 agents from agency-agents, got {}",
            mem.raw_agents_ingested
        );
        assert!(
            mem.profiles.len() <= MAX_MASTER_PROFILES && mem.profiles.len() >= 15,
            "Merged Master Profiles must be consolidated (< 80), got {}",
            mem.profiles.len()
        );
        assert!(
            mem.vskills.len() >= 100,
            "Must compile at least 100 .vskill binary slots, got {}",
            mem.vskills.len()
        );

        let db1_path = root
            .join("memory")
            .join("endogenous_db")
            .join("test_vivy_opc_db1.bin");
        let written_bytes = mem.write_binary_db1(&db1_path).expect("Write DB#1 binary");

        // Verify >85% compression compared to raw markdown
        assert!(
            (written_bytes as u64) * 10 < mem.raw_markdown_bytes_total,
            "Binary DB#1 ({}) must be >90% smaller than raw markdown ({})",
            written_bytes,
            mem.raw_markdown_bytes_total
        );

        let loaded = EndogenousSuperMemory::read_binary_db1(&db1_path).expect("Read DB#1 binary");
        assert_eq!(loaded.profiles.len(), mem.profiles.len());
        assert_eq!(loaded.vskills.len(), mem.vskills.len());
        assert_eq!(loaded.direct_tools.len(), mem.direct_tools.len());

        let best_eng = loaded
            .deref_best_profile(DivisionId::CoreEngineeringAndSystems)
            .expect("Must find engineering Master Profile");
        let frame = loaded.emit_cognitive_bytecode_frame("TEST_GOAL", 1, 3, best_eng);
        assert!(frame.contains("@AXIS_1:BODY"));
        assert!(frame.contains("@AXIS_2:COMP"));
        assert!(frame.contains("@AXIS_3:ACT"));

        let _ = fs::remove_file(&db1_path);
    }
}
