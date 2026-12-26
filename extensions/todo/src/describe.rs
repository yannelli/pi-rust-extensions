//! `--describe`: `ext/todo.json` and `/todos` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_COLLAPSE_KEY, DEFAULT_MAX_WIDGET_LINES};
use crate::{GUIDELINES, SNIPPET};

pub const FILE: &str = "ext/todo.json";

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "maxWidgetLines",
            Schema::integer()
                .min(3)
                .title("Widget lines")
                .describe("Widget rows for the heading, goal, and todos.")
                .default(DEFAULT_MAX_WIDGET_LINES as u64),
        )
        .prop(
            "collapseKey",
            Schema::string()
                .title("Collapse shortcut")
                .describe("A pi key id such as ctrl+shift+t, or off. Applies after /reload.")
                .default(DEFAULT_COLLAPSE_KEY),
        )
        .prop(
            "defaultVisibility",
            Schema::choice_described(&[
                ("all", "Show the scope's todos in the widget"),
                ("main-only", "Hide the scope from the widget"),
                ("collapsed", "Show one summary line"),
            ])
            .title("Scope visibility")
            .describe("Visibility of subagent scopes without their own setting.")
            .default("collapsed"),
        )
        .prop(
            "guidance",
            Schema::object()
                .title("Tool guidance")
                .describe("Replaces the todo tool's prompt text. Applies after /reload.")
                .prop(
                    "promptSnippet",
                    Schema::string()
                        .title("Prompt snippet")
                        .describe("One line for the tool list; empty keeps the default.")
                        .default(SNIPPET),
                )
                .prop(
                    "promptGuidelines",
                    Schema::array(Schema::string().multiline())
                        .title("Prompt guidelines")
                        .describe("Guidelines for the tool; an empty list keeps the defaults.")
                        .default(Value::from(GUIDELINES.to_vec())),
                ),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("todo.json")
        .describe("The project file wins per key, and guidance per field.")
        .project()
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .sub("list", "Show the todos as text", Usage::new())
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("todos", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
