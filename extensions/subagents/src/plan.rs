//! The jobs of a request: the nesting limits, agent and model resolution, resume, worktree and
//! verification options, and the working directory of each task.

use std::path::Path;

use pi_ext_sdk::prelude::*;

use crate::app::App;
use crate::command::{Nesting, Overrides};
use crate::config::Config;
use crate::gates::Verify;
use crate::jobs::{self, Job};
use crate::resolve::{self, Origin as ModelOrigin};
use crate::spawn::{Caller, Origin, Request, owner};
use crate::store;

/// `verify` as a command string or `{ command, retries, timeoutSecs }`.
pub fn parse_verify(value: &Value) -> std::result::Result<Verify, String> {
    match value {
        Value::String(command) if !command.trim().is_empty() => Ok(Verify::new(command.trim())),
        Value::Object(map) => {
            let command = map
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if command.is_empty() {
                return Err("verify needs a command.".into());
            }
            let mut verify = Verify::new(command);
            if let Some(n) = map.get("retries").and_then(Value::as_u64) {
                verify.retries = n.min(10) as u32;
            }
            if let Some(n) = map.get("timeoutSecs").and_then(Value::as_u64) {
                verify.timeout_secs = n.max(1);
            }
            Ok(verify)
        }
        _ => Err("verify must be a command string or { command, retries }.".into()),
    }
}

/// `rel` joined to the session cwd; refuses paths that resolve outside it.
pub fn child_cwd(cwd: &Path, rel: &str) -> std::result::Result<std::path::PathBuf, String> {
    use std::path::Component;
    let mut dir = cwd.to_path_buf();
    for part in Path::new(rel).components() {
        match part {
            Component::Normal(name) => dir.push(name),
            Component::ParentDir => {
                dir.pop();
            }
            Component::CurDir => {}
            Component::RootDir => dir.push(part.as_os_str()),
            Component::Prefix(_) => dir = part.as_os_str().into(),
        }
    }
    let escapes = match (dir.canonicalize(), cwd.canonicalize()) {
        (Ok(real), Ok(real_cwd)) => !real.starts_with(real_cwd),
        _ => false,
    };
    if !dir.starts_with(cwd) || escapes {
        return Err(format!("cwd \"{rel}\" is outside the session cwd."));
    }
    Ok(dir)
}

fn session_cwd(caller: &Caller) -> std::path::PathBuf {
    let cwd = caller.snapshot.cwd_path();
    if cwd.as_os_str().is_empty() {
        caller.host.cwd()
    } else {
        cwd
    }
}

/// The checks that apply to the whole request: the main model's spawn switch and the nesting
/// limits of a subagent.
pub(crate) fn check_request(
    app: &App,
    caller: &Caller,
    config: &Config,
    count: usize,
) -> std::result::Result<Nesting, String> {
    let nesting = Nesting::from_env();
    if caller.origin == Origin::Model && !nesting.is_child() && config.block_main_spawn {
        return Err(
            "The main agent cannot start subagents here (blockMainSpawn is on). Ask the user \
to start one with @<agent>, or do the work yourself."
                .into(),
        );
    }
    if nesting.is_child() {
        let max_depth = nesting.max_depth.unwrap_or(config.max_depth);
        if nesting.depth >= max_depth {
            return Err(format!(
                "Subagents at depth {} cannot start subagents (maxDepth {max_depth}).",
                nesting.depth
            ));
        }
        let cap = nesting.max_children.unwrap_or(config.max_children);
        let started = app.children_started();
        if cap > 0 && started + count > cap as usize {
            return Err(format!(
                "This agent may start {cap} subagents and has started {started}; finish with the ones you have."
            ));
        }
    }
    Ok(nesting)
}

/// The jobs of a request, or the first problem.
pub(crate) async fn jobs_of(
    app: &App,
    caller: &Caller,
    config: &Config,
    nesting: &Nesting,
    request: &Request,
) -> std::result::Result<Vec<Job>, String> {
    let host = &caller.host;
    if request.tasks.len() > config.max_tasks {
        return Err(format!("At most {} tasks per call.", config.max_tasks));
    }
    let cwd = session_cwd(caller);
    let agents = app.agents(host);
    let runs_root = store::runs_root(&host.agent_dir());
    let own = owner(host);
    // A resumed run keeps its Todo Tree task unless the call names another.
    let ids: Vec<_> = request
        .tasks
        .iter()
        .map(|t| {
            t.todo_id.or_else(|| {
                let key = t.resume.as_deref()?;
                jobs::read_meta(app, &runs_root, key)?.todo_id
            })
        })
        .collect();
    let session = caller.snapshot.session_id.clone().unwrap_or_default();
    let scopes = crate::todo::assignments(host, &session, &ids)
        .await
        .map_err(|e| e.message().to_owned())?;
    let wants_models =
        request.tasks.iter().any(|t| t.model.is_some()) || agents.iter().any(|a| a.model.is_some());
    let available = if wants_models {
        app.available_models(host).await
    } else {
        Vec::new()
    };
    let scoped: Vec<String> = caller
        .snapshot
        .scoped_models
        .iter()
        .map(|m| format!("{}/{}", m.provider, m.id))
        .collect();
    let mut jobs = Vec::new();
    for ((task, todo), todo_id) in request.tasks.iter().zip(scopes).zip(ids.iter().copied()) {
        let mut notes = Vec::new();
        let resume = match task.resume.as_deref().filter(|r| !r.trim().is_empty()) {
            Some(key) => {
                let meta = jobs::read_meta(app, &runs_root, key)
                    .ok_or_else(|| format!("No run {key} to resume."))?;
                if !meta.owner.is_empty() && meta.owner != own {
                    return Err(format!("Run {key} belongs to another agent."));
                }
                if app.runs.get(&meta.id).is_some_and(|r| r.status.is_active()) {
                    return Err(format!(
                        "Run {key} is still running; use action steer to redirect it."
                    ));
                }
                if !meta.session_file.is_file() {
                    return Err(format!("Run {key} has no session file to continue."));
                }
                Some(meta)
            }
            None => None,
        };
        let wanted = task
            .agent
            .clone()
            .or_else(|| resume.as_ref().map(|m| m.agent.clone()))
            .unwrap_or_else(|| "explore".into());
        let found = resolve::agent(&agents, &wanted, config)?;
        let mut agent = found.agent;
        notes.extend(found.note);
        if nesting.is_child()
            && !nesting.allowed.is_empty()
            && !nesting.allowed.contains(&agent.name)
        {
            return Err(format!(
                "This agent may start only {}; not {}.",
                nesting.allowed.join(", "),
                agent.name
            ));
        }
        if let Some(scope) = &todo {
            crate::todo::prepare_tools(&mut agent, scope.tool)?;
        }
        let dir = match &task.cwd {
            Some(rel) => child_cwd(&cwd, rel)?,
            None => resume
                .as_ref()
                .map_or_else(|| cwd.clone(), |m| m.cwd.clone()),
        };
        let mut overrides = Overrides {
            model: None,
            thinking: task.thinking.clone().filter(|t| !t.is_empty()),
        };
        if let Some(wanted) = task.model.as_deref().filter(|m| !m.trim().is_empty()) {
            let choice = resolve::choose_model(
                wanted,
                ModelOrigin::Call,
                &available,
                &config.model_scope,
                &scoped,
            )?;
            overrides.model = choice.model;
            overrides.thinking = overrides.thinking.or(choice.thinking);
            notes.extend(choice.notes);
        } else if let Some(pinned) = agent.model.clone() {
            let choice = resolve::choose_model(
                &pinned,
                ModelOrigin::Profile,
                &available,
                &config.model_scope,
                &scoped,
            )?;
            agent.model = choice.model;
            agent.thinking = agent.thinking.or(choice.thinking);
            notes.extend(choice.notes);
        } else if let Some(model) = resume.as_ref().and_then(|m| m.model.clone()) {
            overrides.model = Some(model);
        }
        let soft_turns = task
            .max_turns
            .or(agent.max_turns)
            .or((config.default_max_turns > 0).then_some(config.default_max_turns));
        let worktree = if !config.worktrees {
            if task.worktree == Some(true) || agent.worktree == Some(true) {
                notes.push("worktrees are off (config worktrees: false)".into());
            }
            false
        } else {
            match agent.worktree {
                Some(pinned) => {
                    if task.worktree.is_some_and(|w| w != pinned) {
                        notes.push(format!(
                            "the agent sets worktree: {pinned}, which wins over the call"
                        ));
                    }
                    pinned
                }
                None => task.worktree.unwrap_or(false),
            }
        };
        let verify = task.verify.as_ref().map(parse_verify).transpose()?;
        if let Some(schema) = &task.schema {
            let problems = pi_ext_script::schema::check_schema(schema);
            if !schema.is_object() || !problems.is_empty() {
                return Err(format!(
                    "schema is not a valid JSON Schema: {}",
                    problems.join("; ")
                ));
            }
        }
        jobs.push(Job {
            fork: resume.is_none() && task.fork.or(agent.fork).unwrap_or(false),
            agent,
            task: task.task.clone(),
            overrides,
            cwd: dir,
            todo,
            todo_id,
            handle: task.handle.clone(),
            notes,
            worktree: worktree && resume.is_none(),
            verify,
            schema: task.schema.clone(),
            resume,
            workflow: request.workflow.clone(),
            soft_turns,
        });
    }
    Ok(jobs)
}
