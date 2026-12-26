//! Stopping and restarting the daemon, for the command line and the settings page.

use std::time::Duration;

use serde_json::json;

use crate::client::Client;
use crate::paths::Paths;
use crate::proto::methods as m;

const NAME: &str = "cli";

/// Connects without starting a daemon; `None` when none runs.
pub async fn running(paths: &Paths) -> Result<Option<Client>, String> {
    match Client::connect(paths, NAME).await {
        Ok(client) => Ok(Some(client)),
        Err(err) if crate::ipc::not_running(&err) => Ok(None),
        Err(err) => Err(format!("cannot reach the daemon: {err}")),
    }
}

pub async fn connect_or_start(paths: &Paths) -> Result<Client, String> {
    Client::connect_or_start(paths, NAME)
        .await
        .map_err(|err| format!("cannot reach the daemon: {err}"))
}

/// Asks the daemon to stop and waits until it did. Returns how many sessions it stopped.
pub async fn stop(paths: &Paths, client: Client) -> Result<usize, String> {
    let reply = client
        .call_value(m::DAEMON_SHUTDOWN, json!({}))
        .await
        .map_err(|err| err.message)?;
    client.closed().await;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while running(paths).await?.is_some() {
        if std::time::Instant::now() > deadline {
            return Err("the daemon did not stop within 30 seconds".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(reply["stopping"].as_u64().unwrap_or(0) as usize)
}

pub struct Restarted {
    pub client: Client,
    /// Sessions that ran before, and how many of them run again.
    pub before: usize,
    pub again: usize,
    /// Why the others did not start.
    pub problems: Vec<String>,
}

/// Stops the daemon when one runs, starts it, and starts the sessions that ran again.
pub async fn restart(paths: &Paths) -> Result<Restarted, String> {
    let mut live = Vec::new();
    if let Some(client) = running(paths).await? {
        let sessions = client.list().await.map_err(|err| err.to_string())?;
        live.extend(
            sessions
                .into_iter()
                .filter(|s| s.state.is_live() && !s.transient),
        );
        stop(paths, client).await?;
    }
    let client = connect_or_start(paths).await?;
    let env = crate::cli::session_env();
    let mut problems = Vec::new();
    for session in &live {
        if let Err(err) = client.revive(&session.id, &env).await {
            problems.push(format!("{}: {}", session.label(), err.message));
        }
    }
    Ok(Restarted {
        client,
        before: live.len(),
        again: live.len() - problems.len(),
        problems,
    })
}
