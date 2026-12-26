//! Colors and text helpers of the TUI pages.

use pi_ext_sdk::style::{Color, fit, truncate, visible_width};

use crate::proto::SessionInfo;
use crate::view;

/// Colors by meaning, so the terminal and pi's theme can draw them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Accent,
    Good,
    Warn,
    Bad,
    Muted,
    Border,
}

pub trait Paint: Send + Sync {
    fn fg(&self, ink: Ink, text: &str) -> String;
    fn dim(&self, text: &str) -> String;
    /// The selected row, `width` columns wide.
    fn selected(&self, text: &str, width: usize) -> String;

    fn bold(&self, text: &str) -> String {
        pi_ext_sdk::style::bold(text)
    }

    fn accent(&self, text: &str) -> String {
        self.bold(&self.fg(Ink::Accent, text))
    }

    fn rule(&self, width: usize) -> String {
        self.fg(Ink::Border, &"─".repeat(width))
    }
}

/// Plain ANSI colors for a terminal of unknown theme. A marker shows the selected row.
pub struct AnsiPaint;

impl Paint for AnsiPaint {
    fn fg(&self, ink: Ink, text: &str) -> String {
        let color = match ink {
            Ink::Accent => Color::Cyan,
            Ink::Good => Color::Green,
            Ink::Warn => Color::Yellow,
            Ink::Bad => Color::Red,
            Ink::Muted | Ink::Border => Color::Gray,
        };
        pi_ext_sdk::style::fg(color, text)
    }

    fn dim(&self, text: &str) -> String {
        pi_ext_sdk::style::dim(text)
    }

    fn selected(&self, text: &str, _width: usize) -> String {
        text.to_owned()
    }
}

/// pi's theme, for the panel.
pub struct ThemePaint(pub pi_ext_sdk::Theme);

impl Paint for ThemePaint {
    fn fg(&self, ink: Ink, text: &str) -> String {
        let token = match ink {
            Ink::Accent => "accent",
            Ink::Good => "success",
            Ink::Warn => "warning",
            Ink::Bad => "error",
            Ink::Muted => "muted",
            Ink::Border => "borderMuted",
        };
        self.0.fg(token, text)
    }

    fn dim(&self, text: &str) -> String {
        self.0.fg("dim", text)
    }

    fn selected(&self, text: &str, width: usize) -> String {
        if self.0.bg.contains_key("selectedBg") {
            self.0.bg("selectedBg", &fit(text, width))
        } else {
            text.to_owned()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Bad,
    Busy,
}

/// The last message of a page. A busy one has a spinner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub tone: Tone,
    pub text: String,
}

impl Note {
    pub fn new(tone: Tone, text: impl Into<String>) -> Note {
        Note {
            tone,
            text: text.into(),
        }
    }

    pub fn line(&self, paint: &dyn Paint, frame: usize) -> String {
        let ink = match self.tone {
            Tone::Info => Ink::Muted,
            Tone::Good => Ink::Good,
            Tone::Bad => Ink::Bad,
            Tone::Busy => Ink::Accent,
        };
        let spin = match self.tone {
            Tone::Busy => format!("{} ", view::SPINNER[frame % view::SPINNER.len()]),
            _ => String::new(),
        };
        paint.fg(ink, &format!("{spin}{}", self.text))
    }
}

pub fn ink_of(info: &SessionInfo) -> Ink {
    match view::state_color(info) {
        Color::Red => Ink::Bad,
        Color::Yellow => Ink::Warn,
        Color::Green => Ink::Good,
        Color::Cyan => Ink::Accent,
        _ => Ink::Muted,
    }
}

/// Wraps `text` to `width` columns, at most `max` lines.
pub fn wrap(text: &str, width: usize, max: usize) -> Vec<String> {
    let width = width.max(8);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let needed = visible_width(&line) + usize::from(!line.is_empty()) + visible_width(word);
            if needed > width && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                if lines.len() >= max {
                    return lines;
                }
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(truncate(&line, width));
        }
        if lines.len() >= max {
            break;
        }
    }
    lines.truncate(max);
    lines
}

/// `left` and `right` on one line. Without room for both, `right` goes.
pub fn spread(left: &str, right: &str, width: usize) -> String {
    let used = visible_width(left) + visible_width(right);
    if right.is_empty() || used + 2 > width {
        return left.to_owned();
    }
    format!("{left}{}{right}", " ".repeat(width - used))
}

/// `key label` pairs in one line of at most `width` columns. A narrow screen drops the pairs
/// before the last one, which is the way out.
pub fn hints(pairs: &[(&str, &str)], paint: &dyn Paint, width: usize) -> String {
    let mut items: Vec<String> = pairs
        .iter()
        .map(|(key, label)| format!("{} {}", paint.fg(Ink::Accent, key), paint.dim(label)))
        .collect();
    let used = |items: &[String]| {
        items.iter().map(|item| visible_width(item)).sum::<usize>() + 3 * items.len()
    };
    while items.len() > 1 && used(&items) > width + 3 {
        items.remove(items.len() - 2);
    }
    items.join(&paint.dim(" · "))
}
