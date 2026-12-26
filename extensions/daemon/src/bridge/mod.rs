//! The extension inside pi.
//!
//! It adds `/daemon` (the daemon's settings), `/background` (moves the conversation to the
//! daemon), and the agents view: the left arrow key on an empty prompt, `/agents` when no other
//! extension has that command, and a `daemon:agents` message on `pi.events`.
//!
//! In a pi that the daemon runs (`PI_DAEMON_SESSION` is set), it also connects to the daemon at the
//! first `session_start`, subscribes to the agent events, and reports status; the daemon sends it
//! prompts, aborts, notices, and transcript requests. In any other pi it subscribes to no events,
//! and shows a status item while a daemon runs.
//!
//! Other extensions of the session talk to it on `pi.events`:
//! - `daemon:agents` opens the agents view.
//! - `daemon:meta` `{ key, text, color? }` puts a badge on the session (`text: null` removes it).
//! - `daemon:info` is emitted at start: `{ session, name, daemon }`, or `{ session: null }`
//!   outside the daemon.

mod handoff;
mod remote;
mod report;
mod status;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use pi_ext_sdk::{CommandCtx, EventCtx, Extension, Host, ShortcutSpec};
use serde_json::{Value, json};

use crate::client;
use crate::config::Config;
use crate::paths::Paths;
use crate::peer::Peer;
use crate::proto::{
    BridgeHello, MetaItem, SessionStatus, State, StatusUpdate, TranscriptItem, methods as m,
};

/// The connection of a daemon session's pi.
#[derive(Default)]
pub struct Bridge {
    pub peer: OnceLock<Peer>,
    pub host: OnceLock<Host>,
    pub session: OnceLock<String>,
    /// When this extension, and so its pi, started.
    started_at: u64,
    /// The updates of events that came before the first report; `None` once it is sent.
    early: Mutex<Option<Vec<StatusUpdate>>>,
    /// An event had the text of an answer.
    answer_seen: AtomicBool,
    /// The agents view is open in this pi.
    showing: AtomicBool,
    /// The status item follows the daemon.
    watching: AtomicBool,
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
        let Some(mut update) = update else { return };
        if update.status.last_text.is_some() {
            self.answer_seen.store(true, Ordering::Relaxed);
        } else if update.state == Some(State::Idle)
            && !self.answer_seen.swap(true, Ordering::Relaxed)
        {
            // The first run answered before the events arrived.
            let file = update.pi_session_file.as_deref().map(Path::new);
            let items = file.and_then(|file| crate::transcript::read_file(file, 20).ok());
            update.status.last_text = report::answer(&items.unwrap_or_default(), self.started_at);
        }
        match self.early.lock().unwrap().as_mut() {
            Some(early) => early.push(update),
            None => self.report(update),
        }
    }

    /// Reports the state that pi had before the events arrived, with the end of its conversation,
    /// then the events since. pi runs a prompt of its command line at once, so the start of that
    /// run, or all of it, may not be among the events.
    fn report_first(&self, mut update: StatusUpdate, idle: bool, items: &[TranscriptItem]) {
        let mut guard = self.early.lock().unwrap();
        let early = guard.take().unwrap_or_default();
        let prompt = items.iter().rev().find(|item| item.role == "user");
        update.status.last_prompt = prompt.map(|item| report::cut(&item.text, 200));
        update.status.last_text = report::answer(items, 0);
        let ran = report::answer(items, self.started_at).is_some()
            || early.iter().any(|event| event.state == Some(State::Idle));
        if ran || !idle {
            self.report(StatusUpdate {
                state: Some(State::Working),
                status: SessionStatus {
                    run_started_at: Some(self.started_at),
                    ..SessionStatus::default()
                },
                ..StatusUpdate::default()
            });
        }
        update.state = idle.then_some(State::Idle);
        self.report(update);
        for event in early {
            self.report(event);
        }
    }
}

/// Whether pi draws its own interface here; RPC and ACP clients have no panels or status line.
fn in_terminal(host: &Host) -> bool {
    host.has_ui() && host.init().is_some_and(|init| init.mode == "tui")
}

/// Shows the status item while the daemon runs. The daemon may start later than this pi, so every
/// way to the agents calls this.
fn watch_agents(bridge: &Arc<Bridge>, host: &Host) {
    if bridge.peer.get().is_some()
        || !in_terminal(host)
        || bridge.watching.swap(true, Ordering::SeqCst)
    {
        return;
    }
    let (bridge, host) = (bridge.clone(), host.clone());
    tokio::spawn(async move {
        status::watch(host).await;
        bridge.watching.store(false, Ordering::SeqCst);
    });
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
    let bridge = Arc::new(Bridge {
        started_at: crate::util::now_ms(),
        early: Mutex::new(Some(Vec::new())),
        ..Bridge::default()
    });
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
    ext.on_start(move |host: Host| {
        let bridge = starting.clone();
        async move {
            start(bridge, host).await;
            Ok(())
        }
    })
    .command(
        "daemon",
        "Settings of the daemon that runs background agents",
        |_args: String, ctx: CommandCtx| async move {
            if !in_terminal(ctx.host()) {
                let text = "/daemon needs pi's terminal interface.";
                return ctx.host().notify_error(text).await;
            }
            crate::tui::panel::settings(ctx.host()).await
        },
    )
    .command(
        "background",
        "Continue this conversation in the background; with an empty one, start an agent (`/background fix the tests`)",
        move |args: String, ctx: CommandCtx| {
            let bridge = bridge.clone();
            async move {
                let done = handoff::background(&bridge, ctx.host(), args.trim()).await;
                watch_agents(&bridge, ctx.host());
                done
            }
        },
    )
}

/// Opens the agents view: in a daemon session in place of pi, else in a panel.
async fn show_agents(bridge: &Arc<Bridge>, host: &Host) -> pi_ext_sdk::Result<()> {
    if let Some(peer) = bridge.peer.get() {
        return match peer.call(m::SHOW_AGENTS, json!({})).await {
            Ok(_) => Ok(()),
            Err(err) => {
                host.notify_error(format!("Cannot show the agents: {err}"))
                    .await
            }
        };
    }
    if !in_terminal(host) {
        let text = "The agents view needs pi's terminal interface.";
        return host.notify_error(text).await;
    }
    if bridge.showing.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let opened = crate::tui::panel::agents(host).await;
    bridge.showing.store(false, Ordering::SeqCst);
    watch_agents(bridge, host);
    match opened? {
        Some(id) => handoff::open(host, &id).await,
        None => Ok(()),
    }
}

/// The ways to the agents view that depend on pi and on the other extensions.
async fn add_ways_to_agents(bridge: &Arc<Bridge>, host: &Host) -> pi_ext_sdk::Result<()> {
    let Some(init) = host.init().filter(|_| in_terminal(host)) else {
        return Ok(());
    };
    if init.has_feature("shortcut.when") && Config::load(&paths(host).config).0.left_arrow {
        let spec = ShortcutSpec {
            shortcut: "left".into(),
            description: Some("Show the background agents (empty prompt)".into()),
            when: Some("emptyEditor".into()),
        };
        let bridge = bridge.clone();
        let show = move |ctx: CommandCtx| {
            let bridge = bridge.clone();
            async move { show_agents(&bridge, ctx.host()).await }
        };
        host.register_shortcut_spec(spec, show).await?;
    }
    let taken = host.all_commands().await?;
    if !taken.iter().any(|command| command["name"] == "agents") {
        let bridge = bridge.clone();
        let show = move |_args: String, ctx: CommandCtx| {
            let bridge = bridge.clone();
            async move { show_agents(&bridge, ctx.host()).await }
        };
        host.register_command("agents", "Show the background agents", show)
            .await?;
    }
    let mut messages = host.subscribe("daemon:agents").await?;
    let (bridge, host) = (bridge.clone(), host.clone());
    tokio::spawn(async move {
        while messages.recv().await.is_some() {
            if let Err(err) = show_agents(&bridge, &host).await {
                pi_ext_sdk::warn!("daemon: cannot show the agents: {err}");
            }
        }
    });
    Ok(())
}

async fn start(bridge: Arc<Bridge>, host: Host) {
    let _ = bridge.host.set(host.clone());
    crate::cli::host_runs_commands(host.init().is_some_and(|init| init.has_feature("cli")));
    if let Err(err) = add_ways_to_agents(&bridge, &host).await {
        pi_ext_sdk::warn!("daemon: {err}");
    }
    let session = std::env::var("PI_DAEMON_SESSION")
        .ok()
        .filter(|s| !s.is_empty());
    let token = std::env::var("PI_DAEMON_SESSION_TOKEN").unwrap_or_default();
    let Some(session) = session else {
        let _ = host.emit("daemon:info", json!({ "session": null })).await;
        watch_agents(&bridge, &host);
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
    // Asked before the conversation is read: an idle pi has saved all of it.
    let idle = host.is_idle().await.unwrap_or(true);
    let snapshot = host.snapshot();
    let mut update = snapshot
        .as_ref()
        .map(|snapshot| report::from_snapshot(snapshot))
        .unwrap_or_default();
    update.status.pi_version = host.init().map(|i| i.pi_version);
    let items = match snapshot.and_then(|snapshot| snapshot.session_file.clone()) {
        Some(file) => {
            let read = move || crate::transcript::read_file(file.as_ref(), 20);
            let items = tokio::task::spawn_blocking(read).await;
            items.ok().and_then(Result::ok).unwrap_or_default()
        }
        None => Vec::new(),
    };
    bridge.report_first(update, idle, &items);
    let _ = host
        .emit(
            "daemon:info",
            json!({ "session": session, "name": name, "daemon": reply.daemon.version }),
        )
        .await;
    if in_terminal(&host) {
        status::show_session(&host, &name).await;
    }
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
