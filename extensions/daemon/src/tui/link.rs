//! The connection of a page to the daemon: requests, and the events that keep it current.

use tokio::sync::mpsc::UnboundedReceiver;

use crate::client::Client;
use crate::paths::Paths;
use crate::proto::{Event, SessionInfo};

const NAME: &str = "agents";

pub struct Link {
    pub paths: Paths,
    client: Option<Client>,
    events: Option<UnboundedReceiver<Event>>,
}

impl Link {
    /// Connects to a running daemon, else reads the saved agents without starting one.
    pub async fn open(paths: Paths) -> (Link, Result<Vec<SessionInfo>, String>) {
        let mut link = Link {
            paths,
            client: None,
            events: None,
        };
        let sessions = match Client::connect(&link.paths, NAME).await {
            Ok(client) => Ok(link.adopt(client).await),
            Err(_) => crate::saved::read(&link.paths.registry),
        };
        (link, sessions)
    }

    async fn adopt(&mut self, client: Client) -> Vec<SessionInfo> {
        // Subscribed first, so no change falls between the list and the events.
        self.events = client
            .subscribe(&["session.", "daemon.", "events."])
            .await
            .ok();
        let sessions = client.list().await.unwrap_or_default();
        self.client = Some(client);
        sessions
    }

    /// The daemon, started when none runs. A new connection also returns the sessions.
    pub async fn ensure(&mut self) -> Result<(&Client, Option<Vec<SessionInfo>>), String> {
        let mut sessions = None;
        if self.client.as_ref().is_none_or(Client::is_closed) {
            let client = Client::connect_or_start(&self.paths, NAME)
                .await
                .map_err(|err| err.to_string())?;
            sessions = Some(self.adopt(client).await);
        }
        match &self.client {
            Some(client) => Ok((client, sessions)),
            None => Err("no daemon".into()),
        }
    }

    pub fn client(&self) -> Result<&Client, String> {
        self.client
            .as_ref()
            .filter(|c| !c.is_closed())
            .ok_or_else(|| "The daemon is not running.".to_owned())
    }

    pub fn close(&mut self) {
        self.client = None;
        self.events = None;
    }

    /// The next event, or `None` once the connection ended; waits forever without one. Cancel
    /// safe.
    pub async fn next(&mut self) -> Option<Event> {
        match self.events.as_mut() {
            Some(events) => events.recv().await,
            None => std::future::pending().await,
        }
    }
}
