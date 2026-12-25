//! `<agentDir>/ext/subagents.json` and `<cwd>/.pi/ext/subagents.json`; project keys win.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Which runs the status bar above the editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetMode {
    All,
    Background,
    Off,
}

/// How `@name text` in the editor reaches an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mentions {
    /// The session model turns the text into a self-contained task, off screen.
    Model,
    /// The text goes to the agent as written.
    Direct,
    Off,
}

/// What the observer renders as Markdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownMode {
    Off,
    Assistant,
    All,
}

/// Where the workflow script reference goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowDocs {
    /// In the tool description.
    Inline,
    /// A skill file that the tool description points to.
    Skill,
    /// A deferred context entry that `tool_search` finds.
    Deferred,
}

/// An unknown, disabled, or ambiguous agent type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownAgent {
    Fallback,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transcripts {
    /// Child sessions stay in the run directories, which expire after 14 days.
    Auto,
    /// Each finished run's session is also copied into `.pi/ext/subagents/transcripts`.
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSpecMode {
    Compact,
    Full,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub async_by_default: bool,
    /// Background runs at once in one session; more wait in the queue.
    pub max_background: usize,
    /// Foreground runs at once in this process; more wait in the queue.
    pub max_foreground: usize,
    pub max_tasks: usize,
    pub max_recent_runs: usize,
    pub widget: WidgetMode,
    pub fleet: bool,
    pub show_cost: bool,
    pub show_model: bool,
    pub markdown: MarkdownMode,
    pub advertise: bool,
    pub pi_bin: Option<String>,
    pub extra_args: Vec<String>,
    pub messaging: bool,
    /// The main session's model cannot start runs; `@` mentions and commands still can.
    pub block_main_spawn: bool,
    pub tool_spec: ToolSpecMode,
    /// Turn cap for agents without `maxTurns`; 0 is none.
    pub default_max_turns: u32,
    /// Turns after the wrap-up warning before the hard stop.
    pub grace_turns: u32,
    /// Children one agent may start; 0 is unbounded.
    pub max_children: u32,
    pub max_depth: u32,
    pub mentions: Mentions,
    /// `None` turns workflows on unless another extension has a `workflow` tool.
    pub workflows: Option<bool>,
    pub workflow_docs: WorkflowDocs,
    pub scheduling: bool,
    pub worktrees: bool,
    pub unknown_agent: UnknownAgent,
    /// Allowed `provider/id` patterns (`*` wildcards, `scoped` for pi's scoped models); empty is
    /// no limit.
    pub model_scope: Vec<String>,
    /// `inherit`, `short`, or `long`.
    pub cache_retention: String,
    pub transcripts: Transcripts,
    /// How long print mode waits for background runs before it ends; 0 waits without a limit.
    pub headless_wait_minutes: u64,
    pub package_agents: bool,
    pub package_workflows: bool,
    /// `package/agent` patterns; empty allows all.
    pub package_allow: Vec<String>,
    pub disabled_agents: Vec<String>,
    /// Merges completion notices that arrive within this window.
    pub batch_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            async_by_default: false,
            max_background: 10,
            max_foreground: 4,
            max_tasks: 8,
            max_recent_runs: 20,
            widget: WidgetMode::Background,
            fleet: true,
            show_cost: false,
            show_model: false,
            markdown: MarkdownMode::Assistant,
            advertise: true,
            pi_bin: None,
            extra_args: Vec::new(),
            messaging: true,
            block_main_spawn: false,
            tool_spec: ToolSpecMode::Compact,
            default_max_turns: 0,
            grace_turns: 2,
            max_children: 10,
            max_depth: 2,
            mentions: Mentions::Model,
            workflows: None,
            workflow_docs: WorkflowDocs::Inline,
            scheduling: true,
            worktrees: true,
            unknown_agent: UnknownAgent::Fallback,
            model_scope: Vec::new(),
            cache_retention: "inherit".into(),
            transcripts: Transcripts::Auto,
            headless_wait_minutes: 0,
            package_agents: true,
            package_workflows: true,
            package_allow: Vec::new(),
            disabled_agents: Vec::new(),
            batch_ms: 1500,
        }
    }
}

/// Keys that start processes; the project file sets them only in a trusted project.
pub const TRUSTED_KEYS: [&str; 2] = ["piBin", "extraArgs"];

pub struct Loaded {
    pub config: Config,
    /// Project keys skipped because the project is not trusted.
    pub ignored: Vec<String>,
}

pub fn global_file(agent_dir: &Path) -> PathBuf {
    agent_dir.join("ext").join("subagents.json")
}

pub fn project_file(project_dir: &Path) -> PathBuf {
    pi_ext_sdk::paths::project_path(project_dir, "ext/subagents.json")
}

pub fn load(agent_dir: &Path, project_dir: &Path, trusted: bool) -> Loaded {
    let mut merged = read(&global_file(agent_dir));
    let mut ignored = Vec::new();
    for (key, value) in read(&project_file(project_dir)) {
        if !trusted && TRUSTED_KEYS.contains(&key.as_str()) {
            ignored.push(key);
            continue;
        }
        merged.insert(key, value);
    }
    Loaded {
        config: from_map(&merged),
        ignored,
    }
}

pub fn read(path: &Path) -> Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => {
            pi_ext_sdk::warn!("ignoring {}: not a JSON object", path.display());
            Map::new()
        }
    }
}

/// Sets (`Some`) or removes (`None`) one key of a config file, keeping the other keys.
pub fn write_key(path: &Path, key: &str, value: Option<Value>) -> std::io::Result<()> {
    let mut map = read(path);
    match value {
        Some(value) => drop(map.insert(key.to_owned(), value)),
        None => drop(map.remove(key)),
    }
    let text = serde_json::to_string_pretty(&Value::Object(map))?;
    crate::registry::write_atomic(path, &format!("{text}\n"))
}

pub fn from_map(map: &Map<String, Value>) -> Config {
    let d = Config::default();
    let bool_of =
        |key: &str, default: bool| map.get(key).and_then(Value::as_bool).unwrap_or(default);
    let count = |key: &str, default: usize| {
        map.get(key)
            .and_then(Value::as_u64)
            .map_or(default, |n| (n as usize).max(1))
    };
    let number = |key: &str, default: u64| map.get(key).and_then(Value::as_u64).unwrap_or(default);
    let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::trim);
    let list = |key: &str| strings(map.get(key));
    let foreground = map
        .get("maxForeground")
        .or_else(|| map.get("maxParallel"))
        .and_then(Value::as_u64)
        .map_or(d.max_foreground, |n| (n as usize).max(1));
    Config {
        async_by_default: bool_of("asyncByDefault", d.async_by_default),
        max_background: count("maxBackground", d.max_background),
        max_foreground: foreground,
        max_tasks: count("maxTasks", d.max_tasks),
        max_recent_runs: count("maxRecentRuns", d.max_recent_runs),
        widget: match map.get("widget") {
            Some(Value::Bool(false)) => WidgetMode::Off,
            Some(Value::String(mode)) => match mode.as_str() {
                "all" => WidgetMode::All,
                "off" | "none" => WidgetMode::Off,
                _ => WidgetMode::Background,
            },
            _ => d.widget,
        },
        fleet: bool_of("fleet", d.fleet),
        show_cost: bool_of("showCost", d.show_cost),
        show_model: bool_of("showModel", d.show_model),
        markdown: match text("markdown") {
            Some("off") => MarkdownMode::Off,
            Some("all") => MarkdownMode::All,
            _ => d.markdown,
        },
        advertise: bool_of("advertise", d.advertise),
        messaging: bool_of("messaging", d.messaging),
        pi_bin: text("piBin").filter(|p| !p.is_empty()).map(str::to_owned),
        extra_args: list("extraArgs"),
        block_main_spawn: bool_of("blockMainSpawn", d.block_main_spawn),
        tool_spec: match text("toolSpec") {
            Some("full") => ToolSpecMode::Full,
            _ => d.tool_spec,
        },
        default_max_turns: number("defaultMaxTurns", 0) as u32,
        grace_turns: number("graceTurns", u64::from(d.grace_turns)) as u32,
        max_children: number("maxChildren", u64::from(d.max_children)) as u32,
        max_depth: number("maxDepth", u64::from(d.max_depth)) as u32,
        mentions: match text("mentions") {
            Some("direct") => Mentions::Direct,
            Some("off") => Mentions::Off,
            _ => d.mentions,
        },
        workflows: match map.get("workflows") {
            Some(Value::Bool(on)) => Some(*on),
            _ => None,
        },
        workflow_docs: match text("workflowDocs") {
            Some("skill") => WorkflowDocs::Skill,
            Some("deferred") => WorkflowDocs::Deferred,
            _ => d.workflow_docs,
        },
        scheduling: bool_of("scheduling", d.scheduling),
        worktrees: bool_of("worktrees", d.worktrees),
        unknown_agent: match text("unknownAgent") {
            Some("fail") => UnknownAgent::Fail,
            _ => d.unknown_agent,
        },
        model_scope: list("modelScope"),
        cache_retention: match text("cacheRetention") {
            Some(level @ ("short" | "long")) => level.to_owned(),
            _ => d.cache_retention,
        },
        transcripts: match text("transcripts") {
            Some("project") => Transcripts::Project,
            _ => d.transcripts,
        },
        headless_wait_minutes: number("headlessWaitMinutes", 0),
        package_agents: bool_of("packageAgents", d.package_agents),
        package_workflows: bool_of("packageWorkflows", d.package_workflows),
        package_allow: list("packageAllow"),
        disabled_agents: list("disabledAgents")
            .into_iter()
            .map(|name| name.to_ascii_lowercase())
            .collect(),
        batch_ms: number("batchMs", d.batch_ms),
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(text)) => text
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// `*` matches any run of characters; the rest compares without case.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let text: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut p, mut t) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == text[t] || pattern[p] == '?') {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_legacy_keys() {
        let config = from_map(&Map::new());
        assert_eq!(config.max_background, 10);
        assert_eq!(config.max_foreground, 4);
        assert_eq!(config.max_depth, 2);
        assert_eq!(config.max_children, 10);
        assert_eq!(config.widget, WidgetMode::Background);
        let legacy = json!({ "maxParallel": 2, "widget": false });
        let config = from_map(legacy.as_object().unwrap());
        assert_eq!(config.max_foreground, 2);
        assert_eq!(config.widget, WidgetMode::Off);
    }

    #[test]
    fn modes_and_lists_parse() {
        let map = json!({
            "widget": "all", "mentions": "direct", "markdown": "off", "workflows": false,
            "workflowDocs": "deferred", "unknownAgent": "fail", "modelScope": "anthropic/*, openai/gpt-5*",
            "maxChildren": 0, "cacheRetention": "long", "disabledAgents": ["Build"]
        });
        let config = from_map(map.as_object().unwrap());
        assert_eq!(config.widget, WidgetMode::All);
        assert_eq!(config.mentions, Mentions::Direct);
        assert_eq!(config.markdown, MarkdownMode::Off);
        assert_eq!(config.workflows, Some(false));
        assert_eq!(config.workflow_docs, WorkflowDocs::Deferred);
        assert_eq!(config.unknown_agent, UnknownAgent::Fail);
        assert_eq!(config.model_scope, ["anthropic/*", "openai/gpt-5*"]);
        assert_eq!(config.max_children, 0);
        assert_eq!(config.cache_retention, "long");
        assert_eq!(config.disabled_agents, ["build"]);
    }

    #[test]
    fn globs_match_without_case() {
        assert!(glob_match("anthropic/*", "Anthropic/claude-sonnet-4-5"));
        assert!(glob_match("*gpt-5*", "openai/gpt-5.5"));
        assert!(!glob_match("openai/*", "anthropic/claude"));
        assert!(glob_match("pkg/*", "pkg/reviewer"));
        assert!(glob_match("exact", "EXACT"));
    }
}
