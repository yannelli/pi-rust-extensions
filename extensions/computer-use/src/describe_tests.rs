use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{self, Config, ManagedBrowser, Partial, SourceStatus};

/// `config::load` with `value` as the global file and no project file or environment.
fn load(value: &Value) -> (Config, Partial) {
    let dir = tempfile::tempdir().unwrap();
    let path = config::global_path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, value.to_string()).unwrap();
    let loaded = config::load(dir.path(), dir.path(), true, Partial::default());
    assert_eq!(loaded.sources[0].status, SourceStatus::Loaded);
    (loaded.config, config::normalize(value))
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/computer-use.json" })
    );
    // config::load reads config::project_path(cwd) when the project is trusted.
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    // Source of truth: the command handler in lib.rs matches only `setup`; any other text
    // reloads and shows the config.
    let subs: Vec<&str> = doc["commands"][0]["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["setup"]);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let (config, partial) = load(&value);
    assert_eq!(config, Config::default());
    assert_eq!(
        partial.keys(),
        [
            "browser_use",
            "headless",
            "cursor_overlay",
            "managed_browser"
        ],
        "every sampled key parses"
    );
}

#[test]
fn values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (raw, expected) in [
        (json!("yes"), true),
        (json!("off"), false),
        (json!("enabled"), true),
        (json!(1), true),
        (json!(0), false),
        (json!(false), false),
    ] {
        let doc = json!({ "browser_use": raw });
        assert!(validate(&schema, &doc).is_empty(), "schema rejects {doc}");
        assert_eq!(load(&doc).0.browser_use, expected, "{doc}");
    }
    let doc = json!({ "managed_browser": "helium" });
    assert!(validate(&schema, &doc).is_empty());
    assert_eq!(load(&doc).0.managed_browser, ManagedBrowser::Helium);
}

/// The parser has no errors: a value it rejects is ignored, so the default applies.
#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "browser_use": "maybe" }),
        json!({ "browser_use": 2 }),
        json!({ "headless": null }),
        json!({ "headless": [true] }),
        json!({ "cursor_overlay": 0.5 }),
        json!({ "managed_browser": "firefox" }),
        json!({ "managed_browser": true }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        let (config, partial) = load(&bad);
        assert!(partial.keys().is_empty(), "parser accepts {bad}");
        assert_eq!(config, Config::default());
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
