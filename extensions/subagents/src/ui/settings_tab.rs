//! The Settings tab of `/agents`: every config key by group, with its value, where it comes
//! from, and its help. Toggles and choices change in place; numbers and lists are typed in the
//! row. Each change is written at once to the scope shown in the header.

use pi_ext_sdk::{Key, style};

use crate::ui::line::LineEdit;
use crate::ui::paint::{Paint, window_lines};
use crate::ui::settings::{self, Files, Kind, SETTINGS, Scope, Setting};

#[derive(Debug, Clone)]
pub struct SettingsView {
    pub files: Files,
    pub row: usize,
    pub scope: Scope,
    pub editing: Option<LineEdit>,
    pub filter: String,
    pub searching: Option<LineEdit>,
    pub message: Option<(bool, String)>,
}

/// What a key asks of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
    /// Another tab: 1 for the next, -1 for the previous.
    Tab(i32),
    /// A setting changed; the session applies it.
    Changed(&'static str),
}

impl SettingsView {
    pub fn new(files: Files) -> SettingsView {
        SettingsView {
            files,
            row: 0,
            scope: Scope::Global,
            editing: None,
            filter: String::new(),
            searching: None,
            message: None,
        }
    }

    /// The settings that match the filter, in group order.
    pub fn visible(&self) -> Vec<&'static Setting> {
        let needle = self.filter.trim().to_ascii_lowercase();
        SETTINGS
            .iter()
            .filter(|s| {
                needle.is_empty()
                    || [s.key, s.label, s.help, s.group.label()]
                        .iter()
                        .any(|t| t.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    }

    pub fn selected(&self) -> Option<&'static Setting> {
        self.visible().get(self.row).copied()
    }

    fn write(&mut self, setting: &'static Setting, value: Option<serde_json::Value>) -> Outcome {
        match self.files.write(self.scope, setting, value) {
            Ok(path) => {
                let shown = self.files.shown(setting);
                self.message = Some((
                    true,
                    format!("{}: {shown} · saved to {}", setting.label, path.display()),
                ));
                Outcome::Changed(setting.key)
            }
            Err(err) => {
                self.message = Some((false, err));
                Outcome::None
            }
        }
    }

    pub fn key(&mut self, key: &Key) -> Outcome {
        self.message = None;
        if let Some(mut edit) = self.editing.take() {
            return self.edit_key(&mut edit, key);
        }
        if let Some(mut search) = self.searching.take() {
            match key {
                Key::Enter => self.filter = search.text,
                Key::Escape => {}
                other => {
                    search.key(other);
                    self.filter.clone_from(&search.text);
                    self.row = 0;
                    self.searching = Some(search);
                }
            }
            return Outcome::None;
        }
        let last = self.visible().len().saturating_sub(1);
        match key {
            Key::Up | Key::Char('k') => self.row = self.row.saturating_sub(1),
            Key::Down | Key::Char('j') => self.row = (self.row + 1).min(last),
            Key::Home => self.row = 0,
            Key::End => self.row = last,
            Key::PageUp => self.row = self.row.saturating_sub(8),
            Key::PageDown => self.row = (self.row + 8).min(last),
            Key::Tab => return Outcome::Tab(1),
            Key::BackTab => return Outcome::Tab(-1),
            Key::Char('/') => self.searching = Some(LineEdit::new(&self.filter)),
            Key::Escape if !self.filter.is_empty() => {
                self.filter.clear();
                self.row = 0;
            }
            Key::Char('g') => {
                if self.files.project.is_some() {
                    self.scope = match self.scope {
                        Scope::Global => Scope::Project,
                        Scope::Project => Scope::Global,
                    };
                    self.message = Some((
                        true,
                        format!("Changes now go to the {} file.", self.scope.label()),
                    ));
                } else {
                    self.message = Some((
                        false,
                        "The project is not trusted, so only global settings apply.".into(),
                    ));
                }
            }
            k if k.is_cancel() => return Outcome::Close,
            _ => {
                let Some(setting) = self.selected() else {
                    return Outcome::None;
                };
                return self.change_key(setting, key);
            }
        }
        Outcome::None
    }

    fn change_key(&mut self, setting: &'static Setting, key: &Key) -> Outcome {
        let typed = matches!(setting.kind, Kind::Number { .. } | Kind::List);
        match key {
            Key::Enter | Key::Char(' ') if typed => self.start_edit(setting),
            Key::Char('e') => self.start_edit(setting),
            Key::Enter | Key::Char(' ') | Key::Right | Key::Char('l') => {
                if let Some(value) = settings::step(setting, &self.files, 1) {
                    return self.write(setting, value);
                }
            }
            Key::Left | Key::Char('h') => {
                if let Some(value) = settings::step(setting, &self.files, -1) {
                    return self.write(setting, value);
                }
            }
            Key::Char('x') | Key::Delete | Key::Backspace => {
                if self.files.effective(setting).1 == Some(self.scope) {
                    return self.write(setting, None);
                }
                self.message = Some((
                    true,
                    format!(
                        "{} has no {} value to reset.",
                        setting.label,
                        self.scope.label()
                    ),
                ));
            }
            _ => {}
        }
        Outcome::None
    }

    fn start_edit(&mut self, setting: &Setting) {
        let current = match self.files.effective(setting).0 {
            Some(_) => self.files.shown(setting),
            None => String::new(),
        };
        let current = if current == "none" {
            String::new()
        } else {
            current
        };
        self.editing = Some(LineEdit::new(&current));
    }

    fn edit_key(&mut self, edit: &mut LineEdit, key: &Key) -> Outcome {
        let Some(setting) = self.selected() else {
            return Outcome::None;
        };
        match key {
            Key::Escape => Outcome::None,
            Key::Enter => match settings::parse(setting, &edit.text) {
                Ok(value) => self.write(setting, value),
                Err(err) => {
                    self.message = Some((false, err));
                    self.editing = Some(edit.clone());
                    Outcome::None
                }
            },
            other => {
                edit.key(other);
                self.editing = Some(edit.clone());
                Outcome::None
            }
        }
    }

    pub fn render(&self, paint: &Paint, width: usize, rows: usize) -> Vec<String> {
        let visible = self.visible();
        let mut lines = Vec::new();
        let scope = if self.files.project.is_some() {
            format!(
                "Changes go to: {} file (g switches)",
                style::bold(self.scope.label())
            )
        } else {
            format!(
                "Changes go to: {} (the project is not trusted)",
                style::bold("global file")
            )
        };
        lines.push(paint.muted(&scope));
        if let Some(search) = &self.searching {
            lines.push(format!(
                "{} {}",
                paint.accent("/"),
                search.render(width.saturating_sub(2))
            ));
        } else if !self.filter.is_empty() {
            lines.push(paint.muted(&format!("/{} · esc clears", self.filter)));
        }
        if visible.is_empty() {
            lines.push(paint.muted("  No setting matches."));
            return lines;
        }
        let detail = self.detail_lines(paint, width);
        // The list gets what the scope line, the search line, the rule, and the detail leave.
        let list_rows = rows.saturating_sub(lines.len() + 1 + detail.len()).max(3);
        // Labels have at most 21 columns; narrow screens give them half the row.
        let label_width = 22.min(width / 2);
        let mut list: Vec<String> = Vec::new();
        let mut heading_of: Vec<Option<usize>> = Vec::new();
        let mut heading = None;
        let mut focus = 0;
        let mut group = None;
        for (i, setting) in visible.iter().enumerate() {
            if group != Some(setting.group) {
                group = Some(setting.group);
                heading = Some(list.len());
                heading_of.push(heading);
                list.push(style::bold(&paint.accent(setting.group.label())));
            }
            let selected = i == self.row;
            if selected {
                focus = list.len();
            }
            let value = match (&self.editing, selected) {
                (Some(edit), true) => edit.render(width.saturating_sub(label_width + 6)),
                _ => self.value_text(setting, paint),
            };
            let text = format!("{}  {value}", style::fit(setting.label, label_width));
            heading_of.push(heading);
            list.push(style::truncate(&paint.row(&text, selected, width), width));
        }
        let counter = (self.row.min(visible.len() - 1) + 1, visible.len());
        lines.extend(window_lines(
            paint,
            &list,
            focus,
            list_rows,
            counter,
            |at| heading_of.get(at).copied().flatten(),
        ));
        lines.push(paint.rule(width));
        lines.extend(detail);
        lines
            .into_iter()
            .map(|l| style::truncate(&l, width))
            .collect()
    }

    /// The selected setting: its name, values, and default, then its help in at most two lines.
    fn detail_lines(&self, paint: &Paint, width: usize) -> Vec<String> {
        let Some(setting) = self.selected() else {
            return Vec::new();
        };
        let kind = match setting.kind {
            Kind::Bool => "on or off".to_owned(),
            Kind::Choice(options) => options.join(" | "),
            Kind::Number { min, max } => format!("{min} to {max}"),
            Kind::List => "comma-separated".to_owned(),
        };
        let default = if setting.default.is_empty() {
            "none"
        } else {
            setting.default
        };
        let mut lines = vec![format!(
            "{} {}",
            style::bold(setting.label),
            paint.muted(&format!("· {} · default {default}", setting.key))
        )];
        lines.push(paint.muted(&format!(" {kind}")));
        let mut help = crate::ui::paint::wrap(setting.help, width.saturating_sub(3));
        if help.len() > 2 {
            help.truncate(2);
            help[1].push('…');
        }
        lines.extend(help.into_iter().map(|l| format!(" {l}")));
        lines
    }
    fn value_text(&self, setting: &Setting, paint: &Paint) -> String {
        let shown = self.files.shown(setting);
        let (_, scope) = self.files.effective(setting);
        let value = match (setting.kind, shown.as_str()) {
            (Kind::Number { .. }, "0") if setting.key == "defaultMaxTurns" => "No limit".into(),
            (Kind::Bool, "on") => paint.fg("success", "● on"),
            (Kind::Bool, _) => paint.muted("○ off"),
            (Kind::Choice(_), "off") => paint.muted("off"),
            (Kind::Choice(options), _) => {
                let rest: Vec<String> = options
                    .iter()
                    .filter(|o| **o != shown)
                    .map(|o| paint.dim(o))
                    .collect();
                format!("{} {}", paint.accent(&format!("‹{shown}›")), rest.join(" "))
            }
            _ => shown,
        };
        let source = match scope {
            None => paint.dim("default"),
            Some(scope) => paint.muted(scope.label()),
        };
        format!("{value}  {source}")
    }

    /// The status line of the tab.
    pub fn status(&self, paint: &Paint) -> String {
        match &self.message {
            Some((true, text)) => paint.fg("success", &format!(" ✓ {text}")),
            Some((false, text)) => paint.fg("error", &format!(" ✗ {text}")),
            None => paint.dim(" Changes apply at once; tools change without /reload."),
        }
    }

    pub fn hints(&self) -> Vec<(&'static str, &'static str)> {
        if self.editing.is_some() {
            return vec![("enter", "save"), ("esc", "cancel"), ("ctrl+u", "clear")];
        }
        if self.searching.is_some() {
            return vec![("type", "filter"), ("enter", "keep"), ("esc", "cancel")];
        }
        vec![
            ("↑↓", "select"),
            ("enter", "toggle"),
            ("←→", "change"),
            ("e", "type"),
            ("x", "reset"),
            ("g", "scope"),
            ("/", "search"),
            ("tab", "next tab"),
            ("q", "close"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> (SettingsView, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "subagents-tab-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (agent, project) = (root.join("agent"), root.join("work/.pi"));
        std::fs::create_dir_all(&project).unwrap();
        (SettingsView::new(Files::load(&agent, &project, true)), root)
    }

    fn go_to(v: &mut SettingsView, key: &str) {
        v.row = v.visible().iter().position(|s| s.key == key).unwrap();
    }

    #[test]
    fn toggles_and_choices_save_at_once() {
        let (mut v, root) = view();
        go_to(&mut v, "workflows");
        assert_eq!(v.key(&Key::Char(' ')), Outcome::Changed("workflows"));
        assert_eq!(v.files.shown(v.selected().unwrap()), "on");
        assert_eq!(v.key(&Key::Right), Outcome::Changed("workflows"));
        assert_eq!(v.files.shown(v.selected().unwrap()), "off");
        assert_eq!(v.key(&Key::Char('x')), Outcome::Changed("workflows"));
        assert_eq!(
            v.files.effective(v.selected().unwrap()).1,
            None,
            "reset to auto"
        );
        go_to(&mut v, "fleet");
        v.key(&Key::Enter);
        let global: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&v.files.global).unwrap()).unwrap();
        assert_eq!(global["fleet"], false);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn turn_limit_shows_no_limit_at_zero() {
        let (mut v, root) = view();
        go_to(&mut v, "defaultMaxTurns");
        let shown = |v: &SettingsView| {
            style::strip(&v.value_text(v.selected().unwrap(), &Paint::default()))
        };
        assert_eq!(shown(&v), "No limit  default");
        v.key(&Key::Right);
        assert_eq!(shown(&v), "1  global");
        v.key(&Key::Left);
        assert_eq!(shown(&v), "No limit  global");
        v.key(&Key::Enter);
        assert_eq!(v.editing.unwrap().text, "0");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn numbers_are_typed_and_checked_and_scope_switches() {
        let (mut v, root) = view();
        go_to(&mut v, "maxBackground");
        v.key(&Key::Enter);
        assert!(v.editing.is_some());
        v.key(&Key::Ctrl('u'));
        for c in "500".chars() {
            v.key(&Key::Char(c));
        }
        assert_eq!(v.key(&Key::Enter), Outcome::None);
        assert!(
            v.message
                .as_ref()
                .is_some_and(|(ok, m)| !ok && m.contains("1 to 100")),
            "{:?}",
            v.message
        );
        assert!(v.editing.is_some(), "a bad value keeps the row open");
        v.key(&Key::Ctrl('u'));
        for c in "12".chars() {
            v.key(&Key::Char(c));
        }
        assert_eq!(v.key(&Key::Enter), Outcome::Changed("maxBackground"));
        v.key(&Key::Char('g'));
        assert_eq!(v.scope, Scope::Project);
        v.key(&Key::Left);
        assert_eq!(v.files.shown(v.selected().unwrap()), "11");
        assert_eq!(
            v.files.effective(v.selected().unwrap()).1,
            Some(Scope::Project)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn search_filters_and_render_fits() {
        let (mut v, root) = view();
        v.key(&Key::Char('/'));
        for c in "worktree".chars() {
            v.key(&Key::Char(c));
        }
        v.key(&Key::Enter);
        assert_eq!(
            v.visible().iter().map(|s| s.key).collect::<Vec<_>>(),
            ["worktrees"]
        );
        let lines = v.render(&Paint::default(), 60, 20);
        assert!(
            lines.iter().all(|l| style::visible_width(l) <= 60),
            "{lines:?}"
        );
        let plain: Vec<String> = lines.iter().map(|l| style::strip(l)).collect();
        assert!(
            plain
                .iter()
                .any(|l| l.contains("Worktrees") && l.contains("● on") && l.contains("default")),
            "{plain:?}"
        );
        assert!(
            plain
                .iter()
                .any(|l| l.contains("Worktrees · worktrees · default true")),
            "{plain:?}"
        );
        v.key(&Key::Escape);
        assert!(v.filter.is_empty());
        for width in [40, 80, 140] {
            let lines = v.render(&Paint::default(), width, 24);
            assert!(lines.len() <= 24, "{width}: {} lines", lines.len());
            assert!(
                lines.iter().all(|l| style::visible_width(l) <= width),
                "{width}: {lines:?}"
            );
            let plain: Vec<String> = lines.iter().map(|l| style::strip(l)).collect();
            assert!(
                plain.iter().any(|l| l.contains("Features")),
                "{width}: {plain:?}"
            );
        }
        assert_eq!(v.key(&Key::Tab), Outcome::Tab(1));
        assert_eq!(v.key(&Key::Char('q')), Outcome::Close);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
