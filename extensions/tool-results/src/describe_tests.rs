use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::JsonFormat;

/// The parser ignores a value of the wrong type or an unknown choice.
fn parse(value: &Value) -> Config {
    crate::files::load(Some(value.clone()), None)
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/tool-results.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    assert!(doc["commands"][0]["usage"]["panel"].as_bool().unwrap());
}

/// Source of truth: the `/tool-results` completions (`commands::complete`), whose words the
/// `match` of `commands::run` handles.
#[test]
fn subcommands_match_the_completions() {
    let completions: Vec<String> = crate::commands::complete("")
        .unwrap()
        .into_iter()
        .map(|c| c.value)
        .collect();
    let mut first: Vec<&str> = Vec::new();
    let mut purge: Vec<&str> = Vec::new();
    for value in &completions {
        let mut words = value.split(' ');
        let word = words.next().unwrap();
        if !first.contains(&word) {
            first.push(word);
        }
        if let Some(rest) = words.next().filter(|w| !w.is_empty()) {
            purge.push(rest);
        }
    }
    let usage = usage();
    let subs: Vec<&str> = usage.subcommands.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(subs, first);
    let purge_usage = &usage
        .subcommands
        .iter()
        .find(|s| s.name == "purge")
        .unwrap()
        .usage;
    let purge_subs: Vec<&str> = purge_usage
        .subcommands
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(purge_subs, purge);
    assert_eq!(purge_usage.args[0].name, "result_id");
}

#[test]
fn every_field_has_a_schema_with_its_parser_default() {
    let schema = schema().into_value();
    let defaults = Config::default();
    for field in FIELDS {
        let property = &schema["properties"][field.key];
        assert_eq!(
            property["default"],
            defaults.get(field.key),
            "{}",
            field.key
        );
        let in_rule = schema["properties"]["tools"]["additionalProperties"]["properties"]
            .get(field.key)
            .is_some();
        assert_eq!(in_rule, !field.global, "{}", field.key);
    }
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value);
    let without_rules = |config: &Config| Config {
        rules: Vec::new(),
        ..config.clone()
    };
    assert_eq!(without_rules(&config), without_rules(&Config::default()));
    let patterns: Vec<&str> = config.rules.iter().map(|r| r.pattern.as_str()).collect();
    assert_eq!(patterns, ["read", "bash", "mcp__*"]);
    assert_eq!(config.for_tool("bash").threshold, 40_000);
    assert_eq!(config.for_tool("mcp__github__x").json, JsonFormat::Table);
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "enabled": "yes" }),
        json!({ "json": "yaml" }),
        json!({ "errors": "some" }),
        json!({ "threshold": -1 }),
        json!({ "threshold": "big" }),
        json!({ "retentionDays": 1.5 }),
        json!({ "tools": { "bash": true } }),
        json!({ "tools": { "bash": { "json": "yaml" } } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        let config = parse(&bad);
        assert_eq!(
            config.for_tool("bash"),
            Config::default().for_tool("bash"),
            "parser reads {bad}"
        );
        assert_eq!(
            Config {
                rules: Vec::new(),
                ..config
            },
            Config {
                rules: Vec::new(),
                ..Config::default()
            },
            "parser reads {bad}"
        );
    }
}

#[test]
fn aliases_and_edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (good, check_config) in [
        (
            json!({ "json": "csv" }),
            (|c: &Config| c.base.json == JsonFormat::Table) as fn(&Config) -> bool,
        ),
        (json!({ "threshold": 500 }), |c| c.base.threshold == 500),
        (json!({ "headChars": 0, "tailChars": 0 }), |c| {
            c.base.head_chars == 0 && c.base.tail_chars == 0
        }),
        (json!({ "retentionDays": 0 }), |c| c.retention_days == 0),
        (json!({ "defaultRules": false }), |c| c.rules.is_empty()),
        (json!({ "tools": { "read": { "json": "toon" } } }), |c| {
            c.for_tool("read").json == JsonFormat::Toon
        }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(check_config(&parse(&good)), "parser misreads {good}");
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
