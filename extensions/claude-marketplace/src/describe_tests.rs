use std::path::Path;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::Config;
use crate::env::{Dirs, Env, Paths, Scope};
use crate::settings::{ArgIndex, load};

fn paths(dir: &Path) -> Paths {
    Paths {
        agent_dir: Some(dir.to_path_buf()),
        home: Some(dir.to_path_buf()),
        claude_config_dir: Some(dir.join(".claude")),
    }
}

fn env_with(dir: &Path, file: &Value) -> Env {
    let path = Dirs::new(dir).config_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, file.to_string()).unwrap();
    Env::new(&paths(dir), dir.to_path_buf(), dir.join("work"), false)
}

/// Parses `file` the way an install of `fmt@acme` does.
fn parses(file: &Value) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let env = env_with(dir.path(), file);
    load(&env, Scope::User, "fmt@acme").is_ok()
}

fn names(usage: &Value) -> Vec<String> {
    usage["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let dir = tempfile::tempdir().unwrap();
    let ext = crate::extension(paths(dir.path())).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/claude-marketplace.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let commands = doc["commands"].as_array().unwrap();
    let named: Vec<&str> = commands
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(named, crate::COMMANDS);

    // The source of truth is complete::complete: its SUBCOMMANDS for an empty prefix and its
    // MARKETPLACE_SUBCOMMANDS after "marketplace ". cli::run matches the same words.
    let env = Env::new(
        &paths(dir.path()),
        dir.path().into(),
        dir.path().into(),
        false,
    );
    let completions = crate::complete::complete(&env, "");
    let marketplace: Vec<String> = crate::complete::complete(&env, "marketplace ")
        .into_iter()
        .map(|c| c.trim_start_matches("marketplace ").to_owned())
        .collect();
    for command in commands {
        let usage = &command["usage"];
        assert_eq!(names(usage), completions, "/{}", command["name"]);
        let sub = usage["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "marketplace")
            .unwrap();
        assert_eq!(names(sub), marketplace);
    }
}

#[test]
fn the_sample_parses_with_the_settings_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let dir = tempfile::tempdir().unwrap();
    let env = env_with(dir.path(), &value);

    let plugin = load(&env, Scope::User, "fmt@acme").unwrap();
    assert_eq!(plugin.strict, Some((true, "user plugin config".to_owned())));
    assert_eq!(plugin.arg_index.0, ArgIndex::Zero);
    assert_eq!(plugin.env, [("TEAM".to_owned(), "fmt".to_owned())]);
    let models: Vec<Option<&str>> = plugin.rules.iter().map(|r| r.to_model.as_deref()).collect();
    assert_eq!(
        models,
        [
            Some("ollama/qwen3"),
            Some("inherit"),
            Some("anthropic/claude-opus-5-5")
        ]
    );
    let top = &plugin.rules[2];
    assert_eq!(
        (
            top.plugin.as_deref(),
            top.agent.as_deref(),
            top.model.as_deref()
        ),
        (Some("fmt"), Some("fmt-review*"), Some("opus*"))
    );
    assert_eq!(
        (top.effort.as_deref(), top.thinking.as_deref()),
        (Some("high"), Some("high"))
    );
    assert_eq!(
        plugin.paths["commands"],
        json!(["./commands", "./more-commands"])
    );
    assert_eq!(plugin.extra_paths["skills"], json!("./extra-skills"));

    let marketplace = load(&env, Scope::User, "other@acme").unwrap();
    assert_eq!(
        marketplace.strict,
        Some((false, "user marketplace config".to_owned()))
    );
    assert_eq!(marketplace.arg_index.0, ArgIndex::One);
    assert_eq!(marketplace.env, [("TEAM".to_owned(), "acme".to_owned())]);

    let default = load(&env, Scope::User, "other@else").unwrap();
    assert_eq!(
        default.strict,
        Some((false, "user default config".to_owned()))
    );
    assert_eq!(default.arg_index.0, ArgIndex::Auto);
    assert_eq!(default.env, [("TEAM".to_owned(), "core".to_owned())]);

    let config = Config::load(&env.dirs(Scope::User)).unwrap();
    assert_eq!(
        config.marketplaces(),
        [("acme".to_owned(), "owner/repo".to_owned(), true)]
    );
    assert_eq!(config.plugins(), [("fmt@acme".to_owned(), true)]);
    // styles::selected reads outputStyle as a string the same way.
    assert_eq!(config.get("outputStyle"), Some(&json!("fmt:terse")));
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "strict": "yes" }),
        json!({ "argumentIndex": "two" }),
        json!({ "argumentIndex": 1 }),
        json!({ "agentModels": { "model": "inherit" } }),
        json!({ "agentModels": ["opus"] }),
        json!({ "env": { "TEAM": 1 } }),
        json!({ "env": ["TEAM=core"] }),
        json!({ "marketplaces": { "acme": { "source": "o/r", "strict": 1 } } }),
        json!({ "plugins": { "fmt@acme": { "paths": { "docs": "./docs" } } } }),
        json!({ "plugins": { "fmt@acme": { "extraPaths": "./skills" } } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(!parses(&bad), "parser accepts {bad}");
    }
}

#[test]
fn values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({}),
        json!({ "argumentIndex": "auto" }),
        json!({ "argumentIndex": "0" }),
        json!({ "argumentIndex": "1" }),
        json!({ "strict": true, "env": {}, "agentModels": [] }),
        json!({ "agentModels": [{ "provider": "anthropic", "model": "anthropic/claude-opus-5-5" }] }),
        json!({ "agentModels": [{ "thinking": "inherit" }] }),
        json!({ "plugins": { "fmt@acme": { "paths": { "bin": "./tools", "hooks": [] } } } }),
        json!({ "unknown": 1 }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(parses(&good), "parser rejects {good}");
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
