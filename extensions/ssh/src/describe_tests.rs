use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::{self, Profile};

/// `config::merge` with no project file, as `config::load` calls it.
fn parse(value: &Value) -> Result<config::Config> {
    config::merge(value.clone(), json!({}))
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/ssh.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
}

#[test]
fn subcommands_match_the_usage_line_of_manage() {
    // Source of truth: the `Usage: /ssh [...]` error of `ui::manage`, which lists its match arms.
    let source = include_str!("ui.rs");
    let start = source.find("Usage: /ssh [").unwrap() + "Usage: /ssh [".len();
    let end = start + source[start..].find(']').unwrap();
    let mut expected: Vec<&str> = source[start..end]
        .split('|')
        .map(|part| part.split(' ').next().unwrap())
        .collect();
    let usage = usage();
    let mut names: Vec<&str> = usage.subcommands.iter().map(|s| s.name.as_str()).collect();
    expected.sort_unstable();
    names.sort_unstable();
    assert_eq!(names, expected);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = parse(&value).unwrap();
    assert_eq!(parsed.control_persist, 600);
    assert!(parsed.profiles.is_empty());
}

#[test]
fn a_sample_profile_parses_with_the_profile_parser() {
    let schema = profile().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed: Profile = serde_json::from_value(value.clone()).unwrap();
    config::validate("dev", &parsed).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), value);
    let doc = json!({ "profiles": { "dev": value } });
    assert!(validate(&super::schema().into_value(), &doc).is_empty());
    assert_eq!(parse(&doc).unwrap().profiles["dev"].port, 22);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "controlPersist": 0 }),
        json!({ "controlPersist": -5 }),
        json!({ "unknown": true }),
        json!({ "profiles": { "dev": {} } }),
        json!({ "profiles": { "dev": { "host": "" } } }),
        json!({ "profiles": { "dev": { "host": "h", "port": 0 } } }),
        json!({ "profiles": { "dev": { "host": "h", "port": 70000 } } }),
        json!({ "profiles": { "dev": { "host": "h", "extra": 1 } } }),
        json!({ "profiles": { "dev": { "host": "h", "env": { "A": 1 } } } }),
        json!({ "profiles": { "dev": { "host": "h", "enabled": "yes" } } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse(&bad).is_err(), "parser accepts {bad}");
    }
}

#[test]
fn values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({}),
        json!({ "controlPersist": 1 }),
        json!({ "profiles": { "dev": { "host": "h", "user": null, "port": 65535, "cwd": null } } }),
        json!({ "profiles": { "dev": { "host": "h", "options": { "ServerAliveInterval": "30" } } } }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(parse(&good).is_ok(), "parser rejects {good}");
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
