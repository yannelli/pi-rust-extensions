//! The `subagent` tool: start runs (one task, parallel `tasks`, foreground or background, resumed,
//! or scheduled), and fetch, steer, stop, or move runs.

use std::sync::Arc;

use pi_ext_sdk::prelude::*;
use serde::Deserialize;

use crate::actions::{self, add_batch_fields, call_details};
use crate::app::App;
use crate::config::{Config, ToolSpecMode};
use crate::render;
use crate::runs::Status;
use crate::spawn::{self, Caller, Origin, Request, TaskRequest};

pub const NAME: &str = "subagent";

pub use crate::spawn::child_cwd;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Params {
    pub action: Option<String>,
    pub agent: Option<String>,
    pub task: Option<String>,
    pub todo_id: Option<u64>,
    pub tasks: Option<Value>,
    #[serde(rename = "async")]
    pub background: Option<bool>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub cwd: Option<String>,
    pub id: Option<String>,
    #[serde(alias = "name")]
    pub handle: Option<String>,
    pub message: Option<String>,
    pub resume: Option<String>,
    pub schedule: Option<crate::schedule::ScheduleParam>,
    pub verify: Option<Value>,
    pub schema: Option<Value>,
    pub worktree: Option<bool>,
    pub fork: Option<bool>,
    pub max_turns: Option<u32>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

const ACTIONS: [&str; 9] = [
    "list",
    "status",
    "output",
    "steer",
    "stop",
    "resume",
    "background",
    "schedules",
    "unschedule",
];

fn described(full: bool, schema: Value, text: &str) -> Value {
    let mut schema = schema;
    if full {
        schema["description"] = json!(text);
    }
    schema
}

/// The tool's schema: `schedule` only with scheduling on, `worktree` only with worktrees on, and
/// descriptions on every field only with `toolSpec: full`.
pub fn spec_for(config: &Config) -> ToolSpec {
    let full = config.tool_spec == ToolSpecMode::Full;
    let d = |schema: Value, text: &str| described(full, schema, text);
    let todo_id = d(
        json!({ "type": "integer", "minimum": 1 }),
        "Limit the child to this Todo Tree task and its descendants. Assigned agents must delegate a strict descendant.",
    );
    let verify = d(
        json!({ "type": ["string", "object"] }),
        "Command that must pass after the run, or { command, retries, timeoutSecs }; a failure sends the agent back to fix it",
    );
    let schema = d(
        json!({ "type": "object" }),
        "JSON Schema the final answer must match",
    );
    let mut task_props = json!({
        "agent": { "type": "string" },
        "task": { "type": "string" },
        "todoId": todo_id,
        "model": { "type": "string" },
        "thinking": { "type": "string" },
        "cwd": { "type": "string" },
        "handle": { "type": "string" },
        "fork": { "type": "boolean" },
        "verify": verify,
        "schema": schema,
        "maxTurns": { "type": "integer", "minimum": 1 }
    });
    if config.worktrees {
        task_props["worktree"] = json!({ "type": "boolean" });
    }
    let task = json!({ "type": "object", "properties": task_props, "required": ["task"] });
    let mut props = task_props.clone();
    let props = props.as_object_mut().expect("object");
    let action_text = if full {
        "Omit to run `task` or `tasks`. output pages a run's whole answer; steer sends `message` to a running run; resume continues a finished run (`id`) with `task` or `message`; background moves a foreground run; schedules and unschedule list and cancel schedules"
    } else {
        "Omit to run `task` or `tasks`"
    };
    props.insert(
        "action".into(),
        json!({ "type": "string", "enum": ACTIONS, "description": action_text }),
    );
    props.insert(
        "agent".into(),
        d(
            json!({ "type": "string" }),
            "Agent type, any case; default explore",
        ),
    );
    props.insert(
        "tasks".into(),
        d(
            json!({ "type": "array", "items": task }),
            "Tasks that run in parallel",
        ),
    );
    props.insert(
        "async".into(),
        d(
            json!({ "type": "boolean" }),
            "Run in the background; results arrive as a message",
        ),
    );
    props.insert(
        "model".into(),
        d(
            json!({ "type": "string" }),
            "provider/id or a short name such as sonnet; `name:level` sets thinking",
        ),
    );
    props.insert(
        "thinking".into(),
        d(
            json!({ "type": "string" }),
            "off|minimal|low|medium|high|xhigh|max",
        ),
    );
    props.insert(
        "handle".into(),
        d(
            json!({ "type": "string" }),
            "Name for @mentions, such as auth-review",
        ),
    );
    props.insert(
        "fork".into(),
        d(
            json!({ "type": "boolean" }),
            "Start with a copy of this conversation",
        ),
    );
    props.insert(
        "id".into(),
        d(
            json!({ "type": "string" }),
            "Run id or handle for an action",
        ),
    );
    props.insert(
        "message".into(),
        d(json!({ "type": "string" }), "Text for steer or resume"),
    );
    props.insert(
        "resume".into(),
        d(
            json!({ "type": "string" }),
            "Run id or handle to continue with `task` or `message`",
        ),
    );
    props.insert("offset".into(), json!({ "type": "integer", "minimum": 0 }));
    props.insert("limit".into(), json!({ "type": "integer", "minimum": 1 }));
    if config.scheduling {
        props.insert("schedule".into(), d(json!({
            "type": "object",
            "properties": {
                "cron": { "type": "string" }, "every": { "type": "string" },
                "in": { "type": "string" }, "at": { "type": "string" },
                "maxRuns": { "type": "integer", "minimum": 1 }, "name": { "type": "string" }
            }
        }), "Start the run later in the background: cron (5 fields), every (15m), in (2h), or at (2026-05-01 09:00)"));
    }
    let mut description = String::from(
        "Run tasks in child pi agents. They do not see this conversation unless `fork` is set, so state each \
task's paths, goals, and constraints. `tasks` run in parallel; `async: true` runs in the background and the \
result arrives as a message. Steer a running run with action steer, read a long answer with action output, \
and continue a finished run with action resume, `id`, and `task` or `message`.",
    );
    if config.block_main_spawn && !crate::command::Nesting::from_env().is_child() {
        description.push_str(
            " Starting runs is off for this agent: only status, output, steer, and stop work.",
        );
    }
    ToolSpec::new(NAME, description)
        .label("Subagent")
        .parameters(json!({ "type": "object", "properties": props }))
        .prompt_snippet("Delegate tasks to child agents")
}

pub fn spec() -> ToolSpec {
    spec_for(&Config::default())
}

pub async fn execute(app: App, params: Params, ctx: ToolCtx) -> Result<ToolResult> {
    let host = ctx.host().clone();
    app.remember(&host);
    let config = app.config(&host);
    let id = params.id.as_deref();
    let result = match params.action.as_deref().unwrap_or("run") {
        "list" => actions::list_agents(&app, &host, &app.agents(&host), &config).await,
        "status" => actions::status(&app, id),
        "output" => actions::output(&app, id, params.offset, params.limit),
        "stop" => actions::stop(&app, id),
        "steer" => {
            let from = crate::spawn::owner(&host);
            match (id, params.message.as_deref()) {
                (Some(id), Some(message)) => {
                    match actions::steer(&app, &host, id, message, &from) {
                        Ok(text) => ToolResult::text(text),
                        Err(err) => ToolResult::error(err),
                    }
                }
                _ => ToolResult::error("steer needs `id` and `message`."),
            }
        }
        "background" => {
            let ids: Vec<String> = match id.and_then(|id| app.runs.find(id)) {
                Some(run) => vec![run.id],
                None => app.foreground_calls.newest().unwrap_or_default(),
            };
            let moved = actions::background(&app, &host, &ids);
            if moved.is_empty() {
                ToolResult::error("No foreground run to move.")
            } else {
                ToolResult::text(format!("Moved {} to the background.", moved.join(", ")))
            }
        }
        "schedules" => crate::schedule::list_result(&app, &host),
        "unschedule" => crate::schedule::cancel_result(&app, &host, id),
        "resume" => {
            let Some(key) = id
                .or(params.resume.as_deref())
                .filter(|id| !id.trim().is_empty())
            else {
                return Ok(ToolResult::error("Pass the run id or handle to resume."));
            };
            run(
                app,
                Params {
                    resume: Some(key.to_owned()),
                    action: None,
                    ..params
                },
                ctx,
            )
            .await?
        }
        "run" => run(app, params, ctx).await?,
        other => ToolResult::error(format!(
            "Unknown action \"{other}\". Use {}, or omit action to run.",
            ACTIONS.join(", ")
        )),
    };
    Ok(result)
}

fn mark_batch_children(app: &App, ids: &[String]) {
    for id in ids {
        app.runs.update(id, |run| run.batch_child = true);
    }
}

/// Drops `action: "run"` before pi validates the call, because the schema does not list it:
/// Paseo shows a run only when the call has no `action`. Older prompts still send it.
pub fn prepare(mut args: Value) -> Value {
    if args["action"] == "run"
        && let Some(object) = args.as_object_mut()
    {
        object.remove("action");
    }
    args
}

/// The request of a call: `tasks`, else one task from the flat fields.
pub fn request_of(params: &Params) -> std::result::Result<Request, String> {
    let mut tasks: Vec<TaskRequest> = match &params.tasks {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(text)) => {
            serde_json::from_str(text).map_err(|e| format!("tasks: {e}"))?
        }
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| format!("tasks: {e}"))?,
    };
    let mode = if tasks.is_empty() {
        "single"
    } else {
        "parallel"
    };
    if tasks.is_empty() {
        let task = params.task.as_deref().filter(|t| !t.trim().is_empty());
        let task = if params.resume.is_some() {
            let message = params.message.as_deref().filter(|m| !m.trim().is_empty());
            if task.is_some() && message.is_some() && task != message {
                return Err("Pass either `task` or `message` to resume.".into());
            }
            task.or(message).unwrap_or("Continue.")
        } else {
            task.ok_or("Pass `task` or `tasks`.")?
        }
        .to_owned();
        tasks.push(TaskRequest {
            agent: params.agent.clone(),
            task,
            todo_id: params.todo_id,
            model: params.model.clone(),
            thinking: params.thinking.clone(),
            cwd: params.cwd.clone(),
            handle: params.handle.clone(),
            worktree: params.worktree,
            fork: params.fork,
            verify: params.verify.clone(),
            schema: params.schema.clone(),
            max_turns: params.max_turns,
            resume: params.resume.clone(),
        });
    } else {
        if params.resume.is_some() {
            return Err("Resume one run at a time with `task` or `message`.".into());
        }
        if params.todo_id.is_some() {
            return Err("For parallel runs, set todoId on each assigned task.".into());
        }
        for task in &mut tasks {
            task.agent = task.agent.clone().or_else(|| params.agent.clone());
            task.model = task.model.clone().or_else(|| params.model.clone());
            task.thinking = task.thinking.clone().or_else(|| params.thinking.clone());
            task.cwd = task.cwd.clone().or_else(|| params.cwd.clone());
            task.worktree = task.worktree.or(params.worktree);
            task.fork = task.fork.or(params.fork);
            task.verify = task.verify.clone().or_else(|| params.verify.clone());
            task.schema = task.schema.clone().or_else(|| params.schema.clone());
            task.max_turns = task.max_turns.or(params.max_turns);
        }
    }
    Ok(Request {
        tasks,
        background: params.background,
        mode,
        workflow: None,
    })
}

async fn run(app: App, params: Params, ctx: ToolCtx) -> Result<ToolResult> {
    let host = ctx.host().clone();
    let request = match request_of(&params) {
        Ok(request) => request,
        Err(message) => return Ok(ToolResult::error(message)),
    };
    if let Some(schedule) = &params.schedule {
        return Ok(crate::schedule::create_result(
            &app,
            &host,
            schedule,
            &request,
            Origin::Model,
        ));
    }
    let update_ctx = ctx.clone();
    let caller = Caller {
        host: host.clone(),
        snapshot: Arc::new(ctx.snapshot().clone()),
        cancel: ctx.cancel_token().clone(),
        origin: Origin::Model,
        update: Some(Arc::new(move |runs, mode| {
            let text = render::progress_text(runs);
            let _ = update_ctx.update(ToolResult::text(text).details(call_details(runs, mode)));
        })),
        tool_call: Some(ctx.tool_call_id().to_owned()).filter(|id| !id.is_empty()),
        workflow_name: None,
    };
    let outcome = match spawn::spawn(&app, caller, request).await {
        Ok(outcome) => outcome,
        Err(message) => return Ok(ToolResult::error(message)),
    };
    if outcome.background {
        let handles: Vec<String> = outcome
            .runs
            .iter()
            .map(|r| format!("{} (@{})", r.id, r.handle))
            .collect();
        let text = format!(
            "Started {} background subagent run(s): {}. The results arrive as a message when they finish; \
use action status with an id to check progress, or action steer to redirect a run.",
            outcome.ids.len(),
            handles.join(", ")
        );
        let mut details = call_details(&outcome.runs, outcome.mode);
        details["results"] = json!([]);
        details["asyncId"] = json!(outcome.ids[0]);
        details["asyncDir"] = json!(outcome.async_dir);
        if outcome.mode == "parallel" {
            // Paseo shows the children of a parallel call from these rows, and settles each one
            // from its `subagent_result` message.
            details["status"] = json!("started");
            details["children"] = crate::actions::children(&outcome.runs);
            mark_batch_children(&app, &outcome.ids);
        }
        return Ok(ToolResult::text(text).details(details));
    }
    let runs = outcome.runs;
    // A call whose runs all moved to the background reports like an async call, so Paseo and
    // other readers follow it through its directory and its notice.
    if !outcome.moved.is_empty() && outcome.moved.len() == runs.len() {
        let dir = runs
            .first()
            .map(|r| r.async_dir.clone())
            .unwrap_or_default();
        let mut details = call_details(&runs, outcome.mode);
        details["results"] = json!([]);
        details["asyncId"] = json!(outcome.moved[0]);
        details["asyncDir"] = json!(dir);
        details["movedToBackground"] = json!(outcome.moved);
        if outcome.mode == "parallel" {
            details["status"] = json!("started");
            details["children"] = crate::actions::children(&runs);
            mark_batch_children(&app, &outcome.moved);
        }
        let text = format!(
            "The user moved {} to the background; the results arrive as a message when they finish. \
Use action status with an id to check progress, or action steer to redirect a run.",
            outcome.moved.join(", ")
        );
        return Ok(ToolResult::text(text).details(details));
    }
    let mut details = call_details(&runs, outcome.mode);
    if outcome.mode == "parallel" {
        add_batch_fields(&mut details, &runs);
        mark_batch_children(&app, &outcome.moved);
    }
    let mut text = render::final_text(&runs);
    if !outcome.moved.is_empty() {
        text = format!(
            "The user moved {} to the background; their results arrive as a message.\n\n{text}",
            outcome.moved.join(", ")
        );
        details["movedToBackground"] = json!(outcome.moved);
    }
    let failed = runs.iter().all(|r| r.status != Status::Completed) && outcome.moved.is_empty();
    let result = ToolResult::text(text).details(details);
    Ok(if failed { result.failed() } else { result })
}
