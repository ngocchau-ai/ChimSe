//! Hook ECC chạy trong tiến trình Rust của Vivy-OPC (thay cho `node scripts/hooks/*.js`).
//!
//! Giao thức vào/ra giữ nguyên như hook gốc của ECC: nhận payload JSON của sự kiện công cụ,
//! trả về mã thoát (0 cho qua · 2 chặn), `stderr` (lý do chặn) và `stdout` (payload gốc hoặc
//! `hookSpecificOutput.additionalContext`). Nhờ vậy cùng một binary dùng được cho cả Rust-DSH
//! (gọi hàm trực tiếp) lẫn harness kiểu Claude Code (gọi qua stdin/stdout).

pub mod policy;

use std::path::Path;

use serde_json::Value;

/// Kết quả một lần chạy hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookOutcome {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl HookOutcome {
    fn pass(raw: &str) -> Self {
        Self {
            exit_code: 0,
            stdout: raw.to_string(),
            stderr: String::new(),
        }
    }

    fn block(msg: String) -> Self {
        Self {
            exit_code: 2,
            stdout: String::new(),
            stderr: msg,
        }
    }

    fn context(lines: &[String]) -> Self {
        Self {
            exit_code: 0,
            stdout: additional_context_json(lines),
            stderr: String::new(),
        }
    }

    #[must_use]
    pub const fn is_blocked(&self) -> bool {
        self.exit_code == 2
    }
}

/// Danh mục hook đã port. Mã u16 dùng làm `tool_id` khi xuất `DirectToolSlot`.
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookId {
    ConfigProtection = 1,
    DocFileWarning = 2,
    GitPushReminder = 3,
}

impl HookId {
    pub const ALL: [HookId; 3] = [
        HookId::ConfigProtection,
        HookId::DocFileWarning,
        HookId::GitPushReminder,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            HookId::ConfigProtection => "ecc.hook.config_protection",
            HookId::DocFileWarning => "ecc.hook.doc_file_warning",
            HookId::GitPushReminder => "ecc.hook.git_push_reminder",
        }
    }

    /// Sự kiện + matcher công cụ của hook (giống `hooks/hooks.json` của ECC).
    #[must_use]
    pub const fn matcher(self) -> (&'static str, &'static str) {
        match self {
            HookId::ConfigProtection => ("PreToolUse", "Write|Edit|MultiEdit"),
            HookId::DocFileWarning => ("PreToolUse", "Write"),
            HookId::GitPushReminder => ("PreToolUse", "Bash"),
        }
    }

    #[must_use]
    pub fn from_code(s: &str) -> Option<Self> {
        let s = s.trim_start_matches("ecc.hook.").replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|h| h.code().ends_with(s.as_str()))
    }

    /// Chạy hook trên payload thô.
    #[must_use]
    pub fn run(self, raw: &str, truncated: bool) -> HookOutcome {
        match self {
            HookId::ConfigProtection => config_protection(raw, truncated),
            HookId::DocFileWarning => doc_file_warning(raw),
            HookId::GitPushReminder => git_push_reminder(raw),
        }
    }
}

/// `buildPreToolUseAdditionalContext` của ECC (giữ thứ tự khóa như bản JS).
#[must_use]
pub fn additional_context_json(lines: &[String]) -> String {
    let text = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if text.is_empty() {
        return String::new();
    }
    let quoted = Value::String(text).to_string();
    format!("{{\"hookSpecificOutput\":{{\"hookEventName\":\"PreToolUse\",\"additionalContext\":{quoted}}}}}")
}

/// `showRecoveryHints()` của ECC: chỉ bật khi người vận hành đặt `ECC_SHOW_RECOVERY_HINTS`.
fn show_recovery_hints() -> bool {
    std::env::var("ECC_SHOW_RECOVERY_HINTS")
        .map(|v| {
            matches!(
                v.trim().to_lowercase().as_str(),
                "1" | "true" | "on" | "enabled" | "enable" | "yes"
            )
        })
        .unwrap_or(false)
}

fn parse(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return Value::Object(serde_json::Map::new());
    }
    serde_json::from_str(raw).unwrap_or(Value::Object(serde_json::Map::new()))
}

/// Tên cơ sở dùng để so luật. Trên Windows, Node dùng `path.win32.basename` nên `\` cũng là
/// dấu phân cách; organ chuẩn hóa tương ứng để không lọt `C:\repo\.eslintrc.js`.
fn platform_path(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_string()
    }
}

/// `targetPaths` của config-protection: đường dẫn chung + `edits[].file_path`, khử trùng lặp
/// theo thứ tự xuất hiện.
fn target_paths(tool_input: Option<&Value>) -> Vec<String> {
    let Some(ti) = tool_input else {
        return Vec::new();
    };
    let truthy_str = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let shared = truthy_str(ti.get("file_path")).or_else(|| truthy_str(ti.get("file")));
    let mut out: Vec<String> = shared.into_iter().collect();
    if let Some(edits) = ti.get("edits").and_then(Value::as_array) {
        for e in edits {
            if let Some(p) = truthy_str(e.get("file_path")) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Port của `config-protection.js::run` (gồm kiểm tra tồn tại bằng `lstat`, fail-closed).
#[must_use]
pub fn config_protection(raw: &str, truncated: bool) -> HookOutcome {
    if truncated {
        let tail = if show_recovery_hints() {
            "Retry with a smaller edit or disable the config-protection hook temporarily."
        } else {
            "Retry with a smaller edit."
        };
        return HookOutcome::block(format!(
            "BLOCKED: Hook input exceeded {} bytes. Refusing to bypass config-protection on a truncated payload. {tail}",
            1024 * 1024
        ));
    }
    let input = parse(raw);
    for file_path in target_paths(input.get("tool_input")) {
        let normalized = platform_path(&file_path);
        if !policy::protected_config_name(&normalized) {
            continue;
        }
        let exists = match std::fs::symlink_metadata(Path::new(&file_path)) {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        };
        if !exists {
            continue;
        }
        let base = policy::posix_basename(&normalized);
        let hint = if show_recovery_hints() {
            " If this is a legitimate config change, disable the config-protection hook temporarily."
        } else {
            ""
        };
        return HookOutcome::block(format!(
            "BLOCKED: Modifying {base} is not allowed. Fix the source code to satisfy linter/formatter rules instead of weakening the config.{hint}"
        ));
    }
    HookOutcome::pass(raw)
}

/// Port của `doc-file-warning.js::run` (chỉ cảnh báo, không bao giờ chặn).
#[must_use]
pub fn doc_file_warning(raw: &str) -> HookOutcome {
    let parsed = if raw.trim().is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str::<Value>(raw)
    };
    let Ok(input) = parsed else {
        return HookOutcome::pass(raw);
    };
    let file_path = input
        .get("tool_input")
        .and_then(|t| t.get("file_path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !file_path.is_empty() && policy::suspicious_doc_name(file_path) {
        return HookOutcome::context(&[
            "[Hook] WARNING: Ad-hoc documentation filename detected".to_string(),
            format!("[Hook] File: {file_path}"),
            "[Hook] Consider using a structured path (e.g. docs/, .claude/, skills/, .github/, benchmarks/, templates/)".to_string(),
        ]);
    }
    HookOutcome::pass(raw)
}

/// Port của `pre-bash-git-push-reminder.js::run`.
#[must_use]
pub fn git_push_reminder(raw: &str) -> HookOutcome {
    if let Ok(input) = serde_json::from_str::<Value>(raw) {
        let cmd = input
            .get("tool_input")
            .and_then(|t| t.get("command"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if policy::git_push_text(cmd) {
            return HookOutcome::context(&[
                "[Hook] Review changes before push...".to_string(),
                "[Hook] Continuing with push (remove this hook to add interactive review)"
                    .to_string(),
            ]);
        }
    }
    HookOutcome::pass(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_protection_allows_creation_blocks_existing() {
        let dir = std::env::temp_dir().join(format!("ecc_organ_cp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let cfg = dir.join(".eslintrc.js");
        let _ = std::fs::remove_file(&cfg);
        let payload = |p: &Path| {
            format!(
                "{{\"tool_input\":{{\"file_path\":{}}}}}",
                Value::String(p.display().to_string())
            )
        };
        assert_eq!(
            config_protection(&payload(&cfg), false).exit_code,
            0,
            "first-time creation must pass"
        );
        std::fs::write(&cfg, "module.exports = {}").expect("write");
        let out = config_protection(&payload(&cfg), false);
        assert!(out.is_blocked());
        assert!(out.stderr.starts_with("BLOCKED: Modifying .eslintrc.js"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiedit_entry_paths_are_checked() {
        let dir = std::env::temp_dir().join(format!("ecc_organ_me_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let cfg = dir.join("biome.json");
        std::fs::write(&cfg, "{}").expect("write");
        let raw = format!(
            "{{\"tool_input\":{{\"file_path\":\"src/a.ts\",\"edits\":[{{\"file_path\":{}}}]}}}}",
            Value::String(cfg.display().to_string())
        );
        assert!(config_protection(&raw, false).is_blocked());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncated_payload_fails_closed() {
        assert!(config_protection("{}", true).is_blocked());
    }

    #[test]
    fn doc_warning_emits_context_in_ecc_key_order() {
        let out = doc_file_warning(r#"{"tool_input":{"file_path":"src/TODO.md"}}"#);
        assert_eq!(out.exit_code, 0);
        assert!(out.stdout.starts_with(r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","additionalContext":"[Hook] WARNING"#));
        let quiet = doc_file_warning(r#"{"tool_input":{"file_path":"docs/TODO.md"}}"#);
        assert_eq!(
            quiet.stdout,
            r#"{"tool_input":{"file_path":"docs/TODO.md"}}"#
        );
    }

    #[test]
    fn git_push_reminder_matches_and_passes_through() {
        assert!(
            git_push_reminder(r#"{"tool_input":{"command":"git push origin main"}}"#)
                .stdout
                .contains("Review changes")
        );
        let raw = r#"{"tool_input":{"command":"git status"}}"#;
        assert_eq!(git_push_reminder(raw).stdout, raw);
        assert_eq!(git_push_reminder("not json").stdout, "not json");
    }

    #[test]
    fn hook_codes_roundtrip() {
        for h in HookId::ALL {
            assert_eq!(HookId::from_code(h.code()), Some(h));
        }
        assert_eq!(
            HookId::from_code("config-protection"),
            Some(HookId::ConfigProtection)
        );
    }
}
