//! Sổ đăng ký **số liệu giả mạo**: các con số thống kê/điểm/độ trễ được gán cứng trong mã,
//! không có phép đo hay biên nhận làm dẫn chứng (quy tắc của chủ sở hữu, 30/11/2026).
//!
//! * Dữ liệu **giữ nguyên** (không xóa, không đổi giá trị), chỉ gắn nhãn.
//! * Mỗi chỗ trong mã có chú thích `[GIẢ MẠO Fxx]`; test bên dưới bảo đảm sổ này và nhãn trong
//!   mã luôn khớp nhau (thêm nhãn mà quên đăng ký, hoặc xóa nhãn mà không gỡ khỏi sổ → test đỏ).
//! * Đầu ra in các số này (màn hình khởi động, báo cáo DB#2) mang [`FABRICATED_TAG`].
//! * Khi một con số đã được thay bằng phép đo thật có biên nhận, gỡ nhãn ở mã **và** mục tương
//!   ứng ở sổ trong cùng một thay đổi.

/// Nhãn gắn vào mọi đầu ra hiển thị số liệu giả mạo.
pub const FABRICATED_TAG: &str = "[GIẢ MẠO: số gán cứng, chưa đo]";

/// Một mục số liệu giả mạo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FabricatedStat {
    /// Mã ổn định, xuất hiện trong chú thích `[GIẢ MẠO Fxx]` tại chỗ.
    pub id: &'static str,
    /// File chứa (tương đối với gốc crate).
    pub file: &'static str,
    /// Trường hoặc đầu ra bị ảnh hưởng.
    pub field: &'static str,
    /// Giá trị đang gán.
    pub value: &'static str,
    /// Vì sao là giả mạo.
    pub reason: &'static str,
}

/// Toàn bộ số liệu giả mạo đã phát hiện (rà soát 30/11/2026).
pub const REGISTRY: &[FabricatedStat] = &[
];

/// Tìm mục theo mã.
#[must_use]
pub fn lookup(id: &str) -> Option<&'static FabricatedStat> {
    REGISTRY.iter().find(|s| s.id == id)
}

/// Đoạn Markdown liệt kê sổ, gắn vào cuối báo cáo DB#2.
#[must_use]
pub fn markdown_section() -> String {
    let mut out = String::from("\n## Phụ lục — Số liệu giả mạo (gán cứng, chưa đo)\n\n");
    out.push_str("Các con số dưới đây xuất hiện trong báo cáo/màn hình nhưng **không có phép đo làm dẫn chứng**. Không dùng để đánh giá hay gọi vốn.\n\n");
    out.push_str("| Mã | File | Trường | Giá trị | Lý do |\n|---|---|---|---|---|\n");
    for s in REGISTRY {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} |\n",
            s.id, s.file, s.field, s.value, s.reason
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn marker(id: &str) -> String {
        format!("[GIẢ MẠO {id}]")
    }

    #[test]
    fn ids_are_unique() {
        let ids: Vec<_> = REGISTRY.iter().map(|s| s.id).collect();
        let set: BTreeSet<_> = ids.iter().collect();
        assert_eq!(set.len(), ids.len(), "mã trùng trong sổ");
    }

    /// Mỗi mục trong sổ phải còn nhãn tại file của nó; mỗi nhãn trong mã phải có trong sổ.
    #[test]
    fn registry_and_source_markers_agree() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for s in REGISTRY {
            let src = std::fs::read_to_string(root.join(s.file)).expect("đọc file nguồn");
            assert!(
                src.contains(&marker(s.id)),
                "{} thiếu nhãn {} trong {}",
                s.id,
                marker(s.id),
                s.file
            );
        }
        let prefix = "[GIẢ MẠO F";
        let mut found = BTreeSet::new();
        let mut stack = vec![root.join("src")];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("read_dir").flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs")
                    && p.file_name().is_some_and(|n| n != "fabricated_stats.rs")
                {
                    let text = std::fs::read_to_string(&p).expect("read");
                    for (i, _) in text.match_indices(prefix) {
                        let start = i + prefix.len() - 1;
                        found.insert(text[start..start + 3].to_string());
                    }
                }
            }
        }
        for id in &found {
            assert!(lookup(id).is_some(), "nhãn {id} có trong mã nhưng chưa đăng ký trong sổ");
        }
        assert_eq!(found.len(), REGISTRY.len());
    }

    #[test]
    fn appendix_lists_every_entry() {
        let md = markdown_section();
        assert!(REGISTRY.iter().all(|s| md.contains(&format!("| {} |", s.id))));
    }
}
