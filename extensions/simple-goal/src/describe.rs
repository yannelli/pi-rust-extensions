//! `--describe`: `ext/simple-goal.json` and `/simple-goal` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_MAX_ROUNDS, DEFAULT_TYPESAFE_THRESHOLD};

pub const FILE: &str = "ext/simple-goal.json";

/// A trimmed string the parser treats as unset when empty.
fn text() -> Schema {
    Schema::string().min_length(1)
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "model",
            text()
                .title("Evaluator model")
                .describe("Model of the LLM judge as provider/id; the session model without it.")
                .suggest("model")
                .examples([json!("anthropic/claude-haiku-4-5")]),
        )
        .prop(
            "thinking",
            text()
                .title("Evaluator thinking")
                .describe("Reasoning level of the LLM judge call.")
                .suggest("thinking")
                .examples([json!("low")]),
        )
        .prop(
            "systemPrompt",
            text()
                .title("Evaluator system prompt")
                .describe("Replaces the built-in system prompt of the LLM judge.")
                .multiline()
                .examples([json!("You judge whether a coding task is done.")]),
        )
        .prop(
            "instructions",
            text()
                .title("Evaluator instructions")
                .describe("Text added to the LLM judge prompt.")
                .multiline()
                .examples([json!("Done means cargo test passes.")]),
        )
        .prop(
            "maxRounds",
            Schema::integer()
                .min(1)
                .title("Max rounds")
                .describe("Continuations before the goal pauses.")
                .default(DEFAULT_MAX_ROUNDS),
        )
        .prop(
            "judge",
            Schema::choice_described(&[
                ("auto", "TypeSafe when enabled, else the LLM"),
                ("typesafe", "TypeSafe only; a failure pauses the goal"),
                ("llm", "The LLM only"),
            ])
            .title("Judge")
            .describe("Who decides whether the objective is met.")
            .default("auto"),
        )
        .prop(
            "typesafeThreshold",
            Schema::number()
                .min(0)
                .max(1)
                .title("TypeSafe threshold")
                .describe("Probability of done at which a TypeSafe answer counts as done.")
                .default(DEFAULT_TYPESAFE_THRESHOLD),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .describe("Project keys win. model, thinking, systemPrompt, and judge apply from the project file only in a trusted project.")
        .project()
}

pub fn usage() -> Usage {
    Usage::new()
        .arg(
            Arg::text("objective")
                .describe("Set the goal and start work; without it, show the status")
                .optional(),
        )
        .agent()
        .sub("clear", "Clear the goal", Usage::new())
        .sub(
            "resume",
            "Resume a paused goal and start a turn",
            Usage::new().agent(),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage(crate::actions::COMMAND, usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
