//! The extension's `pi.events` surface. `subagents:event` carries versioned lifecycle, usage,
//! workflow, and schedule events. `subagents:rpc` takes versioned requests from other extensions
//! and answers on the request's `replyTo` channel, else `subagents:rpc:reply`.

use std::sync::{Arc, Mutex};

use pi_ext_sdk::prelude::*;
use tokio::sync::mpsc;

use crate::app::App;
use crate::runs::Run;
use crate::stream::Usage;

pub const EVENT_CHANNEL: &str = "subagents:event";
pub const RPC_CHANNEL: &str = "subagents:rpc";
pub const RPC_REPLY: &str = "subagents:rpc:reply";
pub const VERSION: u64 = 1;

type Sender = mpsc::UnboundedSender<(String, Value)>;

/// Emits events in order from one task, so callers never wait for pi.
#[derive(Clone, Default)]
pub struct Bus(Arc<Mutex<Option<Sender>>>);

impl Bus {
    pub fn emit(&self, host: &Host, channel: &str, data: Value) {
        let mut sender = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let tx = sender.get_or_insert_with(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<(String, Value)>();
            let host = host.clone();
            tokio::spawn(async move {
                while let Some((channel, data)) = rx.recv().await {
                    if let Err(err) = host.emit(&channel, data).await {
                        pi_ext_sdk::debug!("{channel} emit failed: {}", err.message());
                    }
                }
            });
            tx
        });
        let _ = tx.send((channel.to_owned(), data));
    }
}

/// The public fields of a run, as events and RPC answers carry them.
pub fn run_json(run: &Run) -> Value {
    json!({
        "id": run.id,
        "handle": run.handle,
        "agent": run.agent,
        "task": run.task,
        "status": run.status,
        "background": run.background,
        "detached": run.detached,
        "owner": run.owner,
        "model": run.progress.model.clone().or_else(|| run.model.clone()),
        "thinking": run.thinking,
        "turns": run.progress.turns,
        "tools": run.progress.tools.len(),
        "currentTool": run.progress.current_tool().map(|c| &c.name),
        "usage": run.progress.usage,
        "nestedUsage": run.progress.nested,
        "totalUsage": run.total_usage(),
        "contextTokens": run.progress.context_tokens,
        "children": run.progress.children,
        "durationMs": run.elapsed().as_millis() as u64,
        "sessionFile": run.session_file,
        "cwd": run.cwd,
        "workflow": run.workflow,
        "workflowName": run.workflow_name,
        "toolCallId": run.tool_call_id,
        "resumedFrom": run.resumed_from,
        "worktree": run.worktree,
        "verify": run.progress.verify,
        "limit": run.progress.limit,
        "notes": run.notes,
        "todo": run.todo(),
        "todoId": run.todo_id,
    })
}

/// `run.queued`, `run.started`, `run.steered`, `run.backgrounded`, `run.finished`, and the
/// others, with the run's fields. A finished run also carries its output.
pub fn run_event(app: &App, host: &Host, kind: &str, id: &str) {
    let Some(run) = app.runs.get(id) else {
        return;
    };
    // The runner writes the state of a detached run.
    if !run.detached {
        crate::store::write_state(&crate::store::runs_root(&host.agent_dir()), &run);
    }
    let mut data = json!({ "v": VERSION, "type": kind, "run": run_json(&run) });
    if kind == "run.finished" {
        data["run"]["output"] = json!(run.progress.output());
        data["run"]["structured"] = run.progress.structured.clone().unwrap_or(Value::Null);
    }
    app.bus.emit(host, EVENT_CHANNEL, data);
}

/// `run.usage` after each assistant message of a child: that message's tokens and cost, and the
/// run's totals.
pub fn usage_event(app: &App, host: &Host, id: &str, usage: &Usage) {
    let Some(run) = app.runs.get(id) else {
        return;
    };
    let data = json!({
        "v": VERSION, "type": "run.usage", "id": run.id, "agent": run.agent,
        "model": run.progress.model, "message": usage, "total": run.total_usage(),
        "contextTokens": run.progress.context_tokens,
    });
    app.bus.emit(host, EVENT_CHANNEL, data);
}

/// `workflow.*` and `schedule.*` events.
pub fn emit(app: &App, host: &Host, kind: &str, mut data: Value) {
    if let Some(map) = data.as_object_mut() {
        map.insert("v".into(), json!(VERSION));
        map.insert("type".into(), json!(kind));
    }
    app.bus.emit(host, EVENT_CHANNEL, data);
}

/// An RPC error with a code: `bad_request`, `unsupported_version`, `not_found`, `failed`.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: &'static str,
    pub message: String,
}

impl RpcError {
    pub fn new(code: &'static str, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
        }
    }
}

/// Answers the requests on `subagents:rpc` until shutdown.
pub async fn serve(app: App, host: Host) -> Result<()> {
    let mut requests = match host.subscribe(RPC_CHANNEL).await {
        Ok(subscription) => subscription,
        Err(err) => {
            pi_ext_sdk::debug!("subagents: no RPC subscription: {}", err.message());
            return Ok(());
        }
    };
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            if request.get("method").is_none() {
                continue;
            }
            let (app, host) = (app.clone(), host.clone());
            tokio::spawn(async move {
                let reply_to = request["replyTo"]
                    .as_str()
                    .filter(|c| !c.is_empty())
                    .unwrap_or(RPC_REPLY)
                    .to_owned();
                let reply = answer(&app, &host, &request).await;
                app.bus.emit(&host, &reply_to, reply);
            });
        }
    });
    Ok(())
}

async fn answer(app: &App, host: &Host, request: &Value) -> Value {
    let id = request["id"].clone();
    let result = match request["v"].as_u64() {
        Some(VERSION) => match request["method"].as_str() {
            Some(method) => crate::rpc::call(app, host, method, &request["params"]).await,
            None => Err(RpcError::new("bad_request", "method must be a string")),
        },
        Some(other) => Err(RpcError::new(
            "unsupported_version",
            format!("version {other} is not supported; use {VERSION}"),
        )),
        None => Err(RpcError::new("bad_request", format!("v must be {VERSION}"))),
    };
    match result {
        Ok(result) => json!({ "v": VERSION, "id": id, "ok": true, "result": result }),
        Err(err) => json!({ "v": VERSION, "id": id, "ok": false,
            "error": { "code": err.code, "message": err.message } }),
    }
}
