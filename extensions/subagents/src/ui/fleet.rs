//! The fleet: a roster below the editor with the main session and the active runs, and a focused
//! panel (`alt+a`, `/agents fleet`) to pick one with the keys or the mouse and act on it.

use std::time::Duration;

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{Theme, style};

use crate::app::App;
use crate::runs::{Run, first_line, format_duration, format_tokens};
use crate::ui::paint::window;
use crate::ui::status::{self, LINGER, badge, icon, paint};

/// Leave the top quarter for chat when the roster is long.
fn fleet_rows(height: usize) -> usize {
    (height - height / 4).max(4)
}

/// Mouse reports in SGR form, while the panel has focus outside fullscreen mode.
pub const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
pub const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1000l";

pub fn members(runs: &[Run]) -> Vec<&Run> {
    runs.iter()
        .filter(|r| r.status.is_active() || r.finished.is_some_and(|at| at.elapsed() < LINGER))
        .collect()
}

/// The roster line, or `None` with no active run. `selected` 0 is the main session.
pub fn roster_line(
    runs: &[Run],
    selected: Option<usize>,
    theme: &Theme,
    frame: usize,
    width: usize,
    show_model: bool,
) -> Option<String> {
    let members = members(runs);
    if members.is_empty() {
        return None;
    }
    let mark = |i: usize, text: String| {
        if selected == Some(i) {
            style::inverse(&text)
        } else {
            text
        }
    };
    let mut cells = vec![mark(0, format!("{} main", paint(theme, "accent", "◉")))];
    for (i, run) in members.iter().enumerate() {
        let mut cell = format!(
            "{} {}",
            icon(run.status, frame, theme),
            badge(&run.handle, run.color.as_deref(), theme)
        );
        if show_model && let Some(model) = run.progress.model.as_ref().or(run.model.as_ref()) {
            cell.push(' ');
            cell.push_str(&paint(
                theme,
                "muted",
                model.rsplit('/').next().unwrap_or(model),
            ));
        }
        cells.push(mark(i + 1, cell));
    }
    let hint = paint(theme, "muted", "alt+a");
    let line = format!("{}  {hint}", cells.join(&paint(theme, "muted", " │ ")));
    Some(style::truncate(&line, width))
}

/// The panel state: the selected row, 0 for the main session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fleet {
    pub selected: usize,
    /// Selectable rows in the last frame, excluding the title and position counter.
    visible: std::ops::Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    /// Open the observer of the run.
    Observe(String),
    Background(String),
    Stop(String),
    Steer(String),
    Resume(String),
}

/// An SGR mouse report: button, column, row (1-based), and whether it is a press.
pub fn parse_mouse(data: &str) -> Option<(u32, u32, u32, bool)> {
    let body = data.strip_prefix("\x1b[<")?;
    let press = body.ends_with('M');
    let body = body.strip_suffix(['M', 'm'])?;
    let mut parts = body.split(';').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??, press))
}

impl Fleet {
    pub fn key(&mut self, key: &Key, data: &str, runs: &[Run], top_row: Option<u32>) -> Action {
        let members = members(runs);
        let count = members.len() + 1;
        let id = |i: usize| members.get(i.wrapping_sub(1)).map(|r| r.id.clone());
        if let Some((button, _col, row, press)) = parse_mouse(data) {
            return match button {
                64 => {
                    self.selected = self.selected.saturating_sub(1);
                    Action::None
                }
                65 => {
                    self.selected = (self.selected + 1).min(count - 1);
                    Action::None
                }
                0 if press => {
                    let Some(index) = top_row
                        .and_then(|top| row.checked_sub(top))
                        .map(|i| i as usize)
                    else {
                        return Action::None;
                    };
                    match index
                        .checked_sub(1)
                        .and_then(|i| self.visible.clone().nth(i))
                    {
                        Some(i) if i < count && i == self.selected => match id(i) {
                            Some(id) => Action::Observe(id),
                            None => Action::Close,
                        },
                        Some(i) if i < count => {
                            self.selected = i;
                            Action::None
                        }
                        _ => Action::None,
                    }
                }
                _ => Action::None,
            };
        }
        if key.is_cancel() || key.is("q") {
            return Action::Close;
        }
        if key.is("up") || key.is("left") || key.is("k") || key.is("shift+tab") {
            self.selected = self.selected.saturating_sub(1);
        } else if key.is("down") || key.is("right") || key.is("j") || key.is("tab") {
            self.selected = (self.selected + 1).min(count - 1);
        } else if key.is("home") {
            self.selected = 0;
        } else if key.is("end") {
            self.selected = count - 1;
        } else if key.is("enter") || key.is("space") {
            return match id(self.selected) {
                Some(id) => Action::Observe(id),
                None => Action::Close,
            };
        } else if let Some(id) = id(self.selected) {
            let run = members[self.selected - 1];
            if key.is("b") && run.status.is_active() && !run.background {
                return Action::Background(id);
            } else if key.is("x") && run.status.is_active() {
                return Action::Stop(id);
            } else if key.is("s") && run.status.is_active() {
                return Action::Steer(id);
            } else if key.is("r") && !run.status.is_active() {
                return Action::Resume(id);
            }
        }
        Action::None
    }

    /// The title, then the main session and the runs, at most `rows` lines in all.
    pub fn render(
        &mut self,
        runs: &[Run],
        theme: &Theme,
        frame: usize,
        width: usize,
        rows: usize,
    ) -> Vec<String> {
        let members = members(runs);
        self.selected = self.selected.min(members.len());
        let title = paint(
            theme,
            "muted",
            "Fleet · ↑↓ select · enter observe · s steer · b background · x stop · r resume · esc",
        );
        let mut lines = vec![style::truncate(&title, width)];
        let pointer = |i: usize| if i == self.selected { "❯" } else { " " };
        lines.push(style::truncate(
            &format!(
                "{} {} main session",
                pointer(0),
                paint(theme, "accent", "◉")
            ),
            width,
        ));
        for (i, run) in members.iter().enumerate() {
            let mut parts = vec![format!(
                "{} {} {} {}",
                pointer(i + 1),
                icon(run.status, frame, theme),
                badge(&run.agent, run.color.as_deref(), theme),
                paint(theme, "muted", &format!("@{}", run.handle))
            )];
            parts.push(first_line(&run.task, 40));
            parts.push(status::activity(run));
            if let Some(todo) = run.todo() {
                parts.push(format!("☑ {}/{}", todo.done, todo.total));
            }
            let tokens = run.total_usage().tokens();
            if tokens > 0 {
                parts.push(format!("{} tok", format_tokens(tokens)));
            }
            if !run.progress.children.is_empty() {
                parts.push(format!("{} children", run.progress.children.len()));
            }
            parts.push(if run.background {
                "bg".into()
            } else {
                "fg".into()
            });
            parts.push(format_duration(run.elapsed()));
            let line = parts.join(" · ");
            lines.push(style::truncate(
                &if i + 1 == self.selected {
                    style::bold(&line)
                } else {
                    line
                },
                width,
            ));
        }
        let total = lines.len() - 1;
        let room = rows.saturating_sub(1).max(2);
        if total <= room {
            self.visible = 0..total;
            return lines;
        }
        // The rows around the selection, and a position line.
        self.visible = window(self.selected, total, room - 1);
        let mut out = vec![lines[0].clone()];
        out.extend(
            lines[1 + self.visible.start..1 + self.visible.end]
                .iter()
                .cloned(),
        );
        out.push(paint(
            theme,
            "muted",
            &format!("  ({}/{total})", self.selected + 1),
        ));
        out
    }
}

/// Whether pi draws in fullscreen mode, where it reads the mouse itself.
async fn fullscreen(host: &Host) -> bool {
    let settings = host.all_settings().await.unwrap_or_default();
    matches!(
        settings["tuiMode"].as_str(),
        Some("fullscreen" | "alt" | "altScreen")
    )
}

/// Opens the focused fleet until it closes; actions on a run happen in place.
pub async fn open(app: App, host: Host) -> Result<()> {
    if !crate::app::is_tui(&host) {
        let runs = app.runs.all();
        let text = if runs.is_empty() {
            "No subagent runs.".to_owned()
        } else {
            crate::render::progress_text(&runs)
        };
        return host.notify_info(text).await;
    }
    let mouse = !fullscreen(&host).await;
    if mouse {
        let _ = host.write_terminal(MOUSE_ON, false).await;
    }
    let result = run_panel(&app, &host).await;
    if mouse {
        let _ = host.write_terminal(MOUSE_OFF, false).await;
    }
    result
}

async fn run_panel(app: &App, host: &Host) -> Result<()> {
    let theme = app.theme(host).await;
    let mut fleet = Fleet::default();
    let mut frame = 0;
    let lines = fleet.render(&app.runs.all(), &theme, frame, 100, fleet_rows(24));
    let options = json!({ "width": "100%", "anchor": "bottom-left", "margin": 0 });
    let mut panel = host.panel(lines).overlay_options(options).open().await?;
    loop {
        let runs = app.runs.all();
        let width = panel.width().unwrap_or(100);
        let rows = fleet_rows(panel.height().unwrap_or(24));
        let lines = fleet.render(&runs, &theme, frame, width, rows);
        let top = panel
            .height()
            .map(|h| (h + 1).saturating_sub(lines.len()) as u32);
        let _ = panel.set_lines(lines);
        let event = tokio::select! {
            event = panel.next_event() => Some(event),
            () = tokio::time::sleep(Duration::from_millis(400)) => None,
        };
        frame += 1;
        let Some(event) = event else { continue };
        let (key, data) = match event {
            PanelEvent::Key(key) => {
                let data = panel
                    .last_input()
                    .map(|i| i.data.clone())
                    .unwrap_or_default();
                (key, data)
            }
            PanelEvent::Resize(_) => continue,
            PanelEvent::Closed => return Ok(()),
        };
        match fleet.key(&key, &data, &runs, top) {
            Action::None => {}
            Action::Close => break,
            Action::Observe(id) => {
                let _ = panel.close(Value::Null).await;
                return crate::ui::observer::open(app.clone(), host.clone(), id).await;
            }
            Action::Background(id) => {
                crate::actions::background(app, host, &[id]);
            }
            Action::Stop(id) => {
                app.runs.cancel(&id);
            }
            Action::Steer(id) => {
                if let Ok(Some(text)) = host
                    .input("Steer the run", Some("Message for the agent"))
                    .await
                {
                    let from = crate::spawn::owner(host);
                    if let Err(err) = crate::actions::steer(app, host, &id, &text, &from) {
                        let _ = host.notify_warning(err).await;
                    }
                }
            }
            Action::Resume(id) => {
                if let Ok(Some(text)) = host
                    .input("Continue the run", Some("Next task for the agent"))
                    .await
                {
                    crate::mentions::resume_in_background(app, host, &id, &text).await;
                }
            }
        }
    }
    let _ = panel.close(Value::Null).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::Status;

    fn run(id: &str, status: Status, background: bool) -> Run {
        let mut run = Run::new(id, "build", "Fix it", background);
        run.handle = format!("build-{id}");
        run.status = status;
        if !status.is_active() {
            run.finished = Some(std::time::Instant::now());
        }
        run
    }

    #[test]
    fn roster_lists_main_and_active_runs() {
        let runs = [
            run("1", Status::Running, true),
            run("2", Status::Queued, false),
        ];
        let line = roster_line(&runs, Some(1), &Theme::default(), 0, 200, false).unwrap();
        let plain = style::strip(&line);
        assert!(
            plain.starts_with("◉ main │ ⠋ build-1 │ ◌ build-2"),
            "{plain}"
        );
        assert!(roster_line(&[], None, &Theme::default(), 0, 80, false).is_none());
    }

    #[test]
    fn keys_and_mouse_select_and_act() {
        let runs = [
            run("1", Status::Running, false),
            run("2", Status::Completed, true),
        ];
        let mut fleet = Fleet::default();
        assert_eq!(
            fleet.key(&Key::parse("\x1b[B"), "\x1b[B", &runs, None),
            Action::None
        );
        assert_eq!(fleet.selected, 1);
        assert_eq!(
            fleet.key(&Key::parse("b"), "b", &runs, None),
            Action::Background("1".into())
        );
        assert_eq!(
            fleet.key(&Key::parse("s"), "s", &runs, None),
            Action::Steer("1".into())
        );
        assert_eq!(
            fleet.key(&Key::parse("\r"), "\r", &runs, None),
            Action::Observe("1".into())
        );
        fleet.render(&runs, &Theme::default(), 0, 60, 8);
        // A click on the third row (top 10: title 10, main 11, run 1 at 12, run 2 at 13).
        assert_eq!(
            fleet.key(&Key::parse(""), "\x1b[<0;5;13M", &runs, Some(10)),
            Action::None
        );
        assert_eq!(fleet.selected, 2);
        assert_eq!(
            fleet.key(&Key::parse(""), "\x1b[<0;5;13M", &runs, Some(10)),
            Action::Observe("2".into())
        );
        assert_eq!(
            fleet.key(&Key::parse("r"), "r", &runs, None),
            Action::Resume("2".into())
        );
        assert_eq!(
            fleet.key(&Key::parse(""), "\x1b[<64;5;13M", &runs, Some(10)),
            Action::None
        );
        assert_eq!(fleet.selected, 1);
        assert_eq!(parse_mouse("\x1b[<0;12;5m"), Some((0, 12, 5, false)));
    }

    #[test]
    fn a_long_roster_scrolls_and_clicks_land_on_the_shown_run() {
        let runs: Vec<Run> = (0..30)
            .map(|i| run(&format!("{i}"), Status::Running, true))
            .collect();
        let mut fleet = Fleet {
            selected: 20,
            ..Fleet::default()
        };
        let lines = fleet.render(&runs, &Theme::default(), 0, 60, fleet_rows(24));
        assert_eq!(lines.len(), 18);
        let lines = fleet.render(&runs, &Theme::default(), 0, 60, 8);
        assert!(lines.len() <= 8, "{lines:?}");
        let plain: Vec<String> = lines.iter().map(|l| style::strip(l)).collect();
        assert!(plain.iter().any(|l| l.trim() == "(21/31)"), "{plain:?}");
        // The window shows items 17..23 (item 0 is the main session); screen row 12 with top 10 is
        // the second shown row, item 18.
        assert_eq!(
            fleet.key(&Key::parse(""), "\x1b[<0;5;12M", &runs, Some(10)),
            Action::None
        );
        assert_eq!(fleet.selected, 18, "{plain:?}");
        assert_eq!(
            fleet.key(&Key::parse(""), "\x1b[<0;5;17M", &runs, Some(10)),
            Action::None
        );
        assert_eq!(fleet.selected, 18, "the counter is not a run");
        fleet.render(&runs[..2], &Theme::default(), 0, 60, 8);
        assert_eq!(fleet.selected, 2, "the roster shrank");
        assert_eq!(
            fleet.key(&Key::Enter, "\r", &runs[..2], None),
            Action::Observe("1".into())
        );
    }
}
