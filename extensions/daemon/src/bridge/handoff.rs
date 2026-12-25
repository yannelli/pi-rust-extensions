//! `/detach`: in a terminal pi, moves the conversation into the daemon and closes this pi; in a
//! daemon session, detaches the terminals attached to it.

use std::path::PathBuf;

use pi_ext_sdk::Host;
use serde_json::json;

use super::Bridge;
use crate::client::Client;
use crate::proto::{CreateRequest, methods as m};

pub async fn detach(bridge: &Bridge, host: &Host) -> pi_ext_sdk::Result<()> {
    if let Some(peer) = bridge.peer.get() {
        let reply = peer
            .call(m::DETACH_CLIENTS, json!({ "reason": "/detach in pi" }))
            .await;
        match reply {
            Ok(value) if value["detached"].as_u64() == Some(0) => {
                host.notify_info("No terminal is attached to this session.")
                    .await?;
            }
            Ok(_) => {}
            Err(err) => host.notify_error(format!("Cannot detach: {err}")).await?,
        }
        return Ok(());
    }
    let Some(snapshot) = host.snapshot() else {
        return host.notify_error("pi has not started a session yet.").await;
    };
    if !host.has_ui() {
        return host
            .notify_error("/detach works in pi's terminal interface.")
            .await;
    }
    let file = snapshot
        .session_file
        .clone()
        .filter(|f| std::path::Path::new(f).is_file());
    let args = match (&file, &snapshot.session_id) {
        (Some(file), _) => vec!["--session".to_owned(), file.clone()],
        (None, Some(id)) => vec!["--session-id".to_owned(), id.clone()],
        (None, None) => {
            return host
                .notify_error("This pi has no session to hand over.")
                .await;
        }
    };
    let name = snapshot
        .session_name
        .clone()
        .unwrap_or_else(|| crate::util::base_name(&snapshot.cwd));
    let prog = crate::cli::prog();
    let confirmed = host
        .confirm(
            "Move this session to the daemon?",
            &format!(
                "pi closes here and the conversation continues in the daemon, also after this terminal closes.\nReattach from any terminal: {prog} a {}",
                crate::util::clean_name(&name)
            ),
        )
        .await?;
    if !confirmed {
        return Ok(());
    }
    let paths = super::paths(host);
    let client = match Client::connect_or_start(&paths, "pi-daemon-detach").await {
        Ok(client) => client,
        Err(err) => {
            return host
                .notify_error(format!("Cannot start the daemon: {err}"))
                .await;
        }
    };
    let (cols, rows) = (
        snapshot.terminal_width.map(|w| w as u16),
        snapshot.terminal_height.map(|h| h as u16),
    );
    let request = CreateRequest {
        cwd: snapshot.cwd.clone(),
        name: Some(name),
        program: pi_program().map(|p| p.to_string_lossy().into_owned()),
        args,
        env: crate::cli::session_env(),
        cols,
        rows,
        wait_pid: Some(crate::sys::parent_pid()),
        ..CreateRequest::default()
    };
    match client.create(&request).await {
        Ok(_) => {
            host.pi_call("ctx", "shutdown", Vec::new()).await?;
            Ok(())
        }
        Err(err) => {
            host.notify_error(format!(
                "The daemon cannot take this session: {}",
                err.message
            ))
            .await
        }
    }
}

/// The pi that runs this extension, for new sessions that should use the same pi.
pub fn pi_program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PI_BIN").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let exe = parent_exe()?;
    let name = exe.file_name()?.to_str()?.to_ascii_lowercase();
    (name.starts_with("pi") && exe.is_file()).then_some(exe)
}

#[cfg(unix)]
fn parent_exe() -> Option<PathBuf> {
    let pid = crate::sys::parent_pid();
    if let Ok(path) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        return Some(path);
    }
    let output = std::process::Command::new("ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    path.is_absolute().then_some(path)
}

#[cfg(windows)]
fn parent_exe() -> Option<PathBuf> {
    crate::sys::windows::process_path(crate::sys::parent_pid())
}
