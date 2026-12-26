//! The status bar above the editor: one line per active run with a spinner, the tool it runs,
//! its tokens and context use, and its time; finished runs stay a few seconds with their icon.

use std::time::Duration;

use pi_ext_sdk::{Theme, style};

use crate::config::WidgetMode;
use crate::runs::{Run, Status, first_line, format_duration, format_tokens};

pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// How long a finished run stays in the bar.
pub const LINGER: Duration = Duration::from_secs(5);
/// A widget shows at most 10 lines.
const MAX_RUN_LINES: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub mode: WidgetMode,
    pub show_cost: bool,
    pub show_model: bool,
    pub frame: usize,
    pub width: usize,
    /// For clients without a TUI: no spinner frames or clocks, so the lines change only when
    /// the work does, and no header hints for keys those clients do not have.
    pub text: bool,
}

/// The theme token of a status.
pub fn status_token(status: Status) -> &'static str {
    match status {
        Status::Queued => "muted",
        Status::Running => "accent",
        Status::Completed => "success",
        Status::Failed => "error",
        Status::Cancelled => "warning",
    }
}

fn fallback_color(token: &str) -> style::Color {
    match token {
        "accent" => style::Color::Cyan,
        "success" => style::Color::Green,
        "error" => style::Color::Red,
        "warning" => style::Color::Yellow,
        _ => style::Color::Gray,
    }
}

/// `text` in a theme token, or a basic color when pi sent no theme.
pub fn paint(theme: &Theme, token: &str, text: &str) -> String {
    if theme.fg.contains_key(token) {
        theme.fg(token, text)
    } else {
        style::fg(fallback_color(token), text)
    }
}

/// The status icon: the spinner frame while running.
pub fn icon(status: Status, frame: usize, theme: &Theme) -> String {
    let glyph = match status {
        Status::Running => SPINNER[frame % SPINNER.len()],
        other => other.glyph(),
    };
    paint(theme, status_token(status), glyph)
}

/// An agent name in its badge color: a theme token, `#rrggbb`, or a basic color name.
pub fn badge(name: &str, color: Option<&str>, theme: &Theme) -> String {
    let bold = style::bold(name);
    let Some(color) = color.map(str::trim).filter(|c| !c.is_empty()) else {
        return paint(theme, "accent", &bold);
    };
    if let Some(hex) = color.strip_prefix('#')
        && hex.len() == 6
        && let Ok(rgb) = u32::from_str_radix(hex, 16)
    {
        let (r, g, b) = ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
        return style::fg(style::Color::Rgb(r, g, b), &bold);
    }
    if theme.fg.contains_key(color) {
        return theme.fg(color, &bold);
    }
    let named = match color.to_ascii_lowercase().as_str() {
        "red" => style::Color::Red,
        "green" => style::Color::Green,
        "yellow" | "orange" => style::Color::Yellow,
        "blue" => style::Color::Blue,
        "magenta" | "purple" | "pink" => style::Color::Magenta,
        "cyan" => style::Color::Cyan,
        "white" => style::Color::White,
        _ => style::Color::Gray,
    };
    style::fg(named, &bold)
}

pub fn shown(run: &Run, mode: WidgetMode) -> bool {
    let recent = run.finished.is_some_and(|at| at.elapsed() < LINGER);
    let visible = run.status.is_active() || recent;
    match mode {
        WidgetMode::Off => false,
        WidgetMode::All => visible,
        WidgetMode::Background => visible && run.background,
    }
}

/// `34% ctx` against the model's window, else the token count.
pub fn context_label(run: &Run, windows: &dyn Fn(&str) -> Option<u64>) -> Option<String> {
    let tokens = run.progress.context_tokens;
    if tokens == 0 {
        return None;
    }
    let model = run.progress.model.clone().or_else(|| run.model.clone());
    match model.as_deref().and_then(windows).filter(|w| *w > 0) {
        Some(window) => Some(format!("{}% ctx", (tokens * 100 / window).min(100))),
        None => Some(format!("{} ctx", format_tokens(tokens))),
    }
}

/// What the run does now: its tool and argument, waiting, or thinking.
pub fn activity(run: &Run) -> String {
    match run.status {
        Status::Queued => "queued".into(),
        Status::Running => match run.progress.current_tool() {
            Some(call) if call.summary.is_empty() => call.name.clone(),
            Some(call) => format!("{} {}", call.name, first_line(&call.summary, 40)),
            None if run.progress.turns == 0 => "starting".into(),
            None => "thinking".into(),
        },
        other => other.as_str().into(),
    }
}

pub fn lines(
    runs: &[Run],
    options: &Options,
    theme: &Theme,
    windows: &dyn Fn(&str) -> Option<u64>,
) -> Vec<String> {
    let visible: Vec<&Run> = runs.iter().filter(|r| shown(r, options.mode)).collect();
    if visible.is_empty() {
        return Vec::new();
    }
    let running = visible
        .iter()
        .filter(|r| r.status == Status::Running)
        .count();
    let queued = visible
        .iter()
        .filter(|r| r.status == Status::Queued)
        .count();
    let mut head = vec![format!("subagents · {running} running")];
    if queued > 0 {
        head.push(format!("{queued} queued"));
    }
    if options.show_cost {
        let cost: f64 = visible.iter().map(|r| r.total_usage().cost).sum();
        head.push(format!("${cost:.2}"));
    }
    if !options.text {
        head.push("alt+a fleet · /agents".into());
    }
    let mut out = vec![style::truncate(
        &paint(theme, "muted", &head.join(" · ")),
        options.width,
    )];
    let shown_runs = visible.len().min(MAX_RUN_LINES);
    for run in &visible[..shown_runs] {
        let frame_icon = if options.text && run.status == Status::Running {
            "◐".to_owned()
        } else {
            icon(run.status, options.frame, theme)
        };
        let mut parts = vec![format!(
            "{} {} {}",
            frame_icon,
            badge(&run.agent, run.color.as_deref(), theme),
            paint(theme, "muted", &format!("@{}", run.handle))
        )];
        parts.push(first_line(&run.task, 48));
        parts.push(activity(run));
        if let Some(todo) = run.todo() {
            parts.push(format!("☑ {}/{}", todo.done, todo.total));
        }
        if let Some(id) = run.todo_id {
            parts.push(format!("#{id}"));
        }
        let tokens = run.total_usage().tokens();
        if tokens > 0 {
            parts.push(format!("{} tok", format_tokens(tokens)));
        }
        if let Some(context) = context_label(run, windows) {
            parts.push(context);
        }
        if options.show_model
            && let Some(model) = run.progress.model.as_ref().or(run.model.as_ref())
        {
            let short = model.rsplit('/').next().unwrap_or(model);
            parts.push(match &run.thinking {
                Some(level) => format!("{short} {level}"),
                None => short.to_owned(),
            });
        }
        if options.show_cost && run.total_usage().cost > 0.0 {
            parts.push(format!("${:.2}", run.total_usage().cost));
        }
        if !run.background {
            parts.push("fg".into());
        }
        if !options.text {
            parts.push(format_duration(run.elapsed()));
        }
        out.push(style::truncate(&parts.join(" · "), options.width));
    }
    if visible.len() > shown_runs {
        let more = format!("+{} more · /agents runs", visible.len() - shown_runs);
        out.push(paint(theme, "muted", &more));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::{ToolCall, Usage};

    fn run(id: &str, status: Status, background: bool) -> Run {
        let mut run = Run::new(id, "explore", "Find the auth flow", background);
        run.handle = format!("explore-{id}");
        run.status = status;
        run.model = Some("anthropic/claude-sonnet-4-5".into());
        run
    }

    #[test]
    fn bar_shows_active_runs_with_tools_tokens_and_context() {
        let mut busy = run("1", Status::Running, true);
        busy.progress.turns = 2;
        busy.progress.tools.push(ToolCall {
            id: "t".into(),
            name: "grep".into(),
            summary: "fn login".into(),
            done: false,
            is_error: false,
        });
        busy.progress.usage = Usage {
            input: 1000,
            output: 234,
            cache_read: 0,
            cache_write: 0,
            cost: 0.12,
        };
        busy.progress.context_tokens = 50_000;
        let queued = run("2", Status::Queued, true);
        let foreground = run("3", Status::Running, false);
        let options = Options {
            mode: WidgetMode::Background,
            show_cost: true,
            show_model: true,
            frame: 1,
            width: 200,
            text: false,
        };
        let windows = |_: &str| Some(200_000);
        let lines: Vec<String> = lines(
            &[busy, queued, foreground],
            &options,
            &Theme::default(),
            &windows,
        )
        .iter()
        .map(|l| style::strip(l))
        .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].starts_with("subagents · 1 running · 1 queued · $0.12"),
            "{}",
            lines[0]
        );
        assert!(lines[1].starts_with("⠙ explore @explore-1 · Find the auth flow · grep fn login · 1.2k tok · 25% ctx · claude-sonnet-4-5"), "{}", lines[1]);
        assert!(lines[2].contains("queued"));
        let all = Options {
            mode: WidgetMode::All,
            ..options
        };
        let fg = lines_of(&[run("3", Status::Running, false)], &all);
        assert!(fg[1].contains(" · fg · "), "{fg:?}");
        let off = Options {
            mode: WidgetMode::Off,
            show_cost: false,
            show_model: false,
            frame: 0,
            width: 80,
            text: false,
        };
        assert!(lines_of(&[run("1", Status::Running, true)], &off).is_empty());
        let text = Options {
            mode: WidgetMode::All,
            text: true,
            ..off
        };
        let one = lines_of(
            &[run("1", Status::Running, true)],
            &Options { frame: 1, ..text },
        );
        let two = lines_of(
            &[run("1", Status::Running, true)],
            &Options { frame: 2, ..text },
        );
        assert_eq!(
            one, two,
            "text clients get the same lines until the work changes"
        );
        assert!(
            !one[0].contains("alt+a") && one[1].starts_with("◐ explore"),
            "{one:?}"
        );
    }

    fn lines_of(runs: &[Run], options: &Options) -> Vec<String> {
        lines(runs, options, &Theme::default(), &|_| None)
            .iter()
            .map(|l| style::strip(l))
            .collect()
    }

    #[test]
    fn badges_take_hex_theme_and_named_colors() {
        let theme = Theme::default();
        assert!(badge("a", Some("#ff8800"), &theme).contains("38;2;255;136;0"));
        assert!(badge("a", Some("red"), &theme).contains("\x1b[31m"));
        assert_eq!(style::strip(&badge("a", None, &theme)), "a");
    }
}
