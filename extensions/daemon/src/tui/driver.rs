//! Runs the browser's actions against the daemon and keeps its sessions current from events.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::model::{Action, Browser, NewForm, Tone};
use crate::client::Client;
use crate::paths::Paths;
use crate::proto::{CreateRequest, Event, WorktreeRequest, methods as m};

/// What the front-end does after an action.
pub enum Outcome {
    Continue,
    Quit,
    Attach { id: String, read_only: bool },
}

pub struct Driver {
    pub browser: Browser,
    pub paths: Paths,
    client: Option<Client>,
    events: Option<UnboundedReceiver<Event>>,
    /// The pi program for new sessions; `None` lets the daemon choose.
    pub program: Option<String>,
    /// The selected session changed since the transcript was fetched.
    stale: bool,
    fetched: Instant,
}

const NAME: &str = "pi-daemon-browser";

impl Driver {
    /// Connects to a running daemon; without one, the browser shows that none runs.
    pub async fn open(paths: Paths, browser: Browser) -> Driver {
        let mut driver = Driver {
            browser,
            paths,
            client: None,
            events: None,
            program: None,
            stale: true,
            fetched: Instant::now() - Duration::from_secs(10),
        };
        driver.browser.service_installed = crate::launcher::service_state(&driver.paths)
            == crate::launcher::ServiceState::Installed;
        if let Ok(client) = Client::connect(&driver.paths, NAME).await {
            driver.attach_client(client).await;
        }
        driver
    }

    async fn attach_client(&mut self, client: Client) {
        self.browser.daemon = Some(client.daemon.clone());
        match client.list().await {
            Ok(sessions) => {
                self.browser.set_sessions(sessions);
            }
            Err(err) => self.browser.tell(Tone::Bad, err.to_string()),
        }
        self.events = client
            .subscribe(&["session.", "daemon.", "events."])
            .await
            .ok();
        self.client = Some(client);
        self.stale = true;
    }

    async fn ensure_client(&mut self) -> Result<&Client, String> {
        if self.client.as_ref().is_none_or(Client::is_closed) {
            let client = Client::connect_or_start(&self.paths, NAME)
                .await
                .map_err(|err| err.to_string())?;
            self.attach_client(client).await;
        }
        self.client.as_ref().ok_or_else(|| "no daemon".to_owned())
    }

    fn client(&self) -> Result<&Client, String> {
        self.client
            .as_ref()
            .filter(|c| !c.is_closed())
            .ok_or_else(|| "No daemon runs. n starts a session and the daemon.".to_owned())
    }

    /// The next daemon event; waits forever without a daemon.
    pub async fn next_event(&mut self) -> Option<Event> {
        match self.events.as_mut() {
            Some(events) => events.recv().await,
            None => std::future::pending().await,
        }
    }

    /// Applies an event. `None` means the connection ended.
    pub async fn on_event(&mut self, event: Option<Event>) {
        let Some(event) = event else {
            self.events = None;
            self.client = None;
            self.browser.daemon = None;
            self.browser.tell(Tone::Info, "The daemon stopped.");
            return;
        };
        let selected = self.browser.selected.clone();
        let changed = match event.topic.as_str() {
            "session.removed" => match event.session.as_deref() {
                Some(id) => self.browser.remove(id),
                None => None,
            },
            "events.lagged" => match self.client.as_ref().map(Client::list) {
                Some(list) => match list.await {
                    Ok(sessions) => self.browser.set_sessions(sessions),
                    Err(_) => None,
                },
                None => None,
            },
            topic if topic.starts_with("session.") => match serde_json::from_value(event.data) {
                Ok(info) => self.browser.upsert(info),
                Err(_) => None,
            },
            _ => None,
        };
        if changed.is_some() || event.session.is_some() && event.session == selected {
            self.stale = true;
        }
    }

    /// Fetches the transcript of the selected session when it changed, at most once a second
    /// for updates of the same session.
    pub async fn refresh_preview(&mut self, moved: bool) {
        if !self.stale && !moved {
            return;
        }
        if !moved && self.fetched.elapsed() < Duration::from_millis(900) {
            return;
        }
        let Some(id) = self.browser.selected.clone() else {
            return;
        };
        let Ok(client) = self.client() else {
            return;
        };
        let fetch = client.transcript(&id, 30);
        if let Ok(Ok(items)) = tokio::time::timeout(Duration::from_millis(1500), fetch).await {
            self.browser.transcript = Some((id, items));
        }
        self.stale = false;
        self.fetched = Instant::now();
    }

    /// Carries out an action.
    pub async fn run(&mut self, action: Action) -> Outcome {
        match self.execute(action).await {
            Ok(outcome) => outcome,
            Err(message) => {
                self.browser.tell(Tone::Bad, message);
                Outcome::Continue
            }
        }
    }

    async fn execute(&mut self, action: Action) -> Result<Outcome, String> {
        let name = |d: &Driver, id: &str| {
            d.browser
                .sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.label().to_owned())
                .unwrap_or_else(|| id.to_owned())
        };
        match action {
            Action::None => {}
            Action::Quit => return Ok(Outcome::Quit),
            Action::Preview(_) => self.refresh_preview(true).await,
            Action::Attach { id, read_only } => {
                let info = self.client()?.get(&id).await.map_err(|e| e.message)?;
                if let Some(own) = self.browser.caps.switch_from.clone() {
                    let reply = self
                        .client()?
                        .call_value(m::SWITCH, json!({ "id": own, "to": id }))
                        .await
                        .map_err(|e| e.message)?;
                    if reply["switched"].as_u64() == Some(0) {
                        self.browser
                            .tell(Tone::Info, "No terminal is attached to this pi.");
                        return Ok(Outcome::Continue);
                    }
                    return Ok(Outcome::Quit);
                }
                if !info.state.is_live() {
                    self.client()?
                        .revive(&id, &crate::cli::session_env())
                        .await
                        .map_err(|e| e.message)?;
                }
                return Ok(Outcome::Attach { id, read_only });
            }
            Action::Send { id, text } => {
                let reply = self
                    .client()?
                    .send(&id, &text, "auto")
                    .await
                    .map_err(|e| e.message)?;
                let how = match reply["result"]["delivered"].as_str() {
                    Some("steer") => "steering",
                    _ if reply["via"] == "keys" => "typed",
                    _ => "sent",
                };
                let label = name(self, &id);
                self.browser.tell(Tone::Good, format!("{how} to {label}"));
            }
            Action::Abort(id) => {
                self.client()?.abort(&id).await.map_err(|e| e.message)?;
                let label = name(self, &id);
                self.browser
                    .tell(Tone::Good, format!("aborted the run of {label}"));
            }
            Action::Stop(id) => {
                let label = name(self, &id);
                self.browser.tell(Tone::Busy, format!("stopping {label}"));
                self.client()?.stop(&id).await.map_err(|e| e.message)?;
                self.browser
                    .tell(Tone::Good, format!("stopped {label}; r revives it"));
            }
            Action::Kill(id) => {
                self.client()?.kill(&id).await.map_err(|e| e.message)?;
                let label = name(self, &id);
                self.browser.tell(Tone::Good, format!("killed {label}"));
            }
            Action::Revive(id) => {
                self.client()?
                    .revive(&id, &crate::cli::session_env())
                    .await
                    .map_err(|e| e.message)?;
                let label = name(self, &id);
                self.browser.tell(Tone::Good, format!("revived {label}"));
            }
            Action::Remove(id) => {
                let label = name(self, &id);
                self.client()?.remove(&id).await.map_err(|e| e.message)?;
                self.browser.tell(Tone::Good, format!("removed {label}"));
            }
            Action::Rename { id, name } => {
                let info = self
                    .client()?
                    .rename(&id, &name)
                    .await
                    .map_err(|e| e.message)?;
                self.browser
                    .tell(Tone::Good, format!("renamed to {}", info.name));
            }
            Action::MarkSeen(id) => {
                self.client()?
                    .call_value(m::MARK_SEEN, json!({ "id": id }))
                    .await
                    .map_err(|e| e.message)?;
            }
            Action::Create(form) => return self.create(*form).await,
            Action::SetSetting { key, value } => self.set_setting(&key, value).await?,
            Action::Shutdown => {
                self.client()?
                    .call_value(m::DAEMON_SHUTDOWN, json!({}))
                    .await
                    .map_err(|e| e.message)?;
                self.browser.tell(Tone::Busy, "stopping the daemon");
            }
            Action::Install => {
                let done = crate::launcher::install(&self.paths).map_err(|e| e.to_string())?;
                self.browser.service_installed = true;
                self.browser
                    .tell(Tone::Good, crate::util::first_line(&done, 200));
            }
            Action::Uninstall => {
                let done = crate::launcher::uninstall(&self.paths).map_err(|e| e.to_string())?;
                self.browser.service_installed = false;
                self.browser
                    .tell(Tone::Good, crate::util::first_line(&done, 200));
            }
            Action::Link => {
                let (path, on_path) = crate::launcher::link(&self.paths, None, "pi-daemon")
                    .map_err(|e| e.to_string())?;
                let path = crate::util::tilde(&path.to_string_lossy());
                let text = if on_path {
                    format!("wrote {path}; run pi-daemon from any shell")
                } else {
                    format!("wrote {path}; add its directory to PATH")
                };
                self.browser.tell(Tone::Good, text);
            }
        }
        Ok(Outcome::Continue)
    }

    async fn create(&mut self, form: NewForm) -> Result<Outcome, String> {
        let cwd = expand(form.cwd.text.trim());
        let cwd = std::fs::canonicalize(&cwd).map_err(|err| format!("{cwd}: {err}"))?;
        let (cols, rows) = if self.browser.caps.attach {
            crate::term::size()
        } else {
            (120, 36)
        };
        let request = CreateRequest {
            cwd: cwd.to_string_lossy().into_owned(),
            name: Some(form.name.text.trim().to_owned()).filter(|n| !n.is_empty()),
            program: self.program.clone(),
            args: super::settings::split_words(&form.args.text),
            env: crate::cli::session_env(),
            prompt: Some(form.prompt.text.trim().to_owned()).filter(|p| !p.is_empty()),
            cols: Some(cols),
            rows: Some(rows),
            worktree: form.worktree.then(|| WorktreeRequest {
                branch: Some(form.branch.text.trim().to_owned()).filter(|b| !b.is_empty()),
            }),
            ..CreateRequest::default()
        };
        self.browser.tell(Tone::Busy, "starting pi");
        let info = self
            .ensure_client()
            .await?
            .create(&request)
            .await
            .map_err(|e| e.message)?;
        self.browser.upsert(info.clone());
        self.browser.selected = Some(info.id.clone());
        self.stale = true;
        self.browser
            .tell(Tone::Good, format!("started {}", info.label()));
        if self.browser.caps.attach {
            return Ok(Outcome::Attach {
                id: info.id,
                read_only: false,
            });
        }
        Ok(Outcome::Continue)
    }

    async fn set_setting(&mut self, key: &str, value: Value) -> Result<(), String> {
        let mut root = crate::config::read_value(&self.paths.config)?;
        let text = match &value {
            Value::Null => String::new(),
            other => other.to_string(),
        };
        crate::config::set_path(&mut root, key, &text)?;
        let config = crate::config::write_value(&self.paths.config, &root)?;
        self.browser.config = config;
        if let Ok(client) = self.client() {
            let reply = client
                .call_value(m::DAEMON_RELOAD, json!({}))
                .await
                .map_err(|e| e.message)?;
            if let Some(warning) = reply["warning"].as_str() {
                self.browser.tell(Tone::Bad, warning.to_owned());
                return Ok(());
            }
            if let Ok(info) = client.info().await {
                self.browser.daemon = Some(info);
            }
        }
        self.browser.tell(Tone::Good, "saved");
        Ok(())
    }
}

fn expand(path: &str) -> String {
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => pi_ext_sdk::paths::home_dir()
            .join(rest)
            .to_string_lossy()
            .into_owned(),
        None if path == "~" => pi_ext_sdk::paths::home_dir().to_string_lossy().into_owned(),
        None => path.to_owned(),
    }
}
