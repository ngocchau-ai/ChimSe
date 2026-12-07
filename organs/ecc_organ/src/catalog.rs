//! Quét thư mục ECC và dựng danh mục mục (skill/agent/command/rule) có tham chiếu `.md` gốc.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::classify::{self, flags, Classification};
use crate::fnv1a_64;
use crate::frontmatter;

/// Loại mục ECC.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    Skill = 1,
    Agent = 2,
    Command = 3,
    Rule = 4,
}

impl EntryKind {
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(EntryKind::Skill),
            2 => Some(EntryKind::Agent),
            3 => Some(EntryKind::Command),
            4 => Some(EntryKind::Rule),
            _ => None,
        }
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            EntryKind::Skill => "skill",
            EntryKind::Agent => "agent",
            EntryKind::Command => "command",
            EntryKind::Rule => "rule",
        }
    }
}

/// Một mục ECC sau khi biên dịch (trước khi ghi xuống `.vecc`).
#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: EntryKind,
    /// Định danh máy (slug), ví dụ `tdd-workflow`, `rules/rust/testing`.
    pub name: String,
    /// Đường dẫn tương đối tới file `.md` gốc, luôn dùng `/`.
    pub md_rel_path: String,
    pub md_fnv: u64,
    pub md_bytes: u32,
    pub class: Classification,
    /// Token trigger đã chuẩn hóa kèm trọng số (tên ×3, mô tả ×1).
    pub triggers: Vec<(String, u16)>,
}

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "use", "when", "this", "that", "from", "into", "your", "you",
    "are", "not", "any", "all", "can", "will", "should", "must", "before", "after", "via", "using",
    "used", "such", "than", "then", "them", "they", "their", "also", "only", "each", "other",
    "more", "most", "less", "per", "its", "has", "have", "who", "what", "how", "why", "where",
    "which", "while", "about", "over", "under", "between", "across", "like", "e.g",
];

/// Tách văn bản thành token trigger (ASCII chữ-số, viết thường, ≥ 3 ký tự, bỏ stopword).
#[must_use]
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_ascii_lowercase)
        .filter(|w| !STOPWORDS.contains(&w.as_str()))
        .collect()
}

fn build_triggers(name: &str, description: &str) -> Vec<(String, u16)> {
    let mut out: Vec<(String, u16)> = Vec::new();
    let mut add = |tok: String, w: u16| {
        if let Some(e) = out.iter_mut().find(|(t, _)| *t == tok) {
            e.1 = e.1.saturating_add(w);
        } else {
            out.push((tok, w));
        }
    };
    for t in tokenize(name) {
        add(t, 3);
    }
    for t in tokenize(description) {
        add(t, 1);
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn make_entry(root: &Path, path: &Path, kind: EntryKind, fallback_name: &str) -> io::Result<Entry> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let (fm, body) = frontmatter::parse(&text);
    let name = fm.name.clone().unwrap_or_else(|| fallback_name.to_string());
    let description = fm.description.clone().unwrap_or_default();
    let mut class = classify::classify(&name, &description, &fm.tools, body);
    if kind == EntryKind::Command {
        class.flags |= flags::LEGACY_SHIM;
    }
    if kind == EntryKind::Skill {
        if let Some(dir) = path.parent() {
            let extra = fs::read_dir(dir)?
                .filter_map(Result::ok)
                .any(|e| e.file_name() != "SKILL.md");
            if extra {
                class.flags |= flags::HAS_REFERENCES;
            }
        }
    }
    // Rule không có frontmatter mô tả: dùng tên thư mục + tên file làm trigger.
    let trigger_source = if description.is_empty() {
        name.replace('/', " ")
    } else {
        description
    };
    Ok(Entry {
        kind,
        triggers: build_triggers(&name, &trigger_source),
        md_rel_path: rel(root, path),
        md_fnv: fnv1a_64(&bytes),
        md_bytes: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        class,
        name,
    })
}

fn sorted_dir(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut v: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    v.sort();
    Ok(v)
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Quét gốc ECC: `skills/*/SKILL.md`, `agents/*.md`, `commands/*.md`, `rules/**/*.md`.
/// Thứ tự luôn tất định (sắp theo đường dẫn) để ảnh `.vecc` tái lập được.
pub fn scan(root: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for d in sorted_dir(&root.join("skills"))? {
        let md = d.join("SKILL.md");
        if md.is_file() {
            entries.push(make_entry(root, &md, EntryKind::Skill, &stem(&d))?);
        }
    }
    for f in sorted_dir(&root.join("agents"))? {
        if f.extension().is_some_and(|e| e == "md") {
            entries.push(make_entry(root, &f, EntryKind::Agent, &stem(&f))?);
        }
    }
    for f in sorted_dir(&root.join("commands"))? {
        if f.extension().is_some_and(|e| e == "md") {
            entries.push(make_entry(root, &f, EntryKind::Command, &stem(&f))?);
        }
    }
    for lang in sorted_dir(&root.join("rules"))? {
        if !lang.is_dir() {
            continue;
        }
        for f in sorted_dir(&lang)? {
            if f.extension().is_some_and(|e| e == "md") {
                let name = format!("rules/{}/{}", stem(&lang), stem(&f));
                entries.push(make_entry(root, &f, EntryKind::Rule, &name)?);
            }
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_drops_stopwords_and_short() {
        assert_eq!(
            tokenize("Use when writing a Rust API, e.g. TDD"),
            vec!["writing", "rust", "api", "tdd"]
        );
    }

    #[test]
    fn name_weighs_triple() {
        let t = build_triggers("rust-testing", "Rust test patterns");
        let rust = t.iter().find(|(k, _)| k == "rust").map(|x| x.1);
        assert_eq!(rust, Some(4));
    }
}
