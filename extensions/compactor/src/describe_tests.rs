use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{Config, Method, merge_layers};

/// The compactor parser never fails: an invalid value falls back to its default.
fn parse(value: &Value) -> Config {
    merge_layers(value.as_object().cloned(), None)
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/compactor.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    // Source of truth: the `.command(...)` calls of `crate::extension`.
    let commands: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            assert!(c.get("usage").is_some(), "{} has no usage", c["name"]);
            c["name"].as_str().unwrap()
        })
        .collect();
    let described: Vec<&str> = usages().iter().map(|(name, _)| *name).collect();
    assert_eq!(commands, described);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value);
    // Every sampled key is its default, so the parse equals the defaults; `debug` also
    // follows the environment.
    assert_eq!(
        Config {
            debug: false,
            ..config.clone()
        },
        Config::default()
    );
    assert_eq!(config.method, Method::Vcc);
    assert!(!config.trigger_percent);
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "method": "auto" }),
        json!({ "piCompact": "none" }),
        json!({ "trigger": "always" }),
        json!({ "thresholdPercent": "80" }),
        json!({ "notify": "yes" }),
        json!({ "summarySections": "files" }),
        json!({ "llmInstructions": 1 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            parse(&bad),
            Config::default(),
            "parser reads {bad} as a change"
        );
    }
}

#[test]
fn aliases_and_edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (good, check_config) in [
        (
            json!({ "method": "jev" }),
            (|c: &Config| c.method == Method::Vcc) as fn(&Config) -> bool,
        ),
        (json!({ "method": "llm" }), |c| c.method == Method::Llm),
        (json!({ "piCompact": "jev" }), |c| {
            c.pi_compact == Some(Method::Vcc)
        }),
        (json!({ "piCompact": "follow" }), |c| c.pi_compact.is_none()),
        (
            json!({ "trigger": "percent", "thresholdPercent": 95.5 }),
            |c| c.trigger_percent && c.threshold_percent == 95.5,
        ),
        (json!({ "summarySections": [] }), |c| {
            c.summary_sections.is_empty()
        }),
        (json!({ "cooldownMs": 0 }), |c| c.cooldown_ms == 0),
        (json!({ "overrideDefaultCompaction": false }), |c| {
            c.method == Method::Llm
        }),
        (json!({ "autoCompaction": { "enabled": true } }), |c| {
            c.trigger_percent
        }),
        (json!({ "sections": { "files": false } }), |c| {
            !c.sections.files && c.sections.requests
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
