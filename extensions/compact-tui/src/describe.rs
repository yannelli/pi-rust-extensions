//! `--describe`: `ext/compact-tui.json`. The extension has no commands.

use pi_ext_sdk::prelude::*;

pub const FILE: &str = "ext/compact-tui.json";

const SWITCHES: &[(&str, &str, &str)] = &[
    (
        "tools",
        "Tool rows",
        "Compact one-line rows for the built-in tools.",
    ),
    (
        "working",
        "Working indicator",
        "The working indicator names the current step.",
    ),
    (
        "title",
        "Busy title",
        "The terminal title starts with ● while the agent works.",
    ),
    (
        "summary",
        "Run summary",
        "A line above the editor sums up each run of 1 second or more.",
    ),
    (
        "motion",
        "Motion",
        "Spinners and the moving band; PI_REDUCED_MOTION=1 also turns them off.",
    ),
    (
        "markers",
        "Message markers",
        "› before user messages and ● before assistant messages.",
    ),
    (
        "thinking",
        "Fold thinking",
        "Finished thinking blocks fold to one line.",
    ),
    (
        "editor",
        "Editor styling",
        "Rounded editor corners, the border color, and the prompt layout.",
    ),
];

/// `Config`: every switch is on by default.
pub fn schema() -> Schema {
    let mut schema = Schema::object();
    for (key, title, help) in SWITCHES {
        schema = schema.prop(
            key,
            Schema::boolean().title(title).describe(help).default(true),
        );
    }
    schema
        .prop(
            "borderColor",
            Schema::string()
                .min_length(1)
                .title("Border color")
                .describe(
                    "thinking follows the thinking level; else a theme color token or #rrggbb.",
                )
                .default("thinking")
                .examples([json!("accent"), json!("borderMuted"), json!("#12abef")]),
        )
        .prop(
            "promptLayout",
            Schema::choice_described(&[
                ("frame", "Rounded corners with side bars"),
                ("caret", "A rounded box with a › gutter"),
                (
                    "harbor",
                    "The caret box with a plain border and scroll position",
                ),
            ])
            .title("Prompt layout")
            .default("frame"),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("compact-tui.json")
        .describe("A value of the wrong type makes the extension ignore the whole file.")
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new().settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
