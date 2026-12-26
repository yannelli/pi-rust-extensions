//! Settings and slash commands for `pi-rust-ext daemon --describe`.

use pi_ext_sdk::prelude::*;

fn notifications() -> Schema {
    Schema::object()
        .prop(
            "inPi",
            Schema::boolean().title("Notify in pi").default(true),
        )
        .prop(
            "terminal",
            Schema::choice(&["auto", "osc", "bell", "off"])
                .title("Terminal notification")
                .default("auto"),
        )
        .prop(
            "desktop",
            Schema::boolean()
                .title("Desktop notification")
                .default(false),
        )
}

fn hook() -> Schema {
    Schema::object()
        .prop(
            "on",
            Schema::array(Schema::string())
                .title("Events")
                .describe("An empty list selects attention events.")
                .default(json!([])),
        )
        .prop(
            "command",
            Schema::array(Schema::string())
                .min_items(1)
                .title("Program and arguments")
                .describe("The program receives the event as JSON on stdin."),
        )
        .prop(
            "timeoutSecs",
            Schema::integer()
                .min(0)
                .title("Timeout in seconds")
                .default(10),
        )
        .required(&["command"])
}

fn path() -> Schema {
    Schema::any_of([Schema::string().suggest("path"), Schema::null()]).default(json!(null))
}

fn settings() -> Schema {
    let keys: Vec<String> = "abcdefghijklmnopqrstuvwxyz\\]^_"
        .chars()
        .map(|key| format!("ctrl+{key}"))
        .filter(|key| crate::term::DetachKey::parse(key).is_ok())
        .collect();
    let choices: Vec<&str> = keys.iter().map(String::as_str).collect();
    let idle_exit = Schema::integer()
        .min(0)
        .title("Daemon idle minutes")
        .describe("Exit when no clients or agents remain. Zero disables idle exit.")
        .default(10);
    let idle_stop = Schema::integer()
        .min(0)
        .title("Agent idle minutes")
        .describe("Stop idle agents without clients. Zero disables idle stop.")
        .default(0);
    Schema::object()
        .prop(
            "launcher",
            Schema::choice(&["auto", "systemd", "detach"])
                .title("Launcher")
                .default("auto"),
        )
        .prop("piBin", path().title("Pi executable"))
        .prop(
            "defaultArgs",
            Schema::array(Schema::string())
                .title("Default pi arguments")
                .default(json!([])),
        )
        .prop(
            "detachKey",
            Schema::choice(&choices)
                .title("Detach key")
                .default("ctrl+\\"),
        )
        .prop(
            "sizePolicy",
            Schema::choice(&["latest", "smallest"])
                .title("Terminal size")
                .default("latest"),
        )
        .prop("idleExitMinutes", idle_exit)
        .prop("idleStopMinutes", idle_stop)
        .prop(
            "keepEnded",
            Schema::integer()
                .min(0)
                .title("Ended agents to keep")
                .default(50),
        )
        .prop(
            "restart",
            Schema::choice(&["never", "on-failure"])
                .title("Restart agents")
                .default("never"),
        )
        .prop("notify", notifications().title("Notifications"))
        .prop(
            "hooks",
            Schema::array(hook())
                .title("Event hooks")
                .default(json!([])),
        )
        .prop("worktreeDir", path().title("Worktree directory"))
        .prop(
            "statusLine",
            Schema::boolean().title("Show daemon status").default(true),
        )
        .prop(
            "leftArrow",
            Schema::boolean()
                .title("Left arrow opens agents")
                .default(true),
        )
}

pub fn description() -> Description {
    Description::new()
        .settings(Settings::file("file", "ext/daemon.json", settings()).title("Background agents"))
        .usage("daemon", Usage::new().panel())
        .usage(
            "background",
            Usage::new().agent().arg(
                Arg::text("task")
                    .optional()
                    .describe("Start a task or continue the current conversation without a task."),
            ),
        )
}

#[path = "describe_tests.rs"]
mod tests;
