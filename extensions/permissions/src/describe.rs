//! `--describe`: the pi rules file `ext/permissions.json` and `/permissions` usage. The Claude
//! Code and Codex files it also reads live outside the agent dir and belong to those tools.

use pi_ext_sdk::prelude::*;

use crate::rules::Source;

pub const FILE: &str = "ext/permissions.json";

/// `Mode::parse` names plus the two `mode::effective` switches; another name applies no mode.
const MODES: &[(&str, &str)] = &[
    ("claude", "Use the Claude Code defaultMode"),
    ("pi", "No mode; pi decides calls no rule matches"),
    ("default", "Ask before edits, writes, and risky commands"),
    ("manual", "Same as default"),
    ("auto", "Same as default; pi has no classifier"),
    (
        "acceptEdits",
        "Also run edits inside the working directories",
    ),
    ("plan", "Deny edits and writes"),
    ("dontAsk", "Deny every call that would ask"),
    ("bypassPermissions", "Leave unmatched calls to pi"),
];

const SOURCES: &[(Source, &str)] = &[
    (Source::ClaudeManaged, "Claude Code managed settings."),
    (Source::ClaudeUser, "~/.claude/settings.json."),
    (
        Source::ClaudeProject,
        ".claude/settings.json of the project.",
    ),
    (
        Source::ClaudeLocal,
        ".claude/settings.local.json of the project.",
    ),
    (
        Source::CodexManaged,
        "Codex requirements.toml and managed_config.toml.",
    ),
    (Source::CodexSystem, "Codex system rules files."),
    (Source::CodexUser, "~/.codex/rules/*.rules."),
    (
        Source::CodexProject,
        ".codex/rules/*.rules up to the git root.",
    ),
    (
        Source::PiGlobal,
        "The allow, ask, and deny lists of both pi files.",
    ),
];

fn rules(title: &str, help: &str, example: &str) -> Schema {
    Schema::array(Schema::string().min_length(1).examples([json!(example)]))
        .title(title)
        .describe(help)
        .default(json!([]))
}

pub fn schema() -> Schema {
    let mut sources = Schema::map(Schema::boolean());
    for (source, help) in SOURCES {
        sources = sources.prop(source.key(), Schema::boolean().describe(help).default(true));
    }
    Schema::object()
        .prop(
            "sources",
            sources
                .title("Sources")
                .describe("Source keys to false to turn them off; the project file wins per key."),
        )
        .prop(
            "scope",
            Schema::choice(&["global", "project"])
                .title("Scope for new rules")
                .describe("The pi file that new rules and source changes go to.")
                .default("global"),
        )
        .prop(
            "defaultMode",
            Schema::choice_described(MODES)
                .title("Mode")
                .describe("The mode for calls no rule decides; Claude managed settings still win.")
                .default("claude"),
        )
        .prop(
            "allow",
            rules(
                "Allow rules",
                "Claude rule syntax; a /path pattern anchors at the cwd.",
                "Bash(npm test *)",
            ),
        )
        .prop(
            "ask",
            rules("Ask rules", "Claude rule syntax.", "Bash(git push *)"),
        )
        .prop(
            "deny",
            rules("Deny rules", "Claude rule syntax.", "Read(./.env)"),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("permissions.json")
        .describe(
            "The project file applies in a trusted project. Each tool call reads both files again.",
        )
        .project()
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .changes()
        .sub("list", "Show sources and rules", Usage::new())
        .sub(
            "test",
            "Show the decision for a sample call",
            Usage::new().arg(
                Arg::text("sample")
                    .describe("A bash command or Tool(argument), such as Read(./.env)"),
            ),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("permissions", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
