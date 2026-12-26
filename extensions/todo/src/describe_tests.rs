use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Map, Value, json};

use super::*;
use crate::config::{Config, from_map};
use crate::scopes::Visibility;

fn parse(value: &Value) -> Config {
    from_map(value.as_object().unwrap())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext =
        crate::extension(Config::default(), None).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/todo.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    assert_eq!(doc["commands"][0]["name"], "todos");
    // crate::command matches only `list`; anything else opens the panel.
    let subs: Vec<&str> = doc["commands"][0]["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["list"]);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value);
    assert_eq!(config.max_widget_lines, 12);
    assert_eq!(config.collapse_key, "ctrl+shift+t");
    assert_eq!(config.default_visibility, Visibility::Collapsed);
    assert_eq!(config.prompt_snippet.as_deref(), Some(crate::SNIPPET));
    let guidelines: Vec<String> = crate::GUIDELINES.iter().map(|g| g.to_string()).collect();
    assert_eq!(config.prompt_guidelines, Some(guidelines));
    assert_eq!(parse(&Value::Object(Map::new())), Config::default());
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for (bad, ignored) in [
        (json!({ "maxWidgetLines": 2 }), true),
        (json!({ "maxWidgetLines": "12" }), true),
        (json!({ "defaultVisibility": "loud" }), true),
        (json!({ "collapseKey": 5 }), true),
        (json!({ "guidance": { "promptSnippet": 1 } }), true),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            parse(&bad) == Config::default(),
            ignored,
            "parser reads {bad}"
        );
    }
    for good in [
        json!({ "maxWidgetLines": 3 }),
        json!({ "collapseKey": "off" }),
        json!({ "collapseKey": "alt+o" }),
        json!({ "defaultVisibility": "main-only" }),
        json!({ "guidance": { "promptGuidelines": ["one"] } }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_ne!(parse(&good), Config::default(), "parser ignores {good}");
    }
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
