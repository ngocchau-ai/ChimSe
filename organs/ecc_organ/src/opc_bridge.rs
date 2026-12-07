//! Cầu nối sang DB#1 (`VOPCDB01`) của Vivy-OPC.
//!
//! Xuất byte đúng bố cục `#[repr(C)]` của `vivy_opc_core::CompiledVSkillSlot` (72 B) và
//! `DirectToolSlot` (64 B), ghi tường minh từng trường little-endian kèm byte đệm 0, để
//! `EndogenousSuperMemory` nạp trực tiếp mà organ không phải phụ thuộc vào crate lõi.
//!
//! Bố cục `CompiledVSkillSlot` (x86_64, repr(C)):
//! `0 u16 vskill_id · 2 u8 domain_division · 3 u8 hop_count · 4 [u8;24] skill_tag · 28 pad4 ·
//!  32 u64 trigger_hash · 40 [u16;6] dag_ops · 52 pad4 · 56 u64 invariant_bits ·
//!  64 u16 bound_tool_id · 66 i16 delta_fpy_bp · 68 u16 fused_count · 70 [u8;2] reserved`
//!
//! Bố cục `DirectToolSlot`:
//! `0 u16 tool_id · 2 u8 organ_kind · 3 u8 hop_count · 4 [u8;28] tool_code · 32 u8 risk_tier ·
//!  33 u8 needs_worktree · 34 pad2 · 36 u32 p95_latency_us · 40 u16 success_rate_bp ·
//!  42 u16 utility_score_bp · 44 [u8;20] reserved`

use crate::classify::flags;
use crate::hooks::HookId;
use crate::pack_tag;
use crate::vecc::{EccSlot, VeccImage};

pub const OPC_VSKILL_BYTES: usize = 72;
pub const OPC_TOOL_BYTES: usize = 64;

/// Dải id dành riêng cho ECC trong DB#1, tránh va chạm với vskill nội sinh (bắt đầu từ 1).
pub const ECC_VSKILL_ID_BASE: u16 = 0x4000;
/// Dải `tool_id` dành riêng cho hook ECC.
pub const ECC_TOOL_ID_BASE: u16 = 0x4000;

/// Bit `inv_flags` của Vivy-OPC (đồng bộ với `vivy_opc_core::inv_flags`).
pub mod opc_inv {
    pub const STRICT_PASSIVE_DATA: u64 = 1 << 1;
    pub const ZERO_UNSAFE_SHELL: u64 = 1 << 3;
    pub const ZERO_JSON_MD_INTERNAL: u64 = 1 << 9;
    pub const WORKTREE_ISOLATED_WRITE: u64 = 1 << 10;
    pub const MAKER_CHECKER_SEPARATED: u64 = 1 << 11;
    pub const DIRECT_ORGAN_DELEGATION: u64 = 1 << 12;
}

/// Bất biến DB#1 suy ra từ cờ của slot ECC.
#[must_use]
pub fn invariant_bits(s: &EccSlot) -> u64 {
    let mut inv = opc_inv::ZERO_JSON_MD_INTERNAL | opc_inv::DIRECT_ORGAN_DELEGATION;
    if s.flags & flags::WRITES_FILES != 0 {
        inv |= opc_inv::WORKTREE_ISOLATED_WRITE;
    }
    if s.flags & flags::RUNS_SHELL != 0 {
        inv |= opc_inv::ZERO_UNSAFE_SHELL | opc_inv::WORKTREE_ISOLATED_WRITE;
    }
    if s.flags & flags::MCP_PRUNED != 0 {
        // Mục phụ thuộc MCP: nội dung chỉ được coi là dữ liệu thụ động cho tới khi được duyệt.
        inv |= opc_inv::STRICT_PASSIVE_DATA;
    }
    if s.risk_tier >= 2 {
        inv |= opc_inv::MAKER_CHECKER_SEPARATED;
    }
    inv
}

/// Một slot ECC → 72 byte `CompiledVSkillSlot`.
#[must_use]
pub fn to_opc_vskill(s: &EccSlot) -> [u8; OPC_VSKILL_BYTES] {
    let mut b = [0u8; OPC_VSKILL_BYTES];
    b[0..2].copy_from_slice(&ECC_VSKILL_ID_BASE.saturating_add(s.slot_id).to_le_bytes());
    b[2] = s.division;
    b[3] = 1; // hop_count: gọi trực tiếp, không middleware
    let tag: [u8; 24] = pack_tag(&format!("ecc:{}", s.code()));
    b[4..28].copy_from_slice(&tag);
    b[32..40].copy_from_slice(&s.name_fnv.to_le_bytes());
    // dag_ops[0] = task_pod, dag_ops[1] = kind, dag_ops[2] = risk_tier, dag_ops[3] = slot_id trong .vecc
    let dag: [u16; 6] = [
        u16::from(s.task_pod),
        u16::from(s.kind),
        u16::from(s.risk_tier),
        s.slot_id,
        0,
        0,
    ];
    for (i, op) in dag.iter().enumerate() {
        b[40 + i * 2..42 + i * 2].copy_from_slice(&op.to_le_bytes());
    }
    b[56..64].copy_from_slice(&invariant_bits(s).to_le_bytes());
    b[68..70].copy_from_slice(&1u16.to_le_bytes()); // fused_count
    b
}

/// Một hook Rust → 64 byte `DirectToolSlot` (organ_kind 0 = Rust builtin, R0, không worktree).
#[must_use]
pub fn hook_to_opc_tool(h: HookId, p95_latency_us: u32) -> [u8; OPC_TOOL_BYTES] {
    let mut b = [0u8; OPC_TOOL_BYTES];
    b[0..2].copy_from_slice(&ECC_TOOL_ID_BASE.saturating_add(h as u16).to_le_bytes());
    b[2] = 0;
    b[3] = 1;
    let code: [u8; 28] = pack_tag(h.code());
    b[4..32].copy_from_slice(&code);
    b[32] = 0;
    b[33] = 0;
    b[36..40].copy_from_slice(&p95_latency_us.to_le_bytes());
    b[40..42].copy_from_slice(&10_000u16.to_le_bytes());
    b[42..44].copy_from_slice(&0u16.to_le_bytes()); // utility do NPS Core chấm sau, không gán sẵn
    b
}

/// Toàn bộ vskill ECC dạng mảng byte nối liền (đọc lại bằng cách cắt 72 byte một).
#[must_use]
pub fn export_vskills(img: &VeccImage, include_mcp: bool) -> Vec<u8> {
    img.slots
        .iter()
        .filter(|s| include_mcp || !s.is_mcp_pruned())
        .flat_map(to_opc_vskill)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unpack_tag;

    fn slot() -> EccSlot {
        EccSlot {
            slot_id: 7,
            kind: 2,
            task_pod: 1,
            division: 4,
            risk_tier: 2,
            flags: flags::RUNS_SHELL,
            name_fnv: 0x1122_3344_5566_7788,
            md_path_fnv: 0,
            md_content_fnv: 0,
            md_bytes: 0,
            path_off: 0,
            path_len: 0,
            trigger_count: 0,
            trigger_first: 0,
            code_tag: pack_tag("security-review"),
        }
    }

    #[test]
    fn vskill_layout_matches_repr_c_offsets() {
        let b = to_opc_vskill(&slot());
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 0x4007);
        assert_eq!(b[2], 4);
        assert_eq!(b[3], 1);
        assert_eq!(unpack_tag(&b[4..28]), "ecc:security-review");
        assert_eq!(&b[28..32], &[0, 0, 0, 0], "padding must be zero");
        assert_eq!(
            u64::from_le_bytes(b[32..40].try_into().expect("8")),
            0x1122_3344_5566_7788
        );
        assert_eq!(
            u16::from_le_bytes([b[40], b[41]]),
            1,
            "dag_ops[0] = task_pod"
        );
        let inv = u64::from_le_bytes(b[56..64].try_into().expect("8"));
        assert_ne!(inv & opc_inv::MAKER_CHECKER_SEPARATED, 0);
        assert_ne!(inv & opc_inv::ZERO_UNSAFE_SHELL, 0);
        assert_eq!(u16::from_le_bytes([b[68], b[69]]), 1);
    }

    #[test]
    fn tool_layout_matches_repr_c_offsets() {
        let b = hook_to_opc_tool(HookId::GitPushReminder, 42);
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 0x4003);
        assert_eq!(unpack_tag(&b[4..32]), "ecc.hook.git_push_reminder");
        assert_eq!(u32::from_le_bytes(b[36..40].try_into().expect("4")), 42);
    }
}
