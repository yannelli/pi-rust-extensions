//! `--describe`: `ext/hybrid-router.json` and `/hybrid` usage.

use pi_ext_sdk::prelude::*;

use crate::config::DEFAULT_BUSY_LOAD_PER_CORE;

pub const FILE: &str = "ext/hybrid-router.json";

/// `provider/id`; the id may contain `/`. `ModelRef::parse` rejects an empty provider or id.
fn model(title: &str, help: &str, example: &str) -> Schema {
    Schema::string()
        .pattern("^[^/]+/.+$")
        .min_length(3)
        .title(title)
        .describe(help)
        .suggest("model")
        .examples([json!(example)])
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "local",
            model(
                "Local model",
                "A chat model with a classifier of the same provider and id; it answers simple prompts.",
                "llama.cpp/unsloth/Qwen3.8-27B-GGUF:Q4_K_M",
            ),
        )
        .prop(
            "remote",
            model(
                "Remote model",
                "The model for complex prompts and for all prompts while the machine is busy.",
                "zai/glm-5.3",
            ),
        )
        .prop(
            "busyLoadPerCore",
            Schema::number()
                .title("Busy load per core")
                .describe("Above this 1-minute load average per core, prompts skip the classifier and go to the remote model.")
                .default(DEFAULT_BUSY_LOAD_PER_CORE),
        )
        .required(&["local", "remote"])
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("hybrid-router.json")
        .describe("/hybrid writes this file. pi reads it at start, so restart pi after a change.")
}

pub fn usage() -> Usage {
    Usage::new()
        .changes()
        .sub(
            "status",
            "Show the models and the load per core",
            Usage::new(),
        )
        .sub(
            "off",
            "Remove the config and hybrid/auto",
            Usage::new().changes(),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("hybrid", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
