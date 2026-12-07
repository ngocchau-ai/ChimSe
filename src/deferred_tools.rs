//! Atomic Step F2: Unified `7-TaskPod` Specialist Synchronization, `rusqlite FTS5`
//! Deferred Toolsets (`unlock_tools`), Post-Tool `LiveNoteInbox`, and `NoopBackoffGovernor`.
//!
//! Preserves exact `#[repr(C)]` binary layout (`MasterProfileSlot == 120 B`, `DirectToolSlot == 64 B`)
//! by packing pod and deferral metadata inside existing `reserved` bytes (`100%` backward-compatible
//! with persisted `vivy_opc_db1.bin` images where `reserved == 0`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent_loop::AgentRoleMode;
use crate::{inv_flags, DirectToolSlot, DivisionId, EndogenousSuperMemory, MasterProfileSlot};

/// Default token budget ceiling for assembled tool schemas per LLM turn (`< 1,400` tokens).
pub const DEFAULT_ACTIVE_TOOL_TOKEN_CEILING: usize = 1_350;

/// Canonical `7 TaskPods` synchronized `1–1` with `..\Vivy\crates\cautreo-core\src\epistemic_atlas.rs`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TaskPodId {
    NpsSafety = 1,
    SoftwareBackend = 2,
    OpsFileSystem = 3,
    MathLogicData = 4,
    LanguageViMulti = 5,
    CreativeEditorial = 6,
    SoftwareWebUi = 7,
}

impl TaskPodId {
    pub const ALL: [TaskPodId; 7] = [
        TaskPodId::NpsSafety,
        TaskPodId::SoftwareBackend,
        TaskPodId::OpsFileSystem,
        TaskPodId::MathLogicData,
        TaskPodId::LanguageViMulti,
        TaskPodId::CreativeEditorial,
        TaskPodId::SoftwareWebUi,
    ];

    #[must_use]
    pub const fn bundle_id(self) -> &'static str {
        match self {
            TaskPodId::NpsSafety => "pod.core.nps_safety",
            TaskPodId::SoftwareBackend => "pod.software.backend",
            TaskPodId::OpsFileSystem => "pod.ops.file_system",
            TaskPodId::MathLogicData => "pod.math.logic_data",
            TaskPodId::LanguageViMulti => "pod.language.vi_multi",
            TaskPodId::CreativeEditorial => "pod.creative.editorial",
            TaskPodId::SoftwareWebUi => "pod.software.web_ui",
        }
    }

    #[must_use]
    pub const fn bit(self) -> u8 {
        1u8 << ((self as u8) - 1)
    }

    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(TaskPodId::NpsSafety),
            2 => Some(TaskPodId::SoftwareBackend),
            3 => Some(TaskPodId::OpsFileSystem),
            4 => Some(TaskPodId::MathLogicData),
            5 => Some(TaskPodId::LanguageViMulti),
            6 => Some(TaskPodId::CreativeEditorial),
            7 => Some(TaskPodId::SoftwareWebUi),
            _ => None,
        }
    }

    #[must_use]
    pub fn from_bundle_id(id: &str) -> Option<Self> {
        match id.trim() {
            "pod.core.nps_safety" => Some(TaskPodId::NpsSafety),
            "pod.software.backend" | "pod.coding.rust_systems" => Some(TaskPodId::SoftwareBackend),
            "pod.ops.file_system" => Some(TaskPodId::OpsFileSystem),
            "pod.math.logic_data" => Some(TaskPodId::MathLogicData),
            "pod.language.vi_multi" | "pod.domain.general_longtail" => {
                Some(TaskPodId::LanguageViMulti)
            }
            "pod.creative.editorial" => Some(TaskPodId::CreativeEditorial),
            "pod.software.web_ui" => Some(TaskPodId::SoftwareWebUi),
            _ => None,
        }
    }

    #[must_use]
    pub const fn from_division(div: DivisionId) -> Self {
        match div {
            DivisionId::ExecutiveAndProductCore => TaskPodId::CreativeEditorial,
            DivisionId::CoreEngineeringAndSystems => TaskPodId::SoftwareBackend,
            DivisionId::DesignVisualAndVideoStudio => TaskPodId::SoftwareWebUi,
            DivisionId::TribunalQaAndCyberSecurity => TaskPodId::NpsSafety,
            DivisionId::DataQuantAndSmeOperations => TaskPodId::MathLogicData,
            DivisionId::FoundryAndToolEvolution => TaskPodId::SoftwareBackend,
        }
    }
}

/// Specialist role archetype inside a `3-Stage` (`Explorer -> Builder -> Critic`) pipeline.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpecialistStageRole {
    ReadOnlyExplorer = 1,
    SandboxBuilder = 2,
    IndependentCritic = 3,
}

/// Derive exact `(TaskPodId, pod_affinity_mask, SpecialistStageRole)` from binary `MasterProfileSlot`
/// fields (`division_id`, `invariant_mask`, `dag_op_chain`) with zero string/keyword heuristics.
#[must_use]
pub fn derive_profile_pod_binary(slot: &MasterProfileSlot) -> (TaskPodId, u8, SpecialistStageRole) {
    if let Some(explicit) = TaskPodId::from_u8(slot.reserved[0]) {
        let mask = if slot.reserved[1] != 0 {
            slot.reserved[1]
        } else {
            explicit.bit()
        };
        let stage = match slot.reserved[2] {
            1 => SpecialistStageRole::ReadOnlyExplorer,
            3 => SpecialistStageRole::IndependentCritic,
            _ => SpecialistStageRole::SandboxBuilder,
        };
        return (explicit, mask, stage);
    }

    let div = DivisionId::from_u8(slot.division_id);
    let inv = slot.invariant_mask;
    let ops = &slot.dag_op_chain;
    let has_op = |target: u16| ops.contains(&target);

    let pod = match div {
        DivisionId::TribunalQaAndCyberSecurity => {
            if has_op(8) && (inv & inv_flags::STRICT_PASSIVE_DATA) != 0 && !has_op(7) {
                TaskPodId::NpsSafety
            } else {
                TaskPodId::OpsFileSystem
            }
        }
        DivisionId::CoreEngineeringAndSystems => {
            if (inv & inv_flags::WCAG_AA_ACCESSIBLE) != 0 {
                TaskPodId::SoftwareWebUi
            } else if has_op(8) && (inv & inv_flags::SUB_20MS_QUERY_SLA) == 0 {
                TaskPodId::OpsFileSystem
            } else {
                TaskPodId::SoftwareBackend
            }
        }
        DivisionId::DesignVisualAndVideoStudio => {
            if has_op(13) && !has_op(14) {
                TaskPodId::SoftwareWebUi
            } else {
                TaskPodId::CreativeEditorial
            }
        }
        DivisionId::DataQuantAndSmeOperations => TaskPodId::MathLogicData,
        DivisionId::ExecutiveAndProductCore => {
            if has_op(12) {
                TaskPodId::LanguageViMulti
            } else {
                TaskPodId::CreativeEditorial
            }
        }
        DivisionId::FoundryAndToolEvolution => TaskPodId::SoftwareBackend,
    };

    let stage = if div == DivisionId::TribunalQaAndCyberSecurity
        || ((inv & inv_flags::MAKER_CHECKER_SEPARATED) != 0 && !has_op(5))
    {
        SpecialistStageRole::IndependentCritic
    } else if !has_op(5) && !has_op(7) {
        SpecialistStageRole::ReadOnlyExplorer
    } else {
        SpecialistStageRole::SandboxBuilder
    };

    let mut mask = pod.bit();
    if (inv & inv_flags::OWASP_STRIDE_VERIFIED) != 0 {
        mask |= TaskPodId::NpsSafety.bit();
    }
    if has_op(5) {
        mask |= TaskPodId::SoftwareBackend.bit();
    }
    (pod, mask, stage)
}

/// Stamp binary `(primary_task_pod, pod_affinity_mask, stage_role)` into `MasterProfileSlot::reserved[0..3]`.
pub fn stamp_profile_pod_reserved(slot: &mut MasterProfileSlot) {
    slot.reserved[0] = 0;
    let (pod, mask, stage) = derive_profile_pod_binary(slot);
    slot.reserved[0] = pod as u8;
    slot.reserved[1] = mask;
    slot.reserved[2] = stage as u8;
}

/// 3-Mode Adaptive Specialist Dispatch Plan synchronized to `TaskPodId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdaptivePodDispatchPlan {
    FastDialogue,
    SinglePodChampion {
        pod: TaskPodId,
        champion_slot_id: u16,
        champion_eps_bp: u16,
    },
    TriStagePipeline {
        pod: TaskPodId,
        explorer_slot_id: u16,
        builder_slot_id: u16,
        critic_slot_id: u16,
    },
}

/// Select `0` (FastDialogue), `1` (highest-`EPS` pod champion), or `3` (`Explorer -> Builder -> Critic`)
/// specialists directly from `EndogenousSuperMemory` (`DB#1`) by binary `TaskPodId` affinity.
#[must_use]
pub fn plan_specialist_dispatch_for_pod(
    mem: &EndogenousSuperMemory,
    target_pod: Option<TaskPodId>,
    require_tri_stage_verification: bool,
) -> AdaptivePodDispatchPlan {
    let Some(pod) = target_pod else {
        return AdaptivePodDispatchPlan::FastDialogue;
    };
    if mem.profiles.is_empty() {
        return AdaptivePodDispatchPlan::FastDialogue;
    }

    let mut ranked: Vec<(u16, u16, SpecialistStageRole, bool)> = mem
        .profiles
        .iter()
        .map(|p| {
            let (p_pod, mask, stage) = derive_profile_pod_binary(p);
            let exact = p_pod == pod || (mask & pod.bit()) != 0;
            (p.slot_id, p.eps_bp, stage, exact)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then_with(|| crate::bp_or_none(b.1).is_some().cmp(&crate::bp_or_none(a.1).is_some()))
            .then_with(|| crate::bp_or_none(b.1).unwrap_or(0).cmp(&crate::bp_or_none(a.1).unwrap_or(0)))
            .then_with(|| a.0.cmp(&b.0))
    });

    let &(champ_id, champ_eps, _, _) = &ranked[0];
    if !require_tri_stage_verification {
        return AdaptivePodDispatchPlan::SinglePodChampion {
            pod,
            champion_slot_id: champ_id,
            champion_eps_bp: champ_eps,
        };
    }

    let explorer_id = ranked
        .iter()
        .find(|&&(_, _, st, ex)| ex && st == SpecialistStageRole::ReadOnlyExplorer)
        .or_else(|| {
            ranked
                .iter()
                .find(|&&(_, _, st, _)| st == SpecialistStageRole::ReadOnlyExplorer)
        })
        .map_or(champ_id, |x| x.0);
    let builder_id = ranked
        .iter()
        .find(|&&(_, _, st, ex)| ex && st == SpecialistStageRole::SandboxBuilder)
        .map_or(champ_id, |x| x.0);
    let critic_id = ranked
        .iter()
        .find(|&&(sid, _, st, _)| st == SpecialistStageRole::IndependentCritic && sid != builder_id)
        .map_or(champ_id, |x| x.0);

    AdaptivePodDispatchPlan::TriStagePipeline {
        pod,
        explorer_slot_id: explorer_id,
        builder_slot_id: builder_id,
        critic_slot_id: critic_id,
    }
}

/// Tool schema loading policy stored in `DirectToolSlot::reserved[0]`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolDeferralPolicy {
    CoreAlwaysLoaded = 0,
    WakeWithSpecialistPod = 1,
    OnDemandSearchOnly = 2,
}

impl ToolDeferralPolicy {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => ToolDeferralPolicy::CoreAlwaysLoaded,
            1 => ToolDeferralPolicy::WakeWithSpecialistPod,
            _ => ToolDeferralPolicy::OnDemandSearchOnly,
        }
    }
}

/// Stamp `(ToolDeferralPolicy, pod_affinity_mask)` into `DirectToolSlot::reserved[0..2]`.
pub fn stamp_direct_tool_deferral(
    slot: &mut DirectToolSlot,
    policy: ToolDeferralPolicy,
    pod_mask: u8,
) {
    slot.reserved[0] = policy as u8;
    slot.reserved[1] = pod_mask;
}

/// Read `(ToolDeferralPolicy, pod_affinity_mask)` from `DirectToolSlot::reserved[0..2]`.
#[must_use]
pub fn read_direct_tool_deferral(slot: &DirectToolSlot) -> (ToolDeferralPolicy, u8) {
    (
        ToolDeferralPolicy::from_u8(slot.reserved[0]),
        slot.reserved[1],
    )
}

/// Descriptor for a single tool inside [`DeferredToolRegistry`].
#[derive(Debug, Clone)]
pub struct DeferredToolEntry {
    pub name: String,
    pub policy: ToolDeferralPolicy,
    pub pod_mask: u8,
    pub worker_only: bool,
    pub router_only: bool,
    pub summary: String,
    pub search_tags: String,
    pub schema: Value,
    pub schema_bytes: usize,
}

/// Result of assembling a turn's active tool surface.
#[derive(Debug, Clone)]
pub struct AssembledToolSurface {
    pub active_schemas: Vec<Value>,
    pub active_tool_names: Vec<String>,
    pub deferred_count: usize,
    pub active_bytes: usize,
    pub full_catalog_bytes: usize,
    pub estimated_tokens: usize,
}

/// Receipt returned when `unlock_tools` wakes hibernated tools via `FTS5/BM25` or exact name/pod.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolUnlockReceipt {
    pub unlocked_now: Vec<String>,
    pub total_session_unlocked: usize,
    pub elapsed_us: u64,
    pub matched_summaries: Vec<String>,
}

/// Endogenous Deferred Tool Registry backed by in-memory `rusqlite FTS5` (`< 1 ms` lookup).
pub struct DeferredToolRegistry {
    entries: Vec<DeferredToolEntry>,
    fts: Mutex<Connection>,
}

impl std::fmt::Debug for DeferredToolRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeferredToolRegistry")
            .field("entry_count", &self.entries.len())
            .finish()
    }
}

fn sanitize_fts5_query(raw: &str) -> String {
    let mut terms = Vec::new();
    for tok in raw.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let clean = tok.trim();
        if clean.len() >= 2 {
            terms.push(format!("\"{clean}\"*"));
        }
        if terms.len() >= 8 {
            break;
        }
    }
    terms.join(" OR ")
}

impl DeferredToolRegistry {
    pub fn new(entries: Vec<DeferredToolEntry>) -> Result<Self, String> {
        let conn =
            Connection::open_in_memory().map_err(|e| format!("FTS5_OPEN_ERR: {e}"))?;
        conn.execute_batch(
            "CREATE VIRTUAL TABLE tool_fts USING fts5(tool_name, pod_codes, search_tags, summary);",
        )
        .map_err(|e| format!("FTS5_INIT_ERR: {e}"))?;

        for ent in &entries {
            let mut pod_codes = Vec::new();
            for p in TaskPodId::ALL {
                if (ent.pod_mask & p.bit()) != 0 {
                    pod_codes.push(p.bundle_id());
                }
            }
            let pod_joined = pod_codes.join(" ");
            conn.execute(
                "INSERT INTO tool_fts (tool_name, pod_codes, search_tags, summary) VALUES (?1, ?2, ?3, ?4)",
                params![ent.name, pod_joined, ent.search_tags, ent.summary],
            )
            .map_err(|e| format!("FTS5_INSERT_ERR({}): {e}", ent.name))?;
        }

        Ok(Self {
            entries,
            fts: Mutex::new(conn),
        })
    }

    /// Build the canonical `Vivy_OPC` 36-tool catalog:
    /// - Compact `CoreAlwaysLoaded` tools (`<= 9` per role) + `unlock_tools`
    /// - `26` `WakeWithSpecialistPod` & `OnDemandSearchOnly` specialist organs across all `7 TaskPods`.
    pub fn with_canonical_vivy_catalog() -> Result<Self, String> {
        let mut entries = Vec::with_capacity(36);
        let mut push_spec = |name: &str,
                             policy: ToolDeferralPolicy,
                             pod_mask: u8,
                             worker_only: bool,
                             router_only: bool,
                             summary: &str,
                             tags: &str,
                             props: Value,
                             req: &[&str]| {
            let schema = json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": summary,
                    "parameters": {
                        "type": "object",
                        "properties": props,
                        "required": req,
                    }
                }
            });
            let schema_bytes = serde_json::to_string(&schema).map_or(128, |s| s.len());
            entries.push(DeferredToolEntry {
                name: name.to_string(),
                policy,
                pod_mask,
                worker_only,
                router_only,
                summary: summary.to_string(),
                search_tags: tags.to_string(),
                schema,
                schema_bytes,
            });
        };

        // 1. Compact Core Tools (`CoreAlwaysLoaded`)
        push_spec(
            "dispatch_boardroom_phase",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            false,
            false,
            "Select boardroom phase and target specialist division.",
            "boardroom phase plan division router",
            json!({
                "phase": {"type": "string", "enum": ["CEO_PAIR_CONVERSATION", "BOARDROOM_SPEC_AND_PLAN_DRAFTING", "WORKFLOW_SPECIALIST_EXECUTION"]},
                "division": {"type": "string", "enum": ["EXECUTIVE", "ENGINEERING", "DESIGN", "COMMERCE_91S03", "TRIBUNAL_CYBER", "FOUNDRY_EVOLUTION"]},
                "intent_code": {"type": "string"},
                "boardroom_plan_markdown": {"type": "string"}
            }),
            &["phase", "division", "intent_code"],
        );
        push_spec(
            "dsh_ticket_control",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            false,
            true,
            "Accept, inspect, reply, retry, or stop asynchronous git worktree tickets.",
            "ticket async worker queue reply stop",
            json!({
                "action": {"type": "string", "enum": ["accept_ticket", "list_tickets", "inspect_ticket", "reply_ticket", "retry_ticket", "stop_ticket", "attach_note"]},
                "title": {"type": "string"},
                "prompt": {"type": "string"},
                "scope": {"type": "string"},
                "brain": {"type": "string", "enum": ["api", "vivy"]},
                "verify_cmd": {"type": "string"},
                "ticket_id": {"type": "string"},
                "reply": {"type": "string"}
            }),
            &["action"],
        );
        push_spec(
            "list_workspace_files",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            false,
            false,
            "List directory entries and byte sizes in workspace or worktree.",
            "ls dir files list tree",
            json!({"rel_path": {"type": "string"}, "in_worktree": {"type": "boolean"}, "max_entries": {"type": "integer"}}),
            &[],
        );
        push_spec(
            "read_workspace_file",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            false,
            false,
            "Read numbered UTF-8 lines before editing, or page spilled ev_<sha256> output.",
            "read file cat lines evidence_id",
            json!({"rel_path": {"type": "string"}, "evidence_id": {"type": "string"}, "in_worktree": {"type": "boolean"}, "start_line": {"type": "integer"}, "end_line": {"type": "integer"}}),
            &[],
        );
        push_spec(
            "search_workspace_text",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            false,
            false,
            "Search files (defaults to files_with_matches; mode='content' for lines).",
            "rg grep search pattern files",
            json!({"pattern": {"type": "string"}, "mode": {"type": "string", "enum": ["files_with_matches", "content"]}, "rel_dir": {"type": "string"}, "in_worktree": {"type": "boolean"}}),
            &["pattern"],
        );
        push_spec(
            "write_worktree_file",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            TaskPodId::SoftwareBackend.bit(),
            true,
            false,
            "Create or overwrite a read-verified file inside isolated git worktree.",
            "write create save file worktree",
            json!({"rel_path": {"type": "string"}, "content": {"type": "string"}}),
            &["rel_path", "content"],
        );
        push_spec(
            "patch_worktree_file",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            TaskPodId::SoftwareBackend.bit(),
            true,
            false,
            "Replace exact unique target block in a read-verified worktree file.",
            "patch edit replace diff worktree",
            json!({"rel_path": {"type": "string"}, "target": {"type": "string"}, "replacement": {"type": "string"}, "replace_all": {"type": "boolean"}}),
            &["rel_path", "target", "replacement"],
        );
        push_spec(
            "exec_worktree_cmd",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            TaskPodId::SoftwareBackend.bit() | TaskPodId::OpsFileSystem.bit(),
            true,
            false,
            "Run/poll/kill/list shell, cargo, or git commands inside isolated worktree.",
            "exec run shell cargo test build poll kill",
            json!({"action": {"type": "string", "enum": ["run", "poll", "kill", "list"]}, "command": {"type": "string"}, "bg_job_id": {"type": "string"}, "wait_ms": {"type": "integer"}}),
            &[],
        );
        push_spec(
            "report_worker_state",
            ToolDeferralPolicy::CoreAlwaysLoaded,
            0x7F,
            true,
            false,
            "Report worker state (progress, blocked, waiting, ready, failed, dropped).",
            "report worker state blocked ready question",
            json!({"state": {"type": "string", "enum": ["progress", "blocked", "waiting", "ready", "failed", "dropped"]}, "summary": {"type": "string"}, "human_question": {"type": "string"}}),
            &["state", "summary"],
        );

        // 2. Pod-Woken & On-Demand Deferred Specialist Tools (`26` tools across 7 TaskPods)
        let deferred_catalog: &[(&str, ToolDeferralPolicy, TaskPodId, &str, &str)] = &[
            ("web_search", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::SoftwareWebUi, "Search external docs, crates.io, GitHub, and web via RustXNG (PASSIVE_DATA).", "web search rustxng github crates docs"),
            ("fetch_web_document", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::SoftwareWebUi, "Fetch external HTTP/HTTPS page into clean Markdown with SSRF guard.", "fetch url http html markdown web"),
            ("organ_nps_payload_quarantine", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::NpsSafety, "Inspect untrusted webhook/prompt payloads for injection and taint flags.", "nps firewall injection passive_data safety"),
            ("organ_sha256_receipt_auditor", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::NpsSafety, "Verify SHA-256 execution receipts and anti-fake-report numeric grounding.", "sha256 receipt audit provenance verify"),
            ("organ_simd_asm_inspector", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareBackend, "Disassemble compiled binary symbols and count AVX2/AVX-512 zmm/fma ops.", "simd avx512 zmm fma assembly objdump"),
            ("organ_cargo_clippy_gate", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareBackend, "Run offline cargo clippy -D warnings gatekeeper with structured diagnostics.", "rust cargo clippy lint warnings"),
            ("organ_git_worktree_diff", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareBackend, "Inspect clean git diffstat and hunk delta inside isolated worktree.", "git diff worktree patch status"),
            ("organ_db1_binary_inspector", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareBackend, "Inspect #[repr(C)] MasterProfileSlot and DirectToolSlot binary records.", "db1 repr_c binary slot memory"),
            ("organ_elf_pe_cfg_disasm", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::OpsFileSystem, "Recover x86_64 ELF/PE control-flow graph and section headers.", "elf pe binary reverse disassemble cfg"),
            ("organ_taint_sink_scanner", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::OpsFileSystem, "Scan source AST for command/SQL/XSS taint sinks and unsafe FFI.", "security taint ast sqli xss cso"),
            ("organ_orphan_lock_reaper", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::OpsFileSystem, "Inspect OS session lockfiles and reap stale orphaned sandboxes.", "os lockfile pid orphan sandbox"),
            ("organ_svd_rank_profiler", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::MathLogicData, "Compute singular value spectrum and Frobenius truncation bounds.", "math svd matrix rank norm algebra"),
            ("organ_sqlite_query_planner", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::MathLogicData, "Run EXPLAIN QUERY PLAN and index selectivity checks on SQLite stores.", "sqlite sql query index fts5"),
            ("organ_91s03_rfq_matcher", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::MathLogicData, "Match B2B buyer RFQ signals directly to verified supplier nodes.", "b2b rfq supplier commerce 91s03"),
            ("organ_saas_voice_ledger", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::MathLogicData, "Process SaaS voice billing ledger entries with idempotent reconciliation.", "saas billing invoice ledger finance"),
            ("organ_vi_terminology_normalizer", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::LanguageViMulti, "Audit Vietnamese diacritics, UTF-8 boundaries, and bilingual terminology.", "vietnamese utf8 language translation"),
            ("organ_multilingual_token_density", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::LanguageViMulti, "Measure BPE fertility and active/hibernated vocabulary wake coverage.", "tokenizer vocab bpe multilingual"),
            ("organ_prd_5pillar_validator", ToolDeferralPolicy::WakeWithSpecialistPod, TaskPodId::CreativeEditorial, "Validate 5-pillar technical specification completeness and zero rule leak.", "prd spec architecture sop doc"),
            ("organ_mermaid_syntax_linter", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::CreativeEditorial, "Check Mermaid flowchart/sequence/stateDiagram syntax and quoted labels.", "mermaid diagram markdown chart"),
            ("organ_changelog_impact_auditor", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::CreativeEditorial, "Cross-check module dependency impact and changelog coverage.", "impact changelog docs release"),
            ("organ_gstack_headless_browse", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareWebUi, "Drive headless browser QA snapshot and console error capture.", "browser headless qa ui dom"),
            ("organ_lightpanda_cdp_ax", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareWebUi, "Extract compact accessibility tree via Lightpanda CDP protocol.", "cdp accessibility dom web"),
            ("organ_csp_xss_sanitizer", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::SoftwareWebUi, "Verify Content-Security-Policy headers, CORS, and HTML sanitization.", "csp cors xss web security"),
            ("organ_video_ffmpeg_pipe", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::CreativeEditorial, "Run bounded FFmpeg media transcoding and frame extraction pipeline.", "video audio ffmpeg media"),
            ("organ_design_cad_render", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::CreativeEditorial, "Render deterministic SVG/CAD layout previews in sandbox.", "design cad svg layout visual"),
            ("organ_terminator_uia_tree", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::OpsFileSystem, "Capture native desktop UI Automation accessibility hierarchy into XML.", "desktop uia windows xml gui"),
            ("organ_cua_desktop_hands", ToolDeferralPolicy::OnDemandSearchOnly, TaskPodId::OpsFileSystem, "Execute bounded desktop pointer/keyboard action under R2 approval gate.", "cua desktop mouse keyboard"),
        ];

        for &(name, policy, pod, summary, tags) in deferred_catalog {
            push_spec(
                name,
                policy,
                pod.bit(),
                false,
                false,
                summary,
                tags,
                json!({"target": {"type": "string"}, "options": {"type": "object"}}),
                &[],
            );
        }

        Self::new(entries)
    }

    #[must_use]
    pub fn total_catalog_count(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn full_catalog_bytes(&self) -> usize {
        self.entries.iter().map(|e| e.schema_bytes).sum()
    }

    /// Dynamically register a newly forged & mechanically verified tool into the `Deferred` catalog
    /// and live SQLite `FTS5` index (`Endogenous Self-Toolsmithing`, `Spec 07` §2.4.8).
    pub fn register_verified_tool(&mut self, entry: DeferredToolEntry) -> Result<bool, String> {
        let trimmed = entry.name.trim();
        if trimmed.is_empty() {
            return Err("EMPTY_FORGED_TOOL_NAME".to_string());
        }
        if self.entries.iter().any(|e| e.name == trimmed) {
            return Ok(false);
        }
        let mut pod_codes = Vec::new();
        for pod in TaskPodId::ALL {
            if (entry.pod_mask & pod.bit()) != 0 {
                pod_codes.push(pod.bundle_id());
            }
        }
        let pod_joined = pod_codes.join(" ");
        {
            let conn = self
                .fts
                .lock()
                .map_err(|_| "FTS5_MUTEX_POISONED".to_string())?;
            conn.execute(
                "INSERT INTO tool_fts (tool_name, pod_codes, search_tags, summary) VALUES (?1, ?2, ?3, ?4)",
                params![entry.name, pod_joined, entry.search_tags, entry.summary],
            )
            .map_err(|e| format!("FTS5_REGISTER_ERR({}): {e}", entry.name))?;
        }
        self.entries.push(entry);
        Ok(true)
    }

    /// Search and unlock hibernated tools by exact `tool_names`, `pod` bundle ID, or `FTS5/BM25` keyword query (`< 1 ms`).
    pub fn unlock_tools(
        &self,
        query: Option<&str>,
        pod_filter: Option<&str>,
        explicit_names: &[String],
        limit: usize,
        session_unlocked: &mut BTreeSet<String>,
    ) -> ToolUnlockReceipt {
        let t0 = Instant::now();
        let cap = limit.clamp(1, 8);
        let mut matched: Vec<String> = Vec::new();

        for req_name in explicit_names {
            let trimmed = req_name.trim();
            if self.entries.iter().any(|e| e.name == trimmed) && !matched.contains(&trimmed.to_string()) {
                matched.push(trimmed.to_string());
            }
        }

        if let Some(pod_str) = pod_filter.and_then(TaskPodId::from_bundle_id) {
            for ent in &self.entries {
                if matched.len() >= cap {
                    break;
                }
                if (ent.pod_mask & pod_str.bit()) != 0
                    && ent.policy != ToolDeferralPolicy::CoreAlwaysLoaded
                    && !matched.contains(&ent.name)
                {
                    matched.push(ent.name.clone());
                }
            }
        }

        if let Some(q_raw) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let fts_q = sanitize_fts5_query(q_raw);
            if !fts_q.is_empty() {
                if let Ok(conn) = self.fts.lock() {
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT tool_name FROM tool_fts WHERE tool_fts MATCH ?1 ORDER BY bm25(tool_fts) LIMIT ?2",
                    ) {
                        if let Ok(rows) = stmt.query_map(params![fts_q, cap as i64], |r| r.get::<_, String>(0)) {
                            for name in rows.flatten() {
                                if matched.len() >= cap {
                                    break;
                                }
                                if !matched.contains(&name) {
                                    matched.push(name);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut unlocked_now = Vec::new();
        let mut matched_summaries = Vec::new();
        for name in matched {
            if let Some(ent) = self.entries.iter().find(|e| e.name == name) {
                matched_summaries.push(format!("{}: {}", ent.name, ent.summary));
                if session_unlocked.insert(name.clone()) {
                    unlocked_now.push(name);
                }
            }
        }

        ToolUnlockReceipt {
            unlocked_now,
            total_session_unlocked: session_unlocked.len(),
            elapsed_us: t0.elapsed().as_micros() as u64,
            matched_summaries,
        }
    }

    /// Assemble active tool schemas for the current turn:
    /// `T_active = T_core(role) U {unlock_tools} U T_pod(active_pod) U T_unlocked`, capped at `token_ceiling`.
    #[must_use]
    pub fn assemble_turn_tool_surface(
        &self,
        role: AgentRoleMode,
        active_pod: Option<TaskPodId>,
        session_unlocked: &BTreeSet<String>,
        token_ceiling: usize,
    ) -> AssembledToolSurface {
        let byte_ceiling = token_ceiling.max(400) * 4;
        let mut active_schemas = Vec::new();
        let mut active_tool_names = Vec::new();
        let mut active_bytes = 0usize;

        let unlock_schema = json!({
            "type": "function",
            "function": {
                "name": "unlock_tools",
                "description": "Wake hibernated specialist tools (FTS5) by keyword `query`, `pod` (pod.core.nps_safety, pod.software.backend, pod.ops.file_system, pod.math.logic_data, pod.language.vi_multi, pod.creative.editorial, pod.software.web_ui), or `tool_names`.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "pod": {"type": "string"},
                        "tool_names": {"type": "array", "items": {"type": "string"}},
                        "limit": {"type": "integer"}
                    }
                }
            }
        });
        let unlock_bytes = serde_json::to_string(&unlock_schema).map_or(280, |s| s.len());

        let role_allows = |e: &DeferredToolEntry| match role {
            AgentRoleMode::ThinRouter => !e.worker_only,
            AgentRoleMode::IsolatedWorker => !e.router_only,
        };

        // Pass 1: CoreAlwaysLoaded + unlock_tools
        for ent in &self.entries {
            if ent.policy == ToolDeferralPolicy::CoreAlwaysLoaded && role_allows(ent) {
                active_schemas.push(ent.schema.clone());
                active_tool_names.push(ent.name.clone());
                active_bytes += ent.schema_bytes;
            }
        }
        active_schemas.push(unlock_schema);
        active_tool_names.push("unlock_tools".to_string());
        active_bytes += unlock_bytes;

        // Pass 2: Explicitly unlocked session tools first, then WakeWithSpecialistPod(active_pod), within byte_ceiling
        for ent in &self.entries {
            if ent.policy == ToolDeferralPolicy::CoreAlwaysLoaded || !role_allows(ent) {
                continue;
            }
            if session_unlocked.contains(&ent.name) && active_bytes + ent.schema_bytes <= byte_ceiling {
                active_schemas.push(ent.schema.clone());
                active_tool_names.push(ent.name.clone());
                active_bytes += ent.schema_bytes;
            }
        }
        if let Some(pod) = active_pod {
            for ent in &self.entries {
                if ent.policy == ToolDeferralPolicy::WakeWithSpecialistPod
                    && role_allows(ent)
                    && (ent.pod_mask & pod.bit()) != 0
                    && !active_tool_names.contains(&ent.name)
                    && active_bytes + ent.schema_bytes <= byte_ceiling
                {
                    active_schemas.push(ent.schema.clone());
                    active_tool_names.push(ent.name.clone());
                    active_bytes += ent.schema_bytes;
                }
            }
        }

        let total_role_eligible = self.entries.iter().filter(|e| role_allows(e)).count();
        let core_and_woken = active_tool_names.len().saturating_sub(1);
        AssembledToolSurface {
            active_schemas,
            active_tool_names,
            deferred_count: total_role_eligible.saturating_sub(core_and_woken),
            active_bytes,
            full_catalog_bytes: self.full_catalog_bytes(),
            estimated_tokens: active_bytes.div_ceil(4),
        }
    }
}

/// Atomic file-backed post-tool live operator note queue (`inbox/live_notes/<session_id>/`).
#[derive(Debug, Clone)]
pub struct LiveNoteInbox {
    dir: PathBuf,
}

impl LiveNoteInbox {
    #[must_use]
    pub fn new(workspace_root: &Path, session_id: &str) -> Self {
        let safe: String = session_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let clean = if safe.is_empty() { "default" } else { &safe };
        Self {
            dir: workspace_root.join("inbox").join("live_notes").join(clean),
        }
    }

    pub fn enqueue_note(&self, seq: u64, note_text: &str) -> Result<PathBuf, String> {
        let trimmed = note_text.trim();
        if trimmed.is_empty() {
            return Err("EMPTY_LIVE_NOTE".to_string());
        }
        fs::create_dir_all(&self.dir).map_err(|e| format!("LIVE_NOTE_MKDIR_ERR: {e}"))?;
        let final_path = self.dir.join(format!("{seq:016}.note"));
        let tmp_path = self.dir.join(format!("{seq:016}.note.tmp"));
        fs::write(&tmp_path, trimmed.as_bytes()).map_err(|e| format!("LIVE_NOTE_WRITE_ERR: {e}"))?;
        fs::rename(&tmp_path, &final_path).map_err(|e| format!("LIVE_NOTE_RENAME_ERR: {e}"))?;
        Ok(final_path)
    }

    #[must_use]
    pub fn drain_pending_notes(&self) -> Vec<String> {
        if !self.dir.is_dir() {
            return Vec::new();
        }
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("note"))
            .collect();
        files.sort();
        let mut out = Vec::with_capacity(files.len());
        for p in files {
            if let Ok(txt) = fs::read_to_string(&p) {
                let clean = txt.trim().to_string();
                if !clean.is_empty() {
                    out.push(clean);
                }
            }
            let _ = fs::remove_file(&p);
        }
        out
    }
}

/// Exponential idle backoff governor (`noop_streak`) preventing wasteful polling when no delta occurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoopBackoffGovernor {
    pub base_interval_ms: u64,
    pub max_interval_ms: u64,
    pub noop_streak: u32,
}

impl Default for NoopBackoffGovernor {
    fn default() -> Self {
        Self {
            base_interval_ms: 250,
            max_interval_ms: 16_000,
            noop_streak: 0,
        }
    }
}

impl NoopBackoffGovernor {
    pub fn observe_tick(&mut self, had_meaningful_delta: bool) -> u64 {
        if had_meaningful_delta {
            self.noop_streak = 0;
            return self.base_interval_ms;
        }
        self.noop_streak = self.noop_streak.saturating_add(1);
        let shift = self.noop_streak.min(10);
        self.base_interval_ms
            .saturating_mul(1u64 << shift)
            .min(self.max_interval_ms)
    }
}
