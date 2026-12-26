use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{Writer, from_map};

fn parse(value: &Value) -> Config {
    from_map(value.as_object().unwrap())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/recap.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let command = &doc["commands"][0];
    assert_eq!(command["name"], "recap");
    let subs: Vec<&str> = command["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    // app::completions offers what App::run_command matches.
    let completions: Vec<String> = crate::app::completions("")
        .unwrap()
        .into_iter()
        .map(|c| c.value)
        .collect();
    assert_eq!(subs, completions);
    assert_eq!(subs, ["full", "digest", "clear", "settings"]);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value);
    assert_eq!(
        config,
        Config {
            model: Some("openai/gpt-5-mini".into()),
            thinking: Some("low".into()),
            instructions: Some("Write the recap in German.".into()),
            ..Config::default()
        }
    );
    assert_eq!(parse(&json!({})), Config::default());
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    // from_map never fails; it uses the default for a value it cannot read.
    for bad in [
        json!({ "auto": "yes" }),
        json!({ "writer": "human" }),
        json!({ "afterMinutes": -1 }),
        json!({ "idleMinutes": "5" }),
        json!({ "model": 3 }),
        json!({ "widgetLines": "3" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), Config::default(), "parser reads {bad}");
    }
    for (good, expected) in [
        (
            json!({ "writer": "digest" }),
            Config {
                writer: Writer::Digest,
                ..Config::default()
            },
        ),
        (
            json!({ "afterMinutes": 0, "idleMinutes": 0 }),
            Config {
                after_minutes: 0,
                idle_minutes: 0,
                ..Config::default()
            },
        ),
        (
            json!({ "widgetLines": 10, "unknown": true }),
            Config {
                widget_lines: 10,
                ..Config::default()
            },
        ),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_eq!(parse(&good), expected, "{good}");
    }
    // The parser clamps widgetLines instead of rejecting it.
    assert!(!validate(&schema, &json!({ "widgetLines": 11 })).is_empty());
    assert_eq!(parse(&json!({ "widgetLines": 11 })).widget_lines, 10);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
