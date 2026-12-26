//! The daemon page (`/daemon` in pi, `pi daemon` in a terminal): whether the daemon runs and
//! starts at login, and the settings of `daemon.json`. The agents are in the agents view.

pub mod fields;
mod render;
mod run;

use pi_ext_sdk::Key;
use serde_json::Value;

pub use run::SettingsView;

use super::field::Field;
use super::paint::{Note, Tone};
use crate::config::Config;
use crate::proto::DaemonInfo;
use fields::{FIELDS, Kind, Setting};

/// The rows above the settings.
const DAEMON: usize = 0;
const LOGIN: usize = 1;
const FIRST_SETTING: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    /// Writes `key` (dotted) in the settings; `Value::Null` removes it.
    Set {
        key: &'static str,
        value: Value,
    },
    Start,
    Stop,
    Restart,
    Login(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    Normal,
    /// The value of the selected setting is typed.
    Edit(Field),
    Confirm {
        text: String,
        action: Action,
    },
}

pub struct Settings {
    pub daemon: Option<DaemonInfo>,
    pub config: Config,
    pub config_path: String,
    pub log_path: String,
    pub login: bool,
    pub note: Option<Note>,
    pub frame: usize,
    selected: usize,
    mode: Mode,
}

impl Settings {
    fn setting(&self) -> Option<&'static Setting> {
        FIELDS.get(self.selected.checked_sub(FIRST_SETTING)?)
    }

    fn tell(&mut self, tone: Tone, text: impl Into<String>) {
        self.note = Some(Note::new(tone, text));
    }

    pub fn key(&mut self, key: &Key) -> Action {
        self.note = None;
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.key_normal(key),
            Mode::Confirm { text, action } => match key {
                Key::Char('y' | 'Y') | Key::Enter => action,
                Key::Char('n' | 'N' | 'q') | Key::Escape | Key::Ctrl('c') => Action::None,
                _ => {
                    self.mode = Mode::Confirm { text, action };
                    Action::None
                }
            },
            Mode::Edit(mut field) => match (key, self.setting()) {
                (Key::Escape | Key::Ctrl('c'), _) | (_, None) => Action::None,
                (Key::Enter, Some(setting)) => match fields::parse(setting, &field.text) {
                    Ok(value) => Action::Set {
                        key: setting.key,
                        value,
                    },
                    Err(problem) => {
                        self.tell(Tone::Bad, problem);
                        self.mode = Mode::Edit(field);
                        Action::None
                    }
                },
                (key, _) => {
                    field.key(key);
                    self.mode = Mode::Edit(field);
                    Action::None
                }
            },
        }
    }

    fn confirm(&mut self, text: String, action: Action) -> Action {
        self.mode = Mode::Confirm { text, action };
        Action::None
    }

    fn key_normal(&mut self, key: &Key) -> Action {
        let last = FIRST_SETTING + FIELDS.len() - 1;
        match key {
            Key::Escape | Key::Char('q') | Key::Ctrl('c' | 'd') => return Action::Quit,
            Key::Up | Key::Char('k') => self.selected = self.selected.saturating_sub(1),
            Key::Down | Key::Char('j') => self.selected = (self.selected + 1).min(last),
            Key::Home | Key::PageUp => self.selected = 0,
            Key::End | Key::PageDown => self.selected = last,
            Key::Char('r') if self.selected == DAEMON && self.daemon.is_some() => {
                return self.confirm(
                    format!(
                        "Restart the daemon? {} (y/n)",
                        self.agents_note("start again")
                    ),
                    Action::Restart,
                );
            }
            Key::Backspace | Key::Delete => {
                if let Some(setting) = self.setting().filter(|s| s.kind != Kind::ReadOnly) {
                    return Action::Set {
                        key: setting.key,
                        value: Value::Null,
                    };
                }
            }
            Key::Enter | Key::Char(' ') => return self.change(),
            _ => {}
        }
        Action::None
    }

    fn agents_note(&self, then: &str) -> String {
        match self.daemon.as_ref().map_or(0, |d| d.live) {
            0 => "No agent runs.".into(),
            1 => format!("1 running agent stops and can {then}."),
            n => format!("{n} running agents stop and can {then}."),
        }
    }

    fn change(&mut self) -> Action {
        match self.selected {
            DAEMON if self.daemon.is_none() => return Action::Start,
            DAEMON => {
                let text = format!(
                    "Stop the daemon? {} (y/n)",
                    self.agents_note("continue later")
                );
                return self.confirm(text, Action::Stop);
            }
            LOGIN => return Action::Login(!self.login),
            _ => {}
        }
        let Some(setting) = self.setting() else {
            return Action::None;
        };
        let key = setting.key;
        let now = fields::value(&self.config, key);
        match setting.kind {
            Kind::Bool => Action::Set {
                key,
                value: Value::Bool(!now.as_bool().unwrap_or(false)),
            },
            Kind::Choice(options) => {
                let at = options.iter().position(|o| Some(*o) == now.as_str());
                let next = options[(at.unwrap_or(0) + 1) % options.len()];
                Action::Set {
                    key,
                    value: Value::String(next.into()),
                }
            }
            Kind::Text | Kind::Number | Kind::List => {
                self.mode = Mode::Edit(Field::with(&fields::display(&self.config, setting)));
                Action::None
            }
            Kind::ReadOnly => {
                let text = format!("Edit hooks in {}", self.config_path);
                self.tell(Tone::Info, text);
                Action::None
            }
        }
    }
}

#[cfg(test)]
mod tests;
