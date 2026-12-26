//! The observer: a live view of one run's conversation in an overlay or the whole terminal. It
//! follows new output until you scroll, expands tool calls, renders Markdown, and steers, stops,
//! moves, or continues the run.

use std::collections::HashSet;
use std::time::Duration;

use pi_ext_markdown::{Options as MdOptions, Style as MdStyle};
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{Theme, style};

use crate::app::App;
use crate::config::MarkdownMode;
use crate::runs::{Run, Status, format_duration, format_tokens};
use crate::transcript::{Item, Transcript};
use crate::ui::status::{activity, badge, icon, paint};

const ARG_LINES: usize = 20;
const OUTPUT_LINES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Steer,
    Cancel,
    Background,
    Resume,
    /// Show another run: -1 for the previous, 1 for the next.
    Switch(i32),
    Reopen,
}

#[derive(Debug, Clone)]
pub struct Observer {
    pub scroll: usize,
    pub follow: bool,
    pub expanded: HashSet<usize>,
    pub all_expanded: bool,
    /// The selected tool, an index into the items.
    pub cursor: Option<usize>,
    pub markdown: MarkdownMode,
    pub full: bool,
    pub note: Option<String>,
    /// The first line of each item in the last render, for scrolling to the cursor.
    starts: Vec<usize>,
    body_len: usize,
    body_height: usize,
}

impl Observer {
    pub fn new(markdown: MarkdownMode) -> Observer {
        Observer {
            scroll: 0,
            follow: true,
            expanded: HashSet::new(),
            all_expanded: false,
            cursor: None,
            markdown,
            full: true,
            note: None,
            starts: Vec::new(),
            body_len: 0,
            body_height: 10,
        }
    }

    fn tools(items: &[Item]) -> Vec<usize> {
        items
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(i, Item::Tool(_)))
            .map(|(i, _)| i)
            .collect()
    }

    fn reveal(&mut self) {
        if let Some(line) = self.cursor.and_then(|c| self.starts.get(c).copied()) {
            if line < self.scroll {
                self.scroll = line;
            } else if line >= self.scroll + self.body_height {
                self.scroll = line + 1 - self.body_height;
            }
        }
    }

    pub fn key(&mut self, key: &Key, items: &[Item], run: &Run) -> Action {
        self.note = None;
        let tools = Self::tools(items);
        let max_scroll = self.body_len.saturating_sub(self.body_height);
        if key.is_cancel() || key.is("q") {
            return Action::Close;
        }
        if key.is("up") || key.is("k") || key.is("down") || key.is("j") {
            let down = key.is("down") || key.is("j");
            let at = self.cursor.and_then(|c| tools.iter().position(|t| *t == c));
            let next = match (at, down) {
                (None, _) if tools.is_empty() => None,
                (None, true) => tools.first().copied(),
                (None, false) => tools.last().copied(),
                (Some(i), true) => tools.get(i + 1).or(tools.get(i)).copied(),
                (Some(i), false) => tools.get(i.saturating_sub(1)).copied(),
            };
            if next.is_none() {
                self.scroll = if down {
                    (self.scroll + 1).min(max_scroll)
                } else {
                    self.scroll.saturating_sub(1)
                };
            }
            self.cursor = next;
            self.follow = false;
            self.reveal();
        } else if key.is("pageup") {
            self.scroll = self.scroll.saturating_sub(self.body_height.max(1));
            self.follow = false;
        } else if key.is("pagedown") || key.is("space") {
            self.scroll = (self.scroll + self.body_height.max(1)).min(max_scroll);
            self.follow = self.scroll >= max_scroll;
        } else if key.is("home") || key.is("g") {
            self.scroll = 0;
            self.follow = false;
        } else if key.is("end") || key.is("shift+g") || key.is("G") {
            self.follow = true;
            self.cursor = None;
        } else if key.is("enter") || key.is("tab") {
            if let Some(cursor) = self.cursor
                && !self.expanded.remove(&cursor)
            {
                self.expanded.insert(cursor);
            }
        } else if key.is("e") {
            self.all_expanded = !self.all_expanded;
            self.expanded.clear();
        } else if key.is("m") {
            self.markdown = match self.markdown {
                MarkdownMode::Off => MarkdownMode::Assistant,
                MarkdownMode::Assistant => MarkdownMode::All,
                MarkdownMode::All => MarkdownMode::Off,
            };
            self.note = Some(format!("Markdown: {}", markdown_label(self.markdown)));
        } else if key.is("f") {
            self.full = !self.full;
            return Action::Reopen;
        } else if key.is("left") || key.is("h") {
            return Action::Switch(-1);
        } else if key.is("right") || key.is("l") {
            return Action::Switch(1);
        } else if key.is("s") && run.status.is_active() {
            return Action::Steer;
        } else if key.is("x") && run.status.is_active() {
            return Action::Cancel;
        } else if key.is("b") && run.status.is_active() && !run.background {
            return Action::Background;
        } else if key.is("r") && !run.status.is_active() {
            return Action::Resume;
        }
        Action::None
    }

    fn is_open(&self, index: usize) -> bool {
        self.all_expanded != self.expanded.contains(&index)
    }

    fn body(&mut self, run: &Run, items: &[Item], width: usize, theme: &Theme) -> Vec<String> {
        let style = MdStyle::from_theme(theme);
        let md = |text: &str| {
            pi_ext_markdown::render(
                text,
                &MdOptions {
                    width,
                    style: style.clone(),
                    max_code_lines: Some(80),
                },
            )
        };
        let plain = |text: &str| pi_ext_markdown::wrap_plain(text, width);
        let mut lines = Vec::new();
        self.starts.clear();
        for (index, item) in items.iter().enumerate() {
            self.starts.push(lines.len());
            match item {
                Item::User(text) => {
                    lines.push(paint(theme, "muted", "› task"));
                    lines.extend(if self.markdown == MarkdownMode::All {
                        md(text)
                    } else {
                        plain(text)
                    });
                    lines.push(String::new());
                }
                Item::Assistant { text, thinking } => {
                    if !thinking.trim().is_empty() {
                        let first = thinking.trim().lines().next().unwrap_or("");
                        let shown = if self.is_open(index) {
                            thinking.clone()
                        } else {
                            format!("{first} …")
                        };
                        for line in plain(&shown) {
                            lines.push(style::dim(&style::italic(&line)));
                        }
                    }
                    if !text.trim().is_empty() {
                        lines.extend(if self.markdown == MarkdownMode::Off {
                            plain(text)
                        } else {
                            md(text)
                        });
                    }
                    lines.push(String::new());
                }
                Item::Tool(tool) => {
                    let mark = match (tool.done, tool.is_error) {
                        (false, _) => paint(theme, "accent", "⠿"),
                        (true, false) => paint(theme, "success", "✓"),
                        (true, true) => paint(theme, "error", "✗"),
                    };
                    let open = self.is_open(index);
                    let arrow = if open { "▾" } else { "▸" };
                    let pointer = if self.cursor == Some(index) {
                        "❯"
                    } else {
                        " "
                    };
                    let head = format!(
                        "{pointer}{arrow} {mark} {} {}",
                        style::bold(&tool.name),
                        paint(theme, "muted", &tool.summary)
                    );
                    lines.push(style::truncate(&head, width));
                    if open {
                        let gutter = paint(theme, "muted", "  │ ");
                        let inner = width.saturating_sub(4).max(10);
                        for line in tool.args.lines().take(ARG_LINES) {
                            lines.push(format!(
                                "{gutter}{}",
                                style::truncate(&style::dim(line), inner)
                            ));
                        }
                        let output = if self.markdown == MarkdownMode::All {
                            md(&tool.output)
                        } else {
                            pi_ext_markdown::wrap_plain(&tool.output, inner)
                        };
                        let shown = output.len().min(OUTPUT_LINES);
                        for line in &output[..shown] {
                            lines.push(format!("{gutter}{line}"));
                        }
                        if output.len() > shown {
                            lines.push(format!(
                                "{gutter}{}",
                                style::dim(&format!("… {} more lines", output.len() - shown))
                            ));
                        }
                    } else if tool.done && !tool.output.trim().is_empty() {
                        let first = tool.output.trim().lines().next().unwrap_or("");
                        lines.push(style::truncate(
                            &format!("    {}", style::dim(first)),
                            width,
                        ));
                    }
                }
                Item::Note { kind, text } => {
                    let label = if kind.is_empty() {
                        "message".to_owned()
                    } else {
                        kind.clone()
                    };
                    lines.push(paint(theme, "warning", &format!("✉ {label}")));
                    lines.extend(plain(text).into_iter().map(|l| style::dim(&l)));
                    lines.push(String::new());
                }
            }
        }
        let streaming = run.status == Status::Running && !run.progress.text.trim().is_empty();
        let last_text = items.iter().rev().find_map(|i| match i {
            Item::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        });
        if streaming && last_text != Some(run.progress.text.as_str()) {
            lines.extend(if self.markdown == MarkdownMode::Off {
                plain(&run.progress.text)
            } else {
                md(&run.progress.text)
            });
        }
        if run.status.is_active() {
            lines.push(paint(theme, "muted", &format!("… {}", activity(run))));
        } else {
            lines.push(paint(
                theme,
                "muted",
                &format!("— {} —", run.status.as_str()),
            ));
        }
        lines
    }

    pub fn render(
        &mut self,
        run: &Run,
        items: &[Item],
        width: usize,
        height: usize,
        frame: usize,
        theme: &Theme,
    ) -> Vec<String> {
        let width = width.max(20);
        let height = height.max(6);
        let mut header = vec![
            format!(
                "{} {}",
                icon(run.status, frame, theme),
                badge(&run.agent, run.color.as_deref(), theme)
            ),
            paint(theme, "muted", &format!("@{}", run.handle)),
            run.status.as_str().to_owned(),
            format!("{} turns", run.progress.turns),
        ];
        let tokens = run.total_usage().tokens();
        if tokens > 0 {
            header.push(format!("{} tok", format_tokens(tokens)));
        }
        if !run.progress.children.is_empty() {
            header.push(format!("{} children", run.progress.children.len()));
        }
        if let Some(todo) = run.todo() {
            let current = todo
                .current
                .map(|c| format!(" {}", crate::runs::first_line(&c, 30)))
                .unwrap_or_default();
            header.push(format!("☑ {}/{}{current}", todo.done, todo.total));
        }
        if let Some(id) = run.todo_id {
            header.push(format!("Todo Tree #{id}"));
        }
        header.push(format_duration(run.elapsed()));
        header.push(if run.background {
            "bg".into()
        } else {
            "fg".into()
        });
        let task = crate::runs::first_line(&run.task, width.saturating_sub(2));
        let keys = match &self.note {
            Some(note) => note.clone(),
            None => {
                let mut keys = vec![
                    "↑↓ tools",
                    "enter expand",
                    "e all",
                    "m markdown",
                    if self.full { "f smaller" } else { "f full" },
                    "←→ agent",
                ];
                if run.status.is_active() {
                    keys.extend(["s steer", "x stop"]);
                    if !run.background {
                        keys.push("b background");
                    }
                } else {
                    keys.push("r resume");
                }
                keys.push("esc");
                keys.join(" · ")
            }
        };
        let keys = key_lines(&keys, width);
        // Two header lines, the position line, and the key lines.
        self.body_height = height.saturating_sub(3 + keys.len());
        let body = self.body(run, items, width, theme);
        self.body_len = body.len();
        let max_scroll = body.len().saturating_sub(self.body_height);
        if self.follow {
            self.scroll = max_scroll;
        }
        self.scroll = self.scroll.min(max_scroll);
        let mut out = vec![
            style::truncate(&header.join(" · "), width),
            style::truncate(&paint(theme, "muted", &task), width),
        ];
        let end = (self.scroll + self.body_height).min(body.len());
        out.extend(
            body[self.scroll..end]
                .iter()
                .map(|l| style::truncate(l, width)),
        );
        while out.len() < height.saturating_sub(1 + keys.len()) {
            out.push(String::new());
        }
        let position = if self.follow {
            "follow".to_owned()
        } else {
            format!("{}/{}", end, body.len())
        };
        out.push(paint(
            theme,
            "muted",
            &style::truncate(&format!("─ {position} ─"), width),
        ));
        out.extend(
            keys.iter()
                .map(|line| style::truncate(&paint(theme, "muted", line), width)),
        );
        out
    }
}

pub fn markdown_label(mode: MarkdownMode) -> &'static str {
    match mode {
        MarkdownMode::Off => "off",
        MarkdownMode::Assistant => "assistant only",
        MarkdownMode::All => "all",
    }
}

fn overlay(full: bool) -> Value {
    if full {
        super::full_overlay()
    } else {
        json!({ "width": "92%", "maxHeight": "85%", "anchor": "center" })
    }
}

/// Opens the observer on `run_id` until it closes.
pub async fn open(app: App, host: Host, run_id: String) -> Result<()> {
    if !crate::app::is_tui(&host) {
        let result = crate::actions::status(&app, Some(&run_id));
        let text = serde_json::to_value(&result)
            .ok()
            .and_then(|v| v["content"][0]["text"].as_str().map(str::to_owned));
        return host.notify_info(text.unwrap_or_default()).await;
    }
    let theme = app.theme(&host).await;
    let mut observer = Observer::new(app.config(&host).markdown);
    let mut id = run_id;
    let mut transcript: Option<Transcript> = None;
    let mut frame = 0usize;
    'panel: loop {
        let mut panel = host
            .panel(Vec::<String>::new())
            .overlay_options(overlay(observer.full))
            .open()
            .await?;
        loop {
            let Some(run) = app.runs.get(&id) else {
                let _ = panel.close(Value::Null).await;
                return Ok(());
            };
            if transcript
                .as_ref()
                .is_none_or(|t| t.path() != run.session_file)
            {
                transcript = Some(Transcript::new(&run.session_file));
            }
            let reader = transcript.as_mut().expect("set");
            reader.refresh();
            // pi keeps its footer lines and the fullscreen top row outside a panel.
            let rows = panel
                .height()
                .unwrap_or(30)
                .saturating_sub(super::HOST_ROWS)
                .max(8);
            let height = if observer.full { rows } else { rows * 85 / 100 };
            let width = panel.width().unwrap_or(100);
            let lines = observer.render(&run, &reader.items, width, height, frame, &theme);
            let _ = panel.set_lines(lines);
            let event = tokio::select! {
                event = panel.next_event() => Some(event),
                () = tokio::time::sleep(Duration::from_millis(300)) => None,
            };
            frame += 1;
            let key = match event {
                None | Some(PanelEvent::Resize(_)) => continue,
                Some(PanelEvent::Closed) => return Ok(()),
                Some(PanelEvent::Key(key)) => key,
            };
            match observer.key(&key, &reader.items, &run) {
                Action::None => {}
                Action::Close => break 'panel,
                Action::Reopen => {
                    let _ = panel.close(Value::Null).await;
                    continue 'panel;
                }
                Action::Switch(step) => {
                    let runs = app.runs.all();
                    if let Some(at) = runs.iter().position(|r| r.id == id) {
                        let next = (at as i32 + step).rem_euclid(runs.len() as i32) as usize;
                        id = runs[next].id.clone();
                        observer = Observer {
                            full: observer.full,
                            markdown: observer.markdown,
                            ..Observer::new(observer.markdown)
                        };
                    }
                }
                Action::Steer => {
                    if let Ok(Some(text)) = host
                        .input("Steer the run", Some("Message for the agent"))
                        .await
                    {
                        let from = crate::spawn::owner(&host);
                        observer.note = Some(
                            match crate::actions::steer(&app, &host, &id, &text, &from) {
                                Ok(text) | Err(text) => text,
                            },
                        );
                    }
                }
                Action::Cancel => {
                    if host
                        .confirm("Stop the run?", &format!("@{} stops now.", run.handle))
                        .await
                        .unwrap_or(false)
                    {
                        app.runs.cancel(&id);
                        observer.note = Some("Stopping…".into());
                    }
                }
                Action::Background => {
                    crate::actions::background(&app, &host, std::slice::from_ref(&id));
                    observer.note = Some("Moved to the background.".into());
                }
                Action::Resume => {
                    if let Ok(Some(text)) = host
                        .input("Continue the run", Some("Next task for the agent"))
                        .await
                    {
                        observer.note = Some(
                            crate::mentions::resume_in_background(&app, &host, &id, &text).await,
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

/// `a · b · c` split onto at most two lines of `width` columns, at the ` · ` separators.
fn key_lines(keys: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for part in keys.split(" · ") {
        let last = lines.last_mut().expect("one line");
        let extra = part.chars().count() + if last.is_empty() { 0 } else { 3 };
        if last.chars().count() + extra <= width || last.is_empty() {
            if !last.is_empty() {
                last.push_str(" · ");
            }
            last.push_str(part);
        } else if lines.len() < 2 {
            lines.push(part.to_owned());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::ToolItem;

    fn items() -> Vec<Item> {
        vec![
            Item::User("Find **main**".into()),
            Item::Assistant {
                text: "Looking in `src`.".into(),
                thinking: "plan\nmore".into(),
            },
            Item::Tool(ToolItem {
                id: "t1".into(),
                name: "grep".into(),
                summary: "fn main".into(),
                args: "{\n  \"pattern\": \"fn main\"\n}".into(),
                output: "src/main.rs:1\nsrc/bin.rs:3".into(),
                is_error: false,
                done: true,
            }),
            Item::Assistant {
                text: "Found it in src/main.rs.".into(),
                thinking: String::new(),
            },
        ]
    }

    fn run() -> Run {
        let mut run = Run::new("sa1", "explore", "Find main", false);
        run.handle = "explore-1".into();
        run.status = Status::Completed;
        run
    }

    fn plain(lines: &[String]) -> Vec<String> {
        lines.iter().map(|l| style::strip(l)).collect()
    }

    #[test]
    fn renders_follows_and_expands_tools() {
        let mut o = Observer::new(MarkdownMode::Assistant);
        let lines = plain(&o.render(&run(), &items(), 80, 30, 0, &Theme::default()));
        assert!(
            lines[0].starts_with("✓ explore · @explore-1 · completed"),
            "{}",
            lines[0]
        );
        assert!(
            lines.iter().any(|l| l.contains("▸ ✓ grep fn main")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("Find **main**")),
            "user text stays raw in assistant mode"
        );
        assert!(lines.iter().any(|l| l.contains("plan …")));
        assert_eq!(o.key(&Key::parse("j"), &items(), &run()), Action::None);
        assert_eq!(o.cursor, Some(2));
        o.key(&Key::parse("\r"), &items(), &run());
        let lines = plain(&o.render(&run(), &items(), 80, 30, 0, &Theme::default()));
        assert!(
            lines.iter().any(|l| l.contains("│ src/bin.rs:3")),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l.contains("\"pattern\"")));
        assert_eq!(o.key(&Key::parse("r"), &items(), &run()), Action::Resume);
        assert_eq!(
            o.key(&Key::parse("s"), &items(), &run()),
            Action::None,
            "no steering a finished run"
        );
        assert_eq!(o.key(&Key::parse("m"), &items(), &run()), Action::None);
        assert_eq!(o.markdown, MarkdownMode::All);
        assert!(o.full);
        assert_eq!(overlay(o.full)["width"], "100%");
        assert_eq!(o.key(&Key::parse("f"), &items(), &run()), Action::Reopen);
        assert!(!o.full);
        assert_eq!(overlay(o.full)["maxHeight"], "85%");
    }

    #[test]
    fn scrolling_stops_following_until_end() {
        let mut many = Vec::new();
        for i in 0..50 {
            many.push(Item::Assistant {
                text: format!("line {i}"),
                thinking: String::new(),
            });
        }
        let mut o = Observer::new(MarkdownMode::Off);
        let lines = plain(&o.render(&run(), &many, 60, 12, 0, &Theme::default()));
        assert!(
            lines.iter().any(|l| l.contains("— completed —")),
            "follows the tail: {lines:?}"
        );
        o.key(&Key::parse("\x1b[5~"), &many, &run());
        assert!(!o.follow);
        let lines = plain(&o.render(&run(), &many, 60, 12, 0, &Theme::default()));
        assert!(!lines.iter().any(|l| l.contains("— completed —")));
        o.key(&Key::parse("\x1b[F"), &many, &run());
        assert!(o.follow);
        assert_eq!(lines.len(), 12);
    }
}
