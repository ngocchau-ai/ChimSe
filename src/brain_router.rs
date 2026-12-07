//! Brain router: the single place that decides which brain serves a turn.
//!
//! * Each task carries a brain choice made by the owner when assigning it: `api` or `vivy` (D1).
//!   A task without a choice is not guessed: the caller must ask again ([`RouteError::MissingBrainChoice`]).
//! * `api`: walk the owner's provider order (D6), skipping disabled providers, providers without a
//!   key and providers closed for the day (quota, D3). When none is usable, fail over to Vivy with a
//!   label (D4); when Vivy is not ready either, the task holds honestly.
//! * `vivy`: Vivy MoE only. Not ready means hold, never a silent switch to an API.
//! * Idle (no task): autonomy runs on Vivy only and pauses when Vivy is not ready; it never uses APIs.
//! * Dense stays locked (owner rule of 03/12/2026): any endpoint on the dense experiment port is refused.
//!
//! Selection is pure: provider state and Vivy readiness are inputs, and Vivy readiness is a closure
//! called only when the route actually needs Vivy, so an `api` turn with an open provider never probes it.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Default owner form of address used in greetings when the policy does not set one.
pub const DEFAULT_OWNER_NAME: &str = "chủ sở hữu";
/// Policy file, relative to the workspace root. Holds no API keys.
pub const POLICY_REL_PATH: &str = "config/brain_policy.json";
/// Environment override for the brain choice of every task (`api` | `vivy`).
pub const MODE_ENV_VAR: &str = "VIVY_OPC_BRAIN_MODE";

static OWNER_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Set the owner form of address once at startup (from [`BrainPolicy::owner_name`]).
pub fn set_owner_name(name: &str) {
    let clean = name.trim();
    if !clean.is_empty() {
        let _ = OWNER_NAME.set(clean.to_string());
    }
}

/// Owner form of address used in replies and prompts (default [`DEFAULT_OWNER_NAME`]).
pub fn owner_name() -> &'static str {
    OWNER_NAME.get().map_or(DEFAULT_OWNER_NAME, String::as_str)
}

/// Replace `@OWNER@` with the owner form of address and `@Owner@` with it capitalized
/// (sentence start). Text without the tokens is returned unchanged.
pub fn personalize(text: &str) -> String {
    if !text.contains("@OWNER@") && !text.contains("@Owner@") {
        return text.to_string();
    }
    let name = owner_name();
    let mut chars = name.chars();
    let capitalized = match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    text.replace("@OWNER@", name)
        .replace("@Owner@", &capitalized)
}

/// Brain chosen by the owner for one task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskBrain {
    Api,
    Vivy,
}

impl TaskBrain {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "api" => Some(Self::Api),
            "vivy" => Some(Self::Vivy),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Vivy => "vivy",
        }
    }
}

/// What the router is asked to serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteRequest {
    /// A task with the owner's brain choice.
    Task(TaskBrain),
    /// No task in the queue: autonomous work, Vivy only.
    Idle,
}

/// Where a turn is served from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrainSource {
    ExternalApi { provider_id: String },
    VivyMoe { endpoint: String },
}

impl BrainSource {
    /// Telemetry value of `brain_source`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ExternalApi { .. } => "external_api",
            Self::VivyMoe { .. } => "vivy_moe",
        }
    }

    /// Score label: results from an API are never counted as Vivy's score.
    pub fn score_label(&self) -> &'static str {
        match self {
            Self::ExternalApi { .. } => "api_run",
            Self::VivyMoe { .. } => "vivy_moe",
        }
    }
}

/// One provider in the owner's ordered list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPolicy {
    pub provider_id: String,
    pub enabled: bool,
}

/// Owner policy, edited from the UI (D6). Contains no keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainPolicy {
    #[serde(default = "default_owner_name")]
    pub owner_name: String,
    /// Providers tried in this order for `api` tasks.
    #[serde(default = "default_provider_order")]
    pub provider_order: Vec<ProviderPolicy>,
    /// Vivy MoE engine endpoint, once one exists.
    #[serde(default)]
    pub vivy_endpoint: Option<String>,
    /// Brain for chat turns in the owner console (set in Settings; per-message choice comes in P1.7).
    #[serde(default = "default_chat_brain")]
    pub chat_brain: TaskBrain,
    /// Token ceiling for one API chat turn or one API ticket run (prompt + completion).
    /// The agent loop stops with `TOKEN_BUDGET_EXCEEDED` when a run goes past it.
    #[serde(default = "default_token_cap_per_task")]
    pub token_cap_per_task: u64,
    /// Client-side limits per provider key (free tiers). Providers not listed are unlimited.
    #[serde(default = "default_provider_limits")]
    pub provider_limits: std::collections::BTreeMap<String, crate::quota_tracker::ProviderLimits>,
    /// Owner intake mode for incoming messages (`off` / `observe` / `auto`, default `auto`).
    #[serde(default)]
    pub intake_mode: crate::gateway::IntakeMode,
    /// Idle autonomy on the API brain (D1 changed by the owner, 2026-12-07): switch and pacing.
    #[serde(default)]
    pub idle_autonomy: crate::idle_autonomy::IdleAutonomyPolicy,
}

/// Default limits: the two Gemini free-tier keys (separate accounts, separate quotas).
fn default_provider_limits() -> std::collections::BTreeMap<String, crate::quota_tracker::ProviderLimits> {
    ["google-gemini", "google-gemini-2"]
        .into_iter()
        .map(|id| (id.to_string(), crate::quota_tracker::GEMINI_FREE_TIER))
        .collect()
}

/// Default ceiling per task: 300k tokens.
pub const DEFAULT_TOKEN_CAP_PER_TASK: u64 = 300_000;

fn default_token_cap_per_task() -> u64 {
    DEFAULT_TOKEN_CAP_PER_TASK
}

fn default_owner_name() -> String {
    DEFAULT_OWNER_NAME.to_string()
}

fn default_chat_brain() -> TaskBrain {
    TaskBrain::Api
}

/// Provider ids of decision D3, in the default order. They match the key vault ids.
pub const DEFAULT_PROVIDER_IDS: [&str; 3] = ["google-gemini", "qwen-dashscope", "deepseek-direct"];

fn default_provider_order() -> Vec<ProviderPolicy> {
    DEFAULT_PROVIDER_IDS
        .iter()
        .map(|id| ProviderPolicy {
            provider_id: (*id).to_string(),
            enabled: true,
        })
        .collect()
}

impl Default for BrainPolicy {
    fn default() -> Self {
        Self {
            owner_name: default_owner_name(),
            provider_order: default_provider_order(),
            vivy_endpoint: None,
            chat_brain: default_chat_brain(),
            token_cap_per_task: default_token_cap_per_task(),
            provider_limits: default_provider_limits(),
            intake_mode: crate::gateway::IntakeMode::Auto,
            idle_autonomy: crate::idle_autonomy::IdleAutonomyPolicy::default(),
        }
    }
}

impl BrainPolicy {
    /// Load `config/brain_policy.json`; a missing file gives the default policy.
    pub fn load(workspace_root: &Path) -> Result<Self, String> {
        Self::load_file(&workspace_root.join(POLICY_REL_PATH))
    }

    /// Load a policy file; a missing file gives the default policy.
    pub fn load_file(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    pub fn save(&self, workspace_root: &Path) -> Result<(), String> {
        self.save_file(&workspace_root.join(POLICY_REL_PATH))
    }

    /// Write the policy to a file (pretty JSON, no keys).
    pub fn save_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// Put a provider first in the order and enable it (owner marked it primary).
    pub fn promote_provider(&mut self, provider_id: &str) {
        self.provider_order.retain(|p| p.provider_id != provider_id);
        self.provider_order.insert(
            0,
            ProviderPolicy {
                provider_id: provider_id.to_string(),
                enabled: true,
            },
        );
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: number of Vivy probes made on this thread.
    pub static PROBE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test hook: Vivy probes made so far on the current thread.
#[cfg(test)]
pub fn probe_calls_on_this_thread() -> usize {
    PROBE_CALLS.with(|c| c.get())
}

/// Endpoint label of the native Vivy engine reached through `vivy1_bridge`.
pub const VIVY_NATIVE_ENDPOINT: &str = "local://vivy1-native";

/// Full readiness report of the Vivy engine, for status screens (`--status`, Telegram `/status`).
/// Read-only: it never picks a brain; routing goes through [`select`].
pub fn vivy_status_report() -> crate::vivy1_bridge::Vivy1ReadinessStatus {
    let cfg = crate::vivy1_bridge::Vivy1BrainConfig::default();
    crate::vivy1_bridge::probe_vivy1_brain_readiness(&cfg)
}

/// Vivy readiness through the native engine adapter (`vivy1_bridge`, Cautreo MoE shards).
/// The only place outside the adapter that probes the Vivy brain.
pub fn vivy_native_readiness() -> VivyReadiness {
    #[cfg(test)]
    PROBE_CALLS.with(|c| c.set(c.get() + 1));
    let probe = vivy_status_report();
    if probe.ready {
        VivyReadiness::Ready {
            endpoint: VIVY_NATIVE_ENDPOINT.to_string(),
        }
    } else {
        VivyReadiness::NotReady {
            reason: probe.blocking_reasons.join("; "),
        }
    }
}

/// Live state of one provider, from the key vault and the quota tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRuntime {
    pub provider_id: String,
    pub has_key: bool,
    /// Unix seconds until which the provider is closed for the day (quota reached).
    pub closed_until: Option<u64>,
}

/// Vivy MoE readiness, reported by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VivyReadiness {
    Ready { endpoint: String },
    NotReady { reason: String },
}

/// Why a provider was passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedSource {
    pub source: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecision {
    pub source: BrainSource,
    /// Sources tried before this one, in order, with the reason each was skipped.
    pub fallback_from: Vec<SkippedSource>,
    /// The brain choice came from `VIVY_OPC_BRAIN_MODE`, not from the task.
    pub forced_by_env: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    /// Task carries no brain choice: ask the owner, do not guess.
    MissingBrainChoice,
    /// Brain choice is not `api` or `vivy`.
    InvalidBrainChoice(String),
    /// A configured endpoint points at the dense experiment port.
    DenseLocked { endpoint: String },
    /// No allowed source can serve now: the task waits (or autonomy pauses), nothing is faked.
    Hold {
        reason: String,
        tried: Vec<SkippedSource>,
    },
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingBrainChoice => {
                write!(f, "task has no brain choice (api | vivy): ask the owner")
            }
            Self::InvalidBrainChoice(s) => {
                write!(f, "invalid brain choice `{s}` (expected api | vivy)")
            }
            Self::DenseLocked { endpoint } => {
                write!(f, "dense is locked: refusing endpoint {endpoint}")
            }
            Self::Hold { reason, tried } => {
                write!(f, "hold: {reason}")?;
                for t in tried {
                    write!(f, "; {}: {}", t.source, t.reason)?;
                }
                Ok(())
            }
        }
    }
}

/// Read a task's brain field. `None`/empty is [`RouteError::MissingBrainChoice`].
pub fn parse_task_brain(field: Option<&str>) -> Result<TaskBrain, RouteError> {
    match field.map(str::trim) {
        None | Some("") => Err(RouteError::MissingBrainChoice),
        Some(s) => TaskBrain::parse(s).ok_or_else(|| RouteError::InvalidBrainChoice(s.to_string())),
    }
}

/// Split a leading `api` / `vivy` word off a command text (`"vivy sửa lỗi"` -> `(Some(Vivy), "sửa lỗi")`).
/// Without such a word the text is returned whole with `None`.
pub fn split_brain_prefix(text: &str) -> (Option<TaskBrain>, &str) {
    let t = text.trim();
    let (head, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    match TaskBrain::parse(head) {
        Some(b) => (Some(b), rest.trim()),
        None => (None, t),
    }
}

/// Brain of a task created from a chat turn: the owner's chat brain choice in the saved policy.
pub fn chat_brain_from_policy(workspace_root: &Path) -> TaskBrain {
    BrainPolicy::load(workspace_root)
        .map(|p| p.chat_brain)
        .unwrap_or_else(|_| default_chat_brain())
}

/// Owner prompt asking which brain a task should use (D3: never guess).
pub fn ask_brain_choice_message() -> String {
    personalize("@Owner@ chọn giúp em não cho việc này: api hoặc vivy ạ.")
}

/// Brain override from `VIVY_OPC_BRAIN_MODE`, if set to a valid value.
pub fn env_override() -> Option<TaskBrain> {
    std::env::var(MODE_ENV_VAR)
        .ok()
        .and_then(|v| TaskBrain::parse(&v))
}

/// Port of an `http(s)://host:port/...` endpoint, if explicit.
fn endpoint_port(endpoint: &str) -> Option<u16> {
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (_, port) = authority.rsplit_once(':')?;
    port.parse().ok()
}

/// True when the endpoint targets the dense experiment server.
pub fn is_dense_endpoint(endpoint: &str) -> bool {
    endpoint_port(endpoint) == Some(crate::vivy27_lane::DENSE_EXPERIMENT_PORT)
}

/// Decide the source for one turn.
///
/// `override_brain` is [`env_override`] (passed in so tests stay hermetic). `vivy_probe` is called
/// at most once, and only when the route needs Vivy.
pub fn select(
    request: RouteRequest,
    override_brain: Option<TaskBrain>,
    policy: &BrainPolicy,
    providers: &[ProviderRuntime],
    now_unix: u64,
    vivy_probe: impl FnOnce() -> VivyReadiness,
) -> Result<RouteDecision, RouteError> {
    if let Some(ep) = policy
        .vivy_endpoint
        .as_deref()
        .filter(|ep| is_dense_endpoint(ep))
    {
        return Err(RouteError::DenseLocked {
            endpoint: ep.to_string(),
        });
    }

    let (brain, forced_by_env) = match (request, override_brain) {
        (RouteRequest::Idle, _) => {
            return vivy_only(
                vivy_probe,
                Vec::new(),
                false,
                "autonomy paused: Vivy brain not ready",
            );
        }
        (RouteRequest::Task(_), Some(forced)) => (forced, true),
        (RouteRequest::Task(chosen), None) => (chosen, false),
    };

    match brain {
        TaskBrain::Vivy => vivy_only(
            vivy_probe,
            Vec::new(),
            forced_by_env,
            "Vivy brain not ready",
        ),
        TaskBrain::Api => {
            let mut skipped = Vec::new();
            for p in &policy.provider_order {
                let reason = provider_skip_reason(p, providers, now_unix);
                match reason {
                    None => {
                        return Ok(RouteDecision {
                            source: BrainSource::ExternalApi {
                                provider_id: p.provider_id.clone(),
                            },
                            fallback_from: skipped,
                            forced_by_env,
                        });
                    }
                    Some(reason) => skipped.push(SkippedSource {
                        source: format!("api:{}", p.provider_id),
                        reason,
                    }),
                }
            }
            // D4: every API provider is unusable, fail over to Vivy with a label.
            vivy_only(
                vivy_probe,
                skipped,
                forced_by_env,
                "no API provider open and Vivy brain not ready",
            )
        }
    }
}

/// Route when the API provider was already resolved upstream (the worker pool receives credentials
/// from the dispatcher, which asked [`select`] through the vault). `api_label` is `Some(label)` when
/// usable credentials exist. Same failover and hold rules as [`select`].
pub fn select_with_resolved_api(
    request: RouteRequest,
    api_label: Option<&str>,
    vivy_probe: impl FnOnce() -> VivyReadiness,
) -> Result<RouteDecision, RouteError> {
    let label = api_label.unwrap_or("upstream");
    let policy = BrainPolicy {
        provider_order: vec![ProviderPolicy {
            provider_id: label.to_string(),
            enabled: true,
        }],
        ..BrainPolicy::default()
    };
    let providers = [ProviderRuntime {
        provider_id: label.to_string(),
        has_key: api_label.is_some(),
        closed_until: None,
    }];
    select(request, None, &policy, &providers, 0, vivy_probe)
}

fn provider_skip_reason(
    p: &ProviderPolicy,
    providers: &[ProviderRuntime],
    now_unix: u64,
) -> Option<String> {
    if !p.enabled {
        return Some("disabled by owner".to_string());
    }
    if crate::organs::is_provider_disabled_by_policy(&p.provider_id) {
        return Some("disabled by policy".to_string());
    }
    let Some(rt) = providers.iter().find(|r| r.provider_id == p.provider_id) else {
        return Some("not configured".to_string());
    };
    if !rt.has_key {
        return Some("no API key".to_string());
    }
    match rt.closed_until {
        Some(until) if now_unix < until => Some(format!("closed_today until {until}")),
        _ => None,
    }
}

/// API providers usable now, in the owner's order (enabled, key present, not `closed_today`).
pub fn usable_api_providers(
    policy: &BrainPolicy,
    providers: &[ProviderRuntime],
    now_unix: u64,
) -> Vec<String> {
    policy
        .provider_order
        .iter()
        .filter(|p| provider_skip_reason(p, providers, now_unix).is_none())
        .map(|p| p.provider_id.clone())
        .collect()
}

fn vivy_only(
    vivy_probe: impl FnOnce() -> VivyReadiness,
    mut tried: Vec<SkippedSource>,
    forced_by_env: bool,
    hold_reason: &str,
) -> Result<RouteDecision, RouteError> {
    match vivy_probe() {
        VivyReadiness::Ready { endpoint } if is_dense_endpoint(&endpoint) => {
            Err(RouteError::DenseLocked { endpoint })
        }
        VivyReadiness::Ready { endpoint } => Ok(RouteDecision {
            source: BrainSource::VivyMoe { endpoint },
            fallback_from: tried,
            forced_by_env,
        }),
        VivyReadiness::NotReady { reason } => {
            tried.push(SkippedSource {
                source: "vivy".to_string(),
                reason,
            });
            Err(RouteError::Hold {
                reason: hold_reason.to_string(),
                tried,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const NOW: u64 = 1_000_000;

    fn rt(id: &str, has_key: bool, closed_until: Option<u64>) -> ProviderRuntime {
        ProviderRuntime {
            provider_id: id.to_string(),
            has_key,
            closed_until,
        }
    }

    fn all_open() -> Vec<ProviderRuntime> {
        vec![
            rt("google-gemini", true, None),
            rt("qwen-dashscope", true, None),
            rt("deepseek-direct", true, None),
        ]
    }

    fn ready() -> VivyReadiness {
        VivyReadiness::Ready {
            endpoint: "http://127.0.0.1:18100/v1".to_string(),
        }
    }

    fn not_ready() -> VivyReadiness {
        VivyReadiness::NotReady {
            reason: "engine offline".to_string(),
        }
    }

    #[test]
    fn api_task_uses_first_open_provider_without_probing_vivy() {
        let probed = Cell::new(false);
        let d = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            || {
                probed.set(true);
                ready()
            },
        )
        .unwrap();
        assert_eq!(
            d.source,
            BrainSource::ExternalApi {
                provider_id: "google-gemini".into()
            }
        );
        assert_eq!(d.source.code(), "external_api");
        assert_eq!(d.source.score_label(), "api_run");
        assert!(d.fallback_from.is_empty());
        assert!(
            !probed.get(),
            "api route with an open provider must not probe Vivy"
        );
    }

    #[test]
    fn api_task_follows_owner_order_and_skips_closed_disabled_and_keyless() {
        let policy = BrainPolicy {
            provider_order: vec![
                ProviderPolicy {
                    provider_id: "qwen-dashscope".into(),
                    enabled: false,
                },
                ProviderPolicy {
                    provider_id: "google-gemini".into(),
                    enabled: true,
                },
                ProviderPolicy {
                    provider_id: "openai".into(),
                    enabled: true,
                },
                ProviderPolicy {
                    provider_id: "deepseek-direct".into(),
                    enabled: true,
                },
            ],
            ..BrainPolicy::default()
        };
        let providers = vec![
            rt("qwen-dashscope", true, None),
            rt("google-gemini", true, Some(NOW + 60)),
            rt("deepseek-direct", true, None),
        ];
        let d = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &policy,
            &providers,
            NOW,
            not_ready,
        )
        .unwrap();
        assert_eq!(
            d.source,
            BrainSource::ExternalApi {
                provider_id: "deepseek-direct".into()
            }
        );
        let reasons: Vec<_> = d
            .fallback_from
            .iter()
            .map(|s| (s.source.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(reasons[0], ("api:qwen-dashscope", "disabled by owner"));
        assert!(reasons[1].1.starts_with("closed_today"));
        assert_eq!(reasons[2], ("api:openai", "disabled by policy"));

        // Once the reset time passes, gemini opens again.
        let d = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &policy,
            &providers,
            NOW + 60,
            not_ready,
        )
        .unwrap();
        assert_eq!(
            d.source,
            BrainSource::ExternalApi {
                provider_id: "google-gemini".into()
            }
        );
    }

    #[test]
    fn api_task_fails_over_to_vivy_with_label_when_all_providers_closed() {
        let providers = vec![
            rt("google-gemini", true, Some(NOW + 1)),
            rt("qwen-dashscope", false, None),
        ];
        let d = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &BrainPolicy::default(),
            &providers,
            NOW,
            ready,
        )
        .unwrap();
        assert_eq!(d.source.code(), "vivy_moe");
        assert_eq!(d.fallback_from.len(), 3);
        assert_eq!(d.fallback_from[2].reason, "not configured");
    }

    #[test]
    fn api_task_holds_when_no_provider_and_vivy_not_ready() {
        let err = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &BrainPolicy::default(),
            &[],
            NOW,
            not_ready,
        )
        .unwrap_err();
        match err {
            RouteError::Hold { tried, .. } => {
                assert_eq!(tried.len(), 4);
                assert_eq!(tried[3].source, "vivy");
            }
            other => panic!("expected hold, got {other:?}"),
        }
    }

    #[test]
    fn vivy_task_never_uses_api() {
        let d = select(
            RouteRequest::Task(TaskBrain::Vivy),
            None,
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            ready,
        )
        .unwrap();
        assert_eq!(d.source.score_label(), "vivy_moe");
        let err = select(
            RouteRequest::Task(TaskBrain::Vivy),
            None,
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            not_ready,
        )
        .unwrap_err();
        assert!(matches!(err, RouteError::Hold { .. }));
    }

    #[test]
    fn idle_autonomy_runs_on_vivy_only_and_pauses_otherwise() {
        let d = select(
            RouteRequest::Idle,
            None,
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            ready,
        )
        .unwrap();
        assert_eq!(d.source.code(), "vivy_moe");
        // Env override does not pull autonomy onto an API.
        let err = select(
            RouteRequest::Idle,
            Some(TaskBrain::Api),
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            not_ready,
        )
        .unwrap_err();
        assert!(err.to_string().contains("autonomy paused"));
    }

    #[test]
    fn env_override_replaces_task_choice_and_is_flagged() {
        let d = select(
            RouteRequest::Task(TaskBrain::Vivy),
            Some(TaskBrain::Api),
            &BrainPolicy::default(),
            &all_open(),
            NOW,
            not_ready,
        )
        .unwrap();
        assert_eq!(d.source.code(), "external_api");
        assert!(d.forced_by_env);
    }

    #[test]
    fn dense_endpoint_is_locked() {
        let policy = BrainPolicy {
            vivy_endpoint: Some("http://127.0.0.1:18027/v1".into()),
            ..BrainPolicy::default()
        };
        let err = select(
            RouteRequest::Task(TaskBrain::Api),
            None,
            &policy,
            &all_open(),
            NOW,
            ready,
        )
        .unwrap_err();
        assert!(matches!(err, RouteError::DenseLocked { .. }));

        let dense = || VivyReadiness::Ready {
            endpoint: "http://localhost:18027".into(),
        };
        let err = select(
            RouteRequest::Task(TaskBrain::Vivy),
            None,
            &BrainPolicy::default(),
            &[],
            NOW,
            dense,
        )
        .unwrap_err();
        assert!(matches!(err, RouteError::DenseLocked { .. }));
        assert!(!is_dense_endpoint("http://127.0.0.1:180270/v1"));
        assert!(!is_dense_endpoint(
            "https://dashscope.aliyuncs.com/compatible-mode/v1"
        ));
    }

    #[test]
    fn personalize_uses_owner_name_and_capitalizes_sentence_start() {
        assert_eq!(owner_name(), "chủ sở hữu");
        assert_eq!(personalize("Chào @OWNER@!"), "Chào chủ sở hữu!");
        assert_eq!(
            personalize("@Owner@ chọn cổng nào?"),
            "Chủ sở hữu chọn cổng nào?"
        );
        assert_eq!(personalize("không có token"), "không có token");
    }

    #[test]
    fn missing_or_invalid_brain_choice_is_not_guessed() {
        assert_eq!(parse_task_brain(None), Err(RouteError::MissingBrainChoice));
        assert_eq!(
            parse_task_brain(Some("  ")),
            Err(RouteError::MissingBrainChoice)
        );
        assert_eq!(parse_task_brain(Some("API")), Ok(TaskBrain::Api));
        assert!(matches!(
            parse_task_brain(Some("dense")),
            Err(RouteError::InvalidBrainChoice(_))
        ));
    }

    #[test]
    fn policy_round_trips_and_defaults_when_missing() {
        let dir = std::env::temp_dir().join(format!("brain_router_policy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(BrainPolicy::load(&dir).unwrap(), BrainPolicy::default());
        assert_eq!(BrainPolicy::default().owner_name, "chủ sở hữu");
        let mut p = BrainPolicy::default();
        p.provider_order.reverse();
        p.save(&dir).unwrap();
        assert_eq!(BrainPolicy::load(&dir).unwrap(), p);
        let saved = std::fs::read_to_string(dir.join(POLICY_REL_PATH)).unwrap();
        assert!(
            !saved.to_lowercase().contains("key"),
            "policy file must not carry keys"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_brain_prefix_reads_leading_choice_only() {
        assert_eq!(split_brain_prefix("vivy sửa lỗi build"), (Some(TaskBrain::Vivy), "sửa lỗi build"));
        assert_eq!(split_brain_prefix("  API  viết test "), (Some(TaskBrain::Api), "viết test"));
        assert_eq!(split_brain_prefix("sửa lỗi api"), (None, "sửa lỗi api"));
        assert_eq!(split_brain_prefix("vivyx làm"), (None, "vivyx làm"));
        assert_eq!(split_brain_prefix("vivy"), (Some(TaskBrain::Vivy), ""));
    }
}
