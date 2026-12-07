//! Đọc phần đầu YAML tối giản của file `.md` ECC (`name`, `description`, `tools`, `model`).
//! Chỉ đọc các khóa cấp 1 dạng `key: value`; giá trị nhiều dòng/lồng nhau bị bỏ qua có chủ đích.

/// Các trường frontmatter mà organ dùng để biên dịch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrontMatter {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tools: Vec<String>,
    pub model: Option<String>,
}

/// Tách frontmatter (nếu có) và trả về `(frontmatter, phần thân)`.
#[must_use]
pub fn parse(text: &str) -> (FrontMatter, &str) {
    let mut fm = FrontMatter::default();
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return (fm, trimmed);
    };
    let mut end_of_block = None;
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        if content == "---" {
            end_of_block = Some((offset, offset + line.len()));
            break;
        }
        offset += line.len();
    }
    let Some((block_end, body_start)) = end_of_block else {
        return (fm, trimmed);
    };
    for line in rest[..block_end].lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = unquote(value.trim());
        match key.trim() {
            "name" if !value.is_empty() => fm.name = Some(value),
            "description" if !value.is_empty() => fm.description = Some(value),
            "model" if !value.is_empty() => fm.model = Some(value),
            "tools" => {
                fm.tools = value
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .split(',')
                    .map(|t| unquote(t.trim()))
                    .filter(|t| !t.is_empty())
                    .collect();
            }
            _ => {}
        }
    }
    (fm, &rest[body_start..])
}

fn unquote(v: &str) -> String {
    let b = v.as_bytes();
    if b.len() >= 2
        && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\''))
    {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agent_header() {
        let md = "---\nname: architect\ndescription: Software architecture specialist.\ntools: Read, Grep, Glob\nmodel: opus\n---\n\nBody";
        let (fm, body) = parse(md);
        assert_eq!(fm.name.as_deref(), Some("architect"));
        assert_eq!(fm.tools, vec!["Read", "Grep", "Glob"]);
        assert_eq!(fm.model.as_deref(), Some("opus"));
        assert_eq!(body.trim(), "Body");
    }

    #[test]
    fn parses_quoted_and_list_tools() {
        let md = "---\nname: x\ndescription: \"Quoted: value\"\ntools: [\"Read\", \"Bash\"]\nmetadata:\n  origin: ECC\n---\nB";
        let (fm, _) = parse(md);
        assert_eq!(fm.description.as_deref(), Some("Quoted: value"));
        assert_eq!(fm.tools, vec!["Read", "Bash"]);
    }

    #[test]
    fn no_frontmatter_is_passthrough() {
        let (fm, body) = parse("# Title\ntext");
        assert_eq!(fm, FrontMatter::default());
        assert_eq!(body, "# Title\ntext");
    }
}
