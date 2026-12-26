use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{Config, from_map};
use crate::ui::settings::parse as parse_setting;

fn parse(value: &Value) -> Config {
    from_map(value.as_object().unwrap())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/subagents.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let command = &doc["commands"][0];
    assert_eq!(command["name"], "agents");
    assert_eq!(command["usage"]["args"][0]["suggest"], "subagent");
}

/// Source of truth: the words `agents` in `commands.rs` matches, and the completions.
#[test]
fn subcommands_are_the_handler_words() {
    let subs: Vec<String> = usage().subcommands.into_iter().map(|s| s.name).collect();
    let source = include_str!("commands.rs");
    let handler = &source[source.find("pub async fn agents(").expect("the handler")..];
    for name in &subs {
        assert!(
            handler.contains(&format!("\"{name}\"")),
            "/agents does not match {name}"
        );
    }
    for word in [
        "runs",
        "list",
        "fleet",
        "observe",
        "bg",
        "settings",
        "schedules",
        "workflows",
        "enable",
        "disable",
        "eject",
    ] {
        assert!(
            subs.iter().any(|s| s == word),
            "{word} is completed but not described"
        );
    }
}

#[test]
fn every_settings_key_is_described_with_its_default() {
    let schema = schema().into_value();
    let properties = schema["properties"].as_object().unwrap();
    for setting in SETTINGS {
        let property = &properties[setting.key];
        assert_eq!(property["title"], setting.label, "{}", setting.key);
        if setting.key != "workflows" {
            assert_eq!(property["description"], setting.help, "{}", setting.key);
        }
    }
    for key in TRUSTED_KEYS {
        assert!(properties.contains_key(key), "{key}");
    }
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = parse(&value);
    assert_eq!(
        parsed,
        Config {
            workflows: Some(false),
            pi_bin: Some("pi".into()),
            extra_args: vec!["--no-skills".into()],
            model_scope: vec!["anthropic/*".into()],
            disabled_agents: vec!["build".into()],
            package_allow: vec!["my-package".into()],
            max_foreground: parsed.max_foreground,
            ..Config::default()
        }
    );
    assert_eq!(parse(&json!({})), Config::default());
}

/// Each value `/agents set` writes is valid, and the parser reads it back.
#[test]
fn values_the_settings_command_writes_are_valid() {
    let schema = schema().into_value();
    for setting in SETTINGS {
        // A value other than the default, so the parsed config must change.
        let raw = match setting.kind {
            Kind::Bool if setting.default == "true" => "off".to_owned(),
            Kind::Bool => "on".to_owned(),
            Kind::Choice(options) => options
                .iter()
                .find(|option| **option != setting.default)
                .unwrap()
                .to_string(),
            Kind::Number { min, max } if setting.default == max.to_string() => min.to_string(),
            Kind::Number { max, .. } => max.to_string(),
            Kind::List => "a, b".to_owned(),
        };
        let raw = raw.as_str();
        let value = parse_setting(setting, raw).unwrap();
        let Some(value) = value else { continue };
        let doc = json!({ setting.key: value });
        assert!(
            validate(&schema, &doc).is_empty(),
            "/agents set {} {raw} writes {doc}",
            setting.key
        );
        assert_ne!(parse(&doc), Config::default(), "{doc} has no effect");
    }
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    // from_map never fails; it uses the default for a value it cannot read.
    for bad in [
        json!({ "asyncByDefault": "yes" }),
        json!({ "maxBackground": -2 }),
        json!({ "maxTasks": "8" }),
        json!({ "maxRecentRuns": 2.5 }),
        json!({ "piBin": 1 }),
        json!({ "messaging": null }),
        json!({ "workflows": "auto" }),
        json!({ "mentions": 3 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), Config::default(), "parser reads {bad}");
    }
    for (good, check) in [
        (
            json!({ "maxParallel": 2 }),
            parse(&json!({ "maxForeground": 2 })),
        ),
        (
            json!({ "widget": false }),
            parse(&json!({ "widget": "off" })),
        ),
        (
            json!({ "extraArgs": "--no-skills, -v" }),
            parse(&json!({ "extraArgs": ["--no-skills", "-v"] })),
        ),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_eq!(parse(&good), check, "{good}");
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
