//! Định tuyến truy vấn → slot ECC, hoàn toàn trên dữ liệu máy (băm trigger), không gọi model,
//! không MCP. File `.md` chỉ được đọc sau khi đã chọn slot (nạp lười, tiết kiệm ngữ cảnh).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::catalog::tokenize;
use crate::classify::TaskPod;
use crate::fnv1a_64;
use crate::vecc::{EccSlot, VeccImage};

/// Tùy chọn định tuyến.
#[derive(Debug, Clone, Copy)]
pub struct RouteOptions {
    /// Số kết quả tối đa.
    pub top_k: usize,
    /// Cho phép trả về mục phụ thuộc MCP (mặc định: tắt — MCP đã bị cắt).
    pub allow_mcp: bool,
    /// Chỉ lấy trong một TaskPod (do Vivy Core / NPS Core quyết định trước).
    pub pod: Option<TaskPod>,
    /// Trần rủi ro R0..R3 được phép trả về.
    pub max_risk: u8,
}

impl Default for RouteOptions {
    fn default() -> Self {
        Self {
            top_k: 5,
            allow_mcp: false,
            pod: None,
            max_risk: 3,
        }
    }
}

/// Một kết quả định tuyến.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub slot_id: u16,
    pub score: u32,
}

/// Bộ định tuyến dựng sẵn chỉ mục băm từ ảnh `.vecc`.
#[derive(Debug)]
pub struct Router<'a> {
    image: &'a VeccImage,
    index: HashMap<u64, Vec<(u16, u16)>>,
}

impl<'a> Router<'a> {
    #[must_use]
    pub fn new(image: &'a VeccImage) -> Self {
        let mut index: HashMap<u64, Vec<(u16, u16)>> = HashMap::new();
        for t in &image.triggers {
            index
                .entry(t.token_fnv)
                .or_default()
                .push((t.slot_id, t.weight));
        }
        Self { image, index }
    }

    /// Chấm điểm và trả về top-k slot. Hòa điểm → slot_id nhỏ hơn đứng trước (tất định).
    #[must_use]
    pub fn route(&self, query: &str, opts: &RouteOptions) -> Vec<Hit> {
        let mut scores: HashMap<u16, u32> = HashMap::new();
        let mut seen = Vec::new();
        for tok in tokenize(query) {
            let h = fnv1a_64(tok.as_bytes());
            if seen.contains(&h) {
                continue;
            }
            seen.push(h);
            if let Some(list) = self.index.get(&h) {
                for &(slot, w) in list {
                    *scores.entry(slot).or_insert(0) += u32::from(w);
                }
            }
        }
        let mut hits: Vec<Hit> = scores
            .into_iter()
            .filter(|(id, _)| self.image.slot(*id).is_some_and(|s| self.admit(s, opts)))
            .map(|(slot_id, score)| Hit { slot_id, score })
            .collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.slot_id.cmp(&b.slot_id)));
        hits.truncate(opts.top_k);
        hits
    }

    fn admit(&self, s: &EccSlot, opts: &RouteOptions) -> bool {
        (opts.allow_mcp || !s.is_mcp_pruned())
            && s.risk_tier <= opts.max_risk
            && opts.pod.is_none_or(|p| s.task_pod == p as u8)
    }

    /// Đọc file `.md` gốc của slot, kiểm băm trước khi trả về (fail-closed nếu `.md` bị sửa).
    pub fn load_md(&self, ecc_root: &Path, slot_id: u16) -> io::Result<String> {
        let slot = self
            .image
            .slot(slot_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown slot"))?;
        let bytes = fs::read(ecc_root.join(self.image.md_path(slot)))?;
        if fnv1a_64(&bytes) != slot.md_content_fnv {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "md_content_drift: recompile .vecc",
            ));
        }
        String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Entry, EntryKind};
    use crate::classify::{flags, Classification, Division};

    fn e(name: &str, pod: TaskPod, f: u16, trig: &[(&str, u16)]) -> Entry {
        Entry {
            kind: EntryKind::Skill,
            name: name.into(),
            md_rel_path: format!("skills/{name}/SKILL.md"),
            md_fnv: 1,
            md_bytes: 1,
            class: Classification {
                pod,
                division: Division::CoreEngineeringAndSystems,
                risk_tier: 1,
                flags: f,
            },
            triggers: trig.iter().map(|(t, w)| ((*t).to_string(), *w)).collect(),
        }
    }

    fn img() -> VeccImage {
        VeccImage::compile(&[
            e(
                "rust-testing",
                TaskPod::SoftwareBackend,
                0,
                &[("rust", 3), ("testing", 3)],
            ),
            e(
                "security-scan",
                TaskPod::NpsSafety,
                0,
                &[("security", 3), ("rust", 1)],
            ),
            e(
                "github-ops",
                TaskPod::OpsFileSystem,
                flags::MCP_PRUNED,
                &[("github", 3), ("rust", 1)],
            ),
        ])
        .expect("compile")
    }

    #[test]
    fn ranks_by_weight_and_prunes_mcp() {
        let i = img();
        let r = Router::new(&i);
        let hits = r.route("rust testing on github", &RouteOptions::default());
        assert_eq!(hits.first().map(|h| h.slot_id), Some(1));
        assert!(
            hits.iter().all(|h| h.slot_id != 3),
            "MCP-pruned slot leaked"
        );
        let with_mcp = r.route(
            "github",
            &RouteOptions {
                allow_mcp: true,
                ..RouteOptions::default()
            },
        );
        assert_eq!(with_mcp.first().map(|h| h.slot_id), Some(3));
    }

    #[test]
    fn pod_filter_applies() {
        let i = img();
        let r = Router::new(&i);
        let hits = r.route(
            "rust",
            &RouteOptions {
                pod: Some(TaskPod::NpsSafety),
                ..RouteOptions::default()
            },
        );
        assert_eq!(
            hits,
            vec![Hit {
                slot_id: 2,
                score: 1
            }]
        );
    }
}
