//! The `usage` and `usageReset` segments: subscription limits of the login that serves the
//! current model, from `usage.get`. A process-wide cache holds them; the watcher refreshes it in
//! the background.

mod format;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pi_ext_sdk::{Host, ProviderUsage, code};

pub use format::{format_duration, format_percent, format_usage, parse_utc_ms, role, short_label};

use crate::footer::Footer;
use crate::model::StatusSnapshot;
use crate::themes::Role;

const PROVIDERS: &[&str] = &[
    "anthropic",
    "openai-codex",
    "cursor",
    "xai",
    "google-antigravity",
];
const TICK: Duration = Duration::from_secs(2);
/// Without a run, only other clients of the login change its usage.
const IDLE_REFRESH_MS: i64 = 15 * 60_000;
/// The usage endpoints limit requests per account, and pi keeps a result for a minute.
const AFTER_RUN_MS: i64 = 60_000;
/// pi waits at most this long for a `retry-after`.
const MAX_RETRY_WAIT_MS: i64 = 60 * 60_000;

#[derive(Default)]
struct Cache {
    usage: HashMap<String, ProviderUsage>,
    /// Unix milliseconds of the last `usage.get` of each provider.
    attempts: HashMap<String, i64>,
    run_ended: Option<String>,
}

fn cache() -> MutexGuard<'static, Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The `usage.get` provider: the login of pi's latest request for the model (`anthropic-2` under
/// the subscription router), else the model's provider when it has usage data.
pub fn usage_provider(model_provider: Option<&str>, login: Option<&str>) -> Option<String> {
    // Any login can be an account with usage, such as `anthropic-2`; pi says when it has none.
    if let Some(login) = login {
        return Some(login.to_owned());
    }
    let provider = model_provider?;
    PROVIDERS.contains(&provider).then(|| provider.to_owned())
}

pub fn provider_of(snapshot: &StatusSnapshot) -> Option<String> {
    let model_provider = snapshot.model.as_ref().map(|model| model.provider.as_str());
    usage_provider(model_provider, snapshot.auth_provider.as_deref())
}

pub fn lookup(provider: &str) -> Option<ProviderUsage> {
    cache().usage.get(provider).cloned()
}

pub fn store(usage: ProviderUsage) {
    cache().usage.insert(usage.provider.clone(), usage);
}

/// Text of the `usage` segment, or of `usageReset` when `details` is set.
pub fn segment_text(snapshot: &StatusSnapshot, details: bool) -> Option<String> {
    format_usage(&lookup(&provider_of(snapshot)?)?, details, now_ms())
}

pub fn segment_role(snapshot: &StatusSnapshot) -> Role {
    provider_of(snapshot)
        .and_then(|provider| lookup(&provider))
        .map_or(Role::ContextOk, |usage| role(&usage))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

pub(crate) fn run_ended(provider: Option<String>) {
    cache().run_ended = provider;
}

pub(crate) async fn watch(host: Host, footer: Arc<Footer>) {
    loop {
        tokio::time::sleep(TICK).await;
        if !crate::footer::is_tui(&host) {
            continue;
        }
        let Some(provider) = footer.usage_provider() else {
            continue;
        };
        if !cache().due(&provider, now_ms()) {
            continue;
        }
        if !fetch(&host, &provider).await {
            return;
        }
        footer.render(&host).await;
    }
}

/// Whether a window of `usage` reset after pi read it, so its percent is out of date.
fn reset_since_read(usage: &ProviderUsage, now: i64) -> bool {
    let Some(read_at) = i64::try_from(usage.fetched_at).ok().filter(|at| *at > 0) else {
        return false;
    };
    usage.windows.iter().any(|window| {
        let reset = window
            .resets_at_ms
            .or_else(|| window.resets_at.as_deref().and_then(parse_utc_ms));
        reset.is_some_and(|reset| read_at < reset && reset <= now)
    })
}

impl Cache {
    /// Whether to ask pi for `provider` now; records the attempt when it is due.
    fn due(&mut self, provider: &str, now: i64) -> bool {
        let cached = self.usage.get(provider);
        if let Some(previous) = self.attempts.get(provider).copied() {
            let retry_at = cached.and_then(|usage| {
                let fetched_at = i64::try_from(usage.fetched_at).ok()?;
                fetched_at.checked_add(usage.retry_after_ms?.min(MAX_RETRY_WAIT_MS))
            });
            if retry_at.is_some_and(|at| now < at) {
                return false;
            }
            let elapsed = now.saturating_sub(previous);
            // pi reads no usage for an unsupported provider, so a run changes nothing.
            let unsupported =
                cached.is_some_and(|usage| usage.error_kind.as_deref() == Some("unsupported"));
            let after_run = !unsupported && self.run_ended.as_deref() == Some(provider);
            // pi can answer from a read before the reset, so this asks again a minute later.
            let reset = cached.is_some_and(|usage| reset_since_read(usage, now));
            let soon = (after_run || reset) && elapsed >= AFTER_RUN_MS;
            if !soon && elapsed < IDLE_REFRESH_MS {
                return false;
            }
        }
        if self.run_ended.as_deref() == Some(provider) {
            self.run_ended = None;
        }
        self.attempts.insert(provider.to_owned(), now);
        true
    }
}

/// Fetches `provider` into the cache from pi's cache or the endpoint. `false` when pi has no
/// `usage.get`; other errors keep the cached data.
pub async fn fetch(host: &Host, provider: &str) -> bool {
    match host.usage_with(Some(provider), false).await {
        Ok(list) => {
            if let Some(usage) = list.into_iter().find(|usage| usage.provider == provider) {
                store(usage);
            }
            true
        }
        Err(error) => error.code() != code::METHOD_NOT_FOUND,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StatusModel;
    use pi_ext_sdk::UsageWindow;

    const MINUTE: i64 = 60_000;

    fn on(provider: &str, login: Option<&str>) -> StatusSnapshot {
        StatusSnapshot {
            model: Some(StatusModel {
                provider: provider.into(),
                id: "m".into(),
                name: "m".into(),
                reasoning: false,
            }),
            auth_provider: login.map(str::to_owned),
            ..StatusSnapshot::default()
        }
    }

    fn usage(provider: &str) -> ProviderUsage {
        ProviderUsage {
            provider: provider.into(),
            fetched_at: 0,
            ..ProviderUsage::default()
        }
    }

    #[test]
    fn runs_refresh_their_provider_once_a_minute_and_idle_lines_every_15_minutes() {
        let mut cache = Cache::default();
        assert!(cache.due("cursor", 0));
        assert!(!cache.due("cursor", 14 * MINUTE));
        cache.run_ended = Some("cursor".into());
        assert!(cache.due("xai", 0));
        assert!(!cache.due("cursor", MINUTE - 1));
        assert!(cache.due("cursor", MINUTE));
        assert_eq!(cache.run_ended, None);
        assert!(!cache.due("cursor", 2 * MINUTE));
        assert!(cache.due("cursor", 16 * MINUTE));
    }

    #[test]
    fn a_reset_after_the_read_refreshes_once_a_minute_until_a_newer_read() {
        let mut cache = Cache::default();
        let read = |at: i64, reset: i64| ProviderUsage {
            fetched_at: at as u64,
            windows: vec![UsageWindow {
                resets_at_ms: Some(reset),
                ..UsageWindow::default()
            }],
            ..usage("anthropic")
        };
        cache
            .usage
            .insert("anthropic".into(), read(MINUTE, 3 * MINUTE));
        assert!(cache.due("anthropic", MINUTE));
        assert!(!cache.due("anthropic", 2 * MINUTE));
        assert!(cache.due("anthropic", 3 * MINUTE));
        // pi answered from its read before the reset.
        assert!(!cache.due("anthropic", 3 * MINUTE + MINUTE / 2));
        assert!(cache.due("anthropic", 4 * MINUTE));
        cache
            .usage
            .insert("anthropic".into(), read(4 * MINUTE, 300 * MINUTE));
        assert!(!cache.due("anthropic", 5 * MINUTE));
        assert!(!cache.due("anthropic", 18 * MINUTE));
        assert!(cache.due("anthropic", 19 * MINUTE));
    }

    #[test]
    fn retry_after_waits_at_most_an_hour_and_unsupported_ignores_runs() {
        let mut cache = Cache::default();
        let limited = |retry_after_ms| ProviderUsage {
            fetched_at: (10 * MINUTE) as u64,
            retry_after_ms: Some(retry_after_ms),
            ..usage("anthropic")
        };
        cache.usage.insert("anthropic".into(), limited(30 * MINUTE));
        assert!(cache.due("anthropic", 10 * MINUTE));
        cache.run_ended = Some("anthropic".into());
        assert!(!cache.due("anthropic", 39 * MINUTE));
        assert!(cache.due("anthropic", 40 * MINUTE));

        cache
            .usage
            .insert("anthropic".into(), limited(10 * 24 * 60 * MINUTE));
        assert!(!cache.due("anthropic", 69 * MINUTE));
        assert!(cache.due("anthropic", 70 * MINUTE));

        let mut unsupported = usage("openrouter");
        unsupported.error_kind = Some("unsupported".into());
        cache.usage.insert("openrouter".into(), unsupported);
        assert!(cache.due("openrouter", 0));
        cache.run_ended = Some("openrouter".into());
        assert!(!cache.due("openrouter", 2 * MINUTE));
        assert!(cache.due("openrouter", 15 * MINUTE));
    }

    #[test]
    fn the_login_of_the_request_picks_the_usage() {
        assert_eq!(
            provider_of(&on("openai-codex", None)).as_deref(),
            Some("openai-codex")
        );
        assert_eq!(provider_of(&on("openrouter", None)), None);
        assert_eq!(
            provider_of(&on("anthropic-2", Some("anthropic-2"))).as_deref(),
            Some("anthropic-2")
        );
        assert_eq!(
            provider_of(&on("anthropic", Some("anthropic-2"))).as_deref(),
            Some("anthropic-2")
        );
        assert_eq!(
            provider_of(&on("router", Some("openai-codex"))).as_deref(),
            Some("openai-codex")
        );
        assert_eq!(segment_text(&on("openrouter", None), false), None);
        assert_eq!(segment_role(&on("openrouter", None)), Role::ContextOk);
    }

    #[test]
    fn cached_errors_hide_the_segment() {
        store(ProviderUsage {
            provider: "cursor".into(),
            error: Some("not logged in".into()),
            ..ProviderUsage::default()
        });
        assert_eq!(segment_text(&on("cursor", None), false), None);
        assert_eq!(segment_text(&on("cursor", None), true), None);
    }
}
