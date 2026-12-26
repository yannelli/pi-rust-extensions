use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::{self, Config, ModelRef};
use crate::route::{self, Router};

fn extension() -> Extension {
    crate::extension(std::sync::Arc::new(Router::new(None, route::load_per_core)))
        .description(include_str!("../describe.json"))
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Writes `value` to a fresh agent dir and reads it with `config::load`.
fn load(value: &Value) -> Result<Option<Config>, String> {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hybrid-router-describe-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("ext")).unwrap();
    std::fs::write(config::path(&dir), value.to_string()).unwrap();
    let loaded = config::load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    loaded
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = extension();
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/hybrid-router.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global"]));
    assert_eq!(FILE, "ext/hybrid-router.json");
}

#[test]
fn subcommands_match_the_completion_list() {
    // Source of truth: `crate::SUBCOMMANDS`, which completes /hybrid and matches `setup::run`.
    let usage = usage();
    let names: Vec<&str> = usage
        .subcommands
        .iter()
        .map(|sub| sub.name.as_str())
        .collect();
    assert_eq!(names, crate::SUBCOMMANDS);
}

#[test]
fn the_sample_parses_with_the_config_loader() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = load(&value).unwrap().unwrap();
    assert_eq!(
        parsed,
        Config {
            local: ModelRef::parse("llama.cpp/unsloth/Qwen3.8-27B-GGUF:Q4_K_M").unwrap(),
            remote: ModelRef::parse("zai/glm-5.3").unwrap(),
            busy_load_per_core: Some(DEFAULT_BUSY_LOAD_PER_CORE),
        }
    );
}

#[test]
fn values_the_loader_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "local": "a/b" }),
        json!({ "local": "a/b", "remote": 3 }),
        json!({ "local": "", "remote": "c/d" }),
        json!({ "local": "a/b", "remote": "c/d", "busyLoadPerCore": "0.8" }),
        json!({ "local": ["a/b"], "remote": "c/d" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(load(&bad).is_err(), "loader accepts {bad}");
    }
}

#[test]
fn values_the_loader_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({ "local": "a/b", "remote": "c/d/e" }),
        json!({ "local": "a/b", "remote": "c/d", "busyLoadPerCore": 0 }),
        json!({ "local": "a/b", "remote": "c/d", "busyLoadPerCore": 2.5, "other": true }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(load(&good).unwrap().is_some(), "loader rejects {good}");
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
