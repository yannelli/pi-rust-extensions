//! `--describe`: `ext/recap.json` and `/recap` usage.

use pi_ext_sdk::prelude::*;

use crate::app::SUBCOMMANDS;
use crate::config::{
    Config, DEFAULT_AFTER_MINUTES, DEFAULT_IDLE_MINUTES, DEFAULT_WIDGET_LINES, MAX_WIDGET_LINES,
};

pub const FILE: &str = "ext/recap.json";

fn flag(title: &str, help: &str, default: bool) -> Schema {
    Schema::boolean()
        .title(title)
        .describe(help)
        .default(default)
}

fn minutes(title: &str, help: &str, default: u64) -> Schema {
    Schema::integer()
        .min(0)
        .title(title)
        .describe(help)
        .default(default)
}

pub fn schema() -> Schema {
    let defaults = Config::default();
    Schema::object()
        .prop(
            "auto",
            flag(
                "Automatic recaps",
                "Write recaps when a trigger matches.",
                defaults.auto,
            ),
        )
        .prop(
            "writer",
            Schema::choice_described(&[
                ("model", "One model call over the recent session"),
                ("digest", "Built from the session, no model call"),
            ])
            .title("Written by")
            .describe("Who writes the extension's recaps.")
            .default("model"),
        )
        .prop(
            "afterFollowUps",
            flag(
                "After follow-ups",
                "Trigger when the agent runs again after it answered.",
                defaults.after_follow_ups,
            ),
        )
        .prop(
            "afterMinutes",
            minutes(
                "After long work",
                "Trigger after work of at least this many minutes; 0 turns it off.",
                DEFAULT_AFTER_MINUTES,
            ),
        )
        .prop(
            "idleMinutes",
            minutes(
                "Quiet period",
                "Minutes to wait after the latest run before an automatic recap.",
                DEFAULT_IDLE_MINUTES,
            ),
        )
        .prop(
            "model",
            Schema::string()
                .title("Model")
                .describe("Model of model recaps as provider/id; the session model without it.")
                .suggest("model")
                .examples([json!("openai/gpt-5-mini")]),
        )
        .prop(
            "thinking",
            Schema::string()
                .title("Thinking")
                .describe("Reasoning level of the model call.")
                .suggest("thinking")
                .examples([json!("low")]),
        )
        .prop(
            "instructions",
            Schema::string()
                .title("Instructions")
                .describe("Text added to the model prompt, such as the recap's language.")
                .multiline()
                .examples([json!("Write the recap in German.")]),
        )
        .prop(
            "tool",
            flag(
                "Agent recap tool",
                "The recap tool for the agent.",
                defaults.tool,
            ),
        )
        .prop(
            "widget",
            flag(
                "Recap above editor",
                "Pin the newest recap above the editor in the TUI.",
                defaults.widget,
            ),
        )
        .prop(
            "widgetLines",
            Schema::integer()
                .min(1)
                .max(MAX_WIDGET_LINES as u64)
                .title("Widget lines")
                .describe("Lines of the widget; values outside 1 to 10 are clamped.")
                .default(DEFAULT_WIDGET_LINES as u64),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("recap.json")
        .describe("Project keys win; model, thinking, and instructions apply from the project file only in a trusted project.")
        .project()
}

pub fn usage() -> Usage {
    SUBCOMMANDS
        .iter()
        .fold(Usage::new(), |usage, (name, help)| {
            let sub = match *name {
                "settings" => Usage::new().panel().changes(),
                _ => Usage::new(),
            };
            usage.sub(name, help, sub)
        })
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage(crate::app::COMMAND, usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
