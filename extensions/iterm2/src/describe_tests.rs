use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::features::{Config, Features};
use crate::reporter::Terminal;
use crate::themes::{Choice, Palette};

fn parse(value: &Value) -> Config {
    Config::from_value(value)
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    for iterm2 in [false, true] {
        let ext = crate::extension(Terminal {
            iterm2,
            tmux: false,
        })
        .description(include_str!("../describe.json"));
        pi_ext_sdk::describe::check(&ext).unwrap();
        let doc = ext.describe();
        assert_eq!(
            doc["settings"][0]["location"],
            json!({ "kind": "file", "path": FILE })
        );
        assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
        let names: Vec<&str> = doc["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["terminal-setup", "iterm2"]);
        // Both handlers in `lib.rs` take `_args`: no subcommands or arguments to describe.
        for command in doc["commands"].as_array().unwrap() {
            let usage = &command["usage"];
            assert!(usage.get("subcommands").is_none() && usage.get("args").is_none());
        }
        assert_eq!(doc["commands"][1]["usage"], json!({ "panel": true }));
        assert_eq!(doc["commands"][0]["usage"], json!({ "changes": true }));
    }
}

#[test]
fn the_sample_parses_to_the_same_values() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(
        parse(&value),
        Config {
            features: Features::ALL,
            palette: Palette {
                theme: Theme::Dark,
                choices: [
                    Choice::Custom([0xd9, 0x77, 0x06]),
                    Choice::Custom([0x8a, 0x5a, 0x00]),
                    Choice::Profile,
                    Choice::Custom([0xcf, 0x22, 0x2e]),
                ],
            },
        }
    );
    let keys: Vec<&str> = FEATURES.iter().map(|(key, ..)| *key).collect();
    for key in keys {
        let off = parse(&json!({ key: false })).features;
        assert_ne!(
            off,
            Features::ALL,
            "{key} is not a feature the parser reads"
        );
    }
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    let defaults = parse(&json!({}));
    // `Config::from_value` has no errors: a value it cannot use leaves the default.
    for bad in [
        json!({ "theme": "neon" }),
        json!({ "theme": 1 }),
        json!({ "enabled": "no" }),
        json!({ "tabColor": 0 }),
        json!({ "colors": { "working": 5 } }),
        json!({ "colors": { "done": null } }),
        json!({ "colors": ["#ffffff"] }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), defaults, "parser uses {bad}");
    }
}

#[test]
fn every_theme_and_color_form_the_parser_accepts_is_valid() {
    let schema = schema().into_value();
    for theme in Theme::ALL {
        let doc = json!({ "theme": theme.name() });
        assert!(validate(&schema, &doc).is_empty());
        assert_eq!(parse(&doc).palette.theme, theme);
    }
    for (text, rgb) in [
        ("#AABBCC", [0xaa, 0xbb, 0xcc]),
        ("aabbcc", [0xaa, 0xbb, 0xcc]),
        (" #010203 ", [1, 2, 3]),
    ] {
        let doc = json!({ "colors": { "error": text } });
        assert!(validate(&schema, &doc).is_empty(), "{text}");
        assert_eq!(parse(&doc).palette.choices[3], Choice::Custom(rgb));
    }
    let off = json!({ "enabled": false });
    assert!(validate(&schema, &off).is_empty());
    assert!(!parse(&off).features.any());
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
