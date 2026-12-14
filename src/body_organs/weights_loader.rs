//! Native Rust `.safetensors` Canonical Model Vault Introspector (`models\canonical`).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ModelOrganStatus {
    pub role: &'static str,
    pub filename: String,
    pub exists: bool,
    pub file_size_bytes: u64,
    pub tensor_count: usize,
    pub sample_energy_l2: f32,
    pub signature_valid: bool,
}

#[derive(Debug, Clone)]
pub struct NeuralOrganInventory {
    pub models_dir: String,
    pub organs: Vec<ModelOrganStatus>,
    pub total_verified_organs: usize,
    pub total_weight_bytes: u64,
    pub stage2_cyber_prior_16: [f32; 16],
}

/// Resolves the canonical model vault directory (`VIVY_MODEL_VAULT` override or `models\canonical`).
#[must_use]
pub fn resolve_workspace_root() -> PathBuf {
    if let Ok(env_vault) = std::env::var("VIVY_MODEL_VAULT") {
        let p = PathBuf::from(env_vault);
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from(r"models/canonical")
}

/// Parses a `.safetensors` file header (`u64` LE header length + JSON metadata)
/// and samples raw tensor payload bytes to compute L2 energy and a 16-D prior projection.
pub fn inspect_safetensors_file(path: &Path) -> (bool, u64, usize, f32, [f32; 16]) {
    let mut prior_16 = [0.0_f32; 16];
    let Ok(meta) = fs::metadata(path) else {
        return (false, 0, 0, 0.0, prior_16);
    };
    let file_size = meta.len();
    if file_size < 16 {
        return (false, file_size, 0, 0.0, prior_16);
    }

    let Ok(mut f) = File::open(path) else {
        return (false, file_size, 0, 0.0, prior_16);
    };

    let mut len_buf = [0u8; 8];
    if f.read_exact(&mut len_buf).is_err() {
        return (false, file_size, 0, 0.0, prior_16);
    }
    let header_len = u64::from_le_bytes(len_buf) as usize;
    if header_len == 0 || header_len > 16 * 1024 * 1024 || (header_len as u64 + 8) > file_size {
        return (false, file_size, 0, 0.0, prior_16);
    }

    let mut header_bytes = vec![0u8; header_len];
    if f.read_exact(&mut header_bytes).is_err() {
        return (false, file_size, 0, 0.0, prior_16);
    }
    let header_str = String::from_utf8_lossy(&header_bytes);
    let tensor_count = header_str.matches("\"dtype\"").count();

    let mut payload_sample = [0u8; 4096];
    let n_read = f.read(&mut payload_sample).unwrap_or(0);
    let float_count = n_read / 4;
    let mut sq_sum = 0.0_f32;
    let mut valid_f32 = 0usize;
    for i in 0..float_count {
        let off = i * 4;
        let val = f32::from_le_bytes([
            payload_sample[off],
            payload_sample[off + 1],
            payload_sample[off + 2],
            payload_sample[off + 3],
        ]);
        if val.is_finite() && val.abs() < 1e4 {
            sq_sum += val * val;
            prior_16[i % 16] += val.clamp(-1.0, 1.0) * 0.01;
            valid_f32 += 1;
        }
    }

    let l2_energy = if valid_f32 > 0 {
        (sq_sum / valid_f32 as f32).sqrt()
    } else {
        0.0
    };
    let sig_ok = tensor_count > 0 && (valid_f32 > 0 || file_size > 1024);
    (sig_ok, file_size, tensor_count, l2_energy, prior_16)
}

#[must_use]
pub fn load_neural_organ_inventory(models_dir: &Path) -> NeuralOrganInventory {
    let nvme_root = std::env::var("VIVY_NVME_CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"models/vivy1_nvme_hot_cache"));

    let specs: [(&'static str, PathBuf); 4] = [
        (
            "NPS-Core Sovereign Authority & VM-11 Substrate",
            models_dir.join("vivy_nps_core_500m_phase2.safetensors"),
        ),
        (
            "Vivy-1-180B Backbone Shard 0 (mHC + Gated-DeltaNet)",
            nvme_root
                .join("backbone")
                .join("shard_00000_backbone.safetensors"),
        ),
        (
            "Vivy-1-180B Embedding & Output Projection Shard",
            nvme_root
                .join("backbone")
                .join("shard_00129_backbone.safetensors"),
        ),
        (
            "Vivy-1-180B Specialist Expert Packed-Q2 Shard",
            nvme_root
                .join("experts")
                .join("shard_00001_base_q2.safetensors"),
        ),
    ];

    let mut organs = Vec::with_capacity(specs.len());
    let mut verified_cnt = 0usize;
    let mut total_bytes = 0u64;
    let mut combined_prior = [0.0_f32; 16];

    for (role, full_path) in specs {
        let (ok, sz, t_cnt, l2, p16) = inspect_safetensors_file(&full_path);
        if ok {
            verified_cnt += 1;
            total_bytes += sz;
            for (dst, src) in combined_prior.iter_mut().zip(p16.iter()) {
                *dst = (*dst + src * 0.5).clamp(-0.40, 0.40);
            }
        }
        let filename = full_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("vivy1.safetensors")
            .to_string();
        organs.push(ModelOrganStatus {
            role,
            filename,
            exists: full_path.exists(),
            file_size_bytes: sz,
            tensor_count: t_cnt,
            sample_energy_l2: l2,
            signature_valid: ok,
        });
    }

    NeuralOrganInventory {
        models_dir: models_dir.display().to_string(),
        organs,
        total_verified_organs: verified_cnt,
        total_weight_bytes: total_bytes,
        stage2_cyber_prior_16: combined_prior,
    }
}
