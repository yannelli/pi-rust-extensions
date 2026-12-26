//! `--describe`: `ext/plan-mode.json` and `/plan` usage.

use pi_ext_sdk::prelude::*;

use crate::settings::{DEFAULT_EXPORT_PATH, FILE};
use crate::state::{RETENTIONS, THINKING_LEVELS};

fn thinking(levels: &[&str]) -> Schema {
    Schema::choice(levels).suggest("thinking")
}

pub fn schema() -> Schema {
    let mut plan_levels = vec!["inherit"];
    plan_levels.extend(THINKING_LEVELS);
    let retention_help = [
        "Until the first implementation run starts",
        "Through the first implementation run",
        "Until /plan exit",
    ];
    let retentions: Vec<(&str, &str)> = RETENTIONS.iter().copied().zip(retention_help).collect();
    Schema::object()
        .prop(
            "thinkingLevel",
            thinking(&plan_levels)
                .title("Plan thinking")
                .describe("Thinking level while Plan mode is active; inherit keeps the session's.")
                .default("inherit"),
        )
        .prop(
            "defaultPlanTools",
            Schema::array(Schema::string().min_length(1).suggest("tool").examples([json!("read")]))
                .title("Plan tools")
                .describe("Allowlist for sessions without a /plan tools choice. Without it, the active safe built-ins; [] allows only the Plan tools.")
                .unique(),
        )
        .prop(
            "implementationPlanRetention",
            Schema::choice_described(&retentions)
                .title("Plan reinjection")
                .describe("How long the plan stays in the context after implementation starts.")
                .default("clear-on-start"),
        )
        .prop(
            "defaultImplementationModel",
            Schema::object()
                .title("Implementation model")
                .describe("Model for Start fresh and implement; the plan's model without it.")
                .prop("provider", Schema::string().min_length(1).examples([json!("anthropic")]))
                .prop("modelId", Schema::string().min_length(1).examples([json!("claude-opus-5-5")]))
                .required(&["provider", "modelId"])
                .closed(),
        )
        .prop(
            "defaultImplementationThinkingLevel",
            thinking(&THINKING_LEVELS)
                .title("Implementation thinking")
                .describe("Thinking level for Start fresh and implement; the plan's without it."),
        )
        .prop(
            "defaultPlanExportPath",
            Schema::string()
                .min_length(1)
                .title("Export path")
                .describe("Where /plan export writes without a path.")
                .suggest("path")
                .default(DEFAULT_EXPORT_PATH),
        )
        .prop(
            "safeSubcommands",
            Schema::map(Schema::array(Schema::string().min_length(1)))
                .title("Safe subcommands")
                .describe("Bash commands to their read-only subcommands, such as kubectl: [get]. A trusted segment can still change data.")
                .examples([json!({ "kubectl": ["get", "describe"] })]),
        )
        .prop(
            "toggleShortcut",
            Schema::string()
                .title("Toggle shortcut")
                .describe("A pi key id such as ctrl+alt+p. Applies after /reload.")
                .examples([json!("ctrl+alt+p")]),
        )
        .prop(
            "planPane",
            Schema::choice(&["right", "left", "off"])
                .describe("Read for upstream files; there is no pane.")
                .deprecated(),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .describe("Global only: a project file could widen the Plan policy. A change applies at its next use.")
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .agent()
        .arg(
            Arg::text("prompt")
                .describe("Start Plan mode with this prompt, or follow up")
                .optional(),
        )
        .sub("start", "Start Plan mode without a prompt", Usage::new())
        .sub(
            "show",
            "Show the ready, saved, or active plan",
            Usage::new(),
        )
        .sub(
            "finalize",
            "Ask the agent to finish the plan",
            Usage::new().agent(),
        )
        .sub(
            "implement",
            "Implement the ready or saved plan here",
            Usage::new().agent(),
        )
        .sub(
            "save",
            "Save the ready plan and leave Plan mode",
            Usage::new(),
        )
        .sub("settings", "Open Settings", Usage::new().panel())
        .sub(
            "export",
            "Write the plan to a new Markdown file",
            Usage::new()
                .changes()
                .arg(Arg::string("path").suggest("path").optional()),
        )
        .sub(
            "exit",
            "Leave Plan mode or clear a saved plan",
            Usage::new(),
        )
        .sub(
            "tools",
            "Choose the tools, then start",
            Usage::new().panel(),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("plan", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
