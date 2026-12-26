use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::{Config, Kind, Layers, Mode};

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "setting", "key": "deferred" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "file", "path": "ext/deferred.json" })
    );
    let subs: Vec<&str> = doc["commands"][0]["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["status", "reload", "reset", "set", "unset"]);
}

#[test]
fn every_property_of_the_sample_parses_without_warnings() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = Config::load(&Layers {
        global_file: Some(("deferred.json", &value)),
        repo: Some("yannelli/pi-rust"),
        ..Layers::default()
    });
    assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    assert_eq!(config.mode(Kind::Tool, "mcp__x"), Some(Mode::Names));
    assert_eq!(
        config.mode(Kind::Tool, "mcp__github__delete_repo"),
        Some(Mode::Off)
    );
    assert_eq!(config.mode(Kind::Skill, "commit"), Some(Mode::On));
    assert_eq!(
        config.mode(Kind::Context, "/w/docs/AGENTS.md"),
        Some(Mode::Deferred)
    );
    assert_eq!(config.mode(Kind::Section, "mcp_servers"), Some(Mode::Names));
    assert_eq!((config.auto_percent, config.max_results), (Some(10.0), 5));
}

#[test]
fn aliases_and_every_mode_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for mode in [
        "on",
        "load",
        "eager",
        "names",
        "name",
        "name-only",
        "deferred",
        "defer",
        "search",
        "off",
        "disable",
        "disabled",
    ] {
        let value = json!({ "tools": { "x": mode } });
        assert!(validate(&schema, &value).is_empty(), "{mode}");
        let config = Config::merge([("t", Some(&value))]);
        assert!(config.warnings.is_empty(), "{mode}");
    }
    for mode in ["user", "manual", "user-only"] {
        assert!(validate(&schema, &json!({ "skills": { "x": mode } })).is_empty());
        assert!(!validate(&schema, &json!({ "tools": { "x": mode } })).is_empty());
        let config = Config::merge([("t", Some(&json!({ "tools": { "x": mode } })))]);
        assert_eq!(
            config.warnings.len(),
            1,
            "the parser also rejects {mode} for tools"
        );
    }
}

#[test]
fn auto_and_max_results_match_the_parser_bounds() {
    let schema = schema().into_value();
    for (value, ok) in [
        (json!(0), true),
        (json!(25.5), true),
        (json!(true), true),
        (json!(false), true),
        (json!(-1), false),
        (json!("10"), false),
    ] {
        let doc = json!({ "auto": value });
        assert_eq!(validate(&schema, &doc).is_empty(), ok, "auto {value}");
        assert_eq!(
            Config::merge([("t", Some(&doc))]).warnings.is_empty(),
            ok,
            "auto {value}"
        );
    }
    for (value, ok) in [
        (json!(1), true),
        (json!(50), true),
        (json!(0), false),
        (json!(51), false),
        (json!(2.5), false),
    ] {
        let doc = json!({ "maxResults": value });
        assert_eq!(validate(&schema, &doc).is_empty(), ok, "maxResults {value}");
        assert_eq!(
            Config::merge([("t", Some(&doc))]).warnings.is_empty(),
            ok,
            "maxResults {value}"
        );
    }
}

#[test]
fn set_options_exclude_each_other() {
    let usage = usage();
    let set = usage
        .subcommands
        .iter()
        .find(|sub| sub.name == "set")
        .unwrap();
    let groups: Vec<Option<&str>> = set
        .usage
        .options
        .iter()
        .map(|o| o.group.as_deref())
        .collect();
    assert_eq!(groups, [Some("scope"), Some("scope")]);
    assert!(set.usage.changes);
    assert_eq!(set.usage.args[2].choices.len(), 5);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
