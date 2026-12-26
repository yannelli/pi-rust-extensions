use serde_json::json;

use super::*;
use crate::command::{parse_bg_args, widget_argument};
use crate::registry::WidgetMode;
use crate::ui::widget_mode_for;

fn names(usage: &Usage) -> Vec<&str> {
    usage.subcommands.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn the_extension_describes_every_command() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(doc["settings"], json!([]));
    let commands = doc["commands"].as_array().unwrap();
    let described: Vec<&str> = commands
        .iter()
        .filter(|c| c.get("usage").is_some())
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        described,
        [
            "bg", "tasks", "bg-tasks", "jobs", "logs", "kill", "bg-clear"
        ]
    );
    assert_eq!(described.len(), commands.len());
}

#[test]
fn tasks_subcommands_match_the_handler() {
    // Source of truth: command::widget_argument, the only word /tasks matches before a task id.
    assert_eq!(names(&tasks()), ["widget"]);
    assert_eq!(widget_argument("widget expand"), Some(" expand"));
    assert_eq!(widget_argument("a1b2"), None);
    assert!(names(&bg_tasks()).is_empty());
    let widget = &tasks().subcommands[0].usage;
    let modes: Vec<&str> = widget.args[0]
        .choices
        .iter()
        .map(|c| c.value.as_str())
        .collect();
    // Source of truth: ui::widget_mode_for.
    for mode in &modes {
        assert!(widget_mode_for(WidgetMode::Auto, 0, mode).is_ok(), "{mode}");
    }
    assert_eq!(modes, ["toggle", "collapse", "expand", "auto"]);
    assert!(widget_mode_for(WidgetMode::Auto, 0, "hide").is_err());
}

#[test]
fn bg_options_match_the_parser() {
    // Source of truth: command::parse_bg_args.
    let usage = bg();
    let options: Vec<&str> = usage.options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        options,
        [
            "--survive-reload",
            "--no-survive-reload",
            "--agent",
            "--name"
        ]
    );
    let parsed =
        parse_bg_args("--no-survive-reload --agent --name \"Dev server\" npm run dev").unwrap();
    assert!(!parsed.survive_reload && parsed.is_agent);
    assert_eq!(parsed.name.as_deref(), Some("Dev server"));
    assert_eq!(parsed.command, "npm run dev");
    assert!(parse_bg_args("--survive-reload ls").unwrap().survive_reload);
    assert!(parse_bg_args("--agent").is_err(), "the command is required");
    assert!(usage.args[0].required);
}

#[test]
fn logs_and_kill_take_a_task_id() {
    let logs = logs();
    assert!(logs.args[0].required && !logs.args[1].required);
    assert_eq!(logs.args[1].default.as_deref(), Some("51200"));
    assert!(kill().args[0].required);
    assert!(bg_clear().changes);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
