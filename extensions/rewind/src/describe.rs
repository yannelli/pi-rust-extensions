//! `--describe`: the `ayu` setting, the `rewind.json` files, and `/rewind` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_GIT_TIMEOUT, DEFAULT_STAGE_BUDGET};

pub const SETTING: &str = "ayu";
pub const FILE: &str = "ext/rewind.json";

fn flag(title: &str, help: &str, default: bool) -> Schema {
    Schema::boolean()
        .title(title)
        .describe(help)
        .default(default)
}

fn patterns(title: &str, help: &str, example: &str) -> Schema {
    Schema::array(Schema::string().min_length(1))
        .title(title)
        .describe(help)
        .examples([json!([example])])
}

fn seconds(title: &str, help: &str, default: std::time::Duration) -> Schema {
    Schema::number()
        .min(0)
        .title(title)
        .describe(help)
        .default(default.as_secs())
}

/// The `ayu` tree shape that the setting and both files share.
pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "rewind",
            Schema::object().title("Rewind").prop(
                "restoreOnTree",
                Schema::choice_described(&[
                    ("ask", "Ask before syncing files"),
                    ("never", "Keep the files"),
                    ("always", "Sync files without asking"),
                ])
                .title("Restore on /tree")
                .describe("Whether /tree navigation restores the files of the target turn.")
                .default("ask"),
            ),
        )
        .prop(
            "checkpoint",
            Schema::object()
                .title("Checkpoints")
                .prop(
                    "enabled",
                    flag("Enabled", "false turns off checkpoints and restores.", true),
                )
                .prop(
                    "autoCheckpoint",
                    flag(
                        "Per-turn checkpoints",
                        "false turns off per-turn checkpoints.",
                        true,
                    ),
                )
                .prop(
                    "restoreOnResume",
                    flag(
                        "Restore on resume",
                        "Restore files when a session is resumed.",
                        false,
                    ),
                )
                .prop(
                    "restoreOnFork",
                    flag("Restore on fork", "Restore files on /fork.", false),
                )
                .prop(
                    "restoreOnClone",
                    flag(
                        "Restore on clone",
                        "Restore files when a session is cloned.",
                        false,
                    ),
                )
                .prop(
                    "exclude",
                    patterns(
                        "Exclude",
                        "More gitignore patterns to leave out, after the built-in list.",
                        "secrets/",
                    ),
                )
                .prop(
                    "include",
                    patterns(
                        "Include",
                        "Gitignore patterns to keep even when excluded.",
                        "dist/keep.js",
                    ),
                )
                .prop(
                    "maxFileMB",
                    Schema::number()
                        .min(0)
                        .title("Max file MB")
                        .describe("Skip files larger than this; 0 or absent keeps every size.")
                        .examples([json!(5)]),
                )
                .prop(
                    "stageBudgetSeconds",
                    seconds(
                        "Snapshot wait",
                        "How long a turn waits for its pre-turn snapshot; 0 uses the default.",
                        DEFAULT_STAGE_BUDGET,
                    ),
                )
                .prop(
                    "gitTimeoutSeconds",
                    seconds(
                        "Git timeout",
                        "How long git may take to store one batch of files; 0 uses the default.",
                        DEFAULT_GIT_TIMEOUT,
                    ),
                ),
        )
}

const UNTRUSTED: &str = "In an untrusted project, the project copy cannot set restoreOnResume, restoreOnFork, restoreOnClone, or restoreOnTree always.";

pub fn settings() -> [Settings; 2] {
    [
        Settings::setting("setting", SETTING, schema())
            .title("ayu setting")
            .describe(&format!(
                "The ayu key of settings.json; the files apply after it. {UNTRUSTED}"
            ))
            .project(),
        Settings::file("file", FILE, schema())
            .title("rewind.json")
            .describe(&format!(
                "Applies after the ayu setting, per key. {UNTRUSTED}"
            ))
            .project(),
    ]
}

pub fn usage() -> Usage {
    Usage::new().panel().changes()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("rewind", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
