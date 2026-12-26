//! Starts child runs: the run directory and its files, the pools, the checks, and the bus events.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pi_ext_sdk::CancellationToken;
use pi_ext_sdk::prelude::*;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::agent::AgentDef;
use crate::app::App;
use crate::command::{self, ChildInput, ChildSpec, Delegation, Inherit, Nesting, Overrides};
use crate::config::Transcripts;
use crate::exec::{self, Gates, Sink};
use crate::gates::{Verify, WrapUp};
use crate::pool::Pool;
use crate::runs::{Run, RunMeta, Status, Worktree};
use crate::stream::Effect;

pub const TODO_SCOPE_CHANNEL: &str = "todo:scope";
pub const START_CHANNEL: &str = "subagents:start";
pub const STOP_CHANNEL: &str = "subagents:stop";
pub const META_FILE: &str = "meta.json";
pub const SCHEMA_FILE: &str = "schema.json";

#[derive(Debug, Clone)]
pub struct Job {
    pub agent: AgentDef,
    pub task: String,
    pub overrides: Overrides,
    pub cwd: PathBuf,
    pub todo: Option<pi_ext_todo_tree::Assignment>,
    pub todo_id: Option<u64>,
    /// The handle the caller asked for.
    pub handle: Option<String>,
    pub notes: Vec<String>,
    pub worktree: bool,
    pub fork: bool,
    pub verify: Option<Verify>,
    pub schema: Option<Value>,
    /// The finished run whose session this run continues.
    pub resume: Option<RunMeta>,
    pub workflow: Option<String>,
    pub soft_turns: Option<u32>,
}

/// What every run of one call shares.
pub struct Launch {
    pub program: PathBuf,
    pub parent: Inherit,
    pub extra_args: Vec<String>,
    /// The parent's mailbox address when agent messaging is on.
    pub parent_address: Option<String>,
    /// `<agentDir>/ext/subagents/runs`.
    pub runs_root: PathBuf,
    pub agent_dir: PathBuf,
    pub keep: usize,
    pub foreground: Pool,
    pub max_foreground: usize,
    pub max_background: usize,
    pub slots: PathBuf,
    /// Woken on each progress change of any run of this launch.
    pub changed: Arc<Notify>,
    pub owner: String,
    /// The parent's session file, for forks.
    pub session_file: Option<PathBuf>,
    pub grace_turns: u32,
    pub cache_retention: Option<String>,
    pub nesting: Nesting,
    pub max_depth: u32,
    pub max_children: u32,
    pub trusted: bool,
    pub transcripts: Transcripts,
    pub tool_call: Option<String>,
    pub workflow_name: Option<String>,
}

/// A run with its directory, its files, and its command, ready to wait for its pool.
pub struct Prepared {
    pub id: String,
    pub spec: ChildSpec,
    pub gates: Gates,
    pub worktree: Option<Worktree>,
    pub meta: RunMeta,
}

pub struct Started {
    pub id: String,
    pub handle: JoinHandle<Status>,
}

/// The extra system prompt of a child: memory, skills, and what it may delegate.
fn extra_prompt(
    job: &Job,
    launch: &Launch,
    delegation: Option<&Delegation>,
    cwd: &Path,
) -> (String, Vec<String>) {
    let mut parts = Vec::new();
    let mut notes = Vec::new();
    if let Some(memory) = crate::prompt_parts::memory_prompt(&job.agent, cwd, &launch.agent_dir) {
        parts.push(memory);
    }
    if !job.agent.skills.is_empty() {
        let (skills, missing) = crate::prompt_parts::skills_prompt(
            &job.agent.skills,
            cwd,
            &launch.agent_dir,
            launch.trusted,
        );
        parts.extend(skills);
        if !missing.is_empty() {
            notes.push(format!("skills not found: {}", missing.join(", ")));
        }
    }
    if let Some(d) = delegation {
        let allowed = if d.allowed.is_empty() {
            "any agent".to_owned()
        } else {
            d.allowed.join(", ")
        };
        let cap = if d.max_children == 0 {
            "no limit on children".to_owned()
        } else {
            format!("at most {} children", d.max_children)
        };
        parts.push(format!(
            "## Delegation\n\nYou may start subagents with the `subagent` tool ({allowed}; {cap}; you are at depth {} of {}). \
You own them: check, steer, or stop them by id. Delegate only parts that run well on their own.",
            d.depth, d.max_depth
        ));
    }
    (parts.join("\n\n"), notes)
}

/// The delegation a child of `agent` gets, if any.
fn delegation(agent: &AgentDef, launch: &Launch) -> Option<Delegation> {
    let depth = launch.nesting.depth + 1;
    (agent.delegate && depth < launch.max_depth).then(|| Delegation {
        depth,
        max_depth: launch.max_depth,
        allowed: agent.allowed_agents.clone().unwrap_or_default(),
        max_children: launch.max_children,
    })
}

/// Makes the run's directory and files and adds it to the table as queued.
pub async fn prepare(
    app: &App,
    host: &Host,
    launch: &Launch,
    job: Job,
    background: bool,
) -> std::result::Result<Prepared, String> {
    let id = crate::store::claim_run_dir(&launch.runs_root, || app.runs.next_id())
        .map_err(|err| format!("cannot make a run directory: {err}"))?;
    let run_dir = launch.runs_root.join(&id);
    let handle = match &job.resume {
        Some(meta) if job.handle.is_none() => app.runs.take_handle(&meta.id, &meta.handle),
        _ => app.runs.next_handle(&job.agent.name, job.handle.as_deref()),
    };
    let mut notes = job.notes.clone();
    let session_file = match &job.resume {
        Some(meta) => meta.session_file.clone(),
        None => run_dir.join("session.jsonl"),
    };
    let mut cwd = job.cwd.clone();
    let mut worktree = job.resume.as_ref().and_then(|meta| meta.worktree.clone());
    if worktree.as_ref().is_some_and(|tree| !tree.path.is_dir()) {
        worktree = None;
    }
    if let Some(tree) = &worktree {
        cwd = tree.path.clone();
    } else if job.worktree {
        let (tree, inner) =
            crate::worktree::prepare(&job.cwd, &run_dir, &job.agent.name, &id).await?;
        cwd = inner;
        worktree = Some(tree);
    }
    if job.fork && job.resume.is_none() {
        match &launch.session_file {
            Some(parent) if parent.is_file() => {
                crate::fork::fork_session(parent, &session_file, &cwd)
                    .map_err(|err| format!("cannot fork the conversation: {err}"))?
            }
            _ => notes
                .push("no parent session to fork; the run starts without the conversation".into()),
        }
    }
    let schema_file = match &job.schema {
        Some(schema) => {
            let path = run_dir.join(SCHEMA_FILE);
            std::fs::write(&path, serde_json::to_vec_pretty(schema).unwrap_or_default())
                .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
            Some(path)
        }
        None => None,
    };
    let delegation = delegation(&job.agent, launch);
    let (extra, prompt_notes) = extra_prompt(&job, launch, delegation.as_ref(), &cwd);
    notes.extend(prompt_notes);
    let cache = job
        .agent
        .cache_retention
        .clone()
        .or_else(|| launch.cache_retention.clone());
    let max_turns = crate::gates::hard_turns(job.soft_turns, launch.grace_turns);
    let spec = command::build(ChildInput {
        agent: &job.agent,
        task: &job.task,
        run_id: &id,
        handle: &handle,
        session_file: &session_file,
        parent: &launch.parent,
        overrides: &job.overrides,
        program: &launch.program,
        cwd: &cwd,
        extra_args: &launch.extra_args,
        parent_address: launch.parent_address.as_deref(),
        todo: job.todo.as_ref(),
        max_turns,
        max_cost: job.agent.max_cost,
        schema_file: schema_file.as_deref(),
        cache_retention: cache.as_deref(),
        delegation: delegation.as_ref(),
        depth: launch.nesting.depth + 1,
        max_depth: launch.max_depth,
        extra_prompt: Some(&extra),
    });
    let mut run = Run::new(&id, &job.agent.name, &job.task, background);
    run.status = Status::Queued;
    run.running_since = None;
    run.handle = handle;
    run.session_file = session_file;
    run.cwd = cwd;
    run.color = job.agent.color.clone();
    run.owner = launch.owner.clone();
    run.model = spec.model.clone();
    run.thinking = spec.thinking.clone();
    run.resumed_from = job.resume.as_ref().map(|meta| meta.id.clone());
    run.workflow = job.workflow.clone();
    run.workflow_name = job.workflow.as_ref().and(launch.workflow_name.clone());
    run.tool_call_id = launch.tool_call.clone();
    run.worktree = worktree.clone();
    run.soft_turns = job.soft_turns;
    run.todo_id = job.todo.as_ref().and(job.todo_id);
    run.grace_turns = launch.grace_turns;
    run.notes = notes;
    let meta = run.meta();
    if let Err(err) = crate::call::write_json(&run_dir.join(META_FILE), &meta) {
        pi_ext_sdk::warn!("subagents: cannot write {}: {err}", run_dir.display());
    }
    let gates = Gates {
        verify: job.verify.clone(),
        wrap_up: job
            .soft_turns
            .filter(|_| launch.grace_turns > 0)
            .map(|soft| WrapUp {
                mailbox: crate::messaging::mailbox_root(&launch.agent_dir),
                run_id: id.clone(),
                soft_turns: soft,
                grace_turns: launch.grace_turns,
                sent: false,
            }),
    };
    app.runs.insert(run);
    crate::bus::run_event(app, host, "run.queued", &id);
    Ok(Prepared {
        id,
        spec,
        gates,
        worktree,
        meta,
    })
}

/// Waits for a place in the run's pool, runs it in this process, and finishes it.
pub fn start(
    app: &App,
    host: &Host,
    launch: &Launch,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Started {
    let Prepared {
        id,
        spec,
        gates,
        worktree,
        meta,
    } = prepared;
    app.runs.update(&id, |run| run.cancel = cancel.clone());
    let (events_tx, events_rx) = mpsc::unbounded_channel::<(&'static str, Value)>();
    tokio::spawn(forward_events(host.clone(), events_rx));
    let label = format!(
        "{}: {}",
        meta.agent,
        crate::runs::first_line(&meta.task, 60)
    );
    let scope_id = id.clone();
    let scope = move |status: &str, state: Value| {
        (
            TODO_SCOPE_CHANNEL,
            scope_payload(&scope_id, &label, status, state),
        )
    };
    let (app, host) = (app.clone(), host.clone());
    let foreground = launch.foreground.clone();
    let (max_fg, max_bg) = (launch.max_foreground, launch.max_background);
    let slots = launch.slots.clone();
    let changed = launch.changed.clone();
    let keep = launch.keep;
    let transcripts =
        (launch.transcripts == Transcripts::Project && launch.trusted).then(|| meta.cwd.clone());
    let run_id = id.clone();
    let handle = tokio::spawn(async move {
        let background = app.runs.get(&run_id).is_some_and(|run| run.background);
        let (permit, slot) = if background {
            match crate::pool::acquire_slot(&slots, || max_bg, &cancel).await {
                Some(slot) => (None, slot),
                None => {
                    return finish(
                        &app,
                        &host,
                        &run_id,
                        Status::Cancelled,
                        keep,
                        &events_tx,
                        &scope,
                        &changed,
                    )
                    .await;
                }
            }
        } else {
            match foreground.acquire(|| max_fg, &cancel).await {
                Some(permit) => (Some(permit), None),
                None => {
                    return finish(
                        &app,
                        &host,
                        &run_id,
                        Status::Cancelled,
                        keep,
                        &events_tx,
                        &scope,
                        &changed,
                    )
                    .await;
                }
            }
        };
        app.runs.start(&run_id);
        app.start_widget(&host);
        let _ = events_tx.send((START_CHANNEL, start_payload(&run_id, &meta.agent)));
        let _ = events_tx.send(scope("running", Value::Null));
        crate::bus::run_event(&app, &host, "run.started", &run_id);
        let (bus_app, bus_host, bus_id) = (app.clone(), host.clone(), run_id.clone());
        let mut on_effect = |effect: Effect| {
            match effect {
                Effect::Todo(details) => drop(events_tx.send(scope("running", details))),
                Effect::Message(usage) => {
                    crate::bus::usage_event(&bus_app, &bus_host, &bus_id, &usage)
                }
                _ => {}
            }
            changed.notify_one();
        };
        let mut status = exec::run_job(
            &spec,
            &app.runs,
            &run_id,
            &cancel,
            Sink::Pipe,
            gates,
            &mut on_effect,
        )
        .await;
        drop((permit, slot));
        if let Some(tree) = &worktree {
            status = commit_worktree(&app.runs, &run_id, tree, &meta, status).await;
        }
        if let Some(cwd) = transcripts {
            save_transcript(&cwd, &meta);
        }
        finish(
            &app, &host, &run_id, status, keep, &events_tx, &scope, &changed,
        )
        .await
    });
    Started { id, handle }
}

/// Commits a worktree run's changes; a commit failure fails the run.
pub async fn commit_worktree(
    runs: &crate::runs::Runs,
    id: &str,
    tree: &Worktree,
    meta: &RunMeta,
    status: Status,
) -> Status {
    let message = crate::worktree::commit_message(&meta.agent, &meta.task, id);
    match crate::worktree::finish(tree, &message).await {
        Ok(commit) => {
            runs.update(id, |run| {
                if let Some(tree) = run.worktree.as_mut() {
                    tree.commit = commit.clone();
                }
                if commit.is_none() {
                    run.notes
                        .push(format!("no changes; branch {} removed", tree.branch));
                }
            });
            status
        }
        Err(err) => {
            runs.update(id, |run| {
                run.progress.error = Some(format!("worktree commit failed: {err}"))
            });
            Status::Failed
        }
    }
}

/// Copies the run's session into `<cwd>/.pi/ext/subagents/transcripts`.
pub fn save_transcript(cwd: &Path, meta: &RunMeta) {
    let dir = cwd.join(".pi/ext/subagents/transcripts");
    let target = dir.join(format!("{}-{}.jsonl", meta.id, meta.agent));
    let copied =
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::copy(&meta.session_file, &target));
    if let Err(err) = copied {
        pi_ext_sdk::warn!(
            "subagents: cannot save the transcript to {}: {err}",
            target.display()
        );
    }
}

#[allow(clippy::too_many_arguments)]
async fn finish(
    app: &App,
    host: &Host,
    id: &str,
    status: Status,
    keep: usize,
    events: &mpsc::UnboundedSender<(&'static str, Value)>,
    scope: &(impl Fn(&str, Value) -> (&'static str, Value) + Send),
    changed: &Notify,
) -> Status {
    let run = app.runs.get(id);
    let output = run
        .as_ref()
        .map(|run| run.progress.output())
        .unwrap_or_default();
    let agent = run
        .as_ref()
        .map(|run| run.agent.clone())
        .unwrap_or_default();
    app.runs.finish(id, status, keep);
    crate::active_work::publish(app, host, false).await;
    let _ = events.send(scope(status.as_str(), Value::Null));
    let _ = events.send((STOP_CHANNEL, stop_payload(id, &agent, status, &output)));
    crate::bus::run_event(app, host, "run.finished", id);
    changed.notify_one();
    status
}

/// The `todo:scope` data of a run.
pub fn scope_payload(id: &str, label: &str, status: &str, state: Value) -> Value {
    json!({ "scope": id, "label": label, "status": status, "state": state })
}

pub fn start_payload(id: &str, agent: &str) -> Value {
    json!({ "agentId": id, "agentType": agent })
}

pub fn stop_payload(id: &str, agent: &str, status: Status, output: &str) -> Value {
    json!({ "agentId": id, "agentType": agent, "status": status.as_str(),
        "lastAssistantMessage": output })
}

async fn forward_events(host: Host, mut rx: mpsc::UnboundedReceiver<(&'static str, Value)>) {
    while let Some((channel, payload)) = rx.recv().await {
        if let Err(err) = host.emit(channel, payload).await {
            pi_ext_sdk::debug!("{channel} emit failed: {}", err.message());
        }
    }
}

/// The meta of a finished run by id, from the table or its run directory.
pub fn read_meta(app: &App, runs_root: &Path, key: &str) -> Option<RunMeta> {
    if let Some(run) = app.runs.find(key) {
        return Some(run.meta());
    }
    let key = key.trim().trim_start_matches('@');
    crate::call::read_json(&runs_root.join(key).join(META_FILE))
}
