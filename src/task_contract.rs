//! Task contract: the structured brief Vivy hands a worker ticket.
//!
//! - A contract states the objective, what the worker must not do, which tools it may use,
//!   how the result is accepted, and its budget.
//! - The task id, the worker role and the memory scope are not repeated here: they are the
//!   ticket id, `AgentRoleMode` and `MemoryReader` + `memory_grants`.
//! - A contract is only stored after [`TaskContract::validate`] accepts it; any problem rejects
//!   the whole contract (fail closed). A contract read back from storage is plain data and must
//!   be validated again before use.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Longest objective accepted, in characters.
pub const MAX_OBJECTIVE_CHARS: usize = 2_000;
/// Most tool rounds a contract may ask for (the worker loop's default `max_tool_rounds`).
pub const MAX_CONTRACT_STEPS: u32 = 32;

/// One acceptance criterion; `verify_cmd`, when present, is a command whose exit code 0 proves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptanceCheck {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_cmd: Option<String>,
}

/// Budget of one task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskBudget {
    pub max_steps: u32,
    pub max_tokens: u64,
}

/// Unknown fields are rejected so a misspelt `negative_scope` cannot silently drop restrictions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskContract {
    pub objective: String,
    #[serde(default)]
    pub negative_scope: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub acceptance: Vec<AcceptanceCheck>,
    pub budget: TaskBudget,
}

/// Why a contract was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractIssue {
    EmptyObjective,
    ObjectiveTooLong { chars: usize },
    EmptyNegativeScopeItem,
    NoAcceptance,
    EmptyAcceptanceText,
    EmptyVerifyCmd,
    TrivialVerifyCmd,
    NoTools,
    DuplicateTool(String),
    UnknownTool(String),
    ZeroSteps,
    TooManySteps { max_steps: u32 },
    ZeroTokens,
    TooManyTokens { max_tokens: u64, cap: u64 },
}

impl ContractIssue {
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptyObjective => "EMPTY_OBJECTIVE",
            Self::ObjectiveTooLong { .. } => "OBJECTIVE_TOO_LONG",
            Self::EmptyNegativeScopeItem => "EMPTY_NEGATIVE_SCOPE_ITEM",
            Self::NoAcceptance => "NO_ACCEPTANCE",
            Self::EmptyAcceptanceText => "EMPTY_ACCEPTANCE_TEXT",
            Self::EmptyVerifyCmd => "EMPTY_VERIFY_CMD",
            Self::TrivialVerifyCmd => "TRIVIAL_VERIFY_CMD",
            Self::NoTools => "NO_TOOLS",
            Self::DuplicateTool(_) => "DUPLICATE_TOOL",
            Self::UnknownTool(_) => "UNKNOWN_TOOL",
            Self::ZeroSteps => "ZERO_STEPS",
            Self::TooManySteps { .. } => "TOO_MANY_STEPS",
            Self::ZeroTokens => "ZERO_TOKENS",
            Self::TooManyTokens { .. } => "TOO_MANY_TOKENS",
        }
    }
}

/// A contract that passed [`TaskContract::validate`]. Only that function builds one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedContract(TaskContract);

impl ValidatedContract {
    pub fn contract(&self) -> &TaskContract {
        &self.0
    }

    pub fn into_inner(self) -> TaskContract {
        self.0
    }

    /// Tool rounds the worker may run: the contract's `max_steps`, never above `loop_rounds`.
    pub fn max_rounds(&self, loop_rounds: usize) -> usize {
        loop_rounds.min(self.0.budget.max_steps as usize).max(1)
    }

    /// Token ceiling for the run: the contract's `max_tokens`, never above `policy_cap`.
    pub fn token_cap(&self, policy_cap: u64) -> u64 {
        policy_cap.min(self.0.budget.max_tokens)
    }

    /// System prompt section with the objective, the negative scope and the acceptance checks.
    pub fn prompt_clause(&self) -> String {
        let c = &self.0;
        // The tool list is not repeated here: the schema the model sees is already filtered to
        // `allowed_tools`, and a call outside it is refused.
        let mut out = format!(
            "

[TASK CONTRACT]
Objective: {}
",
            c.objective.trim()
        );
        if !c.negative_scope.is_empty() {
            out.push_str("Do NOT:
");
            for item in &c.negative_scope {
                out.push_str(&format!("- {}
", item.trim()));
            }
        }
        out.push_str("Acceptance (all must hold before you report done):
");
        for a in &c.acceptance {
            match a.verify_cmd.as_deref() {
                Some(cmd) => out.push_str(&format!("- {} (check: `{}`)
", a.text.trim(), cmd.trim())),
                None => out.push_str(&format!("- {}
", a.text.trim())),
            }
        }
        out.push_str(&format!(
            "Budget: at most {} tool rounds and {} tokens.",
            c.budget.max_steps, c.budget.max_tokens
        ));
        out
    }
}

/// The contract a worker must obey for a ticket. A stored contract is validated again against
/// the current tool schema and policy: `Ok(None)` without a contract, `Err` when the stored one
/// no longer passes (the worker must not run it).
pub fn contract_for_run(
    stored: Option<&TaskContract>,
    policy: &crate::brain_router::BrainPolicy,
) -> Result<Option<ValidatedContract>, Vec<ContractIssue>> {
    stored
        .map(|c| c.clone().validate_for_worker(policy))
        .transpose()
}

/// True when `s` has no visible content: only whitespace, control or zero-width characters.
fn is_blank(s: &str) -> bool {
    s.chars().all(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
    })
}

/// True when a `verify_cmd` proves nothing: it cannot fail (`true`, `exit 0`, `echo ...`, `:`,
/// `rem`), has no argument at all, or masks a failure (`... || true`, `...; exit 0`). A check that
/// cannot fail would turn every ticket into a first-pass success.
pub fn is_trivial_verify_cmd(cmd: &str) -> bool {
    let c = unwrap_shell_wrappers(&cmd.trim().to_lowercase());
    if c.is_empty() {
        return true;
    }
    // `x || <always ok>`: the fallback hides any failure of `x`.
    if c.split("||").skip(1).any(always_succeeds) {
        return true;
    }
    // `x; <always ok>` or cmd.exe `x & <always ok>`: the last command sets the exit code.
    let seq: Vec<String> = c
        .replace("&&", "\u{1}")
        .split([';', '&', '\n'])
        .map(|p| p.replace('\u{1}', "&&"))
        .filter(|p| !p.trim().is_empty())
        .collect();
    if seq.len() > 1 && seq.last().is_some_and(|p| always_succeeds(p)) {
        return true;
    }
    // `a && b`: trivial only when every step is (`cd src && cargo test` is a real check).
    c.split("&&")
        .all(|piece| trivial_single(piece.split(['|', ';', '&']).next().unwrap_or("")))
}

/// Strip wrappers that only start another shell around the real command: `cmd /c ...`,
/// `bash -c "..."`, `pwsh -command ...`, outer parentheses and quotes.
fn unwrap_shell_wrappers(s: &str) -> String {
    let mut cur = s.trim().to_string();
    loop {
        let before = cur.clone();
        if cur.len() >= 2 && cur.starts_with('(') && cur.ends_with(')') {
            cur = cur[1..cur.len() - 1].trim().to_string();
        }
        if cur.len() >= 2
            && ((cur.starts_with('"') && cur.ends_with('"')) || (cur.starts_with('\'') && cur.ends_with('\'')))
        {
            cur = cur[1..cur.len() - 1].trim().to_string();
        }
        for prefix in [
            "cmd /c ", "cmd.exe /c ", "cmd /k ", "cmd.exe /k ", "bash -c ", "sh -c ", "zsh -c ",
            "pwsh -c ", "pwsh -command ", "powershell -c ", "powershell -command ", "powershell.exe -command ",
        ] {
            if let Some(rest) = cur.strip_prefix(prefix) {
                cur = rest.trim().to_string();
                break;
            }
        }
        if cur == before {
            return cur;
        }
    }
}

/// A command whose exit code is always 0 (or proves nothing).
fn always_succeeds(p: &str) -> bool {
    trivial_single(&unwrap_shell_wrappers(p))
}

fn trivial_single(p: &str) -> bool {
    let p = unwrap_shell_wrappers(p);
    let mut tokens = p.split_whitespace();
    let first = tokens.next().unwrap_or("");
    let first = first.rsplit(|ch| ch == '/' || ch == char::from(92u8)).next().unwrap_or(first);
    let first = first.strip_suffix(".exe").unwrap_or(first);
    if matches!(first, "" | "true" | "exit" | "echo" | ":" | "rem" | "write-output" | "write-host" | "pass" | "ver" | "cd") {
        return true;
    }
    let rest: Vec<&str> = tokens.collect();
    // `test 1 = 1`, `[ a == a ]`: only literals, no file test and no substitution.
    if matches!(first, "test" | "[" | "[[") {
        let file_test = rest.iter().any(|t| {
            matches!(*t, "-e" | "-f" | "-d" | "-s" | "-r" | "-w" | "-x" | "-l" | "-h" | "-p" | "-nt" | "-ot")
        });
        return !file_test && !p.contains('$');
    }
    rest.is_empty()
}

/// Names of the tools a worker can be given (from the worker tool schema, not a copied list).
pub fn worker_tool_names() -> Vec<String> {
    crate::agent_loop::build_endogenous_openai_tools_schema()
        .iter()
        .filter_map(|t| {
            t.get("function")
                .and_then(|f| f.get("name"))
                .and_then(|n| n.as_str())
                .map(str::to_string)
        })
        .collect()
}

impl TaskContract {
    /// Contract for a ticket opened from chat with a mechanical check. The objective is the
    /// ticket prompt (cut to the limit), the tools are all worker tools, and the single acceptance
    /// criterion is proven by `verify_cmd`. A trivial or empty command is rejected, never dropped.
    pub fn for_chat_ticket(
        prompt: &str,
        verify_cmd: &str,
        policy: &crate::brain_router::BrainPolicy,
    ) -> Result<ValidatedContract, Vec<ContractIssue>> {
        let objective: String = prompt.trim().chars().take(MAX_OBJECTIVE_CHARS).collect();
        TaskContract {
            objective,
            negative_scope: Vec::new(),
            allowed_tools: worker_tool_names(),
            acceptance: vec![AcceptanceCheck {
                text: "The check command exits with code 0.".to_string(),
                verify_cmd: Some(verify_cmd.trim().to_string()),
            }],
            budget: TaskBudget {
                max_steps: MAX_CONTRACT_STEPS,
                max_tokens: policy.token_cap_per_task,
            },
        }
        .validate_for_worker(policy)
    }

    /// Check every rule and return all problems found. `known_tools` are the tool names that
    /// exist; `token_cap` is the owner's token ceiling per task. Private: callers go through
    /// [`Self::validate_for_worker`], which takes both from the real tool schema and policy.
    fn validate(
        self,
        known_tools: &[String],
        token_cap: u64,
    ) -> Result<ValidatedContract, Vec<ContractIssue>> {
        let mut issues = Vec::new();

        // Length counts Unicode scalar values of the stored text, not graphemes.
        let objective_chars = self.objective.chars().count();
        if is_blank(&self.objective) {
            issues.push(ContractIssue::EmptyObjective);
        } else if objective_chars > MAX_OBJECTIVE_CHARS {
            issues.push(ContractIssue::ObjectiveTooLong {
                chars: objective_chars,
            });
        }

        if self.negative_scope.iter().any(|s| is_blank(s)) {
            issues.push(ContractIssue::EmptyNegativeScopeItem);
        }

        if self.acceptance.is_empty() {
            issues.push(ContractIssue::NoAcceptance);
        }
        if self.acceptance.iter().any(|a| is_blank(&a.text)) {
            issues.push(ContractIssue::EmptyAcceptanceText);
        }
        if self
            .acceptance
            .iter()
            .any(|a| a.verify_cmd.as_deref().is_some_and(is_blank))
        {
            issues.push(ContractIssue::EmptyVerifyCmd);
        }
        if self
            .acceptance
            .iter()
            .filter_map(|a| a.verify_cmd.as_deref())
            .any(|c| !is_blank(c) && is_trivial_verify_cmd(c))
        {
            issues.push(ContractIssue::TrivialVerifyCmd);
        }

        if self.allowed_tools.is_empty() {
            issues.push(ContractIssue::NoTools);
        }
        let mut seen = BTreeSet::new();
        for tool in &self.allowed_tools {
            if !seen.insert(tool.as_str()) {
                issues.push(ContractIssue::DuplicateTool(tool.clone()));
            } else if !known_tools.iter().any(|k| k == tool) {
                issues.push(ContractIssue::UnknownTool(tool.clone()));
            }
        }

        if self.budget.max_steps == 0 {
            issues.push(ContractIssue::ZeroSteps);
        } else if self.budget.max_steps > MAX_CONTRACT_STEPS {
            issues.push(ContractIssue::TooManySteps {
                max_steps: self.budget.max_steps,
            });
        }
        if self.budget.max_tokens == 0 {
            issues.push(ContractIssue::ZeroTokens);
        } else if self.budget.max_tokens > token_cap {
            issues.push(ContractIssue::TooManyTokens {
                max_tokens: self.budget.max_tokens,
                cap: token_cap,
            });
        }

        if issues.is_empty() {
            Ok(ValidatedContract(self))
        } else {
            Err(issues)
        }
    }

    /// Validate against the worker tool schema and the owner's token ceiling per task.
    pub fn validate_for_worker(
        self,
        policy: &crate::brain_router::BrainPolicy,
    ) -> Result<ValidatedContract, Vec<ContractIssue>> {
        self.validate(&worker_tool_names(), policy.token_cap_per_task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: u64 = 300_000;

    fn policy() -> crate::brain_router::BrainPolicy {
        crate::brain_router::BrainPolicy {
            token_cap_per_task: CAP,
            ..Default::default()
        }
    }

    fn good() -> TaskContract {
        TaskContract {
            objective: "Thêm kiểm tra rỗng cho hàm đọc cấu hình".to_string(),
            negative_scope: vec!["Không sửa file ngoài src/".to_string()],
            allowed_tools: vec![
                "read_workspace_file".to_string(),
                "patch_worktree_file".to_string(),
                "exec_worktree_cmd".to_string(),
            ],
            acceptance: vec![AcceptanceCheck {
                text: "Test mới chạy qua".to_string(),
                verify_cmd: Some("cargo test config_empty".to_string()),
            }],
            budget: TaskBudget {
                max_steps: 12,
                max_tokens: 24_000,
            },
        }
    }

    fn codes(c: TaskContract) -> Vec<&'static str> {
        c.validate_for_worker(&policy())
            .expect_err("must be rejected")
            .iter()
            .map(ContractIssue::code)
            .collect()
    }

    #[test]
    fn worker_tool_names_come_from_the_schema() {
        let names = worker_tool_names();
        assert!(names.iter().any(|n| n == "exec_worktree_cmd"));
        assert!(names.iter().any(|n| n == "read_workspace_file"));
    }

    #[test]
    fn valid_contract_passes_unchanged() {
        let v = good().validate_for_worker(&policy()).expect("valid");
        assert_eq!(v.contract(), &good());
        assert_eq!(v.into_inner(), good());
    }

    #[test]
    fn objective_rules() {
        let mut c = good();
        c.objective = "   ".to_string();
        assert_eq!(codes(c), vec!["EMPTY_OBJECTIVE"]);
        let mut c = good();
        c.objective = "x".repeat(MAX_OBJECTIVE_CHARS + 1);
        assert_eq!(codes(c), vec!["OBJECTIVE_TOO_LONG"]);
        let mut c = good();
        c.negative_scope.push(" ".to_string());
        assert_eq!(codes(c), vec!["EMPTY_NEGATIVE_SCOPE_ITEM"]);
        // Zero-width and control characters are not content.
        let mut c = good();
        c.objective = "\u{200B}\u{FEFF}\t".to_string();
        assert_eq!(codes(c), vec!["EMPTY_OBJECTIVE"]);
        // Multi-byte boundary: 2000 Vietnamese characters pass, 2001 fail.
        let mut c = good();
        c.objective = "ệ".repeat(MAX_OBJECTIVE_CHARS);
        assert!(c.validate_for_worker(&policy()).is_ok());
        let mut c = good();
        c.objective = "ệ".repeat(MAX_OBJECTIVE_CHARS + 1);
        assert_eq!(codes(c), vec!["OBJECTIVE_TOO_LONG"]);
        // Padding counts toward the cap: the stored text is what is measured.
        let mut c = good();
        c.objective = format!("{} ", "x".repeat(MAX_OBJECTIVE_CHARS));
        assert_eq!(codes(c), vec!["OBJECTIVE_TOO_LONG"]);
    }

    #[test]
    fn acceptance_rules() {
        let mut c = good();
        c.acceptance.clear();
        assert_eq!(codes(c), vec!["NO_ACCEPTANCE"]);
        let mut c = good();
        c.acceptance[0].text = String::new();
        assert_eq!(codes(c), vec!["EMPTY_ACCEPTANCE_TEXT"]);
        let mut c = good();
        c.acceptance[0].verify_cmd = Some("  ".to_string());
        assert_eq!(codes(c), vec!["EMPTY_VERIFY_CMD"]);
        let mut c = good();
        c.acceptance[0].verify_cmd = None;
        assert!(c.validate_for_worker(&policy()).is_ok());
    }

    #[test]
    fn tool_rules() {
        let mut c = good();
        c.allowed_tools.clear();
        assert_eq!(codes(c), vec!["NO_TOOLS"]);
        let mut c = good();
        c.allowed_tools.push("read_workspace_file".to_string());
        assert_eq!(codes(c), vec!["DUPLICATE_TOOL"]);
        let mut c = good();
        c.allowed_tools.push("delete_everything".to_string());
        assert_eq!(codes(c), vec!["UNKNOWN_TOOL"]);
        let mut c = good();
        c.allowed_tools = vec!["nope".to_string(), "nope".to_string()];
        assert_eq!(codes(c), vec!["UNKNOWN_TOOL", "DUPLICATE_TOOL"]);
        // Router-only tool is not a worker tool.
        let mut c = good();
        c.allowed_tools.push("dsh_ticket_control".to_string());
        assert_eq!(codes(c), vec!["UNKNOWN_TOOL"]);
    }

    #[test]
    fn budget_rules() {
        let mut c = good();
        c.budget.max_steps = 0;
        assert_eq!(codes(c), vec!["ZERO_STEPS"]);
        let mut c = good();
        c.budget.max_steps = MAX_CONTRACT_STEPS + 1;
        assert_eq!(codes(c), vec!["TOO_MANY_STEPS"]);
        let mut c = good();
        c.budget.max_tokens = 0;
        assert_eq!(codes(c), vec!["ZERO_TOKENS"]);
        let mut c = good();
        c.budget.max_tokens = CAP + 1;
        assert_eq!(codes(c), vec!["TOO_MANY_TOKENS"]);
        let mut c = good();
        c.budget.max_tokens = CAP;
        c.budget.max_steps = MAX_CONTRACT_STEPS;
        assert!(c.validate_for_worker(&policy()).is_ok());
    }

    #[test]
    fn all_problems_are_reported_together() {
        let c = TaskContract {
            objective: String::new(),
            negative_scope: vec![],
            allowed_tools: vec![],
            acceptance: vec![],
            budget: TaskBudget {
                max_steps: 0,
                max_tokens: 0,
            },
        };
        assert_eq!(
            codes(c),
            vec![
                "EMPTY_OBJECTIVE",
                "NO_ACCEPTANCE",
                "NO_TOOLS",
                "ZERO_STEPS",
                "ZERO_TOKENS"
            ]
        );
    }

    #[test]
    fn json_round_trip_and_optional_fields() {
        let json = serde_json::to_string(&good()).unwrap();
        let back: TaskContract = serde_json::from_str(&json).unwrap();
        assert_eq!(back, good());
        let minimal: TaskContract = serde_json::from_str(
            r#"{"objective":"o","allowed_tools":["web_search"],
                "acceptance":[{"text":"t"}],"budget":{"max_steps":1,"max_tokens":1}}"#,
        )
        .unwrap();
        assert!(minimal.negative_scope.is_empty());
        assert_eq!(minimal.acceptance[0].verify_cmd, None);
    }

    #[test]
    fn misspelt_fields_are_rejected_not_dropped() {
        let base = r#""objective":"o","allowed_tools":["web_search"],
            "acceptance":[{"text":"t"}],"budget":{"max_steps":1,"max_tokens":1}"#;
        let bad_contract = format!(r#"{{{base},"negative_scop":["x"]}}"#);
        assert!(serde_json::from_str::<TaskContract>(&bad_contract).is_err());
        let bad_check = r#"{"text":"t","verify_command":"x"}"#;
        assert!(serde_json::from_str::<AcceptanceCheck>(bad_check).is_err());
        let bad_budget = r#"{"max_steps":1,"max_tokens":1,"max_cost":5}"#;
        assert!(serde_json::from_str::<TaskBudget>(bad_budget).is_err());
    }

    /// Step 2: run limits take the lower of contract and loop/policy; a stored contract is
    /// validated again, and the prompt clause carries scope and checks.
    #[test]
    fn test_contract_run_limits_prompt_and_revalidation() {
        let c = TaskContract {
            objective: "Fix the inbox test".to_string(),
            negative_scope: vec!["No edits outside src/runtime/".to_string()],
            allowed_tools: vec!["read_workspace_file".to_string()],
            acceptance: vec![AcceptanceCheck {
                text: "inbox test passes".to_string(),
                verify_cmd: Some("cargo test inbox".to_string()),
            }],
            budget: TaskBudget { max_steps: 12, max_tokens: 24_000 },
        };
        let v = contract_for_run(Some(&c), &policy()).unwrap().unwrap();
        assert_eq!(v.max_rounds(32), 12);
        assert_eq!(v.max_rounds(8), 8);
        assert_eq!(v.token_cap(CAP), 24_000);
        assert_eq!(v.token_cap(10_000), 10_000);
        let clause = v.prompt_clause();
        assert!(clause.contains("Objective: Fix the inbox test"));
        assert!(clause.contains("- No edits outside src/runtime/"));
        assert!(clause.contains("(check: `cargo test inbox`)"));

        assert_eq!(contract_for_run(None, &policy()).unwrap(), None);
        let low = crate::brain_router::BrainPolicy {
            token_cap_per_task: 1_000,
            ..Default::default()
        };
        let issues = contract_for_run(Some(&c), &low).unwrap_err();
        assert_eq!(issues[0].code(), "TOO_MANY_TOKENS");
    }

    #[test]
    fn trivial_verify_commands_are_rejected_and_real_ones_pass() {
        for bad in [
            "true", "exit 0", "echo ok", ":", "rem", "TRUE", "  exit  0 ", "cargo", "ls", "cargo test || true",
            "cargo test; exit 0", "echo done && true", "/bin/true", "Write-Output ok",
            "cmd /c exit 0", "bash -c true", "sh -c \"exit 0\"", "(exit 0)", "cargo test & exit 0",
            "foo || exit /b 0", "test 1 = 1", "[ a = a ]", "pwsh -command Write-Output ok", "cargo test || cmd /c exit 0",
        ] {
            assert!(is_trivial_verify_cmd(bad), "should be trivial: {bad:?}");
        }
        for good in [
            "cargo test config", "test -f contract_note.txt", "git hash-object fpy_probe.txt", "python -m pytest tests",
            "findstr /x a3-ok a3_check.txt", "cmd /c findstr /x ok a.txt", "cd src && cargo test",
            "test \"$(git hash-object a.txt)\" = abc123",
        ] {
            assert!(!is_trivial_verify_cmd(good), "should be real: {good:?}");
        }
    }

    #[test]
    fn chat_ticket_contract_needs_a_real_check_and_never_drops_it_silently() {
        let policy = policy();
        let ok = TaskContract::for_chat_ticket("Write fpy_probe.txt with FPY-OK", "cargo test inbox", &policy).unwrap();
        assert_eq!(ok.contract().acceptance[0].verify_cmd.as_deref(), Some("cargo test inbox"));
        assert_eq!(ok.contract().budget.max_steps, MAX_CONTRACT_STEPS);
        let err = TaskContract::for_chat_ticket("x", "exit 0", &policy).unwrap_err();
        assert!(err.iter().any(|i| i.code() == "TRIVIAL_VERIFY_CMD"));
        let err = TaskContract::for_chat_ticket("x", "   ", &policy).unwrap_err();
        assert!(err.iter().any(|i| i.code() == "EMPTY_VERIFY_CMD"));
        // A very long prompt is cut to the objective limit, not rejected.
        let long = "a".repeat(MAX_OBJECTIVE_CHARS + 500);
        let c = TaskContract::for_chat_ticket(&long, "cargo test inbox", &policy).unwrap();
        assert_eq!(c.contract().objective.chars().count(), MAX_OBJECTIVE_CHARS);
    }

}
