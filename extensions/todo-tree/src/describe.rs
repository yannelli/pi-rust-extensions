//! `--describe`: `ext/todo-tree.json` and `/todo-tree` usage.

use pi_ext_sdk::prelude::*;

use crate::config::Config;

pub const FILE: &str = "ext/todo-tree.json";

const NOTIFY: &[(&str, &str)] = &[
    ("nextTurn", "At the next prompt or after a tool batch"),
    ("nextItem", "At next, get, or starting a task"),
    ("off", "Keep notes in the thread"),
];

// Config::set takes these keys, as Config::summary lists them.
pub(crate) const KEYS: &[&str] = &[
    "widget",
    "collapsed",
    "maxLines",
    "notify",
    "warn",
    "stalePercent",
    "overrideTodo",
    "guide",
];

pub fn schema() -> Schema {
    let defaults = Config::default();
    let default_notify = serde_json::to_value(defaults.notify).expect("Notify serializes");
    Schema::object()
        .prop(
            "widget",
            Schema::boolean()
                .title("Show widget")
                .describe("Show the widget in the main TUI.")
                .default(defaults.widget),
        )
        .prop(
            "collapsed",
            Schema::boolean()
                .title("Collapse widget")
                .describe("Show only progress and active work.")
                .default(defaults.collapsed),
        )
        .prop(
            "maxLines",
            Schema::integer()
                .min(3)
                .max(20)
                .title("Widget lines")
                .describe("Rows of the expanded widget; values outside 3 to 20 are clamped.")
                .default(defaults.max_lines as u64),
        )
        .prop(
            "notify",
            Schema::choice_described(NOTIFY)
                .title("Notify agent")
                .describe("When new notes reach the agent.")
                .default(default_notify),
        )
        .prop(
            "warn",
            Schema::boolean()
                .title("Warn on stale work")
                .describe("Ask the agent once to check stale work before its final answer.")
                .default(defaults.warn),
        )
        .prop(
            "stalePercent",
            Schema::integer()
                .min(1)
                .max(100)
                .title("Stale percent")
                .describe("Percent of visible leaves that must be open and unchanged.")
                .default(defaults.stale_percent),
        )
        .prop(
            "overrideTodo",
            Schema::boolean()
                .title("Replace stock todo")
                .describe(
                    "Use todo and /todos instead of the stock extension. Applies after /reload.",
                )
                .default(defaults.override_todo),
        )
        .prop(
            "guide",
            Schema::boolean()
                .title("Planning guide")
                .describe("Add planning rules for the tool to the system prompt.")
                .default(defaults.guide),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("todo-tree.json")
        .describe("Global only. An invalid value makes the whole file fall back to the defaults. Running agents read a change at their next prompt.")
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .sub("list", "Show the tree as text", Usage::new())
        .sub(
            "settings",
            "Open Settings, or set one key",
            Usage::new()
                .panel()
                .changes()
                .arg(Arg::choice("key", KEYS).optional())
                .arg(
                    Arg::string("value")
                        .describe("on or off, a number, or a notify mode")
                        .optional(),
                ),
        )
        .sub(
            "comment",
            "Add a note to a task as the user",
            Usage::new()
                .changes()
                .arg(Arg::integer("id"))
                .arg(Arg::text("text")),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("todo-tree", usage())
        .usage("todos", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
