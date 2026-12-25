//! Where events go besides subscribers: notices in attached terminals and pi sessions, desktop
//! notifications, and the user's hooks.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast::error::RecvError;

use super::{Daemon, dlog};
use crate::config::Hook;
use crate::proto::{Attention, Control, Event, methods as m};

pub async fn run(daemon: Arc<Daemon>) {
    let mut events = daemon.bus.subscribe();
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        let config = daemon.config();
        if event.topic == "attention" {
            notice(&daemon, &event, config.notify.in_pi);
            if config.notify.desktop {
                desktop(&event);
            }
        }
        for hook in &config.hooks {
            let wants = if hook.on.is_empty() {
                event.topic == "attention"
            } else {
                hook.on.iter().any(|on| on == &event.topic)
            };
            if wants {
                let hook = hook.clone();
                let event = event.clone();
                tokio::spawn(run_hook(hook, event));
            }
        }
    }
}

/// Tells every attached terminal, and, with `in_pi`, the pi of each attached session other than the
/// one that wants attention.
fn notice(daemon: &Daemon, event: &Event, in_pi: bool) {
    let Some(id) = event.session.as_deref() else {
        return;
    };
    let Ok(kind) = serde_json::from_value::<Attention>(event.data["kind"].clone()) else {
        return;
    };
    let name = event.data["name"].as_str().unwrap_or(id).to_owned();
    let text = event.data["text"].as_str().unwrap_or_default().to_owned();
    let control = Control::Notice {
        session: id.to_owned(),
        name: name.clone(),
        kind,
        text: text.clone(),
    };
    for session in daemon.sessions() {
        if session.id == id {
            continue;
        }
        let watched = session.tell_clients(control.clone(), None) > 0;
        if in_pi
            && watched
            && let Some(bridge) = session.bridge()
        {
            bridge.notify(
                m::BRIDGE_NOTIFY,
                json!({ "session": id, "name": name, "kind": kind, "text": text }),
            );
        }
    }
}

fn desktop(event: &Event) {
    let name = event.data["name"].as_str().unwrap_or("pi");
    let kind = serde_json::from_value::<Attention>(event.data["kind"].clone())
        .map(Attention::label)
        .unwrap_or("attention");
    let text = event.data["text"].as_str().unwrap_or_default();
    let title = format!("pi · {name} · {kind}");
    let mut command = if cfg!(target_os = "macos") {
        let script = format!(
            "display notification {} with title {}",
            applescript_string(text),
            applescript_string(&title)
        );
        let mut command = tokio::process::Command::new("osascript");
        command.arg("-e").arg(script);
        command
    } else if cfg!(windows) {
        return;
    } else {
        let mut command = tokio::process::Command::new("notify-send");
        command.args(["--app-name=pi", "--", &title, text]);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    match command.spawn() {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
            });
        }
        Err(err) => dlog!("desktop notification: {err}"),
    }
}

fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Replaces `{id}`, `{name}`, `{state}`, `{kind}`, `{summary}`, `{cwd}`, and `{topic}`.
fn expand(arg: &str, event: &Event) -> String {
    let field = |key: &str| -> String {
        match &event.data[key] {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }
    };
    arg.replace("{id}", event.session.as_deref().unwrap_or_default())
        .replace("{name}", &field("name"))
        .replace("{state}", &field("state"))
        .replace("{kind}", &field("kind"))
        .replace("{summary}", &field("text"))
        .replace("{cwd}", &field("cwd"))
        .replace("{topic}", &event.topic)
}

async fn run_hook(hook: Hook, event: Event) {
    let Some((program, args)) = hook.command.split_first() else {
        return;
    };
    let mut command = tokio::process::Command::new(expand(program, &event));
    command
        .args(args.iter().map(|arg| expand(arg, &event)))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            dlog!("hook {program}: {err}");
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let mut payload = serde_json::to_vec(&event).unwrap_or_default();
        payload.push(b'\n');
        let _ = stdin.write_all(&payload).await;
    }
    let timeout = Duration::from_secs(hook.timeout_secs.max(1));
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) if !output.status.success() => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            dlog!(
                "hook {program} for {}: {} {}",
                event.topic,
                output.status,
                crate::util::first_line(&stderr, 200)
            );
        }
        Ok(Ok(_)) => {}
        Ok(Err(err)) => dlog!("hook {program}: {err}"),
        Err(_) => dlog!(
            "hook {program} for {} timed out after {timeout:?}",
            event.topic
        ),
    }
}
