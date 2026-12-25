//! Lines of the session browser for a width and height.

use pi_ext_sdk::style::{Color, fit, truncate, visible_width};

use super::model::{Browser, Field, Mode, Page, Prompt, Tone};
use super::settings::FIELDS;
use crate::proto::SessionInfo;
use crate::view;

mod pages;
mod sessions;

use pages::{daemon_page, help_page, new_form, settings_page};
use sessions::sessions;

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

pub trait Paint {
    fn fg(&self, ink: Ink, text: &str) -> String;
    fn bold(&self, text: &str) -> String;
    fn dim(&self, text: &str) -> String;
    /// The selected row, `width` columns wide.
    fn selected(&self, text: &str, width: usize) -> String;
}

/// Plain ANSI colors for the terminal browser.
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

    fn bold(&self, text: &str) -> String {
        pi_ext_sdk::style::bold(text)
    }

    fn dim(&self, text: &str) -> String {
        pi_ext_sdk::style::dim(text)
    }

    fn selected(&self, text: &str, width: usize) -> String {
        format!(
            "\x1b[7m{}\x1b[27m",
            fit(&pi_ext_sdk::style::strip(text), width)
        )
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

    fn bold(&self, text: &str) -> String {
        pi_ext_sdk::style::bold(text)
    }

    fn dim(&self, text: &str) -> String {
        self.0.fg("dim", text)
    }

    fn selected(&self, text: &str, width: usize) -> String {
        if self.0.bg.contains_key("selectedBg") {
            self.0.bg("selectedBg", &fit(text, width))
        } else {
            format!(
                "\x1b[7m{}\x1b[27m",
                fit(&pi_ext_sdk::style::strip(text), width)
            )
        }
    }
}

fn ink_of(info: &SessionInfo) -> Ink {
    match view::state_token(info) {
        "error" => Ink::Bad,
        "warning" => Ink::Warn,
        "success" => Ink::Good,
        "accent" => Ink::Accent,
        _ => Ink::Muted,
    }
}

/// Wraps `text` to `width` columns, at most `max` lines.
fn wrap(text: &str, width: usize, max: usize) -> Vec<String> {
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

fn field_text(field: &Field, focused: bool) -> String {
    if !focused {
        return field.text.clone();
    }
    let chars: Vec<char> = field.text.chars().collect();
    let before: String = chars[..field.cursor.min(chars.len())].iter().collect();
    let at = chars.get(field.cursor).copied().unwrap_or(' ');
    let after: String = chars
        .get(field.cursor + 1..)
        .map(|c| c.iter().collect())
        .unwrap_or_default();
    format!("{before}\x1b[7m{at}\x1b[27m{after}")
}

pub fn render(b: &Browser, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    let width = width.max(20);
    let height = height.max(8);
    let mut out = Vec::with_capacity(height);
    out.push(header(b, paint, width));
    let rule = paint.fg(Ink::Border, &"─".repeat(width));
    let footer = footer(b, paint, width);
    let body_height = height.saturating_sub(2 + footer.len());
    let body = match (&b.mode, b.page) {
        (Mode::New(form), _) => new_form(form, paint, width, body_height),
        (_, Page::Sessions) => sessions(b, paint, width, body_height),
        (_, Page::Settings) => settings_page(b, paint, width, body_height),
        (_, Page::Daemon) => daemon_page(b, paint, width),
        (_, Page::Help) => help_page(b, paint, width),
    };
    out.push(rule.clone());
    out.extend(body.into_iter().take(body_height));
    while out.len() < height - footer.len() {
        out.push(String::new());
    }
    out.extend(footer);
    out.into_iter().map(|line| truncate(&line, width)).collect()
}

fn header(b: &Browser, paint: &dyn Paint, width: usize) -> String {
    let (live, waiting) = b.counts();
    let mut left = format!(" {}", paint.bold(&paint.fg(Ink::Accent, "⧉ pi daemon")));
    if live > 0 {
        left.push_str(&paint.dim(&format!(" · {live} running")));
    }
    if waiting > 0 {
        left.push_str(&paint.fg(Ink::Warn, &format!(" · {waiting} need you")));
    }
    if b.daemon.is_none() {
        left.push_str(&paint.dim(" · not running"));
    }
    let pages = [
        (Page::Sessions, "", "sessions"),
        (Page::Settings, ",", "settings"),
        (Page::Daemon, "i", "daemon"),
        (Page::Help, "?", "help"),
    ];
    let right = pages
        .iter()
        .map(|(page, key, label)| {
            let label = if *page == b.page {
                paint.bold(&paint.fg(Ink::Accent, label))
            } else {
                paint.dim(label)
            };
            if key.is_empty() || *page == b.page {
                label
            } else {
                format!("{} {label}", paint.fg(Ink::Accent, key))
            }
        })
        .collect::<Vec<_>>()
        .join("  ");
    let gap = width.saturating_sub(visible_width(&left) + visible_width(&right) + 1);
    if gap < 2 {
        return left;
    }
    format!("{left}{}{right} ", " ".repeat(gap))
}

fn footer(b: &Browser, paint: &dyn Paint, width: usize) -> Vec<String> {
    let rule = paint.fg(Ink::Border, &"─".repeat(width));
    let line = match &b.mode {
        Mode::Prompt { prompt, field } => {
            let label = match prompt {
                Prompt::Send { name, .. } => format!("send to {name} ›"),
                Prompt::Rename { .. } => "new name ›".into(),
                Prompt::Setting { index } => format!("{} ›", FIELDS[*index].label),
            };
            format!(
                " {} {}",
                paint.fg(Ink::Accent, &label),
                field_text(field, true)
            )
        }
        Mode::Confirm { text, .. } => format!(" {}", paint.fg(Ink::Warn, text)),
        Mode::Filter => format!(
            " {} {}  {}",
            paint.fg(Ink::Accent, "filter ›"),
            field_text(&b.query, true),
            paint.dim("enter keeps · esc clears")
        ),
        Mode::New(_) => format!(
            " {}",
            paint.dim(
                "↑↓ fields · type to edit · space toggles · ctrl+s or Start creates · esc cancels"
            )
        ),
        Mode::Normal => hints(b, paint, width),
    };
    let mut lines = vec![rule, line];
    if let Some((tone, text)) = &b.note {
        let ink = match tone {
            Tone::Info => Ink::Muted,
            Tone::Good => Ink::Good,
            Tone::Bad => Ink::Bad,
            Tone::Busy => Ink::Accent,
        };
        let spin = if *tone == Tone::Busy {
            format!("{} ", view::SPINNER[b.frame % view::SPINNER.len()])
        } else {
            String::new()
        };
        lines.push(format!(" {}", paint.fg(ink, &format!("{spin}{text}"))));
    }
    lines
}

fn hints(b: &Browser, paint: &dyn Paint, width: usize) -> String {
    let pairs: Vec<(&str, &str)> = match b.page {
        Page::Settings => vec![
            ("↑↓", "select"),
            ("enter", "change"),
            ("⌫", "default"),
            ("esc", "back"),
        ],
        Page::Daemon => vec![
            ("S", "stop daemon"),
            (
                "I",
                if b.service_installed {
                    "remove login service"
                } else {
                    "start at login"
                },
            ),
            ("L", "add pi-daemon command"),
            ("esc", "back"),
        ],
        Page::Help => vec![("any key", "back")],
        Page::Sessions => {
            let current = b.current();
            let live = current.is_some_and(|s| s.state.is_live());
            let mut pairs = Vec::new();
            if current.is_some() {
                if b.caps.attach || b.caps.switch_from.is_some() {
                    pairs.push(("enter", if live { "attach" } else { "revive" }));
                }
                if live {
                    pairs.extend([("s", "send"), ("a", "abort"), ("x", "stop")]);
                } else {
                    pairs.extend([("r", "revive"), ("d", "remove")]);
                }
            }
            pairs.extend([
                ("n", "new"),
                ("/", "filter"),
                ("tab", "view"),
                ("q", "quit"),
            ]);
            pairs
        }
    };
    let mut items: Vec<String> = pairs
        .into_iter()
        .map(|(key, label)| format!("{} {}  ", paint.fg(Ink::Accent, key), paint.dim(label)))
        .collect();
    // The last hint is the way out, so narrow terminals drop the ones before it.
    while items.len() > 1 && 1 + items.iter().map(|item| visible_width(item)).sum::<usize>() > width
    {
        items.remove(items.len() - 2);
    }
    format!(" {}", items.concat())
}

#[cfg(test)]
mod tests;
