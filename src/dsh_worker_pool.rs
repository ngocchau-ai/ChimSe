//! Rust-DSH `Thin AI Router`, `N + 1 Priority Worker Pool`, and `5s Auto-Background Shell` (`Pha DSH-3`).
//!
//! Direct, zero-bloat Rust port of `dsh-superagent-prototype`:
//! - `docs/003-execution.md` & `src/executor/dsh.ts` (`WorkerSlots`: `N` concurrent worker slots +
//!   `1` extra priority slot reserved for human interactions so background work never blocks a person;
//!   `transient()` 3-try provider retry with exponential backoff; isolated `worker-<ticketId>` worktrees).
//! - `src/executor/background.ts` (`5s Auto-Background Shell`: foreground shell commands run inline
//!   for up to `5_000 ms`; commands exceeding the foreground window automatically transition into
//!   managed background OS jobs with bounded `stdout/stderr` capture, `poll`, `kill` process-tree,
//!   and session cleanup on Assignment end).

use crate::agent_loop::{
    run_autonomous_agent_loop, OpenAiWireMessage, SuperAgentLoopConfig,
};
use crate::dsh_store::{
    now_epoch_ms, DshActorRef, DshAssignmentReport, DshAssignmentState, DshChannelRef,
    DshDomainStore, DshEffectRow, DshMandate, DshReportState, DshStrength, DshThreadRef,
    DshTicket, DshTrigger,
};
use crate::foundry_locks::{RealCommandOutput, SpinedTask};
use crate::organs::ApiProviderVault;
use crate::perpetual_vps::PerpetualVpsOrganism;
use crate::setup_probe::GIT_LOCATION_ENV_VARS;
use crate::EndogenousSuperMemory;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Default DSH foreground command window (`5_000 ms` per `docs/003-execution.md`).
pub const DEFAULT_AUTO_BACKGROUND_MS: u64 = 5_000;

/// Default hard background lifetime (`60 minutes` elastic ceiling for heavy Rust/ML/workspace builds).
pub const DEFAULT_BG_JOB_HARD_LIMIT_MS: u64 = 60 * 60_000;

/// Maximum captured bytes per stream (`8 MB`) so full multi-crate build/test logs are preserved without starving host RAM.
pub const MAX_BG_STREAM_BYTES: usize = 8 * 1024 * 1024;

/// Maximum automatic retries on transient network / LLM provider errors (`TRANSIENT_TRIES = 3`).
pub const MAX_TRANSIENT_PROVIDER_RETRIES: u32 = 3;

/// Compute elastic normal worker slot capacity based on the host's physical/logical CPU parallelism
/// (`available_parallelism().clamp(4, 64)`), honoring `VIVY_MAX_WORKERS` (`1..=256`) when explicitly set.
pub fn elastic_hardware_worker_slots() -> usize {
    if let Ok(raw) = std::env::var("VIVY_MAX_WORKERS") {
        if let Ok(parsed) = raw.trim().parse::<usize>() {
            return parsed.clamp(1, 256);
        }
    }
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8)
        .clamp(4, 64)
}

// ============================================================================
// 1. `5s Auto-Background Shell` Registry (`BackgroundShellRegistry`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BgJobStatus {
    Running,
    Completed { exit_code: i32 },
    Killed { reason: String },
    TimedOut,
}

impl BgJobStatus {
    pub fn is_running(&self) -> bool {
        matches!(self, BgJobStatus::Running)
    }

    pub fn exit_code(&self) -> Option<i32> {
        match self {
            BgJobStatus::Completed { exit_code } => Some(*exit_code),
            BgJobStatus::Killed { .. } => Some(-137),
            BgJobStatus::TimedOut => Some(-124),
            BgJobStatus::Running => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgJobSnapshot {
    pub job_id: String,
    pub owner_session: String,
    pub command: String,
    pub workdir: String,
    pub pid: u32,
    pub status: BgJobStatus,
    pub elapsed_ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub receipt_minted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgJobSummary {
    pub job_id: String,
    pub owner_session: String,
    pub command_preview: String,
    pub pid: u32,
    pub status: BgJobStatus,
    pub elapsed_ms: u64,
}

/// Request specification for running a shell command with automatic background promotion.
#[derive(Debug, Clone)]
pub struct BgShellRunSpec {
    pub owner_session: String,
    pub workdir: PathBuf,
    pub command_line: String,
    pub foreground_wait: Duration,
    pub hard_timeout: Duration,
    pub spined_task: Option<SpinedTask>,
}

/// Outcome of `BackgroundShellRegistry::run_or_auto_background`.
#[derive(Debug, Clone)]
pub enum ShellExecutionOutcome {
    /// Command finished within `foreground_wait` (`<= 5s` by default).
    ForegroundFinished(RealCommandOutput),
    /// Command exceeded `foreground_wait` and is now tracked live in the background registry.
    AutoBackgrounded(BgJobSnapshot),
}

struct SharedStreamBuffer {
    bytes: Vec<u8>,
    truncated: bool,
}

impl SharedStreamBuffer {
    fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(4096),
            truncated: false,
        }
    }

    fn push_slice(&mut self, chunk: &[u8]) {
        if self.bytes.len() >= MAX_BG_STREAM_BYTES {
            self.truncated = true;
            return;
        }
        let room = MAX_BG_STREAM_BYTES - self.bytes.len();
        if chunk.len() <= room {
            self.bytes.extend_from_slice(chunk);
        } else {
            self.bytes.extend_from_slice(&chunk[..room]);
            self.truncated = true;
        }
    }

    fn render_utf8(&self) -> (String, bool) {
        (
            String::from_utf8_lossy(&self.bytes).to_string(),
            self.truncated,
        )
    }
}

struct ManagedBgProcessState {
    status: BgJobStatus,
    ended_instant: Option<Instant>,
    spined_task: Option<SpinedTask>,
    receipt_minted: bool,
}

struct ManagedBgJob {
    job_id: String,
    owner_session: String,
    command: String,
    workdir: PathBuf,
    pid: u32,
    started_instant: Instant,
    child_handle: Mutex<Option<Child>>,
    stdout_buf: Arc<Mutex<SharedStreamBuffer>>,
    stderr_buf: Arc<Mutex<SharedStreamBuffer>>,
    state_cv: (Mutex<ManagedBgProcessState>, Condvar),
}

impl ManagedBgJob {
    fn snapshot(&self) -> BgJobSnapshot {
        let state_guard = self
            .state_cv
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let elapsed = match state_guard.ended_instant {
            Some(end) => end.saturating_duration_since(self.started_instant),
            None => self.started_instant.elapsed(),
        };
        let (stdout, stdout_truncated) = self
            .stdout_buf
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .render_utf8();
        let (stderr, stderr_truncated) = self
            .stderr_buf
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .render_utf8();

        BgJobSnapshot {
            job_id: self.job_id.clone(),
            owner_session: self.owner_session.clone(),
            command: self.command.clone(),
            workdir: self.workdir.to_string_lossy().replace('\\', "/"),
            pid: self.pid,
            status: state_guard.status.clone(),
            elapsed_ms: elapsed.as_millis() as u64,
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
            receipt_minted: state_guard.receipt_minted,
        }
    }

    fn summary(&self) -> BgJobSummary {
        let state_guard = self
            .state_cv
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let elapsed = match state_guard.ended_instant {
            Some(end) => end.saturating_duration_since(self.started_instant),
            None => self.started_instant.elapsed(),
        };
        let preview: String = self
            .command
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(80)
            .collect();
        BgJobSummary {
            job_id: self.job_id.clone(),
            owner_session: self.owner_session.clone(),
            command_preview: preview,
            pid: self.pid,
            status: state_guard.status.clone(),
            elapsed_ms: elapsed.as_millis() as u64,
        }
    }
}

fn kill_os_process_tree(pid: u32, child_mutex: &Mutex<Option<Child>>) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let pid_str = pid.to_string();
        let _ = Command::new("pkill")
            .args(["-KILL", "-P", &pid_str])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("kill")
            .args(["-KILL", &pid_str])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if let Ok(mut guard) = child_mutex.lock() {
        if let Some(ref mut child) = *guard {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_stream_reader<R: Read + Send + 'static>(
    mut pipe: R,
    buf: Arc<Mutex<SharedStreamBuffer>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut g) = buf.lock() {
                        g.push_slice(&chunk[..n]);
                    }
                }
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    })
}

/// Thread-safe registry of live & completed background shell processes across Router & Worker sessions.
pub struct BackgroundShellRegistry {
    next_id: AtomicU64,
    jobs: Mutex<HashMap<String, Arc<ManagedBgJob>>>,
}

impl Default for BackgroundShellRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for BackgroundShellRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.jobs.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("BackgroundShellRegistry")
            .field("tracked_jobs", &count)
            .finish()
    }
}

impl BackgroundShellRegistry {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    /// Execute `spec.command_line` in `spec.workdir`:
    /// - If it finishes within `spec.foreground_wait` (`5s` default), returns `ForegroundFinished` immediately.
    /// - If still running after `spec.foreground_wait`, registers a managed background job (`bg_job_XXXX`)
    ///   with a Watchdog lifetime reaper and returns `AutoBackgrounded` without blocking the caller!
    pub fn run_or_auto_background(
        self: &Arc<Self>,
        spec: BgShellRunSpec,
    ) -> io::Result<ShellExecutionOutcome> {
        fs::create_dir_all(&spec.workdir)?;
        let started_instant = Instant::now();

        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&spec.command_line);
            c
        } else {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&spec.command_line);
            c
        };

        cmd.current_dir(&spec.workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "");
        for git_var in GIT_LOCATION_ENV_VARS {
            cmd.env_remove(git_var);
        }

        let mut child = cmd.spawn()?;
        let pid = child.id();
        let stdout_buf = Arc::new(Mutex::new(SharedStreamBuffer::new()));
        let stderr_buf = Arc::new(Mutex::new(SharedStreamBuffer::new()));

        let out_join = child
            .stdout
            .take()
            .map(|p| spawn_stream_reader(p, Arc::clone(&stdout_buf)));
        let err_join = child
            .stderr
            .take()
            .map(|p| spawn_stream_reader(p, Arc::clone(&stderr_buf)));

        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let job_id = format!("bg_job_{:04}", seq);

        let job = Arc::new(ManagedBgJob {
            job_id: job_id.clone(),
            owner_session: spec.owner_session,
            command: spec.command_line,
            workdir: spec.workdir,
            pid,
            started_instant,
            child_handle: Mutex::new(Some(child)),
            stdout_buf,
            stderr_buf,
            state_cv: (
                Mutex::new(ManagedBgProcessState {
                    status: BgJobStatus::Running,
                    ended_instant: None,
                    spined_task: spec.spined_task,
                    receipt_minted: false,
                }),
                Condvar::new(),
            ),
        });

        // Spawn dedicated process waiter + Elastic Heartbeat Watchdog (`extends lifetime while active & RAM < 95%`)
        let job_for_mon = Arc::clone(&job);
        let mut elastic_deadline = spec.hard_timeout.max(Duration::from_millis(200));
        let max_elastic_cap = elastic_deadline.saturating_mul(4);
        thread::spawn(move || {
            let mut timed_out = false;
            let mut exit_code = -1i32;
            let mut last_stream_bytes = 0usize;
            let mut last_activity_at = Instant::now();

            loop {
                let maybe_exited = {
                    let mut c_guard = job_for_mon
                        .child_handle
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    match c_guard.as_mut() {
                        Some(ch) => match ch.try_wait() {
                            Ok(Some(st)) => Some(st.code().unwrap_or(-1)),
                            Ok(None) => None,
                            Err(_) => Some(-1),
                        },
                        None => Some(-137),
                    }
                };

                if let Some(code) = maybe_exited {
                    exit_code = code;
                    break;
                }

                // Stop immediately if `kill_job` already marked status non-Running
                {
                    let st_guard = job_for_mon
                        .state_cv
                        .0
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if !st_guard.status.is_running() {
                        break;
                    }
                }

                let cur_bytes = job_for_mon
                    .stdout_buf
                    .lock()
                    .map(|b| b.bytes.len())
                    .unwrap_or(0)
                    + job_for_mon
                        .stderr_buf
                        .lock()
                        .map(|b| b.bytes.len())
                        .unwrap_or(0);
                if cur_bytes > last_stream_bytes {
                    last_stream_bytes = cur_bytes;
                    last_activity_at = Instant::now();
                }

                if job_for_mon.started_instant.elapsed() >= elastic_deadline {
                    let ram_load = crate::body_organs::capture_body_summary_c().memory_load_percent;
                    // Elastic rule: extend window if process had recent heartbeat (<30s) AND host RAM < 95%
                    if ram_load < 95
                        && last_activity_at.elapsed() < Duration::from_secs(30)
                        && elastic_deadline < max_elastic_cap
                    {
                        elastic_deadline = (elastic_deadline + Duration::from_secs(30)).min(max_elastic_cap);
                    } else {
                        timed_out = true;
                        kill_os_process_tree(job_for_mon.pid, &job_for_mon.child_handle);
                        break;
                    }
                }

                thread::sleep(Duration::from_millis(15));
            }

            // Ensure stdout/stderr reader threads flush final bytes before notifying waiters
            if let Some(jh) = out_join {
                let _ = jh.join();
            }
            if let Some(jh) = err_join {
                let _ = jh.join();
            }

            let mut st_guard = job_for_mon
                .state_cv
                .0
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if st_guard.status.is_running() {
                st_guard.status = if timed_out {
                    BgJobStatus::TimedOut
                } else {
                    BgJobStatus::Completed { exit_code }
                };
                st_guard.ended_instant = Some(Instant::now());
            }
            job_for_mon.state_cv.1.notify_all();
        });

        // Wait up to `spec.foreground_wait` on the Condvar
        let finished_in_fg = if spec.foreground_wait.is_zero() {
            let st_guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
            !st_guard.status.is_running()
        } else {
            let st_guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
            if !st_guard.status.is_running() {
                true
            } else {
                let (after_wait, _) = job
                    .state_cv
                    .1
                    .wait_timeout_while(st_guard, spec.foreground_wait, |s| s.status.is_running())
                    .unwrap_or_else(|p| p.into_inner());
                !after_wait.status.is_running()
            }
        };

        if finished_in_fg {
            let snap = job.snapshot();
            let timed_out = matches!(snap.status, BgJobStatus::TimedOut);
            let exit_code = snap.status.exit_code().unwrap_or(-1);
            return Ok(ShellExecutionOutcome::ForegroundFinished(
                RealCommandOutput {
                    exit_code,
                    stdout: snap.stdout,
                    stderr: snap.stderr,
                    timed_out,
                    elapsed_ms: snap.elapsed_ms,
                },
            ));
        }

        // Command is still running beyond `foreground_wait` -> register in `BackgroundShellRegistry`!
        {
            let mut map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            // Opportunistically prune finished jobs beyond 128 entries to keep memory bounded
            if map.len() >= 128 {
                let finished_keys: Vec<String> = map
                    .iter()
                    .filter(|(_, j)| {
                        !j.state_cv
                            .0
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .status
                            .is_running()
                    })
                    .take(32)
                    .map(|(k, _)| k.clone())
                    .collect();
                for fk in finished_keys {
                    map.remove(&fk);
                }
            }
            map.insert(job_id, Arc::clone(&job));
        }

        Ok(ShellExecutionOutcome::AutoBackgrounded(job.snapshot()))
    }

    /// Wait up to `wait_up_to` for `job_id` to settle (or return immediately if already settled),
    /// returning the current `BgJobSnapshot`.
    pub fn poll_job(&self, job_id: &str, wait_up_to: Duration) -> Result<BgJobSnapshot, String> {
        let job = {
            let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            map.get(job_id)
                .cloned()
                .ok_or_else(|| format!("BG_JOB_NOT_FOUND: `{}`", job_id))?
        };

        if !wait_up_to.is_zero() {
            let guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
            if guard.status.is_running() {
                let _ = job
                    .state_cv
                    .1
                    .wait_timeout_while(guard, wait_up_to, |s| s.status.is_running());
            }
        }

        Ok(job.snapshot())
    }

    /// Atomically claim the `SpinedTask` of a completed `exit_code == 0` background job exactly once
    /// so `exec_worktree_cmd` (`action: "poll"`) mints a genuine `VerifiedStepReceipt` without duplicates.
    pub fn take_unminted_spined_task_if_succeeded(
        &self,
        job_id: &str,
    ) -> Option<(SpinedTask, String, String)> {
        let job = {
            let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            map.get(job_id).cloned()?
        };
        let mut guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
        if guard.receipt_minted {
            return None;
        }
        if guard.status == (BgJobStatus::Completed { exit_code: 0 }) {
            if let Some(spined) = guard.spined_task.take() {
                guard.receipt_minted = true;
                let (stdout, _) = job
                    .stdout_buf
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .render_utf8();
                let (stderr, _) = job
                    .stderr_buf
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .render_utf8();
                return Some((spined, stdout, stderr));
            }
        }
        None
    }

    /// Terminate a running background job only if it was created by `caller_session`
    /// (`Session-Created Resource Ledger` — blocks cross-session background termination).
    pub fn kill_job_owned(
        &self,
        job_id: &str,
        caller_session: &str,
        reason: &str,
    ) -> Result<BgJobSnapshot, String> {
        let job = {
            let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            map.get(job_id)
                .cloned()
                .ok_or_else(|| format!("BG_JOB_NOT_FOUND: `{}`", job_id))?
        };
        if job.owner_session != caller_session {
            return Err(format!(
                "ERR_FOREIGN_SESSION_RESOURCE: background job `{}` belongs to session `{}`, not caller `{}`",
                job_id, job.owner_session, caller_session
            ));
        }

        {
            let mut guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
            if guard.status.is_running() {
                guard.status = BgJobStatus::Killed {
                    reason: reason.to_string(),
                };
                guard.ended_instant = Some(Instant::now());
            }
        }
        kill_os_process_tree(job.pid, &job.child_handle);
        job.state_cv.1.notify_all();
        Ok(job.snapshot())
    }

    /// Terminate a running background job and its OS process tree immediately (trusted operator/pool teardown).
    pub fn kill_job(&self, job_id: &str, reason: &str) -> Result<BgJobSnapshot, String> {
        let job = {
            let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            map.get(job_id)
                .cloned()
                .ok_or_else(|| format!("BG_JOB_NOT_FOUND: `{}`", job_id))?
        };

        {
            let mut guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
            if guard.status.is_running() {
                guard.status = BgJobStatus::Killed {
                    reason: reason.to_string(),
                };
                guard.ended_instant = Some(Instant::now());
            }
        }
        kill_os_process_tree(job.pid, &job.child_handle);
        job.state_cv.1.notify_all();
        Ok(job.snapshot())
    }

    /// Port of DSH `killJobs(ctx, sessionId, reason)`: kills all live background jobs owned by `owner_session`.
    pub fn kill_owner_jobs(&self, owner_session: &str, reason: &str) -> usize {
        let owned_live: Vec<Arc<ManagedBgJob>> = {
            let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            map.values()
                .filter(|j| {
                    j.owner_session == owner_session
                        && j.state_cv
                            .0
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .status
                            .is_running()
                })
                .cloned()
                .collect()
        };

        let count = owned_live.len();
        for job in owned_live {
            {
                let mut guard = job.state_cv.0.lock().unwrap_or_else(|p| p.into_inner());
                if guard.status.is_running() {
                    guard.status = BgJobStatus::Killed {
                        reason: reason.to_string(),
                    };
                    guard.ended_instant = Some(Instant::now());
                }
            }
            kill_os_process_tree(job.pid, &job.child_handle);
            job.state_cv.1.notify_all();
        }
        count
    }

    pub fn list_jobs(&self, owner_filter: Option<&str>) -> Vec<BgJobSummary> {
        let map = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
        let mut summaries: Vec<BgJobSummary> = map
            .values()
            .filter(|j| match owner_filter {
                Some(owner) => j.owner_session == owner,
                None => true,
            })
            .map(|j| j.summary())
            .collect();
        summaries.sort_by(|a, b| a.job_id.cmp(&b.job_id));
        summaries
    }
}

// ============================================================================
// 2. `DshWorkerSlots` (`N Worker Slots + 1 Priority Human Slot`)
// ============================================================================

/// Direct port of DSH `WorkerSlots` reservation mode (`'launch' | 'wake' | 'person'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotAcquireReason {
    /// Background ticket launch — strictly bounded by `max_normal_workers`.
    Launch,
    /// Bot/CI/webhook wake of an idle ticket — strictly bounded by `max_normal_workers`.
    Wake,
    /// Human interactive turn or person's follow-up — permitted `1` extra priority slot (`max_normal_workers + 1`)
    /// so human messages NEVER wait behind saturated background workers!
    PriorityPerson,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveWorkerSlotInfo {
    pub slot_key: String,
    pub reason: SlotAcquireReason,
    pub started_epoch_ms: i64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotDeferredLater {
    pub used_slots: usize,
    pub max_normal_workers: usize,
}

struct WorkerSlotsInner {
    max_normal_workers: usize,
    active: HashMap<String, ActiveWorkerSlotInfo>,
    paused: bool,
}

/// Exact Rust port of DSH `WorkerSlots` (`src/executor/dsh.ts` lines 171-199) with RAII release guard.
pub struct DshWorkerSlots {
    inner: Mutex<WorkerSlotsInner>,
    slot_freed_cv: Condvar,
}

pub struct WorkerSlotGuard {
    slots: Arc<DshWorkerSlots>,
    slot_key: String,
    owns_release: bool,
}

impl Drop for WorkerSlotGuard {
    fn drop(&mut self) {
        if self.owns_release {
            self.slots.release(&self.slot_key);
        }
    }
}

impl DshWorkerSlots {
    pub fn new(max_normal_workers: usize) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(WorkerSlotsInner {
                max_normal_workers: max_normal_workers.max(1),
                active: HashMap::new(),
                paused: false,
            }),
            slot_freed_cv: Condvar::new(),
        })
    }

    pub fn max_normal_workers(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .max_normal_workers
    }

    pub fn set_paused(&self, paused: bool) {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        g.paused = paused;
        self.slot_freed_cv.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).paused
    }

    pub fn used_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .active
            .len()
    }

    /// How many background `Launch` slots are currently free (`0` when paused or when normal/person slots reach `max`).
    pub fn available_launches(&self) -> usize {
        let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if g.paused {
            return 0;
        }
        g.max_normal_workers.saturating_sub(g.active.len())
    }

    /// Synchronously reserve a worker slot (`N` normal slots + `1` extra `PriorityPerson` slot).
    /// Idempotent if `slot_key` already holds a slot.
    pub fn try_acquire(
        self: &Arc<Self>,
        slot_key: &str,
        reason: SlotAcquireReason,
        summary: &str,
    ) -> Result<WorkerSlotGuard, SlotDeferredLater> {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if g.active.contains_key(slot_key) {
            return Ok(WorkerSlotGuard {
                slots: Arc::clone(self),
                slot_key: slot_key.to_string(),
                owns_release: false,
            });
        }

        if g.paused && reason != SlotAcquireReason::PriorityPerson {
            return Err(SlotDeferredLater {
                used_slots: g.active.len(),
                max_normal_workers: g.max_normal_workers,
            });
        }

        let extra = if reason == SlotAcquireReason::PriorityPerson {
            1
        } else {
            0
        };
        let cap = g.max_normal_workers + extra;
        if g.active.len() >= cap {
            return Err(SlotDeferredLater {
                used_slots: g.active.len(),
                max_normal_workers: g.max_normal_workers,
            });
        }

        g.active.insert(
            slot_key.to_string(),
            ActiveWorkerSlotInfo {
                slot_key: slot_key.to_string(),
                reason,
                started_epoch_ms: now_epoch_ms(),
                summary: summary.chars().take(120).collect(),
            },
        );

        Ok(WorkerSlotGuard {
            slots: Arc::clone(self),
            slot_key: slot_key.to_string(),
            owns_release: true,
        })
    }

    /// Acquire the `+1 PriorityPerson` human slot, waiting boundedly only if another human turn is simultaneously holding the extra slot.
    pub fn acquire_priority_person_bounded(
        self: &Arc<Self>,
        slot_key: &str,
        summary: &str,
        wait_limit: Duration,
    ) -> Result<WorkerSlotGuard, SlotDeferredLater> {
        let deadline = Instant::now() + wait_limit;
        loop {
            match self.try_acquire(slot_key, SlotAcquireReason::PriorityPerson, summary) {
                Ok(guard) => return Ok(guard),
                Err(busy) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(busy);
                    }
                    let rem = deadline.saturating_duration_since(now);
                    let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
                    let _ = self.slot_freed_cv.wait_timeout(g, rem.min(Duration::from_millis(50)));
                }
            }
        }
    }

    pub fn release(&self, slot_key: &str) {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if g.active.remove(slot_key).is_some() {
            self.slot_freed_cv.notify_all();
        }
    }

    pub fn active_snapshots(&self) -> Vec<ActiveWorkerSlotInfo> {
        let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let mut list: Vec<ActiveWorkerSlotInfo> = g.active.values().cloned().collect();
        list.sort_by_key(|a| a.started_epoch_ms);
        list
    }
}

/// Why the owner is alerted; picks the labels of the chat turn on the web console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnerAlert {
    /// The self-correction loop gave up after failed audits.
    CircuitBreaker,
    /// A worker failed for good (non-transient upstream error, or retries used up).
    PermanentFailure,
}

struct OwnerAlertLabels {
    intent: &'static str,
    builder: &'static str,
    critic: &'static str,
    stage_gate: &'static str,
    actions: &'static str,
}

impl OwnerAlert {
    fn labels(self) -> OwnerAlertLabels {
        match self {
            OwnerAlert::CircuitBreaker => OwnerAlertLabels {
                intent: "DSH_CIRCUIT_BREAKER_TRIPPED",
                builder: "vivy_self_correction",
                critic: "AUDIT_GATE",
                stage_gate: "CircuitBreakerTripped",
                actions: "Ngắt mạch sau 3 lần không đạt nghiệm thu • Giữ nhánh làm việc • Chờ chỉ đạo",
            },
            OwnerAlert::PermanentFailure => OwnerAlertLabels {
                intent: "DSH_WORKER_PERMANENT_FAILURE",
                builder: "dsh_worker_pool",
                critic: "UPSTREAM_ERROR",
                stage_gate: "PermanentFailure",
                actions: "Lỗi không tạm thời • Đã đóng việc • Có thể giao lại",
            },
        }
    }
}

/// A run that stopped on its own (rounds ran out or the stall breaker fired) is not done.
/// With a contract the Audit Gate decides as usual. Without one, nothing proves the work, so the
/// run is turned into `Blocked`: the ticket stays open, the worktree is kept, and Vivy (then the
/// owner) is asked how to go on, instead of the run being filed as finished.
pub fn settle_unfinished_run(
    mut outcome: crate::agent_loop::AutonomousLoopOutcome,
    has_contract: bool,
) -> crate::agent_loop::AutonomousLoopOutcome {
    let Some(reason) = outcome.stop_reason.clone() else {
        return outcome;
    };
    let reported_terminal = outcome
        .worker_report
        .as_ref()
        .is_some_and(|r| r.state != DshReportState::Progress);
    if has_contract || reported_terminal || outcome.upstream_error.is_some() {
        return outcome;
    }
    let summary = if outcome.final_reply.trim().is_empty() {
        format!("Dừng giữa chừng ({reason}), chưa xong.")
    } else {
        outcome.final_reply.clone()
    };
    outcome.worker_report = Some(crate::agent_loop::WorkerReportedState {
        state: DshReportState::Blocked,
        summary,
        human_question: Some(format!(
            "Em dừng giữa chừng ({reason}). @OWNER@ muốn em làm tiếp trên nhánh này, đổi cách làm, hay bỏ việc này?"
        )),
    });
    outcome
}

/// A run whose only output is a verdict (a team checker) that ended without giving one (out of
/// steps, or a final reply with no report) is dropped: nothing it left proves the work good or
/// bad, and the gate must not pass it.
pub fn settle_verdict_run(
    mut outcome: crate::agent_loop::AutonomousLoopOutcome,
    verdict_only: bool,
) -> crate::agent_loop::AutonomousLoopOutcome {
    let reason = outcome.stop_reason.clone().unwrap_or_else(|| "no_report".to_string());
    let gave_verdict = outcome
        .worker_report
        .as_ref()
        .is_some_and(|r| r.state != DshReportState::Progress);
    if !verdict_only || gave_verdict || outcome.upstream_error.is_some() {
        return outcome;
    }
    let left: String = outcome.final_reply.trim().chars().take(600).collect();
    outcome.worker_report = Some(crate::agent_loop::WorkerReportedState {
        state: DshReportState::Dropped,
        summary: format!("Dừng trước khi kết luận ({reason}). {left}").trim().to_string(),
        human_question: None,
    });
    outcome
}

/// Port of DSH `transient(error)` (`src/executor/dsh.ts` lines 44-55):
/// Identifies passing network or LLM provider failures (HTTP 408, 429, 500..=504, connection reset/refused/timeout).
pub fn is_transient_upstream_error(err_text: &str) -> bool {
    let lower = err_text.to_ascii_lowercase();
    for needle in [
        "408",
        "429",
        "500",
        "502",
        "503",
        "504",
        "econnreset",
        "econnrefused",
        "etimedout",
        "eai_again",
        "enotfound",
        "epipe",
        "socket hang up",
        "network error",
        "overloaded",
        "rate limit",
        "timed out",
        "timeout",
        "http_connect_error",
        "http_read_error",
        "curl_transport_failed",
    ] {
        if lower.contains(needle) {
            return true;
        }
    }
    false
}

// ============================================================================
// 3. `DshAsyncWorkerPool` (Concurrent Durable `Effects` Dispatcher + Isolated Worktrees)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DshWorkerPoolStatus {
    pub max_normal_workers: usize,
    pub priority_human_extra_slots: usize,
    pub paused: bool,
    pub used_slots: usize,
    pub available_launch_slots: usize,
    pub active_slots: Vec<ActiveWorkerSlotInfo>,
    pub background_shell_jobs: Vec<BgJobSummary>,
    pub completed_tickets_count: u64,
    pub failed_tickets_count: u64,
    pub transient_retries_count: u64,
}

#[derive(Debug, Clone, Default)]
pub struct UpstreamProviderCredentials {
    pub endpoint_url: String,
    pub api_key: String,
    pub model_name: String,
    /// Vault provider id, used to close the provider for the day on a quota error (S8).
    pub provider_id: String,
}

/// Shared daemon state: memory, VPS organism (with the budget governor) and provider vault.
pub type SharedDaemonState =
    Arc<Mutex<(EndogenousSuperMemory, PerpetualVpsOrganism, ApiProviderVault)>>;

/// Step 11: lease of a running ticket. A dead or hung worker loses its ticket after this.
pub const DEFAULT_LEASE_TTL_MS: i64 = 10 * 60_000;
/// Step 11: heartbeat period that renews the lease of a live worker.
pub const DEFAULT_LEASE_RENEW_MS: u64 = 2 * 60_000;

/// Lease token of one run: unique per assignment, so a late result or heartbeat of an old
/// run never passes for the new one.
pub fn lease_token(worker_session_id: &str, assignment_id: &str) -> String {
    format!("{worker_session_id}#{assignment_id}")
}

/// Stops a lease heartbeat thread when dropped or stopped, and clears the ticket's live mark.
pub struct LeaseHeartbeat {
    stop: Arc<AtomicBool>,
    live: Option<(Arc<Mutex<std::collections::HashSet<String>>>, String)>,
}

impl LeaseHeartbeat {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for LeaseHeartbeat {
    fn drop(&mut self) {
        self.stop();
        if let Some((set, id)) = self.live.take() {
            if let Ok(mut g) = set.lock() {
                g.remove(&id);
            }
        }
    }
}

pub struct DshAsyncWorkerPool {
    pub slots: Arc<DshWorkerSlots>,
    pub bg_shells: Arc<BackgroundShellRegistry>,
    pub sqlite_path: PathBuf,
    pub workspace_root: PathBuf,
    pub worktrees_root: PathBuf,
    pub wal_journal_path: PathBuf,
    pub foreground_shell_window_ms: u64,
    /// Step 11: lease of a running ticket; a heartbeat renews it while the worker lives.
    pub lease_ttl_ms: i64,
    /// Step 11: how often the heartbeat renews the lease (well below `lease_ttl_ms`).
    pub lease_renew_ms: u64,
    stop_flag: Arc<AtomicBool>,
    /// Step 11: tickets whose worker thread is alive in this process. They are never recovered
    /// nor launched a second time here (one directory per ticket: no two runs in it).
    live_tickets: Arc<Mutex<std::collections::HashSet<String>>>,
    wake_signal: Arc<(Mutex<u64>, Condvar)>,
    completed_tickets: AtomicU64,
    failed_tickets: AtomicU64,
    transient_retries: AtomicU64,
    vivy1_native_enabled: AtomicBool,
    native_passes_accepted: AtomicU64,
    native_replays_at_8bit: AtomicU64,
    native_dreaming_escalations: AtomicU64,
    /// One batch of mechanical idle work (tier 3 measure, tier 4 dreaming) at a time.
    idle_mechanics_running: Arc<AtomicBool>,
}

impl std::fmt::Debug for DshAsyncWorkerPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DshAsyncWorkerPool")
            .field("sqlite_path", &self.sqlite_path)
            .field("used_slots", &self.slots.used_count())
            .field("max_normal_workers", &self.slots.max_normal_workers())
            .finish()
    }
}

impl DshAsyncWorkerPool {
    pub fn new(
        max_normal_workers: usize,
        sqlite_path: impl Into<PathBuf>,
        workspace_root: impl Into<PathBuf>,
    ) -> Arc<Self> {
        let ws_root = workspace_root.into();
        let wt_root = ws_root.join("worktrees");
        let wal_path = ws_root.join("memory/endogenous_db/agent_step_wal.log");
        let native_env = std::env::var("VIVY1_NATIVE_FALLBACK")
            .ok()
            .map(|s| {
                let v = s.trim();
                !(v == "0" || v.eq_ignore_ascii_case("false"))
            })
            .unwrap_or(true);
        Arc::new(Self {
            slots: DshWorkerSlots::new(max_normal_workers),
            bg_shells: Arc::new(BackgroundShellRegistry::new()),
            sqlite_path: sqlite_path.into(),
            workspace_root: ws_root,
            worktrees_root: wt_root,
            wal_journal_path: wal_path,
            foreground_shell_window_ms: DEFAULT_AUTO_BACKGROUND_MS,
            lease_ttl_ms: DEFAULT_LEASE_TTL_MS,
            lease_renew_ms: DEFAULT_LEASE_RENEW_MS,
            stop_flag: Arc::new(AtomicBool::new(false)),
            live_tickets: Arc::new(Mutex::new(std::collections::HashSet::new())),
            wake_signal: Arc::new((Mutex::new(0), Condvar::new())),
            completed_tickets: AtomicU64::new(0),
            failed_tickets: AtomicU64::new(0),
            transient_retries: AtomicU64::new(0),
            vivy1_native_enabled: AtomicBool::new(native_env),
            native_passes_accepted: AtomicU64::new(0),
            native_replays_at_8bit: AtomicU64::new(0),
            native_dreaming_escalations: AtomicU64::new(0),
            idle_mechanics_running: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Enable or disable native `Vivy-1` local ticket execution when no cloud API key is configured.
    pub fn set_vivy1_native_enabled(&self, enabled: bool) {
        self.vivy1_native_enabled.store(enabled, Ordering::SeqCst);
    }

    /// Return `(passes_accepted, replays_at_8bit, dreaming_escalations)` observed by native workers.
    pub fn native_nps_counters(&self) -> (u64, u64, u64) {
        (
            self.native_passes_accepted.load(Ordering::Relaxed),
            self.native_replays_at_8bit.load(Ordering::Relaxed),
            self.native_dreaming_escalations.load(Ordering::Relaxed),
        )
    }

    /// Autonomous anti-stall self-healing sweep (`M9`): scans live background shell jobs and
    /// terminates any `Running` job whose `elapsed_ms >= max_job_age_ms`, returning healed job IDs.
    pub fn sweep_and_heal_stalled_workers(&self, max_job_age_ms: u64) -> Vec<String> {
        let mut healed = Vec::new();
        let jobs = self.bg_shells.list_jobs(None);
        for job in jobs {
            if job.status.is_running() && job.elapsed_ms >= max_job_age_ms {
                let reason = format!(
                    "AUTONOMOUS_STALL_HEALER: elapsed={}ms >= limit={}ms",
                    job.elapsed_ms, max_job_age_ms
                );
                if self.bg_shells.kill_job(&job.job_id, &reason).is_ok() {
                    healed.push(job.job_id);
                }
            }
        }
        healed
    }

    /// Step 11: renew `ticket_id`'s lease every `lease_renew_ms` while `owner` holds it.
    /// Stops when the returned guard is dropped or when the lease is lost.
    pub fn spawn_lease_heartbeat(&self, ticket_id: &str, owner: &str) -> LeaseHeartbeat {
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut g) = self.live_tickets.lock() {
            g.insert(ticket_id.to_string());
        }
        let guard = LeaseHeartbeat {
            stop: Arc::clone(&stop),
            live: Some((Arc::clone(&self.live_tickets), ticket_id.to_string())),
        };
        let (sqlite_path, ticket_id, owner) =
            (self.sqlite_path.clone(), ticket_id.to_string(), owner.to_string());
        let (ttl, every) = (self.lease_ttl_ms, Duration::from_millis(self.lease_renew_ms.max(10)));
        let pool_stop = Arc::clone(&self.stop_flag);
        thread::spawn(move || loop {
            let started = Instant::now();
            while started.elapsed() < every {
                if stop.load(Ordering::SeqCst) || pool_stop.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let renewed = DshDomainStore::open(&sqlite_path)
                .and_then(|mut s| s.renew_ticket_lease(&ticket_id, &owner, ttl, now_epoch_ms()));
            match renewed {
                Ok(true) => {}
                Ok(false) => {
                    eprintln!("[lease] {ticket_id}: lease lost; heartbeat stops");
                    return;
                }
                Err(e) => eprintln!("[lease] {ticket_id}: renew failed, will retry: {e}"),
            }
        });
        guard
    }

    /// Step 11: does this run (ticket + assignment) still hold the lease? A database error is
    /// retried; if it persists the run is treated as still holding it (its writes would fail
    /// the same way), so finished work is not thrown away on a busy database.
    fn run_still_holds_lease(&self, ticket_id: &str, worker_session_id: &str, assignment_id: &str) -> bool {
        let token = lease_token(worker_session_id, assignment_id);
        for attempt in 0..3 {
            match DshDomainStore::open(&self.sqlite_path).and_then(|s| s.get_ticket(ticket_id)) {
                Ok(Some(t)) => {
                    return t.lease_owner.as_deref() == Some(token.as_str())
                        && matches!(
                            t.assignments.last(),
                            Some(a) if a.id == assignment_id && a.state == DshAssignmentState::Running
                        );
                }
                Ok(None) => return false,
                Err(e) => {
                    eprintln!("[lease] {ticket_id}: lease check failed (attempt {}): {e}", attempt + 1);
                    thread::sleep(Duration::from_millis(200));
                }
            }
        }
        true
    }

    /// Step 11: requeue tickets whose worker lost its lease (crashed or hung). Returns them.
    pub fn recover_expired_leases_once(&self) -> Result<Vec<String>, String> {
        let live: Vec<String> = self
            .live_tickets
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default();
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let ids = store.recover_expired_leases_except(now_epoch_ms(), &live)?;
        if !ids.is_empty() {
            eprintln!("[lease] requeued after an expired lease: {}", ids.join(", "));
            self.notify_dispatcher();
        }
        Ok(ids)
    }

    pub fn notify_dispatcher(&self) {
        let (lock, cv) = &*self.wake_signal;
        let mut g = lock.lock().unwrap_or_else(|p| p.into_inner());
        *g = g.wrapping_add(1);
        cv.notify_all();
    }

    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.notify_dispatcher();
    }

    pub fn status_snapshot(&self) -> DshWorkerPoolStatus {
        DshWorkerPoolStatus {
            max_normal_workers: self.slots.max_normal_workers(),
            priority_human_extra_slots: 1,
            paused: self.slots.is_paused(),
            used_slots: self.slots.used_count(),
            available_launch_slots: self.slots.available_launches(),
            active_slots: self.slots.active_snapshots(),
            background_shell_jobs: self.bg_shells.list_jobs(None),
            completed_tickets_count: self.completed_tickets.load(Ordering::Relaxed),
            failed_tickets_count: self.failed_tickets.load(Ordering::Relaxed),
            transient_retries_count: self.transient_retries.load(Ordering::Relaxed),
        }
    }

    /// Create & enqueue a durable asynchronous `DshTicket` + `"launch"` effect in `< 2 ms`,
    /// immediately waking the worker pool dispatcher without blocking the HTTP/Router caller.
    pub fn enqueue_background_ticket(
        &self,
        title: &str,
        prompt: &str,
        scope: &str,
        actor_id: &str,
        brain: crate::brain_router::TaskBrain,
    ) -> Result<DshTicket, String> {
        self.enqueue_background_ticket_with_contract(title, prompt, scope, actor_id, brain, None)
    }

    /// [`Self::enqueue_background_ticket`] with an optional validated contract stored on the
    /// ticket when it is created (same transaction), so the Audit Gate judges the ticket.
    /// Idle autonomy (A6, `docs/00_CURRENT_ARCHITECTURE.md` §4.2): when no API ticket is active,
    /// first start the mechanical tiers in the background (tier 4 dreaming, tier 3 A/B measure),
    /// then, if the owner's pacing allows, open one model ticket for the lowest tier with work
    /// (2 review, 3 experiment, 5 draft). Returns the ticket id when one was opened.
    pub fn maybe_open_idle_ticket_once(&self) -> Result<Option<String>, String> {
        let policy = crate::brain_router::BrainPolicy::load(&self.workspace_root)?;
        if !policy.idle_autonomy.enabled {
            return Ok(None);
        }
        let now_ms = now_epoch_ms();
        let busy = DshDomainStore::open(&self.sqlite_path)?
            .list_open_tickets()?
            .iter()
            // Busy = an API ticket with a pending or running assignment; an open ticket whose last
            // run ended (failed, or waiting for the owner) does not hold the queue.
            .filter(|t| t.brain == Some(crate::brain_router::TaskBrain::Api) && t.is_active())
            .count();
        if busy == 0 {
            self.spawn_idle_mechanics(policy.idle_autonomy.experiment_gate_cmd.clone());
        }
        let conn = rusqlite::Connection::open(&self.sqlite_path).map_err(|e| e.to_string())?;
        let (runs_today, last_run) = crate::idle_autonomy::run_stats(&conn, now_ms)?;
        let state = crate::idle_autonomy::IdleState {
            busy_api_tickets: busy,
            runs_today,
            last_run_ms: last_run,
            review: crate::idle_autonomy::review_candidate(&conn, now_ms)?,
            experiment: self.idle_experiment_candidate(&conn)?,
        };
        let mission = match crate::idle_autonomy::decide(&policy.idle_autonomy, &state, now_ms) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        };
        let contract = crate::task_contract::TaskContract::for_chat_ticket(&mission.prompt, &mission.verify_cmd, &policy)
            .map_err(|issues| format!("idle contract rejected: {issues:?}"))?;
        let tkt = self.enqueue_background_ticket_with_contract(
            &mission.title,
            &mission.prompt,
            crate::idle_autonomy::IDLE_SCOPE,
            "idle_autonomy",
            crate::brain_router::TaskBrain::Api,
            Some(contract),
        )?;
        crate::idle_autonomy::record_run(&conn, &tkt.id, mission.tier, mission.source_ticket.as_deref(), now_ms)?;
        eprintln!("[idle] queue empty: opened tier-{} ticket {} (api)", mission.tier, tkt.id);
        Ok(Some(tkt.id))
    }

    /// Newest finished tier-2 review whose file passed its check and has no experiment yet.
    fn idle_experiment_candidate(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<Option<crate::idle_autonomy::ExperimentSource>, String> {
        let store = DshDomainStore::open(&self.sqlite_path)?;
        for (review_tkt, reviewed) in crate::idle_autonomy::reviews_without_experiment(conn)? {
            // Experiment on the owner's work only once it is in the workspace; before that a branch
            // from the workspace would just redo it.
            let owner_wt = store.get_ticket(&reviewed)?.and_then(|t| t.worktree_dir);
            if !owner_wt.is_some_and(|w| crate::idle_autonomy::owner_work_landed(&self.workspace_root, Path::new(&w))) {
                continue;
            }
            let Some(t) = store.get_ticket(&review_tkt)? else { continue };
            if t.ended.as_ref().map(|e| e.outcome.as_str()) != Some("completed") {
                continue;
            }
            let Some(wt) = t.worktree_dir.as_deref() else { continue };
            let file = Path::new(wt).join(crate::idle_autonomy::review_file(&reviewed));
            let Ok(text) = fs::read_to_string(&file) else { continue };
            if crate::idle_autonomy::section_count(&text) >= 3 {
                return Ok(Some(crate::idle_autonomy::ExperimentSource {
                    review_ticket_id: review_tkt,
                    review_text: text,
                }));
            }
        }
        Ok(None)
    }

    /// Tier 4 (dreaming: distil verified trajectories) and the tier-3 A/B measure. Both run
    /// commands and can take minutes, so they run on their own thread, one batch at a time.
    fn spawn_idle_mechanics(&self, gate: Option<String>) {
        if self.idle_mechanics_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = Arc::clone(&self.idle_mechanics_running);
        let sqlite = self.sqlite_path.clone();
        let ws = self.workspace_root.clone();
        let wts = self.worktrees_root.clone();
        let wal = self.wal_journal_path.clone();
        std::thread::spawn(move || {
            if let Err(e) = run_idle_mechanics(&sqlite, &ws, &wts, &wal, gate.as_deref()) {
                eprintln!("[idle] {e}");
            }
            running.store(false, Ordering::Release);
        });
    }

    /// Run the mechanical idle tiers once on this thread (tests and the bench call it directly).
    /// Shares the background run's guard, so a call never measures the same A/B twice.
    pub fn run_idle_mechanics_now(&self) -> Result<IdleMechanicsReport, String> {
        let gate = crate::brain_router::BrainPolicy::load(&self.workspace_root)?.idle_autonomy.experiment_gate_cmd;
        if self.idle_mechanics_running.swap(true, Ordering::AcqRel) {
            return Err("idle mechanics already running".into());
        }
        let out = run_idle_mechanics(
            &self.sqlite_path,
            &self.workspace_root,
            &self.worktrees_root,
            &self.wal_journal_path,
            gate.as_deref(),
        );
        self.idle_mechanics_running.store(false, Ordering::Release);
        out
    }

    pub fn enqueue_background_ticket_with_contract(
        &self,
        title: &str,
        prompt: &str,
        scope: &str,
        actor_id: &str,
        brain: crate::brain_router::TaskBrain,
        contract: Option<crate::task_contract::ValidatedContract>,
    ) -> Result<DshTicket, String> {
        self.enqueue_ticket_on_branch(title, prompt, scope, actor_id, brain, contract, None)
    }

    /// Like [`Self::enqueue_background_ticket_with_contract`], but with `base_ref` the ticket's
    /// worktree starts from that branch instead of the workspace HEAD. The agent layer uses it to
    /// hand one agent's committed work to the next. The worktree exists before the ticket does,
    /// so no worker can start on an empty one.
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_ticket_on_branch(
        &self,
        title: &str,
        prompt: &str,
        scope: &str,
        actor_id: &str,
        brain: crate::brain_router::TaskBrain,
        contract: Option<crate::task_contract::ValidatedContract>,
        base_ref: Option<&str>,
    ) -> Result<DshTicket, String> {
        let now_ms = now_epoch_ms();
        // One counter for the whole process: two pools opening a ticket in the same
        // millisecond got the same id, hence the same `wt_<slug>` worktree.
        // The pid is mixed in so two processes (or a restart) rarely share a sequence.
        static PROCESS_TICKET_SEQ: AtomicU64 = AtomicU64::new(1);
        let pid_base = u64::from(std::process::id() % 1_000) * 100_000;
        let seq = pid_base + PROCESS_TICKET_SEQ.fetch_add(1, Ordering::Relaxed);
        let tkt_id = format!("TKT_BG_{}_{:04}", now_ms % 1_000_000, seq);
        let trig_id = format!("trig_{}", tkt_id);
        if let Some(base) = base_ref {
            self.add_worktree_from(&sanitize_worker_slug(&tkt_id), base)?;
        }
        let thread_ref = DshThreadRef {
            source: "worker_thread".to_string(),
            id: tkt_id.clone(),
        };
        let thread_key = thread_ref.thread_key();
        let chan = DshChannelRef {
            source: "web".to_string(),
            thread: "ceo_console".to_string(),
            target_address: "ceo_chat_stream".to_string(),
        };

        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let trigger = DshTrigger {
            id: trig_id.clone(),
            dedup_key: format!("bg_ticket_dedup:{}", tkt_id),
            source: "web_router".to_string(),
            threads: vec![thread_ref],
            actor: DshActorRef {
                source: "web".to_string(),
                id: actor_id.to_string(),
            },
            human: true,
            addressed: Some("direct".to_string()),
            at_ms: now_ms,
            text: prompt.to_string(),
            channel: Some(chan.clone()),
        };
        let _ = store.ingest_trigger_and_route(&trigger)?;

        let mandate = DshMandate {
            strength: DshStrength::Explicit,
            policy_version: "rust-dsh-v1".to_string(),
            actor: DshActorRef {
                source: "web".to_string(),
                id: actor_id.to_string(),
            },
            scope: scope.to_string(),
            via: "explicit_async_ticket".to_string(),
        };

        let ticket = store.accept_ticket_with_brain_and_contract(
            &tkt_id,
            &thread_key,
            title,
            vec![trig_id],
            mandate,
            vec![chan],
            Some(brain),
            contract,
            now_ms,
        )?;

        self.notify_dispatcher();
        Ok(ticket)
    }

    /// Make the worktree for `slug` from `base` (a branch or commit of the workspace repo).
    fn add_worktree_from(&self, slug: &str, base: &str) -> Result<(), String> {
        // The base reaches git as an argument: only a plain local branch name, never an option.
        let plain = !base.is_empty()
            && !base.starts_with('-')
            && !base.contains("..")
            && base.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'));
        if !plain {
            return Err(format!("base branch `{base}` is not a plain branch name"));
        }
        let (path, branch) = crate::agent_loop::worktree_location(&self.worktrees_root, slug);
        fs::create_dir_all(&self.worktrees_root).map_err(|e| e.to_string())?;
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.workspace_root)
            .args(["worktree", "add", "-B", &branch])
            .arg(&path)
            .arg(base)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("git worktree add: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "git worktree add from {base}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// List open and recent tickets from `DshDomainStore` (`list_tickets` action of `dsh_ticket_control`).
    pub fn list_tickets(&self, limit: usize) -> Result<Vec<DshTicket>, String> {
        let store = DshDomainStore::open(&self.sqlite_path)?;
        store.list_recent_tickets(limit)
    }

    /// Inspect full details of one `DshTicket` (`inspect_ticket` action of `dsh_ticket_control`).
    pub fn inspect_ticket(&self, ticket_id: &str) -> Result<Option<DshTicket>, String> {
        let store = DshDomainStore::open(&self.sqlite_path)?;
        store.get_ticket(ticket_id)
    }

    /// Stop an open/running `DshTicket`, cancel pending `"launch"` effects in SQLite,
    /// and kill any active background shell subprocesses owned by `worker-<ticket_id>`.
    pub fn stop_ticket(
        &self,
        ticket_id: &str,
        reason: &str,
    ) -> Result<(DshTicket, usize), String> {
        let now_ms = now_epoch_ms();
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let stopped_tkt = store.stop_ticket(ticket_id, reason, now_ms)?;
        let owner_session = format!("worker-{}", ticket_id);
        let killed_bg_jobs = self
            .bg_shells
            .kill_owner_jobs(&owner_session, "human_stop_ticket");
        Ok((stopped_tkt, killed_bg_jobs))
    }

    /// Retry a stopped/failed/interrupted `DshTicket` by creating a new `Pending` `DshAssignment`,
    /// enqueueing `"launch"`, and immediately waking the worker pool dispatcher.
    pub fn retry_ticket(
        &self,
        ticket_id: &str,
        note: Option<&str>,
    ) -> Result<DshTicket, String> {
        let now_ms = now_epoch_ms();
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let retried = store.retry_ticket(ticket_id, note, now_ms)?;
        self.notify_dispatcher();
        Ok(retried)
    }

    /// Attach a context `DshTicketInput` (`kind = "note"`) onto `ticket_id`.
    pub fn attach_note(
        &self,
        ticket_id: &str,
        note_text: &str,
        actor_id: &str,
    ) -> Result<DshTicket, String> {
        let now_ms = now_epoch_ms();
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        store.attach_ticket_note(ticket_id, note_text, actor_id, now_ms)
    }

    /// Step 9: deliver pending outbox messages. `web` (and any channel without its own
    /// transport) goes to the owner's console chat; `telegram` goes through the Telegram
    /// gateway when it is configured (never over the network in tests). Immediate messages go
    /// now; digests are grouped per channel.
    pub fn dispatch_outbox_once(
        &self,
        shared_state: Option<&SharedDaemonState>,
        allow_live_network: bool,
    ) -> Result<crate::outbox_dispatch::DispatchReport, String> {
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let now = now_epoch_ms();
        let sqlite_path = self.sqlite_path.clone();
        crate::outbox_dispatch::dispatch_once(&mut store, now, |chan, text| {
            // Telegram when it is configured; otherwise the message falls back to the console
            // so an urgent one is never lost to a missing config.
            let telegram_cfg = (chan.source == "telegram")
                .then(|| std::path::Path::new(crate::telegram_gateway::DEFAULT_TELEGRAM_CONFIG_PATH))
                .filter(|p| p.is_file())
                .and_then(|p| crate::telegram_gateway::load_or_init_telegram_config(p).ok())
                .filter(|c| c.enabled && !c.bot_token.trim().is_empty());
            if let Some(cfg) = telegram_cfg {
                crate::telegram_gateway::send_plain_text_checked(&cfg, text, allow_live_network)
            } else {
                let Some(state) = shared_state else {
                    return Err("console not attached".to_string());
                };
                let mut guard = state.lock().map_err(|_| "state lock poisoned".to_string())?;
                let vault = &mut guard.2;
                let turn = crate::organs::UnifiedChatTurn {
                    turn_id: (vault.chat_history.len() + 1) as u64,
                    user_message: String::new(),
                    vivy_reply: text.to_string(),
                    auto_intent_kind: "DSH_OUTBOX_DELIVERY".to_string(),
                    auto_selected_builder: "vivy_outbox".to_string(),
                    auto_selected_critic: String::new(),
                    tribunal_stage_gate: "Delivered".to_string(),
                    tribunal_score_bp: 0,
                    auto_actions_summary: String::new(),
                    upstream_provider_used: String::new(),
                    latency_ms: 0,
                };
                vault.chat_history.push(turn.clone());
                if let Ok(mut s) = DshDomainStore::open(&sqlite_path) {
                    let _ = s.save_chat_turn("web:ceo_console", None, &turn, now);
                }
                Ok(())
            }
        })
    }

    /// Queue a digest note (information, not a question) on the ticket's first channel.
    fn queue_digest_note(&self, store: &mut DshDomainStore, ticket: &DshTicket, text: &str) {
        let chan = ticket.channels.first().cloned().unwrap_or(DshChannelRef {
            source: "web".to_string(),
            thread: "ceo_console".to_string(),
            target_address: "ceo_chat_stream".to_string(),
        });
        let now = now_epoch_ms();
        static DIGEST_SEQ: AtomicU64 = AtomicU64::new(0);
        let id = format!(
            "outbox_digest_{}_{}_{}",
            ticket.id,
            now,
            DIGEST_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        // Worker text can carry a key; mask it before it leaves for any channel.
        let text = crate::audit_gate::redact_secrets(&crate::brain_router::personalize(text));
        if let Err(e) = store.queue_outbound(&id, Some(&ticket.id), chan, &text, crate::dsh_store::Urgency::Digest, now) {
            eprintln!("[outbox] {}: digest note not queued: {e}", ticket.id);
        }
    }

    /// Add or replace a scheduled job (step 8). Returns its first due time (epoch ms).
    pub fn schedule_job(&self, job: &crate::scheduler::ScheduledJob) -> Result<i64, String> {
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let due = crate::scheduler::schedule_job(&mut store, job, now_epoch_ms())?;
        self.notify_dispatcher();
        Ok(due)
    }

    /// Remove a scheduled job. `true` if it existed.
    pub fn cancel_job(&self, job_id: &str) -> Result<bool, String> {
        crate::scheduler::cancel_job(&DshDomainStore::open(&self.sqlite_path)?, job_id)
    }

    /// Scheduled jobs and their next due time, soonest first.
    pub fn list_jobs(&self) -> Result<Vec<(crate::scheduler::ScheduledJob, i64)>, String> {
        crate::scheduler::list_jobs(&DshDomainStore::open(&self.sqlite_path)?)
    }

    /// Open a background ticket for every job due now (the daemon calls this each tick; it only
    /// reads the queue when nothing is due). Returns the ids of the tickets opened.
    pub fn fire_due_jobs_once(&self) -> Result<Vec<String>, String> {
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let (fired, errors) = crate::scheduler::take_due_jobs(&mut store, now_epoch_ms(), 8)?;
        for e in errors {
            eprintln!("[scheduler] {e}");
        }
        let mut opened = Vec::new();
        if fired.is_empty() {
            return Ok(opened);
        }
        let open_tickets: Vec<DshTicket> = store
            .list_recent_tickets(500)?
            .into_iter()
            .filter(|t| t.is_open())
            .collect();
        for f in fired {
            // No overlap: while the previous run of this job is open, skip this slot.
            let tag = crate::scheduler::job_tag(&f.job.id);
            if open_tickets.iter().any(|t| t.inputs.iter().any(|i| i.text.contains(&tag))) {
                eprintln!("[scheduler] {}: previous run still open; slot skipped", f.job.id);
                continue;
            }
            let prompt = format!("{tag}, lượt {}] {}", f.due_ms, f.job.description);
            match self.enqueue_background_ticket(
                &f.job.title,
                &prompt,
                &f.job.workspace,
                &f.job.actor_id,
                f.job.brain,
            ) {
                Ok(t) => opened.push(t.id),
                Err(e) => {
                    eprintln!("[scheduler] {}: cannot open the ticket, retry in 1 min: {e}", f.job.id);
                    if let Err(e) = crate::scheduler::retry_later(&mut store, &f.job, now_epoch_ms()) {
                        eprintln!("[scheduler] {}: retry not saved, firing lost: {e}", f.job.id);
                    }
                }
            }
        }
        Ok(opened)
    }

    /// Deliver a direct human answer/reply into a `Blocked` / `Waiting` (or open) `DshTicket`,
    /// automatically scheduling a resume `"launch"` in the preserved `git worktree` and waking the dispatcher!
    pub fn reply_ticket(
        &self,
        ticket_id: &str,
        reply_text: &str,
        actor_id: &str,
    ) -> Result<(DshTicket, bool), String> {
        let now_ms = now_epoch_ms();
        let mut store = DshDomainStore::open(&self.sqlite_path)?;
        let (updated, launched_resume) =
            store.reply_to_ticket(ticket_id, reply_text, actor_id, now_ms)?;
        if launched_resume {
            self.notify_dispatcher();
        }
        Ok((updated, launched_resume))
    }

    /// Claim ready `"launch"` effects up to `available_launches()` and spawn real parallel OS worker threads
    /// executing `run_autonomous_agent_loop` in isolated per-ticket `git worktree`s!
    pub fn pump_due_launches_once(
        self: &Arc<Self>,
        provider_opt: Option<UpstreamProviderCredentials>,
        shared_daemon_state: Option<
            Arc<Mutex<(EndogenousSuperMemory, PerpetualVpsOrganism, ApiProviderVault)>>,
        >,
    ) -> Result<usize, String> {
        if self.stop_flag.load(Ordering::Relaxed) {
            return Ok(0);
        }

        // RAM governor (`M9`). A local Vivy ticket loads the model, so it waits in the red zone
        // (`>85%` RAM or `<2GB` free). An API ticket only runs tools (builds, tests), so it waits
        // only when the host is near the edge (`>=95%` RAM or `<1GB` free).
        #[cfg(not(test))]
        let (ram_red_for_vivy, ram_critical) = {
            let snap = crate::body_organs::capture_body_summary_c();
            let gov = crate::vivy1_swarm::evaluate_autonomous_health_governor(
                snap.memory_load_percent,
                snap.available_ram_mb,
                snap.logical_cores,
            );
            (
                gov.accept_new_bg_tickets == 0,
                snap.memory_load_percent >= 95 || snap.available_ram_mb < 1_024,
            )
        };
        #[cfg(test)]
        let (ram_red_for_vivy, ram_critical) = (false, false);
        if ram_critical {
            let store = DshDomainStore::open(&self.sqlite_path)?;
            let now_ms = now_epoch_ms();
            let due = store.claim_due_effects("launch", now_ms, 4, false)?;
            for row in due {
                let _ = store.defer_effect_later(
                    &row.kind,
                    &row.effect_key,
                    row.seq,
                    row.generation,
                    5_000,
                    now_ms,
                );
            }
            return Ok(0);
        }

        let store = DshDomainStore::open(&self.sqlite_path)?;
        let now_ms = now_epoch_ms();
        let free_launches = self.slots.available_launches();

        // If all N normal worker slots are full (or paused), defer due launches cleanly via DSH `Later` (`attempts` unchanged)
        if free_launches == 0 {
            let due = store.claim_due_effects("launch", now_ms, 4, false)?;
            for row in due {
                let _ = store.defer_effect_later(
                    &row.kind,
                    &row.effect_key,
                    row.seq,
                    row.generation,
                    1_000,
                    now_ms,
                );
            }
            return Ok(0);
        }

        let provider_opt_valid = match provider_opt {
            Some(p)
                if !p.api_key.trim().is_empty()
                    && !p.api_key.starts_with("sk-or-v1-synthetic")
                    && !p.endpoint_url.starts_with("local://") =>
            {
                Some(p)
            }
            _ => None,
        };

        // Brain router decides per ticket (D3) from the ticket's own `brain` field: `api` uses the
        // dispatcher's API credentials, else Vivy (labelled failover), else an honest hold; `vivy`
        // uses Vivy only; a ticket without a choice is held until the owner picks one.
        // Each brain is routed at most once per pump, so Vivy is probed at most once.
        let native_on = self.vivy1_native_enabled.load(Ordering::Relaxed);
        let api_label = provider_opt_valid.as_ref().map(|p| p.model_name.clone());
        let mut route_cache: [Option<Result<bool, String>>; 2] = [None, None];
        let mut route_ticket =
            |brain: Option<crate::brain_router::TaskBrain>| -> Result<bool, String> {
                use crate::brain_router::{RouteError, RouteRequest, TaskBrain};
                let brain = brain.ok_or_else(|| RouteError::MissingBrainChoice.to_string())?;
                let slot = match brain {
                    TaskBrain::Api => 0,
                    TaskBrain::Vivy => 1,
                };
                if let Some(cached) = &route_cache[slot] {
                    return cached.clone();
                }
                let routed = crate::brain_router::select_with_resolved_api(
                    RouteRequest::Task(brain),
                    api_label.as_deref(),
                    || {
                        if native_on {
                            crate::brain_router::vivy_native_readiness()
                        } else {
                            crate::brain_router::VivyReadiness::NotReady {
                                reason: "Vivy brain disabled for this worker pool".to_string(),
                            }
                        }
                    },
                )
                .map(|d| {
                    if !d.fallback_from.is_empty() {
                        eprintln!(
                            "[brain_router] ticket launch ({}) -> {} after skipping {:?}",
                            brain.code(),
                            d.source.code(),
                            d.fallback_from
                        );
                    }
                    matches!(d.source, crate::brain_router::BrainSource::VivyMoe { .. })
                })
                .map_err(|e| e.to_string());
                route_cache[slot] = Some(routed.clone());
                routed
            };

        let claimed_rows = store.claim_due_effects("launch", now_ms, free_launches, false)?;
        drop(store);

        let mut launched_count = 0usize;
        for row in claimed_rows {
            let (ticket_id, assignment_id) = match parse_launch_payload(&row.payload_json) {
                Some(pair) => pair,
                None => {
                    if let Ok(s) = DshDomainStore::open(&self.sqlite_path) {
                        let _ = s.complete_effect(&row.kind, &row.effect_key, row.seq, row.generation);
                    }
                    continue;
                }
            };

                //Verify ticket & assignment are still live and `Pending` (mirrors `launchQueued` in `src/executor/dsh.ts` line 270)
            let (ticket, prompt_text) = {
                let s = DshDomainStore::open(&self.sqlite_path)?;
                let tkt_opt = s.get_ticket(&ticket_id)?;
                let valid_tkt = match tkt_opt {
                    Some(t)
                        if t.is_open()
                            && t.assignments
                                .last()
                                .map(|a| {
                                    a.id == assignment_id && a.state == DshAssignmentState::Pending
                                })
                                .unwrap_or(false) =>
                    {
                        t
                    }
                    _ => {
                        let _ =
                            s.complete_effect(&row.kind, &row.effect_key, row.seq, row.generation);
                        continue;
                    }
                };
                let mut context_blocks: Vec<String> = Vec::new();
                for inp in &valid_tkt.inputs {
                    let t = inp.text.trim();
                    if !t.is_empty() {
                        context_blocks.push(t.to_string());
                    }
                }
                for (idx, prev_asg) in valid_tkt.assignments.iter().enumerate() {
                    if let Some(ref rep) = prev_asg.report {
                        let q_suffix = rep
                            .human_question
                            .as_deref()
                            .map(|q| format!(" | Question asked: {}", q))
                            .unwrap_or_default();
                        context_blocks.push(format!(
                            "[Previous Assignment #{} ({:?})]: {}{}",
                            idx + 1,
                            rep.state,
                            rep.summary,
                            q_suffix
                        ));
                    }
                }
                let trig_text = if context_blocks.is_empty() {
                    valid_tkt.title.clone()
                } else if context_blocks.len() == 1 {
                    context_blocks.remove(0)
                } else {
                    context_blocks.join("\n\n---\n")
                };
                (valid_tkt, trig_text)
            };

            let use_vivy1_native = match route_ticket(ticket.brain) {
                Ok(native) => native,
                Err(e) => {
                    // Truthful hold: never fake completion when the chosen brain is unavailable.
                    eprintln!("[brain_router] ticket {} held: {e}", ticket.id);
                    if let Ok(s) = DshDomainStore::open(&self.sqlite_path) {
                        let _ = s.defer_effect_later(
                            &row.kind,
                            &row.effect_key,
                            row.seq,
                            row.generation,
                            5_000,
                            now_epoch_ms(),
                        );
                    }
                    continue;
                }
            };

            if use_vivy1_native && ram_red_for_vivy {
                eprintln!("[ram] ticket {} (vivy) waits: host RAM in the red zone", ticket.id);
                if let Ok(s) = DshDomainStore::open(&self.sqlite_path) {
                    let _ = s.defer_effect_later(
                        &row.kind,
                        &row.effect_key,
                        row.seq,
                        row.generation,
                        5_000,
                        now_epoch_ms(),
                    );
                }
                continue;
            }

            let worker_session_id = format!("worker-{}", ticket.id);
            let still_live = self.live_tickets.lock().map(|g| g.contains(&ticket.id)).unwrap_or(false);
            if still_live {
                // The previous run's thread has not exited yet: wait, never two runs at once.
                if let Ok(s) = DshDomainStore::open(&self.sqlite_path) {
                    let _ = s.defer_effect_later(&row.kind, &row.effect_key, row.seq, row.generation, 500, now_epoch_ms());
                }
                continue;
            }
            let run_token = lease_token(&worker_session_id, &row.effect_key);
            let slot_guard = match self.slots.try_acquire(
                &worker_session_id,
                SlotAcquireReason::Launch,
                &ticket.title,
            ) {
                Ok(g) => g,
                Err(_) => {
                    if let Ok(s) = DshDomainStore::open(&self.sqlite_path) {
                        let _ = s.defer_effect_later(
                            &row.kind,
                            &row.effect_key,
                            row.seq,
                            row.generation,
                            500,
                            now_epoch_ms(),
                        );
                    }
                    continue;
                }
            };

            let wt_slug = sanitize_worker_slug(&ticket.id);
            let wt_dir_str = self
                .worktrees_root
                .join(format!("wt_{}", wt_slug))
                .to_string_lossy()
                .replace('\\', "/");

            // Lease assignment as `Running` in SQLite BEFORE spawning worker thread, pushing effect `due_ms` forward by lease TTL
            {
                let mut s = DshDomainStore::open(&self.sqlite_path)?;
                let lease_now = now_epoch_ms();
                s.start_ticket_assignment_lease(
                    &ticket.id,
                    &run_token,
                    Some(&wt_dir_str),
                    self.lease_ttl_ms,
                    lease_now,
                )?;
                let _ = s.defer_effect_later(
                    &row.kind,
                    &row.effect_key,
                    row.seq,
                    row.generation,
                    self.lease_ttl_ms,
                    lease_now,
                );
            }

            let pool_clone = Arc::clone(self);
            let daemon_state_clone = shared_daemon_state.clone();
            let effect_row = row.clone();

            // Step 11: the heartbeat lives exactly as long as the worker thread.
            let heartbeat = self.spawn_lease_heartbeat(&ticket.id, &run_token);
            if use_vivy1_native {
                thread::spawn(move || {
                    let _heartbeat = heartbeat;
                    pool_clone.run_single_ticket_worker_native(
                        slot_guard,
                        worker_session_id,
                        ticket,
                        prompt_text,
                        effect_row,
                    );
                });
            } else if let Some(creds) = provider_opt_valid.clone() {
                thread::spawn(move || {
                    let _heartbeat = heartbeat;
                    pool_clone.run_single_ticket_worker(
                        slot_guard,
                        worker_session_id,
                        wt_slug,
                        ticket,
                        prompt_text,
                        effect_row,
                        creds,
                        daemon_state_clone,
                    );
                });
            }

            launched_count += 1;
        }

        Ok(launched_count)
    }

    /// Evaluate a single native ticket checkpoint under the 2-Pass NPS Gate (`Accept` / `ReplayAt8Bit` / `DreamingRequired`),
    /// writing a normalized dreaming outcome JSON under `memory/dreaming_queue/` whenever Pass 2 escalates to Dreaming.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_and_route_native_ticket_checkpoint(
        &self,
        ticket_id: &str,
        task_label: &str,
        prompt_text: &str,
        reply_text: &str,
        nps_quality_bp: u16,
        repetition_bp: u16,
        mechanical_exit_code: i32,
        current_pass: u8,
        routed_pod: &str,
        trigger_self_reorg_now: bool,
    ) -> Result<(crate::vivy1_bridge::TwoPassEvalDecision, Option<PathBuf>), String> {
        let brain_cfg = crate::vivy1_bridge::Vivy1BrainConfig::default();
        let decision = crate::vivy1_bridge::evaluate_two_pass_nps_gate(
            nps_quality_bp,
            repetition_bp,
            mechanical_exit_code,
            current_pass,
            routed_pod,
            &brain_cfg.thresholds,
        );
        match decision.action {
            crate::vivy1_bridge::NpsSupervisionAction::Accept => {
                self.native_passes_accepted.fetch_add(1, Ordering::Relaxed);
                Ok((decision, None))
            }
            crate::vivy1_bridge::NpsSupervisionAction::ReplayAt8Bit => {
                self.native_replays_at_8bit.fetch_add(1, Ordering::Relaxed);
                Ok((decision, None))
            }
            crate::vivy1_bridge::NpsSupervisionAction::DreamingRequired => {
                self.native_dreaming_escalations
                    .fetch_add(1, Ordering::Relaxed);
                let dreaming_dir = self.workspace_root.join("memory/dreaming_queue");
                let cfg_opt = if trigger_self_reorg_now {
                    Some(&brain_cfg)
                } else {
                    None
                };
                let esc = crate::dsh_distiller::escalate_failed_trajectory_to_dreaming(
                    &dreaming_dir,
                    ticket_id,
                    task_label,
                    prompt_text,
                    reply_text,
                    &decision,
                    cfg_opt,
                )?;
                Ok((decision, Some(esc.outcome_json_path)))
            }
        }
    }

    /// Step 6 after a failed audit: diagnose the root cause, then either store a corrective
    /// delta and schedule a fresh retry (1st and 2nd failure since the owner's last word), or trip
    /// the breaker (3rd): the assignment ends `Blocked` with the exception report as the owner's
    /// question, so the owner's reply resumes the ticket and resets the count.
    fn self_correct_after_audit(
        &self,
        store: &mut DshDomainStore,
        ticket: &DshTicket,
        audit: &crate::audit_gate::AuditReport,
        receipts: usize,
        daemon_state: Option<&SharedDaemonState>,
    ) {
        use crate::self_correction::{decide, deltas_since_owner, delta_input_text, BreakerStep};
        let finish_ms = now_epoch_ms();
        let urgent = |store: &mut DshDomainStore, why: String| {
            let msg = format!(
                "🚨 Việc **{}** không đạt kiểm tra nghiệm thu và em không tự sửa tiếp được ({why}). @OWNER@ xem giúp.",
                ticket.title
            );
            let msg = crate::brain_router::personalize(&msg);
            self.notify_owner_urgent(store, ticket, &msg, finish_ms, daemon_state, OwnerAlert::CircuitBreaker);
        };
        // Count from the stored ticket: an owner reply that arrived during the run resets it.
        let fresh = match store.get_ticket(&ticket.id) {
            Ok(Some(t)) => t,
            _ => ticket.clone(),
        };
        let report = |state: DshReportState, question: Option<String>| DshAssignmentReport {
            state,
            summary: audit.failure_summary(),
            human_question: question,
            verified_receipts_count: receipts,
            at_ms: finish_ms,
        };
        let prior: Vec<String> = deltas_since_owner(
            // Only the owner's word resets the count; context-only inputs (feedback, notes) don't.
            fresh
                .inputs
                .iter()
                .map(|i| (i.kind.as_str(), i.human && !i.context_only, i.text.as_str())),
        )
        .into_iter()
        .map(str::to_string)
        .collect();
        let Some(step) = decide(audit, &prior) else {
            // Unreachable for a failed audit; never go silent anyway.
            let _ = store.complete_ticket_assignment(
                &ticket.id,
                report(DshReportState::Failed, None),
                None,
                finish_ms,
            );
            urgent(store, "không chẩn đoán được lỗi".to_string());
            return;
        };
        let (delta, change_strategy) = match step {
            BreakerStep::SendDelta(d) => (d, false),
            BreakerStep::ChangeStrategy(d) => (d, true),
            BreakerStep::Trip(exception) => {
                let text = crate::brain_router::personalize(&exception.owner_text(&ticket.title));
                if let Err(e) = store.complete_ticket_assignment(
                    &ticket.id,
                    report(DshReportState::Blocked, Some(text.clone())),
                    None,
                    finish_ms,
                ) {
                    eprintln!("[self-correct] {}: cannot record the trip: {e}", ticket.id);
                }
                eprintln!(
                    "[self-correct] {}: circuit breaker tripped ({})",
                    ticket.id,
                    exception.root_cause.label()
                );
                self.notify_owner_urgent(store, ticket, &text, finish_ms, daemon_state, OwnerAlert::CircuitBreaker);
                return;
            }
        };
        if let Err(e) = store.complete_ticket_assignment(
            &ticket.id,
            report(DshReportState::Failed, None),
            None,
            finish_ms,
        ) {
            // The assignment would stay Running and the delta could not schedule a retry.
            eprintln!("[audit] {}: cannot record the audit failure: {e}", ticket.id);
            urgent(store, format!("không ghi được kết quả kiểm tra: {e}"));
            return;
        }
        let text = delta_input_text(prior.len() + 1, &delta, change_strategy);
        // Without a scheduled retry the owner must hear about it.
        match store.add_corrective_delta(&ticket.id, &text, now_epoch_ms()) {
            Ok((_, true)) => {
                eprintln!(
                    "[self-correct] {}: retry {} ({})",
                    ticket.id,
                    prior.len() + 1,
                    delta.root_cause.label()
                );
                let note = format!(
                    "Việc **{}** chưa đạt nghiệm thu, đang tự sửa lần {} (gốc lỗi: {}).",
                    ticket.title,
                    prior.len() + 1,
                    delta.root_cause.label()
                );
                self.queue_digest_note(store, ticket, &note);
                self.notify_dispatcher();
            }
            Ok((_, false)) => urgent(store, "không xếp được lần chạy lại".to_string()),
            Err(e) => urgent(store, format!("không lưu được hướng sửa: {e}")),
        }
    }

    /// Queue an urgent message to the ticket's channel and show it in the owner's chat.
    fn notify_owner_urgent(
        &self,
        store: &mut DshDomainStore,
        ticket: &DshTicket,
        text: &str,
        at_ms: i64,
        daemon_state: Option<&SharedDaemonState>,
        alert: OwnerAlert,
    ) {
        let chan = ticket.channels.first().cloned().unwrap_or(DshChannelRef {
            source: "web".to_string(),
            thread: "ceo_console".to_string(),
            target_address: "ceo_chat_stream".to_string(),
        });
        let outbox_id = format!("outbox_urgent_{}_{}", ticket.id, at_ms);
        let is_web = chan.source == "web";
        if let Err(e) = store.queue_outbound_reply(&outbox_id, Some(&ticket.id), chan, text, at_ms) {
            eprintln!("[self-correct] {}: cannot queue the urgent message: {e}", ticket.id);
        }
        // Only the web console is delivered through the chat history here; other channels
        // stay queued for their own dispatcher.
        let Some(ds) = daemon_state.filter(|_| is_web) else {
            return;
        };
        let labels = alert.labels();
        if let Ok(mut guard) = ds.lock() {
            let vault = &mut guard.2;
            let turn = crate::organs::UnifiedChatTurn {
                turn_id: (vault.chat_history.len() + 1) as u64,
                user_message: format!("🚨 Cần @OWNER@ xem: {}", ticket.title),
                vivy_reply: text.to_string(),
                auto_intent_kind: labels.intent.to_string(),
                auto_selected_builder: labels.builder.to_string(),
                auto_selected_critic: labels.critic.to_string(),
                tribunal_stage_gate: labels.stage_gate.to_string(),
                tribunal_score_bp: 0,
                auto_actions_summary: labels.actions.to_string(),
                upstream_provider_used: String::new(),
                latency_ms: 0,
            };
            let turn = crate::organs::UnifiedChatTurn {
                user_message: crate::brain_router::personalize(&turn.user_message),
                ..turn
            };
            vault.chat_history.push(turn.clone());
            let _ = store.save_chat_turn("web:ceo_console", Some(&ticket.id), &turn, at_ms);
            let _ = store.settle_outbound_reply(
                &outbox_id,
                crate::dsh_store::OutboxReplyStatus::Sent,
                None,
            );
        }
    }

    /// D1 for a blocked API worker: Vivy answers in a fresh context, or the question goes to the
    /// owner. On an answer the reply is stored (which schedules the resume launch), the effect is
    /// completed, the dispatcher is woken and `None` is returned. Otherwise returns the reason to
    /// show the owner; the caller sends the question up.
    fn vivy_answer_or_escalate(
        &self,
        ticket: &DshTicket,
        worker_summary: &str,
        question: &str,
        creds: &UpstreamProviderCredentials,
        effect_row: &DshEffectRow,
        governor_state: Option<&SharedDaemonState>,
    ) -> Option<String> {
        use crate::worker_question::{triage, QuestionContext, Triage, VIVY_REPLY_KIND};
        // The Vivy call is paid like any other: checked and counted by the budget governor.
        const VIVY_CALL_ESTIMATE: u64 = 1_800;
        let budget_exceeded = governor_state.is_some_and(|s| {
            s.lock()
                .map(|g| g.1.governor.check_allowance(VIVY_CALL_ESTIMATE).is_err())
                .unwrap_or(true)
        });
        let ctx = QuestionContext {
            ticket_title: &ticket.title,
            objective: ticket.contract.as_ref().map(|c| c.objective.as_str()),
            worker_summary,
            question,
            prior_vivy_answers: ticket.inputs.iter().filter(|i| i.kind == VIVY_REPLY_KIND).count(),
            budget_exceeded,
        };
        let ask = |system: &str, user: &str| {
            let (text, tokens) = crate::agent_loop::ask_upstream_once(creds, system, user, 600)?;
            if let Some(s) = governor_state {
                if let Ok(mut g) = s.lock() {
                    g.1.governor.record_consumption(tokens);
                }
            }
            Ok(text)
        };
        match triage(&ctx, Some(ask)) {
            Triage::Answered(answer) => {
                let mut store = match DshDomainStore::open(&self.sqlite_path) {
                    Ok(s) => s,
                    Err(e) => return Some(format!("không mở được kho ticket: {e}")),
                };
                match store.reply_to_ticket_from_vivy(&ticket.id, &answer, now_epoch_ms()) {
                    Ok(_) => {
                        eprintln!("[d1] {}: Vivy answered the worker; resuming", ticket.id);
                        let note = format!(
                            "Việc **{}**: worker hỏi \"{}\", Vivy đã trả lời \"{}\" và cho chạy tiếp.",
                            ticket.title,
                            crate::organs::sanitize_chat_display_no_ticket_codes(question),
                            answer
                        );
                        self.queue_digest_note(&mut store, ticket, &note);
                        let _ = store.complete_effect(
                            &effect_row.kind,
                            &effect_row.effect_key,
                            effect_row.seq,
                            effect_row.generation,
                        );
                        self.notify_dispatcher();
                        None
                    }
                    Err(e) => Some(format!("không ghi được câu trả lời của Vivy: {e}")),
                }
            }
            Triage::Escalate(reason) => Some(reason.owner_note()),
        }
    }

    /// Apply an `AutonomousLoopOutcome` from `run_vivy1_native_multi_turn_loop*` into SQLite:
    /// - `Blocked | Waiting` (2-Way Human Resume): preserves the isolated git worktree, queues
    ///   `human_question` to outbox, keeps the ticket open, and frees the worker slot (`0 MB` idle RAM)
    ///   until the human replies via `reply_ticket(...)`. The native path has no API brain for
    ///   D1 triage, so its questions go to the owner directly (fail closed, as `NoBrain`).
    /// - `Ready` / normal completion: marks assignment `Ready` and increments accepted/completed counters.
    /// - `Failed` / upstream error: marks assignment `Failed` and increments `failed_tickets`.
    pub fn apply_native_worker_outcome_to_store(
        &self,
        ticket: &DshTicket,
        effect_row: &DshEffectRow,
        outcome: &crate::agent_loop::AutonomousLoopOutcome,
    ) {
        // Step 11: a run that lost its lease must not write over the new one.
        if !self.run_still_holds_lease(&ticket.id, &format!("worker-{}", ticket.id), &effect_row.effect_key) {
            eprintln!("[lease] {}: native result discarded, the lease was lost", ticket.id);
            return;
        }
        let finish_ms = now_epoch_ms();
        let Ok(mut store) = DshDomainStore::open(&self.sqlite_path) else {
            return;
        };

        if let Some(ref w_rep) = outcome.worker_report {
            match w_rep.state {
                DshReportState::Blocked | DshReportState::Waiting => {
                    let question_str = w_rep
                        .human_question
                        .clone()
                        .filter(|q| !q.trim().is_empty())
                        .unwrap_or_else(|| w_rep.summary.clone());
                    let blocked_report = DshAssignmentReport {
                        state: w_rep.state,
                        summary: w_rep.summary.clone(),
                        human_question: Some(question_str.clone()),
                        verified_receipts_count: outcome.verified_receipts.len(),
                        at_ms: finish_ms,
                    };
                    // Keep ticket open (`close_opt = None`) so worktree stays intact & slot frees at 0 MB RAM!
                    let _ = store.complete_ticket_assignment(
                        &ticket.id,
                        blocked_report,
                        None,
                        finish_ms,
                    );
                    let chan = ticket
                        .channels
                        .first()
                        .cloned()
                        .unwrap_or(DshChannelRef {
                            source: "web".to_string(),
                            thread: "ceo_console".to_string(),
                            target_address: "ceo_chat_stream".to_string(),
                        });
                    let outbox_id = format!("outbox_native_blocked_{}_{}", ticket.id, finish_ms);
                    let _ = store.queue_outbound_reply(
                        &outbox_id,
                        Some(&ticket.id),
                        chan,
                        &question_str,
                        finish_ms,
                    );
                    let _ = store.complete_effect(
                        &effect_row.kind,
                        &effect_row.effect_key,
                        effect_row.seq,
                        effect_row.generation,
                    );
                    return;
                }
                DshReportState::Failed | DshReportState::Dropped => {
                    let rep = DshAssignmentReport {
                        state: w_rep.state,
                        summary: w_rep.summary.clone(),
                        human_question: None,
                        verified_receipts_count: outcome.verified_receipts.len(),
                        at_ms: finish_ms,
                    };
                    let _ = store.complete_ticket_assignment(&ticket.id, rep, None, finish_ms);
                    let _ = store.complete_effect(
                        &effect_row.kind,
                        &effect_row.effect_key,
                        effect_row.seq,
                        effect_row.generation,
                    );
                    self.failed_tickets.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                DshReportState::Ready | DshReportState::Progress => {}
            }
        }

        if let Some(ref err_msg) = outcome.upstream_error {
            let rep = DshAssignmentReport {
                state: DshReportState::Failed,
                summary: format!("Vivy-1 Native loop error: {}", err_msg),
                human_question: None,
                verified_receipts_count: outcome.verified_receipts.len(),
                at_ms: finish_ms,
            };
            let _ = store.complete_ticket_assignment(&ticket.id, rep, None, finish_ms);
            let _ = store.complete_effect(
                &effect_row.kind,
                &effect_row.effect_key,
                effect_row.seq,
                effect_row.generation,
            );
            self.failed_tickets.fetch_add(1, Ordering::Relaxed);
            return;
        }

        let summary = if outcome.final_reply.trim().is_empty() {
            format!("Vivy-1 Native completed ({} rounds)", outcome.rounds_executed)
        } else {
            outcome.final_reply.chars().take(1_500).collect()
        };
        let rep = DshAssignmentReport {
            state: DshReportState::Ready,
            summary,
            human_question: None,
            verified_receipts_count: outcome.verified_receipts.len(),
            at_ms: finish_ms,
        };
        let _ = store.complete_ticket_assignment(
            &ticket.id,
            rep,
            Some(("worker", "completed_vivy1_native")),
            finish_ms,
        );
        let _ = store.complete_effect(
            &effect_row.kind,
            &effect_row.effect_key,
            effect_row.seq,
            effect_row.generation,
        );
        self.native_passes_accepted.fetch_add(1, Ordering::Relaxed);
        self.completed_tickets.fetch_add(1, Ordering::Relaxed);
    }

    fn run_single_ticket_worker_native(
        &self,
        _slot_guard: WorkerSlotGuard,
        worker_session_id: String,
        ticket: DshTicket,
        prompt_text: String,
        effect_row: DshEffectRow,
    ) {
        // Task contract: validated again here too; the native brain has no tools, so only the
        // objective, scope and checks reach it, through the prompt.
        let contract = match self.contract_for_ticket(&ticket) {
            Ok((_, c)) => c,
            Err(codes) => {
                self.fail_ticket_on_invalid_contract(&ticket, &effect_row, &codes);
                return;
            }
        };
        let prompt_text = match contract.as_ref() {
            Some(c) => format!("{}{}", prompt_text, c.prompt_clause()),
            None => prompt_text,
        };
        let brain_cfg = crate::vivy1_bridge::Vivy1BrainConfig::default();
        let max_tok = if cfg!(test) {
            brain_cfg.default_max_tokens.min(2)
        } else {
            brain_cfg.default_max_tokens.min(128)
        };
        let memory_block = crate::dsh_distiller::build_native_memory_injection_block(
            &self.sqlite_path,
            &self.workspace_root.join("memory/dreaming_queue"),
            &crate::memory_gate::MemoryReader::vivy(),
            &prompt_text,
            2,
            2,
        );
        let enriched_prompt = if memory_block.is_empty() {
            prompt_text.clone()
        } else {
            format!("{}\n\n{}", memory_block, prompt_text)
        };
        let native_res = crate::vivy1_bridge::invoke_vivy1_two_pass_native(
            &brain_cfg,
            &enriched_prompt,
            max_tok,
        );
        let finish_ms = now_epoch_ms();

        match native_res {
            Ok(outcome) => {
                if outcome.replayed_at_8bit {
                    self.native_replays_at_8bit.fetch_add(1, Ordering::Relaxed);
                }
                let dreaming_path = if outcome.dreaming_required {
                    self.native_dreaming_escalations
                        .fetch_add(1, Ordering::Relaxed);
                    let dreaming_dir = self.workspace_root.join("memory/dreaming_queue");
                    crate::dsh_distiller::escalate_failed_trajectory_to_dreaming(
                        &dreaming_dir,
                        &ticket.id,
                        &ticket.mandate.scope,
                        &prompt_text,
                        &outcome.reply_text,
                        &outcome.decision,
                        Some(&brain_cfg),
                    )
                    .ok()
                    .map(|e| e.outcome_json_path)
                } else {
                    self.native_passes_accepted.fetch_add(1, Ordering::Relaxed);
                    None
                };

                if let Ok(mut store) = DshDomainStore::open(&self.sqlite_path) {
                    if outcome.dreaming_required {
                        let summary = format!(
                            "Vivy-1 Native Pass 2 escalated to Dreaming (pod={}, quality={}bp, queue={:?})",
                            outcome.decision.routed_pod,
                            outcome.decision.nps_quality_bp,
                            dreaming_path
                        );
                        let rep = DshAssignmentReport {
                            state: DshReportState::Failed,
                            summary,
                            human_question: None,
                            verified_receipts_count: 0,
                            at_ms: finish_ms,
                        };
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            rep,
                            Some(("worker", "needs_dreaming")),
                            finish_ms,
                        );
                        let _ = store.complete_effect(
                            &effect_row.kind,
                            &effect_row.effect_key,
                            effect_row.seq,
                            effect_row.generation,
                        );
                        self.failed_tickets.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let summary = if outcome.reply_text.trim().is_empty() {
                            format!(
                                "Vivy-1 Native accepted ({}-bit, pod={})",
                                outcome.final_precision_bits, outcome.decision.routed_pod
                            )
                        } else {
                            outcome.reply_text.chars().take(1_500).collect()
                        };
                        let rep = DshAssignmentReport {
                            state: DshReportState::Ready,
                            summary,
                            human_question: None,
                            verified_receipts_count: 1,
                            at_ms: finish_ms,
                        };
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            rep,
                            Some(("worker", "completed_vivy1_native")),
                            finish_ms,
                        );
                        let _ = store.complete_effect(
                            &effect_row.kind,
                            &effect_row.effect_key,
                            effect_row.seq,
                            effect_row.generation,
                        );
                        self.completed_tickets.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Err(err) => {
                if let Ok(mut store) = DshDomainStore::open(&self.sqlite_path) {
                    let rep = DshAssignmentReport {
                        state: DshReportState::Failed,
                        summary: format!("Vivy-1 Native invocation failed: {}", err),
                        human_question: None,
                        verified_receipts_count: 0,
                        at_ms: finish_ms,
                    };
                    let _ = store.complete_ticket_assignment(
                        &ticket.id,
                        rep,
                        Some(("worker", "vivy1_native_error")),
                        finish_ms,
                    );
                    let _ = store.complete_effect(
                        &effect_row.kind,
                        &effect_row.effect_key,
                        effect_row.seq,
                        effect_row.generation,
                    );
                }
                self.failed_tickets.fetch_add(1, Ordering::Relaxed);
            }
        }
        let _ = self
            .bg_shells
            .kill_owner_jobs(&worker_session_id, "native_worker_done");
    }

    /// Owner policy and the ticket's contract, validated again for this run. A ticket with a
    /// contract fails closed when the policy file cannot be read (`POLICY_UNREADABLE`) or the
    /// contract no longer passes; a ticket without one keeps the old fallback to the default.
    fn contract_for_ticket(
        &self,
        ticket: &DshTicket,
    ) -> Result<
        (crate::brain_router::BrainPolicy, Option<crate::task_contract::ValidatedContract>),
        Vec<String>,
    > {
        let policy = match crate::brain_router::BrainPolicy::load(&self.workspace_root) {
            Ok(p) => p,
            Err(e) if ticket.contract.is_some() => {
                eprintln!("[contract] {}: {e}", ticket.id);
                return Err(vec!["POLICY_UNREADABLE".to_string()]);
            }
            Err(e) => {
                eprintln!("[policy] {e}; using the default policy");
                crate::brain_router::BrainPolicy::default()
            }
        };
        crate::task_contract::contract_for_run(ticket.contract.as_ref(), &policy)
            .map(|c| (policy, c))
            .map_err(|issues| issues.iter().map(|i| i.code().to_string()).collect())
    }

    /// Fail the current assignment of a ticket whose contract cannot be used; no model call is
    /// made. The ticket stays open so the owner can give it a new contract and run it again.
    fn fail_ticket_on_invalid_contract(
        &self,
        ticket: &DshTicket,
        effect_row: &DshEffectRow,
        codes: &[String],
    ) {
        let finish_ms = now_epoch_ms();
        if let Ok(mut store) = DshDomainStore::open(&self.sqlite_path) {
            let rep = DshAssignmentReport {
                state: DshReportState::Failed,
                summary: format!("Phiếu giao việc không còn hợp lệ ({}); em không chạy việc này.", codes.join(", ")),
                human_question: None,
                verified_receipts_count: 0,
                at_ms: finish_ms,
            };
            if let Err(e) = store.complete_ticket_assignment(&ticket.id, rep, None, finish_ms) {
                eprintln!("[contract] {}: cannot record the failure: {e}", ticket.id);
            }
            let _ = store.complete_effect(
                &effect_row.kind,
                &effect_row.effect_key,
                effect_row.seq,
                effect_row.generation,
            );
        }
        self.failed_tickets.fetch_add(1, Ordering::Relaxed);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_single_ticket_worker(
        &self,
        _slot_guard: WorkerSlotGuard,
        worker_session_id: String,
        wt_slug: String,
        ticket: DshTicket,
        prompt_text: String,
        effect_row: DshEffectRow,
        creds: UpstreamProviderCredentials,
        daemon_state_opt: Option<
            Arc<Mutex<(EndogenousSuperMemory, PerpetualVpsOrganism, ApiProviderVault)>>,
        >,
    ) {
        // Task contract (step 2): a stored contract is validated again before use; one that no
        // longer passes stops the ticket before any model call (fail closed).
        let (policy, contract) = match self.contract_for_ticket(&ticket) {
            Ok(pair) => pair,
            Err(codes) => {
                self.fail_ticket_on_invalid_contract(&ticket, &effect_row, &codes);
                let _ = self
                    .bg_shells
                    .kill_owner_jobs(&worker_session_id, "invalid_task_contract");
                return;
            }
        };

        let mandate_clause = if ticket.mandate.strength == DshStrength::Inferred {
            " This ticket has limited proactive authorization (`inferred`); keep changes strictly inside the stated scope."
        } else {
            ""
        };

        let recalled_playbooks = crate::dsh_distiller::recall_verified_playbooks_block(
            &self.sqlite_path,
            &crate::memory_gate::MemoryReader::api(Some(&ticket.id)),
            &format!("{} {} {}", ticket.mandate.scope, ticket.title, prompt_text),
            2,
        );

        let sys_prompt = format!(
            "Bạn là worker của Vivy, làm việc \"{}\" (phạm vi {}) trong một worktree riêng.{}\n\
             Đọc file thật, sửa bằng công cụ, rồi chạy lệnh kiểm; chỉ báo xong khi lệnh kiểm chạy qua.\n\
             Nếu thiếu thông tin quan trọng hoặc cần @OWNER@ quyết, gọi report_worker_state với state=blocked và human_question thay vì đoán.\n\
             Viết báo cáo bằng tiếng Việt đời thường, không ghi mã ticket, mã asg_ hay tên thư mục wt_.{}",
            ticket.title,
            ticket.mandate.scope,
            mandate_clause,
            recalled_playbooks
        );
        let sys_prompt = match contract.as_ref() {
            Some(c) => format!("{}{}", sys_prompt, c.prompt_clause()),
            None => sys_prompt,
        };
        let sys_prompt = crate::brain_router::personalize(&sys_prompt);
        let loop_defaults = SuperAgentLoopConfig::default();
        // A team checker cannot change files, so the Audit Gate only re-proves the maker's work:
        // the checker's own verdict is its whole output, and silence is not a pass.
        let verdict_only = ticket.mandate.scope == crate::agent_team::AGENT_SCOPE
            && contract.as_ref().is_some_and(|c| {
                !c.contract().allowed_tools.iter().any(|t| crate::agent_team::is_write_tool(t))
            });

        let cfg = SuperAgentLoopConfig {
            require_report: verdict_only,
            workspace_root: self.workspace_root.clone(),
            worktrees_root: self.worktrees_root.clone(),
            wal_journal_path: self.wal_journal_path.clone(),
            mission_slug: wt_slug.clone(),
            auto_background_after_ms: self.foreground_shell_window_ms,
            bg_shell_registry: Some(Arc::clone(&self.bg_shells)),
            owner_session_id: worker_session_id.clone(),
            memory_reader: crate::memory_gate::MemoryReader::api(Some(&ticket.id)),
            rate_provider_id: Some(creds.provider_id.clone()).filter(|p| !p.is_empty()),
            // Governor: the owner's token ceiling per task (P2), lowered by the contract budget.
            mission_token_budget_cap: contract
                .as_ref()
                .map_or(policy.token_cap_per_task, |c| c.token_cap(policy.token_cap_per_task)),
            max_tool_rounds: contract.as_ref().map_or(loop_defaults.max_tool_rounds, |c| {
                c.max_rounds(loop_defaults.max_tool_rounds)
            }),
            allowed_tools: contract.as_ref().map(|c| c.contract().allowed_tools.clone()),
            ..loop_defaults
        };

        let outcome = run_autonomous_agent_loop(
            &creds.endpoint_url,
            &creds.api_key,
            &creds.model_name,
            vec![
                OpenAiWireMessage {
                    role: "system".to_string(),
                    content: Some(sys_prompt),
                    tool_calls: None,
                    tool_call_id: None,
                    name: None,
                },
                OpenAiWireMessage {
                    role: "user".to_string(),
                    content: Some(prompt_text.clone()),
                    tool_calls: None,
                    tool_call_id: None,
                    name: None,
                },
            ],
            &cfg,
        );
        let outcome = settle_unfinished_run(outcome, contract.is_some());
        let outcome = settle_verdict_run(outcome, verdict_only);

        // Clean up any leftover background shell processes owned by this worker assignment (DSH `stopBackground` / `killJobs`)
        let _ = self
            .bg_shells
            .kill_owner_jobs(&worker_session_id, "assignment_turn_ended");

        let finish_ms = now_epoch_ms();
        let total_toks = outcome
            .total_prompt_tokens
            .saturating_add(outcome.total_completion_tokens);
        // Tokens of every attempt of this ticket so far (transient retries included), for TEI.
        let ticket_toks = rusqlite::Connection::open(&self.sqlite_path)
            .ok()
            .and_then(|c| crate::measurement::add_ticket_tokens(&c, &ticket.id, total_toks).ok())
            .unwrap_or(total_toks);

        if let Some(ref state_arc) = daemon_state_opt {
            if let Ok(mut g) = state_arc.lock() {
                if total_toks > 0 {
                    g.1.governor.record_consumption(total_toks);
                }
            }
        }

        // Step 11: a worker that lost its lease (expired and requeued while it hung) must not
        // write its late result over the new run.
        if !self.run_still_holds_lease(&ticket.id, &worker_session_id, &effect_row.effect_key) {
            eprintln!("[lease] {}: result discarded, the lease was lost", ticket.id);
            let _ = self.bg_shells.kill_owner_jobs(&worker_session_id, "lease_lost");
            return;
        }

        let mut outcome_metric = 0u8; // 1 = transient_retry, 2 = failed, 3 = completed
        // Step 4: a ticket with a contract only counts as done after the Audit Gate passes.
        let claims_done = outcome.upstream_error.is_none()
            && outcome
                .worker_report
                .as_ref()
                .is_none_or(|r| matches!(r.state, DshReportState::Ready | DshReportState::Progress));
        // An agent step starts on a worktree made from the previous agent's branch: that is the
        // work under check even when this worker (a checker) only read and reported.
        let handed_over_wt = (ticket.mandate.scope == crate::agent_team::AGENT_SCOPE)
            .then(|| crate::agent_loop::worktree_location(&self.worktrees_root, &sanitize_worker_slug(&ticket.id)).0)
            .filter(|p| p.join(".git").exists());
        let audit_failed = match contract.as_ref() {
            Some(c) if claims_done => {
                let report = crate::audit_gate::run_audit_gate(&crate::audit_gate::AuditInput {
                    contract: c,
                    worktree: outcome.worktree_path.as_deref().map(std::path::Path::new).or(handed_over_wt.as_deref()),
                    verified_receipts: outcome.verified_receipts.len(),
                    registry: &self.bg_shells,
                    owner_session: &worker_session_id,
                    timeout: crate::audit_gate::DEFAULT_VERIFY_TIMEOUT,
                    deadline: crate::audit_gate::DEFAULT_AUDIT_DEADLINE,
                });
                let _ = self
                    .bg_shells
                    .kill_owner_jobs(&worker_session_id, "audit_gate_done");
                // One first-pass-yield sample per ticket, from the first mechanical verdict.
                // A pass counts only when a `verify_cmd` proved something (`passed` not empty);
                // a pass resting on worker receipts alone is not independent. Failures count.
                let first_pass_verdict = if !report.is_pass() {
                    Some(false)
                } else if !report.passed.is_empty() {
                    Some(true)
                } else {
                    None
                };
                if let (Some(passed), Some(brain)) = (first_pass_verdict, ticket.brain) {
                    if let Ok(conn) = rusqlite::Connection::open(&self.sqlite_path) {
                        let at_ms = crate::dsh_store::now_epoch_ms();
                        if let Ok(true) = crate::measurement::record_first_audit_verdict(
                            &conn,
                            &ticket.id,
                            brain.code(),
                            passed,
                            at_ms,
                        ) {
                            // Same verdict, filed under the profile that built the ticket (if any).
                            if let Err(e) = crate::measurement::record_profile_ticket_outcome(
                                &conn,
                                &ticket.id,
                                passed,
                                ticket_toks,
                                at_ms,
                            ) {
                                eprintln!("[measure] {}: profile verdict not recorded: {e}", ticket.id);
                            }
                        }
                    }
                }
                (!report.is_pass()).then_some(report)
            }
            _ => None,
        };

        if let Ok(mut store) = DshDomainStore::open(&self.sqlite_path) {
            if let Some(ref err_msg) = outcome.upstream_error {
                let daily_quota = crate::quota_tracker::classify_upstream_error(err_msg)
                    == crate::quota_tracker::UpstreamFailure::DailyQuota;
                if daily_quota {
                    // S8: close this provider until its reset and put the ticket back in the queue
                    // without spending a retry; the next pump routes it to the next open provider,
                    // then Vivy (labelled), else it waits. Never marked done.
                    outcome_metric = 1;
                    if !creds.provider_id.is_empty() {
                        crate::quota_tracker::mark_daily_quota(
                            &creds.provider_id,
                            crate::quota_tracker::now_unix(),
                            None,
                        );
                    }
                    eprintln!(
                        "[brain_router] ticket {} requeued: {} out of daily quota",
                        ticket.id, creds.provider_id
                    );
                    if let Ok(Some(mut cur_tkt)) = store.get_ticket(&ticket.id) {
                        if let Some(last_asg) = cur_tkt.assignments.last_mut() {
                            last_asg.state = DshAssignmentState::Pending;
                        }
                        cur_tkt.lease_owner = None;
                        cur_tkt.lease_expires_ms = None;
                        cur_tkt.updated_ms = finish_ms;
                        let _ = store.save_ticket(&cur_tkt);
                    }
                    let _ = store.defer_effect_later(
                        &effect_row.kind,
                        &effect_row.effect_key,
                        effect_row.seq,
                        effect_row.generation,
                        1_000,
                        finish_ms,
                    );
                } else if is_transient_upstream_error(err_msg)
                    && effect_row.attempts < MAX_TRANSIENT_PROVIDER_RETRIES
                {
                    outcome_metric = 1;
                    // Reset assignment back to `Pending` for automatic transient retry with exponential backoff!
                    if let Ok(Some(mut cur_tkt)) = store.get_ticket(&ticket.id) {
                        if let Some(last_asg) = cur_tkt.assignments.last_mut() {
                            last_asg.state = DshAssignmentState::Pending;
                        }
                        cur_tkt.lease_owner = None;
                        cur_tkt.lease_expires_ms = None;
                        cur_tkt.updated_ms = finish_ms;
                        let _ = store.save_ticket(&cur_tkt);
                    }
                    let _ = store.fail_effect_with_backoff(
                        &effect_row,
                        err_msg,
                        500,
                        15_000,
                        finish_ms,
                    );
                } else {
                    outcome_metric = 2;
                    let fail_report = DshAssignmentReport {
                        state: DshReportState::Failed,
                        summary: format!("Worker failed: {}", err_msg),
                        human_question: None,
                        verified_receipts_count: 0,
                        at_ms: finish_ms,
                    };
                    if crate::agent_loop::is_token_budget_error(err_msg) {
                        // P2.2: the owner's token ceiling keeps the ticket open for the owner.
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            fail_report,
                            None,
                            finish_ms,
                        );
                    } else {
                        // Permanent failure: close the ticket (`worker / dropped`, reason kept) so it
                        // stops reading as running and its task can be assigned again; tell the owner once.
                        let reason = format!("permanent_upstream_failure: {}", err_msg);
                        match store.fail_ticket_permanently(&ticket.id, fail_report, &reason, finish_ms) {
                            Ok(_) => {
                                let short: String = err_msg.chars().take(300).collect();
                                let msg = crate::brain_router::personalize(&format!(
                                    "🚨 Việc **{}** gặp lỗi không tự khắc phục được ({short}). Em đã đóng việc; @OWNER@ xem giúp và có thể giao lại.",
                                    ticket.title
                                ));
                                self.notify_owner_urgent(
                                    &mut store,
                                    &ticket,
                                    &msg,
                                    finish_ms,
                                    daemon_state_opt.as_ref(),
                                    OwnerAlert::PermanentFailure,
                                );
                            }
                            Err(e) => eprintln!("[dsh_worker] {}: cannot close the failed ticket: {e}", ticket.id),
                        }
                    }
                    let _ = store.complete_effect(
                        &effect_row.kind,
                        &effect_row.effect_key,
                        effect_row.seq,
                        effect_row.generation,
                    );
                }
            } else if let Some(ref audit) = audit_failed {
                // The ticket stays open: step 6 retries with a corrective delta, or trips the
                // breaker and asks the owner.
                outcome_metric = 2;
                self.self_correct_after_audit(
                    &mut store,
                    &ticket,
                    audit,
                    outcome.verified_receipts.len(),
                    daemon_state_opt.as_ref(),
                );
                let _ = store.complete_effect(
                    &effect_row.kind,
                    &effect_row.effect_key,
                    effect_row.seq,
                    effect_row.generation,
                );
            } else if let Some(ref w_rep) = outcome.worker_report {
                let receipts_len = outcome.verified_receipts.len();
                match w_rep.state {
                    DshReportState::Blocked | DshReportState::Waiting => {
                        let question_str = w_rep
                            .human_question
                            .clone()
                            .filter(|q| !q.trim().is_empty())
                            .unwrap_or_else(|| w_rep.summary.clone());
                        let blocked_report = DshAssignmentReport {
                            state: w_rep.state,
                            summary: w_rep.summary.clone(),
                            human_question: Some(question_str.clone()),
                            verified_receipts_count: receipts_len,
                            at_ms: finish_ms,
                        };
                        // Ticket remains OPEN (`close_outcome = None`) and `worktrees/wt_<slug>` stays intact while slot is freed (`0 MB` idle RAM)!
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            blocked_report,
                            None,
                            finish_ms,
                        );
                        // D1: Vivy answers first, in a fresh context; the owner only gets what Vivy
                        // cannot or may not answer.
                        let escalate_note = self.vivy_answer_or_escalate(
                            &ticket,
                            &w_rep.summary,
                            &question_str,
                            &creds,
                            &effect_row,
                            daemon_state_opt.as_ref(),
                        );
                        if let Some(escalate_note) = escalate_note {
                            let chan = ticket
                                .channels
                                .first()
                                .cloned()
                                .unwrap_or(DshChannelRef {
                                    source: "web".to_string(),
                                    thread: "ceo_console".to_string(),
                                    target_address: "ceo_chat_stream".to_string(),
                                });
                            let clean_summary =
                                crate::organs::sanitize_chat_display_no_ticket_codes(&w_rep.summary);
                            let clean_question =
                                crate::organs::sanitize_chat_display_no_ticket_codes(&question_str);
                            let relay_msg = format!(
                                "⏸️ Em đang làm dở việc **{}** thì cần hỏi lại @OWNER@ một chút cho chắc chắn:\n• **Phần đã làm sẵn:** {}\n• **Nhờ @OWNER@ chốt giúp:** {}\n• **Vì sao chuyển lên @OWNER@:** {}\n*(@OWNER@ cứ nhắn trả lời tự nhiên ngay bên dưới để em làm tiếp cho xong nhé!)*",
                                ticket.title, clean_summary, clean_question, escalate_note
                            );
                            let relay_msg = crate::brain_router::personalize(&relay_msg);
                            let outbox_id = format!("outbox_blocked_{}_{}", ticket.id, finish_ms);
                            let _ = store.queue_outbound_reply(
                                &outbox_id,
                                Some(&ticket.id),
                                chan,
                                &relay_msg,
                                finish_ms,
                            );
                            let _ = store.complete_effect(
                                &effect_row.kind,
                                &effect_row.effect_key,
                                effect_row.seq,
                                effect_row.generation,
                            );
                            if let Some(ref ds) = daemon_state_opt {
                                if let Ok(mut guard) = ds.lock() {
                                    let (_, _, ref mut vault_inner) = *guard;
                                    let next_turn_id = (vault_inner.chat_history.len() + 1) as u64;
                                    let turn = crate::organs::UnifiedChatTurn {
                                        turn_id: next_turn_id,
                                        user_message: format!(
                                            "⏸️ Cần chốt phương án: {}",
                                            ticket.title
                                        ),
                                        vivy_reply: relay_msg,
                                        auto_intent_kind: "DSH_WORKER_BLOCKED_NEEDS_HUMAN".to_string(),
                                        auto_selected_builder: worker_session_id.clone(),
                                        auto_selected_critic: "HUMAN_IN_THE_LOOP_GATE".to_string(),
                                        tribunal_stage_gate: "BlockedAwaitingHumanReply".to_string(),
                                        // Ticket đang bị chặn, chưa làm xong: điểm chưa đo.
                                        tribunal_score_bp: crate::organs::SCORE_UNMEASURED_BP,
                                        auto_actions_summary: crate::brain_router::personalize(&format!(
                                            "Đã giữ nguyên nhánh nháp • Tạm nhả khe xử lý • Chờ @OWNER@ chốt phương án ({})",
                                            ticket.title
                                        )),
                                        upstream_provider_used: creds.model_name.clone(),
                                        latency_ms: finish_ms.saturating_sub(ticket.updated_ms).max(0)
                                            as u64,
                                    };
                                    vault_inner.chat_history.push(turn.clone());
                                    let _ = store.save_chat_turn(
                                        "web:ceo_console",
                                        Some(&ticket.id),
                                        &turn,
                                        finish_ms,
                                    );
                                    let _ = store.settle_outbound_reply(
                                        &outbox_id,
                                        crate::dsh_store::OutboxReplyStatus::Sent,
                                        None,
                                    );
                                }
                            }
                        }
                    }
                    DshReportState::Failed | DshReportState::Dropped => {
                        outcome_metric = 2;
                        let close_opt = if w_rep.state == DshReportState::Dropped {
                            Some(("worker", "dropped"))
                        } else {
                            None
                        };
                        let rep = DshAssignmentReport {
                            state: w_rep.state,
                            summary: w_rep.summary.clone(),
                            human_question: w_rep.human_question.clone(),
                            verified_receipts_count: receipts_len,
                            at_ms: finish_ms,
                        };
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            rep,
                            close_opt,
                            finish_ms,
                        );
                        let _ = store.complete_effect(
                            &effect_row.kind,
                            &effect_row.effect_key,
                            effect_row.seq,
                            effect_row.generation,
                        );
                    }
                    DshReportState::Ready | DshReportState::Progress => {
                        outcome_metric = 3;
                        let traj = crate::dsh_distiller::RecordedTicketTrajectory::from_ticket_and_outcome(
                            &ticket,
                            &effect_row.effect_key,
                            &prompt_text,
                            &outcome,
                            finish_ms,
                        );
                        if let Ok(traj_json) = serde_json::to_string(&traj) {
                            let _ = store.save_trajectory_trace(
                                &ticket.id,
                                &effect_row.effect_key,
                                &ticket.mandate.scope,
                                outcome.rounds_executed,
                                receipts_len,
                                total_toks,
                                finish_ms,
                                &traj_json,
                                &format!("api:{}", creds.model_name),
                            );
                        }
                        let ready_report = DshAssignmentReport {
                            state: DshReportState::Ready,
                            summary: w_rep.summary.clone(),
                            human_question: None,
                            verified_receipts_count: receipts_len,
                            at_ms: finish_ms,
                        };
                        let _ = store.complete_ticket_assignment(
                            &ticket.id,
                            ready_report,
                            Some(("worker", "completed")),
                            finish_ms,
                        );
                        let chan = ticket
                            .channels
                            .first()
                            .cloned()
                            .unwrap_or(DshChannelRef {
                                source: "web".to_string(),
                                thread: "ceo_console".to_string(),
                                target_address: "ceo_chat_stream".to_string(),
                            });
                        // Step 10: the owner gets the three-layer report, not only the summary.
                        let report_text = store
                            .get_ticket(&ticket.id)
                            .ok()
                            .flatten()
                            .map(|t| {
                                crate::brain_router::personalize(
                                    &crate::ticket_report::build_report(&t).owner_text(),
                                )
                            })
                            .unwrap_or_else(|| w_rep.summary.clone());
                        let clean_ready_reply =
                            crate::organs::sanitize_chat_display_no_ticket_codes(&report_text);
                        let outbox_id = format!("outbox_worker_{}_{}", ticket.id, finish_ms);
                        let _ = store.queue_outbound_reply(
                            &outbox_id,
                            Some(&ticket.id),
                            chan,
                            &clean_ready_reply,
                            finish_ms,
                        );
                        let _ = store.complete_effect(
                            &effect_row.kind,
                            &effect_row.effect_key,
                            effect_row.seq,
                            effect_row.generation,
                        );
                        if let Some(ref ds) = daemon_state_opt {
                            if let Ok(mut guard) = ds.lock() {
                                let (_, _, ref mut vault_inner) = *guard;
                                let next_turn_id = (vault_inner.chat_history.len() + 1) as u64;
                                let turn = crate::organs::UnifiedChatTurn {
                                    turn_id: next_turn_id,
                                    user_message: format!(
                                        "✅ Kết quả việc chạy ngầm: {}",
                                        ticket.title
                                    ),
                                    vivy_reply: clean_ready_reply,
                                    auto_intent_kind: "DSH_ISOLATED_WORKER_COMPLETED".to_string(),
                                    auto_selected_builder: worker_session_id.clone(),
                                    auto_selected_critic: format!(
                                        "HARD_VERIFY_RECEIPTS_{}",
                                        receipts_len
                                    ),
                                    tribunal_stage_gate: if receipts_len > 0 {
                                        "VerifiedWorktreeReceipt".to_string()
                                    } else {
                                        "CompletedNoShellReceipt".to_string()
                                    },
                                    tribunal_score_bp: crate::organs::score_from_verified_receipts(receipts_len),
                                    auto_actions_summary: format!(
                                        "{} bước công cụ • {} lệnh kiểm chứng đạt chuẩn • {} tokens",
                                        outcome.rounds_executed, receipts_len, total_toks
                                    ),
                                    upstream_provider_used: creds.model_name.clone(),
                                    latency_ms: finish_ms.saturating_sub(ticket.updated_ms).max(0)
                                        as u64,
                                };
                                vault_inner.chat_history.push(turn.clone());
                                let _ = store.save_chat_turn(
                                    "web:ceo_console",
                                    Some(&ticket.id),
                                    &turn,
                                    finish_ms,
                                );
                                let _ = store.settle_outbound_reply(
                                    &outbox_id,
                                    crate::dsh_store::OutboxReplyStatus::Sent,
                                    None,
                                );
                            }
                        }
                    }
                }
            } else {
                outcome_metric = 3;
                let receipts_len = outcome.verified_receipts.len();
                let traj = crate::dsh_distiller::RecordedTicketTrajectory::from_ticket_and_outcome(
                    &ticket,
                    &effect_row.effect_key,
                    &prompt_text,
                    &outcome,
                    finish_ms,
                );
                if let Ok(traj_json) = serde_json::to_string(&traj) {
                    let _ = store.save_trajectory_trace(
                        &ticket.id,
                        &effect_row.effect_key,
                        &ticket.mandate.scope,
                        outcome.rounds_executed,
                        receipts_len,
                        total_toks,
                        finish_ms,
                        &traj_json,
                        &format!("api:{}", creds.model_name),
                    );
                }
                let raw_summary_text = if outcome.final_reply.trim().is_empty() {
                    format!(
                        "Em đã làm xong việc \"{}\" và kiểm tra thực tế đạt chuẩn rồi nhé ({} bước công cụ).",
                        ticket.title,
                        outcome.rounds_executed
                    )
                } else {
                    outcome.final_reply.chars().take(1_500).collect()
                };
                let summary_text =
                    crate::organs::sanitize_chat_display_no_ticket_codes(&raw_summary_text);

                let ready_report = DshAssignmentReport {
                    state: DshReportState::Ready,
                    summary: summary_text.clone(),
                    human_question: None,
                    verified_receipts_count: receipts_len,
                    at_ms: finish_ms,
                };
                let _ = store.complete_ticket_assignment(
                    &ticket.id,
                    ready_report,
                    Some(("worker", "completed")),
                    finish_ms,
                );
                let chan = ticket
                    .channels
                    .first()
                    .cloned()
                    .unwrap_or(DshChannelRef {
                        source: "web".to_string(),
                        thread: "ceo_console".to_string(),
                        target_address: "ceo_chat_stream".to_string(),
                    });
                let outbox_id = format!("outbox_worker_{}_{}", ticket.id, finish_ms);
                let _ = store.queue_outbound_reply(
                    &outbox_id,
                    Some(&ticket.id),
                    chan,
                    &summary_text,
                    finish_ms,
                );
                let _ = store.complete_effect(
                    &effect_row.kind,
                    &effect_row.effect_key,
                    effect_row.seq,
                    effect_row.generation,
                );

                // Deliver completed isolated worker report straight into the Unified CEO Conversation Stream (`DSH Outbox -> Main Session`)
                if let Some(ref ds) = daemon_state_opt {
                    if let Ok(mut guard) = ds.lock() {
                        let (_, ref mut vps_inner, ref mut vault_inner) = *guard;
                        vps_inner.governor.record_consumption(total_toks as u64);
                        let next_turn_id = (vault_inner.chat_history.len() + 1) as u64;
                        let turn = crate::organs::UnifiedChatTurn {
                            turn_id: next_turn_id,
                            user_message: format!(
                                "✅ Kết quả việc chạy ngầm: {}",
                                ticket.title
                            ),
                            vivy_reply: summary_text.clone(),
                            auto_intent_kind: "DSH_ISOLATED_WORKER_COMPLETED".to_string(),
                            auto_selected_builder: worker_session_id.clone(),
                            auto_selected_critic: format!(
                                "HARD_VERIFY_RECEIPTS_{}",
                                receipts_len
                            ),
                            tribunal_stage_gate: if receipts_len > 0 {
                                "VerifiedWorktreeReceipt".to_string()
                            } else {
                                "CompletedNoShellReceipt".to_string()
                            },
                            tribunal_score_bp: crate::organs::score_from_verified_receipts(receipts_len),
                            auto_actions_summary: format!(
                                "{} bước công cụ • {} lệnh kiểm chứng đạt chuẩn • {} tokens",
                                outcome.rounds_executed, receipts_len, total_toks
                            ),
                            upstream_provider_used: creds.model_name.clone(),
                            latency_ms: finish_ms.saturating_sub(ticket.updated_ms).max(0) as u64,
                        };
                        vault_inner.chat_history.push(turn.clone());
                        let _ = store.save_chat_turn(
                            "web:ceo_console",
                            Some(&ticket.id),
                            &turn,
                            finish_ms,
                        );
                        let _ = store.settle_outbound_reply(
                            &outbox_id,
                            crate::dsh_store::OutboxReplyStatus::Sent,
                            None,
                        );
                    }
                }
            }
        }

        // Release slot BEFORE publishing atomic outcome counters & waking dispatcher so observers see committed SQLite + freed slot!
        drop(_slot_guard);
        match outcome_metric {
            1 => {
                self.transient_retries.fetch_add(1, Ordering::SeqCst);
            }
            2 => {
                self.failed_tickets.fetch_add(1, Ordering::SeqCst);
            }
            3 => {
                self.completed_tickets.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        }
        self.notify_dispatcher();
    }

    /// Spawn the event-driven 24/7 background dispatcher + Watchdog heartbeat thread (replaces naive `sleep(5s)`).
    pub fn spawn_daemon_dispatcher(
        self: &Arc<Self>,
        shared_state: Arc<Mutex<(EndogenousSuperMemory, PerpetualVpsOrganism, ApiProviderVault)>>,
    ) -> JoinHandle<()> {
        let pool = Arc::clone(self);
        thread::spawn(move || {
            let mut tick_count: u64 = 0;
            let mut last_watchdog_instant = Instant::now();
            // Live network only outside unit tests and unless switched off for this run.
            let live_network = !cfg!(test) && std::env::var_os("VIVY_OPC_NO_LIVE_NETWORK").is_none();
            // Messages left `sending` by a crash go back to the queue.
            if let Ok(s) = DshDomainStore::open(&pool.sqlite_path) {
                if let Ok(n) = s.reset_stuck_sending_outbound() {
                    if n > 0 {
                        eprintln!("[outbox] {n} message(s) left sending by a crash requeued");
                    }
                }
            }

            while !pool.stop_flag.load(Ordering::Relaxed) {
                tick_count = tick_count.wrapping_add(1);

                let creds_opt = if let Ok(mut guard) = shared_state.lock() {
                    let (ref mut mem_inner, ref mut vps_inner, ref mut vault_inner) = *guard;
                    if last_watchdog_instant.elapsed() >= Duration::from_secs(5) {
                        let elapsed_s = last_watchdog_instant.elapsed().as_secs();
                        last_watchdog_instant = Instant::now();
                        vault_inner.watchdog_last_heartbeat_epoch_ms +=
                            elapsed_s.saturating_mul(1_000);
                        let _ = vault_inner.inspect_and_emit_watchdog_events(
                            mem_inner,
                            vps_inner,
                            elapsed_s,
                            false,
                        );
                        if tick_count.is_multiple_of(24) {
                            let db1_out = PathBuf::from("memory/endogenous_db/vivy_opc_db1.bin");
                            let _ = mem_inner.write_binary_db1(&db1_out);
                        }
                    }
                    vault_inner
                        .active_provider()
                        .map(|p| UpstreamProviderCredentials {
                            provider_id: p.provider_id.clone(),
                            endpoint_url: format!(
                                "{}/chat/completions",
                                p.base_url.trim_end_matches('/')
                            ),
                            api_key: p.api_key.clone(),
                            model_name: p.model_name.clone(),
                        })
                } else {
                    None
                };

                // Step 11: tickets whose worker died or hung go back to the queue.
                if tick_count.is_multiple_of(4) {
                    if let Err(e) = pool.recover_expired_leases_once() {
                        eprintln!("[lease] {e}");
                    }
                }
                // A6: idle autonomy on the API brain when the queue is empty (owner pacing).
                if tick_count.is_multiple_of(30) {
                    if let Err(e) = pool.maybe_open_idle_ticket_once() {
                        eprintln!("[idle] {e}");
                    }
                }
                // Step 8: due scheduled jobs become background tickets before the launch pump.
                if let Err(e) = pool.fire_due_jobs_once() {
                    eprintln!("[scheduler] {e}");
                }
                let _ = pool.pump_due_launches_once(creds_opt, Some(Arc::clone(&shared_state)));
                // Agent team: a finished step hands the job to the next agent.
                if tick_count.is_multiple_of(2) {
                    if let Err(e) = crate::agent_team::advance_jobs(&pool) {
                        eprintln!("[agents] {e}");
                    }
                }
                // Step 9: deliver queued messages (immediate now, digests when due).
                if let Err(e) = pool.dispatch_outbox_once(Some(&shared_state), live_network) {
                    eprintln!("[outbox] {e}");
                }

                // Idle Post-Ticket Distillation Worker (`Pha DSH-4`): when worker slots are idle, distill verified trajectories!
                if pool.slots.used_count() == 0 && tick_count.is_multiple_of(8) {
                    let has_undistilled = DshDomainStore::open(&pool.sqlite_path)
                        .ok()
                        .and_then(|s| s.list_undistilled_trajectories(1).ok())
                        .map(|v| !v.is_empty())
                        .unwrap_or(false);
                    if has_undistilled {
                        let db1_out = pool
                            .workspace_root
                            .join("memory/endogenous_db/vivy_opc_db1.bin");
                        let paths = crate::dsh_distiller::DistillerWorkspacePaths {
                            sqlite_path: &pool.sqlite_path,
                            workspace_root: &pool.workspace_root,
                            worktrees_root: &pool.worktrees_root,
                            wal_journal_path: &pool.wal_journal_path,
                            db1_binary_path: Some(&db1_out),
                        };
                        let mut mem_snapshot = shared_state.lock().ok().map(|g| g.0.clone());
                        if let Ok(rep) = crate::dsh_distiller::distill_pending_trajectories_batch(
                            &paths,
                            mem_snapshot.as_mut(),
                            2,
                        ) {
                            if rep.processed > 0 {
                                if let (Some(updated_mem), Ok(mut g)) =
                                    (mem_snapshot, shared_state.lock())
                                {
                                    g.0 = updated_mem;
                                }
                            }
                        }
                    }
                }

                let (lock, cv) = &*pool.wake_signal;
                let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
                if !pool.stop_flag.load(Ordering::Relaxed) {
                    let _ = cv.wait_timeout(guard, Duration::from_millis(250));
                }
            }
        })
    }
}

fn parse_launch_payload(payload_json: &str) -> Option<(String, String)> {
    let val: serde_json::Value = serde_json::from_str(payload_json).ok()?;
    let tkt = val.get("ticketId")?.as_str()?.trim().to_string();
    let asg = val.get("assignmentId")?.as_str()?.trim().to_string();
    if tkt.is_empty() || asg.is_empty() {
        return None;
    }
    Some((tkt, asg))
}

/// What one pass of the mechanical idle tiers did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdleMechanicsReport {
    /// Tier 4: trajectories distilled, and how many became certified playbooks.
    pub distilled: usize,
    pub certified: usize,
    /// Tier 3: experiments measured.
    pub ab_measured: Vec<crate::idle_autonomy::AbRecord>,
}

/// Longest a measuring command may run on one side of an A/B.
const IDLE_AB_TIMEOUT: Duration = Duration::from_secs(900);

fn run_idle_mechanics(
    sqlite: &Path,
    ws: &Path,
    wts: &Path,
    wal: &Path,
    gate: Option<&str>,
) -> Result<IdleMechanicsReport, String> {
    let mut rep = IdleMechanicsReport::default();
    // Tier 4. DB#1 is left to the daemon, which keeps it in memory; playbooks land in SQLite FTS5.
    let paths = crate::dsh_distiller::DistillerWorkspacePaths {
        sqlite_path: sqlite,
        workspace_root: ws,
        worktrees_root: wts,
        wal_journal_path: wal,
        db1_binary_path: None,
    };
    let d = crate::dsh_distiller::distill_pending_trajectories_batch(&paths, None, 4)?;
    if d.processed > 0 {
        eprintln!("[idle] tier 4: distilled {} trajectories, {} certified", d.processed, d.certified);
    }
    rep.distilled = d.processed;
    rep.certified = d.certified;

    // Tier 3 measure: once an experiment ticket's run has ended.
    let Some(gate) = gate else { return Ok(rep) };
    let conn = rusqlite::Connection::open(sqlite).map_err(|e| e.to_string())?;
    let store = DshDomainStore::open(sqlite)?;
    for exp_tkt in crate::idle_autonomy::experiments_without_ab(&conn)? {
        let Some(t) = store.get_ticket(&exp_tkt)? else { continue };
        let ran = t.assignments.last().is_some_and(|a| a.ended_ms.is_some());
        if t.is_active() || !ran {
            continue;
        }
        let Some(wt) = t.worktree_dir.as_deref().map(PathBuf::from).filter(|p| p.exists()) else {
            continue;
        };
        let ab = crate::idle_autonomy::measure_ab(ws, wts, &exp_tkt, &wt, gate, IDLE_AB_TIMEOUT)?;
        crate::idle_autonomy::save_ab(&conn, &ab, now_epoch_ms())?;
        let _ = fs::create_dir_all(wt.join("proposals"));
        let _ = fs::write(wt.join("proposals/ab_result.md"), ab.markdown(gate));
        eprintln!(
            "[idle] tier 3: A/B {exp_tkt}: base exit {} {} ms, branch exit {} {} ms",
            ab.base.exit, ab.base.ms, ab.exp.exit, ab.exp.ms
        );
        rep.ab_measured.push(ab);
    }
    Ok(rep)
}

fn sanitize_worker_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(36));
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c.to_ascii_lowercase());
        }
        if out.len() >= 36 {
            break;
        }
    }
    if out.is_empty() {
        "worker_tkt".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lean_stopped_outcome(stop: Option<&str>) -> crate::agent_loop::AutonomousLoopOutcome {
        crate::agent_loop::AutonomousLoopOutcome {
            final_reply: "half done".to_string(),
            stop_reason: stop.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn lean_run_that_hit_round_cap_is_blocked_not_ready() {
        let out = settle_unfinished_run(lean_stopped_outcome(Some("rounds_exhausted:24")), false);
        let report = out.worker_report.expect("report");
        assert!(matches!(report.state, crate::dsh_store::DshReportState::Blocked));
        assert!(report.human_question.unwrap().contains("rounds_exhausted:24"));
    }

    #[test]
    fn lean_settle_leaves_finished_or_contracted_runs_alone() {
        assert!(settle_unfinished_run(lean_stopped_outcome(None), false).worker_report.is_none());
        assert!(settle_unfinished_run(lean_stopped_outcome(Some("stalled:x")), true).worker_report.is_none());
        let mut ready = lean_stopped_outcome(Some("rounds_exhausted:24"));
        ready.worker_report = Some(crate::agent_loop::WorkerReportedState {
            state: crate::dsh_store::DshReportState::Ready,
            summary: "done".into(),
            human_question: None,
        });
        let out = settle_unfinished_run(ready, false);
        assert!(matches!(out.worker_report.unwrap().state, crate::dsh_store::DshReportState::Ready));
    }
    use std::io::Write;
    use std::net::TcpListener;

    /// Read one HTTP request and return its body.
    fn drain_http_request(stream: &mut std::net::TcpStream) -> String {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut req_bytes: Vec<u8> = Vec::with_capacity(12_288);
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
            req_bytes.extend_from_slice(&chunk[..n]);
            let cur = String::from_utf8_lossy(&req_bytes);
            if let Some(hdr_end) = cur.find("\r\n\r\n") {
                let hdr = &cur[..hdr_end];
                let got_body = req_bytes.len().saturating_sub(hdr_end + 4);
                let expected = hdr
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                    .and_then(|l| l.split(':').nth(1))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if got_body >= expected {
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&req_bytes).to_string();
        text.split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default()
    }

    fn write_http_ok_json(stream: &mut std::net::TcpStream, body: &str) {
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }

    fn write_http_status_json(stream: &mut std::net::TcpStream, code: u16, body: &str) {
        let resp = format!(
            "HTTP/1.1 {} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            code,
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }

    fn contract_test_pool(tag: &str) -> (PathBuf, PathBuf, Arc<DshAsyncWorkerPool>) {
        let tmp_base = std::env::temp_dir().join(format!(
            "vivy_contract_{}_{}_{}",
            tag,
            std::process::id(),
            now_epoch_ms()
        ));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_contract.sqlite3");
        let pool = DshAsyncWorkerPool::new(2, &db_path, &tmp_base);
        (tmp_base, db_path, pool)
    }

    /// A6: an empty queue opens one tier-5 API ticket with a mechanical check; while it is open
    /// nothing more is opened; the owner switch turns it off.
    #[test]
    fn test_a6_idle_queue_opens_one_api_proposal_ticket_with_a_contract() {
        let (tmp, db_path, pool) = contract_test_pool("idle");
        let id = pool.maybe_open_idle_ticket_once().unwrap().expect("empty queue opens a ticket");
        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&id).unwrap().unwrap();
        assert_eq!(t.brain, Some(crate::brain_router::TaskBrain::Api));
        assert_eq!(t.mandate.scope, crate::idle_autonomy::IDLE_SCOPE);
        let c = t.contract.as_ref().expect("judged by the Audit Gate");
        assert!(c.acceptance[0].verify_cmd.as_deref().unwrap().contains("## "));
        assert_eq!(pool.maybe_open_idle_ticket_once().unwrap(), None, "busy queue: nothing more");
        // Owner switch off: never opens.
        let (tmp2, _db2, pool2) = contract_test_pool("idle_off");
        let mut policy = crate::brain_router::BrainPolicy::default();
        policy.idle_autonomy.enabled = false;
        policy.save(&tmp2).unwrap();
        assert_eq!(pool2.maybe_open_idle_ticket_once().unwrap(), None);
        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir_all(&tmp2);
    }

    /// Tier 2 comes before tier 5: a recent finished ticket's trajectory is reviewed first, with
    /// its measured numbers in the prompt, and is reviewed only once.
    #[test]
    fn test_idle_ladder_reviews_the_latest_trajectory_before_drafting() {
        let (tmp, db_path, pool) = contract_test_pool("ladder");
        let traj = crate::dsh_distiller::RecordedTicketTrajectory {
            ticket_id: "TKT_OWNER_1".into(),
            assignment_id: "asg".into(),
            title: "Sua loi tinh tong".into(),
            scope: "owner".into(),
            prompt_text: "p".into(),
            rounds_executed: 7,
            total_tokens: 12_345,
            verified_receipts: Vec::new(),
            winning_commands: Vec::new(),
            deadend_traps: Vec::new(),
            tool_traces: Vec::new(),
            created_ms: now_epoch_ms(),
        };
        DshDomainStore::open(&db_path)
            .unwrap()
            .save_trajectory_trace(
                "TKT_OWNER_1",
                "asg",
                "owner",
                7,
                0,
                12_345,
                now_epoch_ms(),
                &serde_json::to_string(&traj).unwrap(),
                "api:test",
            )
            .unwrap();
        let id = pool.maybe_open_idle_ticket_once().unwrap().expect("opens the review");
        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&id).unwrap().unwrap();
        assert!(t.title.contains("nac 2"), "{}", t.title);
        let c = t.contract.as_ref().unwrap();
        assert!(c.objective.contains("token: 12345"), "{}", c.objective);
        assert!(c.acceptance[0].verify_cmd.as_deref().unwrap().contains("proposals/review_tkt_owner_1.md"));
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        assert_eq!(crate::idle_autonomy::review_candidate(&conn, now_epoch_ms()).unwrap(), None);
        // Mechanical tiers run without a model and without a measuring command.
        // The call above started the same pass on a background thread; wait for it to finish.
        let rep = (0..100)
            .find_map(|_| match pool.run_idle_mechanics_now() {
                Err(e) if e.contains("already running") => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            })
            .expect("background pass finished")
            .unwrap();
        assert!(rep.ab_measured.is_empty());
        let _ = fs::remove_dir_all(&tmp);
    }

    fn sample_contract(max_tokens: u64) -> crate::task_contract::TaskContract {
        use crate::task_contract::{AcceptanceCheck, TaskBudget, TaskContract};
        TaskContract {
            objective: "Write contract_note.txt in the worktree".to_string(),
            negative_scope: vec!["Do not touch files outside the worktree".to_string()],
            allowed_tools: vec!["write_worktree_file".to_string(), "report_worker_state".to_string()],
            acceptance: vec![AcceptanceCheck {
                text: "contract_note.txt exists".to_string(),
                verify_cmd: Some("test -f contract_note.txt".to_string()),
            }],
            budget: TaskBudget { max_steps: 3, max_tokens },
        }
    }

    /// Step 2: a ticket with a contract sends the model only the allowed tools, puts the
    /// contract in the system prompt, and refuses a tool the contract does not allow.
    #[test]
    fn test_worker_obeys_task_contract_tools_prompt_and_rounds() {
        let (_tmp, db_path, pool) = contract_test_pool("obey");
        let tkt = pool
            .enqueue_background_ticket(
                "Contract obey",
                "Write contract_note.txt",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        let policy = crate::brain_router::BrainPolicy::default();
        let validated = sample_contract(50_000).validate_for_worker(&policy).unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .set_ticket_contract(&tkt.id, validated, now_epoch_ms())
            .unwrap();

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();
        let llm_server = thread::spawn(move || {
            let (mut s1, _) = llm_listener.accept().unwrap();
            let body1: serde_json::Value = serde_json::from_str(&drain_http_request(&mut s1)).unwrap();
            let mut tools: Vec<String> = body1["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["function"]["name"].as_str().unwrap().to_string())
                .collect();
            tools.sort();
            let system = body1["messages"][0]["content"].as_str().unwrap().to_string();
            write_http_ok_json(
                &mut s1,
                r#"{"id":"c1","choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"x1","type":"function","function":{"name":"exec_worktree_cmd","arguments":"{\"action\":\"run\",\"command\":\"echo SHOULD_NOT_RUN\"}"}}]}}],"usage":{"prompt_tokens":50,"completion_tokens":10}}"#,
            );
            let (mut s2, _) = llm_listener.accept().unwrap();
            let body2: serde_json::Value = serde_json::from_str(&drain_http_request(&mut s2)).unwrap();
            let last_tool = body2["messages"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|m| m["role"] == "tool")
                .and_then(|m| m["content"].as_str())
                .unwrap_or_default()
                .to_string();
            write_http_ok_json(
                &mut s2,
                r#"{"id":"c2","choices":[{"message":{"role":"assistant","content":"Xong."}}],"usage":{"prompt_tokens":60,"completion_tokens":5}}"#,
            );
            (tools, system, last_tool)
        });

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-test-contract".to_string(),
            model_name: "mock-model".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let (tools, system, last_tool) = llm_server.join().unwrap();

        assert_eq!(tools, vec!["report_worker_state", "write_worktree_file"]);
        assert!(system.contains("[TASK CONTRACT]"), "contract missing from system prompt");
        assert!(system.contains("Do not touch files outside the worktree"));
        assert!(system.contains("test -f contract_note.txt"));
        assert!(system.contains("at most 3 tool rounds and 50000 tokens"));
        assert!(last_tool.contains("CONTRACT_TOOL_DENIED"), "got: {last_tool}");
        assert!(!last_tool.contains("SHOULD_NOT_RUN"));
        // The denied call ran nothing, so no worktree was made for this ticket.
        let wt_made = fs::read_dir(_tmp.join("worktrees"))
            .map(|d| d.count() > 0)
            .unwrap_or(false);
        assert!(!wt_made, "a denied tool must not create the worktree");
    }

    /// Step 2: `max_steps` caps the loop: with 1 step the worker makes exactly one model call
    /// even if the model keeps asking for tools.
    #[test]
    fn test_worker_contract_max_steps_caps_model_calls() {
        let (_tmp, db_path, pool) = contract_test_pool("steps");
        let tkt = pool
            .enqueue_background_ticket(
                "Contract steps",
                "Write contract_note.txt",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        let mut c = sample_contract(50_000);
        c.budget.max_steps = 1;
        let validated = c
            .validate_for_worker(&crate::brain_router::BrainPolicy::default())
            .unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .set_ticket_contract(&tkt.id, validated, now_epoch_ms())
            .unwrap();

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_srv = Arc::clone(&calls);
        llm_listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let llm_server = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                match llm_listener.accept() {
                    Ok((mut s, _)) => {
                        s.set_nonblocking(false).unwrap();
                        let _ = drain_http_request(&mut s);
                        calls_srv.fetch_add(1, Ordering::Relaxed);
                        write_http_ok_json(
                            &mut s,
                            r#"{"id":"s1","choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"w1","type":"function","function":{"name":"write_worktree_file","arguments":"{"rel_path":"contract_note.txt","content":"x"}"}}]}}],"usage":{"prompt_tokens":50,"completion_tokens":10}}"#,
                        );
                    }
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-test-contract".to_string(),
            model_name: "mock-model".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let w = Instant::now();
        while DshDomainStore::open(&db_path)
            .unwrap()
            .get_ticket(&tkt.id)
            .unwrap()
            .unwrap()
            .lease_owner
            .is_some()
            && w.elapsed() < Duration::from_secs(10)
        {
            thread::sleep(Duration::from_millis(25));
        }
        thread::sleep(Duration::from_millis(200));
        stop.store(true, Ordering::Relaxed);
        llm_server.join().unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1, "max_steps = 1 allows one model call");
    }

    /// Step 2: a stored contract that no longer validates (owner lowered the token ceiling)
    /// fails the ticket with no model call.
    #[test]
    fn test_worker_refuses_stored_contract_that_no_longer_validates() {
        let (tmp, db_path, pool) = contract_test_pool("stale");
        let tkt = pool
            .enqueue_background_ticket(
                "Contract stale",
                "Write contract_note.txt",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        let validated = sample_contract(200_000)
            .validate_for_worker(&crate::brain_router::BrainPolicy::default())
            .unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .set_ticket_contract(&tkt.id, validated, now_epoch_ms())
            .unwrap();
        crate::brain_router::BrainPolicy {
            token_cap_per_task: 100_000,
            ..Default::default()
        }
        .save(&tmp)
        .unwrap();

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        llm_listener.set_nonblocking(true).unwrap();
        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_listener.local_addr().unwrap()),
            api_key: "sk-test-contract".to_string(),
            model_name: "mock-model".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let w = Instant::now();
        while pool.status_snapshot().failed_tickets_count < 1 && w.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(pool.status_snapshot().failed_tickets_count, 1);
        assert!(llm_listener.accept().is_err(), "no model call may be made");

        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
        let report = t
            .assignments
            .last()
            .and_then(|a| a.report.clone())
            .expect("failure report");
        assert_eq!(report.state, DshReportState::Failed);
        assert!(report.summary.contains("TOO_MANY_TOKENS"), "got: {}", report.summary);
        assert!(t.ended.is_none(), "the ticket stays open for a new contract");
    }

    /// Run one contract ticket whose model writes `contract_note.txt` and then says done;
    /// returns the ticket after the worker finished.
    fn run_audited_ticket(tag: &str, verify_cmd: &str) -> DshTicket {
        run_audited_ticket_launches(tag, verify_cmd, 1)
    }

    /// Runs `launches` worker runs of one contract ticket; each run writes contract_note.txt
    /// and says it is done. Returns the ticket after the last run is recorded.
    fn run_audited_ticket_launches(tag: &str, verify_cmd: &str, launches: usize) -> DshTicket {
        let (_tmp, db_path, pool) = contract_test_pool(tag);
        let tkt = pool
            .enqueue_background_ticket(
                "Contract audit",
                "Write contract_note.txt",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        let mut c = sample_contract(50_000);
        c.acceptance[0].verify_cmd = Some(verify_cmd.to_string());
        let validated = c
            .validate_for_worker(&crate::brain_router::BrainPolicy::default())
            .unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .set_ticket_contract(&tkt.id, validated, now_epoch_ms())
            .unwrap();

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();
        let llm_server = thread::spawn(move || {
            let mut bodies = Vec::new();
            for _ in 0..launches {
                let (mut s1, _) = llm_listener.accept().unwrap();
                bodies.push(drain_http_request(&mut s1));
                write_http_ok_json(
                    &mut s1,
                    r#"{"id":"a1","choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"w1","type":"function","function":{"name":"write_worktree_file","arguments":"{\"rel_path\":\"contract_note.txt\",\"content\":\"done\"}"}}]}}],"usage":{"prompt_tokens":50,"completion_tokens":10}}"#,
                );
                let (mut s2, _) = llm_listener.accept().unwrap();
                let _ = drain_http_request(&mut s2);
                write_http_ok_json(
                    &mut s2,
                    r#"{"id":"a2","choices":[{"message":{"role":"assistant","content":"Xong."}}],"usage":{"prompt_tokens":60,"completion_tokens":5}}"#,
                );
            }
            bodies
        });
        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-test-contract".to_string(),
            model_name: "mock-model".to_string(),
        };
        let reported_runs = |t: &DshTicket| t.assignments.iter().filter(|a| a.report.is_some()).count();
        for run in 1..=launches {
            assert_eq!(
                pool.pump_due_launches_once(Some(creds.clone()), None).unwrap(),
                1,
                "run {run} launches"
            );
            let w = Instant::now();
            loop {
                let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
                if reported_runs(&t) >= run && pool.slots.used_count() == 0 {
                    break;
                }
                assert!(w.elapsed() < Duration::from_secs(60), "run {run} not recorded");
                thread::sleep(Duration::from_millis(50));
            }
        }
        let bodies = llm_server.join().unwrap();
        for (i, b) in bodies.iter().enumerate().skip(1) {
            assert!(
                b.contains(&format!("[Corrective Delta #{i}]")),
                "run {} must start from a context carrying delta #{i}",
                i + 1
            );
        }
        DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap()
    }

    // ------------------------------------------------------------------------------------
    // Step 12: integration tests of the always-on spec.
    // ------------------------------------------------------------------------------------

    /// Serves `n` chat requests on a local mock model, answering each with `reply(i, body)`,
    /// and returns the request bodies.
    fn mock_model<F>(n: usize, reply: F) -> (String, thread::JoinHandle<Vec<String>>)
    where
        F: Fn(usize, &str) -> String + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock model");
        let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let h = thread::spawn(move || {
            let mut bodies = Vec::new();
            for i in 0..n {
                // A deadline instead of a blocking accept: a missing request fails the test
                // instead of hanging the whole suite.
                let deadline = Instant::now() + Duration::from_secs(30);
                let mut s = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "mock model: request {i} of {n} never came");
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(e) => panic!("mock model accept: {e}"),
                    }
                };
                s.set_nonblocking(false).unwrap();
                let body = drain_http_request(&mut s);
                write_http_ok_json(&mut s, &reply(i, &body));
                bodies.push(body);
            }
            bodies
        });
        (url, h)
    }

    fn mock_creds(url: String) -> UpstreamProviderCredentials {
        UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: url,
            api_key: "sk-test-integration".to_string(),
            model_name: "mock-model".to_string(),
        }
    }

    const DONE: &str = r#"{"id":"d","choices":[{"message":{"role":"assistant","content":"Xong."}}],"usage":{"prompt_tokens":40,"completion_tokens":5}}"#;

    fn write_call(path: &str) -> String {
        format!(
            r#"{{"id":"w","choices":[{{"message":{{"role":"assistant","content":null,"tool_calls":[{{"id":"c","type":"function","function":{{"name":"write_worktree_file","arguments":"{{\"rel_path\":\"{path}\",\"content\":\"ok\"}}"}}}}]}}}}],"usage":{{"prompt_tokens":40,"completion_tokens":5}}}}"#
        )
    }

    fn wait_for<F: Fn(&DshTicket) -> bool>(db: &std::path::Path, id: &str, pool: &DshAsyncWorkerPool, cond: F) -> DshTicket {
        let w = Instant::now();
        loop {
            let t = DshDomainStore::open(db).unwrap().get_ticket(id).unwrap().unwrap();
            if cond(&t) && pool.slots.used_count() == 0 {
                return t;
            }
            assert!(w.elapsed() < Duration::from_secs(60), "timed out on {id}: {:#?} wt={:?}", t.assignments.iter().map(|a| (a.state, a.report.clone(), a.ended_reason.clone())).collect::<Vec<_>>(), t.worktree_dir);
            thread::sleep(Duration::from_millis(40));
        }
    }

    /// A workspace with one commit, so agent worktrees can start from branches.
    fn git_workspace(dir: &std::path::Path) {
        let git = |args: &[&str]| {
            let ok = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        fs::write(dir.join("README.md"), "repo\n").unwrap();
        fs::write(dir.join(".gitignore"), "*.sqlite3*\n*.wal\nworktrees/\nmemory/\nconfig/\n").unwrap();
        git(&["add", "README.md", ".gitignore"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]);
    }

    fn report_call(state: &str, summary: &str) -> String {
        format!(
            r#"{{"id":"r","choices":[{{"message":{{"role":"assistant","content":null,"tool_calls":[{{"id":"c","type":"function","function":{{"name":"report_worker_state","arguments":"{{\"state\":\"{state}\",\"summary\":\"{summary}\"}}"}}}}]}}}}],"usage":{{"prompt_tokens":40,"completion_tokens":5}}}}"#
        )
    }

    /// Runs the current step of an agent job to its end and moves the job on.
    fn run_agent_step(pool: &Arc<DshAsyncWorkerPool>, db: &std::path::Path, job_id: &str, creds: &UpstreamProviderCredentials) -> String {
        let j = crate::agent_team::job(pool, job_id).unwrap().unwrap();
        assert_eq!(pool.pump_due_launches_once(Some(creds.clone()), None).unwrap(), 1);
        wait_for(db, &j.ticket_id, pool, |t| t.ended.is_some() || !t.has_pending_or_running_assignment());
        let ev = crate::agent_team::advance_jobs(pool).unwrap();
        assert_eq!(ev.len(), 1, "{ev:?}");
        ev[0].what.clone()
    }

    /// Coder → checker: the checker gets no write tool, starts from the coder's commit, and the
    /// Audit Gate re-runs the job's check in the checker's own worktree.
    #[test]
    fn test_agent_team_hands_the_coders_commit_to_a_checker_without_write_tools() {
        let (tmp, db_path, pool) = contract_test_pool("agents_pass");
        git_workspace(&tmp);
        let job_id = crate::agent_team::start_job(&pool, "Ghi chú", "Write note.txt", "git hash-object note.txt").unwrap();
        let (url, server) = mock_model(3, |i, _| match i {
            0 => write_call("note.txt"),
            1 => DONE.to_string(),
            _ => report_call("ready", "ổn"),
        });
        let creds = mock_creds(url);
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "passed");
        let bodies = server.join().unwrap();
        assert!(bodies[0].contains("\"write_worktree_file\""), "the coder may write");
        assert!(!bodies[2].contains("\"write_worktree_file\"") && !bodies[2].contains("\"patch_worktree_file\""), "the checker may not");
        assert!(bodies[2].contains("Agent `coder` đã làm trước bạn"), "the checker gets the coder's report");
        let j = crate::agent_team::job(&pool, &job_id).unwrap().unwrap();
        assert_eq!(j.status, "passed");
        let branch = j.result_branch.expect("the coder's branch is the result");
        assert!(branch.starts_with("vivy-agent/"), "{branch}");
        let show = Command::new("git").arg("-C").arg(&tmp).args(["show", &format!("{branch}:note.txt")]).output().unwrap();
        assert!(show.status.success(), "note.txt is committed on the result branch");
        assert!(crate::agent_team::recent_notes(&tmp, "checker", 5)[0].contains("Ghi chú · đạt"));
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A checker that finds a fault sends the work back to the coder once, with its findings;
    /// a second fault stops the job for the owner. No other loop.
    #[test]
    fn test_agent_team_checker_returns_work_once_then_the_job_stops() {
        let (tmp, db_path, pool) = contract_test_pool("agents_return");
        git_workspace(&tmp);
        let job_id = crate::agent_team::start_job(&pool, "Ghi chú", "Write note.txt", "git hash-object note.txt").unwrap();
        let (url, server) = mock_model(5, |i, _| match i {
            0 => write_call("note.txt"),
            2 | 4 => report_call("failed", "MARKERFINDING thiếu dòng cuối"),
            _ => DONE.to_string(),
        });
        let creds = mock_creds(url);
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "returned_to:coder");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "failed");
        let bodies = server.join().unwrap();
        assert!(bodies[3].contains("MARKERFINDING"), "the coder's second turn carries the checker's findings");
        let j = crate::agent_team::job(&pool, &job_id).unwrap().unwrap();
        assert_eq!((j.status.as_str(), j.returns, j.result_branch), ("failed", 1, None));
        assert_eq!(crate::agent_team::advance_jobs(&pool).unwrap(), Vec::new(), "a stopped job stays stopped");
        let _ = fs::remove_dir_all(&tmp);
    }

    fn read_call(path: &str) -> String {
        format!(
            r#"{{"id":"q","choices":[{{"message":{{"role":"assistant","content":null,"tool_calls":[{{"id":"c","type":"function","function":{{"name":"read_workspace_file","arguments":"{{\"rel_path\":\"{path}\"}}"}}}}]}}}}],"usage":{{"prompt_tokens":40,"completion_tokens":5}}}}"#
        )
    }

    /// A job started at the checker on a branch made outside the pool: the checker's findings
    /// go back to the agent before it, which works on top of that branch, then the checker passes it.
    #[test]
    fn test_agent_team_checker_started_on_a_branch_sends_work_back_to_the_agent_before_it() {
        let (tmp, db_path, pool) = contract_test_pool("agents_start_at");
        git_workspace(&tmp);
        let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&tmp).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["checkout", "-qb", "planted"]);
        fs::write(tmp.join("planted.txt"), "half done\n").unwrap();
        git(&["add", "planted.txt"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "planted"]);
        git(&["checkout", "-q", "-"]);
        assert!(crate::agent_team::start_job_at(&pool, "Ghi chú", "Write note.txt", "git hash-object planted.txt", "checker", "--upload-pack=x", "").is_err());
        let job_id = crate::agent_team::start_job_at(&pool, "Ghi chú", "Write note.txt", "git hash-object planted.txt", "checker", "planted", "MARKERHANDOVER").unwrap();
        let (url, server) = mock_model(4, |i, _| match i {
            0 => report_call("failed", "MARKERFINDING thiếu note.txt"),
            1 => write_call("note.txt"),
            2 => DONE.to_string(),
            _ => report_call("ready", "ổn"),
        });
        let creds = mock_creds(url);
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "returned_to:coder");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "passed");
        let bodies = server.join().unwrap();
        assert!(bodies[0].contains("MARKERHANDOVER"), "the checker reads the hand-over report");
        assert!(bodies[0].contains("+half done"), "the checker gets the change under review in its prompt");
        assert!(bodies[1].contains("MARKERFINDING"), "the coder gets the checker's findings");
        let j = crate::agent_team::job(&pool, &job_id).unwrap().unwrap();
        assert_eq!((j.status.as_str(), j.returns), ("passed", 1));
        let br = j.result_branch.expect("a pass delivers the coder's branch");
        let files = Command::new("git").arg("-C").arg(&tmp).args(["ls-tree", "--name-only", &br]).output().unwrap();
        let files = String::from_utf8_lossy(&files.stdout);
        assert!(files.contains("planted.txt") && files.contains("note.txt"), "the fix sits on top of the planted branch: {files}");
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A checker that ends with plain text is asked for its verdict; if it still gives none, the
    /// job stops instead of the gate passing the maker's work on the checker's silence.
    #[test]
    fn test_agent_team_silent_checker_is_asked_once_more_then_gives_no_verdict() {
        let (tmp, db_path, pool) = contract_test_pool("agents_silent");
        git_workspace(&tmp);
        let job_id = crate::agent_team::start_job(&pool, "Ghi chú", "Write note.txt", "git hash-object note.txt").unwrap();
        let (url, server) = mock_model(5, |i, _| match i {
            0 => write_call("note.txt"),
            _ => DONE.to_string(),
        });
        let creds = mock_creds(url);
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "no_verdict:checker");
        let bodies = server.join().unwrap();
        assert!(bodies[3].contains("without a verdict") && bodies[4].contains("without a verdict"), "asked twice");
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A checker that runs out of steps has given no verdict: the gate must not pass it, and
    /// the job stops instead of sending the work back on nothing.
    #[test]
    fn test_agent_team_checker_out_of_steps_gives_no_verdict() {
        let (tmp, db_path, pool) = contract_test_pool("agents_no_verdict");
        git_workspace(&tmp);
        let mut team = crate::agent_team::Team::seed();
        team.agents[1].max_steps = Some(1);
        fs::create_dir_all(tmp.join("config")).unwrap();
        fs::write(tmp.join(crate::agent_team::TEAM_REL_PATH), serde_json::to_string(&team).unwrap()).unwrap();
        let job_id = crate::agent_team::start_job(&pool, "Ghi chú", "Write note.txt", "git hash-object note.txt").unwrap();
        let (url, server) = mock_model(4, |i, _| match i {
            0 => write_call("note.txt"),
            2 => read_call("note.txt"),
            _ => DONE.to_string(),
        });
        let creds = mock_creds(url);
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "handed_to:checker");
        assert_eq!(run_agent_step(&pool, &db_path, &job_id, &creds), "no_verdict:checker");
        let bodies = server.join().unwrap();
        assert!(bodies[2].contains("tối đa 1 lượt"), "the checker is told its step cap");
        let j = crate::agent_team::job(&pool, &job_id).unwrap().unwrap();
        assert_eq!((j.status.as_str(), j.returns, j.result_branch), ("failed", 0, None));
        let _ = fs::remove_dir_all(&tmp);
    }

    /// Cross-read: two tasks on the same API model. Task A's memory reaches A's prompt and
    /// never B's, although both match the same recall query.
    #[test]
    fn test_integration_two_tasks_on_one_api_model_do_not_read_each_other() {
        let (_tmp, db_path, pool) = contract_test_pool("xread");
        let api = crate::brain_router::TaskBrain::Api;
        let a = pool.enqueue_background_ticket("Parser cấu hình (việc A)", "Sửa parser cấu hình", "scope_shared", "owner", api).unwrap();
        let b = pool.enqueue_background_ticket("Parser cấu hình (việc B)", "Sửa parser cấu hình", "scope_shared", "owner", api).unwrap();
        {
            let mut s = DshDomainStore::open(&db_path).unwrap();
            s.tag_memory_origin("trajectory", &a.id, "api:mock", Some(&a.id)).unwrap();
            s.save_distilled_lesson(crate::dsh_store::DistilledLessonRowSpec {
                lesson_id: "lsn_task_a",
                source_ticket_id: &a.id,
                skill_tag: "parser_cau_hinh_task_a",
                domain_scope: "scope_shared",
                status: "verified_playbook",
                baseline_rounds: 3,
                candidate_rounds: 1,
                baseline_tokens: 100,
                candidate_tokens: 50,
                verify_exit_code: 0,
                vskill_id: 1,
                fts_title: "Parser cấu hình",
                fts_verified_body: Some("Parser cấu hình sửa xong bằng MARKERTASKAONLY"),
                created_ms: now_epoch_ms(),
                value_json: "{}",
            })
            .unwrap();
        }
        let (url, server) = mock_model(2, |_, _| DONE.to_string());
        assert_eq!(pool.pump_due_launches_once(Some(mock_creds(url)), None).unwrap(), 2);
        let bodies = server.join().unwrap();
        // The prompt no longer carries the session id, so tell the two bodies apart by title.
        let body_of = |tag: &str| bodies.iter().find(|b| b.contains(tag)).cloned().unwrap();
        assert!(body_of("(việc A)").contains("MARKERTASKAONLY"), "task A recalls its own lesson");
        assert!(!body_of("(việc B)").contains("MARKERTASKAONLY"), "task B never sees task A's memory");
        wait_for(&db_path, &b.id, &pool, |t| t.assignments.iter().any(|x| x.report.is_some()));
        wait_for(&db_path, &a.id, &pool, |t| t.assignments.iter().any(|x| x.report.is_some()));
    }

    /// Self-correction: the first run fails its acceptance check on purpose; the system sends a
    /// corrective delta, the retry passes, and the ticket completes without asking the owner.
    #[test]
    fn test_integration_induced_failure_is_fixed_without_the_owner() {
        let (_tmp, db_path, pool) = contract_test_pool("selffix");
        let tkt = pool
            .enqueue_background_ticket("Ghi ghi chú", "Write contract_note.txt", "contract_scope", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        let mut c = sample_contract(50_000);
        c.acceptance[0].verify_cmd = Some("git hash-object contract_note.txt".to_string());
        let validated = c.validate_for_worker(&crate::brain_router::BrainPolicy::default()).unwrap();
        DshDomainStore::open(&db_path).unwrap().set_ticket_contract(&tkt.id, validated, now_epoch_ms()).unwrap();
        // Run 1 writes the wrong file; run 2 (with the delta) writes the right one.
        let (url, server) = mock_model(4, |i, _| match i {
            0 => write_call("wrong_note.txt"),
            2 => write_call("contract_note.txt"),
            _ => DONE.to_string(),
        });
        let creds = mock_creds(url);
        assert_eq!(pool.pump_due_launches_once(Some(creds.clone()), None).unwrap(), 1);
        wait_for(&db_path, &tkt.id, &pool, |t| t.has_pending_or_running_assignment() && t.assignments.len() >= 2);
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1, "the retry launches by itself");
        let bodies = server.join().unwrap();
        assert!(bodies[2].contains("[Corrective Delta #1]"), "the retry starts from a fresh context with the delta");
        let t = wait_for(&db_path, &tkt.id, &pool, |t| t.ended.is_some());
        assert_eq!(t.ended.as_ref().unwrap().outcome, "completed");
        assert!(
            !t.assignments.iter().any(|a| matches!(a.report.as_ref().map(|r| r.state), Some(DshReportState::Blocked))),
            "the owner was never asked"
        );
        let to_owner: Vec<String> = DshDomainStore::open(&db_path)
            .unwrap()
            .list_pending_outbound(50)
            .unwrap()
            .into_iter()
            .filter(|r| r.urgency == crate::dsh_store::Urgency::Immediate)
            .map(|r| r.id)
            .collect();
        assert!(
            to_owner.iter().all(|id| id.starts_with("outbox_worker_")),
            "only the final report goes to the owner: {to_owner:?}"
        );
        // The first Audit Gate verdict failed and the corrective retry passed: the ticket counts
        // once, as a first-pass miss for the api brain. No profile score is written.
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        match crate::measurement::read_measure(&conn, "worker.api.fpy").unwrap() {
            crate::measurement::Measured::Unmeasured => {} // fewer than 5 samples, still unmeasured
            other => panic!("one ticket must not look measured: {other:?}"),
        }
        let (n, sum): (i64, f64) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(value), 0) FROM dsh_measurement_raw WHERE key = 'worker.api.fpy'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((n, sum), (1, 0.0), "exactly one first-pass miss sample");
        let profile_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM dsh_measurement WHERE key LIKE 'profile.%'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(profile_rows, 0, "no profile score is written by the worker pool");
    }

    /// Recovery: a worker dies mid-run (its process is gone: no heartbeat, not live here).
    /// When its lease expires a new worker takes the ticket and finishes it; nothing is lost.
    #[test]
    fn test_integration_dead_worker_lease_expires_and_a_new_worker_finishes() {
        let (_tmp, db_path, mut pool) = contract_test_pool("recover");
        Arc::get_mut(&mut pool).expect("fresh pool").lease_ttl_ms = 300;
        let tkt = pool
            .enqueue_background_ticket("Việc dài", "Write recovered.txt", "contract_scope", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        {
            // The dead worker claimed the launch and took the lease, then its process died.
            let mut s = DshDomainStore::open(&db_path).unwrap();
            let row = s.claim_due_effects("launch", now_epoch_ms(), 4, false).unwrap().remove(0);
            s.start_ticket_assignment_lease(&tkt.id, &lease_token("worker-dead", &row.effect_key), None, 300, now_epoch_ms())
                .unwrap();
            s.defer_effect_later(&row.kind, &row.effect_key, row.seq, row.generation, 300, now_epoch_ms()).unwrap();
        }
        assert!(pool.recover_expired_leases_once().unwrap().is_empty(), "not before the lease expires");
        thread::sleep(Duration::from_millis(450));
        assert_eq!(pool.recover_expired_leases_once().unwrap(), vec![tkt.id.clone()]);

        let (url, server) = mock_model(2, |i, _| if i == 0 { write_call("recovered.txt") } else { DONE.to_string() });
        let w = Instant::now();
        let mut launched = 0;
        while launched == 0 {
            launched = pool.pump_due_launches_once(Some(mock_creds(url.clone())), None).unwrap();
            assert!(w.elapsed() < Duration::from_secs(10), "the retry never launched");
            thread::sleep(Duration::from_millis(50));
        }
        server.join().unwrap();
        let t = wait_for(&db_path, &tkt.id, &pool, |t| t.ended.is_some());
        assert_eq!(t.ended.as_ref().unwrap().outcome, "completed", "the ticket was not lost");
        assert!(t.assignments.iter().any(|a| a.state == DshAssignmentState::Interrupted));
        let wt = PathBuf::from(t.worktree_dir.as_deref().unwrap());
        assert!(wt.join("recovered.txt").is_file(), "the new worker did the work");
    }

    /// Step 11: a heartbeat keeps a live worker's lease past its TTL; once the heartbeat stops
    /// (worker died), the expired lease is recovered into a fresh retry, and the old owner can
    /// no longer renew.
    #[test]
    fn test_lease_heartbeat_keeps_live_worker_and_expiry_requeues_dead_one() {
        let (_tmp, db_path, mut pool) = contract_test_pool("lease");
        {
            let p = Arc::get_mut(&mut pool).expect("fresh pool");
            p.lease_ttl_ms = 400;
            p.lease_renew_ms = 100;
        }
        let tkt = pool
            .enqueue_background_ticket(
                "Lease",
                "Long task",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .start_ticket_assignment_lease(&tkt.id, "w1", None, pool.lease_ttl_ms, now_epoch_ms())
            .unwrap();

        let hb = pool.spawn_lease_heartbeat(&tkt.id, "w1");
        thread::sleep(Duration::from_millis(1_200));
        assert!(
            pool.recover_expired_leases_once().unwrap().is_empty(),
            "a live worker keeps its ticket past the TTL"
        );

        drop(hb); // the worker dies: no more heartbeat
        thread::sleep(Duration::from_millis(700));
        assert_eq!(pool.recover_expired_leases_once().unwrap(), vec![tkt.id.clone()]);
        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
        let n = t.assignments.len();
        assert_eq!(t.assignments[n - 2].state, DshAssignmentState::Interrupted);
        assert_eq!(t.assignments[n - 1].state, DshAssignmentState::Pending, "a retry is queued");
        assert!(t.lease_owner.is_none());
        assert!(
            !DshDomainStore::open(&db_path)
                .unwrap()
                .renew_ticket_lease(&tkt.id, "w1", 400, now_epoch_ms())
                .unwrap(),
            "the dead worker cannot take the ticket back"
        );
        let launches = DshDomainStore::open(&db_path)
            .unwrap()
            .claim_due_effects("launch", now_epoch_ms() + 1, 10, false)
            .unwrap();
        assert!(launches.iter().any(|r| r.payload_json.contains(&tkt.id)), "retry launch queued");
        assert!(pool.recover_expired_leases_once().unwrap().is_empty(), "recovered once");

        // The retry runs with its own token: the old run's late result and heartbeat do not
        // pass for it, while the new run keeps its lease even if a renew comes late.
        let worker = format!("worker-{}", tkt.id);
        let old_asg = t.assignments[n - 2].id.clone();
        let new_asg = t.assignments[n - 1].id.clone();
        let mut s = DshDomainStore::open(&db_path).unwrap();
        s.start_ticket_assignment_lease(&tkt.id, &lease_token(&worker, &new_asg), None, 400, now_epoch_ms())
            .unwrap();
        assert!(!pool.run_still_holds_lease(&tkt.id, &worker, &old_asg), "old run is discarded");
        assert!(pool.run_still_holds_lease(&tkt.id, &worker, &new_asg));
        assert!(!s.renew_ticket_lease(&tkt.id, &lease_token(&worker, &old_asg), 400, now_epoch_ms()).unwrap());
        let late = now_epoch_ms() + 10_000;
        assert!(
            s.renew_ticket_lease(&tkt.id, &lease_token(&worker, &new_asg), 400, late).unwrap(),
            "a late renew of the live run still holds"
        );
    }

    /// Step 8: a due job opens one background ticket with its schedule tag; a job not yet due
    /// opens nothing; a cancelled job never fires.
    #[test]
    fn test_scheduled_job_opens_a_ticket_when_due() {
        let (_tmp, db_path, pool) = contract_test_pool("sched");
        let job = |id: &str, schedule| crate::scheduler::ScheduledJob {
            id: id.to_string(),
            title: format!("Lịch {id}"),
            description: "Tổng hợp việc trong ngày".to_string(),
            workspace: "workspace_ops".to_string(),
            actor_id: "scheduler".to_string(),
            brain: crate::brain_router::TaskBrain::Api,
            schedule,
        };
        let now = now_epoch_ms();
        pool.schedule_job(&job("due", crate::scheduler::Schedule::Once { at_ms: now - 1 }))
            .unwrap();
        pool.schedule_job(&job(
            "later",
            crate::scheduler::Schedule::Every { start_ms: now + 3_600_000, period_ms: 3_600_000 },
        ))
        .unwrap();
        pool.schedule_job(&job("gone", crate::scheduler::Schedule::Once { at_ms: now - 1 }))
            .unwrap();
        assert!(pool.cancel_job("gone").unwrap());

        let opened = pool.fire_due_jobs_once().unwrap();
        assert_eq!(opened.len(), 1);
        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&opened[0]).unwrap().unwrap();
        assert_eq!(t.title, "Lịch due");
        assert!(t.inputs.iter().any(|i| i.text.contains("[Lịch `due`")));
        assert!(pool.fire_due_jobs_once().unwrap().is_empty(), "fires once");

        // A job whose previous run is still open skips its slot.
        let busy = job("busy", crate::scheduler::Schedule::Once { at_ms: now - 1 });
        pool.schedule_job(&busy).unwrap();
        assert_eq!(pool.fire_due_jobs_once().unwrap().len(), 1);
        pool.schedule_job(&busy).unwrap();
        assert!(pool.fire_due_jobs_once().unwrap().is_empty(), "previous run still open");
        pool.cancel_job("busy").unwrap();
        let left: Vec<String> = pool.list_jobs().unwrap().into_iter().map(|(j, _)| j.id).collect();
        assert_eq!(left, vec!["later".to_string()]);
    }

    /// Step 4: the Audit Gate runs the contract's verify_cmd in the worktree; a pass completes
    /// the ticket, a failure keeps it open with the failed check in the report.
    #[test]
    fn test_audit_gate_decides_contract_ticket_completion() {
        let ok = run_audited_ticket("audit_ok", "git hash-object contract_note.txt");
        let rep = ok.assignments.last().and_then(|a| a.report.clone()).unwrap();
        assert_eq!(rep.state, DshReportState::Ready, "got: {}", rep.summary);
        assert!(ok.ended.is_some(), "a passed audit completes the ticket");

        let bad = run_audited_ticket("audit_bad", "git hash-object missing_note.txt");
        let rep = bad.assignments.iter().rev().find_map(|a| a.report.clone()).unwrap();
        assert_eq!(rep.state, DshReportState::Failed);
        assert!(rep.summary.contains("contract_note.txt exists"), "got: {}", rep.summary);
        assert!(rep.summary.contains("AcceptanceFailed"), "got: {}", rep.summary);
        assert!(bad.ended.is_none(), "a failed audit keeps the ticket open");
        // Step 6: the failure becomes a corrective delta and a fresh retry is queued.
        assert!(bad.has_pending_or_running_assignment(), "a retry is scheduled");
        let deltas: Vec<_> = bad
            .inputs
            .iter()
            .filter(|i| i.kind == crate::self_correction::CORRECTIVE_DELTA_KIND)
            .collect();
        assert_eq!(deltas.len(), 1);
        assert!(!deltas[0].human);
        assert!(deltas[0].text.starts_with("[Corrective Delta #1]"), "{}", deltas[0].text);
        assert!(deltas[0].text.contains("missing_note.txt"), "{}", deltas[0].text);
    }

    /// Step 6: three failed audits in a row: delta, delta with a change of strategy, then the
    /// breaker trips and the owner gets the exception report; no fourth run is queued.
    #[test]
    fn test_circuit_breaker_trips_on_the_third_failed_audit() {
        let t = run_audited_ticket_launches("breaker", "git hash-object missing_note.txt", 3);
        let deltas: Vec<_> = t
            .inputs
            .iter()
            .filter(|i| i.kind == crate::self_correction::CORRECTIVE_DELTA_KIND)
            .collect();
        assert_eq!(deltas.len(), 2, "two corrective deltas before the trip");
        assert!(!deltas[0].text.contains("ĐỔI CHIẾN LƯỢC"));
        assert!(deltas[1].text.contains("ĐỔI CHIẾN LƯỢC"), "{}", deltas[1].text);
        assert!(t.is_open(), "the ticket stays open for the owner");
        assert!(t.is_waiting_for_human(), "the trip waits for the owner");
        let q = t.pending_human_question().unwrap();
        assert!(q.contains("ngắt mạch") && q.contains("Điểm nghẽn"), "{q}");
        assert!(!t.has_pending_or_running_assignment(), "no fourth run");
    }

    /// Step 7: an R2/R3 command in the worktree is Red: it is refused without running, also on
    /// a ticket without a contract.
    #[test]
    fn test_red_zone_command_is_refused_in_worker() {
        let (tmp, _db_path, pool) = contract_test_pool("redzone");
        pool.enqueue_background_ticket(
            "Red zone",
            "Install a package",
            "contract_scope",
            "owner",
            crate::brain_router::TaskBrain::Api,
        )
        .unwrap();
        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();
        let llm_server = thread::spawn(move || {
            let (mut s1, _) = llm_listener.accept().unwrap();
            let _ = drain_http_request(&mut s1);
            write_http_ok_json(
                &mut s1,
                r#"{"id":"r1","choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"x1","type":"function","function":{"name":"exec_worktree_cmd","arguments":"{\"action\":\"run\",\"command\":\"pip install requests\"}"}}]}}],"usage":{"prompt_tokens":50,"completion_tokens":10}}"#,
            );
            let (mut s2, _) = llm_listener.accept().unwrap();
            let body2: serde_json::Value = serde_json::from_str(&drain_http_request(&mut s2)).unwrap();
            write_http_ok_json(
                &mut s2,
                r#"{"id":"r2","choices":[{"message":{"role":"assistant","content":"Dừng."}}],"usage":{"prompt_tokens":60,"completion_tokens":5}}"#,
            );
            body2["messages"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|m| m["role"] == "tool")
                .and_then(|m| m["content"].as_str())
                .unwrap_or_default()
                .to_string()
        });
        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-test-red".to_string(),
            model_name: "mock-model".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let last_tool = llm_server.join().unwrap();
        assert!(last_tool.contains("RED_ZONE_STOP"), "got: {last_tool}");
        let wt_made = fs::read_dir(tmp.join("worktrees")).map(|d| d.count() > 0).unwrap_or(false);
        assert!(!wt_made, "a Red command must not open the worktree");
    }

    /// A ticket with a contract fails closed when the policy file cannot be read.
    #[test]
    fn test_worker_fails_closed_on_unreadable_policy_with_contract() {
        let (tmp, db_path, pool) = contract_test_pool("badpolicy");
        let tkt = pool
            .enqueue_background_ticket(
                "Contract bad policy",
                "Write contract_note.txt",
                "contract_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();
        let validated = sample_contract(50_000)
            .validate_for_worker(&crate::brain_router::BrainPolicy::default())
            .unwrap();
        DshDomainStore::open(&db_path)
            .unwrap()
            .set_ticket_contract(&tkt.id, validated, now_epoch_ms())
            .unwrap();
        crate::brain_router::BrainPolicy::default().save(&tmp).unwrap();
        let policy_file = fs::read_dir(tmp.join("config"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(&policy_file, "{ not json").unwrap();

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        llm_listener.set_nonblocking(true).unwrap();
        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_listener.local_addr().unwrap()),
            api_key: "sk-test-contract".to_string(),
            model_name: "mock-model".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let w = Instant::now();
        while pool.status_snapshot().failed_tickets_count < 1 && w.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(pool.status_snapshot().failed_tickets_count, 1);
        assert!(llm_listener.accept().is_err(), "no model call may be made");
        let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
        let summary = t.assignments.last().and_then(|a| a.report.clone()).unwrap().summary;
        assert!(summary.contains("POLICY_UNREADABLE"), "got: {summary}");
    }

    #[test]
    fn test_worker_slots_n_plus_1_priority_human_slot_and_raii_drop() {
        let slots = DshWorkerSlots::new(2);
        assert_eq!(slots.max_normal_workers(), 2);
        assert_eq!(slots.available_launches(), 2);

        // Fill all N=2 normal worker slots
        let g1 = slots
            .try_acquire("worker-tkt-1", SlotAcquireReason::Launch, "Bg task 1")
            .expect("slot 1");
        let g2 = slots
            .try_acquire("worker-tkt-2", SlotAcquireReason::Launch, "Bg task 2")
            .expect("slot 2");
        assert_eq!(slots.used_count(), 2);
        assert_eq!(slots.available_launches(), 0);

        // Third background Launch AND Bot Wake MUST be deferred (`Later`) when N=2 slots are full
        assert!(slots
            .try_acquire("worker-tkt-3", SlotAcquireReason::Launch, "Bg task 3")
            .is_err());
        assert!(slots
            .try_acquire("worker-tkt-4", SlotAcquireReason::Wake, "CI bot wake")
            .is_err());

        // Direct Human turn (`PriorityPerson`) MUST succeed immediately in the +1 Priority Slot!
        let g_human = slots
            .try_acquire(
                "router-human-ceo",
                SlotAcquireReason::PriorityPerson,
                "Owner direct chat",
            )
            .expect("+1 PriorityPerson slot must never block behind N=2 background workers");
        assert_eq!(slots.used_count(), 3);
        assert_eq!(slots.available_launches(), 0);

        // Second concurrent human turn beyond N+1 is bounded cleanly
        assert!(slots
            .try_acquire(
                "router-human-2",
                SlotAcquireReason::PriorityPerson,
                "Second concurrent human",
            )
            .is_err());

        // Dropping human + one worker immediately frees capacity via RAII
        drop(g_human);
        drop(g1);
        assert_eq!(slots.used_count(), 1);
        assert_eq!(slots.available_launches(), 1);

        drop(g2);
        assert_eq!(slots.used_count(), 0);
        assert_eq!(slots.available_launches(), 2);
    }

    #[test]
    fn test_auto_background_shell_fast_foreground_and_slow_background_poll_and_kill() {
        let reg = Arc::new(BackgroundShellRegistry::new());
        let tmp_dir = std::env::temp_dir().join(format!(
            "vivy_bg_shell_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        // 1. Fast command finishes well inside foreground window -> `ForegroundFinished`
        let fast_outcome = reg
            .run_or_auto_background(BgShellRunSpec {
                owner_session: "worker-fast".to_string(),
                workdir: tmp_dir.clone(),
                command_line: "echo FAST_INLINE_OK".to_string(),
                foreground_wait: Duration::from_millis(2_000),
                hard_timeout: Duration::from_secs(10),
                spined_task: None,
            })
            .expect("fast command");

        match fast_outcome {
            ShellExecutionOutcome::ForegroundFinished(out) => {
                assert_eq!(out.exit_code, 0);
                assert!(out.stdout.contains("FAST_INLINE_OK"));
            }
            ShellExecutionOutcome::AutoBackgrounded(_) => {
                panic!("Fast echo command should not background")
            }
        }

        // 2. Slow command exceeding foreground window (200ms window vs ~800ms command) -> `AutoBackgrounded`, then `poll_job` collects exit=0!
        let slow_cmd = if cfg!(windows) {
            "powershell -NoProfile -Command \"Write-Output 'BG_STARTED'; Start-Sleep -Milliseconds 700; Write-Output 'BG_DONE_42'\""
        } else {
            "echo BG_STARTED; sleep 1; echo BG_DONE_42"
        };
        let slow_outcome = reg
            .run_or_auto_background(BgShellRunSpec {
                owner_session: "worker-slow".to_string(),
                workdir: tmp_dir.clone(),
                command_line: slow_cmd.to_string(),
                foreground_wait: Duration::from_millis(150),
                hard_timeout: Duration::from_secs(15),
                spined_task: None,
            })
            .expect("slow command");

        let bg_id = match slow_outcome {
            ShellExecutionOutcome::AutoBackgrounded(snap) => {
                assert!(snap.status.is_running());
                assert!(snap.pid > 0);
                snap.job_id
            }
            ShellExecutionOutcome::ForegroundFinished(_) => {
                panic!("Slow command must auto-background after 150ms foreground window")
            }
        };

        let settled = reg
            .poll_job(&bg_id, Duration::from_secs(5))
            .expect("poll settled bg job");
        assert_eq!(settled.status, BgJobStatus::Completed { exit_code: 0 });
        assert!(settled.stdout.contains("BG_DONE_42"));

        // 3. Long-running background job killed cleanly via `kill_job` (OS process tree termination!)
        let hang_cmd = if cfg!(windows) {
            "ping -n 30 127.0.0.1"
        } else {
            "sleep 30"
        };
        let hang_outcome = reg
            .run_or_auto_background(BgShellRunSpec {
                owner_session: "worker-hang".to_string(),
                workdir: tmp_dir.clone(),
                command_line: hang_cmd.to_string(),
                foreground_wait: Duration::from_millis(100),
                hard_timeout: Duration::from_secs(60),
                spined_task: None,
            })
            .expect("hang command");

        let hang_id = match hang_outcome {
            ShellExecutionOutcome::AutoBackgrounded(s) => s.job_id,
            ShellExecutionOutcome::ForegroundFinished(_) => panic!("Hang cmd must background"),
        };

        let killed_snap = reg
            .kill_job(&hang_id, "operator_cancelled")
            .expect("kill_job");
        assert_eq!(
            killed_snap.status,
            BgJobStatus::Killed {
                reason: "operator_cancelled".to_string()
            }
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_async_worker_pool_runs_two_parallel_tickets_while_priority_human_slot_stays_instant() {
        let tmp_base = std::env::temp_dir().join(format!(
            "vivy_dsh3_parallel_pool_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_pool.sqlite3");

        // Mock upstream LLM server accepting 2 concurrent worker connections and holding them ~350ms so both N=2 slots stay busy simultaneously!
        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();

        let llm_server = thread::spawn(move || {
            let mut handles = Vec::new();
            for idx in 1..=2 {
                let (mut stream, _) = llm_listener.accept().expect("accept worker LLM call");
                handles.push(thread::spawn(move || {
                    drain_http_request(&mut stream);
                    thread::sleep(Duration::from_millis(350));
                    let reply_json = serde_json::json!({
                        "id": format!("par-{}", idx),
                        "choices": [{
                            "index": 0,
                            "message": {
                                "role": "assistant",
                                "content": format!("Hoan thanh nhiem vu song song #{} thanh cong!", idx)
                            },
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 120, "completion_tokens": 30 }
                    })
                    .to_string();
                    write_http_ok_json(&mut stream, &reply_json);
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        });

        let pool = DshAsyncWorkerPool::new(2, &db_path, &tmp_base);
        let tkt_a = pool
            .enqueue_background_ticket(
                "Parallel Rust Module A",
                "Kiem tra module A",
                "module_a",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .expect("enqueue A");
        let tkt_b = pool
            .enqueue_background_ticket(
                "Parallel Rust Module B",
                "Kiem tra module B",
                "module_b",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .expect("enqueue B");

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-live-parallel-test".to_string(),
            model_name: "deepseek-v3.2".to_string(),
        };

        let launched = pool
            .pump_due_launches_once(Some(creds), None)
            .expect("pump 2 parallel launches");
        assert_eq!(launched, 2, "Both N=2 workers must launch concurrently");

        // Immediately while BOTH N=2 workers are busy in their 350ms LLM calls:
        // 1) Verify `used_slots == 2` and `available_launch_slots == 0`
        assert_eq!(pool.slots.used_count(), 2);
        assert_eq!(pool.slots.available_launches(), 0);

        // 2) Verify a human CEO request acquires the +1 PriorityPerson slot in < 5ms without waiting for the 350ms workers!
        let t_human = Instant::now();
        let human_guard = pool
            .slots
            .acquire_priority_person_bounded(
                "router-ceo-live",
                "Chat hoi Router ngay trong luc 2 worker dang ban",
                Duration::from_millis(50),
            )
            .expect("Human priority slot must respond immediately even at 100% worker saturation");
        assert!(
            t_human.elapsed() < Duration::from_millis(50),
            "Human slot acquisition took {:?}, expected < 50ms",
            t_human.elapsed()
        );
        assert_eq!(pool.slots.used_count(), 3);
        drop(human_guard);

        // Wait for both parallel background workers to finish and write reports + outbox receipts to SQLite
        llm_server.join().expect("join mock LLM");
        let wait_start = Instant::now();
        while pool.status_snapshot().completed_tickets_count < 2
            && wait_start.elapsed() < Duration::from_secs(5)
        {
            thread::sleep(Duration::from_millis(25));
        }

        let snap = pool.status_snapshot();
        assert_eq!(snap.completed_tickets_count, 2);
        assert_eq!(snap.used_slots, 0);

        let store = DshDomainStore::open(&db_path).unwrap();
        let done_a = store.get_ticket(&tkt_a.id).unwrap().unwrap();
        let done_b = store.get_ticket(&tkt_b.id).unwrap().unwrap();
        assert!(!done_a.is_open(), "Ticket A must close as completed");
        assert!(!done_b.is_open(), "Ticket B must close as completed");
        assert_eq!(store.overview().unwrap().pending_outbox_replies, 2);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_transient_provider_503_automatically_retries_and_recovers() {
        let tmp_base = std::env::temp_dir().join(format!(
            "vivy_dsh3_transient_retry_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_retry.sqlite3");

        // Call 1 returns HTTP 503 Service Unavailable (transient!); Call 2 succeeds with HTTP 200!
        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind retry LLM");
        let llm_addr = llm_listener.local_addr().unwrap();

        let llm_server = thread::spawn(move || {
            {
                let (mut s1, _) = llm_listener.accept().unwrap();
                drain_http_request(&mut s1);
                write_http_status_json(&mut s1, 503, "{\"error\":\"Service Unavailable\"}");
            } // `s1` closes cleanly here so Attempt 1 receives EOF immediately!

            {
                let (mut s2, _) = llm_listener.accept().unwrap();
                drain_http_request(&mut s2);
                let ok_body = serde_json::json!({
                    "id": "retry-ok",
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": "Phuc hoi thanh cong sau HTTP 503!" },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 80, "completion_tokens": 20 }
                })
                .to_string();
                write_http_ok_json(&mut s2, &ok_body);
            }
        });

        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        let tkt = pool
            .enqueue_background_ticket(
                "Transient Retry Verification",
                "Xu ly HTTP 503 tam thoi",
                "retry_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-live-retry-test".to_string(),
            model_name: "deepseek-v3.2".to_string(),
        };

        // Attempt 1 -> hits 503, increments `transient_retries`, leaves ticket open + `Pending` with backoff
        assert_eq!(
            pool.pump_due_launches_once(Some(creds.clone()), None)
                .unwrap(),
            1
        );
        let w1 = Instant::now();
        while pool.status_snapshot().transient_retries_count < 1
            && w1.elapsed() < Duration::from_secs(3)
        {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(pool.status_snapshot().transient_retries_count, 1);
        assert_eq!(pool.status_snapshot().failed_tickets_count, 0);
        assert_eq!(pool.slots.used_count(), 0);

        // Wait past initial 500ms retry backoff and pump Attempt 2 -> succeeds!
        thread::sleep(Duration::from_millis(550));
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        llm_server.join().unwrap();

        let w2 = Instant::now();
        while pool.status_snapshot().completed_tickets_count < 1
            && w2.elapsed() < Duration::from_secs(3)
        {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(pool.status_snapshot().completed_tickets_count, 1);

        let store = DshDomainStore::open(&db_path).unwrap();
        let final_tkt = store.get_ticket(&tkt.id).unwrap().unwrap();
        assert!(!final_tkt.is_open());

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_permanent_failure_after_non_transient_401_and_session_bg_job_cleanup() {
        let tmp_base = std::env::temp_dir().join(format!(
            "vivy_dsh3_perm_fail_401_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_perm_fail.sqlite3");

        // HTTP 401 Unauthorized is NON-transient -> must fail immediately (0 futile retries)
        // and clean up any running background shell processes owned by `worker-<ticketId>`!
        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind 401 LLM");
        let llm_addr = llm_listener.local_addr().unwrap();

        let llm_server = thread::spawn(move || {
            let (mut s1, _) = llm_listener.accept().unwrap();
            drain_http_request(&mut s1);
            write_http_status_json(&mut s1, 401, "{\"error\":\"invalid_api_key\"}");
        });

        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        let tkt = pool
            .enqueue_background_ticket(
                "Auth Failure Cleanup Check",
                "Test 401 cleanup",
                "auth_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();

        let worker_session = format!("worker-{}", tkt.id);
        let long_cmd = if cfg!(windows) {
            "powershell -NoProfile -Command \"Start-Sleep -Seconds 25\""
        } else {
            "sleep 25"
        };
        let bg_outcome = pool
            .bg_shells
            .run_or_auto_background(BgShellRunSpec {
                owner_session: worker_session.clone(),
                workdir: tmp_base.clone(),
                command_line: long_cmd.to_string(),
                foreground_wait: Duration::from_millis(80),
                hard_timeout: Duration::from_secs(30),
                spined_task: None,
            })
            .expect("spawn lingering session bg job");
        let bg_id = match bg_outcome {
            ShellExecutionOutcome::AutoBackgrounded(s) => s.job_id,
            ShellExecutionOutcome::ForegroundFinished(_) => panic!("25s sleep must background"),
        };

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-invalid-401".to_string(),
            model_name: "deepseek-v3.2".to_string(),
        };

        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        llm_server.join().unwrap();

        let w = Instant::now();
        while pool.status_snapshot().failed_tickets_count < 1
            && w.elapsed() < Duration::from_secs(3)
        {
            thread::sleep(Duration::from_millis(20));
        }

        let snap = pool.status_snapshot();
        assert_eq!(snap.transient_retries_count, 0, "401 must NOT retry");
        assert_eq!(snap.failed_tickets_count, 1);
        assert_eq!(snap.used_slots, 0);

        let polled_bg = pool
            .bg_shells
            .poll_job(&bg_id, Duration::from_millis(0))
            .expect("poll cleaned job");
        assert_eq!(
            polled_bg.status,
            BgJobStatus::Killed {
                reason: "assignment_turn_ended".to_string()
            },
            "Lingering worker background process must be terminated on assignment end"
        );

        let store = DshDomainStore::open(&db_path).unwrap();
        let failed_tkt = store.get_ticket(&tkt.id).unwrap().unwrap();
        assert!(!failed_tkt.is_open(), "a permanent failure closes the ticket");
        let end = failed_tkt.ended.as_ref().unwrap();
        assert_eq!((end.by.as_str(), end.outcome.as_str()), ("worker", "dropped"));
        assert!(
            end.reason.as_deref().is_some_and(|r| r.contains("permanent_upstream_failure") && r.contains("401")),
            "{:?}",
            end.reason
        );
        assert_eq!(
            failed_tkt
                .assignments
                .last()
                .and_then(|a| a.report.as_ref())
                .map(|r| r.state),
            Some(DshReportState::Failed)
        );
        // Exactly one owner notification for this ticket.
        let alerts = store
            .list_pending_outbound(100)
            .unwrap()
            .into_iter()
            .filter(|r| r.ticket_id.as_deref() == Some(tkt.id.as_str()))
            .count();
        assert_eq!(alerts, 1, "the owner is told once");

        // The linked desktop task leaves `running` and can be assigned again.
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::opc_goals::init(&conn).unwrap();
        let g = crate::opc_goals::add_goal(&conn, "G", None).unwrap();
        let p = crate::opc_goals::add_plan(&conn, g, "P").unwrap();
        let task = crate::opc_goals::add_task(&conn, p, "Auth task", None).unwrap();
        crate::opc_goals::link_ticket(&conn, task, &tkt.id).unwrap();
        let tree = crate::opc_goals::tree_with(&conn, |tid| {
            store.get_ticket(tid).ok().flatten().and_then(|t| t.ended).map(|e| e.outcome)
        })
        .unwrap();
        assert_eq!(tree[0].plans[0].tasks[0].status, "todo");
        let decision = crate::opc_goals::decide_assign(&conn, task, |tid| {
            Ok(store.get_ticket(tid)?.is_some_and(|t| t.is_open()))
        })
        .unwrap();
        assert_eq!(decision, crate::opc_goals::AssignDecision::CreateNew);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_elastic_hardware_worker_slots_scales_without_artificial_starvation() {
        let slots = elastic_hardware_worker_slots();
        assert!(
            (4..=256).contains(&slots),
            "Elastic worker slots must automatically scale >= 4 without artificial 2-slot starvation, got {}",
            slots
        );
        const {
            assert!(
                MAX_BG_STREAM_BYTES >= 8 * 1024 * 1024,
                "Background shell capture ceiling must preserve >= 8 MB logs"
            );
            assert!(
                DEFAULT_BG_JOB_HARD_LIMIT_MS >= 60 * 60_000,
                "Background shell lifetime must support >= 60 min heavy workspace builds"
            );
        }
    }

    #[test]
    fn test_worker_pool_pushes_completed_ticket_into_live_daemon_chat_stream() {
        let tmp_base = std::env::temp_dir().join(format!(
            "vivy_dsh_ui_chat_bridge_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_chat_bridge.sqlite3");
        let vault_conf = tmp_base.join("vault.conf");

        let llm_listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM");
        let llm_addr = llm_listener.local_addr().unwrap();
        let llm_server = thread::spawn(move || {
            let (mut s1, _) = llm_listener.accept().unwrap();
            drain_http_request(&mut s1);
            write_http_status_json(
                &mut s1,
                200,
                r#"{"id":"cmpl-ui-1","choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_ui_1","type":"function","function":{"name":"exec_worktree_cmd","arguments":"{\"action\":\"run\",\"command\":\"echo UI_BRIDGE_VERIFIED\"}"}}]}}],"usage":{"prompt_tokens":90,"completion_tokens":20}}"#,
            );
            drop(s1);
            let (mut s2, _) = llm_listener.accept().unwrap();
            drain_http_request(&mut s2);
            write_http_status_json(
                &mut s2,
                200,
                r#"{"id":"cmpl-ui-2","choices":[{"message":{"role":"assistant","content":"Đã hoàn tất kiểm chứng Ticket chạy ngầm và gửi thẳng vào khung hội thoại!"}}],"usage":{"prompt_tokens":130,"completion_tokens":24}}"#,
            );
        });

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mem = crate::distill_vendor_repos_into_db1(&root).expect("load DB#1");
        let governor = crate::perpetual_vps::BudgetAndQuotaGovernor::new(50_000_000, 2_000_000, 10_000);
        let charter = crate::perpetual_vps::CompanyGenesisCharter::default_91s_ecosystem_charter();
        let vps = crate::perpetual_vps::PerpetualVpsOrganism::new_with_genesis(
            "vps-ui-bridge-test",
            charter,
            governor,
            vec![],
        );
        let vault = ApiProviderVault::open_with_durable_store(
            &vault_conf.to_string_lossy(),
            &db_path,
        )
        .expect("open durable vault");
        let shared_state = Arc::new(Mutex::new((mem, vps, vault)));

        let pool = DshAsyncWorkerPool::new(4, &db_path, &tmp_base);
        let tkt = pool
            .enqueue_background_ticket(
                "UI Bridge Async Verification",
                "Run echo UI_BRIDGE_VERIFIED inside worktree",
                "ui_bridge_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();

        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: format!("http://{}/v1/chat/completions", llm_addr),
            api_key: "sk-live-ui-bridge".to_string(),
            model_name: "deepseek-v3.2".to_string(),
        };

        assert_eq!(
            pool.pump_due_launches_once(Some(creds), Some(Arc::clone(&shared_state)))
                .unwrap(),
            1
        );
        llm_server.join().unwrap();

        let w = Instant::now();
        while pool.status_snapshot().completed_tickets_count < 1
            && w.elapsed() < Duration::from_secs(5)
        {
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(pool.status_snapshot().completed_tickets_count, 1);

        let guard = shared_state.lock().unwrap();
        let last_turn = guard
            .2
            .chat_history
            .last()
            .expect("worker completion turn pushed");
        assert_eq!(last_turn.auto_intent_kind, "DSH_ISOLATED_WORKER_COMPLETED");
        assert!(last_turn.user_message.contains("UI Bridge Async Verification"));
        assert!(
            !last_turn.user_message.contains(&tkt.id),
            "Chat stream must NOT mention raw ticket_id (managed in dedicated menu)"
        );
        assert!(
            !last_turn.vivy_reply.contains(&tkt.id),
            "Chat reply must NOT mention raw ticket_id"
        );
        assert!(last_turn
            .vivy_reply
            .contains("Đã hoàn tất kiểm chứng Ticket chạy ngầm"));
        assert!(guard.1.governor.plan_tokens_consumed >= 264);
        drop(guard);

        let managed_tkt = pool
            .inspect_ticket(&tkt.id)
            .expect("inspect ticket")
            .expect("ticket preserved in management store");
        assert_eq!(managed_tkt.id, tkt.id);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_native_ticket_checkpoint_handles_accept_replay_and_dreaming_queue() {
        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_native_nps_gate_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_native_gate.sqlite");
        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);

        // 1. Accept at Pass 1
        let (d_acc, q_acc) = pool
            .evaluate_and_route_native_ticket_checkpoint(
                "TKT_NATIVE_ACC",
                "coder.accept",
                "Fix parser",
                "Parser fixed cleanly",
                9_000,
                100,
                0,
                1,
                "pod.domain.general_longtail",
                false,
            )
            .unwrap();
        assert_eq!(
            d_acc.action,
            crate::vivy1_bridge::NpsSupervisionAction::Accept
        );
        assert!(q_acc.is_none());

        // 2. ReplayAt8Bit at Pass 1 fail
        let (d_rep, q_rep) = pool
            .evaluate_and_route_native_ticket_checkpoint(
                "TKT_NATIVE_REP",
                "coder.replay",
                "Fix borrow error",
                "short",
                6_500,
                400,
                101,
                1,
                "pod.domain.general_longtail",
                false,
            )
            .unwrap();
        assert_eq!(
            d_rep.action,
            crate::vivy1_bridge::NpsSupervisionAction::ReplayAt8Bit
        );
        assert_eq!(d_rep.next_precision_bits, 8);
        assert!(q_rep.is_none());

        // 3. DreamingRequired at Pass 2 fail -> writes memory/dreaming_queue/dream_TKT_NATIVE_DRM.json
        let (d_drm, q_drm) = pool
            .evaluate_and_route_native_ticket_checkpoint(
                "TKT_NATIVE_DRM",
                "coder.dream",
                "Fix lifetime error",
                "repeat repeat repeat",
                5_000,
                4_000,
                101,
                2,
                "pod.domain.general_longtail",
                false,
            )
            .unwrap();
        assert_eq!(
            d_drm.action,
            crate::vivy1_bridge::NpsSupervisionAction::DreamingRequired
        );
        let q_path = q_drm.expect("DreamingRequired must persist outcome JSON");
        assert!(q_path.is_file());

        assert_eq!(pool.native_nps_counters(), (1, 1, 1));
        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_pump_routes_through_brain_router_and_holds_without_any_brain() {
        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_router_hold_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_router_hold.sqlite");
        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        pool.set_vivy1_native_enabled(false);
        let tkt = pool
            .enqueue_background_ticket("Router hold", "noop", "router_hold", "owner", crate::brain_router::TaskBrain::Api)
            .expect("enqueue");

        // No API credentials and Vivy disabled: nothing launches, the ticket stays pending.
        let before = crate::brain_router::probe_calls_on_this_thread();
        assert_eq!(pool.pump_due_launches_once(None, None).unwrap(), 0);
        // Synthetic keys and local:// endpoints are not usable API credentials either.
        let fake = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: "local://vivy1-native/chat/completions".to_string(),
            api_key: "x".to_string(),
            model_name: "m".to_string(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(fake), None).unwrap(), 0);
        assert_eq!(
            crate::brain_router::probe_calls_on_this_thread(),
            before,
            "Vivy disabled: the router must not probe it"
        );
        let store = DshDomainStore::open(&db_path).unwrap();
        let t = store.get_ticket(&tkt.id).unwrap().expect("ticket");
        assert!(t.is_open());
        assert!(t.ended.is_none(), "held ticket must not be marked done");
        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    #[ignore = "requires Vivy brain (backbone safetensors in the NVMe hot cache)"]
    fn test_worker_pool_vivy1_native_ticket_e2e_without_cloud_api() {
        assert!(
            matches!(
                crate::brain_router::vivy_native_readiness(),
                crate::brain_router::VivyReadiness::Ready { .. }
            ),
            "Vivy-1 local brain must be ready for native worker pool E2E test"
        );

        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_native_e2e_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_native_e2e.sqlite");

        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        pool.set_vivy1_native_enabled(true);

        let tkt = pool
            .enqueue_background_ticket(
                "Vivy-1 Native Autonomous Ticket",
                "2 + 2 = ",
                "vivy1_native_worker",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();

        // Pump with NO cloud API credentials (`None`) -> must route directly to local Vivy-1!
        assert_eq!(pool.pump_due_launches_once(None, None).unwrap(), 1);

        let w = Instant::now();
        while pool.status_snapshot().completed_tickets_count
            + pool.status_snapshot().failed_tickets_count
            < 1
            && w.elapsed() < Duration::from_secs(300)
        {
            thread::sleep(Duration::from_millis(50));
        }

        let snap = pool.status_snapshot();
        assert_eq!(
            snap.completed_tickets_count, 1,
            "Vivy-1 native ticket must complete without cloud API (failed={})",
            snap.failed_tickets_count
        );
        let (acc, _rep, drm) = pool.native_nps_counters();
        assert_eq!(acc, 1);
        assert_eq!(drm, 0);

        let done_tkt = pool.inspect_ticket(&tkt.id).unwrap().unwrap();
        assert_eq!(
            done_tkt.assignments.last().and_then(|a| a.report.as_ref()).map(|r| r.state),
            Some(DshReportState::Ready)
        );

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_native_two_way_human_resume_preserves_worktree_frees_slot_and_resumes_e2e() {
        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_native_resume_e2e_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_native_resume.sqlite");

        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        let tkt = pool
            .enqueue_background_ticket(
                "Native Two-Way Resume Test",
                "Write draft file then ask human for port confirmation",
                "native_resume_scope",
                "owner",
                crate::brain_router::TaskBrain::Api,
            )
            .unwrap();

        // Claim due launch & lease assignment #1
        let effect_row = {
            let mut store = DshDomainStore::open(&db_path).unwrap();
            let now = now_epoch_ms();
            let rows = store.claim_due_effects("launch", now, 4, false).unwrap();
            assert_eq!(rows.len(), 1);
            // Same per-run lease token as the pump (step 11).
            store
                .start_ticket_assignment_lease(
                    &tkt.id,
                    &lease_token(&format!("worker-{}", tkt.id), &rows[0].effect_key),
                    None,
                    60_000,
                    now,
                )
                .unwrap();
            rows.into_iter().next().unwrap()
        };

        // Run native multi-turn loop: Round 1 writes draft file in worktree, Round 2 calls report_worker_state(blocked)
        let wt_slug = sanitize_worker_slug(&tkt.id);
        let cfg = SuperAgentLoopConfig {
            workspace_root: tmp_base.clone(),
            worktrees_root: tmp_base.join("worktrees"),
            wal_journal_path: tmp_base.join("wal.log"),
            mission_slug: wt_slug,
            max_tool_rounds: 4,
            ..Default::default()
        };
        let mut turn = 0usize;
        let outcome = crate::agent_loop::run_vivy1_native_multi_turn_loop_with_driver(
            "Prepare draft config and confirm target port with human",
            &cfg,
            |_prompt, _bits, _max_tok| {
                turn += 1;
                if turn == 1 {
                    Ok((
                        r#"<tool_call>{"name":"write_worktree_file","arguments":{"rel_path":"draft_port.txt","content":"pending_port_choice"}}</tool_call>"#
                            .to_string(),
                        20,
                    ))
                } else {
                    Ok((
                        r#"<tool_call>{"name":"report_worker_state","arguments":{"state":"blocked","summary":"Draft created; waiting on port choice","human_question":"Should we bind port 8080 or 9090?"}}</tool_call>"#
                            .to_string(),
                        24,
                    ))
                }
            },
        );
        let wt_path = PathBuf::from(
            outcome
                .worktree_path
                .as_deref()
                .expect("worktree must be created on Round 1"),
        );
        assert!(wt_path.join("draft_port.txt").is_file());

        // Acquire slot, apply blocked outcome, then drop slot guard -> 0 MB idle RAM!
        {
            let _slot = pool
                .slots
                .try_acquire("worker-native-resume", SlotAcquireReason::Launch, &tkt.title)
                .unwrap();
            pool.apply_native_worker_outcome_to_store(&tkt, &effect_row, &outcome);
        }
        assert_eq!(pool.slots.used_count(), 0, "worker slot must be freed while waiting");
        assert!(
            wt_path.join("draft_port.txt").is_file(),
            "worktree draft file must stay intact while blocked"
        );

        let blocked_tkt = pool.inspect_ticket(&tkt.id).unwrap().unwrap();
        assert!(blocked_tkt.is_waiting_for_human());

        // Human replies -> auto-enqueues Assignment #2 (`Pending`) with human answer!
        let (resumed_tkt, launched_resume) = pool
            .reply_ticket(&tkt.id, "Chốt dùng cổng 9090 nhé", "owner")
            .unwrap();
        assert!(launched_resume);
        assert_eq!(resumed_tkt.assignments.len(), 2);
        assert_eq!(
            resumed_tkt.assignments[1].state,
            DshAssignmentState::Pending
        );
        assert!(!resumed_tkt.is_waiting_for_human());
        assert!(resumed_tkt
            .inputs
            .iter()
            .any(|i| i.text.contains("9090")));

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_sweep_and_heal_stalled_workers_kills_hung_background_job() {
        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_stall_healer_test_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_stall_heal.sqlite");
        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);

        let spec = BgShellRunSpec {
            owner_session: "worker-stalled-test".to_string(),
            workdir: tmp_base.clone(),
            command_line: if cfg!(windows) {
                "ping -n 30 127.0.0.1".to_string()
            } else {
                "sleep 30".to_string()
            },
            foreground_wait: Duration::from_millis(100),
            hard_timeout: Duration::from_secs(30),
            spined_task: None,
        };
        let outcome = pool.bg_shells.run_or_auto_background(spec).unwrap();
        let job_id = match outcome {
            ShellExecutionOutcome::AutoBackgrounded(snap) => snap.job_id,
            ShellExecutionOutcome::ForegroundFinished(_) => {
                panic!("sleep(30) must auto-promote to background shell")
            }
        };

        thread::sleep(Duration::from_millis(120));
        let healed = pool.sweep_and_heal_stalled_workers(50);
        assert!(
            healed.contains(&job_id),
            "stall healer must kill and report hung job {}, healed={:?}",
            job_id,
            healed
        );

        let _ = fs::remove_dir_all(&tmp_base);
    }

    /// P1.7: each ticket routes by its own `brain` field. With usable API credentials and Vivy off,
    /// the `api` ticket launches on the API, the `vivy` ticket is held (never sent to the API), and a
    /// legacy ticket without a choice is held too.
    #[test]
    fn test_pump_routes_each_ticket_by_its_own_brain_field() {
        use crate::brain_router::TaskBrain;
        let tmp_base =
            std::env::temp_dir().join(format!("vivy_dsh_brain_field_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_brain_field.sqlite");
        let pool = DshAsyncWorkerPool::new(3, &db_path, &tmp_base);
        pool.set_vivy1_native_enabled(false);

        let vivy_tkt = pool
            .enqueue_background_ticket("Vivy only", "noop", "brain_field", "owner", TaskBrain::Vivy)
            .expect("enqueue vivy");
        let api_tkt = pool
            .enqueue_background_ticket("API task", "noop", "brain_field", "owner", TaskBrain::Api)
            .expect("enqueue api");
        let legacy_id = "TKT_LEGACY_NO_BRAIN";
        {
            let mut store = DshDomainStore::open(&db_path).unwrap();
            store
                .accept_ticket_from_eval(
                    legacy_id,
                    "worker_thread:legacy",
                    "Legacy ticket",
                    vec![],
                    DshMandate {
                        strength: DshStrength::Explicit,
                        policy_version: "rust-dsh-v1".to_string(),
                        actor: DshActorRef {
                            source: "web".to_string(),
                            id: "owner".to_string(),
                        },
                        scope: "brain_field".to_string(),
                        via: "explicit_async_ticket".to_string(),
                    },
                    vec![],
                    now_epoch_ms(),
                )
                .unwrap();
        }

        let store = DshDomainStore::open(&db_path).unwrap();
        assert_eq!(
            store.get_ticket(&vivy_tkt.id).unwrap().unwrap().brain,
            Some(TaskBrain::Vivy),
            "brain choice must persist on the ticket"
        );
        assert_eq!(store.get_ticket(legacy_id).unwrap().unwrap().brain, None);
        drop(store);

        // Closed local port: the API worker fails fast after launch, which is fine for this test.
        let creds = UpstreamProviderCredentials {
            provider_id: String::new(),
            endpoint_url: "http://127.0.0.1:9/v1/chat/completions".to_string(),
            api_key: "sk-test-brain-field".to_string(),
            model_name: "test-model".to_string(),
        };
        let before = crate::brain_router::probe_calls_on_this_thread();
        let launched = pool.pump_due_launches_once(Some(creds), None).unwrap();
        assert_eq!(launched, 1, "only the api ticket may launch");
        assert_eq!(
            crate::brain_router::probe_calls_on_this_thread(),
            before,
            "Vivy disabled: the router must not probe it"
        );

        let store = DshDomainStore::open(&db_path).unwrap();
        for held in [vivy_tkt.id.as_str(), legacy_id] {
            let t = store.get_ticket(held).unwrap().expect("ticket");
            assert!(t.ended.is_none(), "{held} must stay open");
            assert_eq!(
                t.assignments.last().map(|a| a.state),
                Some(DshAssignmentState::Pending),
                "{held} must not be launched on the API"
            );
        }
        let api = store.get_ticket(&api_tkt.id).unwrap().expect("api ticket");
        assert_ne!(
            api.assignments.last().map(|a| a.state),
            Some(DshAssignmentState::Pending),
            "api ticket must have been launched"
        );
        drop(store);
        let _ = fs::remove_dir_all(&tmp_base);
    }

    /// S8 (ticket): the provider answers 429 quota -> it is closed for the day and the ticket goes
    /// back to the queue (pending, not done, no retry spent).
    #[test]
    fn test_s8_ticket_on_quota_429_closes_provider_and_requeues_without_fake_done() {
        use crate::quota_tracker::mock_http;
        let stamp = now_epoch_ms();
        let (url, hits) = mock_http::spawn(429, mock_http::GEMINI_QUOTA_429);
        let tmp_base = std::env::temp_dir().join(format!("vivy_s8_ticket_{stamp}"));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_s8.sqlite");
        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        pool.set_vivy1_native_enabled(false);
        let tkt = pool
            .enqueue_background_ticket("S8 quota", "noop", "s8", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        let provider_id = format!("s8-ticket-gemini-{stamp}");
        let creds = UpstreamProviderCredentials {
            endpoint_url: format!("{url}/chat/completions"),
            api_key: "sk-s8-ticket".to_string(),
            model_name: "gemini-mock".to_string(),
            provider_id: provider_id.clone(),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let closed = crate::quota_tracker::closed_until(&provider_id, crate::quota_tracker::now_unix()).is_some();
            let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
            let pending = t.assignments.last().map(|a| a.state) == Some(DshAssignmentState::Pending);
            if closed && pending && pool.slots.used_count() == 0 {
                assert!(t.ended.is_none(), "ticket must not be marked done");
                assert!(t.assignments.last().unwrap().report.is_none(), "no failed report on quota");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "worker did not requeue on quota");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&tmp_base);
    }

    /// P2.2 governor (ticket): the owner's ceiling from brain_policy.json stops the worker; the
    /// ticket stays open with a failed report naming the cap, never counted as done.
    #[test]
    fn test_p2_2_ticket_stops_at_owner_token_cap_and_is_not_done() {
        use crate::quota_tracker::mock_http;
        let stamp = now_epoch_ms();
        let (url, hits) = mock_http::spawn(200, &mock_http::endless_tool_call_reply());
        let tmp_base = std::env::temp_dir().join(format!("vivy_p22_ticket_{stamp}"));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(tmp_base.join("config")).unwrap();
        let policy = crate::brain_router::BrainPolicy {
            token_cap_per_task: 1_000,
            ..Default::default()
        };
        policy.save(&tmp_base).unwrap();
        let db_path = tmp_base.join("dsh_p22.sqlite");
        let pool = DshAsyncWorkerPool::new(1, &db_path, &tmp_base);
        pool.set_vivy1_native_enabled(false);
        let tkt = pool
            .enqueue_background_ticket("P2.2 cap", "liet ke file", "p22", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        let creds = UpstreamProviderCredentials {
            endpoint_url: format!("{url}/chat/completions"),
            api_key: "sk-p22-ticket".to_string(),
            model_name: "mock".to_string(),
            provider_id: format!("p22-{stamp}"),
        };
        assert_eq!(pool.pump_due_launches_once(Some(creds), None).unwrap(), 1);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let t = DshDomainStore::open(&db_path).unwrap().get_ticket(&tkt.id).unwrap().unwrap();
            if let Some(rep) = t.assignments.last().and_then(|a| a.report.clone()) {
                assert_eq!(rep.state, DshReportState::Failed);
                assert!(rep.summary.contains("TOKEN_BUDGET_EXCEEDED"), "{}", rep.summary);
                assert!(t.ended.is_none(), "ticket must stay open for the owner");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "worker did not stop at the cap");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "checked before any call");
        let _ = fs::remove_dir_all(&tmp_base);
    }
    /// A chat ticket created with a verify_cmd carries its contract from the first record; one
    /// without keeps no contract, and a trivial command is refused (never dropped silently).
    #[test]
    fn chat_ticket_contract_is_stored_at_creation() {
        let (_tmp, db_path, pool) = contract_test_pool("chatctr");
        let policy = crate::brain_router::BrainPolicy::default();
        let c = crate::task_contract::TaskContract::for_chat_ticket("Write a.txt", "git hash-object a.txt", &policy).unwrap();
        let with = pool
            .enqueue_background_ticket_with_contract("T", "Write a.txt", "s", "owner", crate::brain_router::TaskBrain::Api, Some(c))
            .unwrap();
        assert!(with.contract.is_some(), "contract is on the first returned record");
        let stored = DshDomainStore::open(&db_path).unwrap().get_ticket(&with.id).unwrap().unwrap();
        assert_eq!(stored.contract.unwrap().acceptance[0].verify_cmd.as_deref(), Some("git hash-object a.txt"));
        let without = pool
            .enqueue_background_ticket("T2", "Write b.txt", "s", "owner", crate::brain_router::TaskBrain::Api)
            .unwrap();
        assert!(without.contract.is_none());
        assert!(crate::task_contract::TaskContract::for_chat_ticket("x", "exit 0", &policy).is_err());
    }

}
