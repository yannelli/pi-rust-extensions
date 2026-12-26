//! Lines of the daemon page for a width and height.

use pi_ext_sdk::style::{fit, truncate, visible_width};

use super::fields::{self, FIELDS};
use super::{DAEMON, FIRST_SETTING, LOGIN, Mode, Settings};
use crate::proto::DaemonInfo;
use crate::tui::paint::{Ink, Paint, hints, wrap};
use crate::util;

pub fn render(s: &Settings, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    let width = width.max(20);
    let height = height.max(8);
    let mut footer = vec![paint.rule(width)];
    footer.push(format!(" {}", footer_line(s, paint, width)));
    let mut help = help(s, paint, width);
    // A low screen keeps three rows for the list.
    help.truncate(height.saturating_sub(6 + footer.len()));
    let room = height.saturating_sub(3 + help.len() + footer.len());
    let label_width = FIELDS
        .iter()
        .map(|f| visible_width(f.label))
        .max()
        .unwrap_or(10)
        + 2;
    let row = |index: usize, label: &str, value: String| {
        let label = fit(label, label_width);
        if index == s.selected {
            let line = format!(
                " {} {}{value}",
                paint.fg(Ink::Accent, "❯"),
                paint.accent(&label)
            );
            paint.selected(&line, width)
        } else {
            format!("   {label}{value}")
        }
    };
    let mut rows = vec![
        row(DAEMON, "Daemon", daemon_value(s, paint)),
        row(
            LOGIN,
            "Start at login",
            paint.fg(Ink::Accent, if s.login { "on" } else { "off" }),
        ),
        String::new(),
    ];
    for (i, field) in FIELDS.iter().enumerate() {
        let value = match (&s.mode, i + FIRST_SETTING == s.selected) {
            (Mode::Edit(text), true) => {
                let (lines, at) = text.lines(width.saturating_sub(label_width + 5), true);
                lines[at].clone()
            }
            _ => match fields::display(&s.config, field) {
                empty if empty.is_empty() => paint.dim("default"),
                value => paint.fg(Ink::Accent, &value),
            },
        };
        rows.push(row(i + FIRST_SETTING, field.label, value));
    }
    // The blank line shifts the settings down by one.
    let at = s.selected + usize::from(s.selected >= FIRST_SETTING);
    let start = (at + 1).saturating_sub(room);
    let mut out = vec![format!(" {}", paint.accent("pi daemon")), String::new()];
    out.extend(rows.into_iter().skip(start).take(room));
    out.resize(room + 3, String::new());
    out.extend(help);
    out.extend(footer);
    out.truncate(height);
    out.into_iter().map(|line| truncate(&line, width)).collect()
}

fn daemon_value(s: &Settings, paint: &dyn Paint) -> String {
    let Some(info) = &s.daemon else {
        return format!(
            "{}{}",
            paint.fg(Ink::Muted, "not running"),
            paint.dim(" · the next agent starts it")
        );
    };
    let mut facts = vec![match info.live {
        1 => "1 agent".to_owned(),
        n => format!("{n} agents"),
    }];
    facts.extend(info.memory_bytes.map(util::fmt_bytes));
    let up = util::now_ms().saturating_sub(info.started_at);
    facts.push(format!("up {}", util::fmt_duration(up)));
    let facts = format!(" · {}", facts.join(" · "));
    format!("{}{}", paint.fg(Ink::Good, "running"), paint.dim(&facts))
}

/// What the selected row means.
fn help(s: &Settings, paint: &dyn Paint, width: usize) -> Vec<String> {
    let text = match (s.selected, &s.daemon) {
        (DAEMON, Some(info)) => daemon_facts(info, &s.log_path),
        (DAEMON, None) => format!("The daemon runs the background agents.\nlog  {}", s.log_path),
        (LOGIN, _) => {
            "Starts the daemon when you log in: a systemd user service, a launchd agent, or a Windows logon task."
                .into()
        }
        _ => s.setting().map(|f| f.help.to_owned()).unwrap_or_default(),
    };
    let mut lines: Vec<String> = wrap(&text, width.saturating_sub(6), 5)
        .iter()
        .map(|line| format!("   {}", paint.dim(line)))
        .collect();
    if let Some(warning) = s.daemon.as_ref().and_then(|d| d.config_warning.as_ref()) {
        lines.push(format!("   {}", paint.fg(Ink::Warn, warning)));
    }
    lines
}

fn daemon_facts(info: &DaemonInfo, log: &str) -> String {
    let started = match info.launched_by.as_str() {
        "systemd" => "started with systemd-run --user",
        "service" => "started by the login service",
        "foreground" => "started in a terminal",
        _ => "started by a client",
    };
    let mut text = format!(
        "version {} · pid {} · {started}\nsocket  {}\nlog  {log}",
        info.version,
        info.pid,
        util::tilde(&info.endpoint),
    );
    if info.version != crate::VERSION {
        text.push_str(&format!(
            "\nThis extension is {}; press r to restart the daemon with it.",
            crate::VERSION
        ));
    }
    text
}

fn footer_line(s: &Settings, paint: &dyn Paint, width: usize) -> String {
    match &s.mode {
        Mode::Confirm { text, .. } => return paint.fg(Ink::Warn, text),
        Mode::Edit(_) => {
            let pairs = [("enter", "save"), ("esc", "cancel")];
            return match &s.note {
                Some(note) => note.line(paint, s.frame),
                None => hints(&pairs, paint, width.saturating_sub(2)),
            };
        }
        Mode::Normal => {}
    }
    if let Some(note) = &s.note {
        return note.line(paint, s.frame);
    }
    let pairs: Vec<(&str, &str)> = match (s.selected, &s.daemon) {
        (DAEMON, Some(_)) => vec![("enter", "stop"), ("r", "restart"), ("esc", "close")],
        (DAEMON, None) => vec![("enter", "start"), ("esc", "close")],
        (LOGIN, _) => vec![("enter", "change"), ("esc", "close")],
        _ => vec![("enter", "change"), ("⌫", "default"), ("esc", "close")],
    };
    hints(&pairs, paint, width.saturating_sub(2))
}
