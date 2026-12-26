//! `--describe`: the `context-include.json` files, the `contextInclude` setting, and
//! `/context-include:status` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_MAX_BYTES, DEFAULT_MAX_DEPTH, FILE_NAME};

pub const SETTING: &str = "contextInclude";
pub const COMMAND: &str = "context-include:status";

fn roots(title: &str, help: &str, example: &str) -> Schema {
    Schema::array(Schema::string().suggest("path").examples([json!(example)]))
        .title(title)
        .describe(help)
}

/// `Config::from_value`: a field it cannot use falls back to its default.
pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "maxDepth",
            Schema::number()
                .min(0)
                .title("Max depth")
                .describe("How deep @ references nest; context files are depth 0.")
                .default(DEFAULT_MAX_DEPTH as u64),
        )
        .prop(
            "maxBytes",
            Schema::number()
                .min(0)
                .title("Max bytes")
                .describe("Total UTF-8 bytes of included files.")
                .default(DEFAULT_MAX_BYTES as u64),
        )
        .prop(
            "allowedRoots",
            roots(
                "Allowed roots",
                "Replaces the default roots (agentDir/includes and each context file's directory); [] blocks all includes.",
                "~/docs",
            ),
        )
        .prop(
            "deniedRoots",
            roots(
                "Denied roots",
                "Roots that are always blocked.",
                "~/.ssh",
            )
            .default(json!([])),
        )
}

fn file_path() -> String {
    format!("ext/{FILE_NAME}")
}

pub fn settings() -> [Settings; 2] {
    [
        Settings::file("file", &file_path(), schema())
            .title("context-include.json")
            .describe("The project file wins in a trusted project, else the setting, else the global file. deniedRoots of the global file always apply.")
            .project(),
        Settings::setting("setting", SETTING, schema())
            .title("contextInclude setting")
            .describe("Used when no project file applies. Its deniedRoots always apply.")
            .project(),
    ]
}

/// The handler ignores its arguments.
pub fn usage() -> Usage {
    Usage::new()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage(COMMAND, usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
