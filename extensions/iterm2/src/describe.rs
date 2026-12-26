//! `--describe`: `ext/iterm2.json` and the `/iterm2` and `/terminal-setup` usage.
//!
//! The file may also be a bare `true` or `false`; the schema describes the object form, which
//! `/iterm2` writes. The old `terminal.iterm2` setting is a fallback inside pi's own `terminal`
//! key, so it is left out.

use pi_ext_sdk::prelude::*;

use crate::sequences::state_name;
use crate::themes::{COLORED, Theme};

pub const FILE: &str = "ext/iterm2.json";

/// The feature keys of `Features::from_value`, with their titles.
pub const FEATURES: [(&str, &str, &str); 5] = [
    ("tabColor", "Tab color", "Color the tab by agent state."),
    ("badge", "Badge", "Show the session name as a badge."),
    (
        "userVars",
        "User variables",
        "Set user.pi_* variables for the status bar.",
    ),
    (
        "attention",
        "Attention",
        "Request attention after a long run.",
    ),
    ("cwd", "Working directory", "Tell iTerm2 the cwd."),
];

/// Example colors in `COLORED` order: working, blocked, done, error.
const COLOR_EXAMPLES: [&str; 4] = ["#d97706", "#8a5a00", "profile", "#cf222e"];

fn color(example: &str) -> Schema {
    Schema::any_of([
        Schema::string()
            .pattern("\\s*#?[0-9a-fA-F]{6}\\s*")
            .describe("A custom color as #rrggbb")
            .examples([json!("#d97706")]),
        Schema::constant("profile").describe("The profile color"),
    ])
    .examples([json!(example)])
}

pub fn schema() -> Schema {
    let mut schema = Schema::object().prop(
        "enabled",
        Schema::boolean()
            .title("Enabled")
            .describe("false turns every feature off.")
            .default(true),
    );
    for (key, title, help) in FEATURES {
        schema = schema.prop(
            key,
            Schema::boolean().title(title).describe(help).default(true),
        );
    }
    let themes: Vec<(&str, &str)> = Theme::ALL.iter().map(|t| (t.name(), t.about())).collect();
    let mut colors = Schema::object()
        .title("State colors")
        .describe("Colors that replace the theme's; a state left out uses the theme color.");
    for (state, example) in COLORED.into_iter().zip(COLOR_EXAMPLES) {
        colors = colors.prop(state_name(state), color(example));
    }
    schema
        .prop(
            "theme",
            Schema::choice_described(&themes)
                .title("Theme")
                .describe("The tab colors of the agent states.")
                .default(Theme::default().name()),
        )
        .prop("colors", colors)
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .describe(
            "Project keys win. /iterm2 writes the global file. A change applies after /reload.",
        )
        .project()
}

/// `/iterm2` and `/terminal-setup` ignore their arguments.
pub fn iterm2_usage() -> Usage {
    Usage::new().panel()
}

pub fn terminal_setup_usage() -> Usage {
    Usage::new().changes()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("terminal-setup", terminal_setup_usage())
        .usage("iterm2", iterm2_usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
