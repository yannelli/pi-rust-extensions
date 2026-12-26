use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::command::{USAGE, run};
use crate::runtime::Runtime;

/// What `config::load` makes of `doc` as the global `ext/timers.json`.
fn load(name: &str, doc: &Value) -> Config {
    let dir = std::env::temp_dir().join(format!("timers-describe-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("ext")).unwrap();
    std::fs::write(dir.join(FILE), doc.to_string()).unwrap();
    let config = crate::config::load(&dir, &dir.join("cwd"));
    std::fs::remove_dir_all(&dir).unwrap();
    config
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": FILE })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let command = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "timers")
        .unwrap();
    let subs: Vec<&str> = command["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["cancel", "clear"]);
    // The match arms of `command::run`: each subcommand with its arguments is not a usage error.
    let runtime = Runtime::default();
    for line in ["cancel s1", "clear"] {
        assert_ne!(run(line, &runtime).0, USAGE, "{line}");
    }
    assert_eq!(run("cancel", &runtime).0, USAGE);
}

#[test]
fn the_sample_parses_to_the_same_values() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed: Config = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(parsed, Config::default());
    assert_eq!(load("sample", &value), parsed);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "maxSleepSeconds": -1 }),
        json!({ "maxSleepSeconds": 1.5 }),
        json!({ "minHeartbeatSeconds": "60" }),
        json!({ "minHeartbeatSeconds": true }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(
            serde_json::from_value::<Config>(bad.clone()).is_err(),
            "parser accepts {bad}"
        );
    }
}

#[test]
fn edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (name, doc, expected) in [
        (
            "zero",
            json!({ "maxSleepSeconds": 0, "minHeartbeatSeconds": 0 }),
            Config {
                max_sleep_seconds: 0,
                min_heartbeat_seconds: 0,
            },
        ),
        (
            "max",
            json!({ "maxSleepSeconds": u64::MAX }),
            Config {
                max_sleep_seconds: u64::MAX,
                ..Config::default()
            },
        ),
        (
            "unknown",
            json!({ "other": 1, "minHeartbeatSeconds": 60 }),
            Config {
                min_heartbeat_seconds: 60,
                ..Config::default()
            },
        ),
    ] {
        assert!(validate(&schema, &doc).is_empty(), "schema rejects {doc}");
        assert_eq!(load(name, &doc), expected, "{doc}");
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
