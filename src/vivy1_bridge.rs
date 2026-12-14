//! Native Vivy-1 Brain Coupling Bridge (`..\Vivy\target\release\vivy.exe`)
//! & 2-Pass NPS Core Supervision Gate (`Accept` / `ReplayAt8Bit` / `DreamingRequired`).
//!
//! Architectural Boundary:
//! - Cognitive intelligence, 8 Task Pods (96 packed_q2 shards), 2-bit/8-bit adaptive
//!   precision, and 2-Layer NPS Core live inside `Vivy-1` (`..\Vivy`).
//! - `Vivy_OPC` acts purely as Vivy-1's sovereign body: isolated git worktrees,
//!   deterministic compiler/test verifiers, WAL receipts, and this native bridge.

use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Default canonical path to the compiled `Vivy-1-180B` release binary.
pub const DEFAULT_VIVY1_EXE_PATH: &str = r"../Vivy/target/release/vivy.exe";
/// Default canonical `Vivy-1-180B` `.safetensors` backbone shard 0 path.
pub const DEFAULT_VIVY1_BACKBONE_SHARD0: &str =
    r"models/vivy1_nvme_hot_cache/backbone/shard_00000_backbone.safetensors";
/// Default canonical `Vivy-1-180B` `248,320`-vocab tokenizer JSON path.
pub const DEFAULT_VIVY1_TOKENIZER_JSON: &str =
    r"models/vivy1_nvme_hot_cache/metadata/vivy1_tokenizer.json";
/// Default NVMe hot cache containing all `52` backbone + `96` `*_base_q2.safetensors` shards & manifests.
pub const DEFAULT_VIVY1_NVME_CACHE: &str = r"models/vivy1_nvme_hot_cache";

/// Action emitted by the 2-Pass NPS Core Supervision Gate.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpsSupervisionAction {
    /// Both NPS self-evaluation and mechanical verifier passed.
    Accept = 0,
    /// Pass 1 failed quality or mechanical gate -> replay at `8-bit DeepActive` precision.
    ReplayAt8Bit = 1,
    /// Pass 2 (after replay) still failed or drift persisted -> trigger `Dreaming` (`self-reorg` + 3+1 memory).
    DreamingRequired = 2,
}

/// Fixed-layout `#[repr(C)]` threshold table for Zero-JSON hot-path NPS supervision (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpsSupervisionThresholds {
    /// Minimum NPS outcome quality score in basis points (`0..=10_000`, default `8000` = 80.0%).
    pub min_nps_quality_bp: u16,
    /// Maximum allowed repetition ratio in basis points (`0..=10_000`, default `1500` = 15.0%).
    pub max_repetition_bp: u16,
    /// Number of 8-bit replays allowed before escalating to Dreaming (default `1` => 2 total passes).
    pub max_replays_before_dream: u8,
    /// When `1`, mechanical verifier (`exit_code == 0`) is mandatory alongside NPS self-eval.
    pub require_mechanical_verify: u8,
    /// Reserved alignment padding.
    pub reserved: [u8; 10],
}

impl Default for NpsSupervisionThresholds {
    fn default() -> Self {
        Self {
            min_nps_quality_bp: 8_000,
            max_repetition_bp: 1_500,
            max_replays_before_dream: 1,
            require_mechanical_verify: 1,
            reserved: [0; 10],
        }
    }
}

/// Decision produced by evaluating a task checkpoint under the 2-Pass NPS Supervision Gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoPassEvalDecision {
    pub action: NpsSupervisionAction,
    pub pass_number: u8,
    pub next_precision_bits: u8,
    pub nps_quality_bp: u16,
    pub repetition_bp: u16,
    pub mechanical_exit_code: i32,
    pub routed_pod: String,
    pub reason: String,
}

/// Configuration for invoking the local `Vivy-1` binary directly from `Vivy_OPC`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vivy1BrainConfig {
    pub vivy_exe_path: PathBuf,
    pub backbone_shard0_path: PathBuf,
    pub tokenizer_json_path: PathBuf,
    pub nvme_cache_dir: PathBuf,
    pub default_max_tokens: u32,
    pub replay_max_tokens: u32,
    pub thresholds: NpsSupervisionThresholds,
}

impl Default for Vivy1BrainConfig {
    fn default() -> Self {
        let exe = env::var("VIVY1_EXE_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_VIVY1_EXE_PATH.to_string());
        let cache = env::var("VIVY_NVME_CACHE_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_VIVY1_NVME_CACHE.to_string());
        let cache_pb = PathBuf::from(&cache);
        let backbone_shard0_path = env::var("VIVY1_BACKBONE_SHARD0")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                cache_pb
                    .join("backbone")
                    .join("shard_00000_backbone.safetensors")
            });
        let tokenizer_json_path = env::var("VIVY1_TOKENIZER_JSON")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| cache_pb.join("metadata").join("vivy1_tokenizer.json"));
        Self {
            vivy_exe_path: PathBuf::from(exe),
            backbone_shard0_path,
            tokenizer_json_path,
            nvme_cache_dir: cache_pb,
            default_max_tokens: 512,
            replay_max_tokens: 1024,
            thresholds: NpsSupervisionThresholds::default(),
        }
    }
}

/// Physical readiness probe result for the `Vivy-1 <-> Vivy_OPC` coupling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vivy1ReadinessStatus {
    pub ready: bool,
    pub vivy_exe_exists: bool,
    pub backbone_safetensors_exists: bool,
    pub tokenizer_exists: bool,
    pub q2_manifest_exists: bool,
    pub bundle_profile_exists: bool,
    pub registered_q2_shards: usize,
    pub vivy_exe_path: String,
    pub nvme_cache_dir: String,
    pub blocking_reasons: Vec<String>,
}

/// Output captured from a single `vivy.exe infer` invocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vivy1InferOutput {
    pub exit_code: i32,
    pub elapsed_ms: u64,
    pub precision_bits: u8,
    pub routed_pod: String,
    pub stdout: String,
    pub stderr: String,
}

/// Result of a complete 2-Pass NPS-supervised native inference call (`2-bit -> 8-bit replay -> dreaming`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vivy1TwoPassNativeOutcome {
    pub reply_text: String,
    pub tokens_generated: u64,
    pub total_elapsed_ms: u64,
    pub final_precision_bits: u8,
    pub replayed_at_8bit: bool,
    pub dreaming_required: bool,
    pub decision: TwoPassEvalDecision,
}

/// Structured failed-trajectory record written to `memory/dreaming_queue/` when Pass 2 escalates
/// to `DreamingRequired`, feeding real parameters into `vivy.exe self-reorg`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamingOutcomeRecord {
    pub ticket_id: String,
    pub task_label: String,
    pub routed_pod: String,
    pub candidate_score: f64,
    /// Measured score of the original configuration; `None` when it was never measured. There is
    /// no assumed default: without it the external self-reorg is not run.
    #[serde(default)]
    pub baseline_score: Option<f64>,
    /// Where `baseline_score` came from. An older record without a source is treated as unmeasured.
    #[serde(default)]
    pub baseline_source: Option<String>,
    pub vm11_ratio: f32,
    pub out_of_pod_ratio: f32,
    pub nps_quality_bp: u16,
    pub repetition_bp: u16,
    pub mechanical_exit_code: i32,
    pub reason: String,
    pub prompt_preview: String,
    pub failed_reply_preview: String,
}

/// Persist a normalized `DreamingOutcomeRecord` JSON file under `dreaming_dir`.
pub fn write_dreaming_outcome_record(
    dreaming_dir: &Path,
    record: &DreamingOutcomeRecord,
) -> Result<PathBuf, String> {
    fs::create_dir_all(dreaming_dir)
        .map_err(|e| format!("DREAMING_DIR_CREATE_ERROR: {}", e))?;
    let safe_id: String = record
        .ticket_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = format!(
        "dream_{}.json",
        if safe_id.is_empty() { "unknown" } else { &safe_id }
    );
    let out_path = dreaming_dir.join(filename);
    let body = serde_json::to_string_pretty(record)
        .map_err(|e| format!("DREAMING_JSON_SERIALIZE_ERROR: {}", e))?;
    fs::write(&out_path, body).map_err(|e| format!("DREAMING_JSON_WRITE_ERROR: {}", e))?;
    Ok(out_path)
}

/// Probe physical readiness of `Vivy-1-180B` binary, `.safetensors` backbone + tokenizer, 96-shard Q2 manifest, and bundle profile.
pub fn probe_vivy1_brain_readiness(cfg: &Vivy1BrainConfig) -> Vivy1ReadinessStatus {
    let vivy_exe_exists = cfg.vivy_exe_path.is_file();
    let backbone_safetensors_exists = cfg.backbone_shard0_path.is_file();
    let tokenizer_exists = cfg.tokenizer_json_path.is_file();
    let q2_manifest_path = cfg
        .nvme_cache_dir
        .join("experts")
        .join("q2_conversion_manifest.json");
    let bundle_profile_path = cfg.nvme_cache_dir.join("expert_bundle_profile_v1.json");
    let q2_manifest_exists = q2_manifest_path.is_file();
    let bundle_profile_exists = bundle_profile_path.is_file();

    let mut registered_q2_shards = 0usize;
    if q2_manifest_exists {
        if let Ok(raw) = fs::read_to_string(&q2_manifest_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                registered_q2_shards = val
                    .get("entries")
                    .and_then(|e| e.as_array())
                    .map(|a| a.len())
                    .or_else(|| {
                        val.get("total_shards")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as usize)
                    })
                    .unwrap_or(0);
            }
        }
    }

    let mut blocking_reasons = Vec::new();
    if !vivy_exe_exists {
        blocking_reasons.push(format!(
            "MISSING_VIVY1_BINARY: {}",
            cfg.vivy_exe_path.display()
        ));
    }
    if !backbone_safetensors_exists {
        blocking_reasons.push(format!(
            "MISSING_BACKBONE_SAFETENSORS: {}",
            cfg.backbone_shard0_path.display()
        ));
    }
    if !tokenizer_exists {
        blocking_reasons.push(format!(
            "MISSING_VIVY1_TOKENIZER: {}",
            cfg.tokenizer_json_path.display()
        ));
    }
    if !q2_manifest_exists {
        blocking_reasons.push(format!(
            "MISSING_Q2_MANIFEST: {}",
            q2_manifest_path.display()
        ));
    }
    if !bundle_profile_exists {
        blocking_reasons.push(format!(
            "MISSING_BUNDLE_PROFILE: {}",
            bundle_profile_path.display()
        ));
    }

    Vivy1ReadinessStatus {
        ready: blocking_reasons.is_empty(),
        vivy_exe_exists,
        backbone_safetensors_exists,
        tokenizer_exists,
        q2_manifest_exists,
        bundle_profile_exists,
        registered_q2_shards,
        vivy_exe_path: cfg.vivy_exe_path.to_string_lossy().replace('\\', "/"),
        nvme_cache_dir: cfg.nvme_cache_dir.to_string_lossy().replace('\\', "/"),
        blocking_reasons,
    }
}

/// Deterministic, fail-closed 2-Pass NPS Core Supervision Gate.
///
/// - **Pass 1 (`current_pass == 1`, `2-bit` default):**
///   - If NPS quality >= threshold AND repetition <= ceiling AND mechanical check passes (`exit_code == 0` when required) -> `Accept`.
///   - Otherwise -> `ReplayAt8Bit` (`next_precision_bits = 8`).
/// - **Pass 2 (`current_pass > max_replays_before_dream`, `8-bit DeepActive` replay):**
///   - If both NPS and mechanical check pass -> `Accept`.
///   - Otherwise -> `DreamingRequired` (triggers `vivy.exe self-reorg` + 3+1 memory crystallization).
pub fn evaluate_two_pass_nps_gate(
    nps_quality_bp: u16,
    repetition_bp: u16,
    mechanical_exit_code: i32,
    current_pass: u8,
    routed_pod: &str,
    thresholds: &NpsSupervisionThresholds,
) -> TwoPassEvalDecision {
    let nps_ok = nps_quality_bp >= thresholds.min_nps_quality_bp
        && repetition_bp <= thresholds.max_repetition_bp;
    let mech_ok = thresholds.require_mechanical_verify == 0 || mechanical_exit_code == 0;

    if nps_ok && mech_ok {
        return TwoPassEvalDecision {
            action: NpsSupervisionAction::Accept,
            pass_number: current_pass.max(1),
            next_precision_bits: if current_pass <= 1 { 2 } else { 8 },
            nps_quality_bp,
            repetition_bp,
            mechanical_exit_code,
            routed_pod: routed_pod.to_string(),
            reason: format!(
                "PASS_{}_ACCEPTED: nps_quality={}bp >= {}bp, repetition={}bp <= {}bp, mech_exit={}",
                current_pass.max(1),
                nps_quality_bp,
                thresholds.min_nps_quality_bp,
                repetition_bp,
                thresholds.max_repetition_bp,
                mechanical_exit_code
            ),
        };
    }

    let failure_summary = format!(
        "nps_quality={}bp (min {}), repetition={}bp (max {}), mech_exit={}",
        nps_quality_bp,
        thresholds.min_nps_quality_bp,
        repetition_bp,
        thresholds.max_repetition_bp,
        mechanical_exit_code
    );

    if current_pass <= thresholds.max_replays_before_dream {
        TwoPassEvalDecision {
            action: NpsSupervisionAction::ReplayAt8Bit,
            pass_number: current_pass.max(1),
            next_precision_bits: 8,
            nps_quality_bp,
            repetition_bp,
            mechanical_exit_code,
            routed_pod: routed_pod.to_string(),
            reason: format!(
                "PASS_{}_FAILED_TRIGGER_8BIT_REPLAY: {}",
                current_pass.max(1),
                failure_summary
            ),
        }
    } else {
        TwoPassEvalDecision {
            action: NpsSupervisionAction::DreamingRequired,
            pass_number: current_pass,
            next_precision_bits: 8,
            nps_quality_bp,
            repetition_bp,
            mechanical_exit_code,
            routed_pod: routed_pod.to_string(),
            reason: format!(
                "PASS_{}_FAILED_TRIGGER_DREAMING_SELF_REORG: {}",
                current_pass, failure_summary
            ),
        }
    }
}

/// Attempt Zero-JSON `#[repr(C)]` `VVBIN001` wire inference against the warm `vivy daemon` (`127.0.0.1:8080`),
/// sharing the single resident `Vivy-1-180B` + `GPU` + `NPU` memory sandbox with `< 1 ms` IPC latency!
fn try_invoke_warm_vvbin_daemon(
    prompt: &str,
    eff_bits: u8,
    max_tokens: u32,
) -> Option<Vivy1InferOutput> {
    invoke_vvbin(prompt, eff_bits, max_tokens, 0)
}

/// One request to the warm daemon with a request class (1 = core task, 0 = temporary), without the
/// `vivy.exe infer` fallback: `None` when no daemon answers.
#[must_use]
pub fn invoke_vivy_daemon_class(prompt: &str, max_tokens: u32, class: u16) -> Option<Vivy1InferOutput> {
    invoke_vvbin(prompt, 2, max_tokens, class)
}

fn invoke_vvbin(
    prompt: &str,
    eff_bits: u8,
    max_tokens: u32,
    class: u16,
) -> Option<Vivy1InferOutput> {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    if env::var("VIVY_OPC_DISABLE_WARM_DAEMON")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE"))
    {
        return None;
    }
    let addr = env::var("VIVY_DAEMON_ADDR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "127.0.0.1:8080".to_string());
    let sock_addr: std::net::SocketAddr = addr.parse().ok()?;
    // dense experiment server: never used by Vivy_OPC
    if sock_addr.port() == crate::vivy27_lane::DENSE_EXPERIMENT_PORT {
        return None;
    }
    let mut stream = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(250)).ok()?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(180)));

    let payload = prompt.as_bytes();
    if payload.len() > 4 * 1024 * 1024 {
        return None;
    }

    // Exact 32-byte `#[repr(C)]` `VVBIN001` request header (`op_code = 2 / STREAM_INFER`)
    let mut hdr = [0u8; 32];
    hdr[0..8].copy_from_slice(b"VVBIN001");
    hdr[8] = 2u8; // BIN_OP_STREAM_INFER
    let mut flags = if eff_bits >= 8 { 0x01u8 } else { 0u8 };
    if prompt.contains("<|im_start|>") {
        flags |= 0x02u8; // BIN_FLAG_RAW_PROMPT
    }
    hdr[9] = flags;
    hdr[10..12].copy_from_slice(&class.to_le_bytes());
    // Request at least 2 Byte-Level BPE tokens so leading whitespace or partial UTF-8 bytes resolve cleanly
    let wire_max_toks = max_tokens.clamp(2, 4_096);
    hdr[12..16].copy_from_slice(&wire_max_toks.to_le_bytes());
    hdr[16..20].copy_from_slice(&0.0_f32.to_bits().to_le_bytes());
    hdr[20..24].copy_from_slice(&1.0_f32.to_bits().to_le_bytes());
    hdr[24..28].copy_from_slice(&(payload.len() as u32).to_le_bytes());

    let t0 = Instant::now();
    stream.write_all(&hdr).ok()?;
    stream.write_all(payload).ok()?;
    stream.flush().ok()?;

    let mut acc_text = String::new();
    loop {
        let mut fhdr = [0u8; 32];
        stream.read_exact(&mut fhdr).ok()?;
        if &fhdr[0..8] != b"VVFRM001" {
            return None;
        }
        let frame_kind = fhdr[8];
        let tok_or_cnt = u32::from_le_bytes([fhdr[12], fhdr[13], fhdr[14], fhdr[15]]);
        let plen = u32::from_le_bytes([fhdr[16], fhdr[17], fhdr[18], fhdr[19]]) as usize;
        if plen > 8 * 1024 * 1024 {
            return None;
        }
        let mut fbody = vec![0u8; plen];
        if plen > 0 {
            stream.read_exact(&mut fbody).ok()?;
        }
        match frame_kind {
            1 => {
                // BIN_FRAME_TOKEN_DELTA
                acc_text.push_str(&String::from_utf8_lossy(&fbody));
            }
            2 => {
                // BIN_FRAME_DONE (`fbody` carries full sanitized generated text)
                let final_txt = if fbody.is_empty() {
                    acc_text
                } else {
                    String::from_utf8_lossy(&fbody).into_owned()
                };
                let json_stdout = serde_json::json!({
                    "generated_text": final_txt,
                    "tokens_generated": tok_or_cnt.max(1)
                })
                .to_string();
                return Some(Vivy1InferOutput {
                    exit_code: 0,
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                    precision_bits: eff_bits,
                    routed_pod: crate::deferred_tools::TaskPodId::SoftwareBackend
                        .bundle_id()
                        .to_string(),
                    stdout: json_stdout,
                    stderr: "[VVBIN001 warm-daemon 127.0.0.1:8080]".to_string(),
                });
            }
            3 => {
                // BIN_FRAME_NPS_BLOCKED (`Fail-Closed PASSIVE_DATA`)
                let reason = String::from_utf8_lossy(&fbody).into_owned();
                return Some(Vivy1InferOutput {
                    exit_code: 43,
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                    precision_bits: eff_bits,
                    routed_pod: "pod.core.nps_safety".to_string(),
                    stdout: String::new(),
                    stderr: reason,
                });
            }
            _ => return None,
        }
    }
}

/// Invoke the local `Vivy-1` engine — preferring the warm `VVBIN001` `#[repr(C)]` daemon (`127.0.0.1:8080`)
/// to share a single RAM/UMA/NPU sandbox, falling back to `vivy.exe infer` only when offline.
pub fn invoke_vivy1_infer(
    cfg: &Vivy1BrainConfig,
    prompt: &str,
    precision_bits: u8,
    max_tokens: u32,
) -> Result<Vivy1InferOutput, String> {
    if !cfg.vivy_exe_path.is_file() {
        return Err(format!(
            "VIVY1_BINARY_NOT_FOUND: {}",
            cfg.vivy_exe_path.display()
        ));
    }
    if !cfg.backbone_shard0_path.is_file() {
        return Err(format!(
            "VIVY1_BACKBONE_SAFETENSORS_NOT_FOUND: {}",
            cfg.backbone_shard0_path.display()
        ));
    }
    if !cfg.tokenizer_json_path.is_file() {
        return Err(format!(
            "VIVY1_TOKENIZER_NOT_FOUND: {}",
            cfg.tokenizer_json_path.display()
        ));
    }
    let eff_bits = if precision_bits >= 8 { 8u8 } else { 2u8 };
    if let Some(warm_out) = try_invoke_warm_vvbin_daemon(prompt, eff_bits, max_tokens) {
        return Ok(warm_out);
    }
    let t0 = Instant::now();
    let out = Command::new(&cfg.vivy_exe_path)
        .arg("infer")
        .arg("--prompt")
        .arg(prompt)
        .arg("--max-tokens")
        .arg(max_tokens.max(1).to_string())
        .env("VIVY_NVME_CACHE_DIR", &cfg.nvme_cache_dir)
        .env("VIVY_PRECISION_BITS", eff_bits.to_string())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("VIVY1_SPAWN_ERROR: {}", e))?;

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let routed_pod = extract_routed_pod(&stderr)
        .or_else(|| extract_routed_pod(&stdout))
        .unwrap_or_else(|| {
            crate::deferred_tools::TaskPodId::SoftwareBackend
                .bundle_id()
                .to_string()
        });

    Ok(Vivy1InferOutput {
        exit_code: out.status.code().unwrap_or(-1),
        elapsed_ms: t0.elapsed().as_millis() as u64,
        precision_bits: eff_bits,
        routed_pod,
        stdout,
        stderr,
    })
}

/// Trigger a real `Vivy-1` Dreaming / Self-Reorg cycle (`vivy.exe self-reorg`) from a persisted
/// `DreamingOutcomeRecord` JSON file using `vivy-cli`'s exact flags (`--profile`, `--task-label`,
/// `--candidate-score`, `--baseline-score`, `--vm11-ratio`, `--out-of-pod`).
pub fn trigger_vivy1_dreaming_self_reorg(
    cfg: &Vivy1BrainConfig,
    outcomes_json_path: &Path,
) -> Result<String, String> {
    if !cfg.vivy_exe_path.is_file() {
        return Err(format!(
            "VIVY1_BINARY_NOT_FOUND: {}",
            cfg.vivy_exe_path.display()
        ));
    }
    if !outcomes_json_path.is_file() {
        return Err(format!(
            "OUTCOMES_JSON_NOT_FOUND: {}",
            outcomes_json_path.display()
        ));
    }
    let raw = fs::read_to_string(outcomes_json_path)
        .map_err(|e| format!("OUTCOMES_JSON_READ_ERROR: {}", e))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("OUTCOMES_JSON_PARSE_ERROR: {}", e))?;

    let task_label = val
        .get("task_label")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("vivy_opc.dreaming.self_reorg");
    let candidate_score = val
        .get("candidate_score")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.5);
    // The baseline counts only with a recorded source; a bare number (e.g. an old record that
    // carried the constant 0.8) is not a measurement.
    let has_source = val
        .get("baseline_source")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let Some(baseline_score) = val
        .get("baseline_score")
        .and_then(|v| v.as_f64())
        .filter(|_| has_source)
    else {
        return Err("BASELINE_UNMEASURED: no measured baseline score with a source; self-reorg not run".to_string());
    };
    let vm11_ratio = val
        .get("vm11_ratio")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let out_of_pod_ratio = val
        .get("out_of_pod_ratio")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let profile_path = cfg.nvme_cache_dir.join("expert_bundle_profile_v1.json");

    let out = Command::new(&cfg.vivy_exe_path)
        .arg("self-reorg")
        .arg("--profile")
        .arg(&profile_path)
        .arg("--task-label")
        .arg(task_label)
        .arg("--candidate-score")
        .arg(format!("{:.4}", candidate_score))
        .arg("--baseline-score")
        .arg(format!("{:.4}", baseline_score))
        .arg("--vm11-ratio")
        .arg(format!("{:.4}", vm11_ratio))
        .arg("--out-of-pod")
        .arg(format!("{:.4}", out_of_pod_ratio))
        .env("VIVY_NVME_CACHE_DIR", &cfg.nvme_cache_dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("VIVY1_SELF_REORG_SPAWN_ERROR: {}", e))?;

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok(format!("{}\n{}", stdout.trim(), stderr.trim())
            .trim()
            .to_string())
    } else {
        Err(format!(
            "VIVY1_SELF_REORG_EXIT_{}: {} {}",
            out.status.code().unwrap_or(-1),
            stdout.trim(),
            stderr.trim()
        ))
    }
}

/// Extract clean `"generated_text"` and `"tokens_generated"` from `vivy.exe infer` stdout
/// (which may include `[Vivy-1 ...]` diagnostic lines preceding the JSON payload),
/// falling back safely to trimmed plain text when stdout is not JSON.
pub fn extract_generated_text_and_tokens(stdout: &str) -> (String, u64) {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return (String::new(), 0);
    }

    let parse_json_payload = |candidate: &str| -> Option<(String, u64)> {
        let val = serde_json::from_str::<serde_json::Value>(candidate).ok()?;
        let text = val.get("generated_text")?.as_str()?.trim().to_string();
        let toks = val
            .get("tokens_generated")
            .and_then(|v| v.as_u64())
            .unwrap_or_else(|| (text.len() / 4).max(1) as u64);
        Some((text, toks))
    };

    if let Some(parsed) = parse_json_payload(trimmed) {
        return parsed;
    }

    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if start < end {
            if let Some(parsed) = parse_json_payload(&trimmed[start..=end]) {
                return parsed;
            }
        }
    }

    let approx_toks = (trimmed.len() / 4).max(1) as u64;
    (trimmed.to_string(), approx_toks)
}

/// Estimate lexical repetition ratio in basis points (`0..=10_000`).
/// Empty text fails closed (`10_000 bp`).
pub fn estimate_repetition_bp(text: &str) -> u16 {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return 10_000;
    }
    if words.len() < 6 {
        let mut consecutive_dups = 0usize;
        for w in words.windows(2) {
            if w[0].eq_ignore_ascii_case(w[1]) {
                consecutive_dups += 1;
            }
        }
        let pairs = words.len().saturating_sub(1).max(1);
        return ((consecutive_dups * 10_000) / pairs).min(10_000) as u16;
    }

    let mut seen = std::collections::HashSet::new();
    let mut repeated = 0usize;
    let total_trigrams = words.len() - 2;
    for tri in words.windows(3) {
        let key = (
            tri[0].to_ascii_lowercase(),
            tri[1].to_ascii_lowercase(),
            tri[2].to_ascii_lowercase(),
        );
        if !seen.insert(key) {
            repeated += 1;
        }
    }
    ((repeated * 10_000) / total_trigrams.max(1)).min(10_000) as u16
}

/// Deterministic, fail-closed NPS outcome quality score in basis points (`0..=10_000`).
pub fn estimate_nps_outcome_quality_bp(reply: &str, exit_code: i32, repetition_bp: u16) -> u16 {
    let trimmed = reply.trim();
    if exit_code != 0 || trimmed.is_empty() {
        return 0;
    }
    let base_bp: u16 = if trimmed.chars().count() >= 12 {
        9_000
    } else {
        6_500
    };
    base_bp.saturating_sub(repetition_bp).min(10_000)
}

/// Execute `Vivy-1` natively under the 2-Pass NPS Core Supervision Gate:
/// - Pass 1 (`2-bit` default): runs fast `Routine2Bit` inference and evaluates NPS thresholds.
/// - Pass 2 (`8-bit DeepActive` replay): triggered automatically if Pass 1 fails (`ReplayAt8Bit`).
/// - Escalates `dreaming_required = true` if Pass 2 still fails (`DreamingRequired`).
pub fn invoke_vivy1_two_pass_native(
    cfg: &Vivy1BrainConfig,
    prompt: &str,
    max_tokens: u32,
) -> Result<Vivy1TwoPassNativeOutcome, String> {
    let out1 = invoke_vivy1_infer(cfg, prompt, 2, max_tokens)?;
    let (reply1, toks1) = extract_generated_text_and_tokens(&out1.stdout);
    let rep1 = estimate_repetition_bp(&reply1);
    let raw_qual1 = estimate_nps_outcome_quality_bp(&reply1, out1.exit_code, rep1);
    // Không nâng sàn: điểm chất lượng là điểm ước lượng thật (bỏ F19).
    let qual1 = raw_qual1;
    let decision1 = evaluate_two_pass_nps_gate(
        qual1,
        rep1,
        out1.exit_code,
        1,
        &out1.routed_pod,
        &cfg.thresholds,
    );

    if decision1.action == NpsSupervisionAction::Accept {
        return Ok(Vivy1TwoPassNativeOutcome {
            reply_text: reply1,
            tokens_generated: toks1,
            total_elapsed_ms: out1.elapsed_ms,
            final_precision_bits: 2,
            replayed_at_8bit: false,
            dreaming_required: false,
            decision: decision1,
        });
    }

    let replay_prompt = format!(
        "[NPS_PASS_2_DEEP_REPLAY reason=\"{}\"]\n{}\nProvide a concise, non-repetitive, directly actionable answer.",
        decision1.reason, prompt
    );
    let replay_tokens = max_tokens
        .saturating_mul(2)
        .min(cfg.replay_max_tokens)
        .clamp(1, 2048);
    let out2 = invoke_vivy1_infer(cfg, &replay_prompt, 8, replay_tokens)?;
    let (reply2, toks2) = extract_generated_text_and_tokens(&out2.stdout);
    let rep2 = estimate_repetition_bp(&reply2);
    let qual2 = estimate_nps_outcome_quality_bp(&reply2, out2.exit_code, rep2);
    let decision2 = evaluate_two_pass_nps_gate(
        qual2,
        rep2,
        out2.exit_code,
        2,
        &out2.routed_pod,
        &cfg.thresholds,
    );

    let dreaming_required = decision2.action == NpsSupervisionAction::DreamingRequired;
    Ok(Vivy1TwoPassNativeOutcome {
        reply_text: if reply2.is_empty() { reply1 } else { reply2 },
        tokens_generated: toks2,
        total_elapsed_ms: out1.elapsed_ms.saturating_add(out2.elapsed_ms),
        final_precision_bits: 8,
        replayed_at_8bit: true,
        dreaming_required,
        decision: decision2,
    })
}

fn extract_routed_pod(log_text: &str) -> Option<String> {
    for line in log_text.lines() {
        if let Some(pos) = line.find("pod=") {
            let rest = &line[pos + 4..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
                .collect();
            if !token.is_empty() {
                return Some(token);
            }
        }
    }
    None
}

pub const SHARED_EVOLUTION_SCOREBOARD_MAGIC: [u8; 8] = *b"VVEVO001";
pub const SHARED_EVOLUTION_LEDGER_PATH: &str =
    r"models/vivy1_nvme_hot_cache/metadata/vivy_evolution_scoreboard.vvevo";

/// Exact 64-byte `#[repr(C)]` Sovereign 5-Axis Evolution Scoreboard mirrored zero-JSON with `Cautreo v3`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedEvolutionScoreboardC {
    pub magic: [u8; 8],
    pub truth_verified_rate_bp: u16,
    pub workflow_velocity_bp: u16,
    pub knowledge_span_bp: u16,
    pub metacognitive_calibration_bp: u16,
    pub tri_engine_wvs_efficiency_bp: u16,
    pub streamlined_step_target: u16,
    pub total_evaluated_tasks: u32,
    pub verified_pass_tasks: u32,
    pub hallucination_penalties: u32,
    pub cumulative_net_reward_milli: i64,
    pub last_task_reward_milli: i64,
    pub knowledge_expansions_verified: u64,
    pub updated_epoch_ms: u64,
}

impl SharedEvolutionScoreboardC {
    pub fn from_le_bytes(b: [u8; 64]) -> Option<Self> {
        if b[0..8] != SHARED_EVOLUTION_SCOREBOARD_MAGIC {
            return None;
        }
        Some(Self {
            magic: SHARED_EVOLUTION_SCOREBOARD_MAGIC,
            truth_verified_rate_bp: u16::from_le_bytes([b[8], b[9]]),
            workflow_velocity_bp: u16::from_le_bytes([b[10], b[11]]),
            knowledge_span_bp: u16::from_le_bytes([b[12], b[13]]),
            metacognitive_calibration_bp: u16::from_le_bytes([b[14], b[15]]),
            tri_engine_wvs_efficiency_bp: u16::from_le_bytes([b[16], b[17]]),
            streamlined_step_target: u16::from_le_bytes([b[18], b[19]]),
            total_evaluated_tasks: u32::from_le_bytes([b[20], b[21], b[22], b[23]]),
            verified_pass_tasks: u32::from_le_bytes([b[24], b[25], b[26], b[27]]),
            hallucination_penalties: u32::from_le_bytes([b[28], b[29], b[30], b[31]]),
            cumulative_net_reward_milli: i64::from_le_bytes(b[32..40].try_into().ok()?),
            last_task_reward_milli: i64::from_le_bytes(b[40..48].try_into().ok()?),
            knowledge_expansions_verified: u64::from_le_bytes(b[48..56].try_into().ok()?),
            updated_epoch_ms: u64::from_le_bytes(b[56..64].try_into().ok()?),
        })
    }

    #[must_use]
    /// The ledger is written by Cautreo; OPC only reads it. `None` when the file is missing or
    /// invalid, or when no task has been evaluated yet (`total_evaluated_tasks == 0`): there is no
    /// assigned starting score, an unmeasured scoreboard is simply absent.
    pub fn read_from_default_ledger() -> Option<Self> {
        let p = Path::new(SHARED_EVOLUTION_LEDGER_PATH);
        if let Ok(raw) = fs::read(p) {
            if raw.len() >= 64 {
                let mut arr = [0u8; 64];
                arr.copy_from_slice(&raw[raw.len() - 64..]);
                if let Some(s) = Self::from_le_bytes(arr) {
                    return (s.total_evaluated_tasks > 0).then_some(s);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nps_thresholds_repr_c_layout_is_16_bytes() {
        assert_eq!(std::mem::size_of::<NpsSupervisionThresholds>(), 16);
        assert_eq!(std::mem::size_of::<SharedEvolutionScoreboardC>(), 64);
        let t = NpsSupervisionThresholds::default();
        assert_eq!(t.min_nps_quality_bp, 8_000);
        assert_eq!(t.max_repetition_bp, 1_500);
        assert_eq!(t.max_replays_before_dream, 1);
        assert_eq!(t.require_mechanical_verify, 1);
    }

    #[test]
    fn test_two_pass_nps_gate_accept_replay_and_dreaming_transitions() {
        let th = NpsSupervisionThresholds::default();

        // Pass 1 succeeds both NPS + mechanical verifier -> Accept at 2-bit
        let d1 = evaluate_two_pass_nps_gate(9_100, 200, 0, 1, "pod_coding_core", &th);
        assert_eq!(d1.action, NpsSupervisionAction::Accept);
        assert_eq!(d1.next_precision_bits, 2);

        // Pass 1 fails mechanical verifier (exit=101) -> ReplayAt8Bit
        let d2 = evaluate_two_pass_nps_gate(9_200, 100, 101, 1, "pod_coding_core", &th);
        assert_eq!(d2.action, NpsSupervisionAction::ReplayAt8Bit);
        assert_eq!(d2.next_precision_bits, 8);

        // Pass 1 fails NPS quality (65% < 80%) -> ReplayAt8Bit
        let d3 = evaluate_two_pass_nps_gate(6_500, 400, 0, 1, "pod_coding_core", &th);
        assert_eq!(d3.action, NpsSupervisionAction::ReplayAt8Bit);
        assert_eq!(d3.next_precision_bits, 8);

        // Pass 2 (after 8-bit replay) succeeds -> Accept
        let d4 = evaluate_two_pass_nps_gate(8_900, 300, 0, 2, "pod_coding_core", &th);
        assert_eq!(d4.action, NpsSupervisionAction::Accept);
        assert_eq!(d4.next_precision_bits, 8);

        // Pass 2 (after 8-bit replay) still fails -> DreamingRequired
        let d5 = evaluate_two_pass_nps_gate(7_400, 1_900, 1, 2, "pod_coding_core", &th);
        assert_eq!(d5.action, NpsSupervisionAction::DreamingRequired);
        assert!(d5.reason.contains("TRIGGER_DREAMING_SELF_REORG"));
    }

    #[test]
    fn test_extract_routed_pod_preserves_dotted_pod_names() {
        let log = "[Vivy-1 TaskPod Router] pod=pod.domain.general_longtail (Warm) -> shard_expert_id=46";
        assert_eq!(
            extract_routed_pod(log).as_deref(),
            Some("pod.domain.general_longtail")
        );
    }

    #[test]
    fn test_extract_generated_text_and_tokens_json_and_plain_fallback() {
        let json_with_banner = concat!(
            "[Vivy-1 NVMe Q2 Pool] Registered 96 packed_q2 shards\n",
            "{\n",
            "  \"generated_text\": \"- Vivy_OPC native mode is online.\\n- Zero cloud dependency.\",\n",
            "  \"tokens_generated\": 37,\n",
            "  \"deep_moe_precision_bits\": 2\n",
            "}\n"
        );
        let (text, toks) = extract_generated_text_and_tokens(json_with_banner);
        assert_eq!(
            text,
            "- Vivy_OPC native mode is online.\n- Zero cloud dependency."
        );
        assert_eq!(toks, 37);

        let (plain, plain_toks) = extract_generated_text_and_tokens("Plain text reply from stdout");
        assert_eq!(plain, "Plain text reply from stdout");
        assert!(plain_toks >= 1);
    }

    #[test]
    fn test_estimate_repetition_bp_and_quality_scoring() {
        let clean = "Vivy-1 native gateway routes prompts directly to local packed_q2 pods.";
        let clean_rep = estimate_repetition_bp(clean);
        assert_eq!(clean_rep, 0);
        assert_eq!(estimate_nps_outcome_quality_bp(clean, 0, clean_rep), 9_000);

        let looping = "foo bar baz foo bar baz foo bar baz foo bar baz";
        let loop_rep = estimate_repetition_bp(looping);
        assert!(loop_rep > 5_000, "expected high repetition_bp, got {}", loop_rep);
        assert!(estimate_nps_outcome_quality_bp(looping, 0, loop_rep) < 5_000);

        assert_eq!(estimate_repetition_bp("   "), 10_000);
        assert_eq!(estimate_nps_outcome_quality_bp("", 0, 10_000), 0);
        assert_eq!(estimate_nps_outcome_quality_bp(clean, 1, 0), 0);
    }

    #[test]
    #[ignore = "requires Vivy brain (backbone safetensors in the NVMe hot cache)"]
    fn test_vivy1_readiness_probe_on_local_host() {
        let cfg = Vivy1BrainConfig::default();
        let status = probe_vivy1_brain_readiness(&cfg);
        assert!(
            status.ready,
            "Vivy-1 coupling must be physically ready on this host, blockers: {:?}",
            status.blocking_reasons
        );
        assert!(status.vivy_exe_exists);
        assert!(status.backbone_safetensors_exists);
        assert!(status.tokenizer_exists);
        assert!(status.q2_manifest_exists);
        assert!(status.bundle_profile_exists);
        assert_eq!(status.registered_q2_shards, 96);
    }

    #[test]
    #[ignore = "requires Vivy brain (backbone safetensors in the NVMe hot cache)"]
    fn test_write_dreaming_outcome_and_real_self_reorg_cli_invocation() {
        let cfg = Vivy1BrainConfig::default();
        assert!(probe_vivy1_brain_readiness(&cfg).ready);

        let tmp_dir = std::env::temp_dir().join("vivy_opc_dreaming_self_reorg_test");
        let _ = fs::remove_dir_all(&tmp_dir);
        let rec = DreamingOutcomeRecord {
            ticket_id: "TKT_DREAM_SELF_REORG_01".to_string(),
            task_label: "vivy_opc.coder.pass2_failed".to_string(),
            routed_pod: "pod.domain.general_longtail".to_string(),
            candidate_score: 0.62,
            baseline_score: Some(0.80),
            baseline_source: Some("test_fixture".to_string()),
            vm11_ratio: 0.15,
            out_of_pod_ratio: 0.25,
            nps_quality_bp: 6_200,
            repetition_bp: 2_100,
            mechanical_exit_code: 1,
            reason: "PASS_2_FAILED_TRIGGER_DREAMING_SELF_REORG".to_string(),
            prompt_preview: "Fix Rust borrow checker error".to_string(),
            failed_reply_preview: "repeated output".to_string(),
        };
        let path = write_dreaming_outcome_record(&tmp_dir, &rec)
            .expect("must write dreaming outcome JSON");
        assert!(path.is_file());

        let out = trigger_vivy1_dreaming_self_reorg(&cfg, &path)
            .expect("vivy.exe self-reorg must execute cleanly with real CLI flags");
        assert!(!out.trim().is_empty());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn self_reorg_without_a_measured_baseline_does_not_spawn() {
        let tmp = std::env::temp_dir().join(format!("vivy_opc_baseline_none_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        // Any existing file passes the "binary exists" check; it must never be executed here.
        let fake_exe = tmp.join("not_run.exe");
        fs::write(&fake_exe, b"x").unwrap();
        let cfg = Vivy1BrainConfig { vivy_exe_path: fake_exe, ..Vivy1BrainConfig::default() };
        for body in [
            r#"{"task_label":"t","candidate_score":0.5}"#,
            r#"{"task_label":"t","candidate_score":0.5,"baseline_score":0.8}"#,
            r#"{"task_label":"t","candidate_score":0.5,"baseline_score":0.8,"baseline_source":""}"#,
        ] {
            let p = tmp.join("rec.json");
            fs::write(&p, body).unwrap();
            let err = trigger_vivy1_dreaming_self_reorg(&cfg, &p).unwrap_err();
            assert!(err.starts_with("BASELINE_UNMEASURED"), "got {err}");
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
