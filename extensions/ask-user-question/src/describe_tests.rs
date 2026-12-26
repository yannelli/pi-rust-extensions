use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::Config;

fn parse(value: &Value) -> Config {
    Config::from_value(value)
}

#[test]
fn the_extension_describes_valid_settings() {
    let ext = crate::extension(&Config::default()).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/ask-user-question.json" })
    );
    // Config::load reads pi_ext_sdk::paths::project_ext_config(cwd, "ask-user-question").
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    assert_eq!(doc["commands"], json!([]));
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = parse(&value);
    assert_eq!(parsed.collapse_key, value["collapseKey"]);
    assert_eq!(parsed.notes_key, value["notesKey"]);
    let guidance = &value["guidance"];
    assert_eq!(
        parsed.guidance.description.as_deref(),
        guidance["description"].as_str()
    );
    assert_eq!(
        parsed.guidance.prompt_snippet.as_deref(),
        guidance["promptSnippet"].as_str()
    );
    let guidelines: Vec<String> =
        serde_json::from_value(guidance["promptGuidelines"].clone()).unwrap();
    assert_eq!(parsed.guidance.prompt_guidelines, Some(guidelines));
}

#[test]
fn examples_and_aliases_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (key, raw, parsed) in [
        ("collapseKey", "alt+o", "alt+o"),
        ("collapseKey", "f9", "f9"),
        ("collapseKey", "OFF", "off"),
        ("collapseKey", " Ctrl+Shift+H ", "ctrl+shift+h"),
        ("notesKey", "m", "m"),
        ("notesKey", "N", "N"),
        ("notesKey", "Ctrl+N", "ctrl+n"),
    ] {
        let doc = json!({ key: raw });
        assert!(validate(&schema, &doc).is_empty(), "{doc}");
        let config = parse(&doc);
        let got = if key == "collapseKey" {
            config.collapse_key
        } else {
            config.notes_key
        };
        assert_eq!(got, parsed, "{doc}");
    }
}

/// The parser has no errors: a value it rejects falls back to the default.
#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    let defaults = Config::default();
    for bad in [
        json!({ "collapseKey": 5 }),
        json!({ "collapseKey": "" }),
        json!({ "notesKey": true }),
        json!({ "notesKey": "" }),
        json!({ "guidance": { "description": "" } }),
        json!({ "guidance": { "promptSnippet": 3 } }),
        json!({ "guidance": { "promptGuidelines": [] } }),
        json!({ "guidance": { "promptGuidelines": ["a", 1] } }),
        json!({ "guidance": { "promptGuidelines": [""] } }),
        json!({ "guidance": { "promptGuidelines": "one" } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), defaults, "parser accepts {bad}");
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
