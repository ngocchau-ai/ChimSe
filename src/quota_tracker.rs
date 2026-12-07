//! Daily quota of prepaid API plans (S8).
//!
//! A provider whose daily quota is used up (HTTP 429 or 402 with a quota/balance message) is marked
//! `closed_today` until its next daily reset. The brain router skips closed providers, so `api`
//! work moves to the next provider in the owner's order, then to Vivy (labelled), else waits.
//!
//! The book is process-wide so the chat path and the ticket workers see the same state. It is
//! saved to a JSON file without keys when [`set_persist_path`] was called (daemon start).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// What an upstream failure means for routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamFailure {
    /// Daily plan quota or prepaid balance used up: close the provider until its reset.
    DailyQuota,
    /// Short rate limit or passing network failure: retry the same provider later.
    Transient,
    /// Anything else.
    Other,
}

/// HTTP status of an upstream error formatted as `HTTP <status> — <body>`.
pub fn upstream_status(err: &str) -> Option<u16> {
    let rest = err.trim().strip_prefix("HTTP ")?;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// Classify an upstream error text (from the API agent loop) per provider family:
/// Gemini `RESOURCE_EXHAUSTED` / quota, DashScope `Throttling.AllocationQuota` / quota,
/// DeepSeek 402 `Insufficient Balance`, OpenAI-style `insufficient_quota`.
pub fn classify_upstream_error(err: &str) -> UpstreamFailure {
    let lower = err.to_ascii_lowercase();
    let status = upstream_status(err);
    let quota_words = [
        "resource_exhausted",
        "quota",
        "insufficient balance",
        "insufficient_balance",
        "exceeded your current",
        "per day",
        "daily limit",
        "allocationquota",
    ];
    let says_quota = quota_words.iter().any(|w| lower.contains(w));
    // Gemini answers 429 RESOURCE_EXHAUSTED for per-minute and per-day quotas alike; only the
    // quota metric tells them apart (`...PerMinute...` vs `...PerDay...`).
    let per_minute = ["perminute", "per minute", "per_minute", "per-minute"]
        .iter()
        .any(|w| lower.contains(w));
    let per_day = ["perday", "per day", "per_day", "daily"]
        .iter()
        .any(|w| lower.contains(w));
    if status == Some(429) && per_minute && !per_day {
        return UpstreamFailure::Transient;
    }
    match status {
        Some(429) | Some(402) if says_quota => UpstreamFailure::DailyQuota,
        Some(402) => UpstreamFailure::Other,
        Some(408) | Some(429) | Some(500..=504) => UpstreamFailure::Transient,
        _ if lower.contains("timeout") || lower.contains("timed out") => UpstreamFailure::Transient,
        _ => UpstreamFailure::Other,
    }
}

/// UTC hour at which a provider's daily quota resets (default: provider family).
/// Gemini resets at midnight Pacific (08:00 UTC covers PST and PDT); DashScope and DeepSeek at
/// midnight Beijing (16:00 UTC). Unknown providers: 00:00 UTC.
pub fn default_reset_hour_utc(provider_id: &str) -> u8 {
    let id = provider_id.to_ascii_lowercase();
    if id.contains("gemini") || id.contains("google") {
        8
    } else if id.contains("qwen") || id.contains("dashscope") || id.contains("deepseek") {
        16
    } else {
        0
    }
}

/// Next unix second strictly after `now_unix` where the UTC clock reads `hour:00:00`.
pub fn next_reset_unix(now_unix: u64, hour_utc: u8) -> u64 {
    let day = 86_400u64;
    let offset = u64::from(hour_utc.min(23)) * 3_600;
    let today_reset = now_unix - now_unix % day + offset;
    if today_reset > now_unix {
        today_reset
    } else {
        today_reset + day
    }
}

/// Providers closed for the day: provider id -> unix second of reopening.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuotaBook {
    closed: BTreeMap<String, u64>,
}

impl QuotaBook {
    /// Close `provider_id` until `until_unix`; returns the reopening time.
    pub fn close_until(&mut self, provider_id: &str, until_unix: u64) -> u64 {
        self.closed.insert(provider_id.to_string(), until_unix);
        until_unix
    }

    /// Reopening time while still closed at `now_unix`.
    pub fn closed_until(&self, provider_id: &str, now_unix: u64) -> Option<u64> {
        self.closed
            .get(provider_id)
            .copied()
            .filter(|&until| now_unix < until)
    }

    pub fn reopen(&mut self, provider_id: &str) -> bool {
        self.closed.remove(provider_id).is_some()
    }

    pub fn snapshot(&self) -> BTreeMap<String, u64> {
        self.closed.clone()
    }

    fn load(path: &Path) -> Self {
        let closed = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, u64>>(&t).ok())
            .unwrap_or_default();
        Self { closed }
    }

    fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.closed) {
            let _ = std::fs::write(path, text);
        }
    }
}

struct GlobalBook {
    book: QuotaBook,
    persist: Option<PathBuf>,
}

fn global() -> &'static Mutex<GlobalBook> {
    static BOOK: OnceLock<Mutex<GlobalBook>> = OnceLock::new();
    BOOK.get_or_init(|| {
        Mutex::new(GlobalBook {
            book: QuotaBook::default(),
            persist: None,
        })
    })
}

/// Load and keep saving the book at `path` (daemon start; holds no keys).
pub fn set_persist_path(path: &Path) {
    if let Ok(mut g) = global().lock() {
        g.book = QuotaBook::load(path);
        g.persist = Some(path.to_path_buf());
    }
    set_totals_path(&totals_path_for(path));
}

/// Lifetime-token file kept beside the quota book: `<stem>.tokens.json`.
fn totals_path_for(book_path: &Path) -> PathBuf {
    let stem = book_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "quota".to_string());
    book_path.with_file_name(format!("{stem}.tokens.json"))
}

/// Load and keep saving lifetime token totals at `path`.
pub fn set_totals_path(path: &Path) {
    if let Ok(mut b) = limit_book().lock() {
        // A missing file is a fresh start. A file that exists but cannot be read or parsed is
        // fail-closed: lifetime budgets stay exhausted (never silently reset to zero use) and the
        // file is left as it is for the owner to inspect.
        let (totals, unreadable) = match std::fs::read_to_string(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (BTreeMap::new(), false),
            Err(e) => {
                eprintln!("[quota] lifetime token file {} unreadable ({e}); total_tokens budgets closed", path.display());
                (BTreeMap::new(), true)
            }
            Ok(t) => match serde_json::from_str::<BTreeMap<String, u64>>(&t) {
                Ok(m) => (m, false),
                Err(e) => {
                    eprintln!("[quota] lifetime token file {} corrupt ({e}); total_tokens budgets closed", path.display());
                    (BTreeMap::new(), true)
                }
            },
        };
        b.totals = totals;
        b.totals_unreadable = unreadable;
        b.totals_path = Some(path.to_path_buf());
    }
}

/// `(lifetime tokens used, lifetime budget)` for status screens.
pub fn total_tokens_usage(provider_id: &str) -> (u64, Option<u64>) {
    let Ok(b) = limit_book().lock() else {
        return (0, None);
    };
    let budget = b.limit_for(provider_id).and_then(|l| l.total_tokens);
    (b.totals.get(provider_id).copied().unwrap_or(0), budget)
}

/// Mark `provider_id` closed for the day at `now_unix`; returns the reopening time.
/// `reset_hour_utc` overrides [`default_reset_hour_utc`].
pub fn mark_daily_quota(provider_id: &str, now_unix: u64, reset_hour_utc: Option<u8>) -> u64 {
    let hour = reset_hour_utc.unwrap_or_else(|| default_reset_hour_utc(provider_id));
    let until = next_reset_unix(now_unix, hour);
    if let Ok(mut g) = global().lock() {
        g.book.close_until(provider_id, until);
        if let Some(p) = g.persist.clone() {
            g.book.save(&p);
        }
    }
    eprintln!("[quota] {provider_id} closed_today until {until} (unix)");
    until
}

/// Reopening time of `provider_id` if it is closed at `now_unix`.
pub fn closed_until(provider_id: &str, now_unix: u64) -> Option<u64> {
    global()
        .lock()
        .ok()
        .and_then(|g| g.book.closed_until(provider_id, now_unix))
}

/// Owner action: reopen a provider before its reset (e.g. after topping up).
pub fn reopen(provider_id: &str) -> bool {
    let Ok(mut g) = global().lock() else {
        return false;
    };
    let removed = g.book.reopen(provider_id);
    if let Some(p) = g.persist.clone() {
        g.book.save(&p);
    }
    removed
}

// ---------------------------------------------------------------------------
// Client-side limits per provider key (free tiers): requests per minute / per day, tokens per minute.
// ---------------------------------------------------------------------------

/// Limits of one provider key. `None` = no limit on that axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderLimits {
    #[serde(default)]
    pub rpm: Option<u32>,
    #[serde(default)]
    pub rpd: Option<u32>,
    #[serde(default)]
    pub tpm: Option<u64>,
    /// Lifetime token budget of the key (prepaid / promo grant). Counted across restarts;
    /// once used up the provider is skipped until the owner raises or clears it.
    #[serde(default)]
    pub total_tokens: Option<u64>,
}

/// Gemini 3.8 Flash free tier per Google Cloud project, as shown in AI Studio (user reports,
/// December 2026): 5 requests/minute, 250k tokens/minute, 20 requests/day.
pub const GEMINI_FREE_TIER: ProviderLimits = ProviderLimits {
    rpm: Some(5),
    rpd: Some(20),
    tpm: Some(250_000),
    total_tokens: None,
};

/// Longest wait accepted for a per-minute limit before giving up on the call.
pub const MAX_MINUTE_WAIT_SECS: u64 = 65;

/// Decision before one upstream request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Go,
    /// Per-minute window full: retry after this many seconds.
    WaitSecs(u64),
    /// Daily request limit reached: provider closed until this unix second.
    DayExhausted(u64),
    /// Lifetime token budget (`total_tokens`) used up.
    TotalExhausted,
}

#[derive(Debug, Clone, Default)]
struct Usage {
    requests: std::collections::VecDeque<u64>,
    tokens: std::collections::VecDeque<(u64, u64)>,
    day_start: u64,
    day_count: u32,
}

impl Usage {
    fn roll(&mut self, now: u64, reset_hour: u8) {
        while self.requests.front().is_some_and(|&t| t + 60 <= now) {
            self.requests.pop_front();
        }
        while self.tokens.front().is_some_and(|&(t, _)| t + 60 <= now) {
            self.tokens.pop_front();
        }
        let start = next_reset_unix(now, reset_hour).saturating_sub(86_400);
        if start != self.day_start {
            self.day_start = start;
            self.day_count = 0;
        }
    }
}

#[derive(Default)]
struct LimitBook {
    /// Limits from the brain policy; replaced as a whole on every policy load.
    limits: BTreeMap<String, ProviderLimits>,
    /// Limits installed for one provider; kept across policy loads and checked first.
    pinned: BTreeMap<String, ProviderLimits>,
    usage: BTreeMap<String, Usage>,
    /// Lifetime tokens used per provider (persisted next to the quota book).
    totals: BTreeMap<String, u64>,
    totals_path: Option<PathBuf>,
    /// The lifetime file existed but could not be read: every `total_tokens` budget is closed.
    totals_unreadable: bool,
}

impl LimitBook {
    /// Write to a temporary file, then rename over the old one, so a crash mid-write never
    /// leaves a half-written file. Nothing is written while the old file is unreadable.
    fn save_totals(&self) {
        let Some(path) = &self.totals_path else { return };
        if self.totals_unreadable {
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.totals) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                if let Err(e) = std::fs::rename(&tmp, path) {
                    eprintln!("[quota] could not replace {}: {e}", path.display());
                }
            }
        }
    }

    fn limit_for(&self, provider_id: &str) -> Option<ProviderLimits> {
        self.pinned
            .get(provider_id)
            .or_else(|| self.limits.get(provider_id))
            .copied()
    }
}

fn limit_book() -> &'static Mutex<LimitBook> {
    static BOOK: OnceLock<Mutex<LimitBook>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(LimitBook::default()))
}

/// Install the owner's limits (from the brain policy); providers not listed are unlimited.
pub fn set_limits(limits: &BTreeMap<String, ProviderLimits>) {
    if let Ok(mut b) = limit_book().lock() {
        b.limits = limits.clone();
    }
}

/// Install or replace the limits of one provider. They win over the policy and survive
/// [`set_limits`] (a policy reload), so a reload elsewhere cannot drop them.
pub fn set_provider_limits(provider_id: &str, limits: ProviderLimits) {
    if let Ok(mut b) = limit_book().lock() {
        b.pinned.insert(provider_id.to_string(), limits);
    }
}

/// May one more request go to `provider_id` at `now_unix`? Reaching the daily limit closes the
/// provider for the day in the quota book.
pub fn admit(provider_id: &str, now_unix: u64) -> Admission {
    let hour = default_reset_hour_utc(provider_id);
    let day_hit = {
        let Ok(mut b) = limit_book().lock() else {
            return Admission::Go;
        };
        let Some(lim) = b.limit_for(provider_id) else {
            return Admission::Go;
        };
        if lim.total_tokens.is_some_and(|cap| {
            b.totals_unreadable || b.totals.get(provider_id).copied().unwrap_or(0) >= cap
        }) {
            return Admission::TotalExhausted;
        }
        let u = b.usage.entry(provider_id.to_string()).or_default();
        u.roll(now_unix, hour);
        if lim.rpd.is_some_and(|rpd| u.day_count >= rpd) {
            true
        } else {
            if let Some(rpm) = lim.rpm {
                if u.requests.len() >= rpm as usize {
                    let oldest = u.requests.front().copied().unwrap_or(now_unix);
                    return Admission::WaitSecs((oldest + 60).saturating_sub(now_unix).max(1));
                }
            }
            if let Some(tpm) = lim.tpm {
                let used: u64 = u.tokens.iter().map(|&(_, n)| n).sum();
                if used >= tpm {
                    let oldest = u.tokens.front().map(|&(t, _)| t).unwrap_or(now_unix);
                    return Admission::WaitSecs((oldest + 60).saturating_sub(now_unix).max(1));
                }
            }
            false
        }
    };
    if day_hit {
        let until = closed_until(provider_id, now_unix)
            .unwrap_or_else(|| mark_daily_quota(provider_id, now_unix, Some(hour)));
        return Admission::DayExhausted(until);
    }
    Admission::Go
}

/// Count one request sent to `provider_id`.
pub fn record_request(provider_id: &str, now_unix: u64) {
    let hour = default_reset_hour_utc(provider_id);
    if let Ok(mut b) = limit_book().lock() {
        if b.limit_for(provider_id).is_none() {
            return;
        }
        let u = b.usage.entry(provider_id.to_string()).or_default();
        u.roll(now_unix, hour);
        u.requests.push_back(now_unix);
        u.day_count = u.day_count.saturating_add(1);
    }
}

/// Count tokens used by a request to `provider_id`.
pub fn record_tokens(provider_id: &str, tokens: u64, now_unix: u64) {
    if tokens == 0 {
        return;
    }
    if let Ok(mut b) = limit_book().lock() {
        if b.limit_for(provider_id).is_none() {
            return;
        }
        let total = b.totals.entry(provider_id.to_string()).or_insert(0);
        *total = total.saturating_add(tokens);
        b.save_totals();
        let u = b.usage.entry(provider_id.to_string()).or_default();
        u.tokens.push_back((now_unix, tokens));
    }
}

/// `(requests sent today, daily limit)` for status screens.
pub fn usage_today(provider_id: &str, now_unix: u64) -> (u32, Option<u32>) {
    let hour = default_reset_hour_utc(provider_id);
    let Ok(mut b) = limit_book().lock() else {
        return (0, None);
    };
    let rpd = b.limit_for(provider_id).and_then(|l| l.rpd);
    let u = b.usage.entry(provider_id.to_string()).or_default();
    u.roll(now_unix, hour);
    (u.day_count, rpd)
}

/// Wait at the gate before one request to `provider_id`: sleeps through per-minute limits (up to
/// [`MAX_MINUTE_WAIT_SECS`]), then counts the request. On a daily limit returns an error worded
/// like an upstream quota reply (`HTTP 429 ... quota`) so callers rotate or requeue as for S8.
pub fn gate_request(provider_id: &str) -> Result<(), String> {
    loop {
        let now = now_unix();
        match admit(provider_id, now) {
            Admission::Go => {
                record_request(provider_id, now);
                return Ok(());
            }
            Admission::WaitSecs(s) if s <= MAX_MINUTE_WAIT_SECS => {
                eprintln!("[quota] {provider_id}: per-minute limit, waiting {s}s");
                std::thread::sleep(std::time::Duration::from_secs(s));
            }
            Admission::WaitSecs(s) => {
                return Err(format!(
                    "HTTP 429 — local rate limit for {provider_id}: retry in {s}s"
                ));
            }
            Admission::TotalExhausted => {
                return Err(format!(
                    "HTTP 429 — local total token quota reached for {provider_id}; raise total_tokens in the brain policy"
                ));
            }
            Admission::DayExhausted(until) => {
                return Err(format!(
                    "HTTP 429 — local daily quota (RPD) reached for {provider_id}; closed until {until}"
                ));
            }
        }
    }
}

/// Current unix seconds.
pub fn now_unix() -> u64 {
    (crate::dsh_store::now_epoch_ms() / 1000).max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A policy reload (`set_limits`) replaces policy limits but keeps per-provider ones; this
    /// race made parallel tests flaky when a vault load wiped another test's limit.
    #[test]
    fn policy_reload_keeps_pinned_provider_limits() {
        let id = format!("pinned-{}", now_unix());
        set_provider_limits(&id, ProviderLimits { rpm: None, rpd: Some(1), tpm: None, total_tokens: None });
        set_limits(&BTreeMap::new());
        let now = now_unix();
        assert_eq!(admit(&id, now), Admission::Go);
        record_request(&id, now);
        assert_ne!(admit(&id, now), Admission::Go, "the pinned daily limit still applies");
    }

    #[test]
    fn total_token_budget_closes_provider_and_survives_restart() {
        let id = format!("total-{}", now_unix());
        let dir = std::env::temp_dir().join(format!("vivy-totals-{id}"));
        let file = dir.join("book.tokens.json");
        set_totals_path(&file);
        set_provider_limits(&id, ProviderLimits { total_tokens: Some(1_000), ..Default::default() });
        let now = now_unix();
        assert_eq!(admit(&id, now), Admission::Go);
        record_tokens(&id, 600, now);
        assert_eq!(admit(&id, now), Admission::Go);
        record_tokens(&id, 400, now);
        assert_eq!(admit(&id, now), Admission::TotalExhausted);
        assert_eq!(total_tokens_usage(&id), (1_000, Some(1_000)));
        assert!(gate_request(&id).unwrap_err().contains("quota"));
        // restart: totals reload from disk
        set_totals_path(&file);
        assert_eq!(admit(&id, now), Admission::TotalExhausted);
        // A corrupt file (crash mid-write) never reopens a used-up budget: fail-closed.
        let fresh = format!("{id}-fresh");
        set_provider_limits(&fresh, ProviderLimits { total_tokens: Some(1_000_000), ..Default::default() });
        std::fs::write(&file, "{\"total-").unwrap();
        set_totals_path(&file);
        assert_eq!(admit(&fresh, now), Admission::TotalExhausted, "unreadable totals close every lifetime budget");
        record_tokens(&fresh, 10, now);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"total-", "the corrupt file is kept as it is");
        // A missing file is a fresh start.
        std::fs::remove_file(&file).unwrap();
        set_totals_path(&file);
        assert_eq!(admit(&fresh, now), Admission::Go);
        record_tokens(&fresh, 10, now);
        assert!(std::fs::read_to_string(&file).unwrap().contains(&fresh), "written via rename");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_quota_rate_limit_and_other_per_provider_family() {
        use UpstreamFailure::*;
        let gemini = r#"HTTP 429 — {"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Quota exceeded for quota metric 'Generate requests per day'"}}"#;
        let qwen = r#"HTTP 429 — {"code":"Throttling.AllocationQuota","message":"Allocated quota exceeded"}"#;
        let deepseek = r#"HTTP 402 — {"error":{"message":"Insufficient Balance","type":"unknown_error"}}"#;
        assert_eq!(classify_upstream_error(gemini), DailyQuota);
        assert_eq!(classify_upstream_error(qwen), DailyQuota);
        assert_eq!(classify_upstream_error(deepseek), DailyQuota);
        let gemini_prepay = "HTTP 402 — [{ \"error\": { \"code\": 402, \"message\": \"Your prepayment credits are depleted.\", \"status\": \"RESOURCE_EXHAUSTED\" } } ]";
        assert_eq!(classify_upstream_error(gemini_prepay), DailyQuota, "depleted prepaid credit closes the key");
        assert_eq!(
            classify_upstream_error(r#"HTTP 429 — {"error":"Rate limit reached, retry in 2s"}"#),
            Transient
        );
        assert_eq!(classify_upstream_error("HTTP 503 — overloaded"), Transient);
        let gemini_rpm = r#"HTTP 429 — {"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Quota exceeded for metric: generate_content_free_tier_requests, limit: 5","details":[{"quotaId":"GenerateRequestsPerMinutePerProjectPerModel-FreeTier"}]}}"#;
        assert_eq!(classify_upstream_error(gemini_rpm), Transient, "per-minute quota is not a daily close");
        assert_eq!(classify_upstream_error("HTTP 401 — invalid key"), Other);
        assert_eq!(upstream_status("HTTP 429 — x"), Some(429));
        assert_eq!(upstream_status("curl failed"), None);
    }

    #[test]
    fn next_reset_is_the_next_utc_hour_mark() {
        // 2026-12-05 03:00:00 UTC
        let now = 1_796_439_600u64;
        assert_eq!(now % 86_400, 3 * 3_600);
        assert_eq!(next_reset_unix(now, 8) - now, 5 * 3_600);
        assert_eq!(next_reset_unix(now, 3) - now, 86_400, "exactly at reset -> tomorrow");
        assert_eq!(next_reset_unix(now, 0) - now, 21 * 3_600);
        assert_eq!(default_reset_hour_utc("google-gemini"), 8);
        assert_eq!(default_reset_hour_utc("qwen-dashscope"), 16);
        assert_eq!(default_reset_hour_utc("deepseek-direct"), 16);
    }

    #[test]
    fn book_closes_until_reset_and_reopens() {
        let mut b = QuotaBook::default();
        b.close_until("p", 100);
        assert_eq!(b.closed_until("p", 99), Some(100));
        assert_eq!(b.closed_until("p", 100), None, "reopens at reset");
        assert!(b.reopen("p"));
        assert_eq!(b.closed_until("p", 0), None);
    }

    #[test]
    fn per_key_limits_wait_per_minute_and_close_for_the_day() {
        let a = format!("gemini-limit-a-{}", crate::dsh_store::now_epoch_ms());
        let b = format!("gemini-limit-b-{}", crate::dsh_store::now_epoch_ms());
        let lim = ProviderLimits { rpm: Some(2), rpd: Some(3), tpm: Some(1_000), total_tokens: None };
        set_provider_limits(&a, lim);
        set_provider_limits(&b, lim);
        // 2026-12-05 03:00:00 UTC; Gemini day starts 08:00 UTC the day before.
        let t = 1_796_439_600u64;
        assert_eq!(admit(&a, t), Admission::Go);
        record_request(&a, t);
        record_request(&a, t + 1);
        assert_eq!(admit(&a, t + 2), Admission::WaitSecs(58), "rpm full until the oldest ages out");
        assert_eq!(admit(&b, t + 2), Admission::Go, "the other key has its own quota");
        assert_eq!(admit(&a, t + 61), Admission::Go);
        record_request(&a, t + 61);
        // 3 requests today -> daily limit -> closed until 08:00 UTC.
        let until = t + 5 * 3_600;
        assert_eq!(admit(&a, t + 200), Admission::DayExhausted(until));
        assert_eq!(closed_until(&a, t + 200), Some(until));
        assert_eq!(usage_today(&a, t + 200), (3, Some(3)));
        // Tokens per minute.
        record_tokens(&b, 1_000, t + 5);
        assert_eq!(admit(&b, t + 10), Admission::WaitSecs(55));
        // A new day resets the count (the quota book still decides reopening).
        assert_eq!(usage_today(&a, until + 1), (0, Some(3)));
        assert!(reopen(&a));
    }

    #[test]
    fn gate_request_reports_daily_limit_as_quota_error() {
        let id = format!("gemini-gate-{}", crate::dsh_store::now_epoch_ms());
        set_provider_limits(&id, ProviderLimits { rpm: None, rpd: Some(1), tpm: None, total_tokens: None });
        assert!(gate_request(&id).is_ok());
        let err = gate_request(&id).unwrap_err();
        assert_eq!(classify_upstream_error(&err), UpstreamFailure::DailyQuota, "{err}");
        assert!(closed_until(&id, now_unix()).is_some());
        assert!(reopen(&id));
    }

    #[test]
    fn global_book_marks_and_reopens_and_file_holds_no_keys() {
        let id = format!("quota-test-{}", crate::dsh_store::now_epoch_ms());
        let until = mark_daily_quota(&id, 1_000, Some(0));
        assert_eq!(until, 86_400);
        assert_eq!(closed_until(&id, 2_000), Some(86_400));
        assert!(reopen(&id));
        assert_eq!(closed_until(&id, 2_000), None);

        let path = std::env::temp_dir().join(format!("vivy_quota_{id}.json"));
        let mut b = QuotaBook::default();
        b.close_until("google-gemini", 86_400);
        b.save(&path);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.to_lowercase().contains("key"));
        assert_eq!(QuotaBook::load(&path), b);
        let _ = std::fs::remove_file(&path);
    }
}

/// Local mock of an OpenAI-compatible endpoint for S8 tests: every request gets `status` + `body`.
#[cfg(test)]
pub(crate) mod mock_http {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Returns (`base_url` ending in `/v1`, request counter).
    pub fn spawn(status: u16, body: &str) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let body = body.to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    if let Some(end) = text.find("\r\n\r\n") {
                        let want = text[..end]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + 4 + want {
                            break;
                        }
                    }
                }
                hits_c.fetch_add(1, Ordering::SeqCst);
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}/v1"), hits)
    }

    pub const GEMINI_QUOTA_429: &str = r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Quota exceeded for quota metric 'Generate requests per day'"}}"#;

    /// A reply that always asks for one more harmless tool call and reports 1200 tokens.
    pub fn endless_tool_call_reply() -> String {
        tool_call_reply_with_usage(600, 600)
    }

    /// Same tool-call reply, reporting the given token usage.
    pub fn tool_call_reply_with_usage(prompt_tokens: u64, completion_tokens: u64) -> String {
        serde_json::json!({
            "id": "mock",
            "choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{"id": "call_1", "type": "function", "function": {
                    "name": "list_workspace_files",
                    "arguments": "{\"rel_path\":\".\"}"
                }}]
            }}],
            "usage": {"prompt_tokens": prompt_tokens, "completion_tokens": completion_tokens}
        })
        .to_string()
    }

    pub fn ok_reply(text: &str) -> String {
        serde_json::json!({
            "id": "mock",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 3}
        })
        .to_string()
    }
}
