//! `--describe`: `ext/claude-marketplace.json` and `/claude-plugins` usage.

use pi_ext_sdk::prelude::*;

use crate::settings::PATH_KINDS;

const ARG_INDEX: &[(&str, &str)] = &[
    (
        "auto",
        "$0 counts from 0 when a command uses $0, $ARGUMENTS[N], or arguments",
    ),
    ("zero", "$N counts from 0"),
    ("one", "$N counts from 1"),
];

fn strict() -> Schema {
    Schema::boolean().title("Strict").describe(
        "Overrides the marketplace entry's strict; without it, the entry's value applies.",
    )
}

fn argument_index() -> Schema {
    Schema::any_of([
        Schema::choice_described(ARG_INDEX),
        Schema::choice(&["0", "1"])
            .title("Alias")
            .describe("0 is zero and 1 is one"),
    ])
    .title("Argument indexing")
    .describe("How $N in a command counts arguments.")
    .default("auto")
}

fn env() -> Schema {
    Schema::map(Schema::string())
        .title("Environment")
        .describe("Extra env for the plugin; each name takes the most specific layer's value.")
        .examples([json!({ "TEAM": "core" })])
}

fn glob(example: &str) -> Schema {
    Schema::string().examples([json!(example)])
}

fn rule() -> Schema {
    Schema::object()
        .prop(
            "match",
            Schema::object()
                .title("Match")
                .describe("Globs with * and ?, case-insensitive; an absent key matches all.")
                .prop("plugin", glob("fmt").describe("Plugin name"))
                .prop(
                    "agent",
                    glob("fmt-review*").describe("Claude or staged agent name"),
                )
                .prop(
                    "model",
                    glob("opus*").describe("Claude model; inherit when unset"),
                )
                .prop("effort", glob("high").describe("Claude effort")),
        )
        .prop(
            "provider",
            Schema::string()
                .describe("Provider of model; a rule with provider needs model.")
                .examples([json!("anthropic")]),
        )
        .prop(
            "model",
            Schema::string()
                .describe("provider/model, a model id with provider, or inherit.")
                .suggest("model")
                .examples([json!("claude-opus-5-5")]),
        )
        .prop(
            "thinking",
            Schema::string()
                .describe("A pi thinking level or inherit.")
                .suggest("thinking")
                .examples([json!("high")]),
        )
}

fn agent_models() -> Schema {
    Schema::array(rule())
        .title("Agent models")
        .describe("Rules that map agent model and effort; the first match wins.")
}

/// `strict`, `argumentIndex`, `env`, and `agentModels`: read at the top level, per marketplace,
/// and per plugin.
fn layer(schema: Schema) -> Schema {
    schema
        .prop("strict", strict())
        .prop("argumentIndex", argument_index())
        .prop("env", env())
        .prop("agentModels", agent_models())
}

fn component_paths(title: &str, help: &str) -> Schema {
    let mut kinds = Schema::object().title(title).describe(help).closed();
    for kind in PATH_KINDS {
        kinds = kinds.prop(
            kind,
            Schema::any_of([
                Schema::string().min_length(1),
                Schema::array(Schema::string().min_length(1)),
            ])
            .describe("Relative paths inside the plugin root")
            .examples([json!(format!("./{kind}"))]),
        );
    }
    kinds
}

fn marketplace() -> Schema {
    layer(
        Schema::object()
            .prop(
                "source",
                Schema::string()
                    .min_length(1)
                    .title("Source")
                    .describe(
                        "A git URL, owner/repo, or an absolute path, as marketplace add got it.",
                    )
                    .examples([json!("owner/repo")]),
            )
            .prop(
                "autoUpdate",
                Schema::boolean()
                    .title("Auto-update")
                    .describe("Update at session start.")
                    .default(false),
            )
            .required(&["source"]),
    )
}

fn plugin() -> Schema {
    layer(
        Schema::object().prop(
            "enabled",
            Schema::boolean()
                .title("Enabled")
                .describe("Installed and staged.")
                .default(true),
        ),
    )
    .prop(
        "paths",
        component_paths(
            "Component paths",
            "Replaces what the manifest declares for each kind.",
        ),
    )
    .prop(
        "extraPaths",
        component_paths("Extra paths", "Adds paths after the manifest rules."),
    )
}

pub fn schema() -> Schema {
    layer(Schema::object())
        .prop(
            "marketplaces",
            Schema::map(marketplace())
                .title("Marketplaces")
                .describe("Marketplace name to its source; update adds the missing ones.")
                .examples([json!({ "acme": {
                    "source": "owner/repo",
                    "autoUpdate": true,
                    "strict": false,
                    "argumentIndex": "one",
                    "env": { "TEAM": "acme" },
                    "agentModels": [{ "model": "inherit" }]
                } })]),
        )
        .prop(
            "plugins",
            Schema::map(plugin())
                .title("Plugins")
                .describe("plugin@marketplace to its entry; update installs the enabled missing ones.")
                .examples([json!({ "fmt@acme": {
                    "enabled": true,
                    "strict": true,
                    "argumentIndex": "zero",
                    "env": { "TEAM": "fmt" },
                    "agentModels": [{ "match": { "agent": "fast" }, "provider": "ollama", "model": "qwen3" }],
                    "paths": { "commands": ["./commands", "./more-commands"] },
                    "extraPaths": { "skills": "./extra-skills" }
                } })]),
        )
        .prop(
            "outputStyle",
            Schema::string()
                .title("Output style")
                .describe("The selected <plugin>:<style>; a style forced by its plugin wins.")
                .examples([json!("fmt:terse")]),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", "ext/claude-marketplace.json", schema())
        .title("claude-marketplace.json")
        .describe("Commands write it too. Project keys apply to plugins installed in a trusted project; a change applies on update or reinstall.")
        .project()
}

fn scope(usage: Usage) -> Usage {
    usage.opt(Opt::value(
        "--scope",
        "user (the agent dir) or project",
        Arg::choice("scope", &["user", "project"]),
    ))
}

fn scope_default_user(usage: Usage) -> Usage {
    usage.opt(Opt::value(
        "--scope",
        "user (the agent dir) or project",
        Arg::choice("scope", &["user", "project"]).default("user"),
    ))
}

fn plugin_id() -> Arg {
    Arg::string("plugin@marketplace")
}

fn marketplace_name() -> Arg {
    Arg::string("marketplace")
}

fn plugin_list() -> Usage {
    scope(
        Usage::new()
            .arg(marketplace_name().optional())
            .opt(Opt::flag("--installed", "Only installed plugins"))
            .opt(Opt::flag("--available", "Only installable plugins"))
            .opt(Opt::flag("--unavailable", "Only unavailable plugins")),
    )
}

fn marketplace_usage() -> Usage {
    Usage::new()
        .sub(
            "add",
            "Add a marketplace",
            scope_default_user(
                Usage::new()
                    .changes()
                    .arg(Arg::string("source").describe("A git URL, owner/repo, or path")),
            ),
        )
        .sub("list", "List marketplaces", scope(Usage::new()))
        .sub(
            "update",
            "Pull a marketplace and reinstall its plugins; all without a name",
            scope(Usage::new().changes().arg(marketplace_name().optional())),
        )
        .sub(
            "remove",
            "Uninstall its plugins and delete the clone",
            scope(Usage::new().changes().arg(marketplace_name())),
        )
        .sub(
            "autoupdate",
            "Update it at session start",
            Usage::new().changes().arg(marketplace_name()),
        )
        .sub(
            "noautoupdate",
            "Stop updating it at session start",
            Usage::new().changes().arg(marketplace_name()),
        )
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .sub(
            "marketplace",
            "Add, list, update, or remove marketplaces",
            marketplace_usage(),
        )
        .sub("list", "List plugins", plugin_list())
        .sub(
            "info",
            "Show a plugin's status and components",
            Usage::new().arg(plugin_id()),
        )
        .sub(
            "install",
            "Install a plugin, or the one plugin of a source",
            scope_default_user(Usage::new().changes().arg(
                Arg::string("target").describe("plugin@marketplace, or a source to add first"),
            )),
        )
        .sub(
            "reinstall",
            "Install a plugin again in its scope",
            scope(Usage::new().changes().arg(plugin_id())),
        )
        .sub(
            "update",
            "Update a plugin; everything without a name",
            scope(Usage::new().changes().arg(plugin_id().optional())),
        )
        .sub(
            "uninstall",
            "Remove a plugin and its files",
            scope(Usage::new().changes().arg(plugin_id())),
        )
        .sub(
            "enable",
            "Stage a plugin again",
            scope(Usage::new().changes().arg(plugin_id())),
        )
        .sub(
            "disable",
            "Remove the staged components, keep the plugin",
            scope(Usage::new().changes().arg(plugin_id())),
        )
        .sub(
            "import",
            "Install from Claude Code settings",
            scope(Usage::new().changes()),
        )
        .sub(
            "config",
            "Show or set a plugin's user config",
            scope(
                Usage::new().changes().arg(plugin_id()).arg(
                    Arg::text("values")
                        .describe("KEY=VALUE pairs; KEY= clears one")
                        .optional(),
                ),
            ),
        )
        .sub(
            "style",
            "List or select an output style",
            scope_default_user(
                Usage::new().changes().arg(
                    Arg::string("style")
                        .describe("<plugin>:<style>, or off to clear")
                        .optional(),
                ),
            ),
        )
        .sub("browse", "Same as list", plugin_list())
        .sub("help", "Show the subcommands", Usage::new())
}

/// The `--describe` additions: the usage of both commands and the settings file.
pub fn description() -> Description {
    let mut description = Description::new();
    for name in crate::COMMANDS {
        description = description.usage(name, usage());
    }
    description.settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
