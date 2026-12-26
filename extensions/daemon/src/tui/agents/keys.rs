//! Keys of the agents view.

use std::time::{Duration, Instant};

use pi_ext_sdk::Key;

use super::input::{self, Line};
use super::{Action, Agents, Armed, Field, GroupBy, MORE, Mode, Tone};
use crate::tui::{NEWLINE, OPEN};

/// How long a key waits for its second press.
const ARMED_FOR: Duration = Duration::from_secs(2);

impl Agents {
    pub fn key(&mut self, key: &Key) -> Action {
        self.note = None;
        let armed = self
            .armed
            .take()
            .filter(|(_, at)| at.elapsed() < ARMED_FOR)
            .map(|(armed, _)| armed);
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Help => Action::None,
            Mode::Find => self.key_find(key),
            Mode::Rename { id } => self.key_rename(key, id),
            Mode::Normal => self.key_normal(key, armed),
        }
    }

    fn arm(&mut self, armed: Armed, text: impl Into<String>) -> Action {
        self.armed = Some((armed, Instant::now()));
        self.tell(Tone::Info, text);
        Action::None
    }

    fn key_normal(&mut self, key: &Key, armed: Option<Armed>) -> Action {
        let empty = self.input.is_empty();
        match key {
            Key::Ctrl('c') if !empty => self.input = Field::default(),
            Key::Ctrl('c') if armed == Some(Armed::Quit) => return Action::Quit { back: false },
            Key::Ctrl('c') => {
                return self.arm(Armed::Quit, "ctrl+c again leaves; agents keep running");
            }
            Key::Ctrl('d') if empty => return Action::Quit { back: false },
            Key::Escape if !empty => self.input = Field::default(),
            Key::Escape if self.peek => self.peek = false,
            Key::Escape if !self.query.is_empty() => {
                self.query = Field::default();
                self.keep_selection(&[]);
            }
            Key::Escape => return Action::Quit { back: true },
            Key::Up => return self.move_by(-1),
            Key::Down => return self.move_by(1),
            Key::PageUp => return self.move_by(-10),
            Key::PageDown => return self.move_by(10),
            Key::Home if empty => return self.move_by(-10_000),
            Key::End if empty => return self.move_by(10_000),
            Key::Unknown(name) if name == NEWLINE => self.input.insert("\n"),
            Key::Enter if self.input.text.ends_with('\\') => {
                self.input.key(&Key::End);
                self.input.key(&Key::Backspace);
                self.input.insert("\n");
            }
            Key::Enter if empty => return self.open(),
            Key::Enter if self.peek => return self.reply(),
            Key::Enter => return self.submit(false),
            Key::Ctrl('o') if empty => return self.open(),
            Key::Ctrl('o') => return self.submit(true),
            Key::Unknown(name) if name == OPEN && !empty => return self.submit(true),
            Key::Right if empty => return self.open(),
            Key::Char(' ') if empty => return self.toggle_peek(),
            Key::Char('?') if empty => self.mode = Mode::Help,
            Key::Tab => {
                if let [command, ..] = input::matching(&self.input.text).as_slice() {
                    self.input = Field::with(&format!("{} ", command.name));
                }
            }
            Key::Ctrl('f') => self.mode = Mode::Find,
            Key::Ctrl('s') => {
                self.group_by = match self.group_by {
                    GroupBy::State => GroupBy::Directory,
                    GroupBy::Directory => GroupBy::State,
                };
            }
            Key::Ctrl('t') => {
                if let Some(info) = self.current() {
                    return Action::Pin {
                        id: info.id.clone(),
                        pinned: !info.pinned,
                    };
                }
            }
            Key::Ctrl('r') => {
                if let Some(info) = self.current() {
                    let (id, name) = (info.id.clone(), info.name.clone());
                    self.input = Field::with(&name);
                    self.mode = Mode::Rename { id };
                }
            }
            Key::Ctrl('x') => return self.stop(armed),
            other => {
                self.input.key(other);
            }
        }
        Action::None
    }

    fn open(&mut self) -> Action {
        if self.selected.as_deref() == Some(MORE) {
            let ids = self.ids();
            let at = ids.iter().position(|id| id == MORE).unwrap_or(0);
            self.expanded = true;
            self.selected = self.ids().get(at).cloned();
            return Action::None;
        }
        match self.current() {
            Some(info) => Action::Open(info.id.clone()),
            None => Action::None,
        }
    }

    fn toggle_peek(&mut self) -> Action {
        self.peek = !self.peek && self.current().is_some();
        match self.current() {
            Some(info) if self.peek => Action::Peek(info.id.clone()),
            _ => Action::None,
        }
    }

    /// First press: stops a running agent. Second press: removes the agent from the list.
    fn stop(&mut self, armed: Option<Armed>) -> Action {
        let Some(info) = self.current() else {
            return Action::None;
        };
        let (id, label, live) = (
            info.id.clone(),
            info.label().to_owned(),
            info.state.is_live(),
        );
        if armed == Some(Armed::Remove(id.clone())) {
            return Action::Remove(id);
        }
        if live {
            self.arm(
                Armed::Remove(id.clone()),
                format!("stopping {label}; ctrl+x again removes it from the list"),
            );
            return Action::Stop(id);
        }
        self.arm(
            Armed::Remove(id),
            format!("ctrl+x again removes {label} from the list; its pi session stays"),
        )
    }

    fn reply(&mut self) -> Action {
        let Some(id) = self.current().map(|info| info.id.clone()) else {
            return Action::None;
        };
        let text = self.input.take().trim().to_owned();
        match text.as_str() {
            "" => Action::None,
            "/stop" => Action::Stop(id),
            "/abort" => Action::Abort(id),
            _ => Action::Reply { id, text },
        }
    }

    fn submit(&mut self, open: bool) -> Action {
        let text = self.input.take();
        match input::read(&text, &mut self.target) {
            Line::Cwd(dir) => Action::SetCwd(dir),
            Line::Set(done) => {
                self.tell(Tone::Good, done);
                Action::None
            }
            Line::Bad(problem) => {
                self.input = Field::with(&text);
                self.tell(Tone::Bad, problem);
                Action::None
            }
            Line::Prompt { text, .. } if text.is_empty() => Action::None,
            Line::Prompt { dir, text } => Action::Start { dir, text, open },
        }
    }

    fn key_find(&mut self, key: &Key) -> Action {
        match key {
            Key::Escape | Key::Ctrl('c') => self.query = Field::default(),
            Key::Enter => return self.open(),
            Key::Up | Key::Down => {
                self.mode = Mode::Find;
                return self.move_by(if matches!(key, Key::Up) { -1 } else { 1 });
            }
            other => {
                self.query.key(other);
                self.mode = Mode::Find;
            }
        }
        self.keep_selection(&[]);
        Action::None
    }

    fn key_rename(&mut self, key: &Key, id: String) -> Action {
        match key {
            Key::Escape | Key::Ctrl('c') => self.input = Field::default(),
            Key::Enter => {
                let name = self.input.take().trim().to_owned();
                if !name.is_empty() {
                    return Action::Rename { id, name };
                }
            }
            other => {
                self.input.key(other);
                self.mode = Mode::Rename { id };
            }
        }
        Action::None
    }
}
