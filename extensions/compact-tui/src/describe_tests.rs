use std::sync::atomic::{AtomicU64, Ordering};

use pi_ext_sdk::PromptLayout;
use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::Config;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Writes `value` to a fresh agent dir and reads it with `Config::load`, as `main` does.
fn load(value: &Value) -> Config {
    let dir = std::env::temp_dir().join(format!(
        "compact-tui-describe-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("ext")).unwrap();
    std::fs::write(dir.join(FILE), value.to_string()).unwrap();
    let config = Config::load(&dir, false);
    std::fs::remove_dir_all(&dir).unwrap();
    config
}

#[test]
fn the_extension_describes_valid_settings() {
    let ext =
        crate::extension(Config::default(), None).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/compact-tui.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global"]));
    assert_eq!(doc["commands"], json!([]));
}

#[test]
fn the_sample_parses_with_the_config_loader() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(load(&value), Config::default());
    let off = json!({
        "tools": false, "working": false, "title": false, "summary": false, "motion": false,
        "markers": false, "thinking": false, "editor": false,
        "borderColor": "#12abef", "promptLayout": "harbor"
    });
    assert!(validate(&schema, &off).is_empty());
    assert_eq!(
        load(&off),
        Config {
            tools: false,
            working: false,
            title: false,
            summary: false,
            motion: false,
            markers: false,
            thinking: false,
            editor: false,
            border_color: "#12abef".into(),
            prompt_layout: PromptLayout::Harbor,
        }
    );
}

#[test]
fn values_the_loader_drops_are_invalid() {
    let schema = schema().into_value();
    let ignored_file = Config::default();
    for bad in [
        json!({ "summary": false, "tools": "no" }),
        json!({ "summary": false, "motion": 0 }),
        json!({ "summary": false, "editor": null }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(load(&bad), ignored_file, "loader uses {bad}");
    }
    for bad in [
        json!({ "promptLayout": "box" }),
        json!({ "promptLayout": 1 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(load(&bad).prompt_layout, PromptLayout::Frame);
    }
    let bad = json!({ "borderColor": 5 });
    assert!(!validate(&schema, &bad).is_empty());
    assert_eq!(load(&bad).border_color, "thinking");
}

#[test]
fn every_layout_the_loader_accepts_is_valid() {
    let schema = schema().into_value();
    for (name, layout) in [
        ("frame", PromptLayout::Frame),
        ("caret", PromptLayout::Caret),
        ("harbor", PromptLayout::Harbor),
    ] {
        let value = json!({ "promptLayout": name, "borderColor": "accent", "other": 1 });
        assert!(validate(&schema, &value).is_empty(), "{name}");
        let config = load(&value);
        assert_eq!(config.prompt_layout, layout);
        assert_eq!(config.border_color, "accent");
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
