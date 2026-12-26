//! `--describe`: `ext/timers.json` and `/timers` usage. The session files under `ext/timers/`
//! are the extension's own state, not settings.

use pi_ext_sdk::prelude::*;

use crate::config::Config;

pub const FILE: &str = "ext/timers.json";

pub fn schema() -> Schema {
    let defaults = Config::default();
    Schema::object()
        .prop(
            "maxSleepSeconds",
            Schema::integer()
                .min(0)
                .title("Longest sleep")
                .describe("The most seconds one sleep call may wait.")
                .default(defaults.max_sleep_seconds),
        )
        .prop(
            "minHeartbeatSeconds",
            Schema::integer()
                .min(0)
                .title("Shortest heartbeat")
                .describe("The shortest heartbeat interval in seconds.")
                .default(defaults.min_heartbeat_seconds),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .describe("Project keys win. A value of the wrong type makes the extension ignore the whole config.")
        .project()
}

pub fn usage() -> Usage {
    Usage::new()
        .sub(
            "cancel",
            "Remove a heartbeat or schedule",
            Usage::new()
                .changes()
                .arg(Arg::string("id").describe("A heartbeat or schedule id")),
        )
        .sub(
            "clear",
            "Remove all timers of the session",
            Usage::new().changes(),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("timers", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
