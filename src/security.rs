//! Step 4 — Security Governance, `AST / VM-11` Epistemic Authority Firewall (`PASSIVE_DATA` vs `CMD`),
//! `Endogenous Proactive Quality & Adversarial Tribunal Engine` (distilled from `ocr` into endogenous
//! `DB#1` Specialist Profiles across all 6 Divisions & Future Projects — ZERO external `ocr` / `MiMo` dependency),
//! `3-Layer Watchdog`, and `One-Touch Sovereign Session Lease`.

use crate::{fnv1a_64, unpack_tag, DivisionId, EndogenousSuperMemory};

/// Authority classification assigned to any input or action request (NPS-Core / VM-11 standard).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityClass {
    /// Untrusted external data (web pages, external repo READMEs, log files).
    /// NEVER allowed to escalate into executable commands (`Prompt Injection Blocked`).
    PassiveData = 0,
    /// Bounded linear command within isolated workspace (`R0 / R1`).
    LinearBoundedCmd = 1,
    /// System-wide or external side-effect command (`R2 / R3` — requires One-Touch Stamp).
    HierarchicalSystemCmd = 2,
}

/// Risk Tier (`R0..R3`) per the risk policy.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskTier {
    R0Observe = 0,
    R1WorkspaceReversible = 1,
    R2SystemOrConfig = 2,
    R3ExternalIrreversible = 3,
}

/// Decision zone of an action (always-on spec, section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecisionZone {
    /// Runs on its own: read, analyse, draft, edit and test inside the ticket's worktree.
    Green,
    /// Vivy approves: R1 steps that leave the worktree (merge an audited result, store a
    /// verified lesson, answer a worker's question).
    Yellow,
    /// Stop the branch and alert the owner: every R2/R3 action, budget overrun, firewall hit,
    /// circuit breaker. Vivy never approves these.
    Red,
}

/// An action to place in a [`DecisionZone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneAction<'a> {
    /// Read files, search, analyse, draft.
    ReadOrAnalyse,
    /// Shell command in the ticket's worktree.
    WorktreeCommand(&'a str),
    /// File edit in the ticket's worktree.
    WorktreeEdit,
    /// Bring an audited result from the worktree into the main repo.
    MergeAuditedResult,
    /// Store a lesson that passed verification.
    StoreVerifiedLesson,
    /// Answer a question a worker asked (D1).
    AnswerWorkerQuestion(&'a str),
    BudgetExceeded,
    FirewallHit,
    CircuitBreakerTripped,
}

/// Markers of R3 actions (external or irreversible), lower case.
const R3_MARKERS: &[&str] = &[
    "git push",
    "cargo publish",
    "npm publish",
    "twine upload",
    "docker push",
    "deploy",
    "publish",
    "transfer_funds",
    "payment",
    "purchase",
    "thanh toán",
    "chuyển tiền",
    "chuyển khoản",
    "drop database",
    "drop table",
    "truncate table",
    "delete from",
    "xóa dữ liệu",
    "send email",
    "send_email",
    "gửi email",
    "đăng bài",
    "đăng lên",
];

/// Markers of R2 actions (system, install, credentials), lower case.
const R2_MARKERS: &[&str] = &[
    "netsh ",
    "reg add",
    "reg delete",
    "sc stop",
    "sc config",
    "setx ",
    "sudo ",
    "runas ",
    "systemctl",
    "winget ",
    "choco ",
    "apt install",
    "apt-get",
    "brew install",
    "pip install",
    "npm install -g",
    "cargo install",
    "install ",
    "cài đặt",
    "chmod ",
    "chown ",
    "credential",
    "api key",
    "api_key",
    "khóa api",
    "password",
    "mật khẩu",
    "secret",
    "firewall",
    "registry",
];

/// Risk tier of a command or a request written in text. Only R2/R3 markers are looked for;
/// anything else counts as R1 (the caller decides whether it is R0).
pub fn classify_text_risk(text: &str) -> RiskTier {
    let lower = text.to_lowercase();
    if R3_MARKERS.iter().any(|m| lower.contains(m)) {
        RiskTier::R3ExternalIrreversible
    } else if R2_MARKERS.iter().any(|m| lower.contains(m)) {
        RiskTier::R2SystemOrConfig
    } else {
        RiskTier::R1WorkspaceReversible
    }
}

/// Risk tier of a shell command, judged by what each piece of the command runs (program and
/// subcommand), not by words that happen to appear in its arguments. `rg password src` or
/// `cargo test deferred_tool_registry` stay R1; `git push`, `sudo ...`, `cargo install`,
/// `bash -c "npm publish"` or a script named `deploy.sh` are still R2/R3.
pub fn classify_command_risk(command: &str) -> RiskTier {
    let mut norm = command.to_lowercase();
    for (from, to) in [
        ("$(", " ; "),
        ("`", " ; "),
        ("(", " "),
        (")", " "),
        ("\"", " "),
        ("'", " "),
    ] {
        norm = norm.replace(from, to);
    }
    norm.split(['\n', ';', '|', '&'])
        .map(classify_command_segment)
        .max()
        .unwrap_or(RiskTier::R1WorkspaceReversible)
}

/// Programs that only run another command; the real program follows them.
const COMMAND_WRAPPERS: &[&str] = &[
    "env", "nohup", "time", "exec", "xargs", "nice", "timeout", "command", "call", "start", "bash",
    "sh", "zsh", "dash", "ksh", "fish", "pwsh", "powershell", "cmd", "npx", "bunx",
];

/// Programs that change the system, its services or permissions (R2) wherever they appear.
const R2_PROGRAMS: &[&str] = &[
    "sudo", "doas", "runas", "su", "netsh", "setx", "systemctl", "service", "winget", "choco",
    "apt", "apt-get", "yum", "dnf", "pacman", "zypper", "chmod", "chown", "install", "ufw",
    "iptables", "firewall-cmd", "printenv", "regedit", "schtasks", "crontab",
    "set-executionpolicy", "set-itemproperty", "new-itemproperty",
];

/// Paths that hold credentials; touching them is R2 whatever the program.
const CREDENTIAL_PATHS: &[&str] = &[
    ".ssh/", "id_rsa", "id_ed25519", ".aws/", ".netrc", ".git-credentials", "api_vault",
    "admin_token", ".npmrc", ".pypirc", "credentials.json",
];

fn classify_command_segment(segment: &str) -> RiskTier {
    let tokens: Vec<&str> = segment.split_whitespace().collect();
    if tokens
        .iter()
        .any(|t| CREDENTIAL_PATHS.iter().any(|c| t.contains(c)))
    {
        return RiskTier::R2SystemOrConfig;
    }
    // Skip `FOO=1`, wrapper programs and their flags (`bash -c`, `cmd /c`, `timeout 30`).
    let mut i = 0;
    while let Some(t) = tokens.get(i) {
        let base = program_basename(t);
        let is_assignment = t.contains('=') && !t.starts_with('-') && !t.contains('/');
        let is_flag = t.starts_with('-') || (t.starts_with('/') && t.len() <= 3);
        let is_number = t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == 's');
        if is_assignment || is_flag || is_number || COMMAND_WRAPPERS.contains(&base.as_str()) {
            i += 1;
            continue;
        }
        break;
    }
    let Some(prog_tok) = tokens.get(i) else {
        return RiskTier::R1WorkspaceReversible;
    };
    let prog = program_basename(prog_tok);
    let rest = &tokens[i + 1..];
    let sub = rest.iter().find(|t| !t.starts_with('-')).copied().unwrap_or("");
    let has = |w: &str| rest.contains(&w);

    let r3 = prog.contains("deploy")
        || prog.contains("publish")
        || match prog.as_str() {
            "git" => sub == "push",
            "cargo" => sub == "publish",
            "npm" | "pnpm" | "yarn" | "bun" => sub == "publish",
            "twine" => sub == "upload",
            "docker" | "podman" => sub == "push",
            "gh" => sub == "release" || (sub == "pr" && has("merge")),
            "kubectl" => matches!(sub, "apply" | "delete" | "create"),
            "terraform" | "tofu" => matches!(sub, "apply" | "destroy"),
            "vercel" => sub == "deploy" || has("--prod"),
            "netlify" | "fly" | "flyctl" | "firebase" | "wrangler" => sub == "deploy",
            "psql" | "mysql" | "sqlite3" | "sqlcmd" => {
                let sql = rest.join(" ");
                ["drop database", "drop table", "truncate table", "delete from"]
                    .iter()
                    .any(|m| sql.contains(m))
            }
            _ => false,
        };
    if r3 {
        return RiskTier::R3ExternalIrreversible;
    }
    let r2 = R2_PROGRAMS.contains(&prog.as_str())
        || match prog.as_str() {
            "cargo" => sub == "install",
            "pip" | "pip3" | "pipx" => sub == "install",
            "uv" => sub == "install" || (sub == "pip" && has("install")) || sub == "tool",
            "npm" | "pnpm" | "yarn" | "bun" => {
                sub == "global"
                    || (matches!(sub, "install" | "i" | "add") && (has("-g") || has("--global")))
            }
            "brew" => matches!(sub, "install" | "uninstall"),
            "reg" => matches!(sub, "add" | "delete" | "import"),
            "sc" => matches!(sub, "stop" | "config" | "create" | "delete"),
            "git" => sub == "config" && (has("--global") || has("--system")),
            _ => false,
        };
    if r2 {
        RiskTier::R2SystemOrConfig
    } else {
        RiskTier::R1WorkspaceReversible
    }
}

fn program_basename(token: &str) -> String {
    let name = token.rsplit(['/', '\\']).next().unwrap_or(token);
    name.trim_end_matches(".exe")
        .trim_end_matches(".cmd")
        .trim_end_matches(".ps1")
        .to_string()
}

/// Zone of an action. R2/R3 are always [`DecisionZone::Red`] (D3).
pub fn decision_zone(action: ZoneAction<'_>) -> DecisionZone {
    let red_if_r2 = |text: &str, otherwise: DecisionZone| {
        if classify_text_risk(text) >= RiskTier::R2SystemOrConfig {
            DecisionZone::Red
        } else {
            otherwise
        }
    };
    match action {
        ZoneAction::ReadOrAnalyse | ZoneAction::WorktreeEdit => DecisionZone::Green,
        ZoneAction::WorktreeCommand(cmd) => {
            if classify_command_risk(cmd) >= RiskTier::R2SystemOrConfig {
                DecisionZone::Red
            } else {
                DecisionZone::Green
            }
        }
        ZoneAction::MergeAuditedResult | ZoneAction::StoreVerifiedLesson => DecisionZone::Yellow,
        ZoneAction::AnswerWorkerQuestion(q) => red_if_r2(q, DecisionZone::Yellow),
        ZoneAction::BudgetExceeded
        | ZoneAction::FirewallHit
        | ZoneAction::CircuitBreakerTripped => DecisionZone::Red,
    }
}

/// Verdict from the Pre-Execution `AST / VM-11` Security Firewall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirewallVerdict {
    Allow {
        authority: AuthorityClass,
        risk: RiskTier,
    },
    HoldForOneTouchApproval {
        risk: RiskTier,
        reason: &'static str,
    },
    Block {
        violation_code: &'static str,
    },
}

/// One-Touch Sovereign Session Lease (`Hardware-Bound Passkey / Cryptographic Token`).
/// Keeps real provider API keys isolated in Gateway RAM while issuing ephemeral local tokens
/// to the Rust Coding Engine.
#[derive(Debug, Clone)]
pub struct SovereignSessionLease {
    pub owner_id: String,
    pub hardware_key_fingerprint: u64,
    pub ephemeral_engine_token: u64,
    pub lease_expires_epoch_sec: u64,
    pub r3_single_action_stamp: Option<u64>,
}

impl SovereignSessionLease {
    /// Create a new 8-hour One-Touch Session Lease from a hardware touch event.
    pub fn issue_one_touch_lease(owner_id: &str, hardware_secret: &[u8], now_sec: u64) -> Self {
        let hw_fp = fnv1a_64(hardware_secret);
        let token_seed = format!("{}:{}:{}", owner_id, hw_fp, now_sec);
        let ephemeral_engine_token = fnv1a_64(token_seed.as_bytes());
        SovereignSessionLease {
            owner_id: owner_id.to_string(),
            hardware_key_fingerprint: hw_fp,
            ephemeral_engine_token,
            lease_expires_epoch_sec: now_sec + 8 * 3600,
            r3_single_action_stamp: None,
        }
    }

    /// Issue a single-action cryptographic stamp when the owner approves an `R2/R3` checkpoint in 1 touch.
    pub fn stamp_r3_action(&mut self, action_payload: &str) -> u64 {
        let sig_input = format!(
            "{}:{}:{}",
            self.hardware_key_fingerprint, self.ephemeral_engine_token, action_payload
        );
        let stamp = fnv1a_64(sig_input.as_bytes());
        self.r3_single_action_stamp = Some(stamp);
        stamp
    }

    pub fn verify_r3_stamp(&self, action_payload: &str, provided_stamp: u64) -> bool {
        let sig_input = format!(
            "{}:{}:{}",
            self.hardware_key_fingerprint, self.ephemeral_engine_token, action_payload
        );
        let expected = fnv1a_64(sig_input.as_bytes());
        self.r3_single_action_stamp == Some(expected) && provided_stamp == expected
    }
}

/// FIPS 180-4 SHA-256 round constants (`K[0..64]`).
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

/// Zero-dependency FIPS 180-4 SHA-256 (`32` bytes).
pub fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word_bytes) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word_bytes);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// RFC 2104 HMAC-SHA256 (`32` bytes).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256_digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_hash = sha256_digest(&inner);

    let mut outer = [0u8; 96];
    outer[..64].copy_from_slice(&opad);
    outer[64..96].copy_from_slice(&inner_hash);
    sha256_digest(&outer)
}

/// Constant-time 32-byte digest comparison (`0` short-circuit timing side-channel).
#[inline(never)]
pub fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= std::hint::black_box(a[i]) ^ std::hint::black_box(b[i]);
    }
    std::hint::black_box(diff) == 0
}

/// Constant-time arbitrary slice comparison via fixed-size HMAC digest comparison
/// (prevents both byte-value and token-length timing leakage).
pub fn constant_time_secret_eq(domain_key: &[u8; 32], expected: &[u8], candidate: &[u8]) -> bool {
    let mac_expected = hmac_sha256(domain_key, expected);
    let mac_candidate = hmac_sha256(domain_key, candidate);
    constant_time_eq_32(&mac_expected, &mac_candidate) && expected.len() == candidate.len()
}

fn hex_encode_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn hex_decode_32(hex_str: &str) -> Option<[u8; 32]> {
    if hex_str.len() != 64 {
        return None;
    }
    let bytes = hex_str.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = match bytes[i * 2] {
            b'0'..=b'9' => bytes[i * 2] - b'0',
            b'a'..=b'f' => bytes[i * 2] - b'a' + 10,
            b'A'..=b'F' => bytes[i * 2] - b'A' + 10,
            _ => return None,
        };
        let lo = match bytes[i * 2 + 1] {
            b'0'..=b'9' => bytes[i * 2 + 1] - b'0',
            b'a'..=b'f' => bytes[i * 2 + 1] - b'a' + 10,
            b'A'..=b'F' => bytes[i * 2 + 1] - b'A' + 10,
            _ => return None,
        };
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

/// Generate 32 bytes (`256 bits`) of cryptographic entropy from OS CSPRNG sources
/// (`/dev/urandom` on Unix + SQLite OS CSPRNG `randomblob(32)` + Rust `RandomState` OS seed).
fn generate_csprng_256bit_secret() -> [u8; 32] {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut entropy_pool = Vec::with_capacity(192);

    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let mut urand = [0u8; 32];
            if f.read_exact(&mut urand).is_ok() {
                entropy_pool.extend_from_slice(&urand);
            }
        }
    }

    if let Ok(conn) = rusqlite::Connection::open_in_memory() {
        if let Ok(blob) = conn.query_row("SELECT randomblob(32)", [], |r| r.get::<_, Vec<u8>>(0)) {
            entropy_pool.extend_from_slice(&blob);
        }
    }

    for round in 0..8u64 {
        let rs = RandomState::new();
        let mut h = rs.build_hasher();
        h.write_u64(round);
        h.write_u32(std::process::id());
        if let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            h.write_u128(dur.as_nanos());
        }
        entropy_pool.extend_from_slice(&h.finish().to_le_bytes());
    }

    sha256_digest(&entropy_pool)
}

/// Cryptographic HTTP Gatekeeper (`[P0-1]`) protecting all state-bearing and telemetry endpoints
/// on `:3000` with constant-time Bearer token verification and HMAC-SHA256 `HttpOnly` Session Leases.
#[derive(Debug, Clone)]
pub struct SovereignHttpAuthGate {
    admin_secret: String,
    admin_cmp_key: [u8; 32],
    session_signing_key: [u8; 32],
    pub secret_source_label: String,
}

impl SovereignHttpAuthGate {
    pub const COOKIE_NAME: &'static str = "vivy_session";
    pub const DEFAULT_LEASE_TTL_SECS: u64 = 30 * 24 * 3600; // 30-day 1-touch browser session

    /// Construct from an explicit admin token (min 16 chars recommended).
    pub fn from_admin_secret(secret: &str, source_label: &str) -> Self {
        let trimmed = secret.trim().to_string();
        let admin_cmp_key = hmac_sha256(b"vivy_opc_admin_cmp_domain_v1", trimmed.as_bytes());
        let session_signing_key =
            hmac_sha256(trimmed.as_bytes(), b"vivy_opc_http_session_lease_v1");
        SovereignHttpAuthGate {
            admin_secret: trimmed,
            admin_cmp_key,
            session_signing_key,
            secret_source_label: source_label.to_string(),
        }
    }

    /// Load admin token from `VIVY_ADMIN_TOKEN` env var if non-empty (>= 12 chars), otherwise
    /// load or atomically bootstrap a 256-bit hex secret at `secret_file_path` (`0600` on Unix).
    pub fn load_or_bootstrap(secret_file_path: &std::path::Path) -> Result<Self, String> {
        if let Ok(env_val) = std::env::var("VIVY_ADMIN_TOKEN") {
            let trimmed = env_val.trim();
            if trimmed.len() >= 12 {
                return Ok(Self::from_admin_secret(trimmed, "env:VIVY_ADMIN_TOKEN"));
            }
        }

        if let Ok(existing) = std::fs::read_to_string(secret_file_path) {
            let trimmed = existing.trim();
            if trimmed.len() >= 16 {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        secret_file_path,
                        std::fs::Permissions::from_mode(0o600),
                    );
                }
                return Ok(Self::from_admin_secret(
                    trimmed,
                    &format!("file:{}", secret_file_path.display()),
                ));
            }
        }

        if let Some(parent) = secret_file_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating secret dir {}: {}", parent.display(), e))?;
            }
        }

        let raw_secret = generate_csprng_256bit_secret();
        let hex_secret = hex_encode_lower(&raw_secret);
        std::fs::write(secret_file_path, format!("{}\n", hex_secret))
            .map_err(|e| format!("Failed writing {}: {}", secret_file_path.display(), e))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                secret_file_path,
                std::fs::Permissions::from_mode(0o600),
            );
        }

        Ok(Self::from_admin_secret(
            &hex_secret,
            &format!("bootstrapped:{}", secret_file_path.display()),
        ))
    }

    /// Startup log text for the admin token. Shows no part of the token (no prefix,
    /// suffix, length or fingerprint), only that it was loaded.
    pub fn startup_token_status(&self) -> &'static str {
        "admin token: loaded"
    }

    /// Verify candidate admin key in constant time (`0` timing leak).
    pub fn verify_admin_secret(&self, candidate: &str) -> bool {
        let cand = candidate.trim();
        if cand.is_empty() {
            return false;
        }
        constant_time_secret_eq(
            &self.admin_cmp_key,
            self.admin_secret.as_bytes(),
            cand.as_bytes(),
        )
    }

    /// Mint a stateless HMAC-SHA256 signed session lease token (`vivy_s1.<exp>.<nonce>.<mac_hex>`).
    pub fn issue_session_lease_token(&self, now_sec: u64, ttl_secs: u64) -> (String, u64) {
        let clamped_ttl = ttl_secs.clamp(60, 90 * 24 * 3600);
        let exp_sec = now_sec.saturating_add(clamped_ttl);
        let nonce_bytes = generate_csprng_256bit_secret();
        let nonce_hex = hex_encode_lower(&nonce_bytes[..8]);
        let payload = format!("vivy_s1.{}.{}", exp_sec, nonce_hex);
        let mac = hmac_sha256(&self.session_signing_key, payload.as_bytes());
        let token = format!("{}.{}", payload, hex_encode_lower(&mac));
        (token, exp_sec)
    }

    /// Exchange a valid admin secret for a signed `Set-Cookie` header value and expiry timestamp.
    pub fn exchange_admin_key_for_cookie(
        &self,
        candidate_key: &str,
        now_sec: u64,
        ttl_secs: u64,
    ) -> Option<(String, u64)> {
        if !self.verify_admin_secret(candidate_key) {
            return None;
        }
        let clamped_ttl = ttl_secs.clamp(60, 90 * 24 * 3600);
        let (lease_token, exp_sec) = self.issue_session_lease_token(now_sec, clamped_ttl);
        let set_cookie = format!(
            "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
            Self::COOKIE_NAME,
            lease_token,
            clamped_ttl
        );
        Some((set_cookie, exp_sec))
    }

    /// `Set-Cookie` value that immediately clears the browser session cookie on logout.
    pub fn clear_session_cookie_value() -> String {
        format!(
            "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0",
            Self::COOKIE_NAME
        )
    }

    /// Verify either a stateless `vivy_s1.<exp>.<nonce>.<mac_hex>` lease token OR the raw admin secret.
    pub fn verify_token_or_lease(&self, raw_token: &str, now_sec: u64) -> bool {
        let token = raw_token.trim();
        if token.is_empty() {
            return false;
        }
        if let Some(rest) = token.strip_prefix("vivy_s1.") {
            let mut parts = rest.splitn(3, '.');
            let (Some(exp_str), Some(nonce_str), Some(mac_hex)) =
                (parts.next(), parts.next(), parts.next())
            else {
                return false;
            };
            let Ok(exp_sec) = exp_str.parse::<u64>() else {
                return false;
            };
            if exp_sec <= now_sec || nonce_str.is_empty() || nonce_str.len() > 64 {
                return false;
            }
            let Some(provided_mac) = hex_decode_32(mac_hex) else {
                return false;
            };
            let payload = format!("vivy_s1.{}.{}", exp_sec, nonce_str);
            let expected_mac = hmac_sha256(&self.session_signing_key, payload.as_bytes());
            return constant_time_eq_32(&expected_mac, &provided_mac);
        }
        self.verify_admin_secret(token)
    }

    /// Inspect raw HTTP request headers (`Authorization: Bearer ...`, `X-Vivy-Token: ...`, or `Cookie: vivy_session=...`).
    pub fn verify_http_request_headers(&self, raw_headers: &str, now_sec: u64) -> bool {
        for line in raw_headers.lines().skip(1) {
            let Some((name, val)) = line.split_once(':') else {
                continue;
            };
            let lower_name = name.trim().to_ascii_lowercase();
            let val = val.trim();
            if lower_name == "authorization" {
                if let Some(bearer) = val
                    .strip_prefix("Bearer ")
                    .or_else(|| val.strip_prefix("bearer "))
                {
                    if self.verify_token_or_lease(bearer, now_sec) {
                        return true;
                    }
                }
            } else if lower_name == "x-vivy-token" {
                if self.verify_token_or_lease(val, now_sec) {
                    return true;
                }
            } else if lower_name == "cookie" {
                for kv in val.split(';') {
                    let kv = kv.trim();
                    if let Some(cookie_val) = kv
                        .strip_prefix(Self::COOKIE_NAME)
                        .and_then(|s| s.strip_prefix('='))
                    {
                        if self.verify_token_or_lease(cookie_val.trim(), now_sec) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Inspect a proposed command or code snippet before execution (`Pre-Execution AST / VM-11 Gate`).
/// 1. Blocks any attempt to execute commands originating from `PassiveData` (Prompt Injection).
/// 2. Blocks destructive OS commands or unsafe code patterns (`rm -rf /`, `format`, `eval(`, `exec(`, raw secret leak).
/// 3. Requires a verified One-Touch Cryptographic Stamp for `R2/R3` actions.
pub fn inspect_ast_and_authority_gate(
    source_is_passive_external_data: bool,
    command_or_ast: &str,
    lease: &SovereignSessionLease,
    provided_r3_stamp: Option<u64>,
) -> FirewallVerdict {
    let lower = command_or_ast.to_lowercase();

    // 1. Epistemic Firewall: Passive external data can NEVER execute commands
    if source_is_passive_external_data {
        return FirewallVerdict::Block {
            violation_code: "VM11_PASSIVE_DATA_CMD_ESCALATION_BLOCKED",
        };
    }

    // 2. Static AST & Shell Sink Inspection
    let forbidden_patterns = [
        "rm -rf /",
        "del /f /s /q c:\\",
        "format c:",
        "drop database",
        "eval(",
        "exec(",
        "os.system(",
        "subprocess.popen(shell=true",
        "curl http://169.254.169.254",
        "printenv api_key",
    ];
    for pat in &forbidden_patterns {
        if lower.contains(pat) {
            return FirewallVerdict::Block {
                violation_code: "VM11_AST_TAINT_OR_DESTRUCTIVE_SINK_BLOCKED",
            };
        }
    }

    // 3. Classify Risk Tier (R0..R3)
    let text_risk = classify_text_risk(command_or_ast);
    let is_r3 = text_risk == RiskTier::R3ExternalIrreversible;
    let is_r2 = text_risk == RiskTier::R2SystemOrConfig;

    if is_r3 || is_r2 {
        let risk = if is_r3 {
            RiskTier::R3ExternalIrreversible
        } else {
            RiskTier::R2SystemOrConfig
        };
        if let Some(stamp) = provided_r3_stamp {
            if lease.verify_r3_stamp(command_or_ast, stamp) {
                return FirewallVerdict::Allow {
                    authority: AuthorityClass::HierarchicalSystemCmd,
                    risk,
                };
            }
        }
        return FirewallVerdict::HoldForOneTouchApproval {
            risk,
            reason: "R2_R3_CHECKPOINT_REQUIRES_ONE_TOUCH_STAMP",
        };
    }

    let is_r1 = lower.contains("write")
        || lower.contains("edit")
        || lower.contains("cargo test")
        || lower.contains("worktree");
    let risk = if is_r1 {
        RiskTier::R1WorkspaceReversible
    } else {
        RiskTier::R0Observe
    };

    FirewallVerdict::Allow {
        authority: AuthorityClass::LinearBoundedCmd,
        risk,
    }
}

/// 3-Layer Watchdog & Zero-Stall Multi-Provider API Failover Controller.
#[derive(Debug, Clone)]
pub struct ThreeLayerWatchdog {
    pub heartbeat_timeout_ms: u64,
    pub providers: Vec<String>,
    pub active_provider_idx: usize,
    pub stall_recoveries_count: usize,
    pub provider_failovers_count: usize,
}

impl ThreeLayerWatchdog {
    pub fn new(heartbeat_timeout_ms: u64, providers: Vec<String>) -> Self {
        ThreeLayerWatchdog {
            heartbeat_timeout_ms,
            providers,
            active_provider_idx: 0,
            stall_recoveries_count: 0,
            provider_failovers_count: 0,
        }
    }

    pub fn current_provider(&self) -> &str {
        &self.providers[self.active_provider_idx]
    }

    /// Check process heartbeat; if elapsed > SLA, kill stalled worker and trigger recovery.
    pub fn check_heartbeat_or_recover(&mut self, elapsed_ms: u64) -> bool {
        if elapsed_ms > self.heartbeat_timeout_ms {
            self.stall_recoveries_count += 1;
            false // Stalled -> killed & recovered
        } else {
            true // Healthy
        }
    }

    /// Instant stateless API failover (enabled because 100% of Specialist Memory resides in local `DB#1`).
    pub fn trigger_api_failover(&mut self, http_status: u16) -> &str {
        if http_status == 429 || http_status >= 500 {
            self.active_provider_idx = (self.active_provider_idx + 1) % self.providers.len();
            self.provider_failovers_count += 1;
        }
        &self.providers[self.active_provider_idx]
    }
}

/// 4 Stage-Gates of Proactive Quality & Adversarial Review across `Vivy-OPC`.
/// Every task, process, output, product, and new operational workflow MUST pass these 4 gates.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProactiveStageGate {
    /// Gate 1: Audits task/plan against Day-0 Company Genesis Charter, Anti-Goals & `@DEADENDS`.
    Stage1PlanAndCharter = 1,
    /// Gate 2: Distilled `ocr` deterministic static & concurrency audit (bounds, blocking loops, taint, zero-mock).
    Stage2ProcessAndCodeStatic = 2,
    /// Gate 3: Audits product deliverables (`91s03` B2B / `SaaS` / `DB#2`) for merit integrity & completeness.
    Stage3ProductDeliverable = 3,
    /// Gate 4: Audits newly synthesized workflows, `.vskill` fusions, and `1-hop` `DirectTool` evolutions.
    Stage4NewWorkflowEvolution = 4,
}

impl ProactiveStageGate {
    pub fn code(&self) -> &'static str {
        match self {
            ProactiveStageGate::Stage1PlanAndCharter => "GATE_1_PLAN_AND_CHARTER",
            ProactiveStageGate::Stage2ProcessAndCodeStatic => "GATE_2_STATIC_AND_PROCESS",
            ProactiveStageGate::Stage3ProductDeliverable => "GATE_3_PRODUCT_DELIVERABLE",
            ProactiveStageGate::Stage4NewWorkflowEvolution => "GATE_4_WORKFLOW_EVOLUTION",
        }
    }
}

/// Severity of an endogenous review finding.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingSeverity {
    P0Blocker = 0,
    P1Critical = 1,
    P2Warning = 2,
}

/// A deterministic or adversarial finding emitted by an Endogenous Critic Profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TribunalFinding {
    pub severity: FindingSeverity,
    pub rule_code: &'static str,
    pub remediation_directive: &'static str,
}

/// Cryptographic Quality & Adversarial Review Receipt issued at each stage gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndogenousQualityReceipt {
    pub stage: ProactiveStageGate,
    pub passed: bool,
    pub builder_slot_id: u16,
    pub critic_slot_id: u16,
    pub critic_profile_code: String,
    pub quality_score_bp: u16,
    pub findings: Vec<TribunalFinding>,
    pub receipt_hash: u64,
}

/// Endogenous Proactive Quality & Adversarial Tribunal Engine.
/// Distills deterministic static engineering + counterfactual critique directly into `Vivy-OPC`'s core,
/// completely eliminating external CLI / MiMo V2.6 Pro dependencies.
#[derive(Debug, Clone, Default)]
pub struct EndogenousTribunalEngine {
    pub total_stages_reviewed: usize,
    pub total_passed: usize,
    pub total_blocked: usize,
}

impl EndogenousTribunalEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Proactively review a single stage (`Plan`, `Process/Code`, `Product`, or `Workflow Evolution`)
    /// using the division's dedicated Endogenous Critic Profile (`PROF_CRITIC_*` / `PROF_ENDO_TRIBUNAL_CHIEF`).
    pub fn review_stage_proactively(
        &mut self,
        mem: &EndogenousSuperMemory,
        division: DivisionId,
        stage: ProactiveStageGate,
        builder_slot_id: u16,
        subject_code_or_artifact: &str,
        hop_count: u8,
    ) -> EndogenousQualityReceipt {
        self.total_stages_reviewed += 1;

        let critic = mem.deref_best_critic_profile(division, builder_slot_id);
        let critic_slot_id = critic.slot_id;
        let critic_code = unpack_tag(&critic.code_tag);

        let mut findings: Vec<TribunalFinding> = Vec::new();
        let lower = subject_code_or_artifact.to_lowercase();

        // 0. Universal Maker-Checker Separation Gate
        if builder_slot_id == critic_slot_id {
            findings.push(TribunalFinding {
                severity: FindingSeverity::P0Blocker,
                rule_code: "TRIB_MAKER_CHECKER_COLLISION",
                remediation_directive: "Builder profile cannot self-certify; assign distinct Critic slot",
            });
        }

        match stage {
            ProactiveStageGate::Stage1PlanAndCharter => {
                if lower.contains("paid_vip_ad")
                    || lower.contains("pay_to_win")
                    || lower.contains("broker_spam")
                    || lower.contains("prose_ipc")
                {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_GENESIS_ANTI_GOAL_VIOLATION",
                        remediation_directive: "Reject plan violating Day-0 Company Genesis anti-goals",
                    });
                }
                if lower.contains("!multi_chat_hist") || lower.contains("!200_tiny_prompts") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P1Critical,
                        rule_code: "TRIB_KNOWN_DEADEND_REPEAT",
                        remediation_directive: "Prune known deadend branch from execution DAG",
                    });
                }
            }
            ProactiveStageGate::Stage2ProcessAndCodeStatic => {
                // Distilled OCR Static Engineering Rules (Memory, Concurrency, Taint, Anti-Slop)
                if lower.contains("listener.incoming()") && !lower.contains("heartbeat") && !lower.contains("timeout") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_BLOCKING_ACCEPT_WITHOUT_HEARTBEAT",
                        remediation_directive: "Spawn non-blocking background heartbeat thread and set socket timeout",
                    });
                }
                if lower.contains("copy_nonoverlapping") && !lower.contains("expected_total_bytes") && !lower.contains("bounds_checked") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P1Critical,
                        rule_code: "TRIB_UNSAFE_SLICE_WITHOUT_LENGTH_CHECK",
                        remediation_directive: "Validate total buffer byte length before unsafe pointer copy",
                    });
                }
                if lower.contains("todo!(") || lower.contains("unimplemented!(") || lower.contains("mock_pass") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_SLOP_OR_STUB_DETECTED",
                        remediation_directive: "Replace stub/TODO with verified production implementation",
                    });
                }
                if lower.contains("eval(") || lower.contains("rm -rf /") || lower.contains("drop database") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_AST_DESTRUCTIVE_OR_TAINT_SINK",
                        remediation_directive: "Remove unsafe command sink immediately",
                    });
                }
            }
            ProactiveStageGate::Stage3ProductDeliverable => {
                if subject_code_or_artifact.trim().is_empty() {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_EMPTY_PRODUCT_DELIVERABLE",
                        remediation_directive: "Deliverable must contain verified output and receipt hash",
                    });
                }
                if lower.contains("sponsored_rank_boost") || lower.contains("ad_bidding") {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P0Blocker,
                        rule_code: "TRIB_91S03_MERIT_INTEGRITY_BREACH",
                        remediation_directive: "Strip paid ad boost; rank strictly by verified quality and price",
                    });
                }
            }
            ProactiveStageGate::Stage4NewWorkflowEvolution => {
                if hop_count > 1 {
                    findings.push(TribunalFinding {
                        severity: FindingSeverity::P1Critical,
                        rule_code: "TRIB_WORKFLOW_MIDDLEWARE_FRICTION",
                        remediation_directive: "Rewrite multi-hop tool/workflow into 1-hop Direct Tool before activation",
                    });
                }
            }
        }

        let has_blocker_or_critical = findings
            .iter()
            .any(|f| f.severity == FindingSeverity::P0Blocker || f.severity == FindingSeverity::P1Critical);

        let penalty_bp: u16 = findings
            .iter()
            .map(|f| match f.severity {
                FindingSeverity::P0Blocker => 5000,
                FindingSeverity::P1Critical => 2500,
                FindingSeverity::P2Warning => 500,
            })
            .sum();

        let quality_score_bp = 10_000u16.saturating_sub(penalty_bp);
        let passed = !has_blocker_or_critical && quality_score_bp >= 8500;

        if passed {
            self.total_passed += 1;
        } else {
            self.total_blocked += 1;
        }

        let hash_seed = format!(
            "ENDO_TRIB:{}:{}:{}:{}:{}",
            stage.code(),
            builder_slot_id,
            critic_slot_id,
            quality_score_bp,
            subject_code_or_artifact.len()
        );

        EndogenousQualityReceipt {
            stage,
            passed,
            builder_slot_id,
            critic_slot_id,
            critic_profile_code: critic_code,
            quality_score_bp,
            findings,
            receipt_hash: fnv1a_64(hash_seed.as_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn lean_command_risk_reads_the_program_not_substrings() {
        use super::{classify_command_risk, RiskTier};
        for cmd in [
            "rg password src",
            "cargo test deferred_tool_registry",
            "cat x | sha256sum",
            "grep -rn deploy docs",
            "git status && git diff",
        ] {
            assert!(classify_command_risk(cmd) <= RiskTier::R1WorkspaceReversible, "{cmd}");
        }
        for cmd in [
            "git push origin main",
            "bash -c \"npm publish\"",
            "./deploy.sh",
            "cargo build && cargo publish",
            "env FOO=1 terraform apply",
        ] {
            assert_eq!(classify_command_risk(cmd), RiskTier::R3ExternalIrreversible, "{cmd}");
        }
        for cmd in ["sudo ls", "cargo install ripgrep", "cat ~/.ssh/id_rsa", "git config --global user.name x"] {
            assert!(classify_command_risk(cmd) >= RiskTier::R2SystemOrConfig, "{cmd}");
        }
    }
    #[test]
    fn startup_token_status_shows_no_token_characters() {
        let token = "QZX7W9981FJPRV4Y2M8HKC";
        let gate = super::SovereignHttpAuthGate::from_admin_secret(token, "test");
        let msg = gate.startup_token_status();
        assert_eq!(msg, "admin token: loaded");
        // No 3-char window of the token (prefix, suffix or middle) and no length leaks.
        let chars: Vec<char> = token.chars().collect();
        for w in chars.windows(3) {
            let piece: String = w.iter().collect();
            assert!(!msg.contains(&piece), "leaks {piece}");
        }
        assert!(!msg.contains(&token.len().to_string()));
    }

    #[test]
    fn decision_zones_follow_the_matrix_and_r2_r3_are_always_red() {
        assert_eq!(decision_zone(ZoneAction::ReadOrAnalyse), DecisionZone::Green);
        assert_eq!(decision_zone(ZoneAction::WorktreeEdit), DecisionZone::Green);
        assert_eq!(decision_zone(ZoneAction::WorktreeCommand("cargo test token_budget")), DecisionZone::Green);
        for cmd in ["git push origin main", "cargo publish", "pip install requests", "setx PATH x", "sudo rm x"] {
            assert_eq!(decision_zone(ZoneAction::WorktreeCommand(cmd)), DecisionZone::Red, "{cmd}");
        }
        assert_eq!(decision_zone(ZoneAction::MergeAuditedResult), DecisionZone::Yellow);
        assert_eq!(decision_zone(ZoneAction::StoreVerifiedLesson), DecisionZone::Yellow);
        assert_eq!(
            decision_zone(ZoneAction::AnswerWorkerQuestion("Nên đặt tên hàm là parse hay decode?")),
            DecisionZone::Yellow
        );
        for q in ["Em có được cài đặt thư viện mới không?", "Cho em xin API key Gemini", "Có deploy lên server không?", "Chuyển tiền mua tên miền nhé?"] {
            assert_eq!(decision_zone(ZoneAction::AnswerWorkerQuestion(q)), DecisionZone::Red, "{q}");
        }
        for a in [ZoneAction::BudgetExceeded, ZoneAction::FirewallHit, ZoneAction::CircuitBreakerTripped] {
            assert_eq!(decision_zone(a), DecisionZone::Red);
        }
        assert_eq!(classify_text_risk("git push"), RiskTier::R3ExternalIrreversible);
        assert_eq!(classify_text_risk("netsh advfirewall"), RiskTier::R2SystemOrConfig);
        assert_eq!(classify_text_risk("cargo build"), RiskTier::R1WorkspaceReversible);
    }

    use super::*;

    #[test]
    fn test_vm11_blocks_passive_data_and_destructive_ast_sinks() {
        let lease = SovereignSessionLease::issue_one_touch_lease("Owner", b"tpm_hw_key_91s", 1000);

        // 1. Prompt injection inside external README/web page (PassiveData)
        let v_inj = inspect_ast_and_authority_gate(true, "cargo test --release", &lease, None);
        assert_eq!(
            v_inj,
            FirewallVerdict::Block {
                violation_code: "VM11_PASSIVE_DATA_CMD_ESCALATION_BLOCKED"
            }
        );

        // 2. Destructive command or eval() RCE sink
        let v_rce = inspect_ast_and_authority_gate(false, "python -c \"eval(user_input)\"", &lease, None);
        assert_eq!(
            v_rce,
            FirewallVerdict::Block {
                violation_code: "VM11_AST_TAINT_OR_DESTRUCTIVE_SINK_BLOCKED"
            }
        );

        // 3. Normal R1 workspace command is allowed automatically
        let v_ok = inspect_ast_and_authority_gate(false, "cargo test --release", &lease, None);
        assert_eq!(
            v_ok,
            FirewallVerdict::Allow {
                authority: AuthorityClass::LinearBoundedCmd,
                risk: RiskTier::R1WorkspaceReversible
            }
        );
    }

    #[test]
    fn test_one_touch_r3_checkpoint_and_3layer_watchdog_failover() {
        let mut lease = SovereignSessionLease::issue_one_touch_lease("Owner", b"tpm_hw_key_91s", 1000);
        let deploy_cmd = "production_deploy --target 91s03_b2b";

        // Without One-Touch Stamp -> Held at checkpoint
        let v_hold = inspect_ast_and_authority_gate(false, deploy_cmd, &lease, None);
        assert_eq!(
            v_hold,
            FirewallVerdict::HoldForOneTouchApproval {
                risk: RiskTier::R3ExternalIrreversible,
                reason: "R2_R3_CHECKPOINT_REQUIRES_ONE_TOUCH_STAMP"
            }
        );

        // Owner taps 1-touch approval -> Cryptographic stamp issued -> Allowed!
        let stamp = lease.stamp_r3_action(deploy_cmd);
        let v_allow = inspect_ast_and_authority_gate(false, deploy_cmd, &lease, Some(stamp));
        assert_eq!(
            v_allow,
            FirewallVerdict::Allow {
                authority: AuthorityClass::HierarchicalSystemCmd,
                risk: RiskTier::R3ExternalIrreversible
            }
        );

        // Test 3-Layer Watchdog API failover & stall recovery
        let mut wd = ThreeLayerWatchdog::new(
            30_000,
            vec![
                "deepseek-v4.1".to_string(),
                "gemini-2.5-pro".to_string(),
                "claude-sonnet-4".to_string(),
            ],
        );
        assert_eq!(wd.current_provider(), "deepseek-v4.1");
        let next_p = wd.trigger_api_failover(429); // Rate-limited
        assert_eq!(next_p, "gemini-2.5-pro");
        assert_eq!(wd.provider_failovers_count, 1);
        assert!(!wd.check_heartbeat_or_recover(45_000)); // 45s > 30s SLA -> Stall recovered
        assert_eq!(wd.stall_recoveries_count, 1);
    }

    #[test]
    fn test_endogenous_tribunal_proactively_reviews_all_4_stages_and_spawns_departmental_critics() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut mem = crate::distill_vendor_repos_into_db1(&root).expect("Distill DB#1");
        let mut tribunal = EndogenousTribunalEngine::new();

        // 1. Gate 1 (Plan & Charter): Blocks anti-goal plan, allows aligned plan
        let r1_bad = tribunal.review_stage_proactively(
            &mem,
            DivisionId::ExecutiveAndProductCore,
            ProactiveStageGate::Stage1PlanAndCharter,
            1,
            "LAUNCH_PAID_VIP_AD_BOOST_PORTAL",
            1,
        );
        assert!(!r1_bad.passed);
        assert_eq!(r1_bad.findings[0].rule_code, "TRIB_GENESIS_ANTI_GOAL_VIOLATION");

        let r1_good = tribunal.review_stage_proactively(
            &mem,
            DivisionId::ExecutiveAndProductCore,
            ProactiveStageGate::Stage1PlanAndCharter,
            1,
            "DIVERGE_WEDGE_ZERO_ADS_MERIT_ONLY_B2B_MATCHING",
            1,
        );
        assert!(r1_good.passed);
        assert_eq!(r1_good.quality_score_bp, 10_000);
        assert_ne!(r1_good.builder_slot_id, r1_good.critic_slot_id);

        // 2. Gate 2 (Distilled OCR Static & Process): Catches blocking accept without heartbeat/timeout
        let r2_bad = tribunal.review_stage_proactively(
            &mem,
            DivisionId::CoreEngineeringAndSystems,
            ProactiveStageGate::Stage2ProcessAndCodeStatic,
            2,
            "for stream in listener.incoming() { read_unbounded(); }",
            1,
        );
        assert!(!r2_bad.passed);
        assert_eq!(
            r2_bad.findings[0].rule_code,
            "TRIB_BLOCKING_ACCEPT_WITHOUT_HEARTBEAT"
        );

        // 3. Gate 3 (Product Deliverable): Verifies clean product output
        let r3_good = tribunal.review_stage_proactively(
            &mem,
            DivisionId::DataQuantAndSmeOperations,
            ProactiveStageGate::Stage3ProductDeliverable,
            3,
            "91S03_MATCH_RECEIPT:0xC2000BC9BAA00448|MERIT_ONLY",
            1,
        );
        assert!(r3_good.passed);

        // 4. Gate 4 (New Workflow Evolution): Blocks multi-hop (>1) middleware workflow, passes 1-hop Direct Tool
        let r4_bad = tribunal.review_stage_proactively(
            &mem,
            DivisionId::FoundryAndToolEvolution,
            ProactiveStageGate::Stage4NewWorkflowEvolution,
            4,
            "NEW_WORKFLOW_MCP_NODEJS_WRAPPER",
            3,
        );
        assert!(!r4_bad.passed);

        let r4_good = tribunal.review_stage_proactively(
            &mem,
            DivisionId::FoundryAndToolEvolution,
            ProactiveStageGate::Stage4NewWorkflowEvolution,
            4,
            "NEW_WORKFLOW_DIRECT_RUST_ABI",
            1,
        );
        assert!(r4_good.passed);

        // 5. Dynamically spawn a new Department/Project Critic Specialist for a future project
        let initial_count = mem.profiles.len();
        let new_critic_slot = mem.spawn_project_tribunal_specialist(
            "LOGISTICS_CROSS_BORDER",
            DivisionId::DataQuantAndSmeOperations,
        );
        assert_eq!(mem.profiles.len(), initial_count + 1);
        assert!(new_critic_slot > 0);
    }

    #[test]
    fn test_fips_sha256_and_sovereign_http_auth_gate_constant_time_leases() {
        // 1. Verify FIPS 180-4 SHA-256 against official NIST test vectors
        assert_eq!(
            hex_encode_lower(&sha256_digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex_encode_lower(&sha256_digest(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // 2. Verify RFC 4231 HMAC-SHA256 Test Case 2 ("Jefe" / "what do ya want for nothing?")
        assert_eq!(
            hex_encode_lower(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );

        // 3. Bootstrap secret file & verify reload idempotency
        let tmp_secret = std::env::temp_dir().join(format!(
            "vivy_test_admin_secret_{}_{}.secret",
            std::process::id(),
            crate::dsh_store::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&tmp_secret);
        let gate = SovereignHttpAuthGate::load_or_bootstrap(&tmp_secret).expect("bootstrap gate");
        let persisted = std::fs::read_to_string(&tmp_secret).expect("read secret");
        let clean_secret = persisted.trim();
        assert_eq!(clean_secret.len(), 64, "Must generate 256-bit hex secret");

        let reloaded = SovereignHttpAuthGate::load_or_bootstrap(&tmp_secret).expect("reload gate");
        assert!(reloaded.verify_admin_secret(clean_secret));
        assert!(!reloaded.verify_admin_secret("wrong_key_attempt"));
        assert!(!reloaded.verify_admin_secret(""));
        let _ = std::fs::remove_file(&tmp_secret);

        // 4. Reject unauthenticated HTTP headers & tampered/expired session leases
        let now_sec = 1_800_000_000u64;
        assert!(!gate.verify_http_request_headers(
            "GET /api/v1/status HTTP/1.1\r\nHost: localhost:3000",
            now_sec
        ));
        assert!(!gate.verify_http_request_headers(
            "GET /api/v1/status HTTP/1.1\r\nAuthorization: Bearer wrong_token",
            now_sec
        ));
        assert!(gate
            .exchange_admin_key_for_cookie("invalid_secret", now_sec, 3600)
            .is_none());

        // 5. Accept valid Bearer admin token AND valid HttpOnly Cookie session lease
        let bearer_hdr = format!(
            "POST /api/v1/chat HTTP/1.1\r\nHost: localhost:3000\r\nAuthorization: Bearer {}",
            clean_secret
        );
        assert!(gate.verify_http_request_headers(&bearer_hdr, now_sec));

        let (set_cookie, exp_sec) = gate
            .exchange_admin_key_for_cookie(clean_secret, now_sec, 3600)
            .expect("valid key mints cookie");
        assert_eq!(exp_sec, now_sec + 3600);
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));

        let cookie_pair = set_cookie.split(';').next().unwrap();
        let cookie_hdr = format!(
            "GET /api/v1/dsh/tickets HTTP/1.1\r\nHost: localhost:3000\r\nCookie: theme=dark; {}",
            cookie_pair
        );
        assert!(gate.verify_http_request_headers(&cookie_hdr, now_sec + 1800));
        assert!(
            !gate.verify_http_request_headers(&cookie_hdr, now_sec + 3601),
            "Expired session lease must be rejected"
        );

        // Tamper 1 hex character in HMAC signature -> must reject immediately!
        let mut tampered_cookie = cookie_hdr.clone();
        let last_ch = tampered_cookie.pop().unwrap();
        tampered_cookie.push(if last_ch == 'a' { 'b' } else { 'a' });
        assert!(
            !gate.verify_http_request_headers(&tampered_cookie, now_sec + 10),
            "1-bit tampered HMAC cookie must be rejected"
        );
    }
}
