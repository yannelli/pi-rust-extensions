//! `--describe`: the `observational-memory` files and setting, and `/om:*` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{Config, SETTINGS_NAMESPACE, THINKING_LEVELS};

fn tokens(title: &str, help: &str, default: u64) -> Schema {
    Schema::integer()
        .min(1)
        .title(title)
        .describe(help)
        .default(default)
}

/// The keys `config::apply` reads; every source has the same fields.
pub fn schema() -> Schema {
    let d = Config::default();
    Schema::object()
        .prop(
            "observeAfterTokens",
            tokens(
                "Observe after tokens",
                "Session growth that starts the observer.",
                d.observe_after_tokens,
            ),
        )
        .prop(
            "reflectAfterTokens",
            tokens(
                "Reflect after tokens",
                "Session growth that starts the reflector.",
                d.reflect_after_tokens,
            ),
        )
        .prop(
            "observerChunkMaxTokens",
            Schema::integer()
                .min(1)
                .title("Observer chunk tokens")
                .describe("Most estimated tokens per observer chunk; without it, a fifth of the model context window.")
                .examples([json!(60_000)]),
        )
        .prop(
            "compactAfterTokens",
            tokens(
                "Compact after tokens",
                "Estimated source tokens since the last compaction that start one.",
                d.compact_after_tokens,
            ),
        )
        .prop(
            "compactAfterTokensMode",
            Schema::choice_described(&[
                ("calibrated", "Uses compactAfterTokens"),
                ("ratio", "Uses the context window times compactAfterTokensRatio"),
            ])
            .title("Compaction threshold mode")
            .describe("How the compaction threshold is chosen.")
            .default(d.compact_after_tokens_mode),
        )
        .prop(
            "compactAfterTokensRatio",
            // The parser needs 0 < ratio < 1; the subset has only inclusive bounds.
            Schema::number()
                .min(0)
                .max(1)
                .title("Compaction ratio")
                .describe("Context window share for ratio mode, more than 0 and less than 1.")
                .default(d.compact_after_tokens_ratio),
        )
        .prop(
            "observationsPoolMaxTokens",
            tokens(
                "Pool max tokens",
                "Observation size in a compaction that folds all memory.",
                d.observations_pool_max_tokens,
            ),
        )
        .prop(
            "observationsPoolTargetTokens",
            tokens(
                "Pool target tokens",
                "Active pool target for the dropper; half the maximum unless it is less than it.",
                d.observations_pool_target_tokens,
            ),
        )
        .prop(
            "agentMaxTurns",
            tokens(
                "Agent max turns",
                "Accepted for compatibility; each worker makes one completion.",
                d.agent_max_turns,
            )
            .deprecated(),
        )
        .prop(
            "agentMaxTokens",
            tokens(
                "Agent max tokens",
                "Most output tokens per worker completion, limited by the model.",
                d.agent_max_tokens,
            ),
        )
        .prop(
            "model",
            Schema::object()
                .title("Worker model")
                .describe("The model the memory workers call; the session model without it.")
                .prop(
                    "provider",
                    Schema::string()
                        .min_length(1)
                        .examples([json!("anthropic")]),
                )
                .prop(
                    "id",
                    Schema::string()
                        .min_length(1)
                        .examples([json!("claude-haiku-5-5")]),
                )
                .prop(
                    "thinking",
                    Schema::choice(&THINKING_LEVELS)
                        .suggest("thinking")
                        .describe("Sent only to a reasoning model.")
                        .default("low"),
                )
                .required(&["provider", "id"]),
        )
        .prop(
            "showWorkerNotifications",
            Schema::boolean()
                .title("Worker notifications")
                .describe("Shows worker progress; errors always show.")
                .default(d.show_worker_notifications),
        )
        .prop(
            "passive",
            Schema::boolean()
                .title("Passive")
                .describe("Stops the workers and automatic compaction; PI_OBSERVATIONAL_MEMORY_PASSIVE overrides it.")
                .default(d.passive),
        )
        .prop(
            "debugLog",
            Schema::boolean()
                .title("Debug log")
                .describe("Writes an NDJSON debug log under ext/observational-memory/debug.")
                .default(d.debug_log),
        )
}

const PATH: &str = "ext/observational-memory.json";

/// The sources `host_glue::load_config` merges; a later one wins per key.
pub fn settings() -> [Settings; 2] {
    [
        Settings::file("file", PATH, schema())
            .title("observational-memory.json")
            .describe("The global file is the lowest source and the project file the highest. The project file applies only in a trusted project.")
            .project(),
        Settings::setting("setting", SETTINGS_NAMESPACE, schema())
            .title("observational-memory setting")
            .describe("The observational-memory key of settings.json, above the global file and below the project file.")
            .project(),
    ]
}

/// The `/om:view` modes, as `commands::view_text` matches them.
pub const VIEW_MODES: [&str; 2] = ["visible", "full"];

pub fn status_usage() -> Usage {
    Usage::new()
}

pub fn view_usage() -> Usage {
    Usage::new()
        .sub(
            VIEW_MODES[0],
            "The memory in the last compaction",
            Usage::new(),
        )
        .sub(VIEW_MODES[1], "All recorded memory", Usage::new())
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("om:status", status_usage())
        .usage("om:view", view_usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
