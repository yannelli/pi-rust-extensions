//! `--describe`: `ext/ask-user-question.json`.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_COLLAPSE_KEY, DEFAULT_NOTES_KEY};
use crate::guidance::{
    DEFAULT_TOOL_DESCRIPTION, default_prompt_guidelines, default_prompt_snippet,
};

pub const FILE: &str = "ext/ask-user-question.json";

/// Blank text counts as absent, so a value needs one non-space character.
const NOT_BLANK: &str = "\\S";

fn guidance_text(title: &str, help: &str, default: String) -> Schema {
    Schema::string()
        .min_length(1)
        .pattern(NOT_BLANK)
        .multiline()
        .title(title)
        .describe(help)
        .default(default)
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "collapseKey",
            Schema::string()
                .min_length(1)
                .title("Collapse key")
                .describe("A pi key spec such as alt+o that shrinks the panel, or off; an invalid spec uses the default.")
                .default(DEFAULT_COLLAPSE_KEY)
                .examples([json!("alt+o"), json!("f9"), json!("off")]),
        )
        .prop(
            "notesKey",
            Schema::string()
                .min_length(1)
                .title("Notes key")
                .describe("One character as typed, or a key spec other than a navigation key.")
                .default(DEFAULT_NOTES_KEY)
                .examples([json!("m"), json!("ctrl+n")]),
        )
        .prop(
            "guidance",
            Schema::object()
                .title("Tool guidance")
                .describe("Replaces the built-in tool texts; read when the extension starts.")
                .prop(
                    "description",
                    guidance_text(
                        "Tool description",
                        "The description the model sees for ask_user_question.",
                        DEFAULT_TOOL_DESCRIPTION.to_owned(),
                    ),
                )
                .prop(
                    "promptSnippet",
                    guidance_text(
                        "Prompt snippet",
                        "The line the system prompt shows for the tool.",
                        default_prompt_snippet(),
                    ),
                )
                .prop(
                    "promptGuidelines",
                    Schema::array(Schema::string().min_length(1).pattern(NOT_BLANK).multiline())
                        .min_items(1)
                        .title("Prompt guidelines")
                        .describe("Guidelines the system prompt lists for the tool; every entry must be text.")
                        .default(json!(default_prompt_guidelines())),
                ),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("ask-user-question.json")
        .describe("The project file wins per key, after the upstream rpiv-ask-user-question config. Keys apply at the next question.")
        .project()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new().settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
