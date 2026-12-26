//! `--describe`: `ext/typesafe.json` and `/typesafe` usage.

use pi_ext_sdk::prelude::*;

use crate::backends::{DEFAULT_BACKEND, NAMES};
use crate::gate::{DEFAULT_ASK_AT, DEFAULT_BLOCK_AT, DEFAULT_TOOLS};

pub const FILE: &str = "ext/typesafe.json";

const ON_ERROR: &[(&str, &str)] = &[
    ("allow", "Run the call and warn once per kind of failure"),
    ("ask", "Ask the user to confirm the call"),
    ("block", "Block the call"),
];

fn daily_cap(title: &str, help: &str, unit: Schema) -> Schema {
    unit.min(0).title(title).describe(help)
}

fn probability(title: &str, help: &str, default: f64) -> Schema {
    Schema::number()
        .min(0)
        .max(1)
        .title(title)
        .describe(help)
        .default(default)
}

fn gate() -> Schema {
    Schema::object()
        .title("Tool-call gate")
        .describe("TypeSafe reviews tool calls against the rules and blocks calls that break them; each review sends the call input to the backend.")
        .prop(
            "enabled",
            Schema::boolean()
                .title("Gate on")
                .describe("Reviews calls only while TypeSafe is enabled; an untrusted project cannot set it.")
                .default(false),
        )
        .prop(
            "tools",
            Schema::array(Schema::string().suggest("tool").examples([json!("bash")]))
                .title("Gated tools")
                .describe("Tool names to review; * reviews every tool.")
                .default(json!(DEFAULT_TOOLS)),
        )
        .prop(
            "blockAt",
            probability(
                "Block at",
                "A call is blocked when the probability of a violation of any rule reaches this value.",
                DEFAULT_BLOCK_AT,
            ),
        )
        .prop(
            "askAt",
            probability(
                "Ask at",
                "From this value up to blockAt the user confirms the call; without a UI it is blocked.",
                DEFAULT_ASK_AT,
            ),
        )
        .prop(
            "onError",
            Schema::choice_described(ON_ERROR)
                .title("On error")
                .describe("What a call gets when TypeSafe fails, times out, or reaches a daily cap.")
                .default("allow"),
        )
        // Rule names must be 1 to 100 characters; the subset cannot bound map keys.
        .prop(
            "rules",
            Schema::map(Schema::any_of([
                Schema::string()
                    .min_length(1)
                    .pattern("\\S")
                    .describe("What is not allowed, in plain language"),
                Schema::null().describe("In the project file: removes the global rule"),
            ]))
            .title("Rules")
            .describe("Rule name (1 to 100 characters) to rule text; without rules no call is reviewed.")
            .examples([json!({ "no_prod": "The command changes production systems or prod databases" })]),
        )
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "enabled",
            Schema::boolean()
                .title("Enabled")
                .describe("Enables the tool in each session; PI_TYPESAFE_ENABLED wins, and a project file needs trust.")
                .default(false),
        )
        .prop(
            "backend",
            Schema::choice(&NAMES)
                .title("Backend")
                .describe("The judgment service; global file only, applies after /reload. PI_TYPESAFE_BACKEND wins.")
                .default(DEFAULT_BACKEND),
        )
        .prop(
            "model",
            Schema::string()
                .min_length(1)
                .title("Model")
                .describe("The backend model id; global file only. /typesafe models writes it, and PI_TYPESAFE_MODEL wins.")
                .examples([json!("jev-latest")]),
        )
        .prop(
            "priceUsdPerMtok",
            Schema::number()
                .min(0)
                .title("Model price")
                .describe("USD per million input tokens of the saved model, written by /typesafe models.")
                .read_only()
                .examples([json!(0.05)]),
        )
        .prop(
            "maxRequestsPerDay",
            daily_cap(
                "Daily requests",
                "Daily request cap; 0 or absent is no cap, and the lowest cap of all sources wins.",
                Schema::integer(),
            ),
        )
        .prop(
            "maxInputTokensPerDay",
            daily_cap(
                "Daily input tokens",
                "Daily input token cap; 0 or absent is no cap, and the lowest cap of all sources wins.",
                Schema::integer(),
            ),
        )
        .prop(
            "maxUsdPerDay",
            daily_cap(
                "Daily spend",
                "Daily cost cap in USD; 0 or absent is no cap, and the lowest cap of all sources wins.",
                Schema::number(),
            ),
        )
        .prop("gate", gate())
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("typesafe.json")
        .describe("The project file sets enabled only in a trusted project; an untrusted one can only tighten the gate and caps.")
        .project()
}

pub fn usage() -> Usage {
    let backend = || {
        Arg::choice("backend", &NAMES)
            .describe("A backend other than the active one")
            .optional()
    };
    Usage::new()
        .sub(
            "status",
            "Show the gate, backend, key, and counters",
            Usage::new(),
        )
        .sub(
            "login",
            "Verify and save an API key",
            Usage::new().panel().changes().arg(backend()),
        )
        .sub(
            "logout",
            "Remove the stored API key",
            Usage::new().changes().arg(backend()),
        )
        .sub(
            "setup",
            "Log in, or show the key source",
            Usage::new().panel().changes(),
        )
        .sub("enable", "Enable the tool for this session", Usage::new())
        .sub("disable", "Disable the tool for this session", Usage::new())
        .sub("test", "Send the sample request", Usage::new())
        .sub(
            "playground",
            "Edit and send the sample request",
            Usage::new(),
        )
        .sub("models", "Pick and save the model", Usage::new().changes())
        .sub(
            "backend",
            "Show or save the backend",
            Usage::new().changes().arg(
                Arg::choice("name", &NAMES)
                    .describe("Saves the backend; applies after /reload")
                    .optional(),
            ),
        )
        .sub(
            "gate",
            "Show the tool-call gate",
            Usage::new()
                .sub(
                    "on",
                    "Turn the gate on in the global file",
                    Usage::new().changes(),
                )
                .sub(
                    "off",
                    "Turn the gate off in the global file",
                    Usage::new().changes(),
                )
                .sub(
                    "test",
                    "Review a sample bash command",
                    Usage::new().arg(Arg::text("command").describe("The bash command to review")),
                ),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("typesafe", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
