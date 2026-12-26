//! The methods of the `subagents:rpc` protocol (version 1). See [`crate::bus`] for the envelope.

use pi_ext_sdk::prelude::*;

use crate::app::App;
use crate::bus::{RpcError, run_json};
use crate::spawn::{self, Caller, Origin};
use crate::tool::{Params, request_of};

pub const METHODS: [&str; 18] = [
    "version",
    "agents.list",
    "runs.list",
    "runs.get",
    "runs.output",
    "runs.spawn",
    "runs.steer",
    "runs.stop",
    "runs.resume",
    "runs.background",
    "workflows.list",
    "workflows.run",
    "workflows.status",
    "workflows.stop",
    "schedules.list",
    "schedules.create",
    "schedules.cancel",
    "events.channels",
];

fn params_of(params: &Value) -> Result<Params, RpcError> {
    let params = if params.is_null() {
        json!({})
    } else {
        params.clone()
    };
    serde_json::from_value(params).map_err(|err| RpcError::new("bad_request", err.to_string()))
}

fn need<'a>(params: &'a Value, key: &str) -> Result<&'a str, RpcError> {
    params[key]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| RpcError::new("bad_request", format!("{key} is required")))
}

fn tool_result(result: ToolResult) -> Result<Value, RpcError> {
    let value = serde_json::to_value(&result).unwrap_or(Value::Null);
    let text: String = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect();
    if value["isError"].as_bool() == Some(true) {
        return Err(RpcError::new("failed", text));
    }
    Ok(json!({ "text": text, "details": value["details"] }))
}

pub async fn call(app: &App, host: &Host, method: &str, params: &Value) -> Result<Value, RpcError> {
    app.remember(host);
    match method {
        "version" => Ok(json!({ "version": crate::bus::VERSION, "methods": METHODS })),
        "events.channels" => Ok(
            json!({ "events": crate::bus::EVENT_CHANNEL, "rpc": crate::bus::RPC_CHANNEL,
            "reply": crate::bus::RPC_REPLY, "start": crate::jobs::START_CHANNEL, "stop": crate::jobs::STOP_CHANNEL }),
        ),
        "agents.list" => {
            let config = app.config(host);
            let agents: Vec<Value> = app
                .agents(host)
                .iter()
                .map(|a| {
                    let mut row = serde_json::to_value(a).unwrap_or(Value::Null);
                    row["enabled"] = json!(crate::resolve::enabled(a, &config));
                    row
                })
                .collect();
            Ok(json!({ "agents": agents }))
        }
        "runs.list" => {
            let active = params["active"].as_bool().unwrap_or(false);
            let runs: Vec<Value> = app
                .runs
                .all()
                .iter()
                .filter(|r| !active || r.status.is_active())
                .map(run_json)
                .collect();
            Ok(json!({ "runs": runs }))
        }
        "runs.get" => {
            let id = need(params, "id")?;
            let run = app
                .runs
                .find(id)
                .ok_or_else(|| RpcError::new("not_found", format!("no run {id}")))?;
            let mut row = run_json(&run);
            row["output"] = json!(run.result_text());
            row["structured"] = run.progress.structured.clone().unwrap_or(Value::Null);
            Ok(row)
        }
        "runs.output" => {
            let p = params_of(params)?;
            tool_result(crate::actions::output(
                app,
                p.id.as_deref(),
                p.offset,
                p.limit,
            ))
        }
        "runs.spawn" | "runs.resume" => {
            let mut p = params_of(params)?;
            if method == "runs.resume" {
                p.resume = Some(need(params, "id")?.to_owned());
            }
            let mut request = request_of(&p).map_err(|err| RpcError::new("bad_request", err))?;
            request.background = Some(p.background.unwrap_or(true));
            let outcome = spawn::spawn(app, Caller::new(host, Origin::Rpc), request)
                .await
                .map_err(|err| RpcError::new("failed", err))?;
            let runs: Vec<Value> = outcome.runs.iter().map(run_json).collect();
            Ok(json!({ "ids": outcome.ids, "background": outcome.background, "runs": runs }))
        }
        "runs.steer" => {
            let id = need(params, "id")?;
            let message = need(params, "message")?;
            let from = params["from"].as_str().unwrap_or("extension");
            crate::actions::steer(app, host, id, message, from)
                .map(|text| json!({ "text": text }))
                .map_err(|err| RpcError::new("failed", err))
        }
        "runs.stop" => {
            let id = need(params, "id")?;
            tool_result(crate::actions::stop(app, Some(id)))
        }
        "runs.background" => {
            let id = need(params, "id")?;
            let run = app
                .runs
                .find(id)
                .ok_or_else(|| RpcError::new("not_found", format!("no run {id}")))?;
            let moved = crate::actions::background(app, host, &[run.id]);
            Ok(json!({ "moved": moved }))
        }
        "workflows.list" => Ok(json!({ "workflows": crate::workflow::list(app, host) })),
        "workflows.run" => {
            let started = crate::workflow::start_from_params(app, host, params, Origin::Rpc)
                .await
                .map_err(|err| RpcError::new("failed", err))?;
            Ok(started)
        }
        "workflows.status" => Ok(crate::workflow::status_json(app, params["id"].as_str())),
        "workflows.stop" => {
            let id = need(params, "id")?;
            if app.workflows.stop(id) {
                Ok(json!({ "stopping": id }))
            } else {
                Err(RpcError::new(
                    "not_found",
                    format!("no running workflow {id}"),
                ))
            }
        }
        "schedules.list" => tool_result(crate::schedule::list_result(app, host)),
        "schedules.create" => {
            let p = params_of(params)?;
            let schedule = p
                .schedule
                .clone()
                .ok_or_else(|| RpcError::new("bad_request", "schedule is required"))?;
            let request = request_of(&p).map_err(|err| RpcError::new("bad_request", err))?;
            tool_result(crate::schedule::create_result(
                app,
                host,
                &schedule,
                &request,
                Origin::Rpc,
            ))
        }
        "schedules.cancel" => tool_result(crate::schedule::cancel_result(
            app,
            host,
            params["id"].as_str(),
        )),
        other => Err(RpcError::new(
            "bad_request",
            format!("unknown method {other}"),
        )),
    }
}
