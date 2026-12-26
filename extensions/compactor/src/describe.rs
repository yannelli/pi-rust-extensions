//! `--describe`: `ext/compactor.json` and the usage of the `/unipi:*` commands.
//!
//! `/unipi:compact-then` is caught in the `input` hook and is no registered command, so it
//! has no usage here.

use pi_ext_sdk::prelude::*;

use crate::config::SECTION_IDS;

const METHODS: &[(&str, &str)] = &[
    ("vcc", "Lossless structured summary, no model call"),
    ("llm", "Model-written summary"),
];

/// A method, or the old name `jev` the parser reads as `vcc`.
fn method(follow: bool) -> Schema {
    let mut methods = METHODS.to_vec();
    if follow {
        methods.insert(0, ("follow", "Same as method"));
    }
    Schema::any_of([
        Schema::choice_described(&methods),
        Schema::choice(&["jev"])
            .title("Alias")
            .describe("Old name of vcc")
            .deprecated(),
    ])
}

fn count(title: &str, help: &str, default: u64) -> Schema {
    Schema::integer()
        .min(0)
        .title(title)
        .describe(help)
        .default(default)
}

/// Pre-rework keys; each fills only keys its layer does not set.
fn legacy(schema: Schema) -> Schema {
    schema
        .prop(
            "overrideDefaultCompaction",
            Schema::boolean()
                .title("Override compaction")
                .describe("false sets method to llm.")
                .deprecated(),
        )
        .prop(
            "autoCompaction",
            Schema::object()
                .title("Auto compaction")
                .describe("enabled true sets trigger to percent; the other keys fill the same top-level keys.")
                .prop("enabled", Schema::boolean())
                .prop("thresholdPercent", Schema::number())
                .prop("notify", Schema::boolean())
                .prop("cooldownMs", Schema::integer().min(0))
                .prop("repeatMinGrowthTokens", Schema::integer().min(0))
                .deprecated(),
        )
        .prop(
            "sections",
            SECTION_IDS
                .iter()
                .fold(Schema::object(), |object, id| {
                    object.prop(id, Schema::boolean().default(true))
                })
                .title("Sections")
                .describe("false turns a section off when the file has no summarySections.")
                .deprecated(),
        )
}

pub fn schema() -> Schema {
    let compactor = Schema::object()
        .prop(
            "method",
            method(false)
                .title("Method")
                .describe("How automatic compactions summarize.")
                .default("vcc"),
        )
        .prop(
            "piCompact",
            method(true)
                .title("pi /compact")
                .describe("What pi's own /compact does.")
                .default("follow"),
        )
        .prop(
            "trigger",
            Schema::choice_described(&[
                ("pi", "pi's own context limit"),
                ("percent", "thresholdPercent of the context window"),
            ])
            .title("Trigger")
            .describe("When automatic compaction starts.")
            .default("pi"),
        )
        .prop(
            "thresholdPercent",
            Schema::number()
                .title("Threshold percent")
                .describe("Context percent for the percent trigger, held between 1 and 99.")
                .default(80),
        )
        .prop(
            "notify",
            Schema::boolean()
                .title("Notify")
                .describe("Card entries and notices for automatic compactions.")
                .default(true),
        )
        .prop(
            "smartKeepTail",
            Schema::boolean()
                .title("Smart keep tail")
                .describe("Keeps more turns while the kept tail is small.")
                .default(true),
        )
        .prop(
            "summaryBudgetTokens",
            count(
                "Summary budget",
                "Summary size in tokens; 0 scales with the history.",
                0,
            ),
        )
        .prop(
            "summarySections",
            Schema::array(Schema::choice(&SECTION_IDS))
                .unique()
                .title("Summary sections")
                .describe("The sections a vcc summary has.")
                .default(json!(SECTION_IDS)),
        )
        .prop(
            "cooldownMs",
            count(
                "Cooldown ms",
                "Minimum time between percent triggers.",
                60_000,
            ),
        )
        .prop(
            "repeatMinGrowthTokens",
            count(
                "Repeat growth tokens",
                "Growth needed to trigger again above the threshold.",
                4_000,
            ),
        )
        .prop(
            "llmInstructions",
            Schema::string()
                .multiline()
                .title("LLM instructions")
                .describe("Extra instructions for model summaries.")
                .default(""),
        )
        .prop(
            "debug",
            Schema::boolean()
                .title("Debug")
                .describe("Writes the last plan to ext/compactor/debug.json; read from the global file only.")
                .default(false),
        );
    legacy(compactor)
}

pub fn settings() -> Settings {
    Settings::file("settings", "ext/compactor.json", schema())
        .title("compactor.json")
        .describe("The project file deep-merges over the global one. A change applies at the next compaction.")
        .project()
}

/// The registered commands, in registration order, with their usage.
pub fn usages() -> [(&'static str, Usage); 6] {
    [
        (
            "unipi:compact-vcc",
            Usage::new().arg(
                Arg::string("keep:N")
                    .describe("Keep the last N user turns; 1 without it")
                    .optional(),
            ),
        ),
        (
            "unipi:compact-by-llm",
            Usage::new().arg(
                Arg::text("focus")
                    .describe("What the summary should focus on")
                    .optional(),
            ),
        ),
        (
            "unipi:session-recall",
            Usage::new().agent().arg(
                Arg::text("query").describe(
                    "Keywords or a regex; scope:all adds edited turns, page:N picks a page",
                ),
            ),
        ),
        ("unipi:compact-stats", Usage::new()),
        ("unipi:compact-doctor", Usage::new()),
        ("unipi:compact-help", Usage::new()),
    ]
}

/// The `--describe` additions: the usage of every command and the settings file.
pub fn description() -> Description {
    let mut description = Description::new();
    for (name, usage) in usages() {
        description = description.usage(name, usage);
    }
    description.settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
