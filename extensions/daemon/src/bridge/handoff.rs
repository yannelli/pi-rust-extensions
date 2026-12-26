//! Moving pi's conversation to the daemon, and giving pi's terminal to an agent.

use std::path::Path;
use std::time::Duration;

use pi_ext_sdk::Host;
use serde_json::json;

use super::Bridge;
use crate::cli::{agents_hint, pi_file, pi_program, session_env, started_by_pi};
use crate::client::Client;
use crate::config::Config;
use crate::proto::{CreateRequest, SessionInfo, methods as m};
use crate::{util, view};

/// What this pi has to hand over.
enum Conversation {
    Empty,
    /// It has messages, but pi does not save them (`--no-session`).
    Unsaved,
    Saved {
        file: String,
        name: String,
    },
}

async fn conversation(host: &Host) -> pi_ext_sdk::Result<Conversation> {
    let snapshot = host.snapshot();
    let file = snapshot
        .as_ref()
        .and_then(|s| s.session_file.clone())
        .filter(|file| Path::new(file).is_file());
    if let Some(file) = file {
        let named = snapshot.as_ref().and_then(|s| s.session_name.clone());
        let name = named
            .or_else(|| view::name_for(&crate::transcript::first_prompt(Path::new(&file))?))
            .unwrap_or_else(|| util::base_name(&host.cwd().to_string_lossy()));
        return Ok(Conversation::Saved { file, name });
    }
    let entries = host.entries().await?;
    Ok(if entries.iter().any(|entry| entry["type"] == "message") {
        Conversation::Unsaved
    } else {
        Conversation::Empty
    })
}

/// `/background [PROMPT]`.
pub async fn background(bridge: &Bridge, host: &Host, prompt: &str) -> pi_ext_sdk::Result<()> {
    if let Some(peer) = bridge.peer.get() {
        if !prompt.is_empty() {
            let deliver = (!host.is_idle().await?).then_some(pi_ext_sdk::DeliverAs::Steer);
            host.send_user_message(prompt, deliver).await?;
        }
        let reply = peer.call(m::DETACH_CLIENTS, json!({ "reason": "" })).await;
        return match reply {
            Ok(_) => Ok(()),
            Err(err) => host.notify_error(format!("Cannot leave: {err}")).await,
        };
    }
    match conversation(host).await? {
        Conversation::Empty if prompt.is_empty() => {
            let text = "This conversation is empty. /background TASK starts an agent.";
            host.notify_info(text).await
        }
        Conversation::Empty => match create(host, None, prompt).await {
            Ok(info) => {
                let text = format!("{} works in the background.", info.label());
                host.notify_info(text).await
            }
            Err(err) => host.notify_error(err).await,
        },
        Conversation::Unsaved => {
            let text = "pi does not save this conversation (--no-session), so it cannot move.";
            host.notify_error(text).await
        }
        Conversation::Saved { file, name } => {
            if !hands_over(host) {
                let text = format!(
                    "pi closes here, and the conversation continues in the background.\nOpen it again: {}",
                    agents_hint(&format!("attach {}", util::clean_name(&name)))
                );
                if !host.confirm("Move to the background?", &text).await? {
                    return Ok(());
                }
            }
            if !settle(host).await? {
                return Ok(());
            }
            match create(host, Some((file, name)), prompt).await {
                Ok(info) => leave(host, &["moved", &info.id]).await,
                Err(err) => host.notify_error(err).await,
            }
        }
    }
}

/// Opens the agent `id` on pi's terminal. This pi's conversation moves to the background.
pub async fn open(host: &Host, id: &str) -> pi_ext_sdk::Result<()> {
    if !hands_over(host) {
        let text = format!(
            "Open it from a terminal: {}",
            agents_hint(&format!("attach {id}"))
        );
        return host.notify_info(text).await;
    }
    let mut args = vec!["open".to_owned(), id.to_owned()];
    match conversation(host).await? {
        Conversation::Empty => {}
        Conversation::Unsaved => {
            let text = "pi does not save this conversation (--no-session). It ends here.";
            if !host.confirm("Leave this conversation?", text).await? {
                return Ok(());
            }
        }
        Conversation::Saved { file, name } => {
            if !settle(host).await? {
                return Ok(());
            }
            match create(host, Some((file, name)), "").await {
                Ok(info) => args.extend(["--moved".to_owned(), info.id]),
                Err(err) => return host.notify_error(err).await,
            }
        }
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    leave(host, &args).await
}

/// Whether pi can start a program on its terminal when it quits.
fn hands_over(host: &Host) -> bool {
    let runs = |init: pi_ext_sdk::InitParams| init.has_feature("shutdown.then");
    super::in_terminal(host) && host.init().is_some_and(runs)
}

/// Waits until pi is idle, after asking what to do with a run. False when the user cancels.
async fn settle(host: &Host) -> pi_ext_sdk::Result<bool> {
    const WAIT: &str = "Move after this run";
    const STOP: &str = "Stop the run and move now";
    if host.is_idle().await? {
        return Ok(true);
    }
    let options = [WAIT, STOP, "Stay here"];
    match host.select("pi is working", &options).await?.as_deref() {
        Some(WAIT) => {}
        Some(STOP) => host.abort().await?,
        _ => return Ok(false),
    }
    while !host.is_idle().await? {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(true)
}

/// A daemon session for `saved` (the file and name of this pi's conversation), which starts when
/// this pi exits, or a new one.
async fn create(
    host: &Host,
    saved: Option<(String, String)>,
    prompt: &str,
) -> Result<SessionInfo, String> {
    let paths = super::paths(host);
    let config = Config::load(&paths.config).0;
    let snapshot = host.snapshot();
    let size = |value: Option<u64>| value.and_then(|v| u16::try_from(v).ok());
    let mut request = CreateRequest {
        cwd: host.cwd().to_string_lossy().into_owned(),
        name: view::name_for(prompt),
        program: pi_program(&config),
        env: session_env(),
        cols: size(snapshot.as_ref().and_then(|s| s.terminal_width)),
        rows: size(snapshot.as_ref().and_then(|s| s.terminal_height)),
        prompt: Some(prompt.to_owned()).filter(|p| !p.is_empty()),
        ..CreateRequest::default()
    };
    if let Some((file, name)) = saved {
        request.name = Some(name);
        request.args = vec!["--session".into(), file];
        request.wait_pid = Some(crate::sys::parent_pid());
    }
    let client = Client::connect_or_start(&paths, "background")
        .await
        .map_err(|err| format!("Cannot start the daemon: {err}"))?;
    client.create(&request).await.map_err(|err| err.message)
}

/// Quits pi. When pi can, it runs `agents <args>` on its terminal.
async fn leave(host: &Host, args: &[&str]) -> pi_ext_sdk::Result<()> {
    if !hands_over(host) {
        return host.pi_call("ctx", "shutdown", Vec::new()).await.map(drop);
    }
    let program = std::env::current_exe()?;
    let mut env = json!({ "PI_CODING_AGENT_DIR": host.agent_dir() });
    if let Some(pi) = pi_file().filter(|_| started_by_pi()) {
        env["PI_CLI_PROGRAM"] = json!(pi);
    }
    let args = [&[crate::NAME, "agents"], args].concat();
    let then = json!({ "command": program, "args": args, "env": env });
    let options = vec![json!({ "then": then })];
    host.pi_call("ctx", "shutdown", options).await.map(drop)
}
