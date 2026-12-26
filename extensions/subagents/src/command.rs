//! The `pi --mode json -p` command line of one child run.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agent::{AgentDef, Extensions, PromptMode};
use crate::messaging;
use crate::workflow;

/// The parent session's model (`provider/id`) and thinking level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inherit {
    pub model: Option<String>,
    pub thinking: Option<String>,
}

/// Per-call overrides from the `subagent` tool, after model resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    pub model: Option<String>,
    pub thinking: Option<String>,
}

pub const DEPTH_ENV: &str = "PI_SUBAGENT_DEPTH";
pub const MAX_DEPTH_ENV: &str = "PI_SUBAGENT_MAX_DEPTH";
pub const ALLOWED_ENV: &str = "PI_SUBAGENT_ALLOWED";
pub const MAX_CHILDREN_ENV: &str = "PI_SUBAGENT_MAX_CHILDREN";
pub const HANDLE_ENV: &str = "PI_SUBAGENT_HANDLE";
pub const CACHE_ENV: &str = "PI_CACHE_RETENTION";

/// Variables a child must not inherit from this process: they describe this process's own run
/// (its scope, its limits, its assignment), and each child gets its own values or none.
pub const SCOPED_ENV: [&str; 12] = [
    "PI_TODO_SCOPE",
    "PI_TODO_TREE_SESSION",
    "PI_TODO_TREE_ROOTS",
    "PI_TODO_TREE_EPOCH",
    messaging::RUN_ENV,
    messaging::AGENT_ENV,
    messaging::PARENT_ENV,
    HANDLE_ENV,
    DEPTH_ENV,
    MAX_DEPTH_ENV,
    ALLOWED_ENV,
    MAX_CHILDREN_ENV,
];

/// What a child that may start its own subagents gets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delegation {
    /// The child's depth: 1 for a child of the main session.
    pub depth: u32,
    pub max_depth: u32,
    /// Agent types it may start; empty allows all.
    pub allowed: Vec<String>,
    /// 0 is unbounded.
    pub max_children: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub thinking: Option<String>,
}

pub struct ChildInput<'a> {
    pub agent: &'a AgentDef,
    pub task: &'a str,
    pub run_id: &'a str,
    pub handle: &'a str,
    pub session_file: &'a Path,
    pub parent: &'a Inherit,
    pub overrides: &'a Overrides,
    pub program: &'a Path,
    pub cwd: &'a Path,
    pub extra_args: &'a [String],
    /// The parent's mailbox address when agent messaging is on.
    pub parent_address: Option<&'a str>,
    pub todo: Option<&'a pi_ext_todo_tree::Assignment>,
    /// The hard turn cap: the agent's turns plus the grace turns.
    pub max_turns: Option<u32>,
    pub max_cost: Option<f64>,
    pub schema_file: Option<&'a Path>,
    /// `short` or `long`; `None` inherits the parent's environment.
    pub cache_retention: Option<&'a str>,
    pub delegation: Option<&'a Delegation>,
    /// The child's depth (the parent's plus one) and the root session's max depth. Every child
    /// gets both, so a child that cannot delegate still counts toward the limit.
    pub depth: u32,
    pub max_depth: u32,
    /// Memory, skills, and other text added to the system prompt after the agent's prompt.
    pub extra_prompt: Option<&'a str>,
}

/// Model: call override, else agent model, else the parent model. Thinking follows the same
/// order; a model set by the agent or the call does not take the parent's thinking level.
/// An inherited thinking mode becomes its effort.
pub fn resolve_model(
    agent: &AgentDef,
    parent: &Inherit,
    overrides: &Overrides,
) -> (Option<String>, Option<String>) {
    let own_model = overrides.model.clone().or_else(|| agent.model.clone());
    let own_thinking = overrides
        .thinking
        .clone()
        .or_else(|| agent.thinking.clone());
    match own_model {
        Some(model) => (Some(model), own_thinking),
        None => (
            parent.model.clone(),
            own_thinking.or_else(|| parent.thinking.as_deref().map(inherited_effort)),
        ),
    }
}

/// A child that inherited `ultra` or `ultracode` would orchestrate again, and one that inherited
/// `persistent` would run a 24-hour turn, so it gets the effort of the mode.
fn inherited_effort(level: &str) -> String {
    match level {
        "ultra" | "ultracode" => "xhigh",
        "persistent" => "max",
        other => other,
    }
    .to_owned()
}

fn tool_args(input: &ChildInput<'_>, args: &mut Vec<String>) {
    let agent = input.agent;
    let mut denied: Vec<_> = agent.disallowed_tools.iter().map(String::as_str).collect();
    let delegates = input.todo.is_some() || input.delegation.is_some();
    if !delegates && !denied.contains(&"subagent") {
        denied.insert(0, "subagent");
    }
    // A workflow starts agent runs too, so an agent that may not start subagents gets neither.
    if let Some(at) = denied.iter().position(|t| *t == "subagent")
        && !denied.contains(&workflow::TOOL)
    {
        denied.insert(at + 1, workflow::TOOL);
    }
    match &agent.tools {
        Some(tools) => {
            let mut tools: Vec<&str> = tools
                .iter()
                .map(String::as_str)
                .filter(|t| !denied.contains(t))
                .collect();
            if !tools.is_empty()
                && input.parent_address.is_some()
                && !tools.contains(&messaging::TOOL)
            {
                tools.push(messaging::TOOL);
            }
            if input.delegation.is_some() && !tools.is_empty() && !tools.contains(&"subagent") {
                tools.push("subagent");
            }
            if tools.is_empty() {
                args.push("--no-tools".into());
            } else {
                args.extend(["--tools".into(), tools.join(",")]);
                if !denied.is_empty() && tools.iter().chain(&denied).any(|t| t.contains('*')) {
                    args.extend(["--exclude-tools".into(), denied.join(",")]);
                }
            }
        }
        None if !denied.is_empty() => args.extend(["--exclude-tools".into(), denied.join(",")]),
        None => {}
    }
}

pub fn build(input: ChildInput<'_>) -> ChildSpec {
    let agent = input.agent;
    let (model, thinking) = resolve_model(agent, input.parent, input.overrides);
    let mut args: Vec<String> = ["--mode", "json", "-p", "--session"]
        .map(String::from)
        .to_vec();
    args.push(input.session_file.display().to_string());
    if let Some(model) = &model {
        args.extend(["--model".into(), model.clone()]);
    }
    if let Some(thinking) = &thinking {
        args.extend(["--thinking".into(), thinking.clone()]);
    }
    tool_args(&input, &mut args);
    match &agent.extensions {
        Extensions::All => {}
        Extensions::None => args.push("--no-extensions".into()),
        Extensions::Only(list) => {
            args.push("--no-extensions".into());
            for source in list {
                args.extend(["--extension".into(), source.clone()]);
            }
        }
    }
    if !agent.mcp {
        args.push("--no-mcp".into());
    }
    let prompt = match (agent.prompt.trim(), input.extra_prompt.map(str::trim)) {
        ("", None | Some("")) => None,
        (own, None | Some("")) => Some(own.to_owned()),
        ("", Some(extra)) => Some(extra.to_owned()),
        (own, Some(extra)) => Some(format!("{own}\n\n{extra}")),
    };
    if let Some(prompt) = prompt {
        let flag = match agent.prompt_mode {
            PromptMode::Replace if !agent.prompt.trim().is_empty() => "--system-prompt",
            _ => "--append-system-prompt",
        };
        args.extend([flag.into(), prompt]);
    }
    if let Some(turns) = input.max_turns {
        args.extend(["--max-turns".into(), turns.to_string()]);
    }
    if let Some(cost) = input.max_cost {
        args.extend(["--max-cost".into(), cost.to_string()]);
    }
    if let Some(schema) = input.schema_file {
        args.extend(["--output-schema".into(), schema.display().to_string()]);
    }
    args.extend(input.extra_args.iter().cloned());
    args.push("--".into());
    args.push(task_arg(input.task));
    let mut env = vec![
        ("PI_TODO_SCOPE".into(), input.run_id.to_owned()),
        (messaging::RUN_ENV.into(), input.run_id.to_owned()),
        (messaging::AGENT_ENV.into(), agent.name.clone()),
        (HANDLE_ENV.into(), input.handle.to_owned()),
    ];
    if let Some(scope) = input.todo {
        env.extend(scope.env.clone());
    }
    if let Some(parent) = input.parent_address {
        env.push((messaging::PARENT_ENV.into(), parent.to_owned()));
    }
    if let Some(level) = input.cache_retention {
        env.push((CACHE_ENV.into(), level.to_owned()));
    }
    env.push((DEPTH_ENV.into(), input.depth.to_string()));
    env.push((MAX_DEPTH_ENV.into(), input.max_depth.to_string()));
    if let Some(d) = input.delegation {
        env.push((ALLOWED_ENV.into(), d.allowed.join(",")));
        env.push((MAX_CHILDREN_ENV.into(), d.max_children.to_string()));
    }
    ChildSpec {
        program: input.program.to_owned(),
        args,
        env,
        cwd: input.cwd.to_owned(),
        model,
        thinking,
    }
}

/// pi reads a positional that starts with `@` as a file; a leading space keeps it text.
fn task_arg(task: &str) -> String {
    if task.starts_with('@') {
        format!(" {task}")
    } else {
        task.to_owned()
    }
}

/// `configured` (config `piBin`), else `$PI_BIN`, else the parent process when it is pi,
/// else `pi` on `PATH`.
pub fn pi_binary(configured: Option<&str>) -> PathBuf {
    if let Some(path) = configured.filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("PI_BIN").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    parent_pi().unwrap_or_else(|| PathBuf::from("pi"))
}

fn parent_pi() -> Option<PathBuf> {
    let exe = parent_exe()?;
    let name = exe.file_name()?.to_str()?.to_ascii_lowercase();
    (name.starts_with("pi") && exe.is_file()).then_some(exe)
}

#[cfg(unix)]
fn parent_exe() -> Option<PathBuf> {
    let pid = std::os::unix::process::parent_id();
    if let Ok(path) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        return Some(path);
    }
    let output = std::process::Command::new("ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let comm = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let path = PathBuf::from(&comm);
    path.is_absolute().then_some(path)
}

#[cfg(not(unix))]
fn parent_exe() -> Option<PathBuf> {
    None
}

/// The nesting facts of this process, from the env its parent set; the main session is depth 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nesting {
    pub depth: u32,
    /// From the root session's config, when the parent passed it on.
    pub max_depth: Option<u32>,
    pub allowed: Vec<String>,
    pub max_children: Option<u32>,
}

impl Nesting {
    pub fn from_env() -> Nesting {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let number = |name: &str| var(name).and_then(|v| v.parse::<u32>().ok());
        Nesting {
            depth: if var(messaging::RUN_ENV).is_some() {
                number(DEPTH_ENV).unwrap_or(1)
            } else {
                0
            },
            max_depth: number(MAX_DEPTH_ENV),
            allowed: var(ALLOWED_ENV)
                .map(|list| {
                    list.split(',')
                        .map(|a| a.trim().to_ascii_lowercase())
                        .filter(|a| !a.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            max_children: number(MAX_CHILDREN_ENV),
        }
    }

    pub fn is_child(&self) -> bool {
        self.depth > 0
    }
}
