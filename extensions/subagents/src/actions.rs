//! The tool actions besides running: `list`, `status`, `output`, `steer`, `stop`, and
//! `background`; run details; and the completion notices of background runs.

use std::path::PathBuf;
use std::time::Instant;

use pi_ext_sdk::DeliverAs;
use pi_ext_sdk::prelude::*;
use tokio::task::JoinSet;

use crate::agent::AgentDef;
use crate::app::App;
use crate::jobs::Started;
use crate::messaging::{self, KIND_STEER, Letter};
use crate::render;
use crate::resolve::{Origin, choose_model};
use crate::runs::{Run, Status};
use crate::store;

/// The custom message type of finished background runs, as pi-subagents names it.
pub const NOTIFY_TYPE: &str = "subagent-notify";
const DELIVERY_ATTEMPTS: u32 = 6;
const OUTPUT_PAGE: usize = 20_000;

pub async fn list_agents(
    app: &App,
    host: &Host,
    agents: &[AgentDef],
    config: &crate::config::Config,
) -> ToolResult {
    let available = if agents.iter().any(|a| a.model.is_some()) {
        app.available_models(host).await
    } else {
        Vec::new()
    };
    let mut details = json!({ "agents": agents });
    let lines: Vec<String> = agents
        .iter()
        .enumerate()
        .map(|(index, a)| {
            let source = match &a.package {
                Some(package) => format!("package {package}"),
                None => a.source.label().to_owned(),
            };
            let off = if crate::resolve::enabled(a, config) {
                ""
            } else {
                ", disabled"
            };
            let mut model = a.model_label();
            if let Some(pin) = &a.model
                && let Err(error) = choose_model(pin, Origin::Profile, &available, &[], &[])
            {
                model.push_str(" (unavailable)");
                details["agents"][index]["modelError"] = json!(error);
            }
            format!(
                "- {} ({source}{off}): {} [tools: {}; model: {model}]",
                a.name,
                a.description,
                a.tools_label()
            )
        })
        .collect();
    ToolResult::text(lines.join("\n")).details(details)
}

pub fn status(app: &App, id: Option<&str>) -> ToolResult {
    let runs: Vec<Run> = match id {
        Some(id) => app.runs.find(id).into_iter().collect(),
        None => app.runs.all(),
    };
    if runs.is_empty() {
        return ToolResult::text(match id {
            Some(id) => format!("No run {id}."),
            None => "No subagent runs.".into(),
        });
    }
    let text = if id.is_some() {
        render::final_text(&runs)
    } else {
        render::progress_text(&runs)
    };
    ToolResult::text(text).details(run_details(&runs))
}

/// The whole answer of a run, a page at a time: `offset` and `limit` in characters.
pub fn output(
    app: &App,
    id: Option<&str>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> ToolResult {
    let Some(id) = id else {
        return ToolResult::error("output needs `id`.");
    };
    let Some(run) = app.runs.find(id).or_else(|| stored_run(app, id)) else {
        return ToolResult::error(format!("No run {id}."));
    };
    let text = run.result_text();
    let total = text.chars().count();
    let offset = offset.unwrap_or(0).min(total);
    let limit = limit.unwrap_or(OUTPUT_PAGE).max(1);
    let page: String = text.chars().skip(offset).take(limit).collect();
    let end = offset + page.chars().count();
    let mut shown = page;
    if end < total {
        shown.push_str(&format!(
            "\n\n[{end} of {total} characters; continue with offset {end}]"
        ));
    }
    let details = json!({
        "id": run.id, "handle": run.handle, "status": run.status, "offset": offset, "end": end,
        "total": total, "structured": run.progress.structured, "sessionFile": run.session_file,
    });
    ToolResult::text(shown).details(details)
}

/// A finished run of an earlier pi process, from its run directory.
fn stored_run(app: &App, key: &str) -> Option<Run> {
    let root = store::runs_root(&app.agent_dir()?);
    let meta = crate::jobs::read_meta(app, &root, key)?;
    let mut run = Run::from_meta(&meta, true);
    let report: Option<crate::call::Report> =
        crate::call::read_json(&root.join(&meta.id).join(crate::call::RESULT_FILE));
    match report.and_then(|r| r.runs.into_iter().find(|r| r.id == meta.id)) {
        Some(report) => {
            run.status = report.status;
            run.progress = report.progress;
            run.exit_code = report.exit_code;
        }
        None => {
            let mut transcript = crate::transcript::Transcript::new(&meta.session_file);
            transcript.refresh();
            let last = transcript.items.iter().rev().find_map(|item| match item {
                crate::transcript::Item::Assistant { text, .. } if !text.trim().is_empty() => {
                    Some(text.clone())
                }
                _ => None,
            });
            run.status = Status::Completed;
            run.progress.final_text = last;
        }
    }
    run.finished = Some(Instant::now());
    Some(run)
}

pub fn stop(app: &App, id: Option<&str>) -> ToolResult {
    let Some(id) = id else {
        return ToolResult::error("stop needs `id`.");
    };
    match app.runs.find(id) {
        Some(run) if app.runs.cancel(&run.id) => {
            ToolResult::text(format!("Stopping run {} ({}).", run.id, run.handle))
        }
        _ => ToolResult::error(format!("Run {id} is not running.")),
    }
}

/// Sends `message` to an active run; it arrives after the run's current tool call.
pub fn steer(
    app: &App,
    host: &Host,
    id: &str,
    message: &str,
    from: &str,
) -> std::result::Result<String, String> {
    if message.trim().is_empty() {
        return Err("steer needs `message`.".into());
    }
    let run = app.runs.find(id).ok_or_else(|| format!("No run {id}."))?;
    if !run.status.is_active() {
        return Err(format!(
            "Run {} is {}; use action resume to continue it.",
            run.handle,
            run.status.as_str()
        ));
    }
    let letter = Letter {
        from: from.to_owned(),
        agent: "parent".into(),
        text: message.trim().to_owned(),
        sent_at: messaging::now_ms(),
        kind: Some(KIND_STEER.into()),
    };
    messaging::post(
        &messaging::mailbox_root(&host.agent_dir()),
        &run.id,
        &letter,
    )
    .map_err(|err| format!("Cannot send: {err}"))?;
    crate::bus::run_event(app, host, "run.steered", &run.id);
    let when = if run.status == Status::Queued {
        "when it starts"
    } else {
        "after its current tool call"
    };
    Ok(format!(
        "Sent to {} ({}); it reads the message {when}.",
        run.handle, run.id
    ))
}

/// Moves active foreground runs to the background; the waiting call returns, and the results
/// arrive as a message.
pub fn background(app: &App, host: &Host, ids: &[String]) -> Vec<String> {
    let moved: Vec<String> = ids
        .iter()
        .filter(|id| app.runs.to_background(id))
        .cloned()
        .collect();
    for id in &moved {
        crate::bus::run_event(app, host, "run.backgrounded", id);
    }
    if !moved.is_empty() {
        app.start_widget(host);
    }
    moved
}

/// Waits for the runs of one background call, rewrites `<asyncDir>/status.json` after each run
/// ends, and queues the completion notice.
pub async fn report_when_done(
    app: App,
    host: Host,
    mode: &'static str,
    async_dir: PathBuf,
    started: Vec<Started>,
) {
    let ids: Vec<String> = started.iter().map(|s| s.id.clone()).collect();
    let mut pending = JoinSet::new();
    for s in started {
        pending.spawn(s.handle);
    }
    while pending.join_next().await.is_some() {
        store::write_status(&async_dir, &collect(&app, &ids));
    }
    let _ = app.draw_widget(&host).await;
    app.outbox.push(collect(&app, &ids), mode);
    flush_later(app, host).await;
}

/// Sends the waiting notices once the batch window passed without a newer one. The detached
/// tracker may send them first, merged with its own; then this finds nothing.
pub async fn flush_later(app: App, host: Host) {
    let window = std::time::Duration::from_millis(app.config(&host).batch_ms);
    tokio::time::sleep(window + std::time::Duration::from_millis(50)).await;
    if let Some((runs, mode)) = app.outbox.take_ready(window, false)
        && !send_notices(&host, runs.clone(), mode).await
    {
        app.outbox.push(runs, mode);
    }
}

/// The `subagent-notify` message of finished runs.
pub fn notify_message(runs: &[Run], mode: &str) -> CustomMessage {
    CustomMessage::new(NOTIFY_TYPE, notify_text(runs))
        .display(true)
        .details(call_details(runs, mode))
        .deliver_as(DeliverAs::FollowUp)
        .trigger_turn(true)
}

/// The `agent:wake` data that tells a sleeping agent that background results arrived.
pub fn wake_data(source: &str) -> Value {
    json!({ "source": source, "reason": "background results arrived" })
}

/// Sends `message`, retrying with backoff while pi does not accept it (for example during
/// `/reload`), then emits `agent:wake` so a sleeping agent sees it at once.
pub async fn deliver_with_retry(host: &Host, message: CustomMessage, source: &str) -> bool {
    let mut delay = std::time::Duration::from_millis(500);
    for attempt in 1..=DELIVERY_ATTEMPTS {
        match host.send_message(message.clone()).await {
            Ok(()) => {
                let _ = host.emit(messaging::WAKE_CHANNEL, wake_data(source)).await;
                return true;
            }
            Err(err) if attempt == DELIVERY_ATTEMPTS => {
                pi_ext_sdk::warn!("cannot deliver the subagent result: {}", err.message());
            }
            Err(_) => {
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
        }
    }
    false
}

/// The runs grouped by outcome (completed, failed, stopped), in that order. Clients such as
/// Paseo give every run of one notice the status of its header, so a batch goes out as one
/// notice per outcome.
pub fn by_outcome(runs: Vec<Run>) -> Vec<Vec<Run>> {
    let mut groups: Vec<Vec<Run>> = vec![Vec::new(), Vec::new(), Vec::new()];
    for run in runs {
        let group = match run.status {
            Status::Completed => 0,
            Status::Cancelled => 2,
            _ => 1,
        };
        groups[group].push(run);
    }
    groups.into_iter().filter(|g| !g.is_empty()).collect()
}

/// The custom message type that settles a child of a batch result.
pub const RESULT_TYPE: &str = "subagent_result";

/// The `subagent_result` message of a finished batch child: hidden, short, and without a turn.
pub fn result_message(run: &Run) -> CustomMessage {
    let status = match run.status {
        Status::Completed => "completed",
        Status::Cancelled => "cancelled",
        _ => "failed",
    };
    let mut details = json!({ "id": run.id, "status": status, "sessionFile": run.session_file });
    if run.status == Status::Failed {
        details["error"] = json!(
            run.progress
                .error
                .clone()
                .unwrap_or_else(|| "the run failed".into())
        );
    }
    CustomMessage::new(
        RESULT_TYPE,
        format!("Subagent run {} ({}) {status}.", run.id, run.agent),
    )
    .display(false)
    .details(details)
    .deliver_as(DeliverAs::FollowUp)
    .trigger_turn(false)
}

/// Sends the `subagent_result` messages of the batch children among `runs`.
pub async fn send_results(host: &Host, runs: &[Run]) {
    for run in runs.iter().filter(|r| r.batch_child) {
        if let Err(err) = host.send_message(result_message(run)).await {
            pi_ext_sdk::debug!("subagent_result of {} not sent: {}", run.id, err.message());
        }
    }
}

/// Sends the notices of finished runs, one per outcome; `false` when pi took none of them.
pub async fn send_notices(host: &Host, runs: Vec<Run>, mode: &str) -> bool {
    send_results(host, &runs).await;
    let mut sent = false;
    for group in by_outcome(runs) {
        let mode = if group.len() > 1 { "parallel" } else { mode };
        sent |= deliver_with_retry(host, notify_message(&group, mode), "subagents").await;
    }
    sent
}

/// The header line, then per run its directory and session file, then the run results.
pub fn notify_text(runs: &[Run]) -> String {
    let header = match (runs, store::call_state(runs)) {
        ([run], _) => format!(
            "Background task {}: **{}** ({})",
            outcome(run.status),
            run.agent,
            run.id
        ),
        (_, "complete") => format!("Background tasks completed ({}):", runs.len()),
        (_, state) => format!("Background tasks {state} ({}):", runs.len()),
    };
    let mut lines = vec![header];
    for run in runs {
        lines.push(format!(
            "Retention-managed async directory: {}",
            // Batch siblings share the call directory. Resumes reuse an older session file.
            run.call_dir().with_file_name(&run.id).display()
        ));
        lines.push(format!("Session file: {}", run.session_file.display()));
    }
    let summary: Vec<String> = runs
        .iter()
        .map(|r| {
            format!(
                "{} {} ({}, @{})",
                r.id,
                r.status.as_str(),
                r.agent,
                r.handle
            )
        })
        .collect();
    format!(
        "{}\n\nBackground subagent run(s) finished: {}. Continue a run with action resume and its id.\n\n{}",
        lines.join("\n"),
        summary.join(", "),
        render::final_text(runs)
    )
}

fn outcome(status: Status) -> &'static str {
    match status {
        Status::Cancelled => "stopped",
        Status::Completed => "completed",
        Status::Failed | Status::Running | Status::Queued => "failed",
    }
}

pub fn collect(app: &App, ids: &[String]) -> Vec<Run> {
    ids.iter().filter_map(|id| app.runs.get(id)).collect()
}

/// `{ runs }` with one entry per run.
pub fn run_details(runs: &[Run]) -> Value {
    let runs: Vec<Value> = runs
        .iter()
        .map(|r| {
            let mut row = crate::bus::run_json(r);
            row["tools"] = json!(r.progress.tools);
            row["output"] = json!(r.progress.output());
            row["exitCode"] = json!(r.exit_code);
            row["structured"] = r.progress.structured.clone().unwrap_or(Value::Null);
            row
        })
        .collect();
    json!({ "runs": runs })
}

/// [`run_details`] plus the fields of the pi-subagents result: `mode` (`single` or `parallel`),
/// `runId` for a single run, and `results` with one row per finished run.
pub fn call_details(runs: &[Run], mode: &str) -> Value {
    let mut details = run_details(runs);
    let results: Vec<Value> = runs
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.status.is_active())
        .map(|(index, r)| {
            let mut row = json!({
                "index": index, "agent": r.agent, "success": r.status == Status::Completed,
                "sessionFile": r.session_file,
            });
            if let Some(code) = r.exit_code {
                row["exitCode"] = json!(code);
            }
            row
        })
        .collect();
    details["mode"] = json!(mode);
    details["results"] = json!(results);
    if let ("single", [run]) = (mode, runs) {
        details["runId"] = json!(run.id);
        // The edxeth/pi-subagents single-run fields: Paseo reads them before the pi-subagents
        // shape, which shows no child for a resume that ran in the foreground. Only for a
        // finished run, so a background call still settles through its directory.
        if !run.status.is_active() {
            details["id"] = json!(run.id);
            details["name"] = json!(run.agent);
            details["agent"] = json!(run.agent);
            details["task"] = json!(run.task);
            details["status"] = json!(run.status);
            details["sessionFile"] = json!(run.session_file);
        }
    }
    details
}

/// Adds the batch fields of the edxeth/pi-subagents result, `status: "batch"` and `children`,
/// when every run wrote its session file. Paseo then shows each child and its session. Only
/// for finished foreground calls; a background batch returns `status: "started"` instead and
/// settles each child with a `subagent_result` message.
pub fn add_batch_fields(details: &mut Value, runs: &[Run]) {
    if !runs.iter().all(|r| r.session_file.is_file()) {
        return;
    }
    details["status"] = json!("batch");
    details["children"] = children(runs);
}

/// The `children` rows of a batch result; an active run is `started`.
pub fn children(runs: &[Run]) -> Value {
    runs.iter()
        .map(|r| {
            let status = if r.status.is_active() {
                json!("started")
            } else {
                json!(r.status)
            };
            json!({
                "id": r.id, "name": r.agent, "agent": r.agent, "task": r.task,
                "status": status, "sessionFile": r.session_file,
            })
        })
        .collect()
}
