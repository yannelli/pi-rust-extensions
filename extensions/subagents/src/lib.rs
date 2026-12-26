//! Subagents: run tasks in child pi processes with explore, build, advisor, general-purpose, and
//! custom agents, in the foreground, the background, in parallel, on schedules, and in scripted
//! workflows.

use std::process::ExitCode;

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{AutocompleteRequest, MessageRender};

pub mod actions;
pub mod active_work;
pub mod agent;
pub mod app;
pub mod bus;
pub mod call;
pub mod command;
mod commands;
pub mod config;
pub mod context;
pub mod defaults;
#[cfg(test)]
mod describe;
pub mod detached;
pub mod exec;
pub mod fork;
pub mod frontmatter;
pub mod gates;
pub mod headless;
pub mod jobs;
pub mod mentions;
pub mod messaging;
pub mod packages;
pub mod plan;
pub mod pool;
pub mod prompt_parts;
pub mod registry;
pub mod render;
pub mod resolve;
pub mod rpc;
pub mod runner;
pub mod runs;
pub mod runs_panel;
pub mod schedule;
pub mod spawn;
pub mod store;
pub mod stream;
mod todo;
pub mod tool;
pub mod transcript;
pub mod ui;
pub mod workflow;
pub mod workflow_host;
pub mod workflow_tool;
pub mod worktree;

use app::App;

/// The extension's name, and its first argument of `pi-rust-ext`.
pub const NAME: &str = "subagents";
pub const FLEET_KEY: &str = "alt+a";
pub const HANDOFF_KEY: &str = "alt+h";

/// The extension with every run in this process.
pub fn extension() -> Extension {
    build(App::default())
}

/// Registers `subagent` again with the schema of the current config, and the workflow tool when
/// workflows are on.
pub async fn register_tools(app: &App, host: &Host) {
    let config = app.config(host);
    let tool_app = app.clone();
    let registered = host
        .register_tool(
            tool::spec_for(&config),
            move |params: tool::Params, ctx: ToolCtx| tool::execute(tool_app.clone(), params, ctx),
        )
        .await;
    if let Err(err) = registered {
        pi_ext_sdk::debug!(
            "subagents: cannot register the subagent tool again: {}",
            err.message()
        );
    }
    if workflow::enabled(app, host).await {
        let flow_app = app.clone();
        let registered = host
            .register_tool(
                workflow_tool::spec(config.workflow_docs),
                move |params: workflow_tool::Params, ctx: ToolCtx| {
                    workflow_tool::execute_tool(flow_app.clone(), params, ctx)
                },
            )
            .await;
        if let Err(err) = registered {
            pi_ext_sdk::warn!(
                "subagents: cannot register {}: {}",
                workflow::TOOL,
                err.message()
            );
        }
    }
}

async fn on_session_start(app: App, host: Host) -> Result<()> {
    app.remember(&host);
    register_tools(&app, &host).await;
    bus::serve(app.clone(), host.clone()).await?;
    schedule::serve(app.clone(), host.clone()).await?;
    if host.has_ui()
        && let Some(name) = host
            .snapshot()
            .and_then(|s| s.flag_str(workflow::FLAG).map(str::to_owned))
    {
        let params = json!({ "name": name, "background": true });
        if let Err(err) =
            workflow::start_from_params(&app, &host, &params, spawn::Origin::User).await
        {
            host.notify_error(format!("--{}: {err}", workflow::FLAG))
                .await?;
        }
    }
    Ok(())
}

fn build(app: App) -> Extension {
    let tool_app = app.clone();
    let command_app = app.clone();
    let complete_app = app.clone();
    let prompt_app = app.clone();
    let discover_app = app.clone();
    let surface_app = app.clone();
    let sync_app = app.clone();
    let messaging_app = app.clone();
    let detached_app = app.clone();
    let start_app = app.clone();
    let fleet_app = app.clone();
    let handoff_app = app.clone();
    let mention_app = app.clone();
    let input_app = app.clone();
    let settle_app = app.clone();
    let notice_app = app.clone();
    let flow_notice_app = app.clone();
    let shutdown_app = app;
    Extension::new(NAME)
        .tool(tool::spec(), move |params: tool::Params, ctx: ToolCtx| {
            tool::execute(tool_app.clone(), params, ctx)
        })
        .prepare_arguments(tool::NAME, |args: Value, _host: Host| async move {
            Ok(tool::prepare(args))
        })
        .flag(FlagSpec::string(workflow::FLAG).description("Run a subagent workflow (name or .js file) at startup; in print mode the prompt is its input"))
        .command(
            "agents",
            "Subagents: agents and runs panel, `fleet`, `observe <id>`, `bg [id]`, `settings`, `schedules`, `workflows`, `enable|disable|eject <agent>`, `list`, `runs`",
            move |args: String, ctx: CommandCtx| commands::agents(command_app.clone(), args, ctx),
        )
        .completions("agents", move |prefix: String, host: Host| {
            let app = complete_app.clone();
            async move {
                let words = ["runs", "list", "fleet", "observe", "bg", "settings", "schedules", "workflows", "enable", "disable", "eject"];
                let names = app.agents(&host).into_iter().map(|a| a.name);
                let handles = app.runs.all().into_iter().map(|r| r.handle);
                let items = words
                    .iter()
                    .map(|w| (*w).to_owned())
                    .chain(ui::has_background(&host).await?.then(|| "background".to_owned()))
                    .chain(names)
                    .chain(handles)
                    .filter(|item| item.starts_with(prefix.trim()))
                    .map(pi_ext_sdk::CompletionItem::new)
                    .collect();
                Ok(Some(items))
            }
        })
        .shortcut(FLEET_KEY, "Subagents: focus the fleet", move |ctx: CommandCtx| {
            let app = fleet_app.clone();
            async move { ui::fleet::open(app, ctx.host().clone()).await }
        })
        .shortcut(HANDOFF_KEY, "Subagents: move the waiting foreground runs to the background", move |ctx: CommandCtx| {
            let app = handoff_app.clone();
            async move { handoff(&app, ctx.host()).await }
        })
        .autocomplete(&["@"], move |request: AutocompleteRequest, host: Host| {
            let app = mention_app.clone();
            async move { Ok(mentions::suggest(&app, &host, &request)) }
        })
        .on("input", move |ev: EventCtx| {
            let app = input_app.clone();
            async move { Ok(on_input(&app, &ev).await) }
        })
        .on("agent_before_settle", move |ev: EventCtx| {
            let app = settle_app.clone();
            async move { Ok(headless::before_settle(&app, &ev).await) }
        })
        .message_renderer(actions::NOTIFY_TYPE, move |render: MessageRender, host: Host| {
            let app = notice_app.clone();
            async move {
                let theme = app.theme(&host).await;
                Ok(ui::notice::runs_notice(&render.message["details"], render.width, render.options.expanded, &theme))
            }
        })
        .message_renderer(workflow::MESSAGE_TYPE, move |render: MessageRender, host: Host| {
            let app = flow_notice_app.clone();
            async move {
                let theme = app.theme(&host).await;
                Ok(ui::notice::workflow_notice(&render.message["details"], render.width, render.options.expanded, &theme))
            }
        })
        .on("before_agent_start", move |ev: EventCtx| {
            let app = prompt_app.clone();
            async move { Ok(advertise(&app, &ev)) }
        })
        .on("resources_discover", move |ev: EventCtx| {
            let app = discover_app.clone();
            async move { Ok(discover(&app, ev.host()).await) }
        })
        .on_surface(move |event: SurfaceEvent, host: Host| {
            let app = surface_app.clone();
            async move {
                let ours = matches!(event.widget_key(), Some(app::WIDGET | app::FLEET_WIDGET));
                if matches!(event, SurfaceEvent::Resize { .. }) && ours {
                    app.draw_widget(&host).await;
                }
                Ok(())
            }
        })
        .on_theme_change(move |_theme: Theme, _host: Host| {
            let app = start_app.clone();
            async move {
                *app.theme.lock().unwrap_or_else(|e| e.into_inner()) = None;
                Ok(())
            }
        })
        .on_start(move |host: Host| active_work::serve(sync_app.clone(), host))
        .on_start(move |host: Host| messaging::serve(messaging_app.clone(), host))
        .on_start(move |host: Host| detached::serve(detached_app.clone(), host))
        .on_start({
            let app = shutdown_app.clone();
            move |host: Host| store::serve(app.clone(), host)
        })
        .on_start({
            let app = shutdown_app.clone();
            move |host: Host| on_session_start(app.clone(), host)
        })
        .on_shutdown(move |host: Host| {
            let app = shutdown_app.clone();
            async move {
                messaging::close(&host);
                app.runs.cancel_in_process();
                let deadline = tokio::time::Instant::now() + exec::SHUTDOWN_WAIT;
                while app.runs.any_in_process_running() && tokio::time::Instant::now() < deadline {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                Ok(())
            }
        })
}

async fn on_input(app: &App, ev: &EventCtx) -> EventReply {
    let host = ev.host();
    if !host.has_ui()
        && host
            .snapshot()
            .is_some_and(|s| s.flag_str(workflow::FLAG).is_some())
        && !app.workflows_flag_done()
    {
        app.mark_workflows_flag_done();
        let prompt = ev.event()["text"].as_str().unwrap_or("");
        if let Some(report) = workflow_tool::run_flag(app, host, prompt).await {
            return EventReply::transform(format!(
                "{report}\n\nThe workflow above already ran (started with --{}). Report its result to the user; do not run it again.",
                workflow::FLAG
            ));
        }
    }
    mentions::route(app, ev)
}

/// Moves the runs of the newest waiting foreground call to the background.
async fn handoff(app: &App, host: &Host) -> Result<()> {
    let ids = app.foreground_calls.newest().unwrap_or_default();
    let moved = actions::background(app, host, &ids);
    if moved.is_empty() {
        host.notify_info("No foreground subagent run to move.")
            .await
    } else {
        host.notify_info(format!(
            "Moved {} to the background; the results arrive as a message.",
            moved.join(", ")
        ))
        .await
    }
}

/// `pi-rust-ext subagents`: the extension, whose `async` calls in a session with an id run
/// detached; `--detach <dir>` and `--runner <dir>` start and run such a call.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(3).map(String::as_str);
    match args.get(2).map(String::as_str) {
        Some(runner::DETACH_FLAG) => return runner::detach(dir),
        Some(runner::RUNNER_FLAG) => return runner::main(dir),
        _ => {}
    }
    let app = std::env::current_exe().map_or_else(|_| App::default(), App::with_runner);
    build(app).run()
}

async fn discover(app: &App, host: &Host) -> EventReply {
    let mut reply = context::discover(app, host);
    let config = app.config(host);
    if !workflow::enabled(app, host).await {
        return reply;
    }
    match config.workflow_docs {
        config::WorkflowDocs::Skill => match workflow::skill_dir(&host.agent_dir()) {
            Ok(dir) => reply = reply.with_result(json!({ "skillPaths": [dir] })),
            Err(err) => pi_ext_sdk::warn!("subagents: cannot write the workflow skill: {err}"),
        },
        config::WorkflowDocs::Deferred if context::host_supports(host) => {
            let mut entries = reply_entries(&reply);
            entries.push(workflow::docs_entry());
            reply = reply.with_result(json!({ "contextEntries": entries }));
        }
        _ => {}
    }
    reply
}

fn reply_entries(reply: &EventReply) -> Vec<Value> {
    let value = serde_json::to_value(reply).unwrap_or(Value::Null);
    value["result"]["contextEntries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Adds the `subagents` system prompt section when the `subagent` tool is active.
fn advertise(app: &App, ev: &EventCtx) -> EventReply {
    let host = ev.host();
    if !app.config(host).advertise {
        return EventReply::none();
    }
    let selected = ev
        .event()
        .pointer("/systemPromptOptions/selectedTools")
        .and_then(Value::as_array);
    let active = selected.is_none_or(|tools| tools.iter().any(|t| t == tool::NAME));
    if !active {
        return EventReply::none().with_section("subagents", None);
    }
    let config = app.config(host);
    let agents: Vec<_> = app
        .agents(host)
        .into_iter()
        .filter(|a| resolve::enabled(a, &config))
        .collect();
    let offered = app.offered.names().filter(|_| context::host_supports(host));
    EventReply::section(
        "subagents",
        context::prompt_section(&agents, offered.as_ref()),
    )
}
