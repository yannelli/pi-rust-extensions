//! `--describe`: the goal settings files, the `goal` setting, and the usage of each command.

use pi_ext_sdk::prelude::*;

/// The keys of [`crate::config::Settings`]; every layer has the same fields.
pub fn schema() -> Schema {
    let flag = |title: &str, help: &str, default: bool| {
        Schema::boolean()
            .title(title)
            .describe(help)
            .default(default)
    };
    Schema::object()
        .prop(
            "disableTasks",
            flag("Disable tasks", "Removes the task tree tools.", false),
        )
        .prop(
            "disableContracts",
            flag(
                "Disable contracts",
                "Leaves verification contracts out of the prompts.",
                false,
            ),
        )
        .prop(
            "disableAuditor",
            flag(
                "Disable auditor",
                "Completes a goal without an audit.",
                false,
            ),
        )
        .prop(
            "maxAutonomousRuns",
            Schema::integer()
                .min(0)
                .max(u32::MAX)
                .title("Autonomous runs")
                .describe("Continuation runs for each start or resume; 0 turns continuation off and no value is unlimited.")
                .examples([json!(20)]),
        )
        .prop(
            "showAutonomousRuns",
            flag(
                "Show run allowance",
                "Shows the run allowance in the prompt.",
                true,
            ),
        )
        .prop(
            "strictExecutionContract",
            flag(
                "Allow waits",
                "Lets the agent save wait continuations.",
                false,
            ),
        )
        .prop(
            "hideUnfocusedPrompt",
            flag(
                "Hide unfocused prompt",
                "Leaves the unfocused-goal reminder out of the prompt.",
                false,
            ),
        )
        .prop(
            "hideUnfocusedBanner",
            flag(
                "Hide unfocused status",
                "Leaves the unfocused-goal status out of the status line.",
                false,
            ),
        )
        .prop(
            "objectiveMaxChars",
            Schema::integer()
                .min(0)
                .title("Objective length limit")
                .describe("The most characters an objective may have; 0 or no value is no limit.")
                .examples([json!(2000)]),
        )
        .prop(
            "provider",
            Schema::string()
                .title("Auditor provider")
                .describe("The provider of model when model has no provider/ prefix.")
                .examples([json!("anthropic")]),
        )
        .prop(
            "model",
            Schema::string()
                .title("Auditor model")
                .describe("The auditor model as provider/id, or an id with provider; the current model without it.")
                .suggest("model")
                .examples([json!("anthropic/claude-opus-5-5")]),
        )
        .prop(
            "thinkingLevel",
            Schema::string()
                .title("Auditor thinking")
                .describe("The auditor thinking level; the default without it.")
                .suggest("thinking")
                .examples([json!("high")]),
        )
        .prop(
            "goalsRoot",
            Schema::string()
                .title("Goal file directory")
                .describe("Goal file directory relative to the project, ~/ expands; the agent state dir without it.")
                .suggest("path")
                .examples([json!(".pi/goals")]),
        )
}

const TRUST: &str =
    "The project copy sets provider, model, and thinkingLevel only in a trusted project.";

/// The layers [`crate::config::load`] merges, lowest first except the setting, which sits
/// between the global and the project files.
/// The upstream `pi-goal-x-settings.json` is left out: it lives outside `ext/`, where hosts write,
/// and `ext/goal.json` covers the same keys above it.
pub fn settings() -> [Settings; 2] {
    [
        Settings::file("file", "ext/goal.json", schema())
            .title("goal.json")
            .describe(&format!(
                "/goal-settings writes here. The project file applies above the setting. {TRUST}"
            ))
            .project()
            .reload("/goal-refresh"),
        Settings::setting("setting", "goal", schema())
            .title("goal setting")
            .describe(&format!(
                "The goal key of settings.json, above the global files. {TRUST}"
            ))
            .project()
            .reload("/goal-refresh"),
    ]
}

fn goal_id() -> Arg {
    Arg::string("id")
        .describe("An open goal id; without it, pick one")
        .optional()
}

/// The usage of `command`, one of [`crate::commands::COMMANDS`].
pub fn usage(command: &str) -> Usage {
    let draft = |name: &str, help: &str| {
        Usage::new()
            .agent()
            .arg(Arg::text(name).describe(help).optional())
    };
    let direct = |help: &str| {
        Usage::new()
            .agent()
            .arg(Arg::text("objective").describe(help).optional())
    };
    match command {
        "goal" => draft("idea", "What the goal is about"),
        "sisyphus" => draft("idea", "What the Sisyphus goal is about"),
        "goal-tweak" => draft("change", "What to change in the focused goal"),
        "goal-direct" => direct("The objective; without it, an editor opens"),
        "sisyphus-direct" => direct("The objective and ordered steps; without it, an editor opens"),
        "goal-resume" => Usage::new().agent().arg(goal_id()),
        "goal-focus" => Usage::new().arg(goal_id()),
        "goal-clear" => Usage::new().changes(),
        "goal-status" => Usage::new()
            .sub("verbose", "The focused goal in full", Usage::new())
            .sub(
                "health",
                "Goal file counts and the draft state",
                Usage::new(),
            ),
        "goal-recovery" => Usage::new().sub(
            "repair",
            "Move unreadable goal files to the archive",
            Usage::new().changes(),
        ),
        "goal-settings" => Usage::new().panel().changes(),
        _ => Usage::new(),
    }
}

/// The `--describe` additions: the usage of every command and the settings documents.
pub fn description() -> Description {
    let mut description = Description::new();
    for (name, _) in crate::commands::COMMANDS {
        description = description.usage(name, usage(name));
    }
    description.settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
