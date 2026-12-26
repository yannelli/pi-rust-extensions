//! `--describe`: `ext/statusline.json`, the old `statusLine` setting, and `/statusline` usage.

use pi_ext_sdk::prelude::*;

use crate::presets::preset_names;
use crate::themes::theme_names;

/// Every name `Segment::from_name` accepts: the segment names, then the Codex aliases.
pub const SEGMENT_NAMES: &[&str] = &[
    "cwd",
    "dir",
    "project",
    "branch",
    "session",
    "sessionId",
    "model",
    "modelWithReasoning",
    "provider",
    "thinking",
    "fastMode",
    "tokens",
    "tokensIn",
    "tokensOut",
    "tokensUsed",
    "cache",
    "cacheHit",
    "cost",
    "context",
    "contextUsed",
    "contextRemaining",
    "contextWindow",
    "contextBar",
    "contextTokens",
    "contextHeadroom",
    "usage",
    "usageReset",
    "version",
    "runState",
    "time",
    "user",
    "host",
    "logo",
    "fill",
];

pub const SEGMENT_ALIASES: &[&str] = &[
    "current-dir",
    "project-name",
    "git-branch",
    "thread-title",
    "session-name",
    "session-id",
    "thread-id",
    "model-with-reasoning",
    "reasoning",
    "fast-mode",
    "total-input-tokens",
    "total-output-tokens",
    "used-tokens",
    "context-used",
    "context-remaining",
    "context-window-size",
    "context-tokens",
    "context-headroom",
    "tokensRemaining",
    "codex-version",
    "run-state",
];

/// The names `ThemeColor::from_name` accepts; the last two read as `border`.
pub const COLOR_TOKENS: &[&str] = &[
    "accent",
    "text",
    "muted",
    "dim",
    "success",
    "warning",
    "error",
    "border",
    "borderAccent",
    "borderMuted",
];

/// `Chip::from_name`; `pills` reads as `block`.
pub const CHIPS: &[&str] = &[
    "plain",
    "block",
    "rounded",
    "powerline",
    "slanted",
    "brackets",
    "dot",
    "pills",
];

pub const ICONS: &[&str] = &["unicode", "nerd", "emoji", "none"];

const HEX6: &str = "^#[0-9a-fA-F]{6}$";
const HEX3_OR_6: &str = "^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$";

fn segment_name() -> Schema {
    Schema::any_of([
        Schema::choice(SEGMENT_NAMES),
        Schema::choice(SEGMENT_ALIASES)
            .title("Codex name")
            .describe("A Codex status_line item name"),
    ])
}

/// A pi theme token or a hex color; `short` also allows `#rgb`.
fn color(short: bool) -> Schema {
    let (pattern, help) = if short {
        (HEX3_OR_6, "#rrggbb or #rgb")
    } else {
        (HEX6, "#rrggbb")
    };
    Schema::any_of([
        Schema::choice(COLOR_TOKENS).title("Theme token"),
        Schema::string()
            .pattern(pattern)
            .title("Hex color")
            .describe(help)
            .examples([json!("#245a81")]),
    ])
}

/// The badge fields of an object entry of `segments`.
fn badge(kind: Schema) -> Schema {
    kind.prop(
        "color",
        color(false)
            .title("Color")
            .describe("Text color on text-only shapes, fill on filled ones."),
    )
    .prop(
        "icon",
        Schema::string()
            .title("Icon")
            .describe("Replaces the segment icon; empty hides it.")
            .examples([json!("◆")]),
    )
    .prop("foreground", color(true).title("Text color"))
    .prop("background", color(true).title("Fill color"))
}

/// One entry of `segments`, as `Item::parse` reads it. An entry it cannot read is skipped.
fn item() -> Schema {
    Schema::any_of([
        segment_name(),
        badge(Schema::object().prop("segment", segment_name()))
            .title("Segment badge")
            .required(&["segment"]),
        badge(Schema::object().prop(
            "text",
            Schema::string().title("Text").examples([json!("λ")]),
        ))
        .title("Text badge")
        .required(&["text"]),
    ])
}

pub fn schema() -> Schema {
    let mut themes = vec!["terminal"];
    themes.extend(theme_names());
    let presets: Vec<&str> = preset_names().collect();
    let chip = || Schema::choice(CHIPS);
    Schema::object()
        .prop(
            "type",
            Schema::choice_described(&[
                ("builtin", "Draws the segments natively"),
                ("command", "Runs command with session JSON on stdin"),
                ("claude", "The statusLine command of Claude Code"),
                ("cursor", "The statusLine command of the Cursor CLI"),
                ("codex", "The Codex [tui] status_line items"),
                ("off", "pi's default footer"),
            ])
            .title("Source")
            .describe("Where the status line comes from; an unknown type shows pi's footer.")
            .default("builtin"),
        )
        .prop(
            "preset",
            Schema::choice(&presets)
                .title("Preset")
                .describe("Default shape, palette, icons, and segments of a builtin line.")
                .default("minimal"),
        )
        .prop(
            "chip",
            chip().title("Pill shape").describe(
                "Rounded, slanted, and powerline need a Nerd Font; the preset's without it.",
            ),
        )
        .prop(
            "style",
            chip()
                .title("Pill shape")
                .describe("Old name of chip, read when chip is absent.")
                .deprecated(),
        )
        .prop(
            "theme",
            Schema::choice(&themes)
                .title("Palette")
                .describe("terminal follows the pi theme; the preset's without it."),
        )
        .prop(
            "icons",
            Schema::choice(ICONS)
                .title("Icons")
                .describe("nerd needs a Nerd Font; the preset's without it."),
        )
        .prop(
            "layout",
            Schema::choice_described(&[
                ("spread", "fill pushes the rest to the right"),
                ("compact", "No flexible gaps"),
                ("stacked", "fill starts a new line"),
            ])
            .title("Alignment")
            .default("spread"),
        )
        .prop(
            "fastModeDisplay",
            Schema::choice_described(&[
                ("active", "Only while Fast Mode is on"),
                ("available", "Whenever Fast Mode is available"),
                ("hidden", "Never"),
            ])
            .title("Fast Mode badge")
            .default("active"),
        )
        .prop(
            "segments",
            Schema::any_of([
                Schema::array(Schema::array(item())).title("Rows"),
                Schema::array(item()).title("One row"),
            ])
            .title("Modules")
            .describe("Rows of segments, or one row; the preset's without it.")
            .examples([json!([
                [
                    { "segment": "model", "foreground": "text", "background": "#245a81" },
                    "thinking",
                    "fill",
                    "contextBar"
                ],
                ["dir", "git-branch", { "text": "λ", "color": "accent" }]
            ])]),
        )
        .prop(
            "separator",
            Schema::string()
                .title("Separator")
                .describe("Text between segments; the preset's or the shape's without it.")
                .examples([json!(" · ")]),
        )
        .prop(
            "colors",
            Schema::map(color(false))
                .title("Segment colors")
                .describe("A segment name to its color; per-badge foreground and background win.")
                .examples([json!({ "model": "accent", "cost": "#e5c07b" })]),
        )
        .prop(
            "padding",
            Schema::number()
                .min(0)
                .max(40)
                .title("Left padding")
                .describe("Spaces before the status line.")
                .default(0),
        )
        .prop(
            "command",
            Schema::string()
                .title("Command")
                .describe(
                    "The shell command of the command type; a project sets it only when trusted.",
                )
                .examples([json!("~/.pi/agent/statusline.sh")]),
        )
        .prop(
            "refreshInterval",
            Schema::number()
                .min(1)
                .title("Refresh seconds")
                .describe("Also reruns a command on this interval.")
                .examples([json!(5)]),
        )
}

pub fn settings() -> [Settings; 2] {
    [
        Settings::file("settings", "ext/statusline.json", schema())
            .title("statusline.json")
            .describe("The project file wins per key and applies in a trusted project; /statusline writes here.")
            .project(),
        Settings::setting("legacy", "statusLine", schema())
            .title("Old statusLine setting")
            .describe("Read only when neither statusline.json exists; command comes from the global settings.json only.")
            .project(),
    ]
}

/// The words `panel::statusline_command` takes, as [`crate::command_choices`] lists them.
pub fn usage() -> Usage {
    let switch = || Usage::new().changes();
    let mut usage = Usage::new().panel().sub(
        "edit",
        "Edit the global or project status line",
        Usage::new().panel(),
    );
    for preset in preset_names() {
        usage = usage.sub(preset, &format!("The {preset} preset"), switch());
    }
    usage
        .sub("command", "Run the command in statusline.json", switch())
        .sub("from-claude", "Use Claude Code's status line", switch())
        .sub("from-cursor", "Use the Cursor CLI's status line", switch())
        .sub("from-codex", "Use the Codex status_line items", switch())
        .sub("off", "Show pi's default footer", switch())
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("statusline", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
