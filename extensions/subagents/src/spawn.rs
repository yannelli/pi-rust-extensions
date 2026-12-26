//! Starting runs, for the tool, `@` mentions, RPC, schedules, and workflows: the launch, the
//! pools, and the foreground wait with its handoff to the background. [`crate::plan`] turns a
//! request into jobs.

use std::sync::Arc;
use std::time::Duration;

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{CancellationToken, Snapshot};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::app::App;
use crate::command::{Inherit, Nesting, pi_binary};
use crate::config::Config;
use crate::jobs::{self, Launch, Prepared, Started};
use crate::plan::{check_request, jobs_of};
pub use crate::plan::{child_cwd, parse_verify};
use crate::runs::{Run, Status};
use crate::store;

/// Who asks for the runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The session's model, through the `subagent` tool.
    Model,
    /// The user: `@` mentions, commands, the fleet.
    User,
    Rpc,
    Schedule,
    Workflow,
}

pub type Update = Arc<dyn Fn(&[Run], &str) + Send + Sync>;

pub struct Caller {
    pub host: Host,
    pub snapshot: Arc<Snapshot>,
    pub cancel: CancellationToken,
    pub origin: Origin,
    /// Progress of a foreground call, with its mode.
    pub update: Option<Update>,
    /// The parent's tool call that started the runs, so clients link each run to it.
    pub tool_call: Option<String>,
    /// The name of the workflow whose script started the runs.
    pub workflow_name: Option<String>,
}

impl Caller {
    pub fn new(host: &Host, origin: Origin) -> Caller {
        Caller {
            snapshot: host.snapshot().unwrap_or_default(),
            host: host.clone(),
            cancel: CancellationToken::new(),
            origin,
            update: None,
            tool_call: None,
            workflow_name: None,
        }
    }
}

/// One task of a request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskRequest {
    pub agent: Option<String>,
    pub task: String,
    pub todo_id: Option<u64>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub cwd: Option<String>,
    #[serde(alias = "name")]
    pub handle: Option<String>,
    pub worktree: Option<bool>,
    pub fork: Option<bool>,
    pub verify: Option<Value>,
    pub schema: Option<Value>,
    pub max_turns: Option<u32>,
    /// The id or handle of a finished run to continue.
    pub resume: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub tasks: Vec<TaskRequest>,
    pub background: Option<bool>,
    /// `single` or `parallel`.
    pub mode: &'static str,
    pub workflow: Option<String>,
}

pub struct Outcome {
    pub ids: Vec<String>,
    pub background: bool,
    pub mode: &'static str,
    /// The runs at the end of a foreground call, or at the start of a background one.
    pub runs: Vec<Run>,
    pub async_dir: std::path::PathBuf,
    /// Runs that moved to the background during a foreground call.
    pub moved: Vec<String>,
}

/// This process's owner name for its runs: the run id in a subagent, else the session id.
pub fn owner(host: &Host) -> String {
    crate::messaging::own_address(host).unwrap_or_else(|| format!("local-{}", std::process::id()))
}

/// What the runs of a call share.
pub fn launch(app: &App, caller: &Caller, config: &Config, nesting: &Nesting) -> Launch {
    let host = &caller.host;
    let snapshot = &caller.snapshot;
    Launch {
        program: pi_binary(config.pi_bin.as_deref()),
        parent: Inherit {
            model: snapshot.model_ref(),
            thinking: snapshot.thinking_level.clone(),
        },
        extra_args: config.extra_args.clone(),
        parent_address: config
            .messaging
            .then(|| crate::messaging::own_address(host))
            .flatten(),
        runs_root: store::runs_root(&host.agent_dir()),
        agent_dir: host.agent_dir(),
        keep: config.max_recent_runs,
        foreground: app.foreground.clone(),
        max_foreground: config.max_foreground,
        max_background: config.max_background,
        slots: crate::pool::slots_dir(&host.agent_dir(), snapshot.session_id.as_deref()),
        changed: Arc::new(Notify::new()),
        owner: owner(host),
        session_file: snapshot.session_file.as_ref().map(std::path::PathBuf::from),
        grace_turns: config.grace_turns,
        cache_retention: (config.cache_retention != "inherit")
            .then(|| config.cache_retention.clone()),
        max_depth: nesting.max_depth.unwrap_or(config.max_depth),
        max_children: nesting.max_children.unwrap_or(config.max_children),
        nesting: nesting.clone(),
        trusted: crate::app::project_trusted(host),
        transcripts: config.transcripts,
        tool_call: caller.tool_call.clone(),
        workflow_name: caller.workflow_name.clone(),
    }
}

/// Starts the runs of `request`. A background call returns at once; a foreground call waits,
/// and returns early when all its active runs moved to the background.
pub async fn spawn(
    app: &App,
    caller: Caller,
    request: Request,
) -> std::result::Result<Outcome, String> {
    let host = caller.host.clone();
    let config = app.config(&host);
    if request.tasks.is_empty() {
        return Err("Pass `task` or `tasks`.".into());
    }
    let nesting = check_request(app, &caller, &config, request.tasks.len())?;
    let jobs = jobs_of(app, &caller, &config, &nesting, &request).await?;
    let background = request.background.unwrap_or_else(|| {
        jobs.iter()
            .all(|job| job.agent.background.unwrap_or(config.async_by_default))
    });
    let launch = launch(app, &caller, &config, &nesting);
    store::prune(&launch.runs_root, store::RETENTION);
    let mut prepared: Vec<Prepared> = Vec::new();
    for job in jobs {
        match jobs::prepare(app, &host, &launch, job, background).await {
            Ok(ready) => prepared.push(ready),
            Err(err) => {
                for ready in &prepared {
                    app.runs.cancel(&ready.id);
                    app.runs.finish(&ready.id, Status::Cancelled, launch.keep);
                }
                return Err(err);
            }
        }
    }
    if nesting.is_child() {
        app.count_children(prepared.len());
    }
    let ids: Vec<String> = prepared.iter().map(|p| p.id.clone()).collect();
    let async_dir = launch.runs_root.join(&ids[0]);
    if background {
        for id in &ids {
            app.runs
                .update(id, |run| run.async_dir.clone_from(&async_dir));
        }
        let prepared =
            match crate::detached::launch(app, &caller, &launch, prepared, request.mode).await {
                Ok(()) => Vec::new(),
                Err(back) => back,
            };
        let started: Vec<Started> = prepared
            .into_iter()
            .map(|p| jobs::start(app, &host, &launch, p, CancellationToken::new()))
            .collect();
        app.start_widget(&host);
        let runs = crate::actions::collect(app, &ids);
        if !started.is_empty() {
            store::write_status(&async_dir, &runs);
            tokio::spawn(crate::actions::report_when_done(
                app.clone(),
                host.clone(),
                request.mode,
                async_dir.clone(),
                started,
            ));
        }
        return Ok(Outcome {
            ids,
            background: true,
            mode: request.mode,
            runs,
            async_dir,
            moved: Vec::new(),
        });
    }
    let started: Vec<Started> = prepared
        .into_iter()
        .map(|p| jobs::start(app, &host, &launch, p, CancellationToken::new()))
        .collect();
    app.start_widget(&host);
    let moved = wait_foreground(app, &caller, &launch, request.mode, &ids, started).await;
    let runs = crate::actions::collect(app, &ids);
    Ok(Outcome {
        ids,
        background: false,
        mode: request.mode,
        runs,
        async_dir,
        moved,
    })
}

/// Waits for the foreground runs. A run that moves to the background goes on with its own
/// completion notice. A cancel of the call cancels the runs that stayed in the foreground.
async fn wait_foreground(
    app: &App,
    caller: &Caller,
    launch: &Launch,
    mode: &'static str,
    ids: &[String],
    started: Vec<Started>,
) -> Vec<String> {
    let mut pending: Vec<Started> = started;
    let mut moved: Vec<Started> = Vec::new();
    let mut last = String::new();
    let mut cancelled = false;
    app.foreground_calls.add(ids);
    loop {
        let mut still = Vec::new();
        for s in pending.drain(..) {
            let background = app.runs.get(&s.id).is_some_and(|r| r.background);
            if s.handle.is_finished() {
                let _ = s.handle.await;
            } else if background {
                moved.push(s);
            } else {
                still.push(s);
            }
        }
        pending = still;
        if pending.is_empty() {
            break;
        }
        tokio::select! {
            () = launch.changed.notified() => {}
            () = tokio::time::sleep(Duration::from_millis(500)) => {}
            () = caller.cancel.cancelled(), if !cancelled => {
                cancelled = true;
                for s in &pending {
                    app.runs.cancel(&s.id);
                }
            }
        }
        if let Some(update) = &caller.update {
            let runs = crate::actions::collect(app, ids);
            let text = crate::render::progress_text(&runs);
            if text != last {
                update(&runs, mode);
                last = text;
            }
        }
    }
    app.foreground_calls.remove(ids);
    let moved_ids: Vec<String> = moved.iter().map(|s| s.id.clone()).collect();
    if !moved.is_empty() {
        let dir = launch.runs_root.join(&moved_ids[0]);
        for id in &moved_ids {
            app.runs.update(id, |run| run.async_dir.clone_from(&dir));
        }
        crate::store::write_status(&dir, &crate::actions::collect(app, &moved_ids));
        tokio::spawn(crate::actions::report_when_done(
            app.clone(),
            caller.host.clone(),
            mode,
            dir,
            moved,
        ));
    }
    moved_ids
}

/// Starts the runs of `request` in this process without a completion notice, for a caller that
/// waits for them itself (workflows).
pub async fn start_jobs(
    app: &App,
    caller: &Caller,
    request: Request,
    background: bool,
) -> std::result::Result<Vec<Started>, String> {
    let host = caller.host.clone();
    let config = app.config(&host);
    let nesting = check_request(app, caller, &config, request.tasks.len())?;
    let jobs = jobs_of(app, caller, &config, &nesting, &request).await?;
    let launch = launch(app, caller, &config, &nesting);
    let mut started = Vec::new();
    for job in jobs {
        let prepared = jobs::prepare(app, &host, &launch, job, background).await?;
        started.push(jobs::start(
            app,
            &host,
            &launch,
            prepared,
            caller.cancel.child_token(),
        ));
    }
    app.start_widget(&host);
    Ok(started)
}
