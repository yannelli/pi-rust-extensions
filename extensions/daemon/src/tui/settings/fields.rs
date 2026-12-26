//! Each setting of `daemon.json` with its kind and help.

use serde_json::Value;

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Choice(&'static [&'static str]),
    Text,
    Number,
    /// Words separated by spaces, stored as a list.
    List,
    ReadOnly,
}

pub struct Setting {
    /// Dotted key in `daemon.json`.
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub help: &'static str,
}

pub const FIELDS: &[Setting] = &[
    Setting {
        key: "launcher",
        label: "Launcher",
        kind: Kind::Choice(&["auto", "systemd", "detach"]),
        help: "How the daemon starts. auto: the login service, else systemd-run with linger, else a detached process.",
    },
    Setting {
        key: "idleExitMinutes",
        label: "Exit when idle (min)",
        kind: Kind::Number,
        help: "The daemon exits after this many minutes without agents. 0 keeps it running.",
    },
    Setting {
        key: "idleStopMinutes",
        label: "Stop idle agents (min)",
        kind: Kind::Number,
        help: "Stops an agent that is idle and open in no terminal for this long. Opening it continues the conversation. Pinned agents stay. 0 never.",
    },
    Setting {
        key: "restart",
        label: "Restart failed pi",
        kind: Kind::Choice(&["never", "on-failure"]),
        help: "on-failure restarts pi with its conversation when it exits with an error, up to 5 times in 10 minutes.",
    },
    Setting {
        key: "detachKey",
        label: "Detach key",
        kind: Kind::Text,
        help: "The key that leaves an open agent running, besides ctrl+z on Linux and macOS: ctrl+ and a letter or one of \\ ] ^ _ (not c, d, h, i, j, m).",
    },
    Setting {
        key: "leftArrow",
        label: "← shows agents",
        kind: Kind::Bool,
        help: "The left arrow key on an empty prompt in pi opens the agents view. Applies to pi processes that start after the change.",
    },
    Setting {
        key: "sizePolicy",
        label: "Terminal size",
        kind: Kind::Choice(&["latest", "smallest"]),
        help: "With an agent open in several terminals: latest follows the one typed in last, smallest fits all of them.",
    },
    Setting {
        key: "notify.inPi",
        label: "Notices in pi",
        kind: Kind::Bool,
        help: "Shows a notice in open agents when another agent finishes, asks, or fails.",
    },
    Setting {
        key: "notify.terminal",
        label: "Terminal alerts",
        kind: Kind::Choice(&["auto", "osc", "bell", "off"]),
        help: "Alerts in terminals with an open agent: auto sends OSC 9 to terminals that show it (iTerm2, WezTerm, Ghostty, kitty, Windows Terminal).",
    },
    Setting {
        key: "notify.desktop",
        label: "Desktop notifications",
        kind: Kind::Bool,
        help: "The daemon shows desktop notifications with notify-send (Linux) or osascript (macOS).",
    },
    Setting {
        key: "statusLine",
        label: "Status in pi",
        kind: Kind::Bool,
        help: "Shows the background agents in pi's status line.",
    },
    Setting {
        key: "keepEnded",
        label: "Ended agents kept",
        kind: Kind::Number,
        help: "How many ended agents the list keeps.",
    },
    Setting {
        key: "piBin",
        label: "pi program",
        kind: Kind::Text,
        help: "The pi for new agents. Empty: $PI_BIN, the pi that runs this extension, or pi on PATH.",
    },
    Setting {
        key: "defaultArgs",
        label: "Default pi arguments",
        kind: Kind::List,
        help: "Arguments for every new agent, such as --model anthropic/claude-sonnet-5-6.",
    },
    Setting {
        key: "worktreeDir",
        label: "Worktree directory",
        kind: Kind::Text,
        help: "Where new git worktrees go. Empty: <repo>-worktrees next to the repository.",
    },
    Setting {
        key: "hooks",
        label: "Hooks",
        kind: Kind::ReadOnly,
        help: "Commands the daemon runs for events, with the event JSON on stdin. Edit them in the settings file.",
    },
];

/// The current value of a setting, defaults included.
pub fn value(config: &Config, key: &str) -> Value {
    let all = serde_json::to_value(config).unwrap_or_default();
    all.pointer(&format!("/{}", key.replace('.', "/")))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The value as the page shows it.
pub fn display(config: &Config, setting: &Setting) -> String {
    let value = value(config, setting.key);
    match (setting.kind, &value) {
        (Kind::Bool, Value::Bool(true)) => "on".into(),
        (Kind::Bool, _) => "off".into(),
        (Kind::List, Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(crate::util::shell_quote)
            .collect::<Vec<_>>()
            .join(" "),
        (Kind::ReadOnly, Value::Array(items)) => match items.len() {
            0 => "none".into(),
            1 => "1 hook".into(),
            n => format!("{n} hooks"),
        },
        (_, Value::String(text)) => text.clone(),
        (_, Value::Null) => String::new(),
        (_, other) => other.to_string(),
    }
}

/// The JSON for the text the user typed.
pub fn parse(setting: &Setting, text: &str) -> Result<Value, String> {
    let text = text.trim();
    match setting.kind {
        Kind::Number => text
            .parse::<u64>()
            .map(Value::from)
            .map_err(|_| format!("{} is a whole number", setting.label)),
        Kind::List => Ok(Value::Array(
            split_words(text).into_iter().map(Value::String).collect(),
        )),
        Kind::Text if text.is_empty() => Ok(Value::Null),
        Kind::Text if setting.key == "detachKey" => crate::term::DetachKey::parse(text)
            .map(|_| Value::String(text.to_owned()))
            .map_err(|err| format!("Detach key: {err}")),
        Kind::Text => Ok(Value::String(text.to_owned())),
        Kind::Bool | Kind::Choice(_) | Kind::ReadOnly => Err("not editable as text".into()),
    }
}

/// Splits like a shell: spaces separate words, quotes group them.
pub fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

#[cfg(test)]
#[path = "fields_tests.rs"]
mod tests;
