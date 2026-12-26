//! What the text in the input of the agents view means: a setting for new agents, or a prompt.

use super::{Target, Worktree};
use crate::tui::settings::fields::split_words;

/// A `/command` that sets something for the agents started from this view.
pub struct Command {
    pub name: &'static str,
    pub usage: &'static str,
    pub help: &'static str,
}

pub const COMMANDS: [Command; 4] = [
    Command {
        name: "/cwd",
        usage: "DIR",
        help: "Directory of new agents",
    },
    Command {
        name: "/model",
        usage: "[provider/id]",
        help: "Model of new agents; empty for pi's default",
    },
    Command {
        name: "/worktree",
        usage: "[BRANCH|off]",
        help: "Give each new agent its own git worktree",
    },
    Command {
        name: "/args",
        usage: "[ARGS]",
        help: "pi arguments of new agents",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// `/cwd DIR`
    Cwd(String),
    /// Another setting, already applied to the target, with the message to show.
    Set(String),
    /// A first prompt. `@DIR` before it names the directory.
    Prompt {
        dir: Option<String>,
        text: String,
    },
    Bad(String),
}

/// The commands that complete `text`, while it is only the start of a command name.
pub fn matching(text: &str) -> Vec<&'static Command> {
    if !text.starts_with('/') || text.contains(char::is_whitespace) {
        return Vec::new();
    }
    COMMANDS
        .iter()
        .filter(|command| command.name.starts_with(text))
        .collect()
}

pub fn read(text: &str, target: &mut Target) -> Line {
    let text = text.trim();
    let (word, rest) = match text.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim()),
        None => (text, ""),
    };
    match word {
        "/cwd" if rest.is_empty() => Line::Bad("/cwd needs a directory".into()),
        "/cwd" => Line::Cwd(rest.to_owned()),
        "/model" => {
            target.model = Some(rest.to_owned()).filter(|m| !m.is_empty());
            Line::Set(match &target.model {
                Some(model) => format!("new agents use {model}"),
                None => "new agents use pi's default model".into(),
            })
        }
        "/worktree" => {
            target.worktree = match (rest, &target.worktree) {
                ("off", _) => Worktree::Off,
                ("", Worktree::Off) | ("on", _) => Worktree::Auto,
                ("", _) => Worktree::Off,
                (branch, _) => Worktree::Branch(branch.to_owned()),
            };
            Line::Set(match &target.worktree {
                Worktree::Off => "new agents run in the directory itself".into(),
                Worktree::Auto => "each new agent gets its own git worktree".into(),
                Worktree::Branch(branch) => format!("new agents run in a worktree on {branch}"),
            })
        }
        "/args" => {
            target.args = split_words(rest);
            Line::Set(if target.args.is_empty() {
                "new agents get no extra arguments".into()
            } else {
                format!("new agents get {rest}")
            })
        }
        word if word.len() > 1 && word.starts_with('@') && !rest.is_empty() => Line::Prompt {
            dir: Some(word[1..].to_owned()),
            text: rest.to_owned(),
        },
        _ => Line::Prompt {
            dir: None,
            text: text.to_owned(),
        },
    }
}
