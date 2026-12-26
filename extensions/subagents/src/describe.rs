//! `--describe`: `ext/subagents.json` and `/agents` usage. The schema follows the settings table
//! of `/agents settings` (`ui::settings::SETTINGS`); agent files are definitions, not settings.

use pi_ext_sdk::prelude::*;

use crate::config::TRUSTED_KEYS;
use crate::ui::settings::{Kind, SETTINGS, Setting};

pub const FILE: &str = "ext/subagents.json";

/// A list key: an array, or the comma-separated text the parser also reads.
fn list(item: Schema) -> Schema {
    Schema::any_of([
        Schema::array(item),
        Schema::string()
            .title("Comma-separated")
            .describe("The same list as text, such as a, b")
            .deprecated(),
    ])
}

fn property(setting: &Setting) -> Schema {
    let schema = match (setting.key, setting.kind) {
        // `workflows` is `true`, `false`, or absent for auto.
        ("workflows", _) => {
            Schema::boolean().describe(&format!("{} Leave it unset for auto.", setting.help))
        }
        ("widget", Kind::Choice(options)) => Schema::any_of([
            Schema::choice(options),
            Schema::constant(false)
                .title("off")
                .describe("Read as off")
                .deprecated(),
        ])
        .default(setting.default),
        (_, Kind::Bool) => Schema::boolean().default(setting.default == "true"),
        (_, Kind::Choice(options)) => Schema::choice(options).default(setting.default),
        (_, Kind::Number { min, max }) => Schema::integer()
            .min(min)
            .max(max)
            .default(setting.default.parse::<u64>().unwrap_or(min)),
        ("disabledAgents", Kind::List) => list(
            Schema::string()
                .suggest("subagent")
                .examples([json!("build")]),
        ),
        ("modelScope", Kind::List) => list(
            Schema::string()
                .suggest("model")
                .examples([json!("anthropic/*")]),
        ),
        (_, Kind::List) => list(Schema::string().examples([json!("my-package")])),
    };
    let schema = schema.title(setting.label);
    if setting.key == "workflows" {
        schema
    } else {
        schema.describe(setting.help)
    }
}

pub fn schema() -> Schema {
    let mut schema = Schema::object();
    for setting in SETTINGS {
        schema = schema.prop(setting.key, property(setting));
    }
    let [pi_bin, extra_args] = TRUSTED_KEYS;
    schema
        .prop(
            pi_bin,
            Schema::string()
                .title("pi binary")
                .describe("pi binary for children; else $PI_BIN, the parent pi, or pi on PATH.")
                .suggest("path")
                .examples([json!("pi")]),
        )
        .prop(
            extra_args,
            list(Schema::string().examples([json!("--no-skills")]))
                .title("Extra child arguments")
                .describe("Arguments added to each child's pi command line."),
        )
        .prop(
            "maxParallel",
            Schema::integer()
                .min(1)
                .title("Foreground limit (old name)")
                .describe("Read when maxForeground is unset.")
                .deprecated(),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("subagents.json")
        .describe("Project keys win; piBin and extraArgs apply from the project file only in a trusted project.")
        .project()
}

fn run() -> Arg {
    Arg::string("run").describe("A run id or handle")
}

fn agent() -> Arg {
    Arg::string("agent").suggest("subagent")
}

fn key() -> Arg {
    let keys: Vec<&str> = SETTINGS.iter().map(|setting| setting.key).collect();
    Arg::choice("key", &keys)
}

fn project() -> Opt {
    Opt::flag("--project", "Write the project file")
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .arg(agent().describe("Open the form of this agent").optional())
        .sub("runs", "Open the Runs tab", Usage::new().panel())
        .sub("list", "List the agents as text", Usage::new())
        .sub("fleet", "Focus the fleet roster", Usage::new().panel())
        .sub("observe", "Watch a run", Usage::new().panel().arg(run()))
        .sub("show", "Show the state of a run", Usage::new().arg(run()))
        .sub(
            "output",
            "Show the output of a run",
            Usage::new().arg(run()),
        )
        .sub(
            "steer",
            "Send a message to a run",
            Usage::new()
                .arg(run())
                .arg(Arg::text("message").describe("What to tell the run")),
        )
        .sub("stop", "Stop a run", Usage::new().arg(run()))
        .sub(
            "resume",
            "Resume a finished run with a new task in the background",
            Usage::new()
                .agent()
                .arg(run())
                .arg(Arg::text("task").describe("The new task")),
        )
        .sub(
            "bg",
            "Move a foreground run to the background",
            Usage::new().arg(
                run()
                    .describe("The run; the newest foreground call without it")
                    .optional(),
            ),
        )
        .sub("settings", "Open Settings", Usage::new().panel())
        .sub(
            "set",
            "Write one setting",
            Usage::new()
                .changes()
                .arg(key())
                .arg(Arg::text("value").describe("on, off, a choice, a number, or a, b for a list"))
                .opt(project()),
        )
        .sub(
            "reset",
            "Remove one setting",
            Usage::new().changes().arg(key()).opt(project()),
        )
        .sub(
            "enable",
            "Let an agent run",
            Usage::new().changes().arg(agent()),
        )
        .sub(
            "disable",
            "Stop an agent from running",
            Usage::new().changes().arg(agent()),
        )
        .sub(
            "eject",
            "Copy a built-in or package agent to an editable file",
            Usage::new().changes().arg(agent()),
        )
        .sub("schedules", "List scheduled runs", Usage::new())
        .sub("workflows", "List workflows", Usage::new())
        .sub("help", "Show the usage", Usage::new())
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("agents", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
