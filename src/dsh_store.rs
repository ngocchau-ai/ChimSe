//! Rust-DSH Durable Domain Store, Subscription Fan-out, Crash-Safe Lease Recovery & Effects Outbox
//! (`Pha DSH-2: SQLite Domain Store & Durable Effects Queue`).
//!
//! Direct, production-grade Rust port of `dsh-superagent-prototype`:
//! - `docs/001-domain.md` (`Trigger`, `Thread`, `Decision`, `Mandate`, `Ticket`, `Assignment`, `Subscription Fan-out`)
//! - `src/app/store.ts` (`Store`, `SAVEPOINT` atomic nesting, schema version gate, partial active indexes)
//! - `src/app/effects.ts` (`Effects` queue with `(kind, key)` coalescing, `seq` + `generation` CAS guard, `Later` deferral, exponential backoff)
//! - `src/app/outbox.ts` (`Outbox` atomic message receipts, per-conversation ordering guard, `sent` / `dropped` settlement)
//!
//! Upgraded natively in Rust with:
//! - Embedded `SQLite3` in `WAL` mode (`rusqlite` bundled amalgamation — zero external DLL dependency).
//! - Built-in **`FTS5` (`dsh_search_fts`)** BM25 full-text search across Triggers, Tickets, and Chat Turns (`< 5 ms`).
//! - Startup crash recovery (`recover_interrupted_tickets_on_startup`) transitioning orphaned `Running` assignments
//!   into `Interrupted` and automatically scheduling retry assignments in `dsh_effect`.

use crate::organs::UnifiedChatTurn;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Current `Rust-DSH` SQLite schema version.
/// v2 (P1.8, additive): `dsh_memory_origin` + `memory_grants` for the D2 memory gate.
pub const DSH_STORE_SCHEMA_VERSION: u32 = 2;

/// Consecutive delivery failures before an earlier reply stops holding back later replies on the same conversation.
pub const OUTBOX_FAILURES_BEFORE_BYPASS: u32 = 3;

/// Helper returning current epoch milliseconds.
pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(1_762_800_000_000)
}

/// Source-scoped actor identifier (`ActorRef` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshActorRef {
    pub source: String,
    pub id: String,
}

/// Source-scoped thread identifier (`ThreadRef` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshThreadRef {
    pub source: String,
    pub id: String,
}

impl DshThreadRef {
    pub fn thread_key(&self) -> String {
        format!("{}:{}", self.source, self.id)
    }
}

/// Write-side channel address (`ChannelRef` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshChannelRef {
    pub source: String,
    pub thread: String,
    pub target_address: String,
}

/// Immutable incoming event from any Source (`Trigger` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshTrigger {
    pub id: String,
    /// Deterministic idempotence key (`source + native_event_id` or hash) preventing replay across restarts.
    pub dedup_key: String,
    pub source: String,
    pub threads: Vec<DshThreadRef>,
    pub actor: DshActorRef,
    pub human: bool,
    /// `"direct"` | `"mention"` | `None`
    pub addressed: Option<String>,
    pub at_ms: i64,
    pub text: String,
    pub channel: Option<DshChannelRef>,
}

/// Strength of authorization (`explicit` vs `inferred`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DshStrength {
    Explicit,
    Inferred,
}

/// Immutable authorization granted when an Eval accepts work (`Mandate` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshMandate {
    pub strength: DshStrength,
    pub policy_version: String,
    pub actor: DshActorRef,
    pub scope: String,
    pub via: String,
}

/// Decision kinds produced by Eval (`accept`, `reopen`, `stop`, `ignore`, `unavailable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DshDecisionKind {
    Accept,
    Reopen,
    Stop,
    Ignore,
    Unavailable,
}

impl DshDecisionKind {
    pub fn code(&self) -> &'static str {
        match self {
            DshDecisionKind::Accept => "accept",
            DshDecisionKind::Reopen => "reopen",
            DshDecisionKind::Stop => "stop",
            DshDecisionKind::Ignore => "ignore",
            DshDecisionKind::Unavailable => "unavailable",
        }
    }
}

/// Recorded judgement of an Eval batch on a Thread (`Decision` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshDecision {
    pub id: String,
    pub thread_key: String,
    pub trigger_ids: Vec<String>,
    pub policy_version: String,
    pub at_ms: i64,
    pub kind: DshDecisionKind,
    pub reason_code: String,
    pub ticket_id: Option<String>,
    pub mandate: Option<DshMandate>,
}

/// Thread aggregate holding subscriptions, pending triggers for Eval batching, and correlation links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshThread {
    pub key: String,
    pub thread_ref: DshThreadRef,
    pub created_ms: i64,
    pub last_at_ms: i64,
    /// Ticket IDs subscribed to this Thread (live tickets receive triggers via fan-out; ended tickets resume on human message).
    pub subscriptions: Vec<String>,
    /// Read-only context-only subscriptions (receive fan-out without resuming ended tickets).
    pub context_only_tickets: Vec<String>,
    pub correlated_threads: Vec<String>,
    /// Debounce buffer of Trigger IDs waiting for the next Eval batch.
    pub pending_trigger_ids: Vec<String>,
    pub evaluating_eval_id: Option<String>,
    pub label: Option<String>,
}

impl DshThread {
    pub fn is_active(&self) -> bool {
        !self.pending_trigger_ids.is_empty() || self.evaluating_eval_id.is_some()
    }
}

/// State of an Executor `Assignment` (`pending -> running -> ended` or `interrupted` on host crash).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DshAssignmentState {
    Pending,
    Running,
    Interrupted,
    Ended,
}

/// Structured progress/completion classification reported by an Executor (`ReportState` in DSH).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DshReportState {
    Progress,
    Waiting,
    Ready,
    Blocked,
    Failed,
    Dropped,
}

/// Structured report attached to an `Assignment`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshAssignmentReport {
    pub state: DshReportState,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_question: Option<String>,
    pub verified_receipts_count: usize,
    pub at_ms: i64,
}

/// Binding of a `Ticket` to one Executor attempt (`Assignment` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshAssignment {
    pub id: String,
    pub state: DshAssignmentState,
    pub worker_slot: Option<String>,
    pub created_ms: i64,
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    pub ended_reason: Option<String>,
    pub report: Option<DshAssignmentReport>,
}

/// Context item delivered into a `Ticket` (`TicketInput` in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshTicketInput {
    pub id: String,
    /// `"trigger"` | `"resumed"` | `"policy_changed"` | `"note"`
    pub kind: String,
    pub trigger_id: Option<String>,
    pub human: bool,
    pub context_only: bool,
    pub text: String,
    pub at_ms: i64,
}

/// Who wrote a ticket input that resumes the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyFrom {
    Owner,
    Vivy,
    CorrectiveDelta,
}

/// How and by whom a `Ticket` ended (`executor` vs `human` stop).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshTicketEnd {
    pub at_ms: i64,
    /// `"executor"` | `"human"`
    pub by: String,
    /// `"completed"` | `"merged"` | `"closed"` | `"dropped"` | `"stopped"`
    pub outcome: String,
    pub reason: Option<String>,
}

/// Authorized unit of work (`Ticket` aggregate in DSH `001-domain.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshTicket {
    pub id: String,
    pub primary_thread_key: String,
    pub title: String,
    pub decision_id: String,
    pub mandate: DshMandate,
    pub channels: Vec<DshChannelRef>,
    pub ended: Option<DshTicketEnd>,
    pub assignments: Vec<DshAssignment>,
    pub inputs: Vec<DshTicketInput>,
    pub undelivered_input_ids: Vec<String>,
    pub worktree_dir: Option<String>,
    pub lease_owner: Option<String>,
    pub lease_expires_ms: Option<i64>,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// Brain the owner chose for this ticket (D3). `None` on legacy rows: the ticket is held
    /// until the owner picks `api` or `vivy`.
    #[serde(default)]
    pub brain: Option<crate::brain_router::TaskBrain>,
    /// Task contract set by Vivy (`None` on tickets made without one). Stored data only:
    /// validate again before acting on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<crate::task_contract::TaskContract>,
}

impl DshTicket {
    pub fn is_open(&self) -> bool {
        self.ended.is_none()
    }

    pub fn is_active(&self) -> bool {
        if !self.undelivered_input_ids.is_empty() {
            return true;
        }
        self.has_pending_or_running_assignment()
    }

    pub fn has_pending_or_running_assignment(&self) -> bool {
        matches!(
            self.assignments.last().map(|a| a.state),
            Some(DshAssignmentState::Pending | DshAssignmentState::Running)
        )
    }

    /// True when the ticket is open and its latest worker assignment paused in `Blocked` or `Waiting` for human input.
    pub fn is_waiting_for_human(&self) -> bool {
        if !self.is_open() {
            return false;
        }
        match self.assignments.last() {
            Some(a) if a.state == DshAssignmentState::Ended => matches!(
                a.report.as_ref().map(|r| r.state),
                Some(DshReportState::Blocked | DshReportState::Waiting)
            ),
            _ => false,
        }
    }

    /// Returns the concrete pending question for human decision when `is_waiting_for_human()` is true.
    pub fn pending_human_question(&self) -> Option<&str> {
        if !self.is_waiting_for_human() {
            return None;
        }
        self.assignments.last().and_then(|a| {
            a.report.as_ref().map(|r| {
                r.human_question
                    .as_deref()
                    .filter(|q| !q.trim().is_empty())
                    .unwrap_or(r.summary.as_str())
            })
        })
    }
}

/// Result of ingesting a `DshTrigger` into the domain store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerIngestOutcome {
    /// `false` when rejected as an exact duplicate (`id` or `dedup_key` already recorded).
    pub newly_recorded: bool,
    pub fanned_out_ticket_ids: Vec<String>,
    pub resumed_ticket_ids: Vec<String>,
    pub queued_for_eval_threads: Vec<String>,
}

/// Durable side-effect row in `dsh_effect` (`assessment`, `launch`, `delivery`, `relay`, `notice`, `reply`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshEffectRow {
    pub kind: String,
    pub effect_key: String,
    pub payload_json: String,
    pub seq: i64,
    pub generation: i64,
    pub attempts: u32,
    pub last_error: String,
    pub due_ms: i64,
    pub since_iso: String,
}

/// Delivery status of an outbound channel message in `dsh_outbox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxReplyStatus {
    Pending,
    Sent,
    Dropped,
}

impl OutboxReplyStatus {
    pub fn code(&self) -> &'static str {
        match self {
            OutboxReplyStatus::Pending => "pending",
            OutboxReplyStatus::Sent => "sent",
            OutboxReplyStatus::Dropped => "dropped",
        }
    }
}

/// How soon an outbound message must reach the owner (always-on spec, step 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    /// Next dispatcher tick: anything the owner must act on.
    #[default]
    Immediate,
    /// Grouped with other updates of the same channel into one digest.
    Digest,
}

/// Outbound reply receipt persisted in `dsh_outbox`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshOutboundReceipt {
    pub id: String,
    pub ticket_id: Option<String>,
    pub channel: DshChannelRef,
    pub text: String,
    pub status: OutboxReplyStatus,
    pub dropped_reason: Option<String>,
    pub created_ms: i64,
    /// Rows written before step 9 have none and count as immediate.
    #[serde(default)]
    pub urgency: Urgency,
}

/// Hit returned by `FTS5` BM25 full-text search across the domain store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DshFtsHit {
    pub doc_kind: String,
    pub doc_id: String,
    pub thread_key: String,
    pub title_or_actor: String,
    pub snippet: String,
    pub bm25_score: f64,
}

/// SQLite storage specification for a distilled post-ticket lesson (`dsh_distilled_lesson`).
pub struct DistilledLessonRowSpec<'a> {
    pub lesson_id: &'a str,
    pub source_ticket_id: &'a str,
    pub skill_tag: &'a str,
    pub domain_scope: &'a str,
    pub status: &'a str,
    pub baseline_rounds: usize,
    pub candidate_rounds: usize,
    pub baseline_tokens: u64,
    pub candidate_tokens: u64,
    pub verify_exit_code: i32,
    pub vskill_id: u16,
    pub fts_title: &'a str,
    pub fts_verified_body: Option<&'a str>,
    pub created_ms: i64,
    pub value_json: &'a str,
}

/// High-level summary of durable `Rust-DSH` store metrics exposed on `GET /api/v1/dsh/overview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DshStoreOverview {
    pub db_path: String,
    pub schema_version: u32,
    pub total_triggers: usize,
    pub active_threads: usize,
    pub open_tickets: usize,
    pub active_tickets: usize,
    pub pending_effects: usize,
    pub pending_outbox_replies: usize,
    pub persisted_chat_turns: usize,
}

/// SQLite WAL + FTS5 Durable Domain Store (`Rust-DSH` Spine).
pub struct DshDomainStore {
    db_path: PathBuf,
    conn: Connection,
    savepoint_depth: usize,
    next_effect_seq: i64,
}

impl DshDomainStore {
    /// Open or initialize the SQLite WAL + FTS5 store at `db_path`, validating schema version.
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, String> {
        let path_buf = db_path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!(
                        "Failed to create directory `{}`: {}",
                        parent.display(),
                        e
                    )
                })?;
            }
        }

        let conn = Connection::open(&path_buf).map_err(|e| {
            format!(
                "Failed to open SQLite store `{}`: {}",
                path_buf.display(),
                e
            )
        })?;

        conn.busy_timeout(std::time::Duration::from_millis(5_000))
            .map_err(|e| format!("Failed setting SQLite busy_timeout: {}", e))?;

        let existing_ver: Option<u32> = match conn.query_row(
            "SELECT value FROM kv WHERE key = 'store:schema_version'",
            [],
            |r| r.get::<_, String>(0),
        ) {
            Ok(s) => s.parse::<u32>().ok(),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(rusqlite::Error::SqliteFailure(_, Some(ref msg)))
                if msg.contains("no such table: kv") =>
            {
                None
            }
            Err(e) => return Err(format!("Failed reading schema version: {}", e)),
        };

        if let Some(v) = existing_ver {
            if v > DSH_STORE_SCHEMA_VERSION {
                return Err(format!(
                    "Unsupported Rust-DSH database schema version {} (max supported: {})",
                    v, DSH_STORE_SCHEMA_VERSION
                ));
            }
        }

        let fts_and_distiller_ready: bool = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM sqlite_master WHERE name IN ('dsh_search_fts', 'dsh_distilled_lesson', 'dsh_memory_origin', 'memory_grants')) = 4",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false);

        if existing_ver == Some(DSH_STORE_SCHEMA_VERSION) && fts_and_distiller_ready {
            conn.execute_batch(
                "PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;",
            )
            .map_err(|e| format!("Failed setting SQLite session pragmas: {}", e))?;

            let max_seq: i64 = conn
                .query_row(
                    "SELECT IFNULL(MAX(seq), 0) FROM dsh_effect",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);

            return Ok(Self {
                db_path: path_buf,
                conn,
                savepoint_depth: 0,
                next_effect_seq: max_seq,
            });
        }

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS kv (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )
        .map_err(|e| format!("Failed to initialize SQLite WAL pragmas: {}", e))?;

        let mut store = Self {
            db_path: path_buf,
            conn,
            savepoint_depth: 0,
            next_effect_seq: 0,
        };

        store.atomic(|s| {
            s.conn
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS dsh_trigger (
                         id TEXT PRIMARY KEY,
                         dedup_key TEXT NOT NULL UNIQUE,
                         source TEXT NOT NULL,
                         primary_thread TEXT NOT NULL,
                         actor_id TEXT NOT NULL,
                         human INTEGER NOT NULL,
                         addressed TEXT,
                         at_ms INTEGER NOT NULL,
                         text TEXT NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_trigger_at ON dsh_trigger(at_ms DESC);
                     CREATE INDEX IF NOT EXISTS idx_dsh_trigger_thread ON dsh_trigger(primary_thread, at_ms DESC);

                     CREATE TABLE IF NOT EXISTS dsh_thread (
                         thread_key TEXT PRIMARY KEY,
                         source TEXT NOT NULL,
                         active INTEGER NOT NULL DEFAULT 0,
                         subscribed_count INTEGER NOT NULL DEFAULT 0,
                         updated_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_thread_active
                         ON dsh_thread(active) WHERE active = 1;

                     CREATE TABLE IF NOT EXISTS dsh_decision (
                         id TEXT PRIMARY KEY,
                         thread_key TEXT NOT NULL,
                         kind TEXT NOT NULL,
                         at_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_decision_thread ON dsh_decision(thread_key);

                     CREATE TABLE IF NOT EXISTS dsh_ticket (
                         id TEXT PRIMARY KEY,
                         thread_key TEXT NOT NULL,
                         title TEXT NOT NULL,
                         is_open INTEGER NOT NULL DEFAULT 1,
                         is_active INTEGER NOT NULL DEFAULT 1,
                         lease_owner TEXT,
                         lease_expires_ms INTEGER,
                         updated_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_ticket_open
                         ON dsh_ticket(is_open, updated_ms DESC) WHERE is_open = 1;
                     CREATE INDEX IF NOT EXISTS idx_dsh_ticket_active
                         ON dsh_ticket(is_active, updated_ms DESC) WHERE is_active = 1;

                     CREATE TABLE IF NOT EXISTS dsh_effect (
                         kind TEXT NOT NULL,
                         effect_key TEXT NOT NULL,
                         payload_json TEXT NOT NULL,
                         seq INTEGER NOT NULL,
                         generation INTEGER NOT NULL DEFAULT 0,
                         attempts INTEGER NOT NULL DEFAULT 0,
                         last_error TEXT NOT NULL DEFAULT '',
                         due_ms INTEGER NOT NULL,
                         since_iso TEXT NOT NULL,
                         PRIMARY KEY (kind, effect_key)
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_effect_due
                         ON dsh_effect(kind, due_ms, seq);

                     CREATE TABLE IF NOT EXISTS dsh_outbox (
                         id TEXT PRIMARY KEY,
                         ticket_id TEXT,
                         channel_thread TEXT NOT NULL,
                         status TEXT NOT NULL,
                         dropped_reason TEXT,
                         created_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_outbox_pending
                         ON dsh_outbox(channel_thread, created_ms ASC) WHERE status = 'pending';

                     CREATE TABLE IF NOT EXISTS dsh_chat_turn (
                         turn_id INTEGER PRIMARY KEY,
                         thread_key TEXT NOT NULL,
                         ticket_id TEXT,
                         user_message TEXT NOT NULL,
                         vivy_reply TEXT NOT NULL,
                         intent_kind TEXT NOT NULL,
                         builder_code TEXT NOT NULL,
                         critic_code TEXT NOT NULL,
                         stage_gate TEXT NOT NULL,
                         tribunal_score_bp INTEGER NOT NULL,
                         actions_summary TEXT NOT NULL,
                         upstream_provider TEXT NOT NULL,
                         latency_ms INTEGER NOT NULL,
                         created_ms INTEGER NOT NULL
                     );

                     CREATE TABLE IF NOT EXISTS dsh_trajectory_trace (
                         ticket_id TEXT PRIMARY KEY,
                         assignment_id TEXT NOT NULL,
                         scope TEXT NOT NULL,
                         rounds_executed INTEGER NOT NULL,
                         verified_receipts_count INTEGER NOT NULL,
                         total_tokens INTEGER NOT NULL,
                         distilled INTEGER NOT NULL DEFAULT 0,
                         created_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_traj_undistilled
                         ON dsh_trajectory_trace(distilled, created_ms ASC) WHERE distilled = 0;

                     CREATE TABLE IF NOT EXISTS dsh_distilled_lesson (
                         lesson_id TEXT PRIMARY KEY,
                         source_ticket_id TEXT NOT NULL,
                         skill_tag TEXT NOT NULL UNIQUE,
                         domain_scope TEXT NOT NULL,
                         status TEXT NOT NULL,
                         baseline_rounds INTEGER NOT NULL,
                         candidate_rounds INTEGER NOT NULL,
                         baseline_tokens INTEGER NOT NULL,
                         candidate_tokens INTEGER NOT NULL,
                         verify_exit_code INTEGER NOT NULL,
                         vskill_id INTEGER NOT NULL,
                         created_ms INTEGER NOT NULL,
                         value_json TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_dsh_lesson_status
                         ON dsh_distilled_lesson(status, created_ms DESC);

                     CREATE VIRTUAL TABLE IF NOT EXISTS dsh_search_fts USING fts5(
                         doc_kind,
                         doc_id UNINDEXED,
                         thread_key UNINDEXED,
                         title_or_actor,
                         body_text
                     );

                     CREATE TABLE IF NOT EXISTS dsh_memory_origin (
                         doc_kind TEXT NOT NULL,
                         doc_id TEXT NOT NULL,
                         origin TEXT NOT NULL,
                         task_id TEXT,
                         created_ms INTEGER NOT NULL,
                         PRIMARY KEY (doc_kind, doc_id)
                     );

                     CREATE TABLE IF NOT EXISTS memory_grants (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         grantee TEXT NOT NULL,
                         scope_kind TEXT NOT NULL CHECK (scope_kind IN ('task', 'topic', 'all')),
                         scope_value TEXT NOT NULL DEFAULT '',
                         granted_ms INTEGER NOT NULL,
                         revoked_ms INTEGER
                     );
                     CREATE INDEX IF NOT EXISTS idx_memory_grants_active
                         ON memory_grants(grantee) WHERE revoked_ms IS NULL;",
                )
                .map_err(|e| format!("Failed creating Rust-DSH tables: {}", e))?;

            s.conn
                .execute(
                    "INSERT INTO kv (key, value) VALUES ('store:schema_version', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![DSH_STORE_SCHEMA_VERSION.to_string()],
                )
                .map_err(|e| format!("Failed setting schema_version: {}", e))?;
            Ok(())
        })?;

        let max_seq: i64 = store
            .conn
            .query_row(
                "SELECT IFNULL(MAX(seq), 0) FROM dsh_effect",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        store.next_effect_seq = max_seq;

        Ok(store)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Nested `SAVEPOINT` atomic transaction (direct port of DSH `Store.atomic()`).
    /// Rolls back cleanly on `Err` without poisoning outer transactions.
    pub fn atomic<T, F>(&mut self, op: F) -> Result<T, String>
    where
        F: FnOnce(&mut Self) -> Result<T, String>,
    {
        // The outermost level takes the write lock up front (`BEGIN IMMEDIATE`, waiting through
        // busy_timeout). A deferred transaction that reads first and writes later fails at once
        // as locked when another connection (a worker thread) wrote in between.
        if self.savepoint_depth == 0 && self.conn.is_autocommit() {
            self.conn
                .execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| format!("BEGIN IMMEDIATE failed: {}", e))?;
            self.savepoint_depth += 1;
            let res = op(self);
            self.savepoint_depth -= 1;
            return match res {
                Ok(val) => {
                    if let Err(e) = self.conn.execute_batch("COMMIT;") {
                        let _ = self.conn.execute_batch("ROLLBACK;");
                        return Err(format!("COMMIT failed: {}", e));
                    }
                    Ok(val)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK;");
                    Err(err)
                }
            };
        }

        let level = self.savepoint_depth;
        self.savepoint_depth += 1;
        let sp_name = format!("dsh_atomic_{}", level);
        if let Err(e) = self.conn.execute_batch(&format!("SAVEPOINT {};", sp_name)) {
            self.savepoint_depth -= 1;
            return Err(format!("SAVEPOINT {} failed: {}", sp_name, e));
        }

        let res = op(self);
        self.savepoint_depth -= 1;

        match res {
            Ok(val) => {
                self.conn
                    .execute_batch(&format!("RELEASE {};", sp_name))
                    .map_err(|e| format!("RELEASE {} failed: {}", sp_name, e))?;
                Ok(val)
            }
            Err(err) => {
                let _ = self
                    .conn
                    .execute_batch(&format!("ROLLBACK TO {}; RELEASE {};", sp_name, sp_name));
                Err(err)
            }
        }
    }

    // -------------------------------------------------------------------------
    // 1. Typed KV Store
    // -------------------------------------------------------------------------

    pub fn set_kv<V: Serialize>(&self, key: &str, value: &V) -> Result<(), String> {
        let raw = serde_json::to_string(value).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO kv (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, raw],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_kv<V: for<'de> Deserialize<'de>>(&self, key: &str) -> Result<Option<V>, String> {
        let raw_opt: Option<String> = self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        match raw_opt {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    // -------------------------------------------------------------------------
    // 2. Triggers, Threads, Subscription Fan-out & Ended-Ticket Resume
    // -------------------------------------------------------------------------

    pub fn index_fts_document(
        &self,
        doc_kind: &str,
        doc_id: &str,
        thread_key: &str,
        title_or_actor: &str,
        body_text: &str,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM dsh_search_fts WHERE doc_kind = ?1 AND doc_id = ?2",
                params![doc_kind, doc_id],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO dsh_search_fts (doc_kind, doc_id, thread_key, title_or_actor, body_text)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![doc_kind, doc_id, thread_key, title_or_actor, body_text],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Ingest an immutable `DshTrigger` atomically:
    /// - Deduplicates strictly by `id` and `dedup_key` (`Ok(newly_recorded = false)` if already ingested).
    /// - Ensures every `Thread` on `trigger.threads` exists and updates `last_at_ms`.
    /// - Performs **DSH Subscription Fan-out**:
    ///   - Live subscribed tickets receive the trigger immediately in `inputs` + `undelivered_input_ids` + `"delivery"` effect!
    ///   - Ended tickets (not stopped by a human!) subscribed on a non-context-only thread automatically **resume** (`ended = None`)
    ///     when `trigger.human == true`, keeping their original `Mandate` without needing a new Eval!
    /// - If no subscribed ticket took ownership of a human message (or for non-human triggers), queues `trigger.id` into
    ///   the primary `Thread`'s `pending_trigger_ids` and enqueues an `"assessment"` effect!
    pub fn ingest_trigger_and_route(
        &mut self,
        trigger: &DshTrigger,
    ) -> Result<TriggerIngestOutcome, String> {
        let primary_thread = trigger
            .threads
            .first()
            .map(|t| t.thread_key())
            .unwrap_or_else(|| format!("{}:default", trigger.source));
        let trig_json = serde_json::to_string(trigger).map_err(|e| e.to_string())?;

        self.atomic(|s| {
            let inserted = s
                .conn
                .execute(
                    "INSERT OR IGNORE INTO dsh_trigger
                     (id, dedup_key, source, primary_thread, actor_id, human, addressed, at_ms, text, value_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        trigger.id,
                        trigger.dedup_key,
                        trigger.source,
                        primary_thread,
                        trigger.actor.id,
                        if trigger.human { 1 } else { 0 },
                        trigger.addressed,
                        trigger.at_ms,
                        trigger.text,
                        trig_json
                    ],
                )
                .map_err(|e| format!("Failed inserting dsh_trigger: {}", e))?;

            if inserted == 0 {
                return Ok(TriggerIngestOutcome {
                    newly_recorded: false,
                    fanned_out_ticket_ids: Vec::new(),
                    resumed_ticket_ids: Vec::new(),
                    queued_for_eval_threads: Vec::new(),
                });
            }

            s.index_fts_document(
                "trigger",
                &trigger.id,
                &primary_thread,
                &format!("{}:{}", trigger.actor.source, trigger.actor.id),
                &trigger.text,
            )?;
            if trigger.human {
                s.tag_memory_origin("trigger", &trigger.id, "human", None)?;
            }

            let mut fanned_out_ticket_ids = Vec::new();
            let mut resumed_ticket_ids = Vec::new();
            let mut queued_for_eval_threads = Vec::new();
            let mut owned_by_subscribed_ticket = false;

            let thread_refs = if trigger.threads.is_empty() {
                vec![DshThreadRef {
                    source: trigger.source.clone(),
                    id: "default".to_string(),
                }]
            } else {
                trigger.threads.clone()
            };

            for (idx, tref) in thread_refs.iter().enumerate() {
                let tkey = tref.thread_key();
                let mut thread = s.get_thread(&tkey)?.unwrap_or_else(|| DshThread {
                    key: tkey.clone(),
                    thread_ref: tref.clone(),
                    created_ms: trigger.at_ms,
                    last_at_ms: trigger.at_ms,
                    subscriptions: Vec::new(),
                    context_only_tickets: Vec::new(),
                    correlated_threads: Vec::new(),
                    pending_trigger_ids: Vec::new(),
                    evaluating_eval_id: None,
                    label: None,
                });
                thread.last_at_ms = thread.last_at_ms.max(trigger.at_ms);

                // Subscription Fan-out to subscribed Tickets on this Thread
                for sub_ticket_id in thread.subscriptions.clone() {
                    // Synchronous CEO Chat turn audit records (`TKT_TURN_*`) are historical logs,
                    // never background worker tickets that should auto-reopen on future chat messages!
                    if sub_ticket_id.starts_with("TKT_TURN_") {
                        continue;
                    }
                    let is_context_only = thread.context_only_tickets.contains(&sub_ticket_id);
                    if let Some(mut ticket) = s.get_ticket(&sub_ticket_id)? {
                        let human_stopped = ticket
                            .ended
                            .as_ref()
                            .map(|e| e.by == "human")
                            .unwrap_or(false);
                        if human_stopped {
                            continue;
                        }

                        if ticket.is_open() {
                            let inp_id = format!("inp_{}_{}", ticket.id, trigger.id);
                            ticket.inputs.push(DshTicketInput {
                                id: inp_id.clone(),
                                kind: "trigger".to_string(),
                                trigger_id: Some(trigger.id.clone()),
                                human: trigger.human,
                                context_only: is_context_only,
                                text: trigger.text.clone(),
                                at_ms: trigger.at_ms,
                            });
                            ticket.undelivered_input_ids.push(inp_id);
                            let needs_resume_launch = trigger.human
                                && !is_context_only
                                && !ticket.has_pending_or_running_assignment();
                            let mut resume_asg_opt = None;
                            if needs_resume_launch {
                                let resume_asg_id = format!(
                                    "asg_{}_resume_{}",
                                    ticket.id,
                                    ticket.assignments.len() + 1
                                );
                                ticket.assignments.push(DshAssignment {
                                    id: resume_asg_id.clone(),
                                    state: DshAssignmentState::Pending,
                                    worker_slot: None,
                                    created_ms: trigger.at_ms,
                                    started_ms: None,
                                    ended_ms: None,
                                    ended_reason: None,
                                    report: None,
                                });
                                resume_asg_opt = Some(resume_asg_id);
                            }
                            ticket.updated_ms = trigger.at_ms;
                            s.save_ticket(&ticket)?;
                            if let Some(resume_asg_id) = resume_asg_opt {
                                s.enqueue_effect(
                                    "launch",
                                    &resume_asg_id,
                                    &format!(
                                        "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\",\"resumedFromBlocked\":true}}",
                                        ticket.id, resume_asg_id
                                    ),
                                    trigger.at_ms,
                                )?;
                                if !resumed_ticket_ids.contains(&ticket.id) {
                                    resumed_ticket_ids.push(ticket.id.clone());
                                }
                            } else {
                                s.enqueue_effect(
                                    "delivery",
                                    &ticket.id,
                                    &format!("{{\"ticketId\":\"{}\"}}", ticket.id),
                                    trigger.at_ms,
                                )?;
                            }
                            if !fanned_out_ticket_ids.contains(&ticket.id) {
                                fanned_out_ticket_ids.push(ticket.id.clone());
                            }
                            if trigger.human && !is_context_only {
                                owned_by_subscribed_ticket = true;
                            }
                        } else if trigger.human && !is_context_only {
                            // Ended ticket (not stopped by human) resumes under its unchanged Mandate!
                            ticket.ended = None;
                            let inp_id = format!("inp_resume_{}_{}", ticket.id, trigger.id);
                            ticket.inputs.push(DshTicketInput {
                                id: inp_id.clone(),
                                kind: "resumed".to_string(),
                                trigger_id: Some(trigger.id.clone()),
                                human: true,
                                context_only: false,
                                text: trigger.text.clone(),
                                at_ms: trigger.at_ms,
                            });
                            ticket.undelivered_input_ids.push(inp_id);
                            let retry_asg_id =
                                format!("asg_{}_{}", ticket.id, ticket.assignments.len() + 1);
                            ticket.assignments.push(DshAssignment {
                                id: retry_asg_id.clone(),
                                state: DshAssignmentState::Pending,
                                worker_slot: None,
                                created_ms: trigger.at_ms,
                                started_ms: None,
                                ended_ms: None,
                                ended_reason: None,
                                report: None,
                            });
                            ticket.updated_ms = trigger.at_ms;
                            s.save_ticket(&ticket)?;
                            s.enqueue_effect(
                                "launch",
                                &retry_asg_id,
                                &format!(
                                    "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\"}}",
                                    ticket.id, retry_asg_id
                                ),
                                trigger.at_ms,
                            )?;
                            resumed_ticket_ids.push(ticket.id.clone());
                            owned_by_subscribed_ticket = true;
                        }
                    }
                }

                // Primary thread queues for Eval when not already owned by a live/resumed human subscription
                if idx == 0 && !owned_by_subscribed_ticket {
                    if !thread.pending_trigger_ids.contains(&trigger.id) {
                        thread.pending_trigger_ids.push(trigger.id.clone());
                    }
                    s.enqueue_effect(
                        "assessment",
                        &tkey,
                        &format!("{{\"threadKey\":\"{}\",\"triggerId\":\"{}\"}}", tkey, trigger.id),
                        trigger.at_ms,
                    )?;
                    queued_for_eval_threads.push(tkey.clone());
                }

                s.save_thread(&thread)?;
            }

            Ok(TriggerIngestOutcome {
                newly_recorded: true,
                fanned_out_ticket_ids,
                resumed_ticket_ids,
                queued_for_eval_threads,
            })
        })
    }

    pub fn get_trigger(&self, id: &str) -> Result<Option<DshTrigger>, String> {
        let raw_opt: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM dsh_trigger WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match raw_opt {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    pub fn get_thread(&self, thread_key: &str) -> Result<Option<DshThread>, String> {
        let raw_opt: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM dsh_thread WHERE thread_key = ?1",
                params![thread_key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match raw_opt {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    pub fn save_thread(&self, thread: &DshThread) -> Result<(), String> {
        let raw = serde_json::to_string(thread).map_err(|e| e.to_string())?;
        let active_int = if thread.is_active() { 1 } else { 0 };
        self.conn
            .execute(
                "INSERT INTO dsh_thread (thread_key, source, active, subscribed_count, updated_ms, value_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(thread_key) DO UPDATE SET
                     active = excluded.active,
                     subscribed_count = excluded.subscribed_count,
                     updated_ms = excluded.updated_ms,
                     value_json = excluded.value_json",
                params![
                    thread.key,
                    thread.thread_ref.source,
                    active_int,
                    thread.subscriptions.len() as i64,
                    thread.last_at_ms,
                    raw
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 3. Decisions, Tickets, Assignments & Crash Lease Recovery
    // -------------------------------------------------------------------------

    /// Accept a batch of Triggers on `thread_key` with a `DshMandate`, creating a subscribed `DshTicket`
    /// and its initial `Pending` `DshAssignment`, plus queueing `"launch"` in `dsh_effect`.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_ticket_from_eval(
        &mut self,
        ticket_id: &str,
        thread_key: &str,
        title: &str,
        trigger_ids: Vec<String>,
        mandate: DshMandate,
        channels: Vec<DshChannelRef>,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.accept_ticket_with_brain(
            ticket_id,
            thread_key,
            title,
            trigger_ids,
            mandate,
            channels,
            None,
            now_ms,
        )
    }

    /// [`Self::accept_ticket_from_eval`] with the owner's brain choice stored on the ticket,
    /// in the same transaction that queues its `"launch"` effect.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_ticket_with_brain(
        &mut self,
        ticket_id: &str,
        thread_key: &str,
        title: &str,
        trigger_ids: Vec<String>,
        mandate: DshMandate,
        channels: Vec<DshChannelRef>,
        brain: Option<crate::brain_router::TaskBrain>,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.accept_ticket_with_brain_and_contract(
            ticket_id, thread_key, title, trigger_ids, mandate, channels, brain, None, now_ms,
        )
    }

    /// [`Self::accept_ticket_with_brain`] with a validated task contract stored on the ticket in
    /// the SAME transaction that creates it, so no worker can start before the contract exists.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_ticket_with_brain_and_contract(
        &mut self,
        ticket_id: &str,
        thread_key: &str,
        title: &str,
        trigger_ids: Vec<String>,
        mandate: DshMandate,
        channels: Vec<DshChannelRef>,
        brain: Option<crate::brain_router::TaskBrain>,
        contract: Option<crate::task_contract::ValidatedContract>,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        let contract = contract.map(crate::task_contract::ValidatedContract::into_inner);
        self.atomic(|s| {
            let decision_id = format!("dec_{}", ticket_id);
            let decision = DshDecision {
                id: decision_id.clone(),
                thread_key: thread_key.to_string(),
                trigger_ids: trigger_ids.clone(),
                policy_version: mandate.policy_version.clone(),
                at_ms: now_ms,
                kind: DshDecisionKind::Accept,
                reason_code: "accepted_by_eval".to_string(),
                ticket_id: Some(ticket_id.to_string()),
                mandate: Some(mandate.clone()),
            };
            let dec_json = serde_json::to_string(&decision).map_err(|e| e.to_string())?;
            s.conn
                .execute(
                    "INSERT INTO dsh_decision (id, thread_key, kind, at_ms, value_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET value_json = excluded.value_json",
                    params![
                        decision.id,
                        decision.thread_key,
                        decision.kind.code(),
                        decision.at_ms,
                        dec_json
                    ],
                )
                .map_err(|e| e.to_string())?;

            let mut initial_inputs = Vec::new();
            for trig_id in &trigger_ids {
                if let Some(trig) = s.get_trigger(trig_id)? {
                    initial_inputs.push(DshTicketInput {
                        id: format!("inp_init_{}_{}", ticket_id, trig.id),
                        kind: "trigger".to_string(),
                        trigger_id: Some(trig.id),
                        human: trig.human,
                        context_only: false,
                        text: trig.text,
                        at_ms: trig.at_ms,
                    });
                }
            }

            let asg_id = format!("asg_{}_1", ticket_id);
            let ticket = DshTicket {
                id: ticket_id.to_string(),
                primary_thread_key: thread_key.to_string(),
                title: title.to_string(),
                decision_id,
                mandate,
                channels,
                ended: None,
                assignments: vec![DshAssignment {
                    id: asg_id.clone(),
                    state: DshAssignmentState::Pending,
                    worker_slot: None,
                    created_ms: now_ms,
                    started_ms: None,
                    ended_ms: None,
                    ended_reason: None,
                    report: None,
                }],
                inputs: initial_inputs,
                undelivered_input_ids: Vec::new(),
                worktree_dir: None,
                lease_owner: None,
                lease_expires_ms: None,
                created_ms: now_ms,
                updated_ms: now_ms,
                brain,
                contract: contract.clone(),
            };
            s.save_ticket(&ticket)?;

            let (src_part, id_part) = thread_key
                .split_once(':')
                .unwrap_or(("web", thread_key));
            let mut thread = s.get_thread(thread_key)?.unwrap_or_else(|| DshThread {
                key: thread_key.to_string(),
                thread_ref: DshThreadRef {
                    source: src_part.to_string(),
                    id: id_part.to_string(),
                },
                created_ms: now_ms,
                last_at_ms: now_ms,
                subscriptions: Vec::new(),
                context_only_tickets: Vec::new(),
                correlated_threads: Vec::new(),
                pending_trigger_ids: Vec::new(),
                evaluating_eval_id: None,
                label: None,
            });
            thread
                .pending_trigger_ids
                .retain(|tid| !trigger_ids.contains(tid));
            thread.evaluating_eval_id = None;
            if !thread.subscriptions.contains(&ticket.id) {
                thread.subscriptions.push(ticket.id.clone());
            }
            thread.last_at_ms = thread.last_at_ms.max(now_ms);
            s.save_thread(&thread)?;

            s.enqueue_effect(
                "launch",
                &asg_id,
                &format!(
                    "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\"}}",
                    ticket.id, asg_id
                ),
                now_ms,
            )?;

            Ok(ticket)
        })
    }

    pub fn save_ticket(&self, ticket: &DshTicket) -> Result<(), String> {
        let raw = serde_json::to_string(ticket).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO dsh_ticket
                 (id, thread_key, title, is_open, is_active, lease_owner, lease_expires_ms, updated_ms, value_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                     title = excluded.title,
                     is_open = excluded.is_open,
                     is_active = excluded.is_active,
                     lease_owner = excluded.lease_owner,
                     lease_expires_ms = excluded.lease_expires_ms,
                     updated_ms = excluded.updated_ms,
                     value_json = excluded.value_json",
                params![
                    ticket.id,
                    ticket.primary_thread_key,
                    ticket.title,
                    if ticket.is_open() { 1 } else { 0 },
                    if ticket.is_active() { 1 } else { 0 },
                    ticket.lease_owner,
                    ticket.lease_expires_ms,
                    ticket.updated_ms,
                    raw
                ],
            )
            .map_err(|e| e.to_string())?;

        let latest_summary = ticket
            .assignments
            .iter()
            .rev()
            .find_map(|a| a.report.as_ref().map(|r| r.summary.as_str()))
            .unwrap_or("");
        self.index_fts_document(
            "ticket",
            &ticket.id,
            &ticket.primary_thread_key,
            &ticket.title,
            &format!("{} {}", ticket.mandate.scope, latest_summary),
        )?;
        Ok(())
    }

    pub fn get_ticket(&self, ticket_id: &str) -> Result<Option<DshTicket>, String> {
        let raw_opt: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM dsh_ticket WHERE id = ?1",
                params![ticket_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match raw_opt {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    /// Attach a validated task contract to an open ticket that no worker is running
    /// (replaces any earlier one).
    pub fn set_ticket_contract(
        &mut self,
        ticket_id: &str,
        contract: crate::task_contract::ValidatedContract,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;
            if ticket.ended.is_some() {
                return Err(format!(
                    "Ticket `{}` has ended; its contract cannot change",
                    ticket_id
                ));
            }
            if ticket
                .assignments
                .last()
                .is_some_and(|a| a.state == DshAssignmentState::Running)
            {
                return Err(format!(
                    "Ticket `{}`: a worker is running; its contract cannot change now",
                    ticket_id
                ));
            }
            ticket.contract = Some(contract.into_inner());
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    pub fn list_open_tickets(&self) -> Result<Vec<DshTicket>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT value_json FROM dsh_ticket WHERE is_open = 1 ORDER BY updated_ms DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let s = row.map_err(|e| e.to_string())?;
            out.push(serde_json::from_str(&s).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// List open and recently closed tickets ordered by `updated_ms DESC` (for `dsh_ticket_control` & CEO UI).
    pub fn list_recent_tickets(&self, limit: usize) -> Result<Vec<DshTicket>, String> {
        let bounded = limit.clamp(1, 200);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT value_json FROM dsh_ticket ORDER BY updated_ms DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![bounded as i64], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let s = row.map_err(|e| e.to_string())?;
            out.push(serde_json::from_str(&s).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Claim a running worker lease on `ticket_id`'s latest `Pending` assignment.
    pub fn start_ticket_assignment_lease(
        &mut self,
        ticket_id: &str,
        worker_slot: &str,
        worktree_dir: Option<&str>,
        lease_ttl_ms: i64,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;
            if let Some(last) = ticket.assignments.last_mut() {
                last.state = DshAssignmentState::Running;
                last.worker_slot = Some(worker_slot.to_string());
                last.started_ms = Some(now_ms);
            }
            ticket.lease_owner = Some(worker_slot.to_string());
            ticket.lease_expires_ms = Some(now_ms + lease_ttl_ms);
            if let Some(wt) = worktree_dir {
                ticket.worktree_dir = Some(wt.to_string());
            }
            ticket.undelivered_input_ids.clear();
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    /// Complete a running assignment with a structured `DshAssignmentReport`, optionally closing the `Ticket`.
    pub fn complete_ticket_assignment(
        &mut self,
        ticket_id: &str,
        report: DshAssignmentReport,
        close_outcome: Option<(&str, &str)>,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;
            if let Some(last) = ticket.assignments.last_mut() {
                last.state = DshAssignmentState::Ended;
                last.ended_ms = Some(now_ms);
                last.ended_reason = Some(format!("{:?}", report.state).to_lowercase());
                last.report = Some(report);
            }
            ticket.lease_owner = None;
            ticket.lease_expires_ms = None;
            if let Some((by, outcome)) = close_outcome {
                ticket.ended = Some(DshTicketEnd {
                    at_ms: now_ms,
                    by: by.to_string(),
                    outcome: outcome.to_string(),
                    reason: None,
                });
            }
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    /// Permanent worker failure (non-transient upstream error, or retries used up): ends the
    /// assignment with `report` and closes the ticket as `worker / dropped` with `reason`, in one
    /// transaction, so the ticket no longer reads as open and its task can be assigned again.
    pub fn fail_ticket_permanently(
        &mut self,
        ticket_id: &str,
        report: DshAssignmentReport,
        reason: &str,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket =
                s.complete_ticket_assignment(ticket_id, report, Some(("worker", "dropped")), now_ms)?;
            if let Some(end) = ticket.ended.as_mut() {
                end.reason = Some(reason.trim().to_string());
            }
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    /// Crash & Lease-Expiry Recovery on Startup (`interrupted -> retry`):
    /// Finds all open tickets whose latest assignment was left `Running` (or expired lease),
    /// marks that assignment `Interrupted`, appends a fresh `Pending` retry assignment,
    /// and enqueues `"launch"` in `dsh_effect` so zero in-flight missions are lost!
    pub fn recover_interrupted_tickets_on_startup(
        &mut self,
        now_ms: i64,
    ) -> Result<Vec<String>, String> {
        self.recover_tickets_where(now_ms, |ticket| match ticket.assignments.last() {
            Some(last) if last.state == DshAssignmentState::Running => true,
            _ => ticket.lease_expires_ms.map(|exp| exp <= now_ms).unwrap_or(false),
        })
    }

    /// Step 11, while the daemon runs: a `Running` assignment whose lease expired lost its
    /// worker (crashed, killed or hung without heartbeat). It is marked `Interrupted` and a
    /// fresh retry is queued; a live worker keeps its lease fresh and is never touched.
    pub fn recover_expired_leases(&mut self, now_ms: i64) -> Result<Vec<String>, String> {
        self.recover_expired_leases_except(now_ms, &[])
    }

    /// [`Self::recover_expired_leases`], leaving alone tickets whose worker thread is known to
    /// be alive in this process (`live`).
    pub fn recover_expired_leases_except(
        &mut self,
        now_ms: i64,
        live: &[String],
    ) -> Result<Vec<String>, String> {
        self.recover_tickets_where(now_ms, |ticket| {
            !live.contains(&ticket.id)
                && matches!(ticket.assignments.last(), Some(last) if last.state == DshAssignmentState::Running)
                && ticket.lease_expires_ms.is_some_and(|exp| exp <= now_ms)
        })
    }

    /// Step 11: extend the lease of a running ticket while `owner` (a per-run token) still
    /// holds it, even if the renew comes late (suspend, clock jump, busy database): recovery
    /// clears the owner, so a matching owner means the run was not recovered.
    /// `false` means the lease was lost (recovered, or the ticket moved on).
    pub fn renew_ticket_lease(
        &mut self,
        ticket_id: &str,
        owner: &str,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        self.atomic(|s| {
            let Some(mut ticket) = s.get_ticket(ticket_id)? else {
                return Ok(false);
            };
            let running = matches!(ticket.assignments.last(), Some(a) if a.state == DshAssignmentState::Running);
            let held = ticket.lease_owner.as_deref() == Some(owner);
            if !(running && held) {
                return Ok(false);
            }
            ticket.lease_expires_ms = Some(now_ms + ttl_ms);
            s.save_ticket(&ticket)?;
            Ok(true)
        })
    }

    fn recover_tickets_where<F>(&mut self, now_ms: i64, needs_recovery: F) -> Result<Vec<String>, String>
    where
        F: Fn(&DshTicket) -> bool,
    {
        self.atomic(|s| {
            let open_tickets = s.list_open_tickets()?;
            let mut recovered_ids = Vec::new();

            for mut ticket in open_tickets {
                if !needs_recovery(&ticket) {
                    continue;
                }

                if let Some(last) = ticket.assignments.last_mut() {
                    if last.state == DshAssignmentState::Running {
                        last.state = DshAssignmentState::Interrupted;
                        last.ended_ms = Some(now_ms);
                        last.ended_reason =
                            Some("host_restart_or_lease_expired".to_string());
                    }
                }
                ticket.lease_owner = None;
                ticket.lease_expires_ms = None;

                let retry_id = format!(
                    "asg_{}_retry_{}",
                    ticket.id,
                    ticket.assignments.len() + 1
                );
                ticket.assignments.push(DshAssignment {
                    id: retry_id.clone(),
                    state: DshAssignmentState::Pending,
                    worker_slot: None,
                    created_ms: now_ms,
                    started_ms: None,
                    ended_ms: None,
                    ended_reason: None,
                    report: None,
                });
                ticket.updated_ms = now_ms;
                s.save_ticket(&ticket)?;

                s.enqueue_effect(
                    "launch",
                    &retry_id,
                    &format!(
                        "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\",\"recovered\":true}}",
                        ticket.id, retry_id
                    ),
                    now_ms,
                )?;
                recovered_ids.push(ticket.id.clone());
            }

            Ok(recovered_ids)
        })
    }

    /// Human / Orchestrator `stop_ticket` (`orchestrator_ticket_stop` in DSH `src/app/tools/main.ts`):
    /// Marks any `Pending` / `Running` assignment `Ended("stopped")`, closes the ticket (`by = "human"`, `outcome = "stopped"`),
    /// clears lease fields, and removes any pending `"launch"` or `"delivery"` effects for this ticket.
    pub fn stop_ticket(
        &mut self,
        ticket_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;

            let mut assignment_keys = Vec::new();
            for asg in &mut ticket.assignments {
                assignment_keys.push(asg.id.clone());
                if matches!(
                    asg.state,
                    DshAssignmentState::Pending | DshAssignmentState::Running
                ) {
                    asg.state = DshAssignmentState::Ended;
                    asg.ended_ms = Some(now_ms);
                    asg.ended_reason = Some("stopped_by_human".to_string());
                }
            }

            ticket.lease_owner = None;
            ticket.lease_expires_ms = None;
            ticket.undelivered_input_ids.clear();
            ticket.ended = Some(DshTicketEnd {
                at_ms: now_ms,
                by: "human".to_string(),
                outcome: "stopped".to_string(),
                reason: Some(reason.trim().to_string()),
            });
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;

            for asg_key in assignment_keys {
                let _ = s.conn.execute(
                    "DELETE FROM dsh_effect WHERE kind = 'launch' AND effect_key = ?1",
                    params![asg_key],
                );
            }
            let _ = s.conn.execute(
                "DELETE FROM dsh_effect WHERE kind = 'delivery' AND effect_key = ?1",
                params![ticket_id],
            );

            Ok(ticket)
        })
    }

    /// Human / Orchestrator `retry_ticket` (`orchestrator_ticket_retry` in DSH `src/app/tools/main.ts:162`):
    /// Reopens a stopped/failed/closed ticket (or interrupts a stuck assignment), optionally attaches a guidance note,
    /// appends a fresh `Pending` `DshAssignment`, and enqueues `"launch"` in `dsh_effect`.
    pub fn retry_ticket(
        &mut self,
        ticket_id: &str,
        note: Option<&str>,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;

            for asg in &mut ticket.assignments {
                if matches!(
                    asg.state,
                    DshAssignmentState::Pending | DshAssignmentState::Running
                ) {
                    asg.state = DshAssignmentState::Interrupted;
                    asg.ended_ms = Some(now_ms);
                    asg.ended_reason = Some("superseded_by_manual_retry".to_string());
                    let _ = s.conn.execute(
                        "DELETE FROM dsh_effect WHERE kind = 'launch' AND effect_key = ?1",
                        params![asg.id],
                    );
                }
            }

            ticket.ended = None;
            ticket.lease_owner = None;
            ticket.lease_expires_ms = None;

            if let Some(note_str) = note {
                let trimmed = note_str.trim();
                if !trimmed.is_empty() {
                    let inp_id = format!(
                        "inp_retry_note_{}_{}",
                        ticket.id,
                        ticket.inputs.len() + 1
                    );
                    ticket.inputs.push(DshTicketInput {
                        id: inp_id.clone(),
                        kind: "note".to_string(),
                        trigger_id: None,
                        human: true,
                        context_only: false,
                        text: trimmed.to_string(),
                        at_ms: now_ms,
                    });
                    ticket.undelivered_input_ids.push(inp_id);
                }
            }

            let retry_asg_id = format!(
                "asg_{}_retry_{}",
                ticket.id,
                ticket.assignments.len() + 1
            );
            ticket.assignments.push(DshAssignment {
                id: retry_asg_id.clone(),
                state: DshAssignmentState::Pending,
                worker_slot: None,
                created_ms: now_ms,
                started_ms: None,
                ended_ms: None,
                ended_reason: None,
                report: None,
            });
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;

            s.enqueue_effect(
                "launch",
                &retry_asg_id,
                &format!(
                    "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\",\"manualRetry\":true}}",
                    ticket.id, retry_asg_id
                ),
                now_ms,
            )?;

            Ok(ticket)
        })
    }

    /// Human / Orchestrator `attach_ticket_note` (`orchestrator_ticket_note` in DSH `src/app/tools/main.ts:177`):
    /// Appends a context `DshTicketInput` (`kind = "note"`) onto `ticket_id` and records a `"delivery"` effect if open.
    /// Append a context-only human input (e.g. the owner's feedback, step 10). It never
    /// wakes the worker: no delivery effect, not undelivered. Works on closed tickets too.
    pub fn add_context_input(
        &mut self,
        ticket_id: &str,
        kind: &str,
        text: &str,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;
            let inp_id = format!("inp_{}_{}_{}", kind, ticket.id, ticket.inputs.len() + 1);
            ticket.inputs.push(DshTicketInput {
                id: inp_id,
                kind: kind.to_string(),
                trigger_id: None,
                human: true,
                context_only: true,
                text: text.to_string(),
                at_ms: now_ms,
            });
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    pub fn attach_ticket_note(
        &mut self,
        ticket_id: &str,
        note_text: &str,
        actor_id: &str,
        now_ms: i64,
    ) -> Result<DshTicket, String> {
        let trimmed = note_text.trim();
        if trimmed.is_empty() {
            return Err("Note text must not be empty".to_string());
        }
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;

            let inp_id = format!("inp_note_{}_{}", ticket.id, ticket.inputs.len() + 1);
            ticket.inputs.push(DshTicketInput {
                id: inp_id.clone(),
                kind: "note".to_string(),
                trigger_id: None,
                human: true,
                context_only: true,
                text: format!("[Note by {}]: {}", actor_id, trimmed),
                at_ms: now_ms,
            });
            if ticket.is_open() {
                ticket.undelivered_input_ids.push(inp_id);
                s.enqueue_effect(
                    "delivery",
                    &ticket.id,
                    &format!("{{\"ticketId\":\"{}\",\"kind\":\"note\"}}", ticket.id),
                    now_ms,
                )?;
            }
            ticket.updated_ms = now_ms;
            s.save_ticket(&ticket)?;
            Ok(ticket)
        })
    }

    /// Deliver a direct human answer/reply into a `Blocked` / `Waiting` (or open/closed) `DshTicket`:
    /// - Appends `DshTicketInput` (`kind = "human_reply"`, `context_only = false`).
    /// - If no worker assignment is currently `Pending` or `Running`, reopens the ticket if needed,
    ///   appends a fresh `Pending` resume `DshAssignment`, and enqueues `"launch"` in `dsh_effect`
    ///   so `DshAsyncWorkerPool` immediately wakes up in the exact same `git worktree`!
    pub fn reply_to_ticket(
        &mut self,
        ticket_id: &str,
        reply_text: &str,
        actor_id: &str,
        now_ms: i64,
    ) -> Result<(DshTicket, bool), String> {
        self.deliver_reply(ticket_id, reply_text, actor_id, ReplyFrom::Owner, now_ms)
    }

    /// Like [`Self::reply_to_ticket`], for an answer Vivy gave to a blocked worker (D1). The
    /// input is marked `kind = "vivy_reply"`, `human = false`, so it can be counted and is never
    /// mistaken for the owner's word.
    pub fn reply_to_ticket_from_vivy(
        &mut self,
        ticket_id: &str,
        answer_text: &str,
        now_ms: i64,
    ) -> Result<(DshTicket, bool), String> {
        self.deliver_reply(ticket_id, answer_text, "vivy", ReplyFrom::Vivy, now_ms)
    }

    /// Store a corrective delta after a failed audit (step 6) and schedule a resume launch: the
    /// retry starts from a fresh context that carries the delta. `kind = "corrective_delta"`,
    /// `human = false`.
    pub fn add_corrective_delta(
        &mut self,
        ticket_id: &str,
        delta_text: &str,
        now_ms: i64,
    ) -> Result<(DshTicket, bool), String> {
        self.deliver_reply(ticket_id, delta_text, "vivy", ReplyFrom::CorrectiveDelta, now_ms)
    }

    fn deliver_reply(
        &mut self,
        ticket_id: &str,
        reply_text: &str,
        actor_id: &str,
        from: ReplyFrom,
        now_ms: i64,
    ) -> Result<(DshTicket, bool), String> {
        let trimmed = reply_text.trim();
        if trimmed.is_empty() {
            return Err("Reply text must not be empty".to_string());
        }
        self.atomic(|s| {
            let mut ticket = s
                .get_ticket(ticket_id)?
                .ok_or_else(|| format!("Ticket `{}` not found", ticket_id))?;

            let inp_id = format!("inp_reply_{}_{}", ticket.id, ticket.inputs.len() + 1);
            let (kind, text) = match from {
                ReplyFrom::Vivy => (
                    crate::worker_question::VIVY_REPLY_KIND.to_string(),
                    format!("[Vivy Reply]: {}", trimmed),
                ),
                ReplyFrom::CorrectiveDelta => (
                    crate::self_correction::CORRECTIVE_DELTA_KIND.to_string(),
                    trimmed.to_string(),
                ),
                ReplyFrom::Owner => (
                    "human_reply".to_string(),
                    format!("[Human Reply from {}]: {}", actor_id, trimmed),
                ),
            };
            ticket.inputs.push(DshTicketInput {
                id: inp_id.clone(),
                kind,
                trigger_id: None,
                human: from == ReplyFrom::Owner,
                context_only: false,
                text,
                at_ms: now_ms,
            });
            ticket.undelivered_input_ids.push(inp_id);

            let should_launch_resume = !ticket.has_pending_or_running_assignment();
            if should_launch_resume {
                ticket.ended = None;
                ticket.lease_owner = None;
                ticket.lease_expires_ms = None;
                let resume_asg_id = format!(
                    "asg_{}_resume_{}",
                    ticket.id,
                    ticket.assignments.len() + 1
                );
                ticket.assignments.push(DshAssignment {
                    id: resume_asg_id.clone(),
                    state: DshAssignmentState::Pending,
                    worker_slot: None,
                    created_ms: now_ms,
                    started_ms: None,
                    ended_ms: None,
                    ended_reason: None,
                    report: None,
                });
                ticket.updated_ms = now_ms;
                s.save_ticket(&ticket)?;
                s.enqueue_effect(
                    "launch",
                    &resume_asg_id,
                    &format!(
                        "{{\"ticketId\":\"{}\",\"assignmentId\":\"{}\",\"resumedFromHumanReply\":true}}",
                        ticket.id, resume_asg_id
                    ),
                    now_ms,
                )?;
            } else {
                ticket.updated_ms = now_ms;
                s.save_ticket(&ticket)?;
                s.enqueue_effect(
                    "delivery",
                    &ticket.id,
                    &format!("{{\"ticketId\":\"{}\",\"kind\":\"human_reply\"}}", ticket.id),
                    now_ms,
                )?;
            }
            Ok((ticket, should_launch_resume))
        })
    }

    /// Remove any leftover `launch` effect for a synchronous `TKT_TURN_xxxx` audit record.
    pub fn stop_or_clear_completed_turn_effect(&self, effect_key: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM dsh_effect WHERE kind = 'launch' AND effect_key = ?1",
                params![effect_key],
            )
            .map_err(|e| format!("Failed clearing turn launch effect `{}`: {}", effect_key, e))?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 4. Durable `Effects` Queue (`seq` + `generation` CAS, `Later` & Backoff)
    // -------------------------------------------------------------------------

    /// Enqueue or coalesce a durable side effect (`ON CONFLICT(kind, effect_key)` increments `generation`
    /// and resets `attempts = 0`, preserving queue fairness while preventing stale completion deletion).
    pub fn enqueue_effect(
        &mut self,
        kind: &str,
        effect_key: &str,
        payload_json: &str,
        due_ms: i64,
    ) -> Result<i64, String> {
        let db_max_seq: i64 = self
            .conn
            .query_row(
                "SELECT IFNULL(MAX(seq), 0) FROM dsh_effect",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        self.next_effect_seq = self.next_effect_seq.max(db_max_seq) + 1;
        let seq = self.next_effect_seq;
        let since_iso = format!("epoch_ms:{}", due_ms);
        self.conn
            .execute(
                "INSERT INTO dsh_effect
                 (kind, effect_key, payload_json, seq, generation, attempts, last_error, due_ms, since_iso)
                 VALUES (?1, ?2, ?3, ?4, 0, 0, '', ?5, ?6)
                 ON CONFLICT(kind, effect_key) DO UPDATE SET
                     payload_json = excluded.payload_json,
                     generation = dsh_effect.generation + 1,
                     attempts = 0,
                     last_error = '',
                     due_ms = excluded.due_ms",
                params![kind, effect_key, payload_json, seq, due_ms, since_iso],
            )
            .map_err(|e| format!("Failed enqueueing effect `{}:{}`: {}", kind, effect_key, e))?;
        Ok(seq)
    }

    /// Query ready effects of `kind` due at or before `now_ms`.
    /// When `ordered == true`, enforces DSH's strict head-of-line rule: checks the oldest `seq` row first;
    /// if the oldest row is not yet `due_ms <= now_ms`, returns empty so later rows never jump ahead!
    pub fn claim_due_effects(
        &self,
        kind: &str,
        now_ms: i64,
        limit: usize,
        ordered: bool,
    ) -> Result<Vec<DshEffectRow>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if ordered {
            let head_opt: Option<DshEffectRow> = self
                .conn
                .query_row(
                    "SELECT kind, effect_key, payload_json, seq, generation, attempts, last_error, due_ms, since_iso
                     FROM dsh_effect WHERE kind = ?1 ORDER BY seq ASC LIMIT 1",
                    params![kind],
                    |r| {
                        Ok(DshEffectRow {
                            kind: r.get(0)?,
                            effect_key: r.get(1)?,
                            payload_json: r.get(2)?,
                            seq: r.get(3)?,
                            generation: r.get(4)?,
                            attempts: r.get::<_, i64>(5)? as u32,
                            last_error: r.get(6)?,
                            due_ms: r.get(7)?,
                            since_iso: r.get(8)?,
                        })
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            return match head_opt {
                Some(row) if row.due_ms <= now_ms => Ok(vec![row]),
                _ => Ok(Vec::new()),
            };
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT kind, effect_key, payload_json, seq, generation, attempts, last_error, due_ms, since_iso
                 FROM dsh_effect
                 WHERE kind = ?1 AND due_ms <= ?2
                 ORDER BY seq ASC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![kind, now_ms, limit as i64], |r| {
                Ok(DshEffectRow {
                    kind: r.get(0)?,
                    effect_key: r.get(1)?,
                    payload_json: r.get(2)?,
                    seq: r.get(3)?,
                    generation: r.get(4)?,
                    attempts: r.get::<_, i64>(5)? as u32,
                    last_error: r.get(6)?,
                    due_ms: r.get(7)?,
                    since_iso: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Complete an effect attempt using DSH's `(seq, generation)` Compare-And-Delete guard:
    /// if the effect was re-queued with a newer `generation` while running, the newer row stays intact!
    pub fn complete_effect(
        &self,
        kind: &str,
        effect_key: &str,
        seq: i64,
        generation: i64,
    ) -> Result<bool, String> {
        let deleted = self
            .conn
            .execute(
                "DELETE FROM dsh_effect
                 WHERE kind = ?1 AND effect_key = ?2 AND seq = ?3 AND generation = ?4",
                params![kind, effect_key, seq, generation],
            )
            .map_err(|e| e.to_string())?;
        Ok(deleted > 0)
    }

    /// Compare-and-swap for a claimed effect: only if it still has `claimed_generation` and is
    /// due at `now_ms`, move it to `next_due_ms` (bumping the generation) or delete it when
    /// `None`. `true` means this caller won the claim; a concurrent claimer gets `false`.
    pub fn take_claimed_effect(
        &self,
        kind: &str,
        effect_key: &str,
        claimed_generation: i64,
        now_ms: i64,
        next_due_ms: Option<i64>,
    ) -> Result<bool, String> {
        let changed = match next_due_ms {
            Some(next) => self.conn.execute(
                "UPDATE dsh_effect SET due_ms = ?4, generation = generation + 1, attempts = 0, last_error = ''
                 WHERE kind = ?1 AND effect_key = ?2 AND generation = ?3 AND due_ms <= ?5",
                params![kind, effect_key, claimed_generation, next, now_ms],
            ),
            None => self.conn.execute(
                "DELETE FROM dsh_effect
                 WHERE kind = ?1 AND effect_key = ?2 AND generation = ?3 AND due_ms <= ?4",
                params![kind, effect_key, claimed_generation, now_ms],
            ),
        }
        .map_err(|e| e.to_string())?;
        Ok(changed == 1)
    }

    /// All effects of one kind, soonest first (due or not).
    pub fn list_effects(&self, kind: &str) -> Result<Vec<DshEffectRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT kind, effect_key, payload_json, seq, generation, attempts, last_error, due_ms, since_iso
                 FROM dsh_effect WHERE kind = ?1 ORDER BY due_ms ASC, seq ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![kind], |r| {
                Ok(DshEffectRow {
                    kind: r.get(0)?,
                    effect_key: r.get(1)?,
                    payload_json: r.get(2)?,
                    seq: r.get(3)?,
                    generation: r.get(4)?,
                    attempts: r.get::<_, i64>(5)? as u32,
                    last_error: r.get(6)?,
                    due_ms: r.get(7)?,
                    since_iso: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Defer an effect (`DSH Later` semantics — e.g. worker slots full or source paused) WITHOUT incrementing `attempts`.
    pub fn defer_effect_later(
        &self,
        kind: &str,
        effect_key: &str,
        seq: i64,
        generation: i64,
        retry_base_ms: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        let updated = self
            .conn
            .execute(
                "UPDATE dsh_effect SET due_ms = ?1
                 WHERE kind = ?2 AND effect_key = ?3 AND seq = ?4 AND generation = ?5",
                params![now_ms + retry_base_ms, kind, effect_key, seq, generation],
            )
            .map_err(|e| e.to_string())?;
        Ok(updated > 0)
    }

    /// Record a failed effect attempt with capped exponential backoff (`min(max_ms, base_ms * 2^min(attempts, 16))`).
    pub fn fail_effect_with_backoff(
        &self,
        row: &DshEffectRow,
        error_msg: &str,
        retry_base_ms: i64,
        retry_max_ms: i64,
        now_ms: i64,
    ) -> Result<i64, String> {
        let shift = row.attempts.min(16);
        let delay = retry_max_ms.min(retry_base_ms.saturating_mul(1i64 << shift));
        let next_due = now_ms + delay;
        let truncated_err: String = error_msg.chars().take(1000).collect();
        self.conn
            .execute(
                "UPDATE dsh_effect
                 SET attempts = attempts + 1, last_error = ?1, due_ms = ?2
                 WHERE kind = ?3 AND effect_key = ?4 AND seq = ?5 AND generation = ?6",
                params![
                    truncated_err,
                    next_due,
                    row.kind,
                    row.effect_key,
                    row.seq,
                    row.generation
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(next_due)
    }

    pub fn cancel_effect(&self, kind: &str, effect_key: &str) -> Result<bool, String> {
        let deleted = self
            .conn
            .execute(
                "DELETE FROM dsh_effect WHERE kind = ?1 AND effect_key = ?2",
                params![kind, effect_key],
            )
            .map_err(|e| e.to_string())?;
        Ok(deleted > 0)
    }

    // -------------------------------------------------------------------------
    // 5. Durable Channel `Outbox` (Atomic Receipts + Per-Conversation Ordering)
    // -------------------------------------------------------------------------

    /// Queue an outbound message receipt and its `"reply"` effect in one atomic `SAVEPOINT`;
    /// duplicate `msg_id`s are ignored idempotently.
    pub fn queue_outbound_reply(
        &mut self,
        msg_id: &str,
        ticket_id: Option<&str>,
        channel: DshChannelRef,
        text: &str,
        now_ms: i64,
    ) -> Result<bool, String> {
        self.queue_outbound(msg_id, ticket_id, channel, text, Urgency::Immediate, now_ms)
    }

    /// Like [`Self::queue_outbound_reply`], with an explicit [`Urgency`].
    pub fn queue_outbound(
        &mut self,
        msg_id: &str,
        ticket_id: Option<&str>,
        channel: DshChannelRef,
        text: &str,
        urgency: Urgency,
        now_ms: i64,
    ) -> Result<bool, String> {
        let receipt = DshOutboundReceipt {
            urgency,
            id: msg_id.to_string(),
            ticket_id: ticket_id.map(|s| s.to_string()),
            channel: channel.clone(),
            text: text.to_string(),
            status: OutboxReplyStatus::Pending,
            dropped_reason: None,
            created_ms: now_ms,
        };
        let raw = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
        let chan_thread = format!("{}:{}", channel.source, channel.thread);

        self.atomic(|s| {
            let inserted = s
                .conn
                .execute(
                    "INSERT OR IGNORE INTO dsh_outbox
                     (id, ticket_id, channel_thread, status, dropped_reason, created_ms, value_json)
                     VALUES (?1, ?2, ?3, 'pending', NULL, ?4, ?5)",
                    params![msg_id, ticket_id, chan_thread, now_ms, raw],
                )
                .map_err(|e| e.to_string())?;
            if inserted > 0 {
                s.enqueue_effect("reply", msg_id, "{}", now_ms)?;
                Ok(true)
            } else {
                Ok(false)
            }
        })
    }

    /// Pending outbound messages in queue order (oldest first).
    pub fn list_pending_outbound(&self, limit: usize) -> Result<Vec<DshOutboundReceipt>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT value_json FROM dsh_outbox WHERE status = 'pending' ORDER BY rowid ASC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for raw in rows {
            let raw = raw.map_err(|e| e.to_string())?;
            match serde_json::from_str::<DshOutboundReceipt>(&raw) {
                Ok(r) => out.push(r),
                Err(e) => eprintln!("[outbox] unreadable receipt skipped: {e}"),
            }
        }
        Ok(out)
    }

    /// Pending outbound messages with their delivery state, in queue order:
    /// `(receipt, next_attempt_ms, failures)`. `next_attempt_ms` is the `reply` effect's due
    /// time (0 when none), pushed back after each failure.
    pub fn list_pending_outbound_with_due(
        &self,
        limit: usize,
    ) -> Result<Vec<(DshOutboundReceipt, i64, u32)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT o.value_json, IFNULL(e.due_ms, 0), IFNULL(e.attempts, 0)
                 FROM dsh_outbox o
                 LEFT JOIN dsh_effect e ON e.kind = 'reply' AND e.effect_key = o.id
                 WHERE o.status = 'pending' ORDER BY o.rowid ASC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (raw, due, attempts) = row.map_err(|e| e.to_string())?;
            match serde_json::from_str::<DshOutboundReceipt>(&raw) {
                Ok(r) => out.push((r, due, attempts.max(0) as u32)),
                Err(e) => eprintln!("[outbox] unreadable receipt skipped: {e}"),
            }
        }
        Ok(out)
    }

    /// Claim a pending message for delivery (`pending -> sending`). `true` only for the one
    /// caller that changed the row, so two dispatchers never send the same message.
    pub fn claim_outbound(&self, msg_id: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE dsh_outbox SET status = 'sending' WHERE id = ?1 AND status = 'pending'",
                params![msg_id],
            )
            .map(|n| n == 1)
            .map_err(|e| e.to_string())
    }

    /// Give a claimed message back after a failed delivery (`sending -> pending`).
    pub fn release_outbound(&self, msg_id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE dsh_outbox SET status = 'pending' WHERE id = ?1 AND status = 'sending'",
                params![msg_id],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// At daemon start: messages left `sending` by a crash go back to `pending`.
    pub fn reset_stuck_sending_outbound(&self) -> Result<usize, String> {
        self.conn
            .execute("UPDATE dsh_outbox SET status = 'pending' WHERE status = 'sending'", [])
            .map_err(|e| e.to_string())
    }

    /// Record a failed delivery on the message's `reply` effect and push its next attempt to
    /// `now_ms + backoff_ms`; returns the failures so far.
    pub fn note_outbound_failure(
        &self,
        msg_id: &str,
        error: &str,
        now_ms: i64,
        backoff_ms: i64,
    ) -> Result<u32, String> {
        let next = now_ms.saturating_add(backoff_ms);
        self.conn
            .execute(
                "INSERT INTO dsh_effect
                 (kind, effect_key, payload_json, seq, generation, attempts, last_error, due_ms, since_iso)
                 VALUES ('reply', ?1, '{}', (SELECT IFNULL(MAX(seq), 0) + 1 FROM dsh_effect), 0, 1, ?2, ?3, ?4)
                 ON CONFLICT(kind, effect_key) DO UPDATE SET
                     attempts = dsh_effect.attempts + 1,
                     last_error = excluded.last_error,
                     due_ms = excluded.due_ms",
                params![msg_id, error, next, format!("epoch_ms:{now_ms}")],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .query_row(
                "SELECT attempts FROM dsh_effect WHERE kind = 'reply' AND effect_key = ?1",
                params![msg_id],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as u32)
            .map_err(|e| e.to_string())
    }

    /// Port of DSH `store.receipts.behind(id, FAILURES_BEFORE_ERROR)`:
    /// Holds back a later message for the same `(ticket_id, channel_thread)` while an earlier message
    /// is still `pending` with fewer than `max_failures` failed attempts.
    pub fn is_reply_blocked_behind_earlier(
        &self,
        msg_id: &str,
        max_failures: u32,
    ) -> Result<bool, String> {
        let blocked: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1
                 FROM dsh_outbox earlier
                 JOIN dsh_outbox curr ON curr.id = ?1
                 LEFT JOIN dsh_effect eff ON eff.kind = 'reply' AND eff.effect_key = earlier.id
                 WHERE earlier.status = 'pending'
                   AND earlier.channel_thread = curr.channel_thread
                   AND IFNULL(earlier.ticket_id, '') = IFNULL(curr.ticket_id, '')
                   AND earlier.rowid < curr.rowid
                   AND IFNULL(eff.attempts, 0) < ?2
                 LIMIT 1",
                params![msg_id, max_failures as i64],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(blocked.is_some())
    }

    pub fn settle_outbound_reply(
        &mut self,
        msg_id: &str,
        status: OutboxReplyStatus,
        dropped_reason: Option<&str>,
    ) -> Result<bool, String> {
        self.atomic(|s| {
            let raw_opt: Option<String> = s
                .conn
                .query_row(
                    "SELECT value_json FROM dsh_outbox WHERE id = ?1",
                    params![msg_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some(raw) = raw_opt else {
                return Ok(false);
            };
            let mut receipt: DshOutboundReceipt =
                serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            receipt.status = status;
            receipt.dropped_reason = dropped_reason.map(|d| d.to_string());
            let new_raw = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
            s.conn
                .execute(
                    "UPDATE dsh_outbox SET status = ?1, dropped_reason = ?2, value_json = ?3 WHERE id = ?4",
                    params![status.code(), dropped_reason, new_raw, msg_id],
                )
                .map_err(|e| e.to_string())?;
            let _ = s.cancel_effect("reply", msg_id)?;
            Ok(true)
        })
    }

    pub fn withdraw_pending_reply(&mut self, msg_id: &str) -> Result<bool, String> {
        self.atomic(|s| {
            let deleted = s
                .conn
                .execute(
                    "DELETE FROM dsh_outbox WHERE id = ?1 AND status = 'pending'",
                    params![msg_id],
                )
                .map_err(|e| e.to_string())?;
            if deleted > 0 {
                let _ = s.cancel_effect("reply", msg_id)?;
                Ok(true)
            } else {
                Ok(false)
            }
        })
    }

    // -------------------------------------------------------------------------
    // 6. Durable Chat Turn Persistence & `FTS5` BM25 Search
    // -------------------------------------------------------------------------

    pub fn save_chat_turn(
        &mut self,
        thread_key: &str,
        ticket_id: Option<&str>,
        turn: &UnifiedChatTurn,
        created_ms: i64,
    ) -> Result<(), String> {
        self.atomic(|s| {
            s.conn
                .execute(
                    "INSERT INTO dsh_chat_turn
                     (turn_id, thread_key, ticket_id, user_message, vivy_reply, intent_kind,
                      builder_code, critic_code, stage_gate, tribunal_score_bp, actions_summary,
                      upstream_provider, latency_ms, created_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                     ON CONFLICT(turn_id) DO UPDATE SET
                         vivy_reply = excluded.vivy_reply,
                         intent_kind = excluded.intent_kind,
                         builder_code = excluded.builder_code,
                         critic_code = excluded.critic_code,
                         stage_gate = excluded.stage_gate,
                         tribunal_score_bp = excluded.tribunal_score_bp,
                         actions_summary = excluded.actions_summary,
                         upstream_provider = excluded.upstream_provider,
                         latency_ms = excluded.latency_ms",
                    params![
                        turn.turn_id as i64,
                        thread_key,
                        ticket_id,
                        turn.user_message,
                        turn.vivy_reply,
                        turn.auto_intent_kind,
                        turn.auto_selected_builder,
                        turn.auto_selected_critic,
                        turn.tribunal_stage_gate,
                        turn.tribunal_score_bp as i64,
                        turn.auto_actions_summary,
                        turn.upstream_provider_used,
                        turn.latency_ms as i64,
                        created_ms
                    ],
                )
                .map_err(|e| e.to_string())?;

            s.tag_memory_origin(
                "chat_turn",
                &turn.turn_id.to_string(),
                &crate::memory_gate::origin_from_upstream_label(&turn.upstream_provider_used),
                ticket_id,
            )?;
            s.index_fts_document(
                "chat_turn",
                &turn.turn_id.to_string(),
                thread_key,
                &turn.auto_intent_kind,
                &format!("{}\n{}", turn.user_message, turn.vivy_reply),
            )?;
            Ok(())
        })
    }

    pub fn load_chat_turns(&self, limit: usize) -> Result<Vec<UnifiedChatTurn>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT turn_id, user_message, vivy_reply, intent_kind, builder_code, critic_code,
                        stage_gate, tribunal_score_bp, actions_summary, upstream_provider, latency_ms
                 FROM dsh_chat_turn
                 ORDER BY turn_id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(UnifiedChatTurn {
                    turn_id: r.get::<_, i64>(0)? as u64,
                    user_message: r.get(1)?,
                    vivy_reply: r.get(2)?,
                    auto_intent_kind: r.get(3)?,
                    auto_selected_builder: r.get(4)?,
                    auto_selected_critic: r.get(5)?,
                    tribunal_stage_gate: r.get(6)?,
                    tribunal_score_bp: r.get::<_, i64>(7)? as u16,
                    auto_actions_summary: r.get(8)?,
                    upstream_provider_used: r.get(9)?,
                    latency_ms: r.get::<_, i64>(10)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut turns = Vec::new();
        for row in rows {
            turns.push(row.map_err(|e| e.to_string())?);
        }
        turns.reverse();
        Ok(turns)
    }

    /// Fast `< 5 ms` `FTS5` BM25 search across Triggers, Tickets, and Chat Turns.
    /// Sanitizes arbitrary user punctuation into safe quoted FTS5 token phrases.
    pub fn search_fts5(&self, raw_query: &str, limit: usize) -> Result<Vec<DshFtsHit>, String> {
        let tokens: Vec<String> = raw_query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|t| !t.is_empty())
            .map(|t| format!("\"{}\"", t))
            .collect();
        if tokens.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let fts_expr = tokens.join(" OR ");

        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_kind, doc_id, thread_key, title_or_actor,
                        snippet(dsh_search_fts, 4, '[', ']', ' ... ', 24) AS snip,
                        bm25(dsh_search_fts) AS rank_score
                 FROM dsh_search_fts
                 WHERE dsh_search_fts MATCH ?1
                 ORDER BY rank_score ASC
                 LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![fts_expr, limit as i64], |r| {
                Ok(DshFtsHit {
                    doc_kind: r.get(0)?,
                    doc_id: r.get(1)?,
                    thread_key: r.get(2)?,
                    title_or_actor: r.get(3)?,
                    snippet: r.get(4)?,
                    bm25_score: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(|e| e.to_string())?);
        }
        Ok(hits)
    }

    // -------------------------------------------------------------------------
    // 7. Post-Ticket Trajectories & Distilled Empirical Playbooks (Pha DSH-4)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub fn save_trajectory_trace(
        &self,
        ticket_id: &str,
        assignment_id: &str,
        scope: &str,
        rounds_executed: usize,
        verified_receipts_count: usize,
        total_tokens: u64,
        created_ms: i64,
        value_json: &str,
        origin: &str,
    ) -> Result<(), String> {
        self.tag_memory_origin("trajectory", ticket_id, origin, Some(ticket_id))?;
        self.conn
            .execute(
                "INSERT INTO dsh_trajectory_trace
                 (ticket_id, assignment_id, scope, rounds_executed, verified_receipts_count, total_tokens, distilled, created_ms, value_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)
                 ON CONFLICT(ticket_id) DO UPDATE SET
                     assignment_id = excluded.assignment_id,
                     rounds_executed = excluded.rounds_executed,
                     verified_receipts_count = excluded.verified_receipts_count,
                     total_tokens = excluded.total_tokens,
                     distilled = 0,
                     created_ms = excluded.created_ms,
                     value_json = excluded.value_json",
                params![
                    ticket_id,
                    assignment_id,
                    scope,
                    rounds_executed as i64,
                    verified_receipts_count as i64,
                    total_tokens as i64,
                    created_ms,
                    value_json
                ],
            )
            .map_err(|e| format!("Failed saving trajectory trace `{}`: {}", ticket_id, e))?;
        Ok(())
    }

    pub fn list_undistilled_trajectories(&self, limit: usize) -> Result<Vec<(String, String)>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT ticket_id, value_json
                 FROM dsh_trajectory_trace
                 WHERE distilled = 0
                 ORDER BY created_ms ASC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn mark_trajectory_distilled(&self, ticket_id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE dsh_trajectory_trace SET distilled = 1 WHERE ticket_id = ?1",
                params![ticket_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Persist a `DistilledPlaybookLesson` atomically; ONLY indexes `doc_kind = 'playbook'` into `dsh_search_fts`
    /// when `spec.fts_verified_body` is `Some(...)` (i.e. empirically verified `VerifiedPlaybook`), guaranteeing
    /// rejected/unverified candidates NEVER pollute Router/Worker recall!
    pub fn save_distilled_lesson(&mut self, spec: DistilledLessonRowSpec<'_>) -> Result<(), String> {
        self.atomic(|s| {
            s.conn
                .execute(
                    "INSERT INTO dsh_distilled_lesson
                     (lesson_id, source_ticket_id, skill_tag, domain_scope, status,
                      baseline_rounds, candidate_rounds, baseline_tokens, candidate_tokens,
                      verify_exit_code, vskill_id, created_ms, value_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                     ON CONFLICT(skill_tag) DO UPDATE SET
                         lesson_id = excluded.lesson_id,
                         source_ticket_id = excluded.source_ticket_id,
                         domain_scope = excluded.domain_scope,
                         status = excluded.status,
                         baseline_rounds = excluded.baseline_rounds,
                         candidate_rounds = excluded.candidate_rounds,
                         baseline_tokens = excluded.baseline_tokens,
                         candidate_tokens = excluded.candidate_tokens,
                         verify_exit_code = excluded.verify_exit_code,
                         vskill_id = excluded.vskill_id,
                         created_ms = excluded.created_ms,
                         value_json = excluded.value_json",
                    params![
                        spec.lesson_id,
                        spec.source_ticket_id,
                        spec.skill_tag,
                        spec.domain_scope,
                        spec.status,
                        spec.baseline_rounds as i64,
                        spec.candidate_rounds as i64,
                        spec.baseline_tokens as i64,
                        spec.candidate_tokens as i64,
                        spec.verify_exit_code as i64,
                        spec.vskill_id as i64,
                        spec.created_ms,
                        spec.value_json
                    ],
                )
                .map_err(|e| format!("Failed saving distilled lesson `{}`: {}", spec.lesson_id, e))?;

            // D2: a lesson keeps the origin of the trajectory it was distilled from.
            let origin = s
                .memory_origin("trajectory", spec.source_ticket_id)?
                .map(|(o, _)| o)
                .unwrap_or_else(|| crate::memory_gate::LEGACY_ORIGIN.to_string());
            s.tag_memory_origin(
                "playbook",
                spec.lesson_id,
                &origin,
                Some(spec.source_ticket_id),
            )?;

            if let Some(verified_body) = spec.fts_verified_body {
                s.index_fts_document(
                    "playbook",
                    spec.lesson_id,
                    spec.domain_scope,
                    spec.fts_title,
                    verified_body,
                )?;
            } else {
                s.conn
                    .execute(
                        "DELETE FROM dsh_search_fts WHERE doc_kind = 'playbook' AND doc_id = ?1",
                        params![spec.lesson_id],
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    pub fn list_distilled_lessons_json(
        &self,
        status_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        if let Some(st) = status_filter {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT value_json FROM dsh_distilled_lesson
                     WHERE status = ?1 ORDER BY created_ms DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![st, limit as i64], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            for row in rows {
                out.push(row.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT value_json FROM dsh_distilled_lesson
                     ORDER BY created_ms DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![limit as i64], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            for row in rows {
                out.push(row.map_err(|e| e.to_string())?);
            }
        }
        Ok(out)
    }

    pub fn get_distilled_lesson_json(&self, lesson_id: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT value_json FROM dsh_distilled_lesson WHERE lesson_id = ?1",
                params![lesson_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    /// Recall ONLY certified `VerifiedPlaybook` lessons (`doc_kind = 'playbook'`) matching `raw_query` via BM25!
    pub fn search_verified_playbooks(
        &self,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<DshFtsHit>, String> {
        let tokens: Vec<String> = raw_query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|t| t.len() >= 2)
            .map(|t| format!("\"{}\"", t))
            .collect();
        if tokens.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let fts_expr = tokens.join(" OR ");
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_kind, doc_id, thread_key, title_or_actor,
                        body_text,
                        bm25(dsh_search_fts) AS rank_score
                 FROM dsh_search_fts
                 WHERE dsh_search_fts MATCH ?1 AND doc_kind = 'playbook'
                 ORDER BY rank_score ASC
                 LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![fts_expr, limit as i64], |r| {
                Ok(DshFtsHit {
                    doc_kind: r.get(0)?,
                    doc_id: r.get(1)?,
                    thread_key: r.get(2)?,
                    title_or_actor: r.get(3)?,
                    snippet: r.get(4)?,
                    bm25_score: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(|e| e.to_string())?);
        }
        Ok(hits)
    }

    // -------------------------------------------------------------------------
    // 8. D2 memory gate: origin tags and owner grants (`crate::memory_gate`)
    // -------------------------------------------------------------------------

    /// Record who produced a memory document (`vivy` | `api:<provider>` | `human`).
    pub fn tag_memory_origin(
        &self,
        doc_kind: &str,
        doc_id: &str,
        origin: &str,
        task_id: Option<&str>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO dsh_memory_origin (doc_kind, doc_id, origin, task_id, created_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(doc_kind, doc_id) DO UPDATE SET
                     origin = excluded.origin,
                     task_id = excluded.task_id",
                params![doc_kind, doc_id, origin, task_id, now_epoch_ms()],
            )
            .map_err(|e| format!("Failed tagging memory origin: {}", e))?;
        Ok(())
    }

    /// `(origin, task_id)` of a memory document; `None` for legacy documents.
    pub fn memory_origin(
        &self,
        doc_kind: &str,
        doc_id: &str,
    ) -> Result<Option<(String, Option<String>)>, String> {
        self.conn
            .query_row(
                "SELECT origin, task_id FROM dsh_memory_origin WHERE doc_kind = ?1 AND doc_id = ?2",
                params![doc_kind, doc_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    /// Owner grant: lets API brains working for `grantee` (ticket id or `*`) read `scope`.
    pub fn add_memory_grant(
        &self,
        grantee: &str,
        scope: &crate::memory_gate::GrantScope,
        now_ms: i64,
    ) -> Result<i64, String> {
        let grantee = grantee.trim();
        if grantee.is_empty() {
            return Err("grantee is empty".to_string());
        }
        self.conn
            .execute(
                "INSERT INTO memory_grants (grantee, scope_kind, scope_value, granted_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![grantee, scope.kind(), scope.value(), now_ms],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Revoke a grant; `false` when it does not exist or was already revoked.
    pub fn revoke_memory_grant(&self, id: i64, now_ms: i64) -> Result<bool, String> {
        let n = self
            .conn
            .execute(
                "UPDATE memory_grants SET revoked_ms = ?2 WHERE id = ?1 AND revoked_ms IS NULL",
                params![id, now_ms],
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    pub fn active_memory_grants(&self) -> Result<Vec<crate::memory_gate::MemoryGrant>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, grantee, scope_kind, scope_value, granted_ms FROM memory_grants
                 WHERE revoked_ms IS NULL ORDER BY id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (id, grantee, kind, value, granted_ms) = row.map_err(|e| e.to_string())?;
            if let Some(scope) = crate::memory_gate::GrantScope::from_parts(&kind, &value) {
                out.push(crate::memory_gate::MemoryGrant {
                    id,
                    grantee,
                    scope,
                    granted_ms,
                });
            }
        }
        Ok(out)
    }

    /// Active grants read from `path` in read-only mode: never creates or migrates a database.
    /// A missing file or a database without `memory_grants` gives no grants (fail closed).
    pub fn read_memory_grants_readonly(path: &Path) -> Vec<crate::memory_gate::MemoryGrant> {
        if !path.is_file() {
            return Vec::new();
        }
        let Ok(conn) = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, grantee, scope_kind, scope_value, granted_ms FROM memory_grants
             WHERE revoked_ms IS NULL ORDER BY id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        }) else {
            return Vec::new();
        };
        rows.flatten()
            .filter_map(|(id, grantee, kind, value, granted_ms)| {
                crate::memory_gate::GrantScope::from_parts(&kind, &value).map(|scope| {
                    crate::memory_gate::MemoryGrant {
                        id,
                        grantee,
                        scope,
                        granted_ms,
                    }
                })
            })
            .collect()
    }

    /// Keep only the hits `reader` may read (at most `limit`). Fails closed on lookup errors.
    pub fn gate_memory_hits(
        &self,
        reader: &crate::memory_gate::MemoryReader,
        hits: Vec<DshFtsHit>,
        limit: usize,
    ) -> Result<Vec<DshFtsHit>, String> {
        if reader.reads_all() {
            return Ok(hits.into_iter().take(limit).collect());
        }
        let grants = self.active_memory_grants()?;
        let mut out = Vec::new();
        for hit in hits {
            if out.len() >= limit {
                break;
            }
            let Ok(tag) = self.memory_origin(&hit.doc_kind, &hit.doc_id) else {
                continue;
            };
            let (origin, task_id) = match &tag {
                Some((o, t)) => (Some(o.as_str()), t.as_deref()),
                None => (None, None),
            };
            let topic = format!("{} {} {}", hit.thread_key, hit.title_or_actor, hit.snippet);
            if crate::memory_gate::may_read(reader, origin, task_id, &topic, &grants) {
                out.push(hit);
            }
        }
        Ok(out)
    }

    /// [`Self::search_fts5`] filtered by the D2 memory gate.
    pub fn search_fts5_for(
        &self,
        reader: &crate::memory_gate::MemoryReader,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<DshFtsHit>, String> {
        let fetch = if reader.reads_all() { limit } else { limit.saturating_mul(8).min(200) };
        let hits = self.search_fts5(raw_query, fetch)?;
        self.gate_memory_hits(reader, hits, limit)
    }

    /// [`Self::search_verified_playbooks`] filtered by the D2 memory gate.
    pub fn search_verified_playbooks_for(
        &self,
        reader: &crate::memory_gate::MemoryReader,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<DshFtsHit>, String> {
        let fetch = if reader.reads_all() { limit } else { limit.saturating_mul(8).min(200) };
        let hits = self.search_verified_playbooks(raw_query, fetch)?;
        self.gate_memory_hits(reader, hits, limit)
    }

    pub fn overview(&self) -> Result<DshStoreOverview, String> {
        let count_q = |sql: &str| -> Result<usize, String> {
            self.conn
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .map(|n| n as usize)
                .map_err(|e| e.to_string())
        };
        Ok(DshStoreOverview {
            db_path: self.db_path.to_string_lossy().to_string(),
            schema_version: DSH_STORE_SCHEMA_VERSION,
            total_triggers: count_q("SELECT COUNT(*) FROM dsh_trigger")?,
            active_threads: count_q("SELECT COUNT(*) FROM dsh_thread WHERE active = 1")?,
            open_tickets: count_q("SELECT COUNT(*) FROM dsh_ticket WHERE is_open = 1")?,
            active_tickets: count_q("SELECT COUNT(*) FROM dsh_ticket WHERE is_active = 1")?,
            pending_effects: count_q("SELECT COUNT(*) FROM dsh_effect")?,
            pending_outbox_replies: count_q(
                "SELECT COUNT(*) FROM dsh_outbox WHERE status = 'pending'",
            )?,
            persisted_chat_turns: count_q("SELECT COUNT(*) FROM dsh_chat_turn")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::time::Instant;

    fn temp_sqlite_path(tag: &str) -> PathBuf {
        let p = env::temp_dir().join(format!(
            "vivy_dsh_store_{}_{}_{}.sqlite3",
            tag,
            std::process::id(),
            now_epoch_ms()
        ));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn test_trigger_dedup_key_idempotence_and_thread_eval_queueing() {
        let db_path = temp_sqlite_path("dedup");
        let mut store = DshDomainStore::open(&db_path).expect("open store");

        let trig = DshTrigger {
            id: "trig_001".to_string(),
            dedup_key: "github:issue_comment:998877".to_string(),
            source: "github".to_string(),
            threads: vec![DshThreadRef {
                source: "github".to_string(),
                id: "repo#42".to_string(),
            }],
            actor: DshActorRef {
                source: "github".to_string(),
                id: "owner".to_string(),
            },
            human: true,
            addressed: Some("mention".to_string()),
            at_ms: 1_762_800_001_000,
            text: "@vivy please audit memory alignment in foundry_locks.rs".to_string(),
            channel: None,
        };

        let first = store
            .ingest_trigger_and_route(&trig)
            .expect("first ingest");
        assert!(first.newly_recorded);
        assert_eq!(first.queued_for_eval_threads, vec!["github:repo#42"]);

        // Replaying a trigger with a different `id` but identical `dedup_key` MUST be rejected idempotently!
        let mut replay = trig.clone();
        replay.id = "trig_001_replayed_after_restart".to_string();
        let second = store
            .ingest_trigger_and_route(&replay)
            .expect("duplicate ingest");
        assert!(!second.newly_recorded);
        assert!(second.queued_for_eval_threads.is_empty());

        let ov = store.overview().expect("overview");
        assert_eq!(ov.total_triggers, 1);
        assert_eq!(ov.active_threads, 1);

        drop(store);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn test_subscription_fanout_and_ended_ticket_resume_under_mandate() {
        let db_path = temp_sqlite_path("fanout_resume");
        let mut store = DshDomainStore::open(&db_path).expect("open store");

        // 1. Seed initial trigger & accept Ticket T1 on `web:ceo_desk`
        let t0 = DshTrigger {
            id: "trig_init".to_string(),
            dedup_key: "web:msg:1".to_string(),
            source: "web".to_string(),
            threads: vec![DshThreadRef {
                source: "web".to_string(),
                id: "ceo_desk".to_string(),
            }],
            actor: DshActorRef {
                source: "web".to_string(),
                id: "owner".to_string(),
            },
            human: true,
            addressed: Some("direct".to_string()),
            at_ms: 1_000,
            text: "Build Rust-DSH SQLite store".to_string(),
            channel: None,
        };
        store.ingest_trigger_and_route(&t0).unwrap();

        let mandate = DshMandate {
            strength: DshStrength::Explicit,
            policy_version: "v1".to_string(),
            actor: t0.actor.clone(),
            scope: "dsh_store_implementation".to_string(),
            via: "addressed".to_string(),
        };
        store
            .accept_ticket_from_eval(
                "TKT_01",
                "web:ceo_desk",
                "Implement dsh_store.rs",
                vec!["trig_init".to_string()],
                mandate,
                vec![],
                1_100,
            )
            .unwrap();

        // 2. Follow-up human message on `web:ceo_desk` MUST fan out directly to live `TKT_01` without queueing a new Eval!
        let t1 = DshTrigger {
            id: "trig_followup_1".to_string(),
            dedup_key: "web:msg:2".to_string(),
            source: "web".to_string(),
            threads: vec![DshThreadRef {
                source: "web".to_string(),
                id: "ceo_desk".to_string(),
            }],
            actor: t0.actor.clone(),
            human: true,
            addressed: None,
            at_ms: 1_200,
            text: "Also enable FTS5 BM25 index".to_string(),
            channel: None,
        };
        let out1 = store.ingest_trigger_and_route(&t1).unwrap();
        assert_eq!(out1.fanned_out_ticket_ids, vec!["TKT_01"]);
        assert!(
            out1.queued_for_eval_threads.is_empty(),
            "Human follow-up on subscribed thread must fan out to ticket, not Eval"
        );

        // 3. Executor finishes and closes `TKT_01` (`by = "executor"`).
        store
            .start_ticket_assignment_lease("TKT_01", "worker-1", Some("worktrees/tkt_01"), 60_000, 1_300)
            .unwrap();
        store
            .complete_ticket_assignment(
                "TKT_01",
                DshAssignmentReport {
                    state: DshReportState::Ready,
                    summary: "Completed SQLite store + FTS5".to_string(),
                    human_question: None,
                    verified_receipts_count: 2,
                    at_ms: 1_500,
                },
                Some(("executor", "completed")),
                1_500,
            )
            .unwrap();
        assert!(!store.get_ticket("TKT_01").unwrap().unwrap().is_open());

        // 4. Later human message on the same thread MUST automatically resume `TKT_01` under its original Mandate!
        let t2 = DshTrigger {
            id: "trig_resume".to_string(),
            dedup_key: "web:msg:3".to_string(),
            source: "web".to_string(),
            threads: vec![DshThreadRef {
                source: "web".to_string(),
                id: "ceo_desk".to_string(),
            }],
            actor: t0.actor.clone(),
            human: true,
            addressed: None,
            at_ms: 2_000,
            text: "Add one more index on dsh_outbox".to_string(),
            channel: None,
        };
        let out2 = store.ingest_trigger_and_route(&t2).unwrap();
        assert_eq!(out2.resumed_ticket_ids, vec!["TKT_01"]);
        let resumed = store.get_ticket("TKT_01").unwrap().unwrap();
        assert!(resumed.is_open(), "Ended ticket must reopen on human thread reply");
        assert_eq!(resumed.assignments.len(), 2);

        drop(store);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn test_close_and_reopen_sqlite_recovers_interrupted_running_tickets() {
        let db_path = temp_sqlite_path("crash_recovery");
        {
            let mut store = DshDomainStore::open(&db_path).expect("open 1");
            let mandate = DshMandate {
                strength: DshStrength::Explicit,
                policy_version: "v1".to_string(),
                actor: DshActorRef {
                    source: "web".to_string(),
                    id: "owner".to_string(),
                },
                scope: "crash_test_scope".to_string(),
                via: "addressed".to_string(),
            };
            store
                .accept_ticket_from_eval(
                    "TKT_CRASH_99",
                    "web:main",
                    "Long running worktree build",
                    vec![],
                    mandate,
                    vec![],
                    10_000,
                )
                .unwrap();
            // Clear initial launch effect and mark ticket Running as if daemon crashed mid-build
            let due = store.claim_due_effects("launch", 10_000, 10, false).unwrap();
            assert_eq!(due.len(), 1);
            store
                .complete_effect(&due[0].kind, &due[0].effect_key, due[0].seq, due[0].generation)
                .unwrap();
            store
                .start_ticket_assignment_lease(
                    "TKT_CRASH_99",
                    "worker-slot-2",
                    Some("worktrees/crash_99"),
                    30_000,
                    10_500,
                )
                .unwrap();
            // Drop `store` abruptly simulating process restart!
        }

        // Reopen the exact same `.sqlite3` file on disk and run startup recovery
        let mut reopened = DshDomainStore::open(&db_path).expect("reopen sqlite3");
        let recovered = reopened
            .recover_interrupted_tickets_on_startup(50_000)
            .expect("recover interrupted tickets");
        assert_eq!(recovered, vec!["TKT_CRASH_99"]);

        let tkt = reopened.get_ticket("TKT_CRASH_99").unwrap().unwrap();
        assert_eq!(tkt.assignments[0].state, DshAssignmentState::Interrupted);
        assert_eq!(tkt.assignments[1].state, DshAssignmentState::Pending);

        let retry_launches = reopened
            .claim_due_effects("launch", 50_000, 10, false)
            .unwrap();
        assert_eq!(retry_launches.len(), 1);
        assert!(retry_launches[0].payload_json.contains("\"recovered\":true"));

        drop(reopened);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn test_effects_generation_cas_later_deferral_and_exponential_backoff() {
        let db_path = temp_sqlite_path("effects_cas");
        let mut store = DshDomainStore::open(&db_path).expect("open store");

        store
            .enqueue_effect("delivery", "TKT_7", "{\"batch\":1}", 1_000)
            .unwrap();
        let claimed = store
            .claim_due_effects("delivery", 1_000, 4, false)
            .unwrap();
        assert_eq!(claimed.len(), 1);
        let row_gen0 = &claimed[0];
        assert_eq!(row_gen0.generation, 0);

        // Coalesce a newer payload for the same `(kind, key)` while `row_gen0` is still running!
        store
            .enqueue_effect("delivery", "TKT_7", "{\"batch\":2}", 1_050)
            .unwrap();

        // Completing stale `row_gen0` MUST NOT delete the newly coalesced `generation = 1` row!
        let deleted_stale = store
            .complete_effect("delivery", "TKT_7", row_gen0.seq, row_gen0.generation)
            .unwrap();
        assert!(!deleted_stale, "Stale generation completion must not delete newer payload");

        let claimed_gen1 = store
            .claim_due_effects("delivery", 1_100, 4, false)
            .unwrap();
        assert_eq!(claimed_gen1.len(), 1);
        assert_eq!(claimed_gen1[0].generation, 1);
        assert_eq!(claimed_gen1[0].payload_json, "{\"batch\":2}");

        // `Later` deferral reschedules without incrementing `attempts`
        store
            .defer_effect_later(
                "delivery",
                "TKT_7",
                claimed_gen1[0].seq,
                claimed_gen1[0].generation,
                2_000,
                1_100,
            )
            .unwrap();
        assert!(store
            .claim_due_effects("delivery", 2_000, 4, false)
            .unwrap()
            .is_empty());
        let after_later = store
            .claim_due_effects("delivery", 3_100, 4, false)
            .unwrap();
        assert_eq!(after_later[0].attempts, 0);

        // Real failure increments `attempts` and applies exponential backoff
        let next_due = store
            .fail_effect_with_backoff(&after_later[0], "upstream timeout", 2_000, 60_000, 3_100)
            .unwrap();
        assert_eq!(next_due, 5_100);

        drop(store);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn test_outbox_per_conversation_ordering_and_fts5_sub_5ms_search() {
        let db_path = temp_sqlite_path("outbox_fts5");
        let mut store = DshDomainStore::open(&db_path).expect("open store");

        let chan = DshChannelRef {
            source: "feishu".to_string(),
            thread: "topic_88".to_string(),
            target_address: "oc_88".to_string(),
        };
        assert!(store
            .queue_outbound_reply("msg_1", Some("TKT_88"), chan.clone(), "Part 1 architecture", 100)
            .unwrap());
        assert!(store
            .queue_outbound_reply("msg_2", Some("TKT_88"), chan.clone(), "Part 2 benchmarks", 110)
            .unwrap());
        // Duplicate msg_1 must be ignored
        assert!(!store
            .queue_outbound_reply("msg_1", Some("TKT_88"), chan, "Duplicate", 120)
            .unwrap());

        // `msg_2` MUST wait behind `msg_1` while `msg_1` is still pending with < 3 failures
        assert!(!store
            .is_reply_blocked_behind_earlier("msg_1", OUTBOX_FAILURES_BEFORE_BYPASS)
            .unwrap());
        assert!(store
            .is_reply_blocked_behind_earlier("msg_2", OUTBOX_FAILURES_BEFORE_BYPASS)
            .unwrap());

        // Once `msg_1` settles as `Sent`, `msg_2` is unblocked immediately!
        store
            .settle_outbound_reply("msg_1", OutboxReplyStatus::Sent, None)
            .unwrap();
        assert!(!store
            .is_reply_blocked_behind_earlier("msg_2", OUTBOX_FAILURES_BEFORE_BYPASS)
            .unwrap());
        assert!(store.withdraw_pending_reply("msg_2").unwrap());

        // Persist chat turns and benchmark FTS5 BM25 search latency (< 5 ms requirement)
        let turn = UnifiedChatTurn {
            turn_id: 1,
            user_message: "Kiểm tra cơ chế chống ghi trùng dedup_key và FTS5 SQLite WAL".to_string(),
            vivy_reply: "Đã kích hoạt bảng ảo dsh_search_fts chuẩn BM25 cho toàn bộ Ticket và Trigger.".to_string(),
            auto_intent_kind: "CEO_PAIR_CONVERSATION".to_string(),
            auto_selected_builder: "VIVY_CORE_DIRECT".to_string(),
            auto_selected_critic: "STANDBY_IDLE".to_string(),
            tribunal_stage_gate: "STANDBY_NO_TASK".to_string(),
            tribunal_score_bp: 10_000,
            auto_actions_summary: "Rust-DSH Thin-Router".to_string(),
            upstream_provider_used: "openrouter".to_string(),
            latency_ms: 42,
        };
        store
            .save_chat_turn("web:ceo_console", None, &turn, 5_000)
            .unwrap();

        let t_fts = Instant::now();
        let hits = store.search_fts5("dedup_key dsh_search_fts", 5).unwrap();
        let fts_elapsed = t_fts.elapsed();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_kind, "chat_turn");
        assert!(
            fts_elapsed.as_millis() < 5,
            "FTS5 search took {} us (>= 5 ms)",
            fts_elapsed.as_micros()
        );

        let loaded_turns = store.load_chat_turns(10).unwrap();
        assert_eq!(loaded_turns.len(), 1);
        assert_eq!(loaded_turns[0].vivy_reply, turn.vivy_reply);

        drop(store);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn test_nested_savepoint_rollback_and_future_schema_version_rejection() {
        let db_path = temp_sqlite_path("savepoint_rollback");
        {
            let mut store = DshDomainStore::open(&db_path).expect("open store");
            store
                .atomic(|outer| {
                    outer.set_kv("cfg:outer", &"kept_value").unwrap();
                    let inner_res: Result<(), String> = outer.atomic(|inner| {
                        inner.set_kv("cfg:inner", &"discarded_value").unwrap();
                        Err("simulated inner failure".to_string())
                    });
                    assert!(inner_res.is_err());
                    Ok(())
                })
                .expect("outer commits cleanly despite rolled-back inner savepoint");

            let outer_val: Option<String> = store.get_kv("cfg:outer").unwrap();
            let inner_val: Option<String> = store.get_kv("cfg:inner").unwrap();
            assert_eq!(outer_val.as_deref(), Some("kept_value"));
            assert!(inner_val.is_none(), "Rolled-back inner savepoint must leave zero residue");

            // Bump `store:schema_version` to 999 to verify forward-incompatibility guard
            store
                .conn
                .execute(
                    "UPDATE kv SET value = '999' WHERE key = 'store:schema_version'",
                    [],
                )
                .unwrap();
        }

        let err = match DshDomainStore::open(&db_path) {
            Ok(_) => panic!("Must refuse opening future incompatible schema version 999"),
            Err(e) => e,
        };
        assert!(err.contains("Unsupported Rust-DSH database schema version 999"));
        let _ = fs::remove_file(&db_path);
    }

    fn s7_turn(turn_id: u64, text: &str, upstream: &str) -> UnifiedChatTurn {
        UnifiedChatTurn {
            turn_id,
            user_message: text.to_string(),
            vivy_reply: format!("{text} xong"),
            auto_intent_kind: "CEO_PAIR_CONVERSATION".to_string(),
            auto_selected_builder: "VIVY_CORE_DIRECT".to_string(),
            auto_selected_critic: "STANDBY_IDLE".to_string(),
            tribunal_stage_gate: "STANDBY_NO_TASK".to_string(),
            tribunal_score_bp: 10_000,
            auto_actions_summary: "s7".to_string(),
            upstream_provider_used: upstream.to_string(),
            latency_ms: 1,
        }
    }

    /// S7 (store side, D2 closed zone): an API worker sees only its own task until the owner
    /// grants more; a chat turn sees API chat records with no task; Vivy sees everything;
    /// lessons inherit the origin and task of their trajectory.
    #[test]
    fn test_s7_memory_gate_api_sees_own_task_then_grants_open_more() {
        use crate::memory_gate::{GrantScope, MemoryReader};
        let db = env::temp_dir().join(format!("vivy_s7_gate_{}.sqlite3", now_epoch_ms()));
        let _ = std::fs::remove_file(&db);
        let mut store = DshDomainStore::open(&db).unwrap();

        store
            .save_chat_turn("web:ceo_console", Some("TKT_OLD"), &s7_turn(1, "khoplenh vivy", "vivy_moe (local://vivy1-native)"), 1)
            .unwrap();
        store
            .save_chat_turn("web:ceo_console", None, &s7_turn(2, "khoplenh api", "qwen-dashscope (qwen-max)"), 2)
            .unwrap();
        // Legacy record: indexed before P1.8, no origin tag.
        store
            .index_fts_document("chat_turn", "3", "web:ceo_console", "legacy", "khoplenh legacy")
            .unwrap();

        let ids = |r: &MemoryReader| -> Vec<String> {
            let mut v: Vec<String> = store
                .search_fts5_for(r, "khoplenh", 10)
                .unwrap()
                .into_iter()
                .map(|h| h.doc_id)
                .collect();
            v.sort();
            v
        };
        let api_new = MemoryReader::api(Some("TKT_NEW"));
        assert_eq!(ids(&MemoryReader::vivy()), ["1", "2", "3"]);
        assert_eq!(ids(&api_new), Vec::<String>::new(), "a worker sees no other task and no chat");
        assert_eq!(ids(&MemoryReader::api(None)), ["2"], "chat sees the API chat zone only");

        // Task grant: records of TKT_OLD, only for the granted task.
        let g_task = store
            .add_memory_grant("TKT_NEW", &GrantScope::Task("TKT_OLD".into()), 10)
            .unwrap();
        assert_eq!(ids(&api_new), ["1"]);
        assert_eq!(ids(&MemoryReader::api(Some("TKT_OTHER"))), Vec::<String>::new());
        assert!(store.revoke_memory_grant(g_task, 11).unwrap());
        assert_eq!(ids(&api_new), Vec::<String>::new(), "revoked grant closes again");

        // Topic grant for everyone.
        store
            .add_memory_grant("*", &GrantScope::Topic("legacy".into()), 12)
            .unwrap();
        assert_eq!(ids(&MemoryReader::api(None)), ["2", "3"]);

        // Lessons inherit the trajectory origin.
        store
            .save_trajectory_trace("TKT_API_1", "asg_1", "s7", 1, 1, 10, 13, "{}", "api:qwen-dashscope")
            .unwrap();
        store
            .save_distilled_lesson(DistilledLessonRowSpec {
                lesson_id: "LSN_S7",
                source_ticket_id: "TKT_API_1",
                skill_tag: "s7_skill",
                domain_scope: "s7",
                status: "verified_playbook",
                baseline_rounds: 2,
                candidate_rounds: 1,
                baseline_tokens: 20,
                candidate_tokens: 10,
                verify_exit_code: 0,
                vskill_id: 1,
                fts_title: "s7 playbook",
                fts_verified_body: Some("playbookbody s7"),
                created_ms: 14,
                value_json: "{}",
            })
            .unwrap();
        assert_eq!(
            store.memory_origin("playbook", "LSN_S7").unwrap(),
            Some(("api:qwen-dashscope".to_string(), Some("TKT_API_1".to_string())))
        );
        // D2: a lesson from task TKT_API_1 is closed to other tasks and to chat, open to its own task.
        let lessons = |r: &MemoryReader| store.search_verified_playbooks_for(r, "playbookbody", 5).unwrap().len();
        assert_eq!(lessons(&MemoryReader::api(None)), 0);
        assert_eq!(lessons(&MemoryReader::api(Some("TKT_API_2"))), 0);
        assert_eq!(lessons(&MemoryReader::api(Some("TKT_API_1"))), 1);
        drop(store);
        let _ = std::fs::remove_file(&db);
    }

    /// P1.8 migration: a v1 database opens as v2, gains the gate tables and keeps its rows.
    #[test]
    fn test_schema_v1_database_migrates_to_v2_keeping_rows() {
        let db = env::temp_dir().join(format!("vivy_s7_migrate_{}.sqlite3", now_epoch_ms()));
        let _ = std::fs::remove_file(&db);
        {
            let mut store = DshDomainStore::open(&db).unwrap();
            store
                .save_chat_turn("web:ceo_console", None, &s7_turn(7, "giu lai", "openrouter"), 1)
                .unwrap();
            store
                .conn
                .execute_batch(
                    "DROP TABLE dsh_memory_origin; DROP TABLE memory_grants;
                     UPDATE kv SET value = '1' WHERE key = 'store:schema_version';",
                )
                .unwrap();
        }
        // The read-only grant lookup must neither migrate nor write a v1 database.
        let bytes_v1 = std::fs::read(&db).unwrap();
        assert!(DshDomainStore::read_memory_grants_readonly(&db).is_empty());
        assert_eq!(std::fs::read(&db).unwrap(), bytes_v1, "read-only lookup wrote the file");
        let store = DshDomainStore::open(&db).unwrap();
        let ver: String = store
            .conn
            .query_row("SELECT value FROM kv WHERE key = 'store:schema_version'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, DSH_STORE_SCHEMA_VERSION.to_string());
        assert!(store.active_memory_grants().unwrap().is_empty());
        assert_eq!(store.search_fts5("giu", 5).unwrap().len(), 1, "old rows survive");
        drop(store);
        let _ = std::fs::remove_file(&db);
    }

    /// Migrate a COPY of a real database: `VIVY_MIGRATE_CHECK_DB=<copy.sqlite3> cargo test -- --ignored`.
    /// Never point it at the live file.
    #[test]
    #[ignore = "needs VIVY_MIGRATE_CHECK_DB pointing at a copy of a real database"]
    fn migrate_copy_of_real_database() {
        let path = std::path::PathBuf::from(env::var("VIVY_MIGRATE_CHECK_DB").expect("set VIVY_MIGRATE_CHECK_DB"));
        let count = |s: &DshDomainStore, t: &str| -> i64 {
            s.conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        };
        let before = {
            let c = Connection::open(&path).unwrap();
            let q = |t: &str| -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap() };
            (q("dsh_ticket"), q("dsh_chat_turn"), q("dsh_distilled_lesson"), q("dsh_search_fts"))
        };
        let store = DshDomainStore::open(&path).unwrap();
        let after = (
            count(&store, "dsh_ticket"),
            count(&store, "dsh_chat_turn"),
            count(&store, "dsh_distilled_lesson"),
            count(&store, "dsh_search_fts"),
        );
        assert_eq!(before, after, "rows must survive the migration");
        assert_eq!(count(&store, "dsh_memory_origin"), 0);
        assert!(store.active_memory_grants().unwrap().is_empty());
        println!("MIGRATE_OK rows(ticket,chat_turn,lesson,fts)={after:?}");
    }

    /// Step 1 (task contract): a validated contract survives a reopen of the SQLite file,
    /// tickets without one keep their old JSON shape, and ended tickets refuse a new contract.
    #[test]
    fn test_task_contract_persists_on_ticket_and_legacy_rows_read_as_none() {
        use crate::task_contract::{AcceptanceCheck, TaskBudget, TaskContract};
        let db_path = temp_sqlite_path("task_contract");
        let mandate = DshMandate {
            strength: DshStrength::Explicit,
            policy_version: "v1".to_string(),
            actor: DshActorRef {
                source: "web".to_string(),
                id: "owner".to_string(),
            },
            scope: "contract_scope".to_string(),
            via: "addressed".to_string(),
        };
        let policy = crate::brain_router::BrainPolicy::default();
        let contract = TaskContract {
            objective: "Sửa lỗi đọc cấu hình rỗng".to_string(),
            negative_scope: vec!["Không đổi API công khai".to_string()],
            allowed_tools: vec![
                "read_workspace_file".to_string(),
                "exec_worktree_cmd".to_string(),
            ],
            acceptance: vec![AcceptanceCheck {
                text: "Test chạy qua".to_string(),
                verify_cmd: Some("cargo test config".to_string()),
            }],
            budget: TaskBudget {
                max_steps: 8,
                max_tokens: 20_000,
            },
        };
        {
            let mut store = DshDomainStore::open(&db_path).unwrap();
            let t = store
                .accept_ticket_from_eval(
                    "TKT_C1",
                    "web:main",
                    "Contract",
                    vec![],
                    mandate.clone(),
                    vec![],
                    1_000,
                )
                .unwrap();
            assert_eq!(t.contract, None);
            // No contract: the stored JSON has no `contract` key (same shape as before step 1).
            let raw = serde_json::to_value(&t).unwrap();
            assert!(raw.get("contract").is_none());
            // Old rows (no key) read back as `None`.
            let legacy: DshTicket = serde_json::from_value(raw).unwrap();
            assert_eq!(legacy.contract, None);

            let validated = contract.clone().validate_for_worker(&policy).unwrap();
            let saved = store.set_ticket_contract("TKT_C1", validated, 2_000).unwrap();
            assert_eq!(saved.contract.as_ref(), Some(&contract));
            assert_eq!(saved.updated_ms, 2_000);

            let missing = contract.clone().validate_for_worker(&policy).unwrap();
            assert!(store.set_ticket_contract("TKT_NOPE", missing, 2_000).is_err());

            // Replacing a contract before the worker starts is allowed.
            let mut tighter = contract.clone();
            tighter.budget.max_steps = 4;
            let v2 = tighter.clone().validate_for_worker(&policy).unwrap();
            let replaced = store.set_ticket_contract("TKT_C1", v2, 2_100).unwrap();
            assert_eq!(replaced.contract, Some(tighter));
            let v1 = contract.clone().validate_for_worker(&policy).unwrap();
            store.set_ticket_contract("TKT_C1", v1, 2_200).unwrap();
        }
        {
            let mut store = DshDomainStore::open(&db_path).unwrap();
            let back = store.get_ticket("TKT_C1").unwrap().unwrap();
            assert_eq!(back.contract, Some(contract.clone()));

            // A worker mid-run keeps the contract it started with.
            store
                .accept_ticket_from_eval(
                    "TKT_C3",
                    "web:main",
                    "Running",
                    vec![],
                    mandate.clone(),
                    vec![],
                    2_900,
                )
                .unwrap();
            store
                .start_ticket_assignment_lease("TKT_C3", "worker-1", None, 30_000, 2_950)
                .unwrap();
            let busy = contract.clone().validate_for_worker(&policy).unwrap();
            let err = store.set_ticket_contract("TKT_C3", busy, 2_960).unwrap_err();
            assert!(err.contains("worker is running"));

            store
                .accept_ticket_from_eval(
                    "TKT_C2",
                    "web:main",
                    "Ended",
                    vec![],
                    mandate,
                    vec![],
                    3_000,
                )
                .unwrap();
            let report = DshAssignmentReport {
                state: DshReportState::Ready,
                summary: "done".to_string(),
                human_question: None,
                verified_receipts_count: 0,
                at_ms: 3_100,
            };
            store
                .complete_ticket_assignment("TKT_C2", report, Some(("owner", "done")), 3_100)
                .unwrap();
            let late = contract.validate_for_worker(&policy).unwrap();
            let err = store.set_ticket_contract("TKT_C2", late, 3_200).unwrap_err();
            assert!(err.contains("has ended"));
            assert_eq!(store.get_ticket("TKT_C2").unwrap().unwrap().contract, None);
        }
        let _ = fs::remove_file(&db_path);
    }
}
