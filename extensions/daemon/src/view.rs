//! How sessions look in the CLI, the agents view, and the panel in pi.

use pi_ext_sdk::style::Color;

use crate::proto::{Attention, SessionInfo, State};
use crate::util;

/// Frames of a working session's mark.
pub const SPINNER: [&str; 10] = ["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];

/// `✻` while pi runs, animated while it works; `∙` once its process ended.
pub fn state_glyph(info: &SessionInfo, frame: usize) -> &'static str {
    match info.state {
        State::Working | State::Starting => SPINNER[frame % SPINNER.len()],
        State::Idle | State::Asking => "✻",
        State::Exited | State::Failed | State::Stopped | State::Lost => "∙",
    }
}

pub fn state_color(info: &SessionInfo) -> Color {
    match (info.attention, info.state) {
        (Some(Attention::Error), _) | (_, State::Failed) => Color::Red,
        (Some(Attention::Input), _) | (_, State::Asking) => Color::Yellow,
        (Some(Attention::Done), _) => Color::Green,
        (_, State::Working | State::Starting) => Color::Cyan,
        _ => Color::Gray,
    }
}

/// What a session needs from the user, in the order of the agents view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Pinned,
    NeedsInput,
    Working,
    Completed,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::Pinned,
        Group::NeedsInput,
        Group::Working,
        Group::Completed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Pinned => "Pinned",
            Group::NeedsInput => "Needs input",
            Group::Working => "Working",
            Group::Completed => "Completed",
        }
    }
}

/// The group by state; `Pinned` only in [`group`].
pub fn state_group(info: &SessionInfo) -> Group {
    match (info.attention, info.state) {
        (_, State::Working | State::Starting) => Group::Working,
        (_, State::Asking) => Group::NeedsInput,
        (Some(Attention::Input | Attention::Error), State::Idle) => Group::NeedsInput,
        _ => Group::Completed,
    }
}

pub fn group(info: &SessionInfo) -> Group {
    if info.pinned {
        Group::Pinned
    } else {
        state_group(info)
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
    let prompt = || {
        let prompt = status.last_prompt.as_deref()?;
        Some(format!("› {}", util::first_line(prompt, 200)))
    };
    let text = || Some(util::first_line(status.last_text.as_deref()?, 200));
    let line = match info.state {
        State::Starting => Some("starting pi".into()),
        State::Working => status.tool.clone().or_else(prompt).or_else(text),
        State::Asking => status.tool.clone().or_else(text),
        State::Idle => status
            .error
            .as_deref()
            .filter(|_| info.attention == Some(Attention::Error))
            .map(|error| util::first_line(error, 200))
            .or_else(text)
            .or_else(prompt),
        State::Exited | State::Stopped => text().or_else(|| info.exit_reason.clone()),
        State::Failed | State::Lost => {
            let reason = info.exit_reason.clone().unwrap_or_default();
            Some(match text() {
                Some(text) if !reason.is_empty() => format!("{reason} · {text}"),
                Some(text) => text,
                None => reason,
            })
        }
    };
    match line {
        Some(line) => line,
        None if info.state.is_live() && !info.bridge => {
            "no status: this pi has no daemon extension".into()
        }
        None => String::new(),
    }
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

/// By group, then sessions with news, running ones, and ended ones, each by recent activity.
pub fn sort(sessions: &mut [SessionInfo]) {
    sessions.sort_by_cached_key(|s| {
        let rank = match (s.attention, s.state.is_live()) {
            (Some(_), _) => 0,
            (None, true) => 1,
            (None, false) => 2,
        };
        let recent = if s.state.is_live() {
            s.last_activity_at
        } else {
            s.ended_at.unwrap_or(s.created_at)
        };
        (group(s), rank, std::cmp::Reverse(recent))
    });
}

/// `1 needs input · 2 working · 3 completed`, without the zeros.
pub fn counts<'a>(sessions: impl Iterator<Item = &'a SessionInfo>) -> Vec<(Group, usize)> {
    let mut counts = [
        (Group::NeedsInput, 0),
        (Group::Working, 0),
        (Group::Completed, 0),
    ];
    for session in sessions {
        let group = state_group(session);
        if let Some(count) = counts.iter_mut().find(|(g, _)| *g == group) {
            count.1 += 1;
        }
    }
    counts.into_iter().filter(|(_, n)| *n > 0).collect()
}

/// A short session name from the words of a prompt, such as `fix-failing-tests-auth`.
pub fn name_for(prompt: &str) -> Option<String> {
    const FILLERS: &[&str] = &[
        "a", "an", "and", "are", "at", "can", "could", "for", "i", "in", "is", "it", "me", "my",
        "of", "on", "our", "please", "so", "that", "the", "then", "this", "to", "we", "with",
        "you",
    ];
    const LONGEST: usize = 28;
    let mut name = String::new();
    let words = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| !FILLERS.contains(&w.as_str()));
    for word in words.take(4) {
        if !name.is_empty() && name.chars().count() + 1 + word.chars().count() > LONGEST {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(&word);
    }
    let name: String = name.chars().take(LONGEST).collect();
    (!name.is_empty()).then_some(name)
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
