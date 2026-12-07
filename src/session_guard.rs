//! Atomic Step F1 — Mechanical Harness Guards for `Vivy_OPC`:
//! 1. [`SessionFileLedger`]: Enforces Read-Before-Write (`ERR_READ_BEFORE_WRITE_REQUIRED`) and
//!    out-of-band mutation detection (`ERR_STALE_FILE_VIEW` via `SHA-256`).
//! 2. [`apply_exact_unique_patch`]: Replaces blind `replacen(..., 1)` with an exact-unique target
//!    gate (`ERR_NON_UNIQUE_PATCH_TARGET` reporting 1-based duplicate line numbers) and returns a
//!    `±4`-line context receipt so the agent skips redundant post-edit re-reads.
//! 3. [`EvidenceSpillStore`]: Preserves oversized tool outputs losslessly in `.evidence/ev_<sha256>.txt`,
//!    returning a structured `25 head + diagnostics + 25 tail` summary with line-range paging.
//! 4. [`WorktreeProgressTracker`]: Incremental byte-content Merkle `SHA-256` & compiler-error
//!    fingerprint tracker that trips a Stall Breaker after `2` consecutive non-progressing turns.

use crate::fnv1a_64;
use crate::security::{constant_time_eq_32, sha256_digest};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Default inline character ceiling before spilling full output to `ev_<sha256>.txt`.
pub const DEFAULT_EVIDENCE_CEILING_CHARS: usize = 16_384;
/// Maximum lines returned in a single `browse_evidence` page.
pub const MAX_EVIDENCE_PAGE_LINES: usize = 400;
/// Consecutive mutation/build turns without byte progress or with identical error signature before tripping stall.
pub const UNCHANGED_MUTATION_TURN_LIMIT: u32 = 2;

fn hex_encode_32(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Normalize a workspace-relative path into a canonical ledger key (`/` separators, trimmed `./`).
pub fn normalize_rel_ledger_key(rel_path: &str) -> String {
    let mut norm = rel_path.trim().replace('\\', "/");
    while let Some(stripped) = norm.strip_prefix("./") {
        norm = stripped.to_string();
    }
    if cfg!(windows) {
        norm.to_lowercase()
    } else {
        norm
    }
}

/// Read modification timestamp in nanoseconds since `UNIX_EPOCH` (`0` if unavailable).
pub fn file_modified_ns(path: &Path) -> u128 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Tracked snapshot of a file read or written by the current session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedFileState {
    pub size_bytes: u64,
    pub modified_ns: u128,
    pub content_sha256: [u8; 32],
}

/// Mechanical failure codes emitted by [`SessionFileLedger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileLedgerError {
    ReadBeforeWriteRequired { rel_path: String },
    StaleFileView {
        rel_path: String,
        expected_sha256_hex: String,
        actual_sha256_hex: String,
    },
}

impl FileLedgerError {
    pub fn code(&self) -> &'static str {
        match self {
            FileLedgerError::ReadBeforeWriteRequired { .. } => "ERR_READ_BEFORE_WRITE_REQUIRED",
            FileLedgerError::StaleFileView { .. } => "ERR_STALE_FILE_VIEW",
        }
    }

    pub fn message(&self) -> String {
        match self {
            FileLedgerError::ReadBeforeWriteRequired { rel_path } => format!(
                "ERR_READ_BEFORE_WRITE_REQUIRED: Existing file `{}` has not been read in this session. Call `read_workspace_file` on `{}` first before overwriting or patching it.",
                rel_path, rel_path
            ),
            FileLedgerError::StaleFileView {
                rel_path,
                expected_sha256_hex,
                actual_sha256_hex,
            } => format!(
                "ERR_STALE_FILE_VIEW: File `{}` changed on disk since last read (expected sha256={}.., actual sha256={}..). Re-read `{}` before modifying.",
                rel_path,
                &expected_sha256_hex[..12],
                &actual_sha256_hex[..12],
                rel_path
            ),
        }
    }
}

/// Per-session file read/write ledger enforcing `Read-Before-Write` and `SHA-256` freshness.
#[derive(Debug, Clone, Default)]
pub struct SessionFileLedger {
    entries: HashMap<String, TrackedFileState>,
}

impl SessionFileLedger {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn record_read(&mut self, rel_path: &str, content_bytes: &[u8], modified_ns: u128) -> [u8; 32] {
        let digest = sha256_digest(content_bytes);
        let key = normalize_rel_ledger_key(rel_path);
        self.entries.insert(
            key,
            TrackedFileState {
                size_bytes: content_bytes.len() as u64,
                modified_ns,
                content_sha256: digest,
            },
        );
        digest
    }

    pub fn verify_write_allowed(
        &self,
        rel_path: &str,
        existing_disk_bytes: Option<&[u8]>,
    ) -> Result<(), FileLedgerError> {
        let Some(disk_bytes) = existing_disk_bytes else {
            // Brand-new file creation does not require a prior read.
            return Ok(());
        };
        let key = normalize_rel_ledger_key(rel_path);
        let Some(tracked) = self.entries.get(&key) else {
            return Err(FileLedgerError::ReadBeforeWriteRequired {
                rel_path: rel_path.to_string(),
            });
        };
        let actual_sha = sha256_digest(disk_bytes);
        if !constant_time_eq_32(&tracked.content_sha256, &actual_sha) {
            return Err(FileLedgerError::StaleFileView {
                rel_path: rel_path.to_string(),
                expected_sha256_hex: hex_encode_32(&tracked.content_sha256),
                actual_sha256_hex: hex_encode_32(&actual_sha),
            });
        }
        Ok(())
    }

    pub fn record_written(&mut self, rel_path: &str, new_bytes: &[u8], modified_ns: u128) -> String {
        let digest = self.record_read(rel_path, new_bytes, modified_ns);
        hex_encode_32(&digest)
    }

    pub fn tracked_count(&self) -> usize {
        self.entries.len()
    }
}

/// Mechanical failure codes emitted by [`apply_exact_unique_patch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchGateError {
    EmptyTarget,
    TargetNotFound { rel_path: String },
    NonUniqueTarget {
        rel_path: String,
        match_count: usize,
        match_lines: Vec<usize>,
    },
}

impl PatchGateError {
    pub fn code(&self) -> &'static str {
        match self {
            PatchGateError::EmptyTarget => "PATCH_EMPTY_TARGET_REJECTED",
            PatchGateError::TargetNotFound { .. } => "PATCH_TARGET_NOT_FOUND",
            PatchGateError::NonUniqueTarget { .. } => "ERR_NON_UNIQUE_PATCH_TARGET",
        }
    }

    pub fn message(&self) -> String {
        match self {
            PatchGateError::EmptyTarget => "PATCH_EMPTY_TARGET_REJECTED".to_string(),
            PatchGateError::TargetNotFound { rel_path } => format!(
                "PATCH_TARGET_NOT_FOUND: exact target block not found in `{}`",
                rel_path
            ),
            PatchGateError::NonUniqueTarget {
                rel_path,
                match_count,
                match_lines,
            } => format!(
                "ERR_NON_UNIQUE_PATCH_TARGET: target appears {} times in `{}` at lines {:?}. Include surrounding lines in `target` to make it unique, or set `replace_all: true`.",
                match_count, rel_path, match_lines
            ),
        }
    }
}

/// Successful surgical patch result with numbered `±4` context lines around the edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactPatchOutcome {
    pub updated_content: String,
    pub match_count: usize,
    pub first_match_line: usize,
    pub context_snippet: String,
}

/// Apply an exact string replacement only when `target` is unique (unless `replace_all == true`).
pub fn apply_exact_unique_patch(
    rel_path: &str,
    existing: &str,
    target: &str,
    replacement: &str,
    replace_all: bool,
) -> Result<ExactPatchOutcome, PatchGateError> {
    if target.is_empty() {
        return Err(PatchGateError::EmptyTarget);
    }

    let mut offsets: Vec<usize> = Vec::new();
    let mut match_lines: Vec<usize> = Vec::new();
    for (byte_idx, _) in existing.match_indices(target) {
        offsets.push(byte_idx);
        let line_no = existing[..byte_idx].bytes().filter(|&b| b == b'\n').count() + 1;
        match_lines.push(line_no);
    }

    if offsets.is_empty() {
        return Err(PatchGateError::TargetNotFound {
            rel_path: rel_path.to_string(),
        });
    }
    if offsets.len() > 1 && !replace_all {
        return Err(PatchGateError::NonUniqueTarget {
            rel_path: rel_path.to_string(),
            match_count: offsets.len(),
            match_lines,
        });
    }

    let first_offset = offsets[0];
    let first_line = match_lines[0];
    let updated_content = if replace_all {
        existing.replace(target, replacement)
    } else {
        let mut s = String::with_capacity(
            existing
                .len()
                .saturating_sub(target.len())
                .saturating_add(replacement.len()),
        );
        s.push_str(&existing[..first_offset]);
        s.push_str(replacement);
        s.push_str(&existing[first_offset + target.len()..]);
        s
    };

    let repl_lines = replacement.lines().count().max(1);
    let all_lines: Vec<&str> = updated_content.lines().collect();
    let total = all_lines.len();
    let win_start = first_line.saturating_sub(5).min(total);
    let win_end = (first_line.saturating_add(repl_lines).saturating_add(3)).min(total);
    let mut snippet = String::new();
    for (i, line) in all_lines[win_start..win_end].iter().enumerate() {
        snippet.push_str(&format!("{}: {}\n", win_start + i + 1, line));
    }

    Ok(ExactPatchOutcome {
        updated_content,
        match_count: offsets.len(),
        first_match_line: first_line,
        context_snippet: snippet,
    })
}

/// Envelope returned by [`EvidenceSpillStore::spill_if_oversized`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceOutputEnvelope {
    pub spilled: bool,
    pub evidence_id: Option<String>,
    pub total_lines: usize,
    pub total_bytes: usize,
    pub display_text: String,
}

/// Paged slice returned by [`EvidenceSpillStore::browse_evidence`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidencePageSlice {
    pub evidence_id: String,
    pub start_line: usize,
    pub end_line: usize,
    pub total_lines: usize,
    pub content: String,
}

/// Summary-first evidence store persisting oversized tool outputs to `.evidence/ev_<sha256>.txt`.
#[derive(Debug, Clone)]
pub struct EvidenceSpillStore {
    evidence_dir: PathBuf,
}

impl EvidenceSpillStore {
    pub fn new(evidence_dir: PathBuf) -> Self {
        Self { evidence_dir }
    }

    pub fn is_valid_evidence_id(id: &str) -> bool {
        let Some(hex_part) = id.strip_prefix("ev_") else {
            return false;
        };
        hex_part.len() == 64
            && hex_part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub fn spill_if_oversized(&self, raw_text: &str, ceiling_chars: usize) -> EvidenceOutputEnvelope {
        let total_bytes = raw_text.len();
        let lines: Vec<&str> = raw_text.lines().collect();
        let total_lines = lines.len();
        let char_count = raw_text.chars().count();

        if char_count <= ceiling_chars.max(256) {
            return EvidenceOutputEnvelope {
                spilled: false,
                evidence_id: None,
                total_lines,
                total_bytes,
                display_text: raw_text.to_string(),
            };
        }

        let digest = sha256_digest(raw_text.as_bytes());
        let ev_id = format!("ev_{}", hex_encode_32(&digest));
        if fs::create_dir_all(&self.evidence_dir).is_ok() {
            let file_path = self.evidence_dir.join(format!("{}.txt", ev_id));
            if !file_path.is_file() {
                let _ = fs::write(&file_path, raw_text.as_bytes());
            }
        }

        let head_end = 25.min(total_lines);
        let tail_start = total_lines.saturating_sub(25).max(head_end);
        let mut summary = String::with_capacity(4096);
        summary.push_str(&format!(
            "[EVIDENCE_SPILLED id=`{}` total_lines={} total_bytes={}]\n--- HEAD (lines 1..{}) ---\n",
            ev_id, total_lines, total_bytes, head_end
        ));
        for (idx, ln) in lines[..head_end].iter().enumerate() {
            summary.push_str(&format!("{}: {}\n", idx + 1, ln));
        }

        let mut diag_added = 0usize;
        for (idx, ln) in lines.iter().enumerate().take(tail_start).skip(head_end) {
            let is_diag = ln.contains("error[")
                || ln.contains("error:")
                || ln.contains("FAILED")
                || ln.contains("panicked at")
                || ln.contains("Traceback")
                || ln.contains("fatal:");
            if is_diag {
                if diag_added == 0 {
                    summary.push_str("--- EXTRACTED DIAGNOSTICS ---\n");
                }
                let clipped: String = ln.chars().take(240).collect();
                summary.push_str(&format!("{}: {}\n", idx + 1, clipped));
                diag_added += 1;
                if diag_added >= 30 {
                    break;
                }
            }
        }

        if tail_start < total_lines {
            summary.push_str(&format!(
                "--- TAIL (lines {}..{}) ---\n",
                tail_start + 1,
                total_lines
            ));
            for (offset, ln) in lines[tail_start..].iter().enumerate() {
                summary.push_str(&format!("{}: {}\n", tail_start + offset + 1, ln));
            }
        }
        summary.push_str(&format!(
            "--- PAGE POINTER: call `read_workspace_file` with `{{\"evidence_id\":\"{}\",\"start_line\":{},\"end_line\":{}}}` to inspect hidden lines ---",
            ev_id,
            head_end + 1,
            (head_end + 200).min(total_lines.max(1))
        ));

        EvidenceOutputEnvelope {
            spilled: true,
            evidence_id: Some(ev_id),
            total_lines,
            total_bytes,
            display_text: summary,
        }
    }

    pub fn browse_evidence(
        &self,
        evidence_id: &str,
        start_line: usize,
        end_line: usize,
    ) -> Result<EvidencePageSlice, String> {
        let trimmed = evidence_id.trim();
        if !Self::is_valid_evidence_id(trimmed) {
            return Err(format!(
                "ERR_INVALID_EVIDENCE_ID: `{}` must match `ev_<64 lowercase hex>`",
                trimmed
            ));
        }
        let file_path = self.evidence_dir.join(format!("{}.txt", trimmed));
        let raw = fs::read_to_string(&file_path)
            .map_err(|e| format!("ERR_EVIDENCE_NOT_FOUND(`{}`): {}", trimmed, e))?;
        let lines: Vec<&str> = raw.lines().collect();
        let total = lines.len();
        let s_one = start_line.max(1);
        let capped_end = end_line
            .max(s_one)
            .min(s_one.saturating_add(MAX_EVIDENCE_PAGE_LINES - 1));
        let s_idx = (s_one - 1).min(total);
        let e_idx = capped_end.min(total);
        let mut buf = String::new();
        for (off, ln) in lines[s_idx..e_idx].iter().enumerate() {
            buf.push_str(&format!("{}: {}\n", s_idx + off + 1, ln));
        }
        Ok(EvidencePageSlice {
            evidence_id: trimmed.to_string(),
            start_line: s_one,
            end_line: e_idx,
            total_lines: total,
            content: buf,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified_ns: u128,
}

/// Verdict emitted by [`WorktreeProgressTracker::observe_mutation_or_exec_turn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StallVerdict {
    Active {
        tree_sha256_hex: String,
        unchanged_turns: u32,
        identical_error_streak: u32,
    },
    Stalled {
        reason: String,
        unchanged_turns: u32,
        identical_error_streak: u32,
        error_signature_hash: u64,
    },
}

/// Incremental `SHA-256` directory fingerprint & compiler-error stall breaker.
#[derive(Debug, Clone, Default)]
pub struct WorktreeProgressTracker {
    stamp_cache: HashMap<String, (FileStamp, [u8; 32])>,
    last_tree_digest: Option<[u8; 32]>,
    unchanged_turns: u32,
    last_error_sig: Option<[u8; 32]>,
    identical_error_streak: u32,
}

impl WorktreeProgressTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn collect_tree_digests(
        &mut self,
        root: &Path,
        cur: &Path,
        depth: usize,
        acc: &mut Vec<(String, [u8; 32])>,
    ) {
        if depth > 32 || acc.len() >= 20_000 {
            return;
        }
        let Ok(entries) = fs::read_dir(cur) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(sym_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if sym_meta.file_type().is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if sym_meta.is_dir() {
                if matches!(
                    name.as_str(),
                    ".git" | "target" | "node_modules" | "vendor_raw" | ".gstack" | ".evidence"
                ) {
                    continue;
                }
                self.collect_tree_digests(root, &path, depth + 1, acc);
            } else if sym_meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let modified_ns = sym_meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let stamp = FileStamp {
                    len: sym_meta.len(),
                    modified_ns,
                };
                let file_sha = match self.stamp_cache.get(&rel) {
                    Some((cached_stamp, cached_sha)) if *cached_stamp == stamp => *cached_sha,
                    _ => {
                        let Ok(bytes) = fs::read(&path) else {
                            continue;
                        };
                        let sha = sha256_digest(&bytes);
                        self.stamp_cache.insert(rel.clone(), (stamp, sha));
                        sha
                    }
                };
                acc.push((rel, file_sha));
            }
        }
    }

    pub fn compute_worktree_digest(&mut self, root: &Path) -> [u8; 32] {
        let mut items = Vec::new();
        self.collect_tree_digests(root, root, 0, &mut items);
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let mut transcript = Vec::with_capacity(items.len() * 64);
        for (rel, sha) in items {
            transcript.extend_from_slice(rel.as_bytes());
            transcript.push(0);
            transcript.extend_from_slice(&sha);
        }
        sha256_digest(&transcript)
    }

    pub fn observe_mutation_or_exec_turn(
        &mut self,
        worktree_root: &Path,
        did_attempt_file_mutation: bool,
        normalized_error_text: Option<&str>,
    ) -> StallVerdict {
        let tree_digest = self.compute_worktree_digest(worktree_root);
        if did_attempt_file_mutation {
            if let Some(prev) = self.last_tree_digest {
                if constant_time_eq_32(&prev, &tree_digest) {
                    self.unchanged_turns = self.unchanged_turns.saturating_add(1);
                } else {
                    self.unchanged_turns = 0;
                }
            } else {
                self.unchanged_turns = 0;
            }
        } else if let Some(prev) = self.last_tree_digest {
            if !constant_time_eq_32(&prev, &tree_digest) {
                self.unchanged_turns = 0;
            }
        }
        self.last_tree_digest = Some(tree_digest);

        if let Some(err_txt) = normalized_error_text.map(str::trim).filter(|s| !s.is_empty()) {
            let err_sha = sha256_digest(err_txt.as_bytes());
            if let Some(prev_err) = self.last_error_sig {
                if constant_time_eq_32(&prev_err, &err_sha) {
                    self.identical_error_streak = self.identical_error_streak.saturating_add(1);
                } else {
                    self.identical_error_streak = 1;
                }
            } else {
                self.identical_error_streak = 1;
            }
            self.last_error_sig = Some(err_sha);
        } else {
            self.last_error_sig = None;
            self.identical_error_streak = 0;
        }

        let err_hash64 = self
            .last_error_sig
            .map(|s| fnv1a_64(&s))
            .unwrap_or_else(|| fnv1a_64(&tree_digest));

        if self.identical_error_streak >= UNCHANGED_MUTATION_TURN_LIMIT {
            return StallVerdict::Stalled {
                reason: format!(
                    "STALL_BREAKER_IDENTICAL_ERROR: identical failure signature repeated {} consecutive turns",
                    self.identical_error_streak
                ),
                unchanged_turns: self.unchanged_turns,
                identical_error_streak: self.identical_error_streak,
                error_signature_hash: err_hash64,
            };
        }
        if self.unchanged_turns >= UNCHANGED_MUTATION_TURN_LIMIT {
            return StallVerdict::Stalled {
                reason: format!(
                    "STALL_BREAKER_UNCHANGED_BYTES: worktree SHA-256 unchanged across {} consecutive mutation turns",
                    self.unchanged_turns
                ),
                unchanged_turns: self.unchanged_turns,
                identical_error_streak: self.identical_error_streak,
                error_signature_hash: err_hash64,
            };
        }

        StallVerdict::Active {
            tree_sha256_hex: hex_encode_32(&tree_digest),
            unchanged_turns: self.unchanged_turns,
            identical_error_streak: self.identical_error_streak,
        }
    }
}

/// Bundled per-session mechanical guard state attached to autonomous agent loops.
#[derive(Debug, Clone)]
pub struct SessionHarnessGuard {
    pub file_ledger: SessionFileLedger,
    pub evidence_store: EvidenceSpillStore,
    pub progress_tracker: WorktreeProgressTracker,
    pub unlocked_tools: std::collections::BTreeSet<String>,
    pub active_pod: Option<crate::deferred_tools::TaskPodId>,
}

impl SessionHarnessGuard {
    pub fn new(evidence_dir: PathBuf) -> Self {
        Self {
            file_ledger: SessionFileLedger::new(),
            evidence_store: EvidenceSpillStore::new(evidence_dir),
            progress_tracker: WorktreeProgressTracker::new(),
            unlocked_tools: std::collections::BTreeSet::new(),
            active_pod: None,
        }
    }
}
