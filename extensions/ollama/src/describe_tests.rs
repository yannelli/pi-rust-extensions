use std::path::PathBuf;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::state::{global_config_path, global_host};

/// The host `state::global_host` reads from `doc`, through a real `ext/ollama.json`.
fn parse(name: &str, doc: &Value) -> Option<String> {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("ollama-describe-{name}-{}", std::process::id()));
    let path = global_config_path(&dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, doc.to_string()).unwrap();
    let host = global_host(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    host
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension(None, None).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    let settings = &doc["settings"][0];
    assert_eq!(
        settings["location"],
        json!({ "kind": "file", "path": FILE })
    );
    assert_eq!(settings["scopes"], json!(["global", "project"]));
    assert_eq!(settings["reload"], "/ollama refresh");
    let subs: Vec<&str> = doc["commands"][0]["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    // The `/ollama` completion list, which `panel::run` matches arm for arm.
    assert_eq!(subs, crate::SUBCOMMANDS);
}

#[test]
fn the_sample_parses_to_the_same_host() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(parse("sample", &value).as_deref(), value["host"].as_str());
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for (name, bad) in [
        ("number", json!({ "host": 11434 })),
        ("empty", json!({ "host": "" })),
        ("null", json!({ "host": null })),
        ("list", json!({ "host": ["box"] })),
        ("array", json!(["box"])),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(name, &bad), None, "parser uses {bad}");
    }
}

#[test]
fn every_host_form_the_parser_accepts_is_valid() {
    let schema = schema().into_value();
    for (name, host) in [
        ("bare", "box"),
        ("port", "box:1234"),
        ("only-port", ":1234"),
        ("url", "https://ollama.example.com/base"),
        ("bind-all", "0.0.0.0"),
    ] {
        let doc = json!({ "host": host });
        assert!(validate(&schema, &doc).is_empty(), "schema rejects {host}");
        assert_eq!(parse(name, &doc).as_deref(), Some(host));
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
