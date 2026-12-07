//! # vivy-ecc-organ
//!
//! Cơ quan nội sinh của Vivy-OPC chứa toàn bộ tri thức ECC (agents, skills, commands, rules).
//!
//! * Biên dịch các file `.md` của ECC thành ảnh nhị phân `.vecc` (ngôn ngữ máy, không văn xuôi):
//!   mỗi mục là một slot `#[repr(C)]`-tương thích 64 byte, kèm bảng trigger băm FNV-1a và bảng
//!   đường dẫn tham chiếu tới file `.md` gốc (giữ nguyên, nạp lười khi cần).
//! * Định tuyến truy vấn → slot theo 7 `TaskPod` và 6 `Division` của Vivy-OPC.
//! * Chạy chính sách hook an toàn của ECC ngay trong tiến trình Rust (không Node, không MCP).
//! * Xuất slot tương thích byte với `CompiledVSkillSlot` (72 B) và `DirectToolSlot` (64 B) của DB#1.

pub mod catalog;
pub mod classify;
pub mod frontmatter;
pub mod hooks;
pub mod opc_bridge;
pub mod router;
pub mod vecc;

/// FNV-1a 64-bit, giống hệt `vivy_opc_core::fnv1a_64`.
#[must_use]
pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Đóng gói định danh ASCII vào mảng byte cố định, giống `vivy_opc_core::pack_tag`.
#[must_use]
pub fn pack_tag<const N: usize>(s: &str) -> [u8; N] {
    let mut out = [0u8; N];
    let bytes = s.as_bytes();
    let len = bytes.len().min(N);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

/// Giải nén mảng byte cố định thành chuỗi (dừng ở byte 0 đầu tiên).
#[must_use]
pub fn unpack_tag(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_matches_reference_vector() {
        // Vector chuẩn của FNV-1a 64: "" và "a".
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn tag_roundtrip() {
        let t: [u8; 8] = pack_tag("ecc:tdd-workflow");
        assert_eq!(unpack_tag(&t), "ecc:tdd-");
    }
}
