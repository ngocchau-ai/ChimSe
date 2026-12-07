//! Ảnh nhị phân `.vecc` — cấu hình skill ECC ở dạng ngôn ngữ máy cho Vivy-OPC.
//!
//! Không chứa văn xuôi: chỉ số, cờ, băm FNV-1a, thẻ ASCII ngắn và bảng đường dẫn tham chiếu
//! tới file `.md` gốc (file `.md` được giữ nguyên, chỉ nạp lười khi định tuyến trúng).
//!
//! ```text
//! [Header 64 B]
//!   0  magic "VECCSK01"            8  u32 version         12 u32 n_slots
//!   16 u32 n_triggers              20 u32 strtab_len      24 u64 source_fnv
//!   32 u32 n_mcp_pruned            36 u8[28] reserved (0)
//! [Slot 64 B] × n_slots              (mô tả bên dưới, little-endian, bố cục cố định)
//! [Trigger 16 B] × n_triggers        u64 token_fnv · u16 slot_id · u16 weight · u32 reserved
//! [String table] strtab_len byte     đường dẫn `.md` UTF-8 nối liền, không dấu phân cách
//! [Footer 8 B]                       u64 FNV-1a của toàn bộ byte phía trước (chống sửa lén)
//! ```
//!
//! Mọi trường ghi/đọc thủ công theo little-endian (không `unsafe`, không phụ thuộc bố cục của
//! trình biên dịch), nên ảnh giống hệt nhau giữa Windows/Linux và giữa các lần biên dịch.

use std::fs;
use std::io;
use std::path::Path;

use crate::catalog::{Entry, EntryKind};
use crate::classify::flags;
use crate::{fnv1a_64, pack_tag, unpack_tag};

pub const VECC_MAGIC: [u8; 8] = *b"VECCSK01";
pub const VECC_VERSION: u32 = 1;
pub const HEADER_BYTES: usize = 64;
pub const SLOT_BYTES: usize = 64;
pub const TRIGGER_BYTES: usize = 16;
pub const FOOTER_BYTES: usize = 8;

/// Slot nhị phân 64 byte cho một mục ECC.
///
/// | off | kiểu | trường |
/// |----:|------|--------|
/// | 0 | u16 | `slot_id` (1-based) |
/// | 2 | u8 | `kind` (1 skill · 2 agent · 3 command · 4 rule) |
/// | 3 | u8 | `task_pod` (1..7, = `TaskPodId`) |
/// | 4 | u8 | `division` (1..6, = `DivisionId`) |
/// | 5 | u8 | `risk_tier` (0..3 = R0..R3) |
/// | 6 | u16 | `flags` (`classify::flags`) |
/// | 8 | u64 | `name_fnv` |
/// | 16 | u64 | `md_path_fnv` |
/// | 24 | u64 | `md_content_fnv` (phát hiện `.md` bị sửa → fail-closed) |
/// | 32 | u32 | `md_bytes` |
/// | 36 | u32 | `path_off` (vào string table) |
/// | 40 | u16 | `path_len` |
/// | 42 | u16 | `trigger_count` |
/// | 44 | u32 | `trigger_first` (chỉ số trigger đầu tiên) |
/// | 48 | u8[16] | `code_tag` (slug ASCII cắt 16 byte) |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EccSlot {
    pub slot_id: u16,
    pub kind: u8,
    pub task_pod: u8,
    pub division: u8,
    pub risk_tier: u8,
    pub flags: u16,
    pub name_fnv: u64,
    pub md_path_fnv: u64,
    pub md_content_fnv: u64,
    pub md_bytes: u32,
    pub path_off: u32,
    pub path_len: u16,
    pub trigger_count: u16,
    pub trigger_first: u32,
    pub code_tag: [u8; 16],
}

impl EccSlot {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; SLOT_BYTES] {
        let mut b = [0u8; SLOT_BYTES];
        b[0..2].copy_from_slice(&self.slot_id.to_le_bytes());
        b[2] = self.kind;
        b[3] = self.task_pod;
        b[4] = self.division;
        b[5] = self.risk_tier;
        b[6..8].copy_from_slice(&self.flags.to_le_bytes());
        b[8..16].copy_from_slice(&self.name_fnv.to_le_bytes());
        b[16..24].copy_from_slice(&self.md_path_fnv.to_le_bytes());
        b[24..32].copy_from_slice(&self.md_content_fnv.to_le_bytes());
        b[32..36].copy_from_slice(&self.md_bytes.to_le_bytes());
        b[36..40].copy_from_slice(&self.path_off.to_le_bytes());
        b[40..42].copy_from_slice(&self.path_len.to_le_bytes());
        b[42..44].copy_from_slice(&self.trigger_count.to_le_bytes());
        b[44..48].copy_from_slice(&self.trigger_first.to_le_bytes());
        b[48..64].copy_from_slice(&self.code_tag);
        b
    }

    #[must_use]
    pub fn from_bytes(b: &[u8; SLOT_BYTES]) -> Self {
        let mut code_tag = [0u8; 16];
        code_tag.copy_from_slice(&b[48..64]);
        Self {
            slot_id: u16::from_le_bytes([b[0], b[1]]),
            kind: b[2],
            task_pod: b[3],
            division: b[4],
            risk_tier: b[5],
            flags: u16::from_le_bytes([b[6], b[7]]),
            name_fnv: le_u64(&b[8..16]),
            md_path_fnv: le_u64(&b[16..24]),
            md_content_fnv: le_u64(&b[24..32]),
            md_bytes: le_u32(&b[32..36]),
            path_off: le_u32(&b[36..40]),
            path_len: u16::from_le_bytes([b[40], b[41]]),
            trigger_count: u16::from_le_bytes([b[42], b[43]]),
            trigger_first: le_u32(&b[44..48]),
            code_tag,
        }
    }

    #[must_use]
    pub fn code(&self) -> String {
        unpack_tag(&self.code_tag)
    }

    #[must_use]
    pub fn kind(&self) -> Option<EntryKind> {
        EntryKind::from_u8(self.kind)
    }

    #[must_use]
    pub const fn is_mcp_pruned(&self) -> bool {
        self.flags & flags::MCP_PRUNED != 0
    }
}

/// Bản ghi trigger 16 byte: token đã băm → slot, kèm trọng số.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerRec {
    pub token_fnv: u64,
    pub slot_id: u16,
    pub weight: u16,
}

impl TriggerRec {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; TRIGGER_BYTES] {
        let mut b = [0u8; TRIGGER_BYTES];
        b[0..8].copy_from_slice(&self.token_fnv.to_le_bytes());
        b[8..10].copy_from_slice(&self.slot_id.to_le_bytes());
        b[10..12].copy_from_slice(&self.weight.to_le_bytes());
        b
    }

    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Self {
        Self {
            token_fnv: le_u64(&b[0..8]),
            slot_id: u16::from_le_bytes([b[8], b[9]]),
            weight: u16::from_le_bytes([b[10], b[11]]),
        }
    }
}

/// Ảnh `.vecc` đã nạp vào bộ nhớ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeccImage {
    pub source_fnv: u64,
    pub slots: Vec<EccSlot>,
    pub triggers: Vec<TriggerRec>,
    pub strtab: Vec<u8>,
}

fn le_u64(b: &[u8]) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[..8]);
    u64::from_le_bytes(a)
}

fn le_u32(b: &[u8]) -> u32 {
    let mut a = [0u8; 4];
    a.copy_from_slice(&b[..4]);
    u32::from_le_bytes(a)
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn slug16(name: &str) -> [u8; 16] {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' {
                c
            } else {
                '_'
            }
        })
        .collect();
    pack_tag::<16>(&ascii)
}

impl VeccImage {
    /// Biên dịch danh mục thành ảnh máy. Lỗi nếu số mục vượt giới hạn u16.
    pub fn compile(entries: &[Entry]) -> io::Result<Self> {
        if entries.len() >= usize::from(u16::MAX) {
            return Err(bad("too many ECC entries for u16 slot ids"));
        }
        let mut slots = Vec::with_capacity(entries.len());
        let mut triggers = Vec::new();
        let mut strtab: Vec<u8> = Vec::new();
        let mut source = Vec::with_capacity(entries.len() * 8);
        for (i, e) in entries.iter().enumerate() {
            let slot_id = u16::try_from(i + 1).map_err(|_| bad("slot id overflow"))?;
            let path_off = u32::try_from(strtab.len()).map_err(|_| bad("string table overflow"))?;
            let path_len =
                u16::try_from(e.md_rel_path.len()).map_err(|_| bad("md path too long"))?;
            strtab.extend_from_slice(e.md_rel_path.as_bytes());
            let trigger_first =
                u32::try_from(triggers.len()).map_err(|_| bad("trigger table overflow"))?;
            for (tok, w) in &e.triggers {
                triggers.push(TriggerRec {
                    token_fnv: fnv1a_64(tok.as_bytes()),
                    slot_id,
                    weight: *w,
                });
            }
            let trigger_count =
                u16::try_from(e.triggers.len()).map_err(|_| bad("too many triggers"))?;
            source.extend_from_slice(&e.md_fnv.to_le_bytes());
            slots.push(EccSlot {
                slot_id,
                kind: e.kind as u8,
                task_pod: e.class.pod as u8,
                division: e.class.division as u8,
                risk_tier: e.class.risk_tier,
                flags: e.class.flags,
                name_fnv: fnv1a_64(e.name.as_bytes()),
                md_path_fnv: fnv1a_64(e.md_rel_path.as_bytes()),
                md_content_fnv: e.md_fnv,
                md_bytes: e.md_bytes,
                path_off,
                path_len,
                trigger_count,
                trigger_first,
                code_tag: slug16(&e.name),
            });
        }
        Ok(Self {
            source_fnv: fnv1a_64(&source),
            slots,
            triggers,
            strtab,
        })
    }

    /// Đường dẫn `.md` gốc của một slot.
    #[must_use]
    pub fn md_path(&self, slot: &EccSlot) -> &str {
        let start = slot.path_off as usize;
        let end = start + usize::from(slot.path_len);
        self.strtab
            .get(start..end)
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or("")
    }

    #[must_use]
    pub fn slot(&self, slot_id: u16) -> Option<&EccSlot> {
        self.slots.get(usize::from(slot_id).checked_sub(1)?)
    }

    /// Tuần tự hóa thành byte (kèm footer FNV-1a).
    pub fn to_bytes(&self) -> io::Result<Vec<u8>> {
        let n_slots = u32::try_from(self.slots.len()).map_err(|_| bad("slots overflow"))?;
        let n_trig = u32::try_from(self.triggers.len()).map_err(|_| bad("triggers overflow"))?;
        let strtab_len = u32::try_from(self.strtab.len()).map_err(|_| bad("strtab overflow"))?;
        let pruned = u32::try_from(self.slots.iter().filter(|s| s.is_mcp_pruned()).count())
            .unwrap_or(u32::MAX);
        let mut buf = Vec::with_capacity(
            HEADER_BYTES
                + self.slots.len() * SLOT_BYTES
                + self.triggers.len() * TRIGGER_BYTES
                + self.strtab.len()
                + FOOTER_BYTES,
        );
        buf.extend_from_slice(&VECC_MAGIC);
        buf.extend_from_slice(&VECC_VERSION.to_le_bytes());
        buf.extend_from_slice(&n_slots.to_le_bytes());
        buf.extend_from_slice(&n_trig.to_le_bytes());
        buf.extend_from_slice(&strtab_len.to_le_bytes());
        buf.extend_from_slice(&self.source_fnv.to_le_bytes());
        buf.extend_from_slice(&pruned.to_le_bytes());
        buf.resize(HEADER_BYTES, 0);
        for s in &self.slots {
            buf.extend_from_slice(&s.to_bytes());
        }
        for t in &self.triggers {
            buf.extend_from_slice(&t.to_bytes());
        }
        buf.extend_from_slice(&self.strtab);
        let footer = fnv1a_64(&buf);
        buf.extend_from_slice(&footer.to_le_bytes());
        Ok(buf)
    }

    /// Đọc và kiểm tra ảnh: magic, version, độ dài, footer. Sai bất kỳ điểm nào → lỗi (fail-closed).
    pub fn from_bytes(buf: &[u8]) -> io::Result<Self> {
        if buf.len() < HEADER_BYTES + FOOTER_BYTES || buf[0..8] != VECC_MAGIC {
            return Err(bad("not a VECCSK01 image"));
        }
        if le_u32(&buf[8..12]) != VECC_VERSION {
            return Err(bad("unsupported .vecc version"));
        }
        let body_len = buf.len() - FOOTER_BYTES;
        if fnv1a_64(&buf[..body_len]) != le_u64(&buf[body_len..]) {
            return Err(bad(".vecc footer checksum mismatch"));
        }
        let n_slots = le_u32(&buf[12..16]) as usize;
        let n_trig = le_u32(&buf[16..20]) as usize;
        let strtab_len = le_u32(&buf[20..24]) as usize;
        let source_fnv = le_u64(&buf[24..32]);
        let expected = HEADER_BYTES + n_slots * SLOT_BYTES + n_trig * TRIGGER_BYTES + strtab_len;
        if expected != body_len {
            return Err(bad(".vecc section lengths do not add up"));
        }
        let mut off = HEADER_BYTES;
        let mut slots = Vec::with_capacity(n_slots);
        for _ in 0..n_slots {
            let mut a = [0u8; SLOT_BYTES];
            a.copy_from_slice(&buf[off..off + SLOT_BYTES]);
            slots.push(EccSlot::from_bytes(&a));
            off += SLOT_BYTES;
        }
        let mut triggers = Vec::with_capacity(n_trig);
        for _ in 0..n_trig {
            triggers.push(TriggerRec::from_bytes(&buf[off..off + TRIGGER_BYTES]));
            off += TRIGGER_BYTES;
        }
        let strtab = buf[off..off + strtab_len].to_vec();
        let img = Self {
            source_fnv,
            slots,
            triggers,
            strtab,
        };
        for s in &img.slots {
            let end = s.path_off as usize + usize::from(s.path_len);
            if end > img.strtab.len() {
                return Err(bad("slot path points outside string table"));
            }
        }
        Ok(img)
    }

    pub fn write(&self, path: &Path) -> io::Result<usize> {
        let bytes = self.to_bytes()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &bytes)?;
        Ok(bytes.len())
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        Self::from_bytes(&fs::read(path)?)
    }

    /// Kiểm tra trôi lệch: mọi file `.md` tham chiếu phải tồn tại và trùng băm nội dung.
    /// Trả về danh sách `(slot_id, lý do)` cho các slot không khớp.
    #[must_use]
    pub fn verify_md(&self, ecc_root: &Path) -> Vec<(u16, &'static str)> {
        let mut bad_slots = Vec::new();
        for s in &self.slots {
            match fs::read(ecc_root.join(self.md_path(s))) {
                Ok(b) if fnv1a_64(&b) == s.md_content_fnv => {}
                Ok(_) => bad_slots.push((s.slot_id, "md_content_drift")),
                Err(_) => bad_slots.push((s.slot_id, "md_missing")),
            }
        }
        bad_slots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{Classification, Division, TaskPod};

    fn entry(name: &str, path: &str) -> Entry {
        Entry {
            kind: EntryKind::Skill,
            name: name.into(),
            md_rel_path: path.into(),
            md_fnv: fnv1a_64(name.as_bytes()),
            md_bytes: 10,
            class: Classification {
                pod: TaskPod::SoftwareBackend,
                division: Division::CoreEngineeringAndSystems,
                risk_tier: 1,
                flags: flags::WRITES_FILES,
            },
            triggers: vec![("rust".into(), 3), ("test".into(), 1)],
        }
    }

    #[test]
    fn slot_is_64_bytes_and_roundtrips() {
        let img = VeccImage::compile(&[entry("rust-testing", "skills/rust-testing/SKILL.md")])
            .expect("compile");
        let b = img.slots[0].to_bytes();
        assert_eq!(b.len(), 64);
        assert_eq!(EccSlot::from_bytes(&b), img.slots[0]);
    }

    #[test]
    fn image_roundtrip_and_paths() {
        let img = VeccImage::compile(&[entry("a", "skills/a/SKILL.md"), entry("b", "agents/b.md")])
            .expect("compile");
        let bytes = img.to_bytes().expect("bytes");
        assert_eq!(
            bytes.len(),
            64 + 2 * 64 + 4 * 16 + "skills/a/SKILL.mdagents/b.md".len() + 8
        );
        let back = VeccImage::from_bytes(&bytes).expect("read");
        assert_eq!(back, img);
        assert_eq!(back.md_path(&back.slots[1]), "agents/b.md");
        assert_eq!(back.slot(2).map(EccSlot::code).as_deref(), Some("b"));
    }

    #[test]
    fn tampered_image_is_rejected() {
        let img = VeccImage::compile(&[entry("a", "skills/a/SKILL.md")]).expect("compile");
        let mut bytes = img.to_bytes().expect("bytes");
        bytes[HEADER_BYTES + 3] ^= 0xFF; // đổi task_pod
        assert!(VeccImage::from_bytes(&bytes).is_err());
    }

    #[test]
    fn compile_is_deterministic() {
        let es = [entry("a", "x.md"), entry("b", "y.md")];
        let a = VeccImage::compile(&es)
            .and_then(|i| i.to_bytes())
            .expect("a");
        let b = VeccImage::compile(&es)
            .and_then(|i| i.to_bytes())
            .expect("b");
        assert_eq!(a, b);
    }
}
