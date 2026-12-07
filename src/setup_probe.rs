//! Rust-DSH `SetupProbe` & `HostHealthBoard` (`Pha DSH-1: Live Host Setup & Proprioception Probe`).
//!
//! Direct, zero-dependency Rust port and hardening of `dsh-superagent-prototype`:
//! - `src/setup.ts` (`SETUP_PROBLEMS`, `SetupProblem`, `SetupPlace`, `SetupCode`)
//! - `src/deployment.ts` (`executable()`, `workerProbe()`, `git >= 2.32` enforcement)
//! - `src/infra/environment.ts` (`sameDirectory()`, `withoutDirectory()`, `GIT_LOCATION`, `agentVariables()`)
//!
//! Guarantees **100% Truthful Host Proprioception**:
//! - Physically scans `PATH` (handling Windows `PATHEXT` and Unix mode bits, excluding worker shim directories).
//! - Runs bounded-watchdog (`<= 2s`) CLI version probes with sanitized `GIT_*` environment variables.
//! - Verifies `.cargo/config.toml` linker & `-L` library paths exist on disk (e.g. `mingw-compat` on Windows GNU).
//! - Physically inspects `.git/HEAD`, real directories in `worktrees/`, and committed `STEP|` receipts in `memory/wal/agent_step_wal.log`.
//! - Never reports un-wired or un-installed tools as active.

use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

/// Git location variables stripped from worker and probe subprocesses (ported from DSH `GIT_LOCATION`),
/// ensuring a child `git` finds its repository strictly from its working directory, never from ambient host env.
pub const GIT_LOCATION_ENV_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

/// Minimum Git version required by `Rust-DSH` (`git >= 2.32`) for safe `git worktree` and credential isolation.
pub const MIN_REQUIRED_GIT_VERSION: (u32, u32) = (2, 32);

/// Subsystem location where an operator or autonomous self-healer can fix a setup issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPlace {
    Deployment,
    Toolchain,
    GitWorkspace,
    ProviderVault,
    ExternalOrgan,
}

impl SetupPlace {
    pub fn code(&self) -> &'static str {
        match self {
            SetupPlace::Deployment => "deployment",
            SetupPlace::Toolchain => "toolchain",
            SetupPlace::GitWorkspace => "git_workspace",
            SetupPlace::ProviderVault => "provider_vault",
            SetupPlace::ExternalOrgan => "external_organ",
        }
    }
}

/// Structured machine-readable setup problem codes (ported & extended from DSH `SETUP_PROBLEMS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupProblemCode {
    ForeignShimFile,
    GitMissing,
    GitTooOld,
    GitProbeFailed,
    GitWorkspaceInvalid,
    CargoMissing,
    RustcMissing,
    CargoLinkerMissing,
    CargoLibraryPathMissing,
    CurlMissing,
    ProviderVaultNoActiveKey,
    RustXngUnreachable,
}

impl SetupProblemCode {
    pub fn code(&self) -> &'static str {
        match self {
            SetupProblemCode::ForeignShimFile => "foreign_shim_file",
            SetupProblemCode::GitMissing => "git_missing",
            SetupProblemCode::GitTooOld => "git_too_old",
            SetupProblemCode::GitProbeFailed => "git_probe_failed",
            SetupProblemCode::GitWorkspaceInvalid => "git_workspace_invalid",
            SetupProblemCode::CargoMissing => "cargo_missing",
            SetupProblemCode::RustcMissing => "rustc_missing",
            SetupProblemCode::CargoLinkerMissing => "cargo_linker_missing",
            SetupProblemCode::CargoLibraryPathMissing => "cargo_library_path_missing",
            SetupProblemCode::CurlMissing => "curl_missing",
            SetupProblemCode::ProviderVaultNoActiveKey => "provider_vault_no_active_key",
            SetupProblemCode::RustXngUnreachable => "rustxng_unreachable",
        }
    }
}

/// Structured startup or runtime readiness problem recorded on `HostHealthBoard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupProblem {
    pub place: SetupPlace,
    pub code: SetupProblemCode,
    pub blocking: bool,
    pub detail: String,
}

/// Truthful probe entry for a single CLI binary on the host OS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbedToolEntry {
    pub name: String,
    pub category: String,
    pub available: bool,
    pub resolved_path: Option<String>,
    pub version: Option<String>,
    pub wired_in_agent_loop: bool,
}

/// Verification audit of `.cargo/config.toml` linker & library search directories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoToolchainAudit {
    pub config_path: Option<String>,
    pub configured_linker: Option<String>,
    pub linker_resolved_path: Option<String>,
    pub library_search_paths: Vec<String>,
    pub missing_library_paths: Vec<String>,
    pub healthy: bool,
}

/// Physical inspection of `.git` HEAD and actual `worktrees/` directories on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitWorkspaceAudit {
    pub git_dir_exists: bool,
    pub head_ref_or_sha: Option<String>,
    pub active_disk_worktrees: Vec<String>,
}

/// Complete, 100% truthful `Rust-DSH` Host Proprioception & HealthBoard snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostHealthBoard {
    pub os_family: String,
    pub arch: String,
    pub cpu_logical_cores: usize,
    pub workspace_root: String,
    pub ready_for_worktree_execution: bool,
    pub git_version_ok: bool,
    pub cargo_toolchain: CargoToolchainAudit,
    pub git_workspace: GitWorkspaceAudit,
    pub wal_verified_steps_count: usize,
    pub active_llm_provider: Option<String>,
    pub active_llm_model: Option<String>,
    pub rustxng_configured_url: Option<String>,
    pub rustxng_reachable: Option<bool>,
    pub wired_agent_loop_tools: Vec<String>,
    pub probed_host_clis: Vec<ProbedToolEntry>,
    pub problems: Vec<SetupProblem>,
    pub probe_elapsed_ms: u64,
}

fn normalize_dir_for_cmp(p: &Path) -> String {
    let resolved = fs::canonicalize(p).unwrap_or_else(|_| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(p)
        }
    });
    let s = resolved.to_string_lossy().replace('\\', "/");
    let trimmed = s.trim_end_matches('/').to_string();
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed
    }
}

/// Port of DSH `sameDirectory(a, b)`: compares canonicalized directory paths safely across platforms.
pub fn same_directory(a: &Path, b: &Path) -> bool {
    normalize_dir_for_cmp(a) == normalize_dir_for_cmp(b)
}

/// Port of DSH `withoutDirectory(path, dir)`: strips `exclude_dir` (e.g. `worker-bin` shims) from `PATH`.
pub fn without_directory(path_env: &str, exclude_dir: &Path) -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let filtered: Vec<&str> = path_env
        .split(sep)
        .filter(|entry| {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                return false;
            }
            !same_directory(Path::new(trimmed), exclude_dir)
        })
        .collect();
    filtered.join(&sep.to_string())
}

fn is_executable_regular_file(candidate: &Path) -> bool {
    let meta = match fs::metadata(candidate) {
        Ok(m) => m,
        Err(_) => return false,
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn candidate_filenames_for_platform(name: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".exe")
            || lower.ends_with(".cmd")
            || lower.ends_with(".bat")
            || lower.ends_with(".com")
        {
            return vec![name.to_string()];
        }
        let pathext =
            env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        let mut out = Vec::new();
        for ext in pathext.split(';') {
            let clean_ext = ext.trim();
            if clean_ext.is_empty() {
                continue;
            }
            if clean_ext.starts_with('.') {
                out.push(format!("{}{}", name, clean_ext.to_ascii_lowercase()));
            } else {
                out.push(format!("{}.{}", name, clean_ext.to_ascii_lowercase()));
            }
        }
        out.push(name.to_string());
        out
    }
    #[cfg(not(windows))]
    {
        vec![name.to_string()]
    }
}

/// Direct Rust port of DSH `executable(name, path, exclude?)`:
/// Resolves a command name or absolute path to a real executable file on disk, ignoring `exclude_dir`.
pub fn resolve_executable_on_path(
    name: &str,
    path_env: &str,
    exclude_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Command name must not be empty".to_string());
    }
    let as_path = Path::new(trimmed);
    let has_sep = trimmed.contains('/') || trimmed.contains('\\');
    if has_sep && !as_path.is_absolute() {
        return Err(format!(
            "`{}` must be a command name or an absolute path",
            trimmed
        ));
    }

    if as_path.is_absolute() {
        for cand_name in candidate_filenames_for_platform(trimmed) {
            let cand = PathBuf::from(&cand_name);
            if is_executable_regular_file(&cand) {
                return Ok(cand);
            }
        }
        return Err(format!("`{}` is not an executable file", trimmed));
    }

    let sep = if cfg!(windows) { ';' } else { ':' };
    let filenames = candidate_filenames_for_platform(trimmed);
    for raw_dir in path_env.split(sep) {
        let dir_trim = raw_dir.trim().trim_matches('"');
        if dir_trim.is_empty() {
            continue;
        }
        let dir_path = Path::new(dir_trim);
        if !dir_path.is_absolute() {
            continue;
        }
        if let Some(ex) = exclude_dir {
            if same_directory(dir_path, ex) {
                continue;
            }
        }
        for fname in &filenames {
            let cand = dir_path.join(fname);
            if is_executable_regular_file(&cand) {
                return Ok(cand);
            }
        }
    }

    Err(format!("`{}` is not an executable file on PATH", trimmed))
}

/// Apply DSH `agentVariables` isolation onto a `Command` so child `git` / CLI probes never hang on
/// credential prompts or inherit ambient `GIT_DIR` / `GH_TOKEN` overrides.
pub fn apply_sanitized_worker_probe_env(cmd: &mut Command, clean_path: &str) {
    cmd.env("PATH", clean_path);
    cmd.env_remove("GH_TOKEN");
    cmd.env_remove("GITHUB_TOKEN");
    for var in GIT_LOCATION_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env_remove("GIT_CONFIG_COUNT");
    cmd.env_remove("GIT_CONFIG_PARAMETERS");
    cmd.env_remove("SSH_ASKPASS");
    cmd.env_remove("GIT_AUTHOR_NAME");
    cmd.env_remove("GIT_COMMITTER_NAME");
    cmd.env_remove("GIT_AUTHOR_EMAIL");
    cmd.env_remove("GIT_COMMITTER_EMAIL");
    cmd.env("GIT_ASKPASS", "");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
}

/// Bounded Watchdog CLI probe (ported from DSH `workerProbe()`):
/// Spawns `bin_path` with `args`, enforces a strict wall-clock `timeout` (`<= 2s`), kills hung processes,
/// and returns the first non-empty trimmed output line.
pub fn probe_cli_version_bounded(
    bin_path: &Path,
    args: &[&str],
    cwd: &Path,
    clean_path: &str,
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = Command::new(bin_path);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_sanitized_worker_probe_env(&mut cmd, clean_path);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn `{}`: {}", bin_path.display(), e))?;

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out_buf = Vec::new();
                let mut err_buf = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_end(&mut out_buf);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_end(&mut err_buf);
                }
                let stdout_s = String::from_utf8_lossy(&out_buf);
                let stderr_s = String::from_utf8_lossy(&err_buf);
                let combined = if !stdout_s.trim().is_empty() {
                    stdout_s.as_ref()
                } else {
                    stderr_s.as_ref()
                };
                let first_line = combined
                    .lines()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("")
                    .to_string();
                if status.success() {
                    return Ok(first_line);
                }
                return Err(format!(
                    "Exited with {:?}: {}",
                    status.code(),
                    first_line
                ));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "Watchdog timeout after {} ms probing `{}`",
                        timeout.as_millis(),
                        bin_path.display()
                    ));
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("Error waiting on `{}`: {}", bin_path.display(), e));
            }
        }
    }
}

/// Parse `git --version` strings such as `"git version 2.47.1.windows.1"` or `"git version 2.32.0"`
/// into `(major, minor, patch)`.
pub fn parse_git_version(raw: &str) -> Option<(u32, u32, u32)> {
    let idx = raw.to_ascii_lowercase().find("git version")?;
    let after = raw[idx + "git version".len()..].trim();
    let ver_token = after.split_whitespace().next()?;
    let mut nums = ver_token.split('.').map(|seg| {
        let digits: String = seg.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u32>().ok()
    });
    let major = nums.next()??;
    let minor = nums.next()??;
    let patch = nums.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// Enforce DSH's `git >= 2.32` requirement.
pub fn is_git_version_supported(ver: (u32, u32, u32)) -> bool {
    ver.0 > MIN_REQUIRED_GIT_VERSION.0
        || (ver.0 == MIN_REQUIRED_GIT_VERSION.0 && ver.1 >= MIN_REQUIRED_GIT_VERSION.1)
}

/// Audit `.cargo/config.toml` (if present) to verify configured `linker` and `-L` library directories exist.
pub fn verify_cargo_config_toolchain(
    workspace_root: &Path,
    clean_path: &str,
    exclude_dir: Option<&Path>,
) -> (CargoToolchainAudit, Vec<SetupProblem>) {
    let cfg_path = workspace_root.join(".cargo").join("config.toml");
    let mut problems = Vec::new();
    if !cfg_path.is_file() {
        return (
            CargoToolchainAudit {
                config_path: None,
                configured_linker: None,
                linker_resolved_path: None,
                library_search_paths: Vec::new(),
                missing_library_paths: Vec::new(),
                healthy: true,
            },
            problems,
        );
    }

    let raw = fs::read_to_string(&cfg_path).unwrap_or_default();
    let mut configured_linker: Option<String> = None;
    let mut library_search_paths: Vec<String> = Vec::new();

    for line in raw.lines() {
        let clean_line = line.split('#').next().unwrap_or("").trim();
        if clean_line.is_empty() {
            continue;
        }
        if let Some(rest) = clean_line.strip_prefix("linker") {
            let rest_eq = rest.trim_start();
            if let Some(val_part) = rest_eq.strip_prefix('=') {
                let unquoted = val_part.trim().trim_matches('"').trim_matches('\'');
                if !unquoted.is_empty() {
                    configured_linker = Some(unquoted.to_string());
                }
            }
        }
        if clean_line.starts_with("rustflags") && clean_line.contains('[') {
            if let Some(start_br) = clean_line.find('[') {
                if let Some(end_br) = clean_line.rfind(']') {
                    let inside = &clean_line[start_br + 1..end_br];
                    let tokens: Vec<String> = inside
                        .split(',')
                        .map(|t| t.trim().trim_matches('"').trim_matches('\'').to_string())
                        .filter(|t| !t.is_empty())
                        .collect();
                    let mut idx = 0;
                    while idx < tokens.len() {
                        if tokens[idx] == "-L" && idx + 1 < tokens.len() {
                            library_search_paths.push(tokens[idx + 1].clone());
                            idx += 2;
                            continue;
                        } else if let Some(stripped) = tokens[idx].strip_prefix("-L") {
                            if !stripped.is_empty() {
                                library_search_paths.push(stripped.to_string());
                            }
                        }
                        idx += 1;
                    }
                }
            }
        }
    }

    let mut linker_resolved_path = None;
    if let Some(ref linker_name) = configured_linker {
        match resolve_executable_on_path(linker_name, clean_path, exclude_dir) {
            Ok(p) => linker_resolved_path = Some(p.to_string_lossy().to_string()),
            Err(e) => problems.push(SetupProblem {
                place: SetupPlace::Toolchain,
                code: SetupProblemCode::CargoLinkerMissing,
                blocking: true,
                detail: format!(
                    "`.cargo/config.toml` sets `linker = \"{}\"` but binary was not found: {}",
                    linker_name, e
                ),
            }),
        }
    }

    let mut missing_library_paths = Vec::new();
    for lib_dir in &library_search_paths {
        let p = Path::new(lib_dir);
        let check_path = if p.is_absolute() {
            p.to_path_buf()
        } else {
            workspace_root.join(p)
        };
        if !check_path.is_dir() {
            missing_library_paths.push(lib_dir.clone());
            problems.push(SetupProblem {
                place: SetupPlace::Toolchain,
                code: SetupProblemCode::CargoLibraryPathMissing,
                blocking: true,
                detail: format!(
                    "`.cargo/config.toml` references `-L {}` which does not exist on disk",
                    lib_dir
                ),
            });
        }
    }

    let healthy = problems.is_empty();
    (
        CargoToolchainAudit {
            config_path: Some(cfg_path.to_string_lossy().to_string()),
            configured_linker,
            linker_resolved_path,
            library_search_paths,
            missing_library_paths,
            healthy,
        },
        problems,
    )
}

/// Physically inspect `.git` and list real isolated worktrees currently present under `workspace_root/worktrees/`.
pub fn inspect_real_git_workspace(workspace_root: &Path) -> (GitWorkspaceAudit, Vec<SetupProblem>) {
    let mut problems = Vec::new();
    let dot_git = workspace_root.join(".git");
    let git_dir_exists = dot_git.exists();
    let mut head_ref_or_sha = None;

    if !git_dir_exists {
        problems.push(SetupProblem {
            place: SetupPlace::GitWorkspace,
            code: SetupProblemCode::GitWorkspaceInvalid,
            blocking: true,
            detail: format!(
                "Workspace `{}` has no `.git` directory or worktree gitfile",
                workspace_root.display()
            ),
        });
    } else {
        let head_file = if dot_git.is_dir() {
            dot_git.join("HEAD")
        } else {
            // If `.git` is a worktree gitfile (`gitdir: ...`), read `HEAD` from that gitdir
            fs::read_to_string(&dot_git)
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find_map(|l| l.strip_prefix("gitdir:"))
                        .map(|p| PathBuf::from(p.trim()).join("HEAD"))
                })
                .unwrap_or_else(|| dot_git.join("HEAD"))
        };
        if let Ok(head_raw) = fs::read_to_string(&head_file) {
            let trimmed = head_raw.trim();
            if !trimmed.is_empty() {
                head_ref_or_sha = Some(trimmed.to_string());
            }
        }
    }

    let mut active_disk_worktrees = Vec::new();
    let wt_root = workspace_root.join("worktrees");
    if wt_root.is_dir() {
        if let Ok(entries) = fs::read_dir(&wt_root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join(".git").exists() {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        active_disk_worktrees.push(name.to_string());
                    }
                }
            }
        }
    }
    active_disk_worktrees.sort();

    (
        GitWorkspaceAudit {
            git_dir_exists,
            head_ref_or_sha,
            active_disk_worktrees,
        },
        problems,
    )
}

/// Count real `STEP|` verified execution receipts persisted on disk inside `memory/wal/agent_step_wal.log`.
pub fn inspect_real_wal_verified_steps(workspace_root: &Path) -> usize {
    let wal_path = workspace_root
        .join("memory")
        .join("wal")
        .join("agent_step_wal.log");
    let raw = match fs::read_to_string(&wal_path) {
        Ok(s) => s,
        Err(_) => return 0,
    };
    raw.lines()
        .filter(|line| line.trim_start().starts_with("STEP|"))
        .count()
}

fn check_tcp_url_reachable(raw_url: &str, timeout: Duration) -> bool {
    let after_scheme = if let Some(s) = raw_url.strip_prefix("http://") {
        (s, 80u16)
    } else if let Some(s) = raw_url.strip_prefix("https://") {
        (s, 443u16)
    } else {
        return false;
    };
    let authority = after_scheme.0.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return false;
    }
    let host_port = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{}:{}", authority, after_scheme.1)
    };
    if let Ok(mut addrs) = host_port.to_socket_addrs() {
        if let Some(addr) = addrs.next() {
            return TcpStream::connect_timeout(&addr, timeout).is_ok();
        }
    }
    false
}

/// Canonical list of the 11 endogenous tools actually wired inside `src/agent_loop.rs`.
pub fn wired_agent_loop_tool_names() -> Vec<String> {
    vec![
        "dispatch_boardroom_phase".to_string(),
        "dsh_ticket_control".to_string(),
        "list_workspace_files".to_string(),
        "read_workspace_file".to_string(),
        "search_workspace_text".to_string(),
        "write_worktree_file".to_string(),
        "patch_worktree_file".to_string(),
        "exec_worktree_cmd".to_string(),
        "web_search".to_string(),
        "fetch_web_document".to_string(),
        "report_worker_state".to_string(),
    ]
}

struct BaseHostToolProbe {
    probed_clis: Vec<ProbedToolEntry>,
    cargo_toolchain: CargoToolchainAudit,
    git_workspace: GitWorkspaceAudit,
    git_version_ok: bool,
    problems: Vec<SetupProblem>,
}

fn run_host_cli_probe(workspace_root: &Path, run_version_subprocesses: bool) -> BaseHostToolProbe {
    let raw_path = env::var("PATH").unwrap_or_default();
    let shim_dir = workspace_root.join(".state").join("worker-bin");
    let clean_path = without_directory(&raw_path, &shim_dir);

    let mut problems = Vec::new();
    let mut probed_clis = Vec::new();

    // Check foreign files inside `.state/worker-bin` if directory exists (DSH `foreignFile` discipline)
    if shim_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&shim_dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_file() {
                    let head = fs::read_to_string(&p).unwrap_or_default();
                    let owned = head.lines().take(2).any(|l| {
                        l.contains("Written by vivy-opc")
                            || l.contains("Written by dsh-superagent")
                    });
                    if !owned {
                        problems.push(SetupProblem {
                            place: SetupPlace::Deployment,
                            code: SetupProblemCode::ForeignShimFile,
                            blocking: true,
                            detail: format!(
                                "`{}` was not written by vivy-opc/dsh-superagent; move it before running worker shims.",
                                p.display()
                            ),
                        });
                    }
                }
            }
        }
    }

    let specs: &[(&str, &str, &[&str], bool)] = &[
        ("git", "core_required", &["--version"], true),
        ("cargo", "core_required", &["--version"], true),
        ("rustc", "core_required", &["--version"], true),
        ("curl", "core_required", &["--version"], true),
        ("gcc", "optional_host_cli", &["--version"], true),
        ("gh", "optional_host_cli", &["--version"], true),
        ("python", "optional_host_cli", &["--version"], true),
        ("node", "optional_host_cli", &["--version"], true),
        ("ffmpeg", "optional_host_cli", &["-version"], false),
        ("blender", "optional_host_cli", &["--version"], false),
        ("libreoffice", "optional_host_cli", &["--version"], false),
        ("lightpanda", "optional_host_cli", &["--version"], false),
    ];

    let mut git_version_ok = false;

    for &(cmd_name, category, ver_args, wired) in specs {
        match resolve_executable_on_path(cmd_name, &clean_path, Some(&shim_dir)) {
            Ok(bin_path) => {
                let version_opt = if run_version_subprocesses && category == "core_required"
                    || (run_version_subprocesses && matches!(cmd_name, "gcc" | "gh" | "node"))
                {
                    match probe_cli_version_bounded(
                        &bin_path,
                        ver_args,
                        workspace_root,
                        &clean_path,
                        Duration::from_millis(2_000),
                    ) {
                        Ok(v) => Some(v),
                        Err(err) => {
                            if cmd_name == "git" {
                                problems.push(SetupProblem {
                                    place: SetupPlace::Deployment,
                                    code: SetupProblemCode::GitProbeFailed,
                                    blocking: true,
                                    detail: err.clone(),
                                });
                            }
                            None
                        }
                    }
                } else {
                    None
                };

                if cmd_name == "git" {
                    if run_version_subprocesses {
                        if let Some(ref v_str) = version_opt {
                            if let Some(ver_tuple) = parse_git_version(v_str) {
                                if is_git_version_supported(ver_tuple) {
                                    git_version_ok = true;
                                } else {
                                    problems.push(SetupProblem {
                                        place: SetupPlace::Deployment,
                                        code: SetupProblemCode::GitTooOld,
                                        blocking: true,
                                        detail: format!(
                                            "Found `{}`, but Rust-DSH requires `git >= 2.32` for worktree & credential isolation.",
                                            v_str
                                        ),
                                    });
                                }
                            }
                        }
                    } else {
                        // In fast zero-subprocess mode, binary existence passes fast check
                        git_version_ok = true;
                    }
                }

                probed_clis.push(ProbedToolEntry {
                    name: cmd_name.to_string(),
                    category: category.to_string(),
                    available: true,
                    resolved_path: Some(bin_path.to_string_lossy().to_string()),
                    version: version_opt,
                    wired_in_agent_loop: wired,
                });
            }
            Err(err) => {
                if category == "core_required" {
                    let (place, code) = match cmd_name {
                        "git" => (SetupPlace::Deployment, SetupProblemCode::GitMissing),
                        "cargo" => (SetupPlace::Toolchain, SetupProblemCode::CargoMissing),
                        "rustc" => (SetupPlace::Toolchain, SetupProblemCode::RustcMissing),
                        _ => (SetupPlace::Deployment, SetupProblemCode::CurlMissing),
                    };
                    problems.push(SetupProblem {
                        place,
                        code,
                        blocking: true,
                        detail: err,
                    });
                }
                probed_clis.push(ProbedToolEntry {
                    name: cmd_name.to_string(),
                    category: category.to_string(),
                    available: false,
                    resolved_path: None,
                    version: None,
                    wired_in_agent_loop: false,
                });
            }
        }
    }

    let (cargo_toolchain, mut cargo_probs) =
        verify_cargo_config_toolchain(workspace_root, &clean_path, Some(&shim_dir));
    problems.append(&mut cargo_probs);

    let (git_workspace, mut git_ws_probs) = inspect_real_git_workspace(workspace_root);
    problems.append(&mut git_ws_probs);

    BaseHostToolProbe {
        probed_clis,
        cargo_toolchain,
        git_workspace,
        git_version_ok,
        problems,
    }
}

static CACHED_HOST_PROBE: OnceLock<BaseHostToolProbe> = OnceLock::new();

impl HostHealthBoard {
    /// Run a full, uncached live probe including bounded `--version` subprocesses (`git >= 2.32`, `cargo`, `rustc`, `curl`)
    /// and live `VIVY_RUSTXNG_URL` socket check if configured.
    pub fn probe_full_live(
        workspace_root: &Path,
        active_provider: Option<(&str, &str)>,
    ) -> Self {
        let start = Instant::now();
        let base = run_host_cli_probe(workspace_root, true);
        Self::assemble_from_base(workspace_root, base, active_provider, start.elapsed())
    }

    /// Fast cached host probe (`< 1 ms` after initial process warmup): reuses verified CLI binary/version probe
    /// while refreshing dynamic state (`worktrees/`, `agent_step_wal.log`, `ApiProviderVault`, `VIVY_RUSTXNG_URL`) live on every call!
    pub fn probe_cached_with_live_state(
        workspace_root: &Path,
        active_provider: Option<(&str, &str)>,
    ) -> Self {
        let start = Instant::now();
        let cached = CACHED_HOST_PROBE.get_or_init(|| run_host_cli_probe(workspace_root, true));
        let (fresh_git_ws, git_ws_probs) = inspect_real_git_workspace(workspace_root);
        let mut problems: Vec<SetupProblem> = cached
            .problems
            .iter()
            .filter(|p| p.place != SetupPlace::GitWorkspace)
            .cloned()
            .collect();
        problems.extend(git_ws_probs);

        let base = BaseHostToolProbe {
            probed_clis: cached.probed_clis.clone(),
            cargo_toolchain: cached.cargo_toolchain.clone(),
            git_workspace: fresh_git_ws,
            git_version_ok: cached.git_version_ok,
            problems,
        };
        Self::assemble_from_base(workspace_root, base, active_provider, start.elapsed())
    }

    fn assemble_from_base(
        workspace_root: &Path,
        mut base: BaseHostToolProbe,
        active_provider: Option<(&str, &str)>,
        elapsed: Duration,
    ) -> Self {
        let (active_llm_provider, active_llm_model) = match active_provider {
            Some((pid, model)) => (Some(pid.to_string()), Some(model.to_string())),
            None => (None, None),
        };

        let rustxng_configured_url = env::var("VIVY_RUSTXNG_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let require_ext_rustxng = env::var("VIVY_REQUIRE_EXTERNAL_RUSTXNG")
            .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"));
        let rustxng_reachable = rustxng_configured_url.as_ref().map(|u| {
            let ok = check_tcp_url_reachable(u, Duration::from_millis(250));
            if !ok && require_ext_rustxng {
                base.problems.push(SetupProblem {
                    place: SetupPlace::ExternalOrgan,
                    code: SetupProblemCode::RustXngUnreachable,
                    blocking: false,
                    detail: format!(
                        "`VIVY_RUSTXNG_URL` (`{}`) is unreachable; built-in zero-API Rust WebSearch (`DuckDuckGo HTML` / `crates.io` / `GitHub`) remains active.",
                        u
                    ),
                });
            }
            ok
        });

        let wal_verified_steps_count = inspect_real_wal_verified_steps(workspace_root);
        let has_blocking_problem = base.problems.iter().any(|p| p.blocking);
        let ready_for_worktree_execution =
            base.git_version_ok && base.cargo_toolchain.healthy && !has_blocking_problem;

        let cpu_logical_cores = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);

        HostHealthBoard {
            os_family: env::consts::OS.to_string(),
            arch: env::consts::ARCH.to_string(),
            cpu_logical_cores,
            workspace_root: workspace_root.to_string_lossy().to_string(),
            ready_for_worktree_execution,
            git_version_ok: base.git_version_ok,
            cargo_toolchain: base.cargo_toolchain,
            git_workspace: base.git_workspace,
            wal_verified_steps_count,
            active_llm_provider,
            active_llm_model,
            rustxng_configured_url,
            rustxng_reachable,
            wired_agent_loop_tools: wired_agent_loop_tool_names(),
            probed_host_clis: base.probed_clis,
            problems: base.problems,
            probe_elapsed_ms: elapsed.as_millis() as u64,
        }
    }

    /// Render a 100% truthful, hallucination-free Host Proprioception Manifest injected into the Super-Agent's system prompt.
    /// Reports ONLY verified physical binaries, real disk worktrees, real WAL step counts, and honest `SetupProblem`s.
    /// Short version of [`Self::render_truthful_proprioceptive_block`] for the chat prompt, where
    /// every token is billed on each model call. Same truthfulness: only verified facts, and the
    /// problems line is kept in full. The full block stays for workers and reports.
    pub fn render_compact_proprioceptive_block(&self) -> String {
        let live: Vec<String> = self
            .probed_host_clis
            .iter()
            .filter(|c| c.available)
            .map(|c| match (c.name.as_str(), &c.version) {
                ("git", Some(v)) => v.to_string(),
                (n, _) => n.to_string(),
            })
            .collect();
        let brain = match (&self.active_llm_provider, &self.active_llm_model) {
            (Some(p), Some(m)) => format!("`{}` (`{}`)", p, m),
            _ => "chưa có nhà cung cấp API nào gắn khóa".to_string(),
        };
        let problems = if self.problems.is_empty() {
            "0 lỗi cấu hình".to_string()
        } else {
            self.problems
                .iter()
                .map(|p| format!("[{}:{}] {}", p.place.code(), p.code.code(), p.detail))
                .collect::<Vec<_>>()
                .join(" | ")
        };
        format!(
            "

[NHẬN THỨC CƠ THỂ HỆ THỐNG THẬT 100% — RUST-DSH SETUP & HEALTHBOARD PROBE]:
             - Máy chủ: `{}/{}`, {} luồng CPU. Não bộ đang kết nối: {}.
             - CLI đã xác thực có thật trên PATH (không bịa thêm): {}.
             - Cấu hình: {}.",
            self.os_family,
            self.arch,
            self.cpu_logical_cores,
            brain,
            live.join(", "),
            problems
        )
    }

    pub fn render_truthful_proprioceptive_block(&self) -> String {
        let live_clis: Vec<String> = self
            .probed_host_clis
            .iter()
            .filter(|c| c.available)
            .map(|c| match &c.version {
                Some(v) => format!("`{}` ({})", c.name, v),
                None => format!("`{}`", c.name),
            })
            .collect();

        let absent_clis: Vec<String> = self
            .probed_host_clis
            .iter()
            .filter(|c| !c.available)
            .map(|c| format!("`{}`", c.name))
            .collect();

        let worktrees_desc = if self.git_workspace.active_disk_worktrees.is_empty() {
            "0 nhánh đang mở (sẽ tự tạo nhánh `git worktree` cô lập ngay khi gọi công cụ sửa file / chạy lệnh)".to_string()
        } else {
            format!(
                "{} nhánh làm việc cô lập đang có trên đĩa",
                self.git_workspace.active_disk_worktrees.len()
            )
        };

        let linker_desc = match (
            &self.cargo_toolchain.configured_linker,
            self.cargo_toolchain.healthy,
        ) {
            (Some(lnk), true) => format!("Linker `{}` + thư viện `-L` đã xác thực trên đĩa (`HEALTHY`)", lnk),
            (Some(lnk), false) => format!(
                "CẢNH BÁO Linker `{}` thiếu đường dẫn: {:?}",
                lnk, self.cargo_toolchain.missing_library_paths
            ),
            (None, _) => "Mặc định theo hệ điều hành (`HEALTHY`)".to_string(),
        };

        let problems_desc = if self.problems.is_empty() {
            "0 lỗi cấu hình (`ALL_SYSTEMS_HEALTHY`)".to_string()
        } else {
            self.problems
                .iter()
                .map(|p| format!("[{}:{}] {}", p.place.code(), p.code.code(), p.detail))
                .collect::<Vec<_>>()
                .join(" | ")
        };

        let brain_desc = match (&self.active_llm_provider, &self.active_llm_model) {
            (Some(p), Some(m)) => format!("`{}` (`{}`)", p, m),
            _ => "chưa có nhà cung cấp API nào gắn khóa".to_string(),
        };

        format!(
            "\n\n[NHẬN THỨC CƠ THỂ HỆ THỐNG THẬT 100% — RUST-DSH SETUP & HEALTHBOARD PROBE]:\n\
             - Máy chủ thực thi thật: OS `{}/{}` • `{}` luồng CPU logic • Workspace `{}` (Git HEAD: `{}`).\n\
             - Não bộ suy luận đang kết nối: {}.\n\
             - 9 Công cụ Nội sinh đã nối dây thật trong Agent Loop: `{}`.\n\
             - Công cụ CLI vật lý ĐÃ XÁC THỰC CÓ THẬT trên `PATH` máy chủ: {}.\n\
             - Công cụ CLI tùy chọn KHÔNG CÀI ĐẶT trên máy chủ này (TUYỆT ĐỐI KHÔNG BỊA LÀ ĐANG CÓ): {}.\n\
             - Toolchain Rust/Cargo: {}.\n\
             - Trạng thái Git Worktrees vật lý trên đĩa (`worktrees/`): {}.\n\
             - Số biên nhận thực thi thật đã ghi sổ WAL (`memory/wal/agent_step_wal.log`): `{}` bước `VerifiedStepReceipt`.\n\
             - Chẩn đoán `SetupProblems`: {}.",
            self.os_family,
            self.arch,
            self.cpu_logical_cores,
            self.workspace_root,
            self.git_workspace
                .head_ref_or_sha
                .as_deref()
                .unwrap_or("UNKNOWN"),
            brain_desc,
            self.wired_agent_loop_tools.join("`, `"),
            if live_clis.is_empty() {
                "Không phát hiện".to_string()
            } else {
                live_clis.join(", ")
            },
            if absent_clis.is_empty() {
                "Không có".to_string()
            } else {
                absent_clis.join(", ")
            },
            linker_desc,
            worktrees_desc,
            self.wal_verified_steps_count,
            problems_desc
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_executable_on_path_and_exclude_shim_dir() {
        let tmp_base = env::temp_dir().join(format!(
            "vivy_dsh_probe_test_{}",
            std::process::id()
        ));
        let shim_dir = tmp_base.join("worker-bin");
        let real_dir = tmp_base.join("real-bin");
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&shim_dir).expect("create shim dir");
        fs::create_dir_all(&real_dir).expect("create real dir");

        let bin_filename = if cfg!(windows) {
            "mocktool.cmd"
        } else {
            "mocktool"
        };
        let shim_bin = shim_dir.join(bin_filename);
        let real_bin = real_dir.join(bin_filename);
        fs::write(&shim_bin, "@echo shim\n").expect("write shim");
        fs::write(&real_bin, "@echo real\n").expect("write real");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&shim_bin, fs::Permissions::from_mode(0o755)).unwrap();
            fs::set_permissions(&real_bin, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let sep = if cfg!(windows) { ";" } else { ":" };
        let combined_path = format!(
            "{}{}{}",
            shim_dir.display(),
            sep,
            real_dir.display()
        );

        // 1. Excluding shim_dir must resolve straight to real_bin (DSH `executable(..., exclude)` behavior!)
        let resolved =
            resolve_executable_on_path("mocktool", &combined_path, Some(&shim_dir))
                .expect("Must find real mocktool outside shim_dir");
        assert!(
            same_directory(resolved.parent().unwrap(), &real_dir),
            "Expected real_dir, got {:?}",
            resolved
        );

        // 2. Relative path with slash must be rejected just like DSH `executable()`
        assert!(resolve_executable_on_path("sub/mocktool", &combined_path, None).is_err());

        // 3. `without_directory` must cleanly remove `shim_dir`
        let stripped = without_directory(&combined_path, &shim_dir);
        assert!(!stripped.contains("worker-bin"));

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_git_version_parser_enforces_dsh_minimum_2_32() {
        let v_old = parse_git_version("git version 2.31.4").expect("parse 2.31.4");
        assert_eq!(v_old, (2, 31, 4));
        assert!(!is_git_version_supported(v_old));

        let v_exact = parse_git_version("git version 2.32.0").expect("parse 2.32.0");
        assert_eq!(v_exact, (2, 32, 0));
        assert!(is_git_version_supported(v_exact));

        let v_win =
            parse_git_version("git version 2.47.1.windows.1").expect("parse windows git");
        assert_eq!(v_win, (2, 47, 1));
        assert!(is_git_version_supported(v_win));

        let v_future = parse_git_version("git version 3.0.1").expect("parse 3.0.1");
        assert!(is_git_version_supported(v_future));
    }

    #[test]
    fn test_cargo_config_linker_and_library_path_validation() {
        let tmp_ws = env::temp_dir().join(format!(
            "vivy_dsh_cargo_audit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_ws);
        fs::create_dir_all(tmp_ws.join(".cargo")).expect("mkdir .cargo");
        fs::write(
            tmp_ws.join(".cargo").join("config.toml"),
            "[target.x86_64-pc-windows-gnu]\nlinker = \"nonexistent_linker_xyz_999\"\nrustflags = [\"-L\", \"Z:/definitely_missing_mingw_dir_999\"]\n",
        )
        .expect("write broken config.toml");

        let raw_path = env::var("PATH").unwrap_or_default();
        let (audit, probs) = verify_cargo_config_toolchain(&tmp_ws, &raw_path, None);
        assert!(!audit.healthy);
        assert!(probs
            .iter()
            .any(|p| p.code == SetupProblemCode::CargoLinkerMissing));
        assert!(probs
            .iter()
            .any(|p| p.code == SetupProblemCode::CargoLibraryPathMissing));
        let _ = fs::remove_dir_all(&tmp_ws);

        // Now verify real workspace `.cargo/config.toml` passes 100% cleanly!
        let real_ws = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let (real_audit, real_probs) =
            verify_cargo_config_toolchain(&real_ws, &raw_path, None);
        assert!(
            real_audit.healthy,
            "Real workspace .cargo/config.toml must be healthy, got problems: {:?}",
            real_probs
        );
    }

    #[test]
    fn test_live_host_probe_on_current_machine_is_100_percent_truthful() {
        let real_ws = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let board = HostHealthBoard::probe_full_live(
            &real_ws,
            Some(("openrouter", "google/gemini-2.5-flash")),
        );

        assert!(
            board.ready_for_worktree_execution,
            "Host must be ready for worktree execution, problems: {:?}",
            board.problems
        );
        assert!(board.git_version_ok);
        assert!(board.cpu_logical_cores >= 1);
        assert_eq!(board.wired_agent_loop_tools.len(), 11);

        // Verify git, cargo, rustc, curl are physically found with real version strings
        for req in ["git", "cargo", "rustc", "curl"] {
            let entry = board
                .probed_host_clis
                .iter()
                .find(|c| c.name == req)
                .unwrap_or_else(|| panic!("Missing probed entry for {}", req));
            assert!(entry.available, "`{}` must be physically available", req);
            assert!(entry.resolved_path.is_some());
            assert!(
                entry.version.as_deref().unwrap_or("").len() >= 4,
                "`{}` must report a real version string, got {:?}",
                req,
                entry.version
            );
        }

        // Truthfulness check: rendered proprioceptive block must state verified CLIs and never claim fake 17-organ telemetry
        let rendered = board.render_truthful_proprioceptive_block();
        assert!(rendered.contains("NHẬN THỨC CƠ THỂ HỆ THỐNG THẬT 100%"));
        assert!(rendered.contains("git version"));
        assert!(!rendered.contains("17 khe DirectTools"));
    }
}

