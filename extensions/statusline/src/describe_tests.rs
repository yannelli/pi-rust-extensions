use std::path::Path;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::builtin::BuiltinStatusLine;
use crate::chips::Chip;
use crate::colors::ThemeColor;
use crate::config::{StatusLineConfig, StatusLineSettings};
use crate::icons::Icons;
use crate::segments::{ItemKind, Segment};
use crate::themes::Palette;

fn settings(value: &Value) -> Result<StatusLineSettings, serde_json::Error> {
    serde_json::from_value(value.clone())
}

/// The builtin line `footer::reload` would draw for `value`.
fn builtin(value: &Value) -> BuiltinStatusLine {
    let parsed = settings(value).unwrap();
    match StatusLineConfig::from_settings(&parsed, Path::new("/nonexistent")) {
        Some(StatusLineConfig::Builtin(line)) => line,
        other => panic!("{value} is not a builtin line: {other:?}"),
    }
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension(std::env::temp_dir()).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/statusline.json" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "setting", "key": "statusLine" })
    );
}

/// The `/statusline` completions: the presets, then the words in the completion handler in
/// `lib.rs`.
fn command_choices() -> Vec<String> {
    let mut choices: Vec<String> = crate::presets::preset_names().map(str::to_string).collect();
    let source = include_str!("lib.rs");
    let handler = &source[source
        .find(".completions(\"statusline\"")
        .expect("the completion handler")..];
    for word in [
        "edit",
        "command",
        "from-claude",
        "from-cursor",
        "from-codex",
        "off",
    ] {
        assert!(
            handler.contains(&format!("\"{word}\"")),
            "{word} is not completed"
        );
        choices.push(word.to_owned());
    }
    choices
}

/// Source of truth: the `/statusline` completions.
#[test]
fn subcommands_are_the_command_completions() {
    let mut subs: Vec<String> = usage().subcommands.into_iter().map(|s| s.name).collect();
    let mut choices = command_choices();
    subs.sort();
    choices.sort();
    assert_eq!(subs, choices);
    for choice in command_choices() {
        if choice == "edit" {
            continue;
        }
        let current = Some(json!({ "command": "status.sh" }));
        assert!(
            crate::config::status_line_choice(current, &choice).is_ok(),
            "{choice}"
        );
    }
}

#[test]
fn the_name_lists_match_the_parsers() {
    let canonical: Vec<&str> = Segment::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(SEGMENT_NAMES, canonical.as_slice());
    for alias in SEGMENT_ALIASES {
        let segment = Segment::from_name(alias).unwrap_or_else(|| panic!("{alias}"));
        assert_ne!(segment.name(), *alias);
    }
    for token in COLOR_TOKENS {
        assert!(ThemeColor::from_name(token).is_some(), "{token}");
    }
    for chip in CHIPS {
        assert!(Chip::from_name(chip).is_some(), "{chip}");
    }
    for icons in ICONS {
        assert!(Icons::from_name(icons).is_some(), "{icons}");
    }
    for theme in crate::themes::theme_names() {
        assert!(Palette::named(theme).is_some(), "{theme}");
    }
    assert!(
        Palette::named("terminal").is_none(),
        "terminal uses pi's tokens"
    );
}

#[test]
fn the_sample_parses_into_every_described_item() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let line = builtin(&value);
    assert_eq!(line.chip, Chip::Plain);
    assert_eq!(line.icons, Icons::Unicode);
    assert_eq!(line.palette, None);
    assert_eq!(line.layout, "spread");
    assert_eq!(line.fast_mode_display, "active");
    assert_eq!(line.separator, " · ");
    assert_eq!(line.padding, 0);
    assert_eq!(line.colors.len(), 2);
    let sizes: Vec<usize> = line.lines.iter().map(Vec::len).collect();
    assert_eq!(sizes, [4, 3], "no sampled entry is skipped");
    let model = &line.lines[0][0];
    assert_eq!(model.kind, ItemKind::Segment(Segment::Model));
    assert_eq!(model.foreground.as_deref(), Some("text"));
    assert_eq!(model.background.as_deref(), Some("#245a81"));
    assert_eq!(line.lines[1][1].kind, ItemKind::Segment(Segment::Branch));
    assert_eq!(line.lines[1][2].kind, ItemKind::Text("λ".into()));

    let mut command = value.clone();
    command["type"] = json!("command");
    let parsed = settings(&command).unwrap();
    match StatusLineConfig::from_settings(&parsed, Path::new("/nonexistent")) {
        Some(StatusLineConfig::Command(config)) => {
            assert_eq!(config.command, "~/.pi/agent/statusline.sh");
            assert_eq!(config.refresh, Some(std::time::Duration::from_secs(5)));
        }
        other => panic!("not a command line: {other:?}"),
    }
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "padding": "2" }),
        json!({ "preset": 3 }),
        json!({ "chip": true }),
        json!({ "colors": { "model": 1 } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(settings(&bad).is_err(), "parser accepts {bad}");
    }
    let default = builtin(&json!({}));
    for ignored in [
        json!({ "chip": "square" }),
        json!({ "icons": "ascii" }),
        json!({ "preset": "fancy" }),
        json!({ "theme": "solarised" }),
        json!({ "layout": "center" }),
    ] {
        assert!(
            !validate(&schema, &ignored).is_empty(),
            "schema accepts {ignored}"
        );
        let line = builtin(&ignored);
        assert_eq!(
            (line.chip, line.icons, &line.palette, &line.lines),
            (
                default.chip,
                default.icons,
                &default.palette,
                &default.lines
            ),
            "parser reads {ignored}"
        );
    }
    let unknown = json!({ "segments": ["nope", { "segment": "nope" }, { "icon": "x" }] });
    assert!(!validate(&schema, &unknown).is_empty());
    assert!(
        builtin(&unknown).lines.is_empty(),
        "the parser skips each entry"
    );
    let off = json!({ "type": "bogus" });
    assert!(!validate(&schema, &off).is_empty());
    let parsed = settings(&off).unwrap();
    assert_eq!(
        StatusLineConfig::from_settings(&parsed, Path::new("/nonexistent")),
        None
    );
}

#[test]
fn aliases_and_edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({ "chip": "pills" }),
        json!({ "style": "dot" }),
        json!({ "segments": ["git-branch", "tokensRemaining"] }),
        json!({ "segments": [{ "segment": "model", "background": "#fff", "foreground": "borderMuted" }] }),
        json!({ "colors": { "model": "borderAccent", "cost": "#e5c07b" } }),
        json!({ "padding": 40, "theme": "terminal" }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        settings(&good).unwrap();
    }
    assert_eq!(builtin(&json!({ "chip": "pills" })).chip, Chip::Block);
    assert_eq!(builtin(&json!({ "style": "dot" })).chip, Chip::Dot);
    let aliases = builtin(&json!({ "segments": ["git-branch", "tokensRemaining"] }));
    let kinds: Vec<&ItemKind> = aliases.lines[0].iter().map(|i| &i.kind).collect();
    assert_eq!(
        kinds,
        [
            &ItemKind::Segment(Segment::Branch),
            &ItemKind::Segment(Segment::ContextHeadroom)
        ]
    );
    assert_eq!(builtin(&json!({ "padding": 40 })).padding, 40);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
