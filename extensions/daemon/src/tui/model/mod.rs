//! The session browser's state and keys, shared by the terminal browser and the panel in pi. It
//! does no IO: keys become [`Action`]s that the front-end carries out.

use pi_ext_sdk::Key;
use serde_json::Value;

use crate::config::Config;
use crate::proto::{Attention, DaemonInfo, SessionInfo, TranscriptItem};
use crate::view;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sessions,
    Settings,
    Daemon,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Running,
    Attention,
    Ended,
}

impl Filter {
    pub const ALL: [Filter; 4] = [
        Filter::All,
        Filter::Running,
        Filter::Attention,
        Filter::Ended,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Running => "running",
            Filter::Attention => "needs you",
            Filter::Ended => "ended",
        }
    }

    fn keeps(self, info: &SessionInfo) -> bool {
        match self {
            Filter::All => true,
            Filter::Running => info.state.is_live(),
            Filter::Attention => info.attention.is_some(),
            Filter::Ended => !info.state.is_live(),
        }
    }

    fn next(self, back: bool) -> Filter {
        let i = Filter::ALL.iter().position(|f| *f == self).unwrap_or(0);
        let n = Filter::ALL.len();
        Filter::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
}

/// A one-line text field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    /// Cursor position in characters.
    pub cursor: usize,
}

impl Field {
    pub fn with(text: &str) -> Field {
        Field {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    /// Edits the field; false for keys it does not use.
    pub fn key(&mut self, key: &Key) -> bool {
        let len = self.text.chars().count();
        match key {
            Key::Char(c) => self.insert(&c.to_string()),
            Key::Text(text) => self.insert(&text.replace(['\r', '\n'], " ")),
            Key::Backspace if self.cursor > 0 => {
                self.remove(self.cursor - 1);
                self.cursor -= 1;
            }
            Key::Delete if self.cursor < len => self.remove(self.cursor),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(len),
            Key::Home | Key::Ctrl('a') => self.cursor = 0,
            Key::End | Key::Ctrl('e') => self.cursor = len,
            Key::Ctrl('u') => {
                self.text = self.text.chars().skip(self.cursor).collect();
                self.cursor = 0;
            }
            Key::Ctrl('w') => {
                let chars: Vec<char> = self.text.chars().collect();
                let mut start = self.cursor;
                while start > 0 && chars[start - 1] == ' ' {
                    start -= 1;
                }
                while start > 0 && chars[start - 1] != ' ' {
                    start -= 1;
                }
                self.text = chars[..start].iter().chain(&chars[self.cursor..]).collect();
                self.cursor = start;
            }
            Key::Backspace | Key::Delete => {}
            _ => return false,
        }
        true
    }

    fn insert(&mut self, text: &str) {
        let at = self.byte(self.cursor);
        self.text.insert_str(at, text);
        self.cursor += text.chars().count();
    }

    fn remove(&mut self, index: usize) {
        let at = self.byte(index);
        self.text.remove(at);
    }

    fn byte(&self, index: usize) -> usize {
        self.text
            .char_indices()
            .nth(index)
            .map_or(self.text.len(), |(i, _)| i)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    Send { id: String, name: String },
    Rename { id: String },
    Setting { index: usize },
}

/// The new-session form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewForm {
    pub focus: usize,
    pub cwd: Field,
    pub name: Field,
    pub prompt: Field,
    pub args: Field,
    pub worktree: bool,
    pub branch: Field,
}

impl NewForm {
    /// Directory, name, first prompt, pi arguments, worktree, branch, start.
    pub const FIELDS: usize = 7;

    fn field(&mut self) -> Option<&mut Field> {
        match self.focus {
            0 => Some(&mut self.cwd),
            1 => Some(&mut self.name),
            2 => Some(&mut self.prompt),
            3 => Some(&mut self.args),
            5 => Some(&mut self.branch),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Filter,
    Prompt { prompt: Prompt, field: Field },
    New(Box<NewForm>),
    Confirm { text: String, action: Action },
}

/// What the front-end does after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Attach {
        id: String,
        read_only: bool,
    },
    Send {
        id: String,
        text: String,
    },
    Abort(String),
    Stop(String),
    Kill(String),
    Revive(String),
    Remove(String),
    Rename {
        id: String,
        name: String,
    },
    MarkSeen(String),
    Create(Box<NewForm>),
    /// Writes `key` (dotted) in the settings; `Value::Null` removes it.
    SetSetting {
        key: String,
        value: Value,
    },
    Shutdown,
    Install,
    Uninstall,
    Link,
    /// Selection moved: fetch the transcript of this session.
    Preview(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Bad,
    Busy,
}

/// What the front-end can do: a terminal attaches; pi in a daemon session can switch its
/// terminal to another session.
#[derive(Debug, Clone, Default)]
pub struct Caps {
    pub attach: bool,
    pub switch_from: Option<String>,
    /// `⧉ pi-daemon a NAME` hints use this command.
    pub prog: String,
}

pub struct Browser {
    pub sessions: Vec<SessionInfo>,
    pub daemon: Option<DaemonInfo>,
    pub page: Page,
    pub filter: Filter,
    pub query: Field,
    pub mode: Mode,
    pub selected: Option<String>,
    pub transcript: Option<(String, Vec<TranscriptItem>)>,
    pub note: Option<(Tone, String)>,
    pub frame: usize,
    pub config: Config,
    pub setting: usize,
    pub caps: Caps,
    pub cwd: String,
    pub service_installed: bool,
}

impl Browser {
    pub fn new(caps: Caps, cwd: String, config: Config) -> Browser {
        Browser {
            sessions: Vec::new(),
            daemon: None,
            page: Page::Sessions,
            filter: Filter::All,
            query: Field::default(),
            mode: Mode::Normal,
            selected: None,
            transcript: None,
            note: None,
            frame: 0,
            config,
            setting: 0,
            caps,
            cwd,
            service_installed: false,
        }
    }

    /// The sessions of the current filter and query, in display order.
    pub fn visible(&self) -> Vec<&SessionInfo> {
        let query = self.query.text.to_lowercase();
        self.sessions
            .iter()
            .filter(|s| self.filter.keeps(s))
            .filter(|s| {
                query.is_empty()
                    || s.name.to_lowercase().contains(&query)
                    || s.id.starts_with(&query)
                    || s.cwd.to_lowercase().contains(&query)
                    || s.worktree
                        .as_deref()
                        .is_some_and(|w| w.to_lowercase().contains(&query))
            })
            .collect()
    }

    pub fn current(&self) -> Option<&SessionInfo> {
        let id = self.selected.as_deref()?;
        self.sessions.iter().find(|s| s.id == id)
    }

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected.as_deref()?;
        self.visible().iter().position(|s| s.id == id)
    }

    /// Replaces the sessions and keeps the selection on the same session when it is still shown.
    pub fn set_sessions(&mut self, mut sessions: Vec<SessionInfo>) -> Option<Action> {
        view::sort(&mut sessions);
        self.sessions = sessions;
        self.fix_selection()
    }

    /// Updates one session from an event.
    pub fn upsert(&mut self, info: SessionInfo) -> Option<Action> {
        match self.sessions.iter_mut().find(|s| s.id == info.id) {
            Some(slot) => *slot = info,
            None => self.sessions.push(info),
        }
        let sessions = std::mem::take(&mut self.sessions);
        self.set_sessions(sessions)
    }

    pub fn remove(&mut self, id: &str) -> Option<Action> {
        self.sessions.retain(|s| s.id != id);
        self.fix_selection()
    }

    /// Selects the first visible session when the selected one is gone. Returns a preview action
    /// when the selection changed.
    fn fix_selection(&mut self) -> Option<Action> {
        if self.selected_index().is_some() {
            return None;
        }
        let first = self.visible().first().map(|s| s.id.clone());
        self.select(first)
    }

    fn select(&mut self, id: Option<String>) -> Option<Action> {
        if self.selected == id {
            return None;
        }
        self.selected = id.clone();
        id.map(Action::Preview)
    }

    fn move_by(&mut self, delta: isize) -> Action {
        let ids: Vec<String> = self.visible().iter().map(|s| s.id.clone()).collect();
        if ids.is_empty() {
            return Action::None;
        }
        let at = self.selected_index().unwrap_or(0) as isize;
        let next = (at + delta).clamp(0, ids.len() as isize - 1) as usize;
        self.select(Some(ids[next].clone())).unwrap_or(Action::None)
    }

    pub fn tell(&mut self, tone: Tone, text: impl Into<String>) {
        self.note = Some((tone, text.into()));
    }

    /// Counts for the header: running, wanting attention.
    pub fn counts(&self) -> (usize, usize) {
        let live = self.sessions.iter().filter(|s| s.state.is_live()).count();
        let waiting = self
            .sessions
            .iter()
            .filter(|s| matches!(s.attention, Some(Attention::Input | Attention::Error)))
            .count();
        (live, waiting)
    }

    /// Whether anything animates, so the front-end ticks faster.
    pub fn animating(&self) -> bool {
        self.sessions
            .iter()
            .any(|s| s.state == crate::proto::State::Working)
            || matches!(self.note, Some((Tone::Busy, _)))
    }
}

mod keys;
mod pages;

#[cfg(test)]
mod tests;
