//! Keys on the sessions page, in the filter, in prompts, and in the new-session form.

use pi_ext_sdk::Key;

use super::{Action, Browser, Field, Mode, NewForm, Page, Prompt, Tone};
use crate::proto::SessionInfo;

impl Browser {
    /// Handles one key.
    pub fn key(&mut self, key: &Key) -> Action {
        if matches!(key, Key::Ctrl('c')) && matches!(self.mode, Mode::Normal | Mode::Filter) {
            return Action::Quit;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.key_normal(key),
            Mode::Filter => self.key_filter(key),
            Mode::Prompt { prompt, field } => self.key_prompt(key, prompt, field),
            Mode::New(form) => self.key_new(key, form),
            Mode::Confirm { text, action } => match key {
                Key::Char('y' | 'Y') | Key::Enter => action,
                Key::Escape | Key::Char('n' | 'N' | 'q') | Key::Ctrl('c') => Action::None,
                _ => {
                    self.mode = Mode::Confirm { text, action };
                    Action::None
                }
            },
        }
    }

    fn key_normal(&mut self, key: &Key) -> Action {
        self.note = None;
        match self.page {
            Page::Help => {
                self.page = Page::Sessions;
                return Action::None;
            }
            Page::Settings => return self.key_settings(key),
            Page::Daemon => return self.key_daemon(key),
            Page::Sessions => {}
        }
        let current = self.current().cloned();
        match key {
            Key::Char('q') => Action::Quit,
            Key::Escape if !self.query.text.is_empty() => {
                self.query = Field::default();
                self.fix_selection().unwrap_or(Action::None)
            }
            Key::Escape => Action::Quit,
            Key::Up | Key::Char('k') => self.move_by(-1),
            Key::Down | Key::Char('j') => self.move_by(1),
            Key::PageUp => self.move_by(-10),
            Key::PageDown => self.move_by(10),
            Key::Home | Key::Char('g') => self.move_by(-10_000),
            Key::End | Key::Char('G') => self.move_by(10_000),
            Key::Tab | Key::BackTab => {
                self.filter = self.filter.next(matches!(key, Key::BackTab));
                self.fix_selection().unwrap_or(Action::None)
            }
            Key::Char('/') => {
                self.mode = Mode::Filter;
                Action::None
            }
            Key::Char('n') => {
                self.mode = Mode::New(Box::new(NewForm {
                    focus: 2,
                    cwd: Field::with(&crate::util::tilde(&self.cwd)),
                    name: Field::default(),
                    prompt: Field::default(),
                    args: Field::default(),
                    worktree: false,
                    branch: Field::default(),
                }));
                Action::None
            }
            Key::Char(',') => {
                self.page = Page::Settings;
                Action::None
            }
            Key::Char('i') => {
                self.page = Page::Daemon;
                Action::None
            }
            Key::Char('?') => {
                self.page = Page::Help;
                Action::None
            }
            _ => match (key, current) {
                (_, None) => Action::None,
                (Key::Enter, Some(info)) => self.open(&info, false),
                (Key::Char('v'), Some(info)) => self.open(&info, true),
                (Key::Char('s' | 'p'), Some(info)) if info.state.is_live() => {
                    self.mode = Mode::Prompt {
                        prompt: Prompt::Send {
                            id: info.id.clone(),
                            name: info.label().to_owned(),
                        },
                        field: Field::default(),
                    };
                    Action::None
                }
                (Key::Char('s' | 'p'), Some(info)) => {
                    self.tell(
                        Tone::Info,
                        format!("{} is not running; r revives it", info.label()),
                    );
                    Action::None
                }
                (Key::Char('a'), Some(info)) if info.state.is_live() => Action::Abort(info.id),
                (Key::Char('x'), Some(info)) if info.state.is_live() => Action::Stop(info.id),
                (Key::Char('X'), Some(info)) if info.state.is_live() => {
                    self.mode = Mode::Confirm {
                        text: format!(
                            "Kill {} now? Unsaved tool output is lost. (y/n)",
                            info.label()
                        ),
                        action: Action::Kill(info.id),
                    };
                    Action::None
                }
                (Key::Char('r'), Some(info)) if !info.state.is_live() => Action::Revive(info.id),
                (Key::Char('R'), Some(info)) => {
                    self.mode = Mode::Prompt {
                        prompt: Prompt::Rename {
                            id: info.id.clone(),
                        },
                        field: Field::with(&info.name),
                    };
                    Action::None
                }
                (Key::Char('d') | Key::Delete, Some(info)) if !info.state.is_live() => {
                    self.mode = Mode::Confirm {
                        text: format!(
                            "Remove {} from the list? Its pi session file stays. (y/n)",
                            info.label()
                        ),
                        action: Action::Remove(info.id),
                    };
                    Action::None
                }
                (Key::Char('d') | Key::Delete, Some(info)) => {
                    self.tell(
                        Tone::Info,
                        format!("{} runs; x stops it first", info.label()),
                    );
                    Action::None
                }
                (Key::Char('m'), Some(info)) if info.attention.is_some() => {
                    Action::MarkSeen(info.id)
                }
                _ => Action::None,
            },
        }
    }

    /// Enter on a session: attach, or switch the attached terminal in a daemon session.
    fn open(&mut self, info: &SessionInfo, read_only: bool) -> Action {
        if self.caps.attach {
            return Action::Attach {
                id: info.id.clone(),
                read_only,
            };
        }
        if let Some(own) = &self.caps.switch_from {
            if own == &info.id {
                self.tell(Tone::Info, "This is the session you are in.");
                return Action::None;
            }
            return Action::Attach {
                id: info.id.clone(),
                read_only,
            };
        }
        self.tell(
            Tone::Info,
            format!(
                "Attach from a terminal: {} a {}",
                self.caps.prog,
                info.label()
            ),
        );
        Action::None
    }

    fn key_filter(&mut self, key: &Key) -> Action {
        match key {
            Key::Enter => {}
            Key::Escape => self.query = Field::default(),
            Key::Up | Key::Down => {
                let action = self.move_by(if matches!(key, Key::Up) { -1 } else { 1 });
                self.mode = Mode::Filter;
                return action;
            }
            other => {
                self.query.key(other);
                self.mode = Mode::Filter;
            }
        }
        self.fix_selection().unwrap_or(Action::None)
    }

    fn key_prompt(&mut self, key: &Key, prompt: Prompt, mut field: Field) -> Action {
        match key {
            Key::Escape => Action::None,
            Key::Enter => {
                let text = field.text.trim().to_owned();
                match prompt {
                    Prompt::Send { id, .. } if !text.is_empty() => Action::Send { id, text },
                    Prompt::Rename { id } if !text.is_empty() => Action::Rename { id, name: text },
                    Prompt::Setting { index } => self.finish_setting(index, &field.text),
                    _ => Action::None,
                }
            }
            other => {
                field.key(other);
                self.mode = Mode::Prompt { prompt, field };
                Action::None
            }
        }
    }

    fn key_new(&mut self, key: &Key, mut form: Box<NewForm>) -> Action {
        match key {
            Key::Escape => return Action::None,
            Key::Up | Key::BackTab => {
                form.focus = (form.focus + NewForm::FIELDS - 1) % NewForm::FIELDS
            }
            Key::Down | Key::Tab => form.focus = (form.focus + 1) % NewForm::FIELDS,
            Key::Enter if form.focus == NewForm::FIELDS - 1 => return Action::Create(form),
            Key::Enter if form.focus == 4 => form.worktree = !form.worktree,
            Key::Char(' ') if form.focus == 4 => form.worktree = !form.worktree,
            Key::Enter => form.focus = (form.focus + 1) % NewForm::FIELDS,
            Key::Ctrl('s') => return Action::Create(form),
            other => {
                if let Some(field) = form.field() {
                    field.key(other);
                }
            }
        }
        if form.focus == 5 && !form.worktree {
            form.focus = if matches!(key, Key::Up | Key::BackTab) {
                4
            } else {
                6
            };
        }
        self.mode = Mode::New(form);
        Action::None
    }
}
