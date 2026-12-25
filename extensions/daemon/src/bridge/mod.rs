//! The extension inside pi.
//!
//! In a pi that the daemon runs (`PI_DAEMON_SESSION` is set), it connects to the daemon at the
//! first `session_start`, subscribes to the agent events, and reports status; the daemon sends it
//! prompts, aborts, notices, and transcript requests. In any other pi it subscribes to no events:
//! it adds `/daemon` (the session browser) and `/detach` (hand the conversation to the daemon),
//! and shows a status item while a daemon runs.
//!
//! Other extensions of the session talk to it on `pi.events`:
//! - `daemon:meta` `{ key, text, color? }` puts a badge on the session (`text: null` removes it).
//! - `daemon:info` is emitted at start: `{ session, name, daemon }`, or `{ session: null }`
//!   outside the daemon.

mod handoff;
mod remote;
mod report;
mod status;

use std::sync::{Arc, Mutex, OnceLock};

use pi_ext_sdk::{EventCtx, Extension, Host};
use serde_json::{Value, json};

use crate::client;
use crate::paths::Paths;
use crate::peer::Peer;
use crate::proto::{BridgeHello, MetaItem, StatusUpdate, methods as m};
pub use handoff::pi_program;

/// The connection of a daemon session's pi.
#[derive(Default)]
pub struct Bridge {
    pub peer: OnceLock<Peer>,
    pub host: OnceLock<Host>,
    pub session: OnceLock<String>,
    totals: Mutex<report::Totals>,
    asking: Mutex<bool>,
}

impl Bridge {
    fn report(&self, update: StatusUpdate) {
        if let Some(peer) = self.peer.get()
            && let Ok(params) = serde_json::to_value(&update)
        {
            peer.notify(m::BRIDGE_STATUS, params);
        }
    }

    fn on_event(&self, ev: &EventCtx) {
        if self.peer.get().is_none() {
            return;
        }
        let update = {
            let mut totals = self.totals.lock().unwrap();
            let mut asking = self.asking.lock().unwrap();
            report::for_event(
                ev.name(),
                ev.event(),
                ev.snapshot(),
                &mut totals,
                &mut asking,
            )
        };
        if let Some(update) = update {
            self.report(update);
        }
    }
}

/// The daemon of this pi's agent directory.
pub fn paths(host: &Host) -> Paths {
    Paths::for_agent_dir(&host.agent_dir())
}

const EVENTS: &[&str] = &[
    "agent_start",
    "agent_settled",
    "tool_execution_start",
    "tool_execution_end",
    "message_end",
    "session_start",
];

pub fn extension() -> Extension {
    let bridge = Arc::new(Bridge::default());
    let mut ext = Extension::new(crate::NAME);
    for event in EVENTS {
        let bridge = bridge.clone();
        ext = ext.on_later(event, move |ev: EventCtx| {
            let bridge = bridge.clone();
            async move {
                bridge.on_event(&ev);
                Ok(())
            }
        });
    }
    let starting = bridge.clone();
    let commands = bridge.clone();
    let detaching = bridge.clone();
    ext.on_start(move |host: Host| {
        let bridge = starting.clone();
        async move {
            start(bridge, host).await;
            Ok(())
        }
    })
    .command(
        "daemon",
        "Browse, attach to, and start detachable pi sessions",
        move |args: String, ctx: pi_ext_sdk::CommandCtx| {
            let bridge = commands.clone();
            async move { crate::tui::panel::run(bridge, ctx.host().clone(), args).await }
        },
    )
    .command(
        "detach",
        "Keep this conversation running in the daemon and close this pi",
        move |_args: String, ctx: pi_ext_sdk::CommandCtx| {
            let bridge = detaching.clone();
            async move { handoff::detach(&bridge, ctx.host()).await }
        },
    )
}

async fn start(bridge: Arc<Bridge>, host: Host) {
    let _ = bridge.host.set(host.clone());
    let session = std::env::var("PI_DAEMON_SESSION")
        .ok()
        .filter(|s| !s.is_empty());
    let token = std::env::var("PI_DAEMON_SESSION_TOKEN").unwrap_or_default();
    let Some(session) = session else {
        let _ = host.emit("daemon:info", json!({ "session": null })).await;
        status::watch(host).await;
        return;
    };
    let hello = BridgeHello {
        session: session.clone(),
        token,
        parent_pid: crate::sys::parent_pid(),
    };
    let handler = remote::handler(bridge.clone());
    let (peer, reply) = match client::bridge(&paths(&host), hello, handler).await {
        Ok(connected) => connected,
        // A nested pi (a subagent) of a daemon session inherits its environment; the daemon
        // accepts only the session's own pi, and the others run without a bridge.
        Err(_) => return,
    };
    let _ = bridge.session.set(session.clone());
    let _ = bridge.peer.set(peer.clone());
    let name = reply
        .session
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_default();
    if let Err(err) = host.subscribe_events(EVENTS).await {
        pi_ext_sdk::warn!("daemon: cannot subscribe to events: {err}");
    }
    if let Some(snapshot) = host.snapshot() {
        let mut update = report::from_snapshot(&snapshot);
        update.state = Some(if snapshot.is_idle == Some(false) {
            crate::proto::State::Working
        } else {
            crate::proto::State::Idle
        });
        update.status.pi_version = host.init().map(|i| i.pi_version);
        bridge.report(update);
    }
    let _ = host
        .emit(
            "daemon:info",
            json!({ "session": session, "name": name, "daemon": reply.daemon.version }),
        )
        .await;
    status::show_session(&host, &name).await;
    let meta_host = host.clone();
    let meta_bridge = bridge.clone();
    tokio::spawn(async move { forward_meta(meta_bridge, meta_host).await });
}

/// `daemon:meta` messages of other extensions become badges on the session.
async fn forward_meta(bridge: Arc<Bridge>, host: Host) {
    let Ok(mut messages) = host.subscribe("daemon:meta").await else {
        return;
    };
    while let Some(data) = messages.recv().await {
        let Some(key) = data["key"]
            .as_str()
            .filter(|k| !k.is_empty() && k.len() <= 64)
        else {
            continue;
        };
        let item = match &data["text"] {
            Value::String(text) if !text.is_empty() => Some(MetaItem {
                text: crate::util::first_line(text, 80),
                color: data["color"].as_str().map(str::to_owned),
                at: crate::util::now_ms(),
            }),
            _ => None,
        };
        let mut update = StatusUpdate::default();
        update.meta.insert(key.to_owned(), item);
        bridge.report(update);
    }
}
