//! The `daemon` item of pi's status line: the session name in a daemon session; elsewhere, while
//! a daemon runs, how many sessions run and how many want attention.

use std::collections::BTreeMap;

use pi_ext_sdk::Host;

use crate::client::Client;
use crate::config::Config;
use crate::proto::{Attention, SessionInfo};

const KEY: &str = "daemon";

fn config(host: &Host) -> Config {
    Config::load(&super::paths(host).config).0
}

/// `⧉ api-fix · ctrl+\ detaches` in a session the daemon runs.
pub async fn show_session(host: &Host, name: &str) {
    let config = config(host);
    if !config.status_line || !host.has_ui() {
        return;
    }
    let key = crate::term::DetachKey::parse(&config.detach_key)
        .map(|k| k.label())
        .unwrap_or_else(|_| config.detach_key.clone());
    let text = format!("⧉ {name} · {key} detaches");
    let _ = host.set_status(KEY, Some(&text)).await;
}

/// Shows the daemon's sessions while one runs; does nothing when none does.
pub async fn watch(host: Host) {
    if !config(&host).status_line || !host.has_ui() {
        return;
    }
    let paths = super::paths(&host);
    let Ok(client) = Client::connect(&paths, "pi-daemon-status").await else {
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
        let text = summary(sessions.values());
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

/// `⧉ 3 running · 1 needs you`, or nothing without running sessions.
fn summary<'a>(sessions: impl Iterator<Item = &'a SessionInfo>) -> String {
    let (mut live, mut waiting) = (0, 0);
    for session in sessions {
        if session.state.is_live() {
            live += 1;
        }
        if matches!(session.attention, Some(Attention::Input | Attention::Error)) {
            waiting += 1;
        }
    }
    match (live, waiting) {
        (0, 0) => String::new(),
        (live, 0) => format!("⧉ {live} running"),
        (live, waiting) => format!("⧉ {live} running · {waiting} need you"),
    }
}
