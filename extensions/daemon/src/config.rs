//! `<agentDir>/ext/daemon.json`: the user's daemon settings. Every field has a default, so an
//! empty or missing file is valid.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// How clients start the daemon: `auto`, `systemd`, or `detach`.
    pub launcher: Launcher,
    /// The pi program for new sessions. Default: `$PI_BIN`, the pi that runs this extension, or
    /// `pi` on `PATH`.
    pub pi_bin: Option<String>,
    /// Arguments added before the arguments of each new session.
    pub default_args: Vec<String>,
    /// The key that detaches an attached terminal, such as `ctrl+\` or `ctrl+]`.
    pub detach_key: String,
    /// Which attached client sets the terminal size: `latest` or `smallest`.
    pub size_policy: SizePolicy,
    /// Minutes without sessions or clients before an automatically started daemon exits; 0 never.
    pub idle_exit_minutes: u64,
    /// Minutes an idle session without clients keeps running before the daemon stops it; 0 never.
    /// `respawn` starts a stopped session again with its conversation.
    pub idle_stop_minutes: u64,
    /// Ended sessions kept in the list.
    pub keep_ended: usize,
    /// `never` or `on-failure`: restart pi when it exits with an error.
    pub restart: Restart,
    pub notify: Notify,
    pub hooks: Vec<Hook>,
    /// Parent directory of new git worktrees. Default: `<repo>-worktrees` next to the repository.
    pub worktree_dir: Option<String>,
    /// Shows the daemon item in pi's status line.
    pub status_line: bool,
    /// The left arrow key on an empty prompt opens the agents view.
    pub left_arrow: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            launcher: Launcher::Auto,
            pi_bin: None,
            default_args: Vec::new(),
            detach_key: "ctrl+\\".into(),
            size_policy: SizePolicy::Latest,
            idle_exit_minutes: 10,
            idle_stop_minutes: 0,
            keep_ended: 50,
            restart: Restart::Never,
            notify: Notify::default(),
            hooks: Vec::new(),
            worktree_dir: None,
            status_line: true,
            left_arrow: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Launcher {
    Auto,
    Systemd,
    Detach,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SizePolicy {
    Latest,
    Smallest,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Restart {
    Never,
    OnFailure,
}

/// Where attention events (done, needs input, error) are shown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Notify {
    /// A notice in the other pi sessions that are attached.
    pub in_pi: bool,
    /// `auto` (OSC 9 in terminals known to show it, else nothing), `osc`, `bell`, or `off`, written to
    /// attached terminals.
    pub terminal: TerminalNotify,
    /// Desktop notifications from the daemon (`notify-send` or `osascript`).
    pub desktop: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            in_pi: true,
            terminal: TerminalNotify::Auto,
            desktop: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalNotify {
    Auto,
    Osc,
    Bell,
    Off,
}

/// A command the daemon runs for events. The event JSON goes to its stdin, and `{id}`, `{name}`,
/// `{state}`, `{kind}`, `{summary}`, and `{cwd}` in arguments are replaced.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hook {
    /// Topics such as `attention`, `session.exited`, or `session.created`. Empty: `attention`.
    #[serde(default)]
    pub on: Vec<String>,
    pub command: Vec<String>,
    #[serde(default = "default_hook_timeout")]
    pub timeout_secs: u64,
}

fn default_hook_timeout() -> u64 {
    10
}

impl Config {
    /// The config at `path`, and a warning when the file is invalid (then the defaults apply).
    pub fn load(path: &Path) -> (Config, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) if text.trim().is_empty() => (Config::default(), None),
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(config) => match config.validate() {
                    Ok(()) => (config, None),
                    Err(err) => (
                        Config::default(),
                        Some(format!("{}: {err}", path.display())),
                    ),
                },
                Err(err) => (
                    Config::default(),
                    Some(format!("{}: {err}", path.display())),
                ),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Config::default(), None),
            Err(err) => (
                Config::default(),
                Some(format!("{}: {err}", path.display())),
            ),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        crate::term::DetachKey::parse(&self.detach_key)
            .map_err(|err| format!("detachKey: {err}"))?;
        for hook in &self.hooks {
            if hook.command.is_empty() {
                return Err("hooks: each hook needs a command".into());
            }
        }
        Ok(())
    }
}

/// The settings file as JSON, `{}` when it does not exist.
pub fn read_value(path: &Path) -> Result<serde_json::Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(serde_json::json!({})),
        Ok(text) => serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// Checks and writes the settings, keeping keys this version does not know.
pub fn write_value(path: &Path, value: &serde_json::Value) -> Result<Config, String> {
    let config: Config = serde_json::from_value(value.clone()).map_err(|err| err.to_string())?;
    config.validate()?;
    let mut text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    text.push('\n');
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    crate::paths::write_private(path, text.as_bytes()).map_err(|err| err.to_string())?;
    Ok(config)
}

/// Sets dotted `key` in a JSON object. `value` is JSON, else a string; empty removes the key.
pub fn set_path(root: &mut serde_json::Value, key: &str, value: &str) -> Result<(), String> {
    use serde_json::Value;
    let parsed = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned()));
    let parts: Vec<&str> = key.split('.').filter(|p| !p.is_empty()).collect();
    let Some((last, parents)) = parts.split_last() else {
        return Err("empty key".into());
    };
    if !root.is_object() {
        *root = serde_json::json!({});
    }
    let mut node = root;
    for part in parents {
        let map = node.as_object_mut().ok_or("not an object")?;
        let child = map
            .entry((*part).to_owned())
            .or_insert_with(|| serde_json::json!({}));
        if !child.is_object() {
            *child = serde_json::json!({});
        }
        node = child;
    }
    let map = node.as_object_mut().ok_or("not an object")?;
    if value.is_empty() {
        map.remove(*last);
    } else {
        map.insert((*last).to_owned(), parsed);
    }
    Ok(())
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
