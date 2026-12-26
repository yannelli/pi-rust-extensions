use std::time::Duration;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::{Config, DEFAULT_EXCLUDE_PATTERNS, RestoreOnTree};

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "setting", "key": "ayu" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "file", "path": "ext/rewind.json" })
    );
    for index in 0..2 {
        assert_eq!(
            doc["settings"][index]["scopes"],
            json!(["global", "project"])
        );
    }
    // rewind::run ignores its arguments and asks with selects.
    let usage = &doc["commands"][0]["usage"];
    assert_eq!(doc["commands"][0]["name"], "rewind");
    assert!(usage.get("subcommands").is_none() && usage.get("args").is_none());
    assert_eq!(
        (&usage["panel"], &usage["changes"]),
        (&json!(true), &json!(true))
    );
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = Config::from_value(&value);
    assert_eq!(config.restore_on_tree, RestoreOnTree::Ask);
    assert!(config.enabled && config.auto_checkpoint);
    assert!(!config.restore_on_resume && !config.restore_on_fork && !config.restore_on_clone);
    assert_eq!(
        &config.exclude[DEFAULT_EXCLUDE_PATTERNS.len()..],
        ["secrets/", "!dist/keep.js"]
    );
    assert_eq!(config.max_file_bytes, Some(5 * 1024 * 1024));
    assert_eq!(config.stage_budget, Duration::from_secs(10));
    assert_eq!(config.git_timeout, Duration::from_secs(120));
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    // Config::from_value never fails; it uses the default for a value it cannot read.
    for bad in [
        json!({ "rewind": { "restoreOnTree": "sometimes" } }),
        json!({ "checkpoint": { "enabled": "no" } }),
        json!({ "checkpoint": { "exclude": "secrets/" } }),
        json!({ "checkpoint": { "maxFileMB": -1 } }),
        json!({ "checkpoint": { "stageBudgetSeconds": "10" } }),
        json!({ "checkpoint": { "gitTimeoutSeconds": -5 } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            Config::from_value(&bad),
            Config::default(),
            "parser reads {bad}"
        );
    }
    for good in [
        json!({ "rewind": { "restoreOnTree": "never" } }),
        json!({ "checkpoint": { "restoreOnFork": true } }),
        json!({ "checkpoint": { "maxFileMB": 0.5 } }),
        json!({ "checkpoint": { "stageBudgetSeconds": 2.5 } }),
        json!({ "checkpoint": { "include": ["!a"] }, "other": 1 }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_ne!(
            Config::from_value(&good),
            Config::default(),
            "parser ignores {good}"
        );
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
