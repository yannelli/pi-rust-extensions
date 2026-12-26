//! The `daemon` item of pi's status line: the session name in a daemon session; elsewhere, while
//! a daemon runs, how many agents work or need input.

use std::collections::BTreeMap;

use pi_ext_sdk::Host;

use crate::client::Client;
use crate::config::Config;
use crate::proto::SessionInfo;
use crate::view::{self, Group};

const KEY: &str = "daemon";

fn config(host: &Host) -> Config {
    Config::load(&super::paths(host).config).0
}

/// `⧉ api-fix · ← agents` in a session the daemon runs.
pub async fn show_session(host: &Host, name: &str) {
    let config = config(host);
    if !config.status_line {
        return;
    }
    let text = format!("⧉ {name}{}", hint(host, &config));
    let _ = host.set_status(KEY, Some(&text)).await;
}

/// ` · ← agents` while the key works.
fn hint(host: &Host, config: &Config) -> &'static str {
    let works = |init: pi_ext_sdk::InitParams| init.has_feature("shortcut.when");
    if config.left_arrow && host.init().is_some_and(works) {
        " · ← agents"
    } else {
        ""
    }
}

/// Shows the daemon's sessions while one runs; does nothing when none does.
pub async fn watch(host: Host) {
    let config = config(&host);
    if !config.status_line {
        return;
    }
    let hint = hint(&host, &config);
    let paths = super::paths(&host);
    let Ok(client) = Client::connect(&paths, "status").await else {
        return;
    };
    let Ok(list) = client.list().await else {
        return;
    };
    let mut sessions: BTreeMap<String, SessionInfo> =
        list.into_iter().map(|s| (s.id.clone(), s)).collect();
    let Ok(mut events) = client.subscribe(&["session."]).await else {
        return;
    };
    let mut shown = String::new();
    loop {
        let mut text = summary(sessions.values());
        if !text.is_empty() {
            text.push_str(hint);
        }
        if text != shown {
            let _ = host
                .set_status(KEY, (!text.is_empty()).then_some(text.as_str()))
                .await;
            shown = text;
        }
        let Some(event) = events.recv().await else {
            break;
        };
        match event.topic.as_str() {
            "session.removed" => {
                if let Some(id) = &event.session {
                    sessions.remove(id);
                }
            }
            _ => {
                if let Ok(info) = serde_json::from_value::<SessionInfo>(event.data) {
                    sessions.insert(info.id.clone(), info);
                }
            }
        }
    }
    let _ = host.set_status(KEY, None).await;
}

/// `⧉ 1 needs input · 2 working`, or nothing while no agent runs.
fn summary<'a>(sessions: impl Iterator<Item = &'a SessionInfo>) -> String {
    let live: Vec<&SessionInfo> = sessions.filter(|s| s.state.is_live()).collect();
    let counts = view::counts(live.iter().copied());
    let busy: Vec<String> = counts
        .iter()
        .filter(|(group, _)| *group != Group::Completed)
        .map(|(group, count)| format!("{count} {}", group.label().to_lowercase()))
        .collect();
    match (busy.is_empty(), live.len()) {
        (_, 0) => String::new(),
        (true, count) => format!("⧉ {count} idle"),
        (false, _) => format!("⧉ {}", busy.join(" · ")),
    }
}
