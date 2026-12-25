//! How sessions look in the CLI, the browser, and the panel in pi.

use pi_ext_sdk::style::Color;

use crate::proto::{Attention, SessionInfo, State};
use crate::util;

/// Spinner frames for working sessions.
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn state_glyph(info: &SessionInfo, frame: usize) -> &'static str {
    match (info.attention, info.state) {
        (Some(Attention::Input), _) | (_, State::Asking) => "?",
        (Some(Attention::Error), _) => "!",
        (_, State::Working) => SPINNER[frame % SPINNER.len()],
        (Some(Attention::Done), _) => "✓",
        (_, State::Starting) => "◌",
        (_, State::Idle) => "●",
        (_, State::Exited) => "○",
        (_, State::Failed) => "✗",
        (_, State::Stopped) => "■",
        (_, State::Lost) => "◇",
    }
}

pub fn state_color(info: &SessionInfo) -> Color {
    match (info.attention, info.state) {
        (Some(Attention::Error), _) | (_, State::Failed) => Color::Red,
        (Some(Attention::Input), _) | (_, State::Asking) => Color::Yellow,
        (Some(Attention::Done), _) => Color::Green,
        (_, State::Working) => Color::Cyan,
        (_, State::Idle) => Color::Green,
        (_, State::Starting) => Color::Blue,
        _ => Color::Gray,
    }
}

/// The theme token of [`state_color`], for pi's themed panel.
pub fn state_token(info: &SessionInfo) -> &'static str {
    match state_color(info) {
        Color::Red => "error",
        Color::Yellow => "warning",
        Color::Green => "success",
        Color::Cyan | Color::Blue => "accent",
        _ => "muted",
    }
}

/// `working`, `needs input`, `done`, `stopped`, ...
pub fn state_label(info: &SessionInfo) -> &'static str {
    match (info.attention, info.state) {
        (Some(attention), _) => attention.label(),
        (_, state) => state.label(),
    }
}

/// What the session does or did last, in one line.
pub fn activity(info: &SessionInfo) -> String {
    let status = &info.status;
    if !info.state.is_live() {
        return info.exit_reason.clone().unwrap_or_default();
    }
    if let Some(error) = status
        .error
        .as_deref()
        .filter(|_| info.attention == Some(Attention::Error))
    {
        return util::first_line(error, 200);
    }
    if let Some(tool) = status
        .tool
        .as_deref()
        .filter(|_| info.state == State::Working)
    {
        return tool.to_owned();
    }
    if info.state == State::Starting {
        return "starting pi".into();
    }
    if let Some(text) = status.last_text.as_deref() {
        return util::first_line(text, 200);
    }
    if let Some(prompt) = status.last_prompt.as_deref() {
        return format!("› {}", util::first_line(prompt, 200));
    }
    if !info.bridge {
        return "no status from pi (the daemon extension is not loaded in it)".into();
    }
    String::new()
}

/// How long ago the session last did something, or how long it ran.
pub fn age(info: &SessionInfo, now: u64) -> String {
    let at = if info.state.is_live() {
        info.last_activity_at
    } else {
        info.ended_at.unwrap_or(info.last_activity_at)
    };
    util::fmt_age(now.saturating_sub(at))
}

/// Attention first, then running sessions by recent activity, then ended ones by end time.
pub fn sort(sessions: &mut [SessionInfo]) {
    sessions.sort_by(|a, b| {
        let rank = |s: &SessionInfo| -> u8 {
            match (s.attention, s.state.is_live()) {
                (Some(Attention::Input), _) => 0,
                (Some(Attention::Error), _) => 1,
                (Some(Attention::Done), _) => 2,
                (None, true) => 3,
                (None, false) => 4,
            }
        };
        let recent = |s: &SessionInfo| {
            if s.state.is_live() {
                s.last_activity_at
            } else {
                s.ended_at.unwrap_or(s.created_at)
            }
        };
        rank(a).cmp(&rank(b)).then(recent(b).cmp(&recent(a)))
    });
}

/// The session to attach without a name: the one that wants attention, else the most recently
/// active running one.
pub fn default_target(sessions: &[SessionInfo]) -> Option<&SessionInfo> {
    let mut live: Vec<&SessionInfo> = sessions.iter().filter(|s| s.state.is_live()).collect();
    live.sort_by_key(|s| {
        (
            match s.attention {
                Some(Attention::Input) => 0,
                Some(Attention::Error) => 1,
                Some(Attention::Done) => 2,
                None => 3,
            },
            std::cmp::Reverse(s.last_activity_at),
        )
    });
    live.first().copied()
}

/// `~/src/app` or `~/src/app (worktree pi/fix)`.
pub fn place(info: &SessionInfo) -> String {
    let cwd = util::tilde(&info.cwd);
    match (&info.worktree, &info.status.git_branch) {
        (Some(branch), _) => format!("{cwd} ⎇ {branch}"),
        (None, Some(branch)) => format!("{cwd} ⎇ {branch}"),
        (None, None) => cwd,
    }
}

/// The badges of other extensions, joined.
pub fn badges(info: &SessionInfo) -> String {
    info.meta
        .values()
        .map(|m| m.text.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `claude-sonnet-5 · 42% ctx · $0.31`
pub fn usage(info: &SessionInfo) -> String {
    let status = &info.status;
    let mut parts = Vec::new();
    if let Some(model) = &status.model {
        parts.push(model.rsplit('/').next().unwrap_or(model).to_owned());
    }
    if let Some(thinking) = status.thinking.as_deref().filter(|t| *t != "off") {
        parts.push(thinking.to_owned());
    }
    if let Some(pct) = status.context_percent {
        parts.push(format!("{pct:.0}% ctx"));
    }
    if let Some(cost) = status.cost {
        let cost = util::fmt_cost(cost);
        if !cost.is_empty() {
            parts.push(cost);
        }
    }
    parts.join(" · ")
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
