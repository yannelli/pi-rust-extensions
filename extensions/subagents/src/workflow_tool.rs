//! The `subagent_workflow` tool and the `--subagent-workflow` flag.

use pi_ext_sdk::CancellationToken;
use pi_ext_sdk::prelude::*;
use serde::Deserialize;

use crate::app::App;
use crate::config::WorkflowDocs;
use crate::workflow::{
    DOCS, FLAG, SKILL, TOOL, global_dir, list, project_dir, report_text, source_from, start,
    status_json,
};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Params {
    pub action: Option<String>,
    pub name: Option<String>,
    pub script: Option<String>,
    pub input: Option<Value>,
    #[serde(rename = "async")]
    pub background: Option<bool>,
    pub id: Option<String>,
    pub scope: Option<String>,
}

pub fn spec(docs: WorkflowDocs) -> ToolSpec {
    let usage = "Run a workflow script: deterministic JavaScript that starts subagents and combines their results \
(`agent`, `job`, `parallel`, `pipeline`, `verify`, `sh`, `validate`, nested `workflow`). Run a saved workflow by `name`, \
or pass `script` for a one-off. `input` becomes the script's `input`. Actions: run (default), list, get, save, status, stop.";
    let description = match docs {
        WorkflowDocs::Inline => format!("{usage}\n\n{DOCS}"),
        WorkflowDocs::Skill => format!(
            "{usage} Read the skill `{SKILL}` for the script API before you write a script."
        ),
        WorkflowDocs::Deferred => format!(
            "{usage} Find the script API with tool_search (\"subagent workflow script API\")."
        ),
    };
    ToolSpec::new(TOOL, description)
        .label("Workflow")
        .parameters(json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["run", "list", "get", "save", "status", "stop"] },
                "name": { "type": "string" },
                "script": { "type": "string" },
                "input": {},
                "async": { "type": "boolean" },
                "id": { "type": "string" },
                "scope": { "type": "string", "enum": ["global", "project"] }
            }
        }))
        .prompt_snippet("Run deterministic multi-agent workflow scripts")
}

fn progress_text(app: &App, id: &str) -> String {
    let Some(run) = app.workflows.get(id) else {
        return String::new();
    };
    let mut lines = vec![format!(
        "workflow {} ({}) · {}",
        run.name,
        run.id,
        run.status.as_str()
    )];
    let tail = run.log.len().saturating_sub(8);
    lines.extend(run.log[tail..].iter().map(|l| format!("  {l}")));
    let runs = crate::actions::collect(app, &run.runs);
    let active: Vec<_> = runs.iter().filter(|r| r.status.is_active()).collect();
    for r in active {
        lines.push(format!(
            "  {} @{} {} · {}",
            r.status.glyph(),
            r.handle,
            r.agent,
            crate::ui::status::activity(r)
        ));
    }
    lines.join("\n")
}

pub async fn execute_tool(app: App, params: Params, ctx: ToolCtx) -> Result<ToolResult> {
    let host = ctx.host().clone();
    app.remember(&host);
    let config = app.config(&host);
    let action = params.action.as_deref().unwrap_or("run");
    Ok(match action {
        "list" => {
            let all = list(&app, &host);
            if all.is_empty() {
                ToolResult::text("No saved workflows. Save one with action save, or pass `script`.")
            } else {
                let lines: Vec<String> = all
                    .iter()
                    .map(|w| {
                        format!(
                            "- {} ({}): {}",
                            w["name"].as_str().unwrap_or(""),
                            w["origin"].as_str().unwrap_or(""),
                            w["description"].as_str().unwrap_or("")
                        )
                    })
                    .collect();
                ToolResult::text(lines.join("\n")).details(json!({ "workflows": all }))
            }
        }
        "get" => match source_from(&app, &host, params.name.as_deref(), None) {
            Ok(source) => ToolResult::text(source.code.clone()).details(
                json!({ "name": source.name, "origin": source.origin, "path": source.path }),
            ),
            Err(err) => ToolResult::error(err),
        },
        "save" => save(&host, &params),
        "status" => ToolResult::text(match params.id.as_deref() {
            Some(id) => progress_text(&app, id),
            None => app
                .workflows
                .all()
                .iter()
                .map(|w| progress_text(&app, &w.id))
                .collect::<Vec<_>>()
                .join("\n\n"),
        })
        .details(status_json(&app, params.id.as_deref())),
        "stop" => match params.id.as_deref() {
            Some(id) if app.workflows.stop(id) => {
                ToolResult::text(format!("Stopping workflow {id}."))
            }
            _ => ToolResult::error("No running workflow with that id."),
        },
        "run" => {
            if config.block_main_spawn && !crate::command::Nesting::from_env().is_child() {
                return Ok(ToolResult::error(
                    "The main agent cannot start subagents here (blockMainSpawn is on).",
                ));
            }
            let source = match source_from(
                &app,
                &host,
                params.name.as_deref(),
                params.script.as_deref(),
            ) {
                Ok(source) => source,
                Err(err) => return Ok(ToolResult::error(err)),
            };
            if let Err(err) = pi_ext_script::compile(&source.code) {
                return Ok(ToolResult::error(format!("Syntax error at {err}")));
            }
            let background = params.background.unwrap_or(config.async_by_default);
            let cancel = if background {
                CancellationToken::new()
            } else {
                ctx.cancel_token().child_token()
            };
            let input = params.input.clone().unwrap_or(Value::Null);
            let tool_call = Some(ctx.tool_call_id().to_owned()).filter(|id| !id.is_empty());
            let (id, handle) = start(
                &app,
                &host,
                source.clone(),
                input,
                background,
                cancel,
                tool_call,
            )
            .await;
            if background {
                return Ok(ToolResult::text(format!(
                    "Started workflow {} ({id}) in the background; the result arrives as a message.",
                    source.name
                ))
                .details(status_json(&app, Some(&id))));
            }
            let mut handle = handle;
            let mut last = String::new();
            let result = loop {
                tokio::select! {
                    result = &mut handle => break result.unwrap_or_else(|err| Err(err.to_string())),
                    () = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                        let text = progress_text(&app, &id);
                        if text != last {
                            let _ = ctx.update(ToolResult::text(text.clone()));
                            last = text;
                        }
                    }
                }
            };
            let text = report_text(&source.name, &id, &result);
            let details = status_json(&app, Some(&id));
            match result {
                Ok(_) => ToolResult::text(text).details(details),
                Err(_) => ToolResult::text(text).details(details).failed(),
            }
        }
        other => ToolResult::error(format!(
            "Unknown action \"{other}\". Use run, list, get, save, status, or stop."
        )),
    })
}

fn save(host: &Host, params: &Params) -> ToolResult {
    let (Some(name), Some(script)) = (params.name.as_deref(), params.script.as_deref()) else {
        return ToolResult::error("save needs `name` and `script`.");
    };
    let name = crate::registry::sanitize_name(name);
    if name.is_empty() {
        return ToolResult::error("The name needs letters or digits.");
    }
    if let Err(err) = pi_ext_script::compile(script) {
        return ToolResult::error(format!("Syntax error at {err}"));
    }
    let dir = match params.scope.as_deref() {
        Some("project") => {
            if !crate::app::project_trusted(host) {
                return ToolResult::error("The project is not trusted; save with scope global.");
            }
            project_dir(&host.project_dir())
        }
        _ => global_dir(&host.agent_dir()),
    };
    let path = dir.join(format!("{name}.js"));
    match crate::registry::write_atomic(&path, script) {
        Ok(()) => ToolResult::text(format!("Saved workflow {name} to {}.", path.display())),
        Err(err) => ToolResult::error(format!("Cannot save: {err}")),
    }
}

/// `--subagent-workflow <name|file>`: in a session with a UI the workflow starts in the
/// background at startup. Without a UI (print mode) it runs when the prompt arrives, with the
/// prompt as its `input`, and the agent then reports its result.
pub async fn run_flag(app: &App, host: &Host, prompt: &str) -> Option<String> {
    let name = host.snapshot()?.flag_str(FLAG)?.to_owned();
    if app.config(host).workflows == Some(false) {
        return Some(format!(
            "The --{FLAG} flag needs workflows on (config workflows: false)."
        ));
    }
    let source = match source_from(app, host, Some(&name), None) {
        Ok(source) => source,
        Err(err) => return Some(err),
    };
    let input = if prompt.trim().is_empty() {
        Value::Null
    } else {
        json!(prompt)
    };
    let (id, handle) = start(
        app,
        host,
        source.clone(),
        input,
        false,
        CancellationToken::new(),
        None,
    )
    .await;
    let result = handle.await.unwrap_or_else(|err| Err(err.to_string()));
    Some(report_text(&source.name, &id, &result))
}
