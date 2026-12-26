//! `--describe`: `ext/tool-results.json` and `/tool-results` usage.
//!
//! The keys, kinds, minimums, and scopes come from [`FIELDS`]; this file adds the labels.

use pi_ext_sdk::prelude::*;

use crate::config::{Config, FIELDS, FILE_NAME, Field, JSON_FORMATS, Kind};

/// The title and description of each key of [`FIELDS`].
const TEXT: &[(&str, &str, &str)] = &[
    ("enabled", "Enabled", "Turns every transform on or off."),
    (
        "dryRun",
        "Dry run",
        "Measures the savings without changing results.",
    ),
    (
        "defaultRules",
        "Built-in read rule",
        "Leaves read output to large-result storage only.",
    ),
    (
        "errors",
        "Error results",
        "What applies to results with isError.",
    ),
    (
        "ansi",
        "Strip ANSI escapes",
        "Removes terminal color and cursor codes.",
    ),
    (
        "progress",
        "Progress bars",
        "Removes progress bars and spinners.",
    ),
    (
        "control",
        "Control characters",
        "Removes control characters.",
    ),
    (
        "whitespace",
        "Trailing whitespace",
        "Removes trailing spaces and runs of blank lines.",
    ),
    (
        "collapseSpaces",
        "Collapse inner spaces",
        "Collapses runs of spaces inside lines.",
    ),
    (
        "dedupe",
        "Collapse repeated lines",
        "Collapses runs of the same line.",
    ),
    (
        "dedupeMin",
        "Repeats before collapsing",
        "Repeats a line needs before it collapses.",
    ),
    (
        "base64",
        "Elide base64",
        "Elides base64 blobs and data URIs.",
    ),
    (
        "base64Min",
        "Minimum blob length",
        "Characters a blob needs before it is elided.",
    ),
    (
        "stackTraces",
        "Fold stack traces",
        "Folds the middle frames of long stack traces.",
    ),
    (
        "stackMaxFrames",
        "Frames per trace",
        "Frames a folded trace keeps.",
    ),
    (
        "longLines",
        "Clip long lines",
        "Clips lines longer than the limit.",
    ),
    (
        "longLineChars",
        "Line length limit",
        "Characters a line keeps before it is clipped.",
    ),
    ("json", "JSON format", "What a JSON result becomes."),
    (
        "jsonStrip",
        "Drop empty fields",
        "Drops null and empty fields before any format.",
    ),
    (
        "jsonDropDefaults",
        "Drop false and 0",
        "With stripping, also drops false and 0.",
    ),
    (
        "truncate",
        "Store large results",
        "Stores large results behind tool_result_get.",
    ),
    (
        "threshold",
        "Threshold characters",
        "Characters before a result is stored.",
    ),
    (
        "headChars",
        "Preview head characters",
        "Characters of the stored result shown at the start.",
    ),
    (
        "tailChars",
        "Preview tail characters",
        "Characters of the stored result shown at the end.",
    ),
    (
        "keepElided",
        "Store elided results",
        "Stores results that lost content to eliding or clipping.",
    ),
    (
        "contextChars",
        "Search context characters",
        "Default context around a tool_result_get search match.",
    ),
    (
        "maxMatches",
        "Search matches",
        "Default number of search matches tool_result_get returns.",
    ),
    (
        "expandOriginal",
        "Show full result",
        "Stores every changed result and shows it in an expanded row.",
    ),
    (
        "expandedMaxHeight",
        "Expanded height",
        "Lines of the expanded view.",
    ),
    (
        "embedOriginal",
        "Embed in session",
        "Also keeps the full text in the session file.",
    ),
    (
        "retentionDays",
        "Retention days",
        "Days to keep stored results; 0 keeps them.",
    ),
    (
        "retentionMaxMb",
        "Store size limit",
        "Size limit of the store in MB; 0 sets none.",
    ),
    (
        "keepWhileSessionExists",
        "Keep while session exists",
        "Results of an existing session file skip retentionDays.",
    ),
];

const JSON_HELP: [&str; 5] = [
    "Token-oriented object notation",
    "Minified",
    "Minified, without null and empty fields",
    "CSV for arrays of objects with one key set, else minified",
    "Unchanged",
];
const ERROR_HELP: [&str; 3] = ["Cleanup steps only", "Every transform", "Unchanged"];

/// `defaults` is `None` in a rule, where an absent key inherits the global value.
fn field_schema(field: &Field, defaults: Option<&Config>) -> Schema {
    let (_, title, help) = TEXT
        .iter()
        .find(|(key, _, _)| *key == field.key)
        .unwrap_or_else(|| panic!("no describe text for {}", field.key));
    let schema = match field.kind {
        Kind::Bool => Schema::boolean(),
        // Smaller numbers read as the minimum.
        Kind::Num(min) => Schema::integer().min(min as u64),
        Kind::Choice(values) => {
            let help: &[&str] = if values == JSON_FORMATS {
                &JSON_HELP
            } else {
                &ERROR_HELP
            };
            let pairs: Vec<(&str, &str)> =
                values.iter().copied().zip(help.iter().copied()).collect();
            Schema::choice_described(&pairs)
        }
    };
    let schema = if field.key == "json" {
        Schema::any_of([
            schema,
            Schema::choice(&["csv"])
                .title("Alias")
                .describe("Old name of table")
                .deprecated(),
        ])
    } else {
        schema
    };
    let schema = schema.title(title).describe(help);
    match defaults {
        Some(config) => schema.default(config.get(field.key)),
        None => schema,
    }
}

/// The keys a `tools` rule overrides: every [`FIELDS`] key that is not global-only.
fn rule() -> Schema {
    FIELDS
        .iter()
        .filter(|field| !field.global)
        .fold(Schema::object(), |object, field| {
            object.prop(field.key, field_schema(field, None))
        })
}

pub fn schema() -> Schema {
    let defaults = Config::default();
    FIELDS
        .iter()
        .fold(Schema::object(), |object, field| {
            object.prop(field.key, field_schema(field, Some(&defaults)))
        })
        .prop(
            "tools",
            Schema::map(rule())
                .title("Per-tool rules")
                .describe("A tool name or glob with * and ? to the keys it sets; later rules win.")
                .examples([
                    json!({ "bash": { "threshold": 40_000 }, "mcp__*": { "json": "table" } }),
                ]),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", &format!("ext/{FILE_NAME}"), schema())
        .title("tool-results.json")
        .describe("The panel writes the global file. A trusted project file merges over it.")
        .project()
        .reload("/tool-results status")
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .sub("status", "Settings and rules in effect", Usage::new())
        .sub(
            "preview",
            "The last result after the transforms",
            Usage::new(),
        )
        .sub("stats", "Characters saved per tool", Usage::new())
        .sub("list", "Stored results, newest first", Usage::new())
        .sub(
            "purge",
            "Remove stored results",
            Usage::new()
                .changes()
                .sub(
                    "session",
                    "The stored results of this session",
                    Usage::new(),
                )
                .sub("all", "Every stored result", Usage::new())
                .arg(Arg::string("result_id").describe("One stored result, such as tr-1a2b3c4d")),
        )
        .sub("reset", "Clear the saved stats", Usage::new().changes())
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage(crate::NAME, usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
