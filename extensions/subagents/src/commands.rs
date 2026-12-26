//! `/agents` and its subcommands.

use pi_ext_sdk::prelude::*;

use crate::app::App;
use crate::{actions, config, registry, render, schedule, ui, workflow};

pub const USAGE: &str = "/agents [runs|settings|fleet|<agent>] · show|output|steer|stop|bg|resume <run> · \
settings · set <key> <value> [--project] · reset <key> [--project] · enable|disable|eject <agent> · schedules · workflows · list";

pub async fn agents(app: App, args: String, ctx: CommandCtx) -> Result<()> {
    let host = ctx.host().clone();
    app.remember(&host);
    let tui = crate::app::is_tui(&host);
    let mut words = args.split_whitespace();
    let sub = words.next().unwrap_or("");
    let rest: Vec<&str> = words.collect();
    let arg = rest.join(" ");
    match sub {
        "fleet" if tui => return ui::fleet::open(app, host).await,
        "observe" | "watch" if tui => {
            return match app.runs.find(&arg) {
                Some(run) => ui::observer::open(app, host, run.id).await,
                None => host.notify_warning(format!("No run {arg}.")).await,
            };
        }
        "fleet" => return say(&host, &runs_text(&app)).await,
        "show" | "observe" | "watch" | "output" => {
            let (id, offset) = split_offset(&rest);
            let result = if sub == "output" {
                actions::output(&app, Some(&id), offset, None)
            } else {
                actions::status(&app, Some(&id))
            };
            return say(&host, &result_text(&result)).await;
        }
        "steer" => {
            let Some((id, message)) = arg.split_once(char::is_whitespace) else {
                return host
                    .notify_warning("Usage: /agents steer <run> <message>")
                    .await;
            };
            let from = crate::spawn::owner(&host);
            return match actions::steer(&app, &host, id, message, &from) {
                Ok(text) => host.notify_info(text).await,
                Err(err) => host.notify_warning(err).await,
            };
        }
        "stop" => return say(&host, &result_text(&actions::stop(&app, Some(arg.trim())))).await,
        "resume" => {
            let Some((id, task)) = arg.split_once(char::is_whitespace) else {
                return host
                    .notify_warning("Usage: /agents resume <run> <task>")
                    .await;
            };
            let text = crate::mentions::resume_in_background(&app, &host, id, task).await;
            return host.notify_info(text).await;
        }
        "background" if tui && arg.is_empty() && ui::has_background(&host).await? => {
            return ui::show_background(&host).await;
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
        "settings" if tui && arg.is_empty() => {
            return ui::open(app, host, ui::Start::Settings).await;
        }
        "settings" | "config" => return say(&host, &ui::settings::text(&files(&host))).await,
        "set" | "reset" => return set(&app, &host, sub == "reset", &rest).await,
        "enable" | "disable" => return toggle_agent(&app, &host, &arg, sub == "enable").await,
        "eject" => return eject(&app, &host, &arg).await,
        "schedules" => {
            let result = schedule::list_result(&app, &host);
            return say(&host, &result_text(&result)).await;
        }
        "workflows" => return say(&host, &workflows_text(&app, &host)).await,
        "help" => return say(&host, USAGE).await,
        _ => {}
    }
    if sub == "list" || !tui {
        let config = app.config(&host);
        let text = match sub {
            "runs" => runs_text(&app),
            "" | "list" => {
                result_text(&actions::list_agents(&app, &host, &app.agents(&host), &config).await)
            }
            name => match app
                .agents(&host)
                .into_iter()
                .find(|a| a.name.eq_ignore_ascii_case(name))
            {
                Some(agent) => {
                    result_text(&actions::list_agents(&app, &host, &[agent], &config).await)
                }
                None => format!("No agent or command {name}.\n{USAGE}"),
            },
        };
        return say(&host, &text).await;
    }
    let start = match sub {
        "runs" => ui::Start::Runs,
        "" => ui::Start::Agents(None),
        name => ui::Start::Agents(Some(registry::sanitize_name(name))),
    };
    ui::open(app, host, start).await
}

/// A notice; long text goes out as one message so RPC and ACP clients show it whole.
async fn say(host: &Host, text: &str) -> Result<()> {
    host.notify_info(text).await
}

fn split_offset(rest: &[&str]) -> (String, Option<usize>) {
    let id = rest.first().copied().unwrap_or("").to_owned();
    (id, rest.get(1).and_then(|n| n.parse().ok()))
}

fn runs_text(app: &App) -> String {
    let runs = app.runs.all();
    if runs.is_empty() {
        "No subagent runs.".to_owned()
    } else {
        render::progress_text(&runs)
    }
}

fn workflows_text(app: &App, host: &Host) -> String {
    let all = workflow::list(app, host);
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
    if lines.is_empty() {
        "No workflows.".to_owned()
    } else {
        lines.join("\n")
    }
}

fn files(host: &Host) -> ui::settings::Files {
    ui::settings::Files::load(
        &host.agent_dir(),
        &host.project_dir(),
        crate::app::project_trusted(host),
    )
}

/// `/agents set <key> <value> [--project]` and `/agents reset <key> [--project]`.
async fn set(app: &App, host: &Host, reset: bool, rest: &[&str]) -> Result<()> {
    let project = rest.contains(&"--project");
    let words: Vec<&str> = rest.iter().copied().filter(|w| *w != "--project").collect();
    let Some(setting) = words.first().and_then(|key| ui::settings::find(key)) else {
        let usage = if reset {
            "/agents reset <key>"
        } else {
            "/agents set <key> <value>"
        };
        return host
            .notify_warning(format!(
                "Usage: {usage} [--project]. /agents settings lists the keys."
            ))
            .await;
    };
    let raw = if reset {
        String::new()
    } else {
        words[1..].join(" ")
    };
    if !reset && raw.trim().is_empty() {
        return host
            .notify_warning(format!("Give a value for {}.", setting.key))
            .await;
    }
    let value = match ui::settings::parse(setting, &raw) {
        Ok(value) => value,
        Err(err) => return host.notify_warning(err).await,
    };
    let scope = if project {
        ui::settings::Scope::Project
    } else {
        ui::settings::Scope::Global
    };
    let mut files = files(host);
    match files.write(scope, setting, value) {
        Ok(path) => {
            ui::settings::apply(app, host, setting.key).await;
            host.notify_info(format!(
                "{} is {} ({}).",
                setting.label,
                files.shown(setting),
                path.display()
            ))
            .await
        }
        Err(err) => host.notify_warning(err).await,
    }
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
