//! Chính sách hook ECC, port bằng rust-anything từ `policy.js` (trích nguyên văn từ
//! `config-protection.js`, `doc-file-warning.js`, `pre-bash-git-push-reminder.js`).
//! Cổng rust-anything: 123/123 ca ghi từ bản JS gốc khớp, gate PASS. Bộ ca nằm ở
//! `tests/fixtures/policy_cases.jsonl`, phát lại bởi `tests/replay_policy.rs`.
//!
//! Original note — the Rust port of `policy.js` (ECC hook policies: config-protection, doc-file-warning,
//! git-push-reminder). JS regex semantics kept: `/i` folds ASCII only (`(?i-u)`), and `\s` is the
//! ECMAScript whitespace set, spelled out because the `regex` crate's Unicode `\s` differs.

#![forbid(unsafe_code)]

use regex::Regex;
use std::sync::LazyLock;

const PROTECTED: &str = ".eslintrc .eslintrc.js .eslintrc.cjs .eslintrc.json .eslintrc.yml .eslintrc.yaml \
eslint.config.js eslint.config.mjs eslint.config.cjs eslint.config.ts eslint.config.mts eslint.config.cts \
.prettierrc .prettierrc.js .prettierrc.cjs .prettierrc.json .prettierrc.yml .prettierrc.yaml \
prettier.config.js prettier.config.cjs prettier.config.mjs biome.json biome.jsonc .biome.json .biome.jsonc \
.ruff.toml ruff.toml .shellcheckrc .stylelintrc .stylelintrc.json .stylelintrc.yml .stylelintrc.yaml \
.stylelintrc.js .stylelintrc.cjs .stylelintrc.mjs stylelint.config.js stylelint.config.cjs stylelint.config.mjs \
stylelint.config.ts stylelint.config.mts stylelint.config.cts .markdownlint.json .markdownlint.jsonc \
.markdownlint.yaml .markdownlint.yml .markdownlint.cjs .markdownlint.mjs .markdownlintrc \
.markdownlint-cli2.jsonc .markdownlint-cli2.yaml .markdownlint-cli2.cjs .markdownlint-cli2.mjs \
.eslintignore .prettierignore .stylelintignore .markdownlintignore";

const JS_S: &str = r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

fn re(p: &str) -> Regex {
    // INFALLIBLE: every pattern is a compile-time constant exercised by the recorded cases.
    Regex::new(p).unwrap_or_else(|e| unreachable!("{e}"))
}

static P1: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?i-u:(eslint|prettier|stylelint|commitlint|oxlint)\.config(\.[A-Za-z0-9_-]+)*\.(js|mjs|cjs|ts|mts|cts))$",
    )
});
static P2: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?i-u:\.(eslintrc|prettierrc|stylelintrc|markdownlintrc)(\.[A-Za-z0-9_-]+)*\.(js|cjs|mjs|ts|mts|cts|json|jsonc|json5|yml|yaml|toml))$",
    )
});
static ADHOC: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(NOTES|TODO|SCRATCH|TEMP|DRAFT|BRAINSTORM|SPIKE|DEBUG|WIP)\.(md|txt)$"));
static STRUCTURED: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(^|/)(docs|\.claude|\.github|commands|skills|benchmarks|templates|\.history|memory)/")
});
static GIT_PUSH: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?:^|[^A-Za-z0-9_])git{JS_S}+push(?:$|[^A-Za-z0-9_])"
    ))
});

/// Node `path.posix.basename(p)`.
#[must_use]
pub fn posix_basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rfind('/').map_or(t, |i| &t[i + 1..])
}

/// Pure-string form used by the Vivy-OPC organ.
#[must_use]
pub fn protected_config_name(file_path: &str) -> bool {
    let base = posix_basename(file_path);
    let lower = base.to_lowercase();
    PROTECTED.split(' ').any(|n| n == base || n == lower) || P1.is_match(base) || P2.is_match(base)
}

/// Pure-string form used by the Vivy-OPC organ.
#[must_use]
pub fn suspicious_doc_name(file_path: &str) -> bool {
    let normalized = file_path.replace('\\', "/");
    ADHOC.is_match(posix_basename(&normalized)) && !STRUCTURED.is_match(&normalized)
}

/// `/\bgit\s+push\b/.test(cmd)`.
#[must_use]
pub fn git_push_text(cmd: &str) -> bool {
    GIT_PUSH.is_match(cmd)
}
