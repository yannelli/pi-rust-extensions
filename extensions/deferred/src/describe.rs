//! `--describe`: the `deferred.json` files, the `deferred` setting, and `/deferred` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{DEFAULT_AUTO_PERCENT, DEFAULT_MAX_RESULTS, NAMESPACE};

const MODES: &[(&str, &str)] = &[
    ("on", "Loaded as usual"),
    ("names", "Listed by name; deferred_search loads it"),
    ("deferred", "Not listed; deferred_search finds and loads it"),
    ("off", "Not in the prompt, not searchable, and blocked"),
];
const USER: (&str, &str) = (
    "user",
    "Skills only: out of the prompt and search; /skill:name still runs",
);
const ALIASES: &[&str] = &[
    "load",
    "eager",
    "name",
    "name-only",
    "defer",
    "search",
    "disable",
    "disabled",
];
const SKILL_ALIASES: &[&str] = &["manual", "user-only"];
pub(crate) const KINDS: &[&str] = &["tools", "skills", "context", "sections"];

fn mode(skills: bool) -> Schema {
    let mut modes = MODES.to_vec();
    let mut aliases = ALIASES.to_vec();
    if skills {
        modes.insert(3, USER);
        aliases.extend(SKILL_ALIASES);
    }
    Schema::any_of([
        Schema::choice_described(&modes),
        Schema::choice(&aliases)
            .title("Alias")
            .describe("Old names of the modes")
            .deprecated(),
    ])
}

fn rules(kind: &str, help: &str, example: Value) -> Schema {
    Schema::map(mode(kind == "skills"))
        .title(kind)
        .describe(help)
        .examples([example])
}

/// The fields of a rule block; `repos` blocks have the same fields.
fn block() -> Schema {
    Schema::object()
        .prop(
            "tools",
            rules(
                "tools",
                "Tool name patterns, such as mcp__github__*. The last match wins.",
                json!({ "mcp__*": "names", "web_fetch": "off" }),
            ),
        )
        .prop(
            "skills",
            rules(
                "skills",
                "Skill name patterns. The last match wins.",
                json!({ "*": "names", "commit": "on" }),
            ),
        )
        .prop(
            "context",
            rules(
                "context",
                "Context file paths. A pattern without / or ~ at the start matches the end of a path.",
                json!({ "docs/AGENTS.md": "deferred" }),
            ),
        )
        .prop(
            "sections",
            rules(
                "sections",
                "Prompt sections other extensions add, such as mcp_servers.",
                json!({ "mcp_servers": "names" }),
            ),
        )
        .prop(
            "auto",
            Schema::any_of([
                Schema::number()
                    .min(0)
                    .describe("Percent of the context window; 0 turns it off"),
                Schema::boolean().describe("true is 10, false turns it off"),
            ])
            .title("Auto names")
            .describe(
                "Extension and MCP tools without a rule load as names when their schemas pass this percent of the context window.",
            )
            .default(DEFAULT_AUTO_PERCENT),
        )
        .prop(
            "maxResults",
            Schema::integer()
                .min(1)
                .max(50)
                .title("Search results")
                .describe("Default max_results of deferred_search.")
                .default(DEFAULT_MAX_RESULTS as u64),
        )
}

/// Rules plus `repos`, for the global file and the global setting.
pub fn schema() -> Schema {
    block().prop(
        "repos",
        Schema::map(block())
            .title("Repository rules")
            .describe("owner/name (with * and ?) to a block that applies in checkouts of that GitHub repository.")
            .examples([json!({ "yannelli/pi-rust": { "tools": { "mcp__github__delete_repo": "off" } } })]),
    )
}

pub fn settings() -> [Settings; 2] {
    [
        Settings::setting("setting", NAMESPACE, schema())
            .title("deferred setting")
            .describe("The deferred key of settings.json. /deferred set writes here. The project copy applies in a trusted project.")
            .project()
            .reload("/deferred reload"),
        Settings::file("file", "ext/deferred.json", schema())
            .title("deferred.json")
            .describe("Applies before the setting. The project file applies in a trusted project; repos there are ignored.")
            .project()
            .reload("/deferred reload"),
    ]
}

fn scope_options(usage: Usage) -> Usage {
    usage
        .opt(Opt::flag("--project", "Write the project settings.json").group("scope"))
        .opt(
            Opt::value(
                "--repo",
                "Write the rules of a repository; without a name, the cwd's repo",
                Arg::string("owner/name").optional(),
            )
            .group("scope"),
        )
}

pub fn usage() -> Usage {
    let kind = || Arg::choice("kind", KINDS);
    let pattern = || Arg::string("pattern").describe("A name or path; * and ? match");
    let mut modes: Vec<(&str, &str)> = MODES.to_vec();
    modes.insert(3, USER);
    Usage::new()
        .panel()
        .sub(
            "status",
            "Sources, rules, and what the last prompt deferred",
            Usage::new(),
        )
        .sub("reload", "Read the config again", Usage::new())
        .sub("reset", "Forget the tools the model loaded", Usage::new())
        .sub(
            "set",
            "Write one rule",
            scope_options(
                Usage::new()
                    .changes()
                    .arg(kind())
                    .arg(pattern())
                    .arg(Arg::choice_described("mode", &modes)),
            ),
        )
        .sub(
            "unset",
            "Remove one rule",
            scope_options(Usage::new().changes().arg(kind()).arg(pattern())),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("deferred", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
