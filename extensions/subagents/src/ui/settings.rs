//! `/agents settings`: every config key in a menu, written to the global or the project file.

use pi_ext_sdk::prelude::*;
use serde_json::{Map, Value};

use crate::app::App;
use crate::config;

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Bool,
    Choice(&'static [&'static str]),
    Number,
    List,
}

pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// The value shown when no file sets the key.
    pub default: &'static str,
}

const fn s(key: &'static str, label: &'static str, kind: Kind, default: &'static str) -> Setting {
    Setting {
        key,
        label,
        kind,
        default,
    }
}

pub const SETTINGS: &[Setting] = &[
    s(
        "widget",
        "Status bar",
        Kind::Choice(&["background", "all", "off"]),
        "background",
    ),
    s("fleet", "Fleet roster", Kind::Bool, "true"),
    s("showCost", "Show cost", Kind::Bool, "false"),
    s("showModel", "Show model", Kind::Bool, "false"),
    s(
        "markdown",
        "Observer Markdown",
        Kind::Choice(&["assistant", "all", "off"]),
        "assistant",
    ),
    s(
        "mentions",
        "@ mentions",
        Kind::Choice(&["model", "direct", "off"]),
        "model",
    ),
    s(
        "asyncByDefault",
        "Background by default",
        Kind::Bool,
        "false",
    ),
    s("maxBackground", "Background limit", Kind::Number, "10"),
    s("maxForeground", "Foreground limit", Kind::Number, "4"),
    s("maxTasks", "Tasks per call", Kind::Number, "8"),
    s("defaultMaxTurns", "Default turn limit", Kind::Number, "0"),
    s("graceTurns", "Grace turns", Kind::Number, "2"),
    s("maxChildren", "Children per agent", Kind::Number, "10"),
    s("maxDepth", "Nesting depth", Kind::Number, "2"),
    s("blockMainSpawn", "Block main agent", Kind::Bool, "false"),
    s(
        "toolSpec",
        "Tool schema",
        Kind::Choice(&["compact", "full"]),
        "compact",
    ),
    s(
        "workflows",
        "Workflows",
        Kind::Choice(&["auto", "true", "false"]),
        "auto",
    ),
    s(
        "workflowDocs",
        "Workflow docs",
        Kind::Choice(&["inline", "skill", "deferred"]),
        "inline",
    ),
    s("scheduling", "Scheduling", Kind::Bool, "true"),
    s("worktrees", "Worktrees", Kind::Bool, "true"),
    s(
        "unknownAgent",
        "Unknown agents",
        Kind::Choice(&["fallback", "fail"]),
        "fallback",
    ),
    s("modelScope", "Model scope", Kind::List, ""),
    s(
        "cacheRetention",
        "Cache retention",
        Kind::Choice(&["inherit", "short", "long"]),
        "inherit",
    ),
    s(
        "transcripts",
        "Transcripts",
        Kind::Choice(&["auto", "project"]),
        "auto",
    ),
    s(
        "headlessWaitMinutes",
        "Print mode wait (min)",
        Kind::Number,
        "0",
    ),
    s("packageAgents", "Package agents", Kind::Bool, "true"),
    s("packageWorkflows", "Package workflows", Kind::Bool, "true"),
    s("packageAllow", "Package allowlist", Kind::List, ""),
    s("disabledAgents", "Disabled agents", Kind::List, ""),
    s("messaging", "Agent messages", Kind::Bool, "true"),
    s("advertise", "Prompt section", Kind::Bool, "true"),
    s("batchMs", "Notice batch (ms)", Kind::Number, "1500"),
];

fn shown(value: Option<&Value>, default: &str) -> String {
    match value {
        None => format!("{default} (default)"),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

/// The value to write for `raw`, or `None` to remove the key.
pub fn parse(setting: &Setting, raw: &str) -> Result<Option<Value>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "default" || (setting.key == "workflows" && raw == "auto") {
        return Ok(None);
    }
    Ok(Some(match setting.kind {
        Kind::Bool => Value::Bool(matches!(raw, "true" | "on" | "yes")),
        Kind::Choice(options) if options.contains(&raw) => match raw {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::String(raw.to_owned()),
        },
        Kind::Choice(options) => return Err(format!("Use one of {}.", options.join(", "))),
        Kind::Number => Value::from(
            raw.parse::<u64>()
                .map_err(|_| "Use a whole number.".to_owned())?,
        ),
        Kind::List => Value::Array(
            raw.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(|item| Value::String(item.to_owned()))
                .collect(),
        ),
    }))
}

pub async fn open(app: &App, host: &Host) -> Result<()> {
    let global = config::global_file(&host.agent_dir());
    let project = config::project_file(&host.project_dir());
    let trusted = crate::app::project_trusted(host);
    loop {
        let mut merged: Map<String, Value> = config::read(&global);
        if trusted {
            merged.extend(config::read(&project));
        }
        let rows: Vec<String> = SETTINGS
            .iter()
            .map(|s| format!("{}: {}", s.label, shown(merged.get(s.key), s.default)))
            .collect();
        let Some(choice) = host.select("Subagent settings", &rows).await? else {
            return Ok(());
        };
        let Some(index) = rows.iter().position(|r| *r == choice) else {
            return Ok(());
        };
        let setting = &SETTINGS[index];
        let raw = match setting.kind {
            Kind::Bool => {
                host.select(setting.label, &["true", "false", "default"])
                    .await?
            }
            Kind::Choice(options) => {
                let mut options: Vec<&str> = options.to_vec();
                options.push("default");
                host.select(setting.label, &options).await?
            }
            Kind::Number | Kind::List => {
                let hint = match setting.kind {
                    Kind::List => "Comma-separated; empty for default",
                    _ => "Whole number; empty for default",
                };
                host.input(setting.label, Some(hint)).await?
            }
        };
        let Some(raw) = raw else { continue };
        let value = match parse(setting, &raw) {
            Ok(value) => value,
            Err(err) => {
                host.notify_warning(err).await?;
                continue;
            }
        };
        let path = if trusted {
            match host.select("Save in", &["global", "project"]).await? {
                Some(scope) if scope == "project" => project.clone(),
                Some(_) => global.clone(),
                None => continue,
            }
        } else {
            global.clone()
        };
        if let Err(err) = config::write_key(&path, setting.key, value) {
            host.notify_error(format!("Cannot write {}: {err}", path.display()))
                .await?;
            continue;
        }
        if matches!(
            setting.key,
            "toolSpec"
                | "scheduling"
                | "worktrees"
                | "workflows"
                | "workflowDocs"
                | "blockMainSpawn"
        ) {
            crate::register_tools(app, host).await;
        }
        app.start_widget(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_by_kind() {
        let find = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        assert_eq!(
            parse(find("fleet"), "false").unwrap(),
            Some(Value::Bool(false))
        );
        assert_eq!(
            parse(find("widget"), "all").unwrap(),
            Some(Value::String("all".into()))
        );
        assert!(parse(find("widget"), "loud").is_err());
        assert_eq!(parse(find("maxDepth"), "3").unwrap(), Some(Value::from(3)));
        assert!(parse(find("maxDepth"), "-1").is_err());
        assert_eq!(
            parse(find("modelScope"), "anthropic/*, openai/*").unwrap(),
            Some(serde_json::json!(["anthropic/*", "openai/*"]))
        );
        assert_eq!(parse(find("workflows"), "auto").unwrap(), None);
        assert_eq!(
            parse(find("workflows"), "false").unwrap(),
            Some(Value::Bool(false))
        );
        assert_eq!(parse(find("graceTurns"), "").unwrap(), None);
        for setting in SETTINGS {
            assert!(
                setting.label.split_whitespace().count() <= 5,
                "{}",
                setting.label
            );
        }
    }
}
