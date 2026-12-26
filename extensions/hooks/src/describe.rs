//! `--describe`: the options and pi-native hooks of `ext/hooks.json`, and the usage of
//! `/hooks`, `/worktree`, and `/add-dir`. The Claude Code and Codex files it also reads live
//! outside the agent dir and belong to those tools.

use pi_ext_sdk::prelude::*;

use crate::config::options::{SWITCHES, ScopeOption};
use crate::model::Source;
use crate::policy::ConflictMode;

pub const FILE: &str = "ext/hooks.json";

/// The handler fields most hooks set. `HookDef` reads the handler as raw JSON, so other Claude
/// Code fields (url, headers, prompt, server, tool, input, onFailure, and more) are allowed.
fn handler() -> Schema {
    Schema::object()
        .prop(
            "type",
            Schema::choice(&["command", "http", "prompt", "mcp_tool", "agent"])
                .title("Type")
                .describe("Another value runs as command.")
                .default("command"),
        )
        .prop(
            "command",
            Schema::string()
                .title("Command")
                .describe("Run with sh -c; the event JSON is its stdin.")
                .examples([json!("./check.sh")]),
        )
        .prop(
            "args",
            Schema::array(Schema::string().examples([json!("--strict")]))
                .title("Arguments")
                .describe("Exec form: run command with these arguments and no shell."),
        )
        .prop(
            "timeout",
            Schema::number()
                .min(0)
                .max(86400)
                .title("Timeout")
                .describe("Seconds; 0 or less uses the default of the event and type.")
                .examples([json!(30)]),
        )
        .prop(
            "async",
            Schema::boolean()
                .title("Background")
                .describe("Run in the background; it cannot block.")
                .default(false),
        )
        .prop(
            "once",
            Schema::boolean()
                .title("Once")
                .describe("Stop after one run that exits 0 and does not block.")
                .default(false),
        )
        .prop(
            "statusMessage",
            Schema::string()
                .title("Status")
                .describe("Shown while the hook runs.")
                .examples([json!("Checking")]),
        )
}

fn matcher_group() -> Schema {
    Schema::object()
        .prop(
            "matcher",
            Schema::string()
                .title("Matcher")
                .describe("A name, a | list, or a regex; *, empty, or absent match all.")
                .examples([json!("Bash")]),
        )
        .prop(
            "hooks",
            Schema::array(handler())
                .title("Handlers")
                .default(json!([])),
        )
}

/// [`SWITCHES`] keys are `group/name`, so each group is an object of booleans.
fn switches(mut schema: Schema) -> Schema {
    let mut groups: Vec<&str> = Vec::new();
    for switch in SWITCHES {
        let (group, _) = switch
            .key
            .split_once('/')
            .expect("switch keys are group/name");
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    for group in groups {
        let mut object = Schema::object()
            .title(group)
            .describe("Feature switches; read from the global file only.");
        for switch in SWITCHES
            .iter()
            .filter(|s| s.key.starts_with(&format!("{group}/")))
        {
            let name = &switch.key[group.len() + 1..];
            object = object.prop(
                name,
                Schema::boolean()
                    .title(switch.label)
                    .describe(switch.about)
                    .default(switch.default),
            );
        }
        schema = schema.prop(group, object);
    }
    schema
}

pub fn schema() -> Schema {
    let mut sources = Schema::object()
        .title("Sources")
        .describe("Turn a hook source off; the project file wins per source.");
    for source in Source::ALL {
        sources = sources.prop(source.name(), Schema::boolean().default(true));
    }
    let scopes = [ScopeOption::Global, ScopeOption::Project, ScopeOption::Both];
    let scope_names: Vec<&str> = scopes.iter().map(|s| s.name()).collect();
    let conflicts: Vec<(&str, &str)> = ConflictMode::ALL
        .iter()
        .map(|mode| (mode.name(), mode.describe()))
        .collect();
    let schema = Schema::object()
        .prop("sources", sources)
        .prop(
            "scope",
            Schema::choice(&scope_names)
                .title("Load scope")
                .describe("Which hook files load.")
                .default("both"),
        )
        .prop(
            "trustAll",
            Schema::boolean()
                .title("Trust all hooks")
                .describe("Run all hooks without a trust prompt; read from the global file only.")
                .default(false),
        )
        .prop(
            "conflicts",
            Schema::choice_described(&conflicts)
                .title("Layer conflicts")
                .describe("Read from the global file only.")
                .default("merge"),
        )
        .prop(
            "disabled",
            Schema::array(Schema::string())
                .title("Disabled hooks")
                .describe("Hashes of disabled hooks; /hooks writes them.")
                .default(json!([]))
                .read_only(),
        )
        .prop(
            "hooks",
            Schema::map(Schema::array(matcher_group()))
                .title("pi hooks")
                .describe("Claude Code hook events, such as PreToolUse, to matcher groups.")
                .examples([json!({
                    "PreToolUse": [{
                        "matcher": "Bash",
                        "hooks": [{ "type": "command", "command": "./check.sh", "timeout": 30 }]
                    }]
                })]),
        );
    switches(schema)
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("hooks.json")
        .describe("The project file applies in a trusted project and wins per key.")
        .project()
        .reload("/hooks list")
}

pub fn hooks_usage() -> Usage {
    Usage::new()
        .panel()
        .changes()
        .sub("list", "Show the hooks and options", Usage::new())
}

pub fn worktree_usage() -> Usage {
    Usage::new()
        .changes()
        .arg(
            Arg::string("name")
                .describe("Worktree and branch name; a generated one without it")
                .optional(),
        )
        .sub(
            "exit",
            "Switch back and remove the worktree",
            Usage::new()
                .changes()
                .opt(Opt::flag("--force", "Remove it even with changes")),
        )
}

pub fn add_dir_usage() -> Usage {
    Usage::new().arg(
        Arg::text("path")
            .describe("A directory, relative to the cwd or absolute")
            .suggest("path"),
    )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("worktree", worktree_usage())
        .usage("add-dir", add_dir_usage())
        .usage("hooks", hooks_usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
