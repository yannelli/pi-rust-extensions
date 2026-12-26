//! Carries out the actions of the daemon page.

use pi_ext_sdk::Key;
use serde_json::{Value, json};

use super::{Action, Mode, Settings, Tone, render};
use crate::config::Config;
use crate::launcher::{self, ServiceState};
use crate::paths::Paths;
use crate::proto::{Event, methods as m};
use crate::tui::View;
use crate::tui::link::Link;
use crate::tui::paint::Paint;
use crate::{control, util};

pub struct SettingsView {
    state: Settings,
    link: Link,
}

impl SettingsView {
    pub async fn open(paths: Paths) -> SettingsView {
        let (config, warning) = Config::load(&paths.config);
        let state = Settings {
            daemon: None,
            config,
            config_path: util::tilde(&paths.config.to_string_lossy()),
            log_path: util::tilde(&paths.log.to_string_lossy()),
            login: launcher::service_state(&paths) == ServiceState::Installed,
            note: None,
            frame: 0,
            selected: 0,
            mode: Mode::Normal,
        };
        let (link, _) = Link::open(paths).await;
        let mut view = SettingsView { state, link };
        view.refresh().await;
        if let Some(warning) = warning {
            view.state.tell(Tone::Bad, warning);
        }
        view
    }

    async fn refresh(&mut self) {
        self.state.daemon = match self.link.client() {
            Ok(client) => client.info().await.ok(),
            Err(_) => None,
        };
    }

    async fn run(&mut self, action: Action) -> Result<Option<()>, String> {
        match action {
            Action::None => {}
            Action::Quit => return Ok(Some(())),
            Action::Set { key, value } => self.set(key, value).await?,
            Action::Start => {
                self.link.ensure().await?;
                self.refresh().await;
                self.state.tell(Tone::Good, "The daemon runs.");
            }
            Action::Stop => {
                let client = self.link.client()?;
                let reply = client.call_value(m::DAEMON_SHUTDOWN, json!({})).await;
                reply.map_err(|err| err.message)?;
                self.state.tell(Tone::Busy, "stopping the daemon");
            }
            Action::Restart => {
                self.link.close();
                let done = control::restart(&self.link.paths).await?;
                self.link.ensure().await?;
                self.refresh().await;
                let text = format!(
                    "Restarted. {} of {} agents run again.",
                    done.again, done.before
                );
                let tone = if done.problems.is_empty() {
                    Tone::Good
                } else {
                    Tone::Bad
                };
                self.state.tell(tone, text);
            }
            Action::Login(on) => {
                let paths = &self.link.paths;
                let done = if on {
                    launcher::install(paths, crate::cli::service_pi().as_deref())
                } else {
                    launcher::uninstall(paths)
                };
                let done = done.map_err(|err| err.to_string())?;
                self.state.login = on;
                self.state.tell(Tone::Good, done.replace('\n', " "));
            }
        }
        Ok(None)
    }

    async fn set(&mut self, key: &str, value: Value) -> Result<(), String> {
        let path = &self.link.paths.config;
        let mut root = crate::config::read_value(path)?;
        let text = match &value {
            Value::Null => String::new(),
            other => other.to_string(),
        };
        crate::config::set_path(&mut root, key, &text)?;
        self.state.config = crate::config::write_value(path, &root)?;
        if let Ok(client) = self.link.client() {
            let reply = client.call_value(m::DAEMON_RELOAD, json!({})).await;
            let reply = reply.map_err(|err| err.message)?;
            if let Some(warning) = reply["warning"].as_str() {
                return Err(warning.to_owned());
            }
        }
        self.state.tell(Tone::Good, "Saved.");
        Ok(())
    }
}

impl View for SettingsView {
    type End = ();

    fn lines(&self, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
        render::render(&self.state, paint, width, height)
    }

    async fn key(&mut self, key: Key) -> Option<()> {
        let action = self.state.key(&key);
        match self.run(action).await {
            Ok(end) => end,
            Err(message) => {
                self.state.tell(Tone::Bad, message);
                None
            }
        }
    }

    async fn next_event(&mut self) -> Option<Event> {
        self.link.next().await
    }

    async fn on_event(&mut self, event: Option<Event>) {
        match event.map(|event| event.topic) {
            None => {
                self.link.close();
                self.state.daemon = None;
                self.state.tell(Tone::Info, "The daemon stopped.");
            }
            Some(topic) if matches!(topic.as_str(), "session.created" | "session.exited") => {
                self.refresh().await;
            }
            Some(_) => {}
        }
    }

    async fn tick(&mut self) {
        self.state.frame = self.state.frame.wrapping_add(1);
    }

    fn animating(&self) -> bool {
        matches!(&self.state.note, Some(note) if note.tone == Tone::Busy)
    }
}
