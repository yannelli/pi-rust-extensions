//! The agents view: the sessions of the daemon, grouped by what they need from the user, above
//! an input that starts new agents and answers the selected one. This module does no IO: keys
//! become [`Action`]s that `run` carries out.

mod input;
mod keys;
mod render;
mod run;

use std::time::Instant;

pub use run::{AgentsView, End};

use super::field::Field;
use super::paint::{Note, Tone};
use crate::proto::{SessionInfo, State, TranscriptItem};
use crate::view::{self, Group};

/// The id of the row that shows the rest of the completed agents.
const MORE: &str = "\0more";
/// Completed agents shown before that row.
const COMPLETED_SHOWN: usize = 8;

/// A key that needs a second press within two seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Armed {
    Remove(String),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Find,
    Rename { id: String },
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    State,
    Directory,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Worktree {
    #[default]
    Off,
    Auto,
    Branch(String),
}

/// Where and how the view starts new agents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub cwd: String,
    /// The git branch of `cwd`.
    pub branch: Option<String>,
    pub model: Option<String>,
    pub worktree: Worktree,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Leave the view; `back` returns to the conversation it was opened from.
    Quit {
        back: bool,
    },
    Open(String),
    /// Show this agent in the peek panel and mark it as seen.
    Peek(String),
    Start {
        dir: Option<String>,
        text: String,
        open: bool,
    },
    SetCwd(String),
    Reply {
        id: String,
        text: String,
    },
    Abort(String),
    Stop(String),
    Remove(String),
    Rename {
        id: String,
        name: String,
    },
    Pin {
        id: String,
        pinned: bool,
    },
}

/// A line of the list.
#[derive(Debug, Clone, Copy)]
pub enum Row<'a> {
    Heading(&'a str),
    Agent(&'a SessionInfo),
    More(usize),
}

pub struct Agents {
    pub sessions: Vec<SessionInfo>,
    pub mode: Mode,
    pub group_by: GroupBy,
    pub input: Field,
    pub query: Field,
    pub selected: Option<String>,
    pub peek: bool,
    pub transcript: Option<(String, Vec<TranscriptItem>)>,
    pub target: Target,
    pub note: Option<Note>,
    pub frame: usize,
    /// The label of the conversation that Esc returns to.
    pub back: Option<String>,
    /// The key that leaves an open agent running, for the help.
    pub leave_key: String,
    /// Shows every completed agent.
    expanded: bool,
    armed: Option<(Armed, Instant)>,
}

impl Agents {
    pub fn new(cwd: String) -> Agents {
        Agents {
            sessions: Vec::new(),
            mode: Mode::Normal,
            group_by: GroupBy::State,
            input: Field::default(),
            query: Field::default(),
            selected: None,
            peek: false,
            transcript: None,
            target: Target {
                cwd,
                ..Target::default()
            },
            note: None,
            frame: 0,
            back: None,
            leave_key: String::new(),
            expanded: false,
            armed: None,
        }
    }

    pub fn rows(&self) -> Vec<Row<'_>> {
        let query = self.query.text.to_lowercase();
        let shown: Vec<&SessionInfo> = self
            .sessions
            .iter()
            .filter(|s| query.is_empty() || matches(s, &query))
            .collect();
        let mut rows = Vec::with_capacity(shown.len() + 4);
        if self.group_by == GroupBy::Directory {
            let mut dirs: Vec<&str> = Vec::new();
            for session in &shown {
                if !dirs.contains(&session.cwd.as_str()) {
                    dirs.push(&session.cwd);
                }
            }
            for dir in dirs {
                rows.push(Row::Heading(dir));
                rows.extend(shown.iter().filter(|s| s.cwd == dir).map(|s| Row::Agent(s)));
            }
            return rows;
        }
        for group in Group::ALL {
            let members: Vec<&SessionInfo> = shown
                .iter()
                .filter(|s| view::group(s) == group)
                .copied()
                .collect();
            if members.is_empty() {
                continue;
            }
            rows.push(Row::Heading(group.label()));
            let folded = group == Group::Completed
                && !self.expanded
                && query.is_empty()
                && members.len() > COMPLETED_SHOWN + 1;
            let limit = if folded {
                COMPLETED_SHOWN
            } else {
                members.len()
            };
            rows.extend(members[..limit].iter().map(|s| Row::Agent(s)));
            if folded {
                rows.push(Row::More(members.len() - limit));
            }
        }
        rows
    }

    /// The ids of the rows that can be selected, in display order.
    fn ids(&self) -> Vec<String> {
        self.rows()
            .iter()
            .filter_map(|row| match row {
                Row::Heading(_) => None,
                Row::Agent(info) => Some(info.id.clone()),
                Row::More(_) => Some(MORE.to_owned()),
            })
            .collect()
    }

    pub fn current(&self) -> Option<&SessionInfo> {
        let id = self.selected.as_deref()?;
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Replaces the sessions. The selection stays on its session.
    pub fn set_sessions(&mut self, mut sessions: Vec<SessionInfo>) {
        view::sort(&mut sessions);
        let before = self.ids();
        self.sessions = sessions;
        self.keep_selection(&before);
    }

    pub fn upsert(&mut self, info: SessionInfo) {
        let mut sessions = std::mem::take(&mut self.sessions);
        match sessions.iter_mut().find(|s| s.id == info.id) {
            Some(slot) => *slot = info,
            None => sessions.push(info),
        }
        self.set_sessions(sessions);
    }

    pub fn remove(&mut self, id: &str) {
        let before = self.ids();
        self.sessions.retain(|s| s.id != id);
        self.keep_selection(&before);
    }

    /// Selects the row that took the place of a selected one that is gone.
    fn keep_selection(&mut self, before: &[String]) {
        let ids = self.ids();
        if self.selected.as_ref().is_some_and(|id| ids.contains(id)) {
            return;
        }
        let place = self
            .selected
            .as_ref()
            .and_then(|id| before.iter().position(|b| b == id))
            .unwrap_or(0);
        self.selected = ids.get(place.min(ids.len().saturating_sub(1))).cloned();
        self.peek &= self.current().is_some();
    }

    /// Shows only the sessions that match `query`.
    pub fn find(&mut self, query: &str) {
        self.query = Field::with(query);
        self.keep_selection(&[]);
    }

    fn move_by(&mut self, delta: isize) -> Action {
        let ids = self.ids();
        if ids.is_empty() {
            return Action::None;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|i| i == id))
            .unwrap_or(0) as isize;
        let next = (at + delta).clamp(0, ids.len() as isize - 1) as usize;
        self.selected = Some(ids[next].clone());
        match self.current() {
            Some(info) if self.peek => Action::Peek(info.id.clone()),
            _ => Action::None,
        }
    }

    pub fn tell(&mut self, tone: Tone, text: impl Into<String>) {
        self.note = Some(Note::new(tone, text));
    }

    /// Whether anything on the screen moves.
    pub fn animating(&self) -> bool {
        self.sessions
            .iter()
            .any(|s| matches!(s.state, State::Working | State::Starting))
            || self.note.as_ref().is_some_and(|n| n.tone == Tone::Busy)
    }
}

fn matches(info: &SessionInfo, query: &str) -> bool {
    info.name.to_lowercase().contains(query)
        || info.id.starts_with(query)
        || info.cwd.to_lowercase().contains(query)
        || info
            .worktree
            .as_deref()
            .is_some_and(|w| w.to_lowercase().contains(query))
        || info
            .status
            .last_prompt
            .as_deref()
            .is_some_and(|p| p.to_lowercase().contains(query))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod render_tests;
