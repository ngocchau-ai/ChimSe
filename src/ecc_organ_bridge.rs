//! Nối cơ quan ECC (`organs/ecc_organ`, crate `vivy-ecc-organ`) vào lõi Vivy-OPC.
//!
//! * Nạp `memory/endogenous_db/ecc/ecc_vskills.opc72` → `EndogenousSuperMemory::vskills`
//!   và `ecc_hooks.opc64` → `direct_tools`. Giải mã từng trường little-endian (không `unsafe`).
//!   Dải id ECC (`0x4000..`) được thay mới mỗi lần nạp, nên nạp lại không tạo bản trùng.
//! * Cổng `PreToolUse` chạy hook Rust của ECC trong tiến trình (không Node, không MCP).
//! * Định tuyến kỹ năng ECC theo `TaskPodId`, trả về đường dẫn `.md` gốc đã kiểm băm.
//!
//! Thiếu file organ thì mọi hàm trả về báo cáo rỗng: lõi chạy y như trước khi nối.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vivy_ecc_organ::hooks::{HookId, HookOutcome};
use vivy_ecc_organ::opc_bridge::{ECC_TOOL_ID_BASE, ECC_VSKILL_ID_BASE, OPC_TOOL_BYTES, OPC_VSKILL_BYTES};
use vivy_ecc_organ::router::{RouteOptions, Router};
use vivy_ecc_organ::vecc::VeccImage;

use crate::deferred_tools::TaskPodId;
use crate::{CompiledVSkillSlot, DirectToolSlot, EndogenousSuperMemory};

/// Thư mục ảnh máy của organ, tương đối với gốc workspace.
pub const ECC_ORGAN_DB_DIR: &str = "memory/endogenous_db/ecc";
/// Gốc file `.md` của ECC (giữ nguyên, chỉ đọc).
pub const ECC_VENDOR_DIR: &str = "vendor_raw/ecc";

/// Báo cáo một lần nạp organ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EccMergeReport {
    pub vskills_loaded: usize,
    pub tools_loaded: usize,
    pub replaced_previous: usize,
    pub organ_present: bool,
}

fn le_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn le_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn le_u64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

/// Giải mã 72 byte (bố cục `#[repr(C)]` của `CompiledVSkillSlot`) thành slot lõi.
#[must_use]
pub fn decode_vskill(b: &[u8]) -> CompiledVSkillSlot {
    let mut skill_tag = [0u8; 24];
    skill_tag.copy_from_slice(&b[4..28]);
    let mut dag_ops = [0u16; 6];
    for (i, op) in dag_ops.iter_mut().enumerate() {
        *op = le_u16(b, 40 + i * 2);
    }
    CompiledVSkillSlot {
        vskill_id: le_u16(b, 0),
        domain_division: b[2],
        hop_count: b[3],
        skill_tag,
        trigger_hash: le_u64(b, 32),
        dag_ops,
        invariant_bits: le_u64(b, 56),
        bound_tool_id: le_u16(b, 64),
        // The organ file leaves this 0; it is not a measured gain, so it loads as unmeasured.
        delta_fpy_bp: crate::UNMEASURED_DELTA,
        fused_count: le_u16(b, 68),
        reserved: [b[70], b[71]],
    }
}

/// Giải mã 64 byte (bố cục `#[repr(C)]` của `DirectToolSlot`) thành slot lõi.
#[must_use]
pub fn decode_tool(b: &[u8]) -> DirectToolSlot {
    let mut tool_code = [0u8; 28];
    tool_code.copy_from_slice(&b[4..32]);
    let mut reserved = [0u8; 20];
    reserved.copy_from_slice(&b[44..64]);
    let mut slot = DirectToolSlot {
        tool_id: le_u16(b, 0),
        organ_kind: b[2],
        hop_count: b[3],
        tool_code,
        risk_tier: b[32],
        needs_worktree: b[33],
        p95_latency_us: le_u32(b, 36),
        success_rate_bp: le_u16(b, 40),
        utility_score_bp: le_u16(b, 42),
        reserved,
    };
    // Organ files carry assigned numbers (RE writes 0, ECC a fixed 10000), not our measurements.
    slot.mark_metrics_unmeasured();
    slot
}

fn read_records(path: &Path, size: usize) -> io::Result<Vec<Vec<u8>>> {
    let bytes = fs::read(path)?;
    if bytes.len() % size != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "organ slot file length is not a multiple of slot size",
        ));
    }
    Ok(bytes.chunks_exact(size).map(<[u8]>::to_vec).collect())
}

/// Nạp organ ECC vào DB#1 trong bộ nhớ. Không có file organ → báo cáo rỗng, DB#1 giữ nguyên.
pub fn merge_ecc_organ(mem: &mut EndogenousSuperMemory, workspace_root: &Path) -> io::Result<EccMergeReport> {
    let dir = workspace_root.join(ECC_ORGAN_DB_DIR);
    let vskill_path = dir.join("ecc_vskills.opc72");
    let tool_path = dir.join("ecc_hooks.opc64");
    if !vskill_path.is_file() || !tool_path.is_file() {
        return Ok(EccMergeReport::default());
    }
    let vskills = read_records(&vskill_path, OPC_VSKILL_BYTES)?;
    let tools = read_records(&tool_path, OPC_TOOL_BYTES)?;
    let before = mem.vskills.len() + mem.direct_tools.len();
    mem.vskills.retain(|v| v.vskill_id < ECC_VSKILL_ID_BASE);
    mem.direct_tools.retain(|t| t.tool_id < ECC_TOOL_ID_BASE);
    let replaced = before - (mem.vskills.len() + mem.direct_tools.len());
    mem.vskills.extend(vskills.iter().map(|b| decode_vskill(b)));
    mem.direct_tools.extend(tools.iter().map(|b| decode_tool(b)));
    Ok(EccMergeReport {
        vskills_loaded: vskills.len(),
        tools_loaded: tools.len(),
        replaced_previous: replaced,
        organ_present: true,
    })
}

/// Cổng `PreToolUse` của ECC: chạy mọi hook có matcher khớp tên công cụ, theo thứ tự.
/// Hook đầu tiên chặn (exit 2) sẽ dừng chuỗi.
#[must_use]
pub fn ecc_pre_tool_gate(tool_name: &str, payload_json: &str) -> Vec<(HookId, HookOutcome)> {
    let mut out = Vec::new();
    for h in HookId::ALL {
        let (event, matcher) = h.matcher();
        if event != "PreToolUse" || !matcher.split('|').any(|m| m == tool_name) {
            continue;
        }
        let res = h.run(payload_json, false);
        let blocked = res.is_blocked();
        out.push((h, res));
        if blocked {
            break;
        }
    }
    out
}

/// Organ ECC đã nạp sẵn để định tuyến kỹ năng.
#[derive(Debug)]
pub struct EccSkillIndex {
    pub image: VeccImage,
    pub md_root: PathBuf,
}

impl EccSkillIndex {
    /// Mở ảnh `.vecc` của workspace. `Ok(None)` khi organ chưa được biên dịch.
    pub fn open(workspace_root: &Path) -> io::Result<Option<Self>> {
        let path = workspace_root.join(ECC_ORGAN_DB_DIR).join("ecc_organ.vecc");
        if !path.is_file() {
            return Ok(None);
        }
        Ok(Some(Self {
            image: VeccImage::read(&path)?,
            md_root: workspace_root.join(ECC_VENDOR_DIR),
        }))
    }

    /// Top-k kỹ năng cho truy vấn trong một `TaskPodId` (MCP bị cắt, trần rủi ro do người gọi đặt).
    #[must_use]
    pub fn route(&self, query: &str, pod: Option<TaskPodId>, max_risk: u8, top_k: usize) -> Vec<(u16, u32, String)> {
        let pod = pod.and_then(|p| vivy_ecc_organ::classify::TaskPod::from_u8(p as u8));
        let opts = RouteOptions { top_k, allow_mcp: false, pod, max_risk };
        let router = Router::new(&self.image);
        router
            .route(query, &opts)
            .into_iter()
            .filter_map(|h| {
                self.image
                    .slot(h.slot_id)
                    .map(|s| (h.slot_id, h.score, self.image.md_path(s).to_string()))
            })
            .collect()
    }

    /// Nội dung `.md` gốc của slot, chỉ trả về khi băm còn khớp (fail-closed).
    pub fn load_md(&self, slot_id: u16) -> io::Result<String> {
        Router::new(&self.image).load_md(&self.md_root, slot_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn merge_is_idempotent_and_keeps_core_slots() {
        let root = workspace();
        if !root.join(ECC_ORGAN_DB_DIR).join("ecc_vskills.opc72").is_file() {
            return; // organ chưa biên dịch trên máy này: không có gì để kiểm
        }
        let mut mem = EndogenousSuperMemory::new();
        let core_v = mem.vskills.len();
        let core_t = mem.direct_tools.len();
        let first = merge_ecc_organ(&mut mem, &root).expect("merge");
        assert!(first.organ_present && first.vskills_loaded > 500 && first.tools_loaded == 3);
        let second = merge_ecc_organ(&mut mem, &root).expect("merge again");
        assert_eq!(second.replaced_previous, first.vskills_loaded + first.tools_loaded);
        assert_eq!(mem.vskills.len(), core_v + first.vskills_loaded);
        assert_eq!(mem.direct_tools.len(), core_t + first.tools_loaded);
    }

    /// Bố cục: ghi DB#1 bằng chính bộ ghi `#[repr(C)]` của lõi, rồi so phần vskill/tool với file organ.
    #[test]
    fn organ_bytes_equal_core_repr_c_layout() {
        let root = workspace();
        let dir = root.join(ECC_ORGAN_DB_DIR);
        let (Ok(v_raw), Ok(t_raw)) = (fs::read(dir.join("ecc_vskills.opc72")), fs::read(dir.join("ecc_hooks.opc64"))) else {
            return;
        };
        let mut mem = EndogenousSuperMemory::new();
        mem.profiles.clear();
        mem.vskills.clear();
        mem.direct_tools.clear();
        mem.deadends.clear();
        merge_ecc_organ(&mut mem, &root).expect("merge");
        let tmp = std::env::temp_dir().join(format!("ecc_bridge_db1_{}.bin", std::process::id()));
        mem.write_binary_db1(&tmp).expect("write db1");
        let db1 = fs::read(&tmp).expect("read db1");
        let back = EndogenousSuperMemory::read_binary_db1(&tmp).expect("reload db1");
        let _ = fs::remove_file(&tmp);
        assert_eq!(std::mem::size_of::<CompiledVSkillSlot>(), OPC_VSKILL_BYTES);
        assert_eq!(std::mem::size_of::<DirectToolSlot>(), OPC_TOOL_BYTES);
        let vs_start = 40;
        let vs_end = vs_start + v_raw.len();
        // Bytes 66..68 (delta_fpy_bp) are 0 in the organ file and load as "unmeasured", so skip them.
        for (i, (got, want)) in db1[vs_start..vs_end].iter().zip(v_raw.iter()).enumerate() {
            if !(66..68).contains(&(i % OPC_VSKILL_BYTES)) {
                assert_eq!(got, want, "vskill byte {i} differs from core repr(C) layout");
            }
        }
        // Byte 34..36 của mỗi DirectToolSlot là đệm repr(C): bộ ghi `unsafe` của lõi chép nguyên
        // vùng nhớ nên đệm có thể là rác chưa khởi tạo. Byte 36..44 (độ trễ, thành công, tiện ích)
        // là số gán trong file organ, bị xóa về "chưa đo" khi nạp. Chỉ so các byte còn lại.
        let core_tools = &db1[vs_end..vs_end + t_raw.len()];
        for (i, (got, want)) in core_tools.iter().zip(t_raw.iter()).enumerate() {
            if !(34..36).contains(&(i % OPC_TOOL_BYTES)) && !(36..44).contains(&(i % OPC_TOOL_BYTES)) {
                assert_eq!(got, want, "tool byte {i} differs from core repr(C) layout");
            }
        }
        assert_eq!(back.vskills.len(), v_raw.len() / OPC_VSKILL_BYTES);
        assert_eq!(back.direct_tools.len(), t_raw.len() / OPC_TOOL_BYTES);
    }

    #[test]
    fn pre_tool_gate_routes_by_matcher() {
        let warn = ecc_pre_tool_gate("Write", r#"{"tool_input":{"file_path":"src/TODO.md"}}"#);
        assert!(warn
            .iter()
            .any(|(h, o)| *h == HookId::DocFileWarning && o.stdout.contains("Ad-hoc")));
        let push = ecc_pre_tool_gate("Bash", r#"{"tool_input":{"command":"git push"}}"#);
        assert_eq!(push.len(), 1);
        assert!(ecc_pre_tool_gate("Read", "{}").is_empty());
    }

    #[test]
    fn routes_into_core_task_pods() {
        let Ok(Some(idx)) = EccSkillIndex::open(&workspace()) else {
            return;
        };
        let hits = idx.route("security review owasp injection", Some(TaskPodId::NpsSafety), 3, 3);
        assert!(!hits.is_empty());
        assert!(hits[0].2.ends_with(".md"));
    }
}
