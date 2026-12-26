use std::path::PathBuf;

use serde::Serialize;

use crate::frontmatter::{FmValue, Frontmatter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Builtin,
    /// Bundled by an installed pi package; read-only.
    Package,
    Global,
    Project,
}

impl Source {
    pub fn label(&self) -> &'static str {
        match self {
            Source::Builtin => "built-in",
            Source::Package => "package",
            Source::Global => "global",
            Source::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptMode {
    #[default]
    Append,
    Replace,
}

/// The `exposure` frontmatter key: how pi offers the agent as a context entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Exposure {
    Direct,
    Deferred,
}

impl Exposure {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct" => Some(Self::Direct),
            "deferred" => Some(Self::Deferred),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Deferred => "deferred",
        }
    }
}

/// Where an agent's persistent memory lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryScope {
    /// `<cwd>/.pi/agent-memory/<agent>`, meant for the repository.
    Project,
    /// `<cwd>/.pi/agent-memory-local/<agent>`, kept out of git.
    Local,
    /// `<agentDir>/agent-memory/<agent>`.
    User,
}

impl MemoryScope {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "project" => Some(Self::Project),
            "local" => Some(Self::Local),
            "user" | "global" => Some(Self::User),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Local => "local",
            Self::User => "user",
        }
    }
}

/// The child's pi extensions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "list")]
pub enum Extensions {
    /// The extensions pi loads anyway.
    All,
    /// `--no-extensions`.
    None,
    /// `--no-extensions` and `--extension <source>` for each.
    Only(Vec<String>),
}

pub const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDef {
    pub name: String,
    pub description: String,
    pub prompt: String,
    /// `None` gives the child all tools.
    pub tools: Option<Vec<String>>,
    #[serde(skip)]
    pub(crate) builtin_tools: bool,
    /// Removed from the child's tools (Claude `disallowedTools`).
    pub disallowed_tools: Vec<String>,
    /// `provider/id`, or a short name that resolves among the available models.
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub max_turns: Option<u32>,
    pub max_cost: Option<f64>,
    pub prompt_mode: PromptMode,
    /// `None` leaves the choice to pi's `contextExposure` setting.
    pub exposure: Option<Exposure>,
    /// A theme token or `#rrggbb` for the agent's badge.
    pub color: Option<String>,
    pub enabled: bool,
    /// The agent may start its own subagents.
    pub delegate: bool,
    /// The agent types it may start; `None` allows all.
    pub allowed_agents: Option<Vec<String>>,
    /// Run in a git worktree on a branch of its own; the profile value wins over the call.
    pub worktree: Option<bool>,
    /// Start with a copy of the parent conversation.
    pub fork: Option<bool>,
    pub memory: Option<MemoryScope>,
    pub skills: Vec<String>,
    /// `short` or `long`; `None` inherits.
    pub cache_retention: Option<String>,
    /// Default for `async` when the call does not set it.
    pub background: Option<bool>,
    pub extensions: Extensions,
    pub mcp: bool,
    pub source: Source,
    /// The package that bundles the agent.
    pub package: Option<String>,
    pub builtin: bool,
    /// Override files that changed this agent, lowest precedence first.
    pub files: Vec<PathBuf>,
}

impl AgentDef {
    pub fn new(name: &str, source: Source) -> AgentDef {
        AgentDef {
            name: name.to_owned(),
            description: String::new(),
            prompt: String::new(),
            tools: None,
            builtin_tools: false,
            disallowed_tools: Vec::new(),
            model: None,
            thinking: None,
            max_turns: None,
            max_cost: None,
            prompt_mode: PromptMode::Append,
            exposure: None,
            color: None,
            enabled: true,
            delegate: false,
            allowed_agents: None,
            worktree: None,
            fork: None,
            memory: None,
            skills: Vec::new(),
            cache_retention: None,
            background: None,
            extensions: Extensions::All,
            mcp: true,
            builtin: source == Source::Builtin,
            source,
            package: None,
            files: Vec::new(),
        }
    }

    pub fn overridden(&self) -> bool {
        self.builtin && !self.files.is_empty()
    }

    /// Package agents change only through an ejected copy.
    pub fn read_only(&self) -> bool {
        self.source == Source::Package
    }

    pub fn tools_label(&self) -> String {
        match &self.tools {
            Some(tools) if tools.is_empty() => "none".into(),
            Some(tools) => tools.join(", "),
            None => "all".into(),
        }
    }

    pub fn model_label(&self) -> String {
        let model = self.model.as_deref().unwrap_or("session model");
        match &self.thinking {
            Some(thinking) => format!("{model}, thinking {thinking}"),
            None if self.model.is_none() => format!("{model} and thinking"),
            None => model.to_owned(),
        }
    }

    /// Whether the agent can write files, so its memory can be written.
    pub fn can_write(&self) -> bool {
        let writes = |tool: &str| matches!(tool, "write" | "edit" | "bash");
        let denied = |tool: &str| self.disallowed_tools.iter().any(|t| t == tool);
        match &self.tools {
            None => ["write", "edit", "bash"].iter().any(|t| !denied(t)),
            Some(tools) => tools.iter().any(|t| writes(t) && !denied(t)),
        }
    }
}

/// The fields of one agent file. `None` keeps the value from lower layers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub prompt: Option<String>,
    pub tools: Option<Option<Vec<String>>>,
    pub disallowed_tools: Option<Vec<String>>,
    pub model: Option<Option<String>>,
    pub thinking: Option<Option<String>>,
    pub max_turns: Option<u32>,
    pub max_cost: Option<f64>,
    pub prompt_mode: Option<PromptMode>,
    pub exposure: Option<Exposure>,
    pub color: Option<String>,
    pub enabled: Option<bool>,
    pub delegate: Option<bool>,
    pub allowed_agents: Option<Vec<String>>,
    pub worktree: Option<bool>,
    pub fork: Option<bool>,
    pub memory: Option<Option<MemoryScope>>,
    pub skills: Option<Vec<String>>,
    pub cache_retention: Option<String>,
    pub background: Option<bool>,
    pub extensions: Option<Extensions>,
    pub mcp: Option<bool>,
    /// Values that do not parse, as `key: value`, for one warning per file.
    pub invalid: Vec<String>,
}

impl AgentPatch {
    pub fn from_frontmatter(fm: &Frontmatter) -> Self {
        let mut invalid = Vec::new();
        let tools = fm.get("tools").map(|value| {
            let names = value.as_list();
            let all = names.iter().any(|name| name == "*" || name == "all");
            (!all).then(|| map_tools(&names))
        });
        let exposure = fm.text("exposure").and_then(|raw| {
            let parsed = Exposure::parse(&raw);
            if parsed.is_none() {
                invalid.push(format!("exposure: {raw}"));
            }
            parsed
        });
        let thinking = fm
            .get("thinking")
            .or_else(|| fm.get("effort"))
            .map(|value| {
                let level = value.as_text().trim().to_ascii_lowercase();
                if !level.is_empty()
                    && level != "inherit"
                    && !THINKING_LEVELS.contains(&level.as_str())
                {
                    invalid.push(format!("thinking: {level}"));
                    return None;
                }
                Some(level).filter(|level| !level.is_empty() && level != "inherit")
            });
        let memory = fm.text("memory").map(|raw| {
            let scope = MemoryScope::parse(&raw);
            if scope.is_none() && !matches!(raw.trim(), "none" | "false" | "off") {
                invalid.push(format!("memory: {raw}"));
            }
            scope
        });
        let flag = |key: &str, invalid: &mut Vec<String>| {
            fm.text(key).and_then(|raw| {
                let parsed = parse_bool(&raw);
                if parsed.is_none() {
                    invalid.push(format!("{key}: {raw}"));
                }
                parsed
            })
        };
        let enabled = flag("enabled", &mut invalid);
        let worktree = flag("worktree", &mut invalid).or_else(|| {
            fm.text("isolation")
                .map(|mode| mode.trim().eq_ignore_ascii_case("worktree"))
        });
        let fork = flag("fork", &mut invalid);
        let background = flag("background", &mut invalid);
        let mcp = flag("mcp", &mut invalid);
        let allowed = fm
            .get("allowedAgents")
            .or_else(|| fm.get("subagents"))
            .map(|value| {
                value
                    .as_list()
                    .into_iter()
                    .map(|name| name.to_ascii_lowercase())
                    .collect::<Vec<_>>()
            });
        let delegate =
            flag("delegate", &mut invalid).or(allowed.as_ref().map(|list| !list.is_empty()));
        let cache_retention = fm.text("cacheRetention").and_then(|raw| {
            let level = raw.trim().to_ascii_lowercase();
            match level.as_str() {
                "short" | "long" | "inherit" => Some(level),
                _ => {
                    invalid.push(format!("cacheRetention: {raw}"));
                    None
                }
            }
        });
        let extensions = fm.get("extensions").map(|value| match value {
            FmValue::List(items) => Extensions::Only(items.clone()),
            FmValue::Text(text) => match parse_bool(text) {
                Some(true) => Extensions::All,
                Some(false) => Extensions::None,
                None if text.trim() == "all" => Extensions::All,
                None if text.trim() == "none" => Extensions::None,
                None => Extensions::Only(value.as_list()),
            },
        });
        let max_cost = fm.text("maxCost").and_then(|raw| {
            let cost = raw.trim().trim_start_matches('$').parse::<f64>().ok();
            if cost.is_none_or(|c| c <= 0.0) {
                invalid.push(format!("maxCost: {raw}"));
            }
            cost.filter(|c| *c > 0.0)
        });
        let model = fm.get("model").map(|value| model_value(&value.as_text()));
        Self {
            name: fm.text("name"),
            description: fm.text("description"),
            prompt: Some(fm.body.clone()).filter(|body| !body.is_empty()),
            tools,
            disallowed_tools: fm
                .get("disallowedTools")
                .map(|value| map_tools(&value.as_list())),
            model,
            thinking,
            max_turns: fm
                .text("maxTurns")
                .and_then(|turns| turns.trim().parse().ok()),
            max_cost,
            prompt_mode: fm.text("systemPromptMode").map(|mode| {
                if mode.trim().eq_ignore_ascii_case("replace") {
                    PromptMode::Replace
                } else {
                    PromptMode::Append
                }
            }),
            exposure,
            color: fm.text("color").map(|c| c.trim().to_owned()),
            enabled,
            delegate,
            allowed_agents: allowed.filter(|list| !list.is_empty()),
            worktree,
            fork,
            memory,
            skills: fm.get("skills").map(FmValue::as_list),
            cache_retention: cache_retention.filter(|level| level != "inherit"),
            background,
            extensions,
            mcp,
            invalid,
        }
    }

    pub fn apply(self, agent: &mut AgentDef) {
        macro_rules! set {
            ($field:ident) => {
                if let Some(value) = self.$field {
                    agent.$field = value;
                }
            };
            ($field:ident, some) => {
                if let Some(value) = self.$field {
                    agent.$field = Some(value);
                }
            };
        }
        set!(description);
        set!(prompt);
        if let Some(tools) = self.tools {
            agent.tools = tools;
            agent.builtin_tools = false;
        }
        set!(disallowed_tools);
        set!(model);
        set!(thinking);
        if let Some(turns) = self.max_turns {
            agent.max_turns = Some(turns).filter(|turns| *turns > 0);
        }
        set!(max_cost, some);
        set!(prompt_mode);
        set!(exposure, some);
        set!(color, some);
        set!(enabled);
        set!(delegate);
        set!(allowed_agents, some);
        set!(worktree, some);
        set!(fork, some);
        set!(memory);
        set!(skills);
        set!(cache_retention, some);
        set!(background, some);
        set!(extensions);
        set!(mcp);
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// `inherit` and empty use the session model; other text resolves later.
pub fn model_value(raw: &str) -> Option<String> {
    let model = raw.trim();
    let inherit = ["", "inherit", "default"];
    if inherit.iter().any(|a| model.eq_ignore_ascii_case(a)) {
        None
    } else {
        Some(model.to_owned())
    }
}

/// Claude Code's model aliases, which resolve to the session model when no such model is
/// available.
pub fn is_claude_alias(model: &str) -> bool {
    ["sonnet", "opus", "haiku"]
        .iter()
        .any(|alias| model.eq_ignore_ascii_case(alias))
}

/// Maps Claude Code tool names to pi tool names; other names pass through lowercased.
pub fn map_tools(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let base = name.split('(').next().unwrap_or(name).trim();
        let mapped: String = match base {
            "Read" => "read".into(),
            "Write" => "write".into(),
            "Edit" | "MultiEdit" | "NotebookEdit" => "edit".into(),
            "Bash" | "BashOutput" => "bash".into(),
            "Grep" => "grep".into(),
            "Glob" => "find".into(),
            "LS" => "ls".into(),
            "TodoWrite" | "TodoRead" => "todo".into(),
            "Task" | "Agent" => "subagent".into(),
            "KillBash" | "KillShell" => continue,
            other if other.starts_with("mcp__") => other.into(),
            other => other.to_ascii_lowercase(),
        };
        if !mapped.is_empty() && !out.contains(&mapped) {
            out.push(mapped);
        }
    }
    out
}

/// The file text for an agent made from scratch in `/agents`.
pub fn new_agent_file(name: &str, description: &str, prompt: &str) -> Frontmatter {
    Frontmatter {
        fields: vec![
            ("name".into(), FmValue::Text(name.into())),
            ("description".into(), FmValue::Text(description.into())),
            ("tools".into(), FmValue::Text("read, grep, find, ls".into())),
            ("model".into(), FmValue::Text("inherit".into())),
        ],
        body: prompt.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(text: &str) -> AgentPatch {
        AgentPatch::from_frontmatter(&Frontmatter::parse(text))
    }

    #[test]
    fn every_profile_field_parses() {
        let p = patch(
            "---\nname: Reviewer\ndescription: Reviews\ncolor: \"#ff8800\"\nmodel: sonnet\nthinking: high\n\
tools: Read, Grep\ndisallowedTools: Bash\nextensions: false\nmcp: false\ndelegate: true\n\
allowedAgents: [explore, Build]\nmaxTurns: 12\nmaxCost: 0.5\nworktree: true\nfork: yes\n\
memory: project\nskills: [review, rust]\nsystemPromptMode: replace\ncacheRetention: long\n\
background: true\nenabled: false\n---\nBody",
        );
        assert!(p.invalid.is_empty(), "{:?}", p.invalid);
        let mut agent = AgentDef::new("reviewer", Source::Project);
        p.apply(&mut agent);
        assert_eq!(agent.color.as_deref(), Some("#ff8800"));
        assert_eq!(agent.model.as_deref(), Some("sonnet"));
        assert_eq!(agent.thinking.as_deref(), Some("high"));
        assert_eq!(
            agent.tools,
            Some(vec!["read".to_owned(), "grep".to_owned()])
        );
        assert_eq!(agent.disallowed_tools, ["bash"]);
        assert_eq!(agent.extensions, Extensions::None);
        assert!(!agent.mcp && agent.delegate && !agent.enabled);
        assert_eq!(
            agent.allowed_agents,
            Some(vec!["explore".into(), "build".into()])
        );
        assert_eq!(agent.max_turns, Some(12));
        assert_eq!(agent.max_cost, Some(0.5));
        assert_eq!(agent.worktree, Some(true));
        assert_eq!(agent.fork, Some(true));
        assert_eq!(agent.memory, Some(MemoryScope::Project));
        assert_eq!(agent.skills, ["review", "rust"]);
        assert_eq!(agent.prompt_mode, PromptMode::Replace);
        assert_eq!(agent.cache_retention.as_deref(), Some("long"));
        assert_eq!(agent.background, Some(true));
        assert!(!agent.can_write());
    }

    #[test]
    fn bad_values_are_reported_and_ignored() {
        let p =
            patch("---\nthinking: huge\nmemory: everywhere\nworktree: maybe\nmaxCost: -1\n---\n");
        assert_eq!(p.invalid.len(), 4, "{:?}", p.invalid);
        assert_eq!(p.thinking, Some(None));
        assert_eq!(p.worktree, None);
        let isolation = patch("---\nisolation: worktree\n---\n");
        assert_eq!(isolation.worktree, Some(true));
    }

    #[test]
    fn write_access_follows_tools_and_denials() {
        let mut agent = AgentDef::new("a", Source::Global);
        assert!(agent.can_write());
        agent.tools = Some(vec!["read".into(), "edit".into()]);
        assert!(agent.can_write());
        agent.disallowed_tools = vec!["edit".into()];
        assert!(!agent.can_write());
    }
}
