//! `--describe`: `/workflows` usage. The extension reads no settings document; workflow
//! definitions are files it edits itself, not settings.

use pi_ext_sdk::prelude::*;

pub(crate) const DECISIONS: &[(&str, &str)] = &[
    ("run", "Approve the waiting task"),
    ("skip", "Skip the waiting task"),
    ("stop", "Stop the run"),
];

fn name(help: &str) -> Arg {
    Arg::string("name").describe(help)
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .arg(name("Open the editor for this workflow").optional())
        .sub(
            "new",
            "Open the editor with an empty workflow",
            Usage::new().panel(),
        )
        .sub("runs", "Open the Runs tab", Usage::new().panel())
        .sub(
            "edit",
            "Open the editor for one workflow",
            Usage::new().panel().arg(name("The workflow to edit")),
        )
        .sub(
            "run",
            "Ask for models and inputs, then run",
            Usage::new().panel().arg(name("The workflow to run")),
        )
        .sub(
            "approve",
            "Answer a waiting approval",
            Usage::new()
                .changes()
                .arg(
                    Arg::string("run id")
                        .describe("Without it, the one run that waits")
                        .optional(),
                )
                .arg(
                    Arg::choice_described("decision", DECISIONS)
                        .default("run")
                        .optional(),
                ),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new().usage("workflows", usage())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
