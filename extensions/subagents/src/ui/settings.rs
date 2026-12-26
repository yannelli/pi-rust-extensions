//! The config keys as settings: their groups, kinds, defaults, and help, reading and writing them
//! in the global or project file, and applying a change to the running session. The Settings tab
//! of `/agents` and the text commands `/agents settings|set|reset` share them.

use std::path::{Path, PathBuf};

use pi_ext_sdk::prelude::*;
use serde_json::{Map, Value};

use crate::app::App;
use crate::config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Features,
    Display,
    Limits,
    Agents,
    Packages,
    Advanced,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Features => "Features",
            Group::Display => "Display",
            Group::Limits => "Limits",
            Group::Agents => "Agents and models",
            Group::Packages => "Packages",
            Group::Advanced => "Advanced",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Choice(&'static [&'static str]),
    Number { min: u64, max: u64 },
    List,
}

#[derive(Debug, Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub kind: Kind,
    /// The value shown when no file sets the key.
    pub default: &'static str,
    pub help: &'static str,
}

const fn s(
    key: &'static str,
    label: &'static str,
    group: Group,
    kind: Kind,
    default: &'static str,
    help: &'static str,
) -> Setting {
    Setting {
        key,
        label,
        group,
        kind,
        default,
        help,
    }
}

const ON_OFF: Kind = Kind::Bool;
const fn n(min: u64, max: u64) -> Kind {
    Kind::Number { min, max }
}

pub const SETTINGS: &[Setting] = &[
    s(
        "workflows",
        "Workflows",
        Group::Features,
        Kind::Choice(&["auto", "on", "off"]),
        "auto",
        "The subagent_workflow tool. auto turns it off when another extension has a workflow tool.",
    ),
    s(
        "scheduling",
        "Schedules",
        Group::Features,
        ON_OFF,
        "true",
        "The schedule option of the subagent tool and the timers that start scheduled runs.",
    ),
    s(
        "worktrees",
        "Worktrees",
        Group::Features,
        ON_OFF,
        "true",
        "Runs in git worktrees on their own branch. Off removes the option from the tool.",
    ),
    s(
        "mentions",
        "@ mentions",
        Group::Features,
        Kind::Choice(&["model", "direct", "off"]),
        "model",
        "@agent and @handle prompts. model rewrites the text with the conversation, direct sends it as typed.",
    ),
    s(
        "messaging",
        "Agent messages",
        Group::Features,
        ON_OFF,
        "true",
        "The agent_message tool between the parent and its runs. Steering works either way.",
    ),
    s(
        "blockMainSpawn",
        "Block main agent",
        Group::Features,
        ON_OFF,
        "false",
        "The main session's model cannot start runs; you still can with @ mentions and commands.",
    ),
    s(
        "asyncByDefault",
        "Background by default",
        Group::Features,
        ON_OFF,
        "false",
        "Calls without async run in the background.",
    ),
    s(
        "widget",
        "Status bar",
        Group::Display,
        Kind::Choice(&["background", "all", "off"]),
        "background",
        "Runs above the editor: background runs only, all runs, or none.",
    ),
    s(
        "fleet",
        "Fleet roster",
        Group::Display,
        ON_OFF,
        "true",
        "The roster of agents below the editor (alt+a focuses it).",
    ),
    s(
        "markdown",
        "Observer Markdown",
        Group::Display,
        Kind::Choice(&["assistant", "all", "off"]),
        "assistant",
        "What the observer renders as Markdown. m switches it in the observer.",
    ),
    s(
        "showCost",
        "Show cost",
        Group::Display,
        ON_OFF,
        "false",
        "Cost in the status bar and fleet.",
    ),
    s(
        "showModel",
        "Show model",
        Group::Display,
        ON_OFF,
        "false",
        "Model and thinking level in the status bar and fleet.",
    ),
    s(
        "batchMs",
        "Notice batch (ms)",
        Group::Display,
        n(0, 60_000),
        "1500",
        "Background results that end this close together arrive as one message.",
    ),
    s(
        "maxBackground",
        "Background limit",
        Group::Limits,
        n(1, 100),
        "10",
        "Background runs at once per session; more wait in the queue.",
    ),
    s(
        "maxForeground",
        "Foreground limit",
        Group::Limits,
        n(1, 50),
        "4",
        "Foreground runs at once; more wait in the queue.",
    ),
    s(
        "maxTasks",
        "Tasks per call",
        Group::Limits,
        n(1, 100),
        "8",
        "Tasks one call may start.",
    ),
    s(
        "defaultMaxTurns",
        "Default turn limit",
        Group::Limits,
        n(0, 1000),
        "0",
        "0 means no turn limit. Tool calls have no separate limit.",
    ),
    s(
        "graceTurns",
        "Grace turns",
        Group::Limits,
        n(0, 20),
        "2",
        "Turns after the wrap-up warning before the hard stop.",
    ),
    s(
        "maxChildren",
        "Children per agent",
        Group::Limits,
        n(0, 1000),
        "10",
        "Subagents one delegating agent may start; 0 is no limit.",
    ),
    s(
        "maxDepth",
        "Nesting depth",
        Group::Limits,
        n(1, 10),
        "2",
        "How deep subagents may nest.",
    ),
    s(
        "headlessWaitMinutes",
        "Print mode wait (min)",
        Group::Limits,
        n(0, 1440),
        "0",
        "How long pi -p waits for background runs; 0 waits until they end.",
    ),
    s(
        "unknownAgent",
        "Unknown agents",
        Group::Agents,
        Kind::Choice(&["fallback", "fail"]),
        "fallback",
        "An unknown, disabled, or ambiguous agent type runs general-purpose, or fails.",
    ),
    s(
        "modelScope",
        "Model scope",
        Group::Agents,
        Kind::List,
        "",
        "Allowed provider/id patterns, such as anthropic/*. Empty allows every model.",
    ),
    s(
        "disabledAgents",
        "Disabled agents",
        Group::Agents,
        Kind::List,
        "",
        "Agents that cannot run.",
    ),
    s(
        "cacheRetention",
        "Cache retention",
        Group::Agents,
        Kind::Choice(&["inherit", "short", "long"]),
        "inherit",
        "Prompt cache retention of the children.",
    ),
    s(
        "toolSpec",
        "Tool schema",
        Group::Agents,
        Kind::Choice(&["compact", "full"]),
        "compact",
        "compact keeps the tool schema short; full describes every field.",
    ),
    s(
        "advertise",
        "Prompt section",
        Group::Agents,
        ON_OFF,
        "true",
        "The list of agents in the system prompt.",
    ),
    s(
        "packageAgents",
        "Package agents",
        Group::Packages,
        ON_OFF,
        "true",
        "Agents from installed pi packages.",
    ),
    s(
        "packageWorkflows",
        "Package workflows",
        Group::Packages,
        ON_OFF,
        "true",
        "Workflows from installed pi packages.",
    ),
    s(
        "packageAllow",
        "Package allowlist",
        Group::Packages,
        Kind::List,
        "",
        "package or package/name patterns; empty allows all.",
    ),
    s(
        "workflowDocs",
        "Workflow docs",
        Group::Advanced,
        Kind::Choice(&["inline", "skill", "deferred"]),
        "inline",
        "Where the script reference goes: the tool description, a skill, or a deferred entry.",
    ),
    s(
        "transcripts",
        "Transcripts",
        Group::Advanced,
        Kind::Choice(&["auto", "project"]),
        "auto",
        "project also copies finished sessions to .pi/ext/subagents/transcripts.",
    ),
    s(
        "maxRecentRuns",
        "Finished runs kept",
        Group::Advanced,
        n(1, 500),
        "20",
        "Finished runs in /agents runs and status.",
    ),
];

pub fn find(key: &str) -> Option<&'static Setting> {
    let wanted = key.trim().to_ascii_lowercase();
    SETTINGS
        .iter()
        .find(|s| s.key.to_ascii_lowercase() == wanted || s.label.to_ascii_lowercase() == wanted)
}

/// Which file to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Project => "project",
        }
    }
}

/// The two config files and what they hold.
#[derive(Debug, Clone, Default)]
pub struct Files {
    pub global: PathBuf,
    /// `None` in an untrusted project, whose file does not load.
    pub project: Option<PathBuf>,
    pub global_map: Map<String, Value>,
    pub project_map: Map<String, Value>,
}

impl Files {
    pub fn load(agent_dir: &Path, project_dir: &Path, trusted: bool) -> Files {
        let global = config::global_file(agent_dir);
        let project = trusted.then(|| config::project_file(project_dir));
        let mut files = Files {
            global,
            project,
            ..Files::default()
        };
        files.reload();
        files
    }

    pub fn reload(&mut self) {
        self.global_map = config::read(&self.global);
        self.project_map = self
            .project
            .as_deref()
            .map(config::read)
            .unwrap_or_default();
    }

    pub fn path(&self, scope: Scope) -> Option<&Path> {
        match scope {
            Scope::Global => Some(&self.global),
            Scope::Project => self.project.as_deref(),
        }
    }

    /// The value in effect, and where it comes from (`None` for the default).
    pub fn effective(&self, setting: &Setting) -> (Option<&Value>, Option<Scope>) {
        if let Some(value) = self.project_map.get(setting.key) {
            return (Some(value), Some(Scope::Project));
        }
        match self.global_map.get(setting.key) {
            Some(value) => (Some(value), Some(Scope::Global)),
            None if setting.key == "maxForeground" => {
                let legacy = self
                    .project_map
                    .get("maxParallel")
                    .or_else(|| self.global_map.get("maxParallel"));
                (legacy, legacy.map(|_| Scope::Global))
            }
            None => (None, None),
        }
    }

    /// The effective value as the settings show it.
    pub fn shown(&self, setting: &Setting) -> String {
        display(setting, self.effective(setting).0)
    }

    pub fn write(
        &mut self,
        scope: Scope,
        setting: &Setting,
        value: Option<Value>,
    ) -> Result<PathBuf, String> {
        let path = self
            .path(scope)
            .ok_or("The project is not trusted, so its settings do not load.")?
            .to_owned();
        config::write_key(&path, setting.key, value)
            .map_err(|err| format!("Cannot write {}: {err}", path.display()))?;
        self.reload();
        Ok(path)
    }
}

/// A value as the settings show it: `on`/`off` for booleans, lists joined.
pub fn display(setting: &Setting, value: Option<&Value>) -> String {
    match value {
        None if setting.default.is_empty() => "none".into(),
        None => display(setting, Some(&parse_default(setting))),
        Some(Value::Bool(true)) => "on".into(),
        Some(Value::Bool(false)) => "off".into(),
        Some(Value::Array(items)) if items.is_empty() => "none".into(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn parse_default(setting: &Setting) -> Value {
    match setting.kind {
        Kind::Bool => Value::Bool(setting.default == "true"),
        Kind::Number { .. } => Value::from(setting.default.parse::<u64>().unwrap_or(0)),
        _ => Value::String(setting.default.to_owned()),
    }
}

/// The value to write for `raw`, or `None` to remove the key and use the default.
pub fn parse(setting: &Setting, raw: &str) -> Result<Option<Value>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "default" || (setting.key == "workflows" && raw == "auto") {
        return Ok(None);
    }
    Ok(Some(match setting.kind {
        Kind::Bool => match raw.to_ascii_lowercase().as_str() {
            "true" | "on" | "yes" | "1" => Value::Bool(true),
            "false" | "off" | "no" | "0" => Value::Bool(false),
            _ => return Err(format!("{}: use on or off.", setting.label)),
        },
        Kind::Choice(_) if setting.key == "workflows" => match raw {
            "on" | "true" => Value::Bool(true),
            "off" | "false" => Value::Bool(false),
            _ => return Err("Workflows: use auto, on, or off.".into()),
        },
        Kind::Choice(options) if options.contains(&raw) => Value::String(raw.to_owned()),
        Kind::Choice(options) => {
            return Err(format!("{}: use {}.", setting.label, options.join(", ")));
        }
        Kind::Number { min, max } => {
            let n = raw
                .parse::<u64>()
                .map_err(|_| format!("{}: use a whole number.", setting.label))?;
            if n < min || n > max {
                return Err(format!("{}: use {min} to {max}.", setting.label));
            }
            Value::from(n)
        }
        Kind::List => Value::Array(
            raw.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty() && *item != "none")
                .map(|item| Value::String(item.to_owned()))
                .collect(),
        ),
    }))
}

/// The next value of a toggle or choice; `step` is 1 or -1. Numbers move by `step`.
pub fn step(setting: &Setting, files: &Files, step: i64) -> Option<Option<Value>> {
    let current = files.shown(setting);
    match setting.kind {
        Kind::Bool => Some(Some(Value::Bool(current != "on"))),
        Kind::Choice(options) => {
            let at = options.iter().position(|o| *o == current).unwrap_or(0) as i64;
            let next = options[(at + step).rem_euclid(options.len() as i64) as usize];
            parse(setting, next).ok()
        }
        Kind::Number { min, max } => {
            let now = current.parse::<i64>().unwrap_or(min as i64);
            let next = (now + step).clamp(min as i64, max as i64) as u64;
            Some(Some(Value::from(next)))
        }
        Kind::List => None,
    }
}

/// Settings whose change needs the tools registered again, or turned on or off.
pub fn changes_tools(key: &str) -> bool {
    matches!(
        key,
        "workflows"
            | "workflowDocs"
            | "scheduling"
            | "worktrees"
            | "toolSpec"
            | "blockMainSpawn"
            | "messaging"
    )
}

/// Applies a changed setting to the running session: registers the tools again with the new
/// schema, and turns the workflow and message tools on or off.
pub async fn apply(app: &App, host: &Host, key: &str) {
    if changes_tools(key) {
        crate::register_tools(app, host).await;
        let config = app.config(host);
        let workflows = crate::workflow::enabled(app, host).await;
        if config.messaging {
            let _ = crate::messaging::register(app, host).await;
        }
        let wanted = [
            (crate::workflow::TOOL, workflows),
            (crate::messaging::TOOL, config.messaging),
        ];
        if let Ok(mut active) = host.active_tools().await {
            let before = active.clone();
            for (tool, on) in wanted {
                let has = active.iter().any(|t| t == tool);
                if on && !has {
                    active.push(tool.to_owned());
                } else if !on && has {
                    active.retain(|t| t != tool);
                }
            }
            if active != before
                && let Err(err) = host.set_active_tools(&active).await
            {
                pi_ext_sdk::warn!(
                    "subagents: cannot change the active tools: {}",
                    err.message()
                );
            }
        }
    }
    app.start_widget(host);
    let _ = app.draw_widget(host).await;
}

/// The settings as text, grouped, for clients without a TUI.
pub fn text(files: &Files) -> String {
    let mut out = Vec::new();
    let mut group = None;
    for setting in SETTINGS {
        if group != Some(setting.group) {
            group = Some(setting.group);
            out.push(format!("\n{}", setting.group.label()));
        }
        let (_, scope) = files.effective(setting);
        let source = scope.map_or(String::new(), |scope| format!(" ({})", scope.label()));
        out.push(format!(
            "- {} `{}`: {}{source}",
            setting.label,
            setting.key,
            files.shown(setting)
        ));
    }
    format!(
        "Subagent settings{}\nChange one with /agents set <key> <value> [--project], or /agents reset <key>.",
        out.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Files {
        Files::default()
    }

    #[test]
    fn values_parse_by_kind() {
        let find = |key: &str| super::find(key).unwrap();
        assert_eq!(
            parse(find("fleet"), "off").unwrap(),
            Some(Value::Bool(false))
        );
        assert!(parse(find("fleet"), "maybe").is_err());
        assert_eq!(
            parse(find("widget"), "all").unwrap(),
            Some(Value::String("all".into()))
        );
        assert!(parse(find("widget"), "loud").is_err());
        assert_eq!(parse(find("maxDepth"), "3").unwrap(), Some(Value::from(3)));
        assert!(parse(find("maxDepth"), "0").is_err(), "below the minimum");
        assert!(parse(find("maxDepth"), "-1").is_err());
        assert_eq!(
            parse(find("modelScope"), "anthropic/*, openai/*").unwrap(),
            Some(serde_json::json!(["anthropic/*", "openai/*"]))
        );
        assert_eq!(parse(find("workflows"), "auto").unwrap(), None);
        assert_eq!(
            parse(find("workflows"), "off").unwrap(),
            Some(Value::Bool(false))
        );
        assert_eq!(parse(find("graceTurns"), "").unwrap(), None);
        assert_eq!(super::find("Status bar").map(|s| s.key), Some("widget"));
    }

    #[test]
    fn every_key_parses_its_own_default_and_reads_back() {
        for setting in SETTINGS {
            assert!(
                setting.label.split_whitespace().count() <= 5,
                "{}",
                setting.label
            );
            assert!(!setting.help.is_empty(), "{}", setting.key);
            let parsed =
                parse(setting, setting.default).unwrap_or_else(|e| panic!("{}: {e}", setting.key));
            let mut map = Map::new();
            if let Some(value) = parsed {
                map.insert(setting.key.into(), value);
            }
            config::from_map(&map);
        }
    }

    #[test]
    fn steps_cycle_choices_and_toggle_booleans() {
        let f = files();
        let widget = super::find("widget").unwrap();
        assert_eq!(step(widget, &f, 1), Some(Some(Value::String("all".into()))));
        assert_eq!(
            step(widget, &f, -1),
            Some(Some(Value::String("off".into())))
        );
        assert_eq!(
            step(super::find("fleet").unwrap(), &f, 1),
            Some(Some(Value::Bool(false)))
        );
        let workflows = super::find("workflows").unwrap();
        assert_eq!(
            step(workflows, &f, 1),
            Some(Some(Value::Bool(true))),
            "auto → on"
        );
        assert_eq!(
            step(super::find("graceTurns").unwrap(), &f, 1),
            Some(Some(Value::from(3)))
        );
        assert_eq!(
            step(super::find("maxDepth").unwrap(), &f, -5),
            Some(Some(Value::from(1))),
            "clamped"
        );
        assert_eq!(step(super::find("modelScope").unwrap(), &f, 1), None);
    }

    #[test]
    fn writes_go_to_the_chosen_file_and_project_wins() {
        let root = std::env::temp_dir().join(format!("subagents-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (agent, project) = (root.join("agent"), root.join("work/.pi"));
        std::fs::create_dir_all(&project).unwrap();
        let mut f = Files::load(&agent, &project, true);
        let fleet = super::find("fleet").unwrap();
        f.write(Scope::Global, fleet, Some(Value::Bool(false)))
            .unwrap();
        assert_eq!(f.effective(fleet).1, Some(Scope::Global));
        f.write(Scope::Project, fleet, Some(Value::Bool(true)))
            .unwrap();
        assert_eq!(
            (f.shown(fleet), f.effective(fleet).1),
            ("on".into(), Some(Scope::Project))
        );
        f.write(Scope::Project, fleet, None).unwrap();
        assert_eq!(f.shown(fleet), "off");
        assert!(
            text(&f).contains("- Fleet roster `fleet`: off (global)"),
            "{}",
            text(&f)
        );
        let untrusted = Files::load(&agent, &project, false);
        assert!(
            untrusted
                .clone()
                .write(Scope::Project, fleet, None)
                .is_err()
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
