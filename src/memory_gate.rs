//! D2 memory gate: which memory records a brain may read.
//!
//! - Every new memory record carries an `origin`: `vivy`, `api:<provider>` or `human`, plus the task
//!   it came from (table `dsh_memory_origin`). Records without a tag are legacy and count as `vivy`.
//! - Vivy reads everything.
//! - An API brain reads only records of its own task plus what the owner granted
//!   (table `memory_grants`): records of one task, records on one topic, or everything.
//!   There is no shared `api:*` zone (D2, owner decision 2026-12-05): a worker never sees
//!   another task's records, even from the same provider. A chat turn (no task) sees
//!   API-made records that belong to no task (the chat zone), never a worker task's records.
//!   A chat turn that opened a ticket is saved under that ticket, so later chat turns do not
//!   recall it; the ticket's worker does.
//! - File tools: an API brain may not read `memory/` or 2brain paths unless the owner granted
//!   everything (or a topic matching the path).
//!
//! Errors while checking count as "not allowed" (fail closed).

use crate::brain_router::TaskBrain;
use serde::{Deserialize, Serialize};

/// Origin given to records without a tag.
pub const LEGACY_ORIGIN: &str = "vivy";
/// Grantee meaning "every API turn and task".
pub const GRANT_EVERYONE: &str = "*";

/// Who is reading memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryReader {
    pub brain: TaskBrain,
    /// Task (ticket id) the reader works on; `None` for a chat turn.
    pub task_id: Option<String>,
}

impl MemoryReader {
    pub fn vivy() -> Self {
        Self {
            brain: TaskBrain::Vivy,
            task_id: None,
        }
    }

    pub fn api(task_id: Option<&str>) -> Self {
        Self {
            brain: TaskBrain::Api,
            task_id: task_id.map(str::to_string),
        }
    }

    /// Same task, read by another brain.
    pub fn with_brain(&self, brain: TaskBrain) -> Self {
        Self {
            brain,
            task_id: self.task_id.clone(),
        }
    }

    pub fn reads_all(&self) -> bool {
        self.brain == TaskBrain::Vivy
    }
}

impl Default for MemoryReader {
    /// Fail closed: an unknown reader is treated as an API brain without grants.
    fn default() -> Self {
        Self::api(None)
    }
}

/// What a grant opens to API brains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum GrantScope {
    /// Records produced while working on this task (ticket id).
    Task(String),
    /// Records whose text mentions this topic (case-insensitive).
    Topic(String),
    /// Every record and the memory files.
    All,
}

impl GrantScope {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Task(_) => "task",
            Self::Topic(_) => "topic",
            Self::All => "all",
        }
    }

    pub fn value(&self) -> &str {
        match self {
            Self::Task(v) | Self::Topic(v) => v,
            Self::All => "",
        }
    }

    pub fn from_parts(kind: &str, value: &str) -> Option<Self> {
        let v = value.trim();
        match kind.trim().to_ascii_lowercase().as_str() {
            "task" if !v.is_empty() => Some(Self::Task(v.to_string())),
            "topic" if !v.is_empty() => Some(Self::Topic(v.to_string())),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// One active owner grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryGrant {
    pub id: i64,
    /// Ticket id of the reading task, or [`GRANT_EVERYONE`].
    pub grantee: String,
    pub scope: GrantScope,
    pub granted_ms: i64,
}

impl MemoryGrant {
    pub fn applies_to(&self, reader: &MemoryReader) -> bool {
        self.grantee == GRANT_EVERYONE || reader.task_id.as_deref() == Some(self.grantee.as_str())
    }
}

pub fn is_api_origin(origin: &str) -> bool {
    origin.starts_with("api:")
}

/// Origin of a chat turn from the brain label the router wrote on it
/// (`vivy_moe (...)`, `ENDOGENOUS_LOCAL_SYNTHESIS`, or `<provider or model> (...)`).
pub fn origin_from_upstream_label(label: &str) -> String {
    let l = label.trim();
    let lower = l.to_ascii_lowercase();
    if l.is_empty()
        || lower.starts_with("vivy")
        || lower.contains("local://")
        || lower.starts_with("endogenous")
    {
        return LEGACY_ORIGIN.to_string();
    }
    let provider = l.split(" (").next().unwrap_or(l).trim();
    format!("api:{provider}")
}

/// Decide one record. `origin`/`record_task_id` come from `dsh_memory_origin` (`None` = legacy);
/// `topic_text` is the record's searchable text; `grants` are the active grants.
pub fn may_read(
    reader: &MemoryReader,
    origin: Option<&str>,
    record_task_id: Option<&str>,
    topic_text: &str,
    grants: &[MemoryGrant],
) -> bool {
    if reader.reads_all() {
        return true;
    }
    let api_made = is_api_origin(origin.unwrap_or(LEGACY_ORIGIN));
    match (reader.task_id.as_deref(), record_task_id) {
        // A worker reads its own task's records, whoever wrote them.
        (Some(own), Some(rec)) if own == rec => return true,
        // A chat turn reads API-made chat records (no task).
        (None, None) if api_made => return true,
        _ => {}
    }
    let topic_lower = topic_text.to_lowercase();
    grants
        .iter()
        .filter(|g| g.applies_to(reader))
        .any(|g| match &g.scope {
            GrantScope::All => true,
            GrantScope::Task(t) => record_task_id == Some(t.as_str()),
            GrantScope::Topic(t) => topic_lower.contains(&t.to_lowercase()),
        })
}

/// True when a workspace-relative path points into memory: `memory/...` or a 2brain folder.
pub fn is_memory_path(rel_path: &str) -> bool {
    let norm = rel_path
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_ascii_lowercase();
    norm == "memory"
        || norm.starts_with("memory/")
        || norm.split('/').any(|seg| seg == "2brain")
}

/// Memory paths a shell command line names, each cut to start at its `memory` or `2brain`
/// segment (`cat memory/x`, `type .\memory\x`, `git show HEAD:memory/x`,
/// `D:\repo\memory\x` all give `memory/x`). Tokens split on whitespace, quotes, shell
/// operators, `:` and `=`. Obfuscated names (globs, variables, encodings) are not caught.
pub fn command_memory_refs(cmd: &str) -> Vec<String> {
    cmd.split(|c: char| {
        c.is_whitespace() || "'\"`;|&<>(),:=".contains(c)
    })
    .filter_map(|piece| {
        let norm = piece.replace('\\', "/").to_ascii_lowercase();
        let segs: Vec<&str> = norm.split('/').collect();
        let start = segs.iter().position(|s| *s == "memory" || *s == "2brain")?;
        Some(segs[start..].join("/"))
    })
    .collect()
}

/// Glob match of one path segment against a literal (`*`, `?`; `[` counts as a possible match).
fn glob_may_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|i| go(&p[1..], &t[i..])),
            Some('[') => true,
            Some('?') => !t.is_empty() && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(&p, &t)
}

/// Shell lines that could reach `memory/` without naming it: variable or command expansion,
/// a glob segment that can expand to `memory`, a whole-tree search with no scoped path, and
/// history readers (`git log -p`, `git show`, `git cat-file`) with no path scope. Returns the
/// reason, or `None` when the line looks scoped. Complements [`command_memory_refs`], which
/// only sees literal names.
pub fn command_memory_reach_risk(cmd: &str) -> Option<String> {
    let flat: String = cmd.chars().filter(|c| !"'\"^".contains(*c)).collect();
    if flat.contains('$') || flat.contains('`') || has_percent_variable(&flat) {
        return Some("bien hoac mo rong lenh trong duong dan".to_string());
    }
    if command_memory_refs(&flat) != command_memory_refs(cmd) {
        return Some("ten thu muc bi che bang dau nhay hoac ky tu thoat".to_string());
    }
    // Each sub-command of a chain (`a; b`, `a && b`, `a || b`, `a | b`, `a & b`) is checked on
    // its own: the first program of the line says nothing about the rest.
    flat.split(['\n', ';', '|', '&'])
        .filter(|part| !part.trim().is_empty())
        .find_map(sub_command_reach_risk)
}

/// `%NAME%` (cmd.exe variable): a pair of percent signs around a name. A lone `%` (printf
/// formats) is not a variable.
fn has_percent_variable(s: &str) -> bool {
    let parts: Vec<&str> = s.split('%').collect();
    parts.len() >= 3
        && parts[1..parts.len() - 1].iter().any(|p| {
            !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A path argument that does not keep a search inside named sub-folders: empty, `.`, a `..`
/// segment (climbs out, e.g. `src/..`), or an absolute path.
fn path_unscoped(p: &str) -> bool {
    let norm = p.replace('\\', "/");
    norm.is_empty()
        || norm.starts_with('/')
        || norm.get(1..2) == Some(":")
        || norm.split('/').all(|seg| seg.is_empty() || seg == ".")
        || norm.split('/').any(|seg| seg == "..")
}

fn sub_command_reach_risk(part: &str) -> Option<String> {
    let tokens: Vec<String> = part
        .split(|c: char| c.is_whitespace() || "<>(),".contains(c))
        .filter(|t| !t.is_empty())
        .map(|t| t.replace('\\', "/"))
        .collect();
    for t in &tokens {
        let path = t.rsplit(':').next().unwrap_or(t);
        for seg in path.split('/') {
            if seg.contains(['*', '?', '['])
                && (glob_may_match(seg, "memory") || glob_may_match(seg, "2brain"))
            {
                return Some(format!("ky tu thay the `{seg}` co the khop thu muc bo nho"));
            }
        }
    }
    let first = tokens.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let is_flag = |t: &str| t.starts_with('-') || (t.starts_with('/') && t.len() <= 3);
    let flags: Vec<String> = tokens.iter().skip(1).filter(|t| is_flag(t)).map(|t| t.to_ascii_lowercase()).collect();
    let positionals: Vec<&String> = tokens.iter().skip(1).filter(|t| !is_flag(t)).collect();
    let unscoped = |ps: &[&String]| ps.is_empty() || ps.iter().any(|p| path_unscoped(p));
    let recursive = flags.iter().any(|f| matches!(f.as_str(), "-r" | "-rn" | "-nr" | "-recurse" | "/s" | "-s" | "-ri" | "-ir"))
        || flags.iter().any(|f| f.starts_with("-r") && f.len() <= 4);
    match first.as_str() {
        "cd" | "pushd" | "chdir" | "set-location" | "sl" if positionals.iter().any(|p| path_unscoped(p)) => {
            Some("doi thu muc ra ngoai cay lam viec".to_string())
        }
        "rg" | "ag" | "ack" if positionals.len() < 2 || unscoped(&positionals[1..]) => {
            Some("tim kiem ca cay thu muc khong gioi han duong dan".to_string())
        }
        "grep" | "egrep" | "fgrep" | "findstr" if recursive && (positionals.len() < 2 || unscoped(&positionals[1..])) => {
            Some("tim kiem de quy khong gioi han duong dan".to_string())
        }
        "find" | "tree" if unscoped(&positionals) => Some("liet ke ca cay thu muc".to_string()),
        "get-childitem" | "gci" if recursive && unscoped(&positionals) => Some("liet ke ca cay thu muc".to_string()),
        "dir" | "ls" if recursive && unscoped(&positionals) => Some("liet ke de quy ca cay thu muc".to_string()),
        "git" => git_reach_risk(&tokens[1..]),
        _ => None,
    }
}

/// Git sub-commands that print tracked content (history included) without a path scope.
fn git_reach_risk(args: &[String]) -> Option<String> {
    // Skip global options before the sub-command: `-C <dir>`, `-c <k=v>`, `--git-dir=..`, ...
    let mut i = 0;
    while i < args.len() && args[i].starts_with('-') {
        let a = args[i].to_ascii_lowercase();
        if (a == "-c" || a == "--git-dir" || a == "--work-tree" || a == "--namespace") && i + 1 < args.len() {
            if (a == "--git-dir" || a == "--work-tree" || args[i] == "-C") && path_unscoped(&args[i + 1]) {
                return Some("git tro toi thu muc ngoai cay lam viec".to_string());
            }
            i += 2;
        } else {
            if let Some(v) = a.strip_prefix("--git-dir=").or_else(|| a.strip_prefix("--work-tree=")) {
                if path_unscoped(v) {
                    return Some("git tro toi thu muc ngoai cay lam viec".to_string());
                }
            }
            i += 1;
        }
    }
    let sub = args.get(i).map(|s| s.to_ascii_lowercase())?;
    let rest = &args[i + 1..];
    let dashdash = rest.iter().position(|t| t == "--");
    let scope: &[String] = dashdash.map(|d| &rest[d + 1..]).unwrap_or(&[]);
    let scoped = !scope.is_empty() && scope.iter().all(|p| !path_unscoped(p) && !is_memory_path(p));
    let before: &[String] = dashdash.map(|d| &rest[..d]).unwrap_or(rest);
    let flags: Vec<String> = before.iter().filter(|t| t.starts_with('-')).map(|t| t.to_ascii_lowercase()).collect();
    let revs = before.iter().filter(|t| !t.starts_with('-')).count();
    let summary_only = flags.iter().any(|f| {
        matches!(f.as_str(), "--stat" | "--name-only" | "--name-status" | "--oneline" | "-s" | "--shortstat" | "--quiet" | "--exit-code")
    }) && !flags.iter().any(|f| matches!(f.as_str(), "-p" | "-u" | "--patch"));
    match sub.as_str() {
        "cat-file" | "archive" | "grep" | "blame" | "bundle" | "format-patch" | "whatchanged" | "fast-export" => {
            Some(format!("`git {sub}` doc lich su khong gioi han duong dan"))
        }
        "show" | "log" if !(scoped || summary_only) => Some(format!("`git {sub}` in noi dung lich su khong gioi han duong dan")),
        // `git diff` alone compares the work tree with the index (the worker's own edits);
        // naming revisions prints committed content of every tracked folder.
        "diff" if revs > 0 && !(scoped || summary_only) => Some("`git diff <rev>` in noi dung lich su khong gioi han duong dan".to_string()),
        "stash" if rest.first().is_some_and(|t| t == "show") && !(scoped || summary_only) => {
            Some("`git stash show` in noi dung khong gioi han duong dan".to_string())
        }
        _ => None,
    }
}

/// File-tool decision for a memory path: allowed for Vivy, or for API with an `All` grant or a
/// topic grant mentioned in the path.
pub fn may_read_memory_file(reader: &MemoryReader, rel_path: &str, grants: &[MemoryGrant]) -> bool {
    if reader.reads_all() || !is_memory_path(rel_path) {
        return true;
    }
    let path_lower = rel_path.to_lowercase();
    grants
        .iter()
        .filter(|g| g.applies_to(reader))
        .any(|g| match &g.scope {
            GrantScope::All => true,
            GrantScope::Topic(t) => path_lower.contains(&t.to_lowercase()),
            GrantScope::Task(_) => false,
        })
}

/// Owner HTTP surface for grants, answered from the DSH store at `sqlite_path`:
/// - `GET /api/v1/memory/grants`
/// - `POST /api/v1/memory/grants` `{grantee?: "*" | ticket id, kind: task|topic|all, value?}`
/// - `POST /api/v1/memory/grants/revoke` `{id}`
///
/// Returns `None` for other routes.
pub fn handle_grants_http(
    first_line: &str,
    body: &str,
    sqlite_path: &std::path::Path,
) -> Option<(&'static str, String)> {
    let is_get = first_line.starts_with("GET /api/v1/memory/grants");
    let is_revoke = first_line.starts_with("POST /api/v1/memory/grants/revoke");
    let is_add = !is_revoke && first_line.starts_with("POST /api/v1/memory/grants");
    if !(is_get || is_revoke || is_add) {
        return None;
    }
    const BAD: &str = "HTTP/1.1 400 Bad Request";
    const FAIL: &str = "HTTP/1.1 500 Internal Server Error";
    const OK: &str = "HTTP/1.1 200 OK";
    let err = |status: &'static str, e: &str| {
        Some((status, serde_json::json!({"status": "error", "error": e}).to_string()))
    };
    let store = match crate::dsh_store::DshDomainStore::open(sqlite_path) {
        Ok(s) => s,
        Err(e) => return err(FAIL, &e),
    };
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|_| serde_json::json!({}));
    let now = crate::dsh_store::now_epoch_ms();
    if is_revoke {
        let Some(id) = v.get("id").and_then(|x| x.as_i64()) else {
            return err(BAD, "thiếu id");
        };
        return match store.revoke_memory_grant(id, now) {
            Ok(revoked) => Some((OK, serde_json::json!({"status": "ok", "revoked": revoked}).to_string())),
            Err(e) => err(FAIL, &e),
        };
    }
    if is_add {
        let kind = v.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        let value = v.get("value").and_then(|x| x.as_str()).unwrap_or("");
        let grantee = v
            .get("grantee")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .unwrap_or(GRANT_EVERYONE);
        let Some(scope) = GrantScope::from_parts(kind, value) else {
            return err(BAD, "kind phải là task | topic | all (task/topic cần value)");
        };
        return match store.add_memory_grant(grantee, &scope, now) {
            Ok(id) => Some((OK, serde_json::json!({"status": "ok", "id": id}).to_string())),
            Err(e) => err(FAIL, &e),
        };
    }
    match store.active_memory_grants() {
        Ok(g) => Some((OK, serde_json::json!({"status": "ok", "grants": g}).to_string())),
        Err(e) => err(FAIL, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(grantee: &str, scope: GrantScope) -> MemoryGrant {
        MemoryGrant {
            id: 1,
            grantee: grantee.to_string(),
            scope,
            granted_ms: 0,
        }
    }

    #[test]
    fn vivy_reads_all_and_api_reads_only_its_own_task_without_grants() {
        let api = MemoryReader::api(Some("TKT_1"));
        assert!(may_read(&MemoryReader::vivy(), None, None, "", &[]));
        assert!(may_read(&MemoryReader::vivy(), Some("human"), None, "", &[]));
        // D2: no shared api:* zone; another task's record stays closed, same provider or not.
        assert!(!may_read(&api, Some("api:qwen-dashscope"), Some("TKT_9"), "", &[]));
        assert!(!may_read(&api, Some("api:qwen-dashscope"), None, "", &[]), "worker does not read chat");
        assert!(may_read(&api, Some("api:qwen-dashscope"), Some("TKT_1"), "", &[]));
        assert!(may_read(&api, Some("vivy"), Some("TKT_1"), "", &[]), "own task, any writer");
        let chat = MemoryReader::api(None);
        assert!(may_read(&chat, Some("api:gemini"), None, "", &[]), "chat zone");
        assert!(!may_read(&chat, Some("api:gemini"), Some("TKT_9"), "", &[]), "chat does not read tasks");
        assert!(!may_read(&chat, None, None, "", &[]));
        assert!(!may_read(&api, None, None, "legacy", &[]), "legacy counts as vivy");
        assert!(!may_read(&api, Some("vivy"), None, "", &[]));
        assert!(!may_read(&api, Some("human"), None, "", &[]));
    }

    #[test]
    fn grants_open_by_task_topic_or_all_and_only_for_their_grantee() {
        let api = MemoryReader::api(Some("TKT_1"));
        let other = MemoryReader::api(Some("TKT_2"));
        let by_task = [grant("TKT_1", GrantScope::Task("TKT_OLD".into()))];
        assert!(may_read(&api, Some("vivy"), Some("TKT_OLD"), "", &by_task));
        assert!(!may_read(&api, Some("vivy"), Some("TKT_X"), "", &by_task));
        assert!(!may_read(&other, Some("vivy"), Some("TKT_OLD"), "", &by_task));

        let by_topic = [grant("*", GrantScope::Topic("WAL".into()))];
        assert!(may_read(&other, Some("vivy"), None, "sqlite wal tuning", &by_topic));
        assert!(!may_read(&other, Some("vivy"), None, "khác", &by_topic));

        let all = [grant("*", GrantScope::All)];
        assert!(may_read(&MemoryReader::api(None), None, None, "", &all));
    }

    #[test]
    fn upstream_labels_map_to_origins() {
        assert_eq!(origin_from_upstream_label("vivy_moe (local://vivy1-native)"), "vivy");
        assert_eq!(origin_from_upstream_label("ENDOGENOUS_LOCAL_SYNTHESIS"), "vivy");
        assert_eq!(origin_from_upstream_label(""), "vivy");
        assert_eq!(
            origin_from_upstream_label("qwen-dashscope (qwen-max)"),
            "api:qwen-dashscope"
        );
        assert_eq!(origin_from_upstream_label("gemini-2.5-pro"), "api:gemini-2.5-pro");
    }

    #[test]
    fn memory_file_paths_need_all_or_matching_topic_grant_for_api() {
        let api = MemoryReader::api(None);
        assert!(is_memory_path("memory/human_compiled_db/OPC_COMPLETION_LOG.md"));
        assert!(is_memory_path(".\\memory\\dsh_state.sqlite3"));
        assert!(is_memory_path("notes/2brain/x.md"));
        assert!(!is_memory_path("src/memory_gate.rs"));
        assert!(may_read_memory_file(&api, "src/lib.rs", &[]));
        assert!(!may_read_memory_file(&api, "memory/human_compiled_db/x.md", &[]));
        assert!(may_read_memory_file(&MemoryReader::vivy(), "memory/x.md", &[]));
        let topic = [grant("*", GrantScope::Topic("human_compiled_db".into()))];
        assert!(may_read_memory_file(&api, "memory/human_compiled_db/x.md", &topic));
        assert!(!may_read_memory_file(&api, "memory/dreaming_queue/d.json", &topic));
        let task_only = [grant("*", GrantScope::Task("TKT_1".into()))];
        assert!(!may_read_memory_file(&api, "memory/x.md", &task_only));
    }

    #[test]
    fn command_memory_refs_finds_memory_paths_in_shell_lines() {
        assert_eq!(command_memory_refs("cat memory/x"), vec!["memory/x"]);
        assert_eq!(command_memory_refs("type memory\\x"), vec!["memory/x"]);
        assert_eq!(command_memory_refs("git show HEAD:memory/x"), vec!["memory/x"]);
        assert_eq!(command_memory_refs("type \"D:\\repo\\Memory\\a.md\""), vec!["memory/a.md"]);
        assert_eq!(command_memory_refs("git log -p -- ./memory"), vec!["memory"]);
        assert_eq!(command_memory_refs("cat ../2brain/notes.md"), vec!["2brain/notes.md"]);
        assert!(command_memory_refs("cargo test memory_gate && cat src/memory_gate.rs").is_empty());
        assert!(command_memory_refs("echo ok").is_empty());
    }

    #[test]
    fn command_memory_reach_risk_catches_obfuscated_and_unscoped_reads() {
        for cmd in [
            "cat mem*/x", "cat m?mory/x", "cat */notes.md", "cat **/x", "ls *", "git add *",
            "cat \"m\"\"emory\"/x", "type m^emory\\x", "cat $M/x", "type %M%\\x", "cat `echo memory`/x",
            "rg secret", "rg -n secret .", "grep -r foo", "grep -rn foo .", "find .", "find", "dir /s", "ls -R",
            "git log -p", "git show HEAD", "git cat-file -p abc", "git grep foo", "git archive HEAD",
            "cd src && rg -n token ..", "echo x && git log -p", "cd src; rg secret", "git -C . log -p",
            "git diff HEAD~5", "rg secret src/..", "rg secret D:/repo", "cat 2br*/notes.md", "cd ../..",
            "git format-patch -3", "git stash show -p", "ls x | git log -p", "type %USERPROFILE%\\x",
        ] {
            assert!(command_memory_reach_risk(cmd).is_some(), "should deny: {cmd}");
        }
        for cmd in [
            "echo a2_ok", "cargo test --lib", "cargo clippy --all-targets -- -D warnings", "rg foo src", "grep -rn foo src/main.rs",
            "grep -n x src/main.rs", "find src -name '*.rs'", "git status", "git diff", "git add -A", "git commit -m fix",
            "git log --oneline", "git show --stat HEAD", "git log -p -- src/lib.rs", "cat *.toml", "ls src", "git add src/lib.rs",
            "cd src && cargo test", "cargo build && cargo test", "git diff", "git diff --stat HEAD~1", "printf '%d' 3",
            "git -C src status", "rg foo src | head -5",
        ] {
            assert_eq!(command_memory_reach_risk(cmd), None, "should allow: {cmd}");
        }
    }

    #[test]
    fn grants_http_add_list_revoke_round_trip() {
        let db = std::env::temp_dir().join(format!(
            "vivy_grants_http_{}.sqlite3",
            crate::dsh_store::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&db);
        assert!(handle_grants_http("GET /api/v1/other HTTP/1.1", "", &db).is_none());
        let (st, body) = handle_grants_http(
            "POST /api/v1/memory/grants HTTP/1.1",
            r#"{"kind":"topic","value":"WAL"}"#,
            &db,
        )
        .unwrap();
        assert!(st.contains("200"), "{body}");
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_i64()
            .unwrap();
        let (st, _) = handle_grants_http("POST /api/v1/memory/grants HTTP/1.1", r#"{"kind":"task"}"#, &db).unwrap();
        assert!(st.contains("400"), "task grant needs a value");
        let (_, list) = handle_grants_http("GET /api/v1/memory/grants HTTP/1.1", "", &db).unwrap();
        assert!(list.contains("\"WAL\"") && list.contains("\"grantee\":\"*\""), "{list}");
        let (_, rev) = handle_grants_http(
            "POST /api/v1/memory/grants/revoke HTTP/1.1",
            &format!(r#"{{"id":{id}}}"#),
            &db,
        )
        .unwrap();
        assert!(rev.contains("\"revoked\":true"), "{rev}");
        let (_, list) = handle_grants_http("GET /api/v1/memory/grants HTTP/1.1", "", &db).unwrap();
        assert!(list.contains("\"grants\":[]"), "{list}");
        let _ = std::fs::remove_file(&db);
    }
}
