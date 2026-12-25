//! `/agents` and its subcommands.

use pi_ext_sdk::prelude::*;

use crate::app::App;
use crate::{actions, config, registry, render, schedule, ui, workflow};

pub async fn agents(app: App, args: String, ctx: CommandCtx) -> Result<()> {
    let host = ctx.host().clone();
    app.remember(&host);
    let mut words = args.split_whitespace();
    let sub = words.next().unwrap_or("");
    let rest: Vec<&str> = words.collect();
    let arg = rest.join(" ");
    match sub {
        "fleet" => return ui::fleet::open(app, host).await,
        "settings" if host.has_ui() => return ui::settings::open(&app, &host).await,
        "observe" | "watch" => {
            return match app.runs.find(&arg) {
                Some(run) => ui::observer::open(app, host, run.id).await,
                None => host.notify_warning(format!("No run {arg}.")).await,
            };
        }
        "bg" | "background" => {
            let ids = match app.runs.find(&arg) {
                Some(run) => vec![run.id],
                None => app.foreground_calls.newest().unwrap_or_default(),
            };
            let moved = actions::background(&app, &host, &ids);
            let text = if moved.is_empty() {
                "No foreground run to move.".to_owned()
            } else {
                format!("Moved {} to the background.", moved.join(", "))
            };
            return host.notify_info(text).await;
        }
        "enable" | "disable" => return toggle_agent(&app, &host, &arg, sub == "enable").await,
        "eject" => return eject(&app, &host, &arg).await,
        "schedules" => {
            let result = schedule::list_result(&app, &host);
            return host.notify_info(result_text(&result)).await;
        }
        "workflows" => {
            let all = workflow::list(&app, &host);
            let mut lines: Vec<String> = all
                .iter()
                .map(|w| {
                    format!(
                        "{} ({}): {}",
                        w["name"].as_str().unwrap_or(""),
                        w["origin"].as_str().unwrap_or(""),
                        w["description"].as_str().unwrap_or("")
                    )
                })
                .collect();
            for run in app.workflows.all() {
                lines.push(format!("{} {} {}", run.id, run.name, run.status.as_str()));
            }
            let text = if lines.is_empty() {
                "No workflows.".to_owned()
            } else {
                lines.join("\n")
            };
            return host.notify_info(text).await;
        }
        _ => {}
    }
    if sub == "list" || sub == "settings" || !host.has_ui() {
        let config = app.config(&host);
        let text = if sub == "runs" {
            let runs = app.runs.all();
            if runs.is_empty() {
                "No subagent runs.".to_owned()
            } else {
                render::progress_text(&runs)
            }
        } else {
            result_text(&actions::list_agents(&app.agents(&host), &config))
        };
        return host.notify_info(text).await;
    }
    let start = match sub {
        "runs" => ui::Start::Runs,
        "" => ui::Start::Agents(None),
        name => ui::Start::Agents(Some(registry::sanitize_name(name))),
    };
    ui::open(app, host, start).await
}

fn result_text(result: &ToolResult) -> String {
    let value = serde_json::to_value(result).unwrap_or(Value::Null);
    value["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

async fn toggle_agent(app: &App, host: &Host, name: &str, enable: bool) -> Result<()> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || !app.agents(host).iter().any(|a| a.name == name) {
        return host.notify_warning(format!("No agent {name}.")).await;
    }
    let path = config::global_file(&host.agent_dir());
    let mut list: Vec<String> = config::from_map(&config::read(&path)).disabled_agents;
    list.retain(|n| *n != name);
    if !enable {
        list.push(name.clone());
    }
    let value = (!list.is_empty()).then(|| json!(list));
    match config::write_key(&path, "disabledAgents", value) {
        Ok(()) => {
            host.notify_info(format!(
                "{name} is {}.",
                if enable { "enabled" } else { "disabled" }
            ))
            .await
        }
        Err(err) => {
            host.notify_error(format!("Cannot write {}: {err}", path.display()))
                .await
        }
    }
}

async fn eject(app: &App, host: &Host, name: &str) -> Result<()> {
    let name = name.trim().to_ascii_lowercase();
    let Some(agent) = app.agents(host).into_iter().find(|a| a.name == name) else {
        return host.notify_warning(format!("No agent {name}.")).await;
    };
    if !agent.read_only() {
        return host
            .notify_warning(format!(
                "{name} is not a package agent; edit it in /agents."
            ))
            .await;
    }
    let dir = registry::agents_dir(&host.agent_dir());
    match registry::eject(&agent, &dir) {
        Ok(path) => {
            host.notify_info(format!(
                "Copied {name} to {}; the copy now overrides the package agent.",
                path.display()
            ))
            .await
        }
        Err(err) => {
            host.notify_error(format!("Cannot eject {name}: {err}"))
                .await
        }
    }
}
