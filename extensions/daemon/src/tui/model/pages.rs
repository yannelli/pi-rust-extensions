//! Keys on the settings and daemon pages.

use pi_ext_sdk::Key;
use serde_json::Value;

use super::{Action, Browser, Field, Mode, Page, Prompt, Tone};
use crate::tui::settings::{self, Kind};

impl Browser {
    pub(super) fn key_settings(&mut self, key: &Key) -> Action {
        let fields = settings::FIELDS;
        match key {
            Key::Escape | Key::Char('q') | Key::Char(',') => self.page = Page::Sessions,
            Key::Up | Key::Char('k') => self.setting = self.setting.saturating_sub(1),
            Key::Down | Key::Char('j') => self.setting = (self.setting + 1).min(fields.len() - 1),
            Key::Enter | Key::Char(' ') => {
                let field = &fields[self.setting];
                match field.kind {
                    Kind::Bool => {
                        let on = settings::value(&self.config, field.key)
                            .as_bool()
                            .unwrap_or(false);
                        return Action::SetSetting {
                            key: field.key.into(),
                            value: Value::Bool(!on),
                        };
                    }
                    Kind::Choice(options) => {
                        let now = settings::value(&self.config, field.key);
                        let at = options
                            .iter()
                            .position(|o| Some(*o) == now.as_str())
                            .unwrap_or(0);
                        let next = options[(at + 1) % options.len()];
                        return Action::SetSetting {
                            key: field.key.into(),
                            value: Value::String(next.into()),
                        };
                    }
                    Kind::Text | Kind::Number | Kind::List => {
                        self.mode = Mode::Prompt {
                            prompt: Prompt::Setting {
                                index: self.setting,
                            },
                            field: Field::with(&settings::display(&self.config, field)),
                        };
                    }
                    Kind::ReadOnly => self.tell(
                        Tone::Info,
                        format!("Edit hooks in {}", crate::util::tilde(&self.config_path())),
                    ),
                }
            }
            Key::Backspace | Key::Delete => {
                let field = &fields[self.setting];
                if field.kind != Kind::ReadOnly {
                    return Action::SetSetting {
                        key: field.key.into(),
                        value: Value::Null,
                    };
                }
            }
            _ => {}
        }
        Action::None
    }

    fn config_path(&self) -> String {
        self.daemon
            .as_ref()
            .map(|d| d.config_path.clone())
            .unwrap_or_else(|| "the settings file".into())
    }

    pub(super) fn finish_setting(&mut self, index: usize, text: &str) -> Action {
        let field = &settings::FIELDS[index];
        match settings::parse(field, text) {
            Ok(value) => Action::SetSetting {
                key: field.key.into(),
                value,
            },
            Err(err) => {
                self.tell(Tone::Bad, err);
                Action::None
            }
        }
    }

    pub(super) fn key_daemon(&mut self, key: &Key) -> Action {
        match key {
            Key::Escape | Key::Char('q') | Key::Char('i') => self.page = Page::Sessions,
            Key::Char('S') => {
                let live = self.sessions.iter().filter(|s| s.state.is_live()).count();
                self.mode = Mode::Confirm {
                    text: format!(
                        "Stop the daemon and its {live} running session(s)? They can be revived. (y/n)"
                    ),
                    action: Action::Shutdown,
                };
            }
            Key::Char('I') if self.service_installed => {
                self.mode = Mode::Confirm {
                    text: "Remove the login service? (y/n)".into(),
                    action: Action::Uninstall,
                };
            }
            Key::Char('I') => {
                self.mode = Mode::Confirm {
                    text: "Start the daemon at login? (y/n)".into(),
                    action: Action::Install,
                };
            }
            Key::Char('L') => return Action::Link,
            _ => {}
        }
        Action::None
    }
}
