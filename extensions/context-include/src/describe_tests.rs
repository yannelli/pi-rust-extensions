use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::Config;

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/context-include.json" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "setting", "key": "contextInclude" })
    );
    for settings in doc["settings"].as_array().unwrap() {
        assert_eq!(settings["scopes"], json!(["global", "project"]));
    }
    let command = &doc["commands"][0];
    assert_eq!(command["name"], COMMAND);
    // Source of truth: the `context-include:status` handler in lib.rs ignores `_args`.
    assert_eq!(command["usage"], json!({}));
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = Config::from_value(Some(&value));
    assert_eq!(
        parsed,
        Config {
            max_depth: 10.0,
            max_bytes: 500_000.0,
            allowed_roots: Some(vec!["~/docs".to_owned()]),
            denied_roots: Vec::new(),
        }
    );
}

#[test]
fn values_the_parser_drops_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "maxDepth": -1 }),
        json!({ "maxBytes": "10" }),
        json!({ "allowedRoots": ["/a", 1] }),
        json!({ "allowedRoots": "/a" }),
        json!({ "deniedRoots": "x" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            Config::from_value(Some(&bad)),
            Config::default(),
            "parser uses {bad}"
        );
    }
}

#[test]
fn edge_values_the_parser_uses_are_valid() {
    let schema = schema().into_value();
    let value =
        json!({ "maxDepth": 0, "maxBytes": 1024.5, "allowedRoots": [], "deniedRoots": ["/d"] });
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(
        Config::from_value(Some(&value)),
        Config {
            max_depth: 0.0,
            max_bytes: 1024.5,
            allowed_roots: Some(Vec::new()),
            denied_roots: vec!["/d".to_owned()],
        }
    );
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
