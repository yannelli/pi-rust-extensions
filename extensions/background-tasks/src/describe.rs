//! `--describe`: usage of `/bg`, `/tasks`, `/bg-tasks`, `/jobs`, `/logs`, `/kill`, `/bg-clear`.
//! The extension has no config file.

use pi_ext_sdk::prelude::*;

use crate::tools::DEFAULT_LOG_BYTES;

pub const WIDGET_MODES: &[(&str, &str)] = &[
    ("toggle", "Switch between one line and the list"),
    ("collapse", "One line"),
    ("expand", "List of up to 20 tasks"),
    ("auto", "One line with more than 3 running tasks"),
];

fn task_id(help: &str) -> Arg {
    Arg::string("id").describe(help)
}

pub fn bg() -> Usage {
    Usage::new()
        .opt(Opt::flag("--survive-reload", "Keep running across /reload (default)").group("reload"))
        .opt(Opt::flag("--no-survive-reload", "Stop at /reload").group("reload"))
        .opt(Opt::flag(
            "--agent",
            "Mark the task as an LLM or agent process",
        ))
        .opt(Opt::value(
            "--name",
            "Task name; quote it when it has spaces",
            Arg::string("name"),
        ))
        .arg(Arg::text("command").describe("Shell command to run in the session cwd"))
}

fn manager() -> Usage {
    Usage::new()
        .panel()
        .arg(task_id("Open the logs of this task (id or unique prefix)").optional())
}

pub fn tasks() -> Usage {
    manager().sub(
        "widget",
        "Change the widget below the editor",
        Usage::new().arg(
            Arg::choice_described("mode", WIDGET_MODES)
                .optional()
                .default("toggle"),
        ),
    )
}

pub fn bg_tasks() -> Usage {
    manager()
}

pub fn logs() -> Usage {
    Usage::new().arg(task_id("Task id or unique prefix")).arg(
        Arg::integer("maxBytes")
            .describe("Bytes of the output tail, at most 50 KB")
            .optional()
            .default(&DEFAULT_LOG_BYTES.to_string()),
    )
}

pub fn kill() -> Usage {
    Usage::new().arg(task_id("Running task id or unique prefix"))
}

pub fn bg_clear() -> Usage {
    Usage::new().changes()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("bg", bg())
        .usage("tasks", tasks())
        .usage("bg-tasks", bg_tasks())
        .usage("jobs", Usage::new())
        .usage("logs", logs())
        .usage("kill", kill())
        .usage("bg-clear", bg_clear())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
