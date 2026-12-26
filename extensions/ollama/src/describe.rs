//! `--describe`: `ext/ollama.json` and `/ollama` usage.

use pi_ext_sdk::prelude::*;

pub const FILE: &str = "ext/ollama.json";

pub fn schema() -> Schema {
    // No default: without the key, OLLAMA_HOST applies, else http://127.0.0.1:11434.
    Schema::object().prop(
        "host",
        Schema::string()
            .min_length(1)
            .pattern(".*\\S.*")
            .title("Ollama host")
            .describe(
                "host, host:port, :port, or a URL; OLLAMA_HOST or 127.0.0.1:11434 without it.",
            )
            .examples([json!("http://127.0.0.1:11434"), json!("box:11434")]),
    )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .describe("A trusted project's host wins over the global one. /ollama host writes the global file.")
        .project()
        .reload("/ollama refresh")
}

pub fn usage() -> Usage {
    let model = || Arg::string("model").describe("An Ollama model name such as llama3.2");
    Usage::new()
        .panel()
        .sub("list", "Open the model panel", Usage::new().panel())
        .sub(
            "refresh",
            "Discover the models and register them",
            Usage::new(),
        )
        .sub(
            "pull",
            "Download a model",
            Usage::new().changes().arg(model()),
        )
        .sub(
            "delete",
            "Delete a model",
            Usage::new().changes().arg(model()),
        )
        .sub("show", "Show a model's details", Usage::new().arg(model()))
        .sub(
            "host",
            "Show the host, or set the global host",
            Usage::new().changes().arg(
                Arg::string("url")
                    .describe("Write this host to the global file")
                    .optional(),
            ),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("ollama", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
