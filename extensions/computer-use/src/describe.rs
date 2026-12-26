//! `--describe`: `ext/computer-use.json` and `/computer-use` usage.
//!
//! The file may also hold the keys in a `computer_use` object, which then replaces the
//! top-level keys. That upstream shape is left out, so a host writes the keys at the top level.

use pi_ext_sdk::prelude::*;

pub const FILE: &str = "ext/computer-use.json";

/// What `config::parse_bool` accepts besides `true` and `false`.
const BOOL_WORDS: &[&str] = &[
    "true", "false", "1", "0", "yes", "no", "on", "off", "enabled", "disabled",
];

fn flag(title: &str, help: &str, default: bool) -> Schema {
    Schema::any_of([
        Schema::boolean(),
        Schema::choice(BOOL_WORDS)
            .title("Word")
            .describe("Also read as a boolean, in any case"),
        Schema::integer()
            .min(0)
            .max(1)
            .describe("1 is true, 0 is false"),
    ])
    .title(title)
    .describe(help)
    .default(default)
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "browser_use",
            flag(
                "Browser use",
                "Lets the agent see and operate browser windows and start the managed browser; false refuses them. PI_COMPUTER_USE_BROWSER_USE wins.",
                true,
            ),
        )
        .prop(
            "managed_browser",
            Schema::choice(&["chrome", "helium"])
                .title("Managed browser")
                .describe("The browser launch_browser starts. PI_COMPUTER_USE_MANAGED_BROWSER wins.")
                .default("chrome"),
        )
        .prop(
            "headless",
            flag(
                "Headless",
                "When true, desktop act_ui sends no pointer or keyboard input and accepts only press and setText on Accessibility refs. PI_COMPUTER_USE_HEADLESS wins.",
                false,
            ),
        )
        .prop(
            "cursor_overlay",
            flag(
                "Cursor overlay",
                "Shown by /computer-use only: pointer input moves the system cursor and no overlay is drawn.",
                true,
            ),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("computer-use.json")
        .describe("The project file wins per key and applies only in a trusted project; environment variables win over both.")
        .project()
        .reload("/computer-use")
}

pub fn usage() -> Usage {
    Usage::new().sub(
        "setup",
        "Check the tools and desktop permissions now",
        Usage::new().changes(),
    )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("computer-use", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
