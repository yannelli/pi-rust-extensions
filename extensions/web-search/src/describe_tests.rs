use std::path::{Path, PathBuf};

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{self, Choice, Config, ProviderSettings};
use crate::keys;

/// A fresh agent dir and cwd under the temp dir.
fn dirs(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root =
        std::env::temp_dir().join(format!("web-search-describe-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (agent, cwd) = (root.join("agent"), root.join("work"));
    std::fs::create_dir_all(agent.join("ext/web-search")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    (root, agent, cwd)
}

fn write(path: &Path, value: &Value) {
    std::fs::write(path, value.to_string()).unwrap();
}

fn parse(value: &Value) -> Result<Config, serde_json::Error> {
    serde_json::from_value(value.clone())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    let settings = doc["settings"].as_array().unwrap();
    let locations: Vec<&Value> = settings.iter().map(|s| &s["location"]).collect();
    assert_eq!(
        locations,
        [
            &json!({ "kind": "file", "path": "ext/web-search.json" }),
            &json!({ "kind": "file", "path": "ext/web-search/keys.json" }),
        ]
    );
    assert_eq!(settings[0]["scopes"], json!(["global", "project"]));
    assert_eq!(settings[1]["scopes"], json!(["global"]));
    for api in Api::ALL {
        assert_eq!(
            settings[1]["schema"]["properties"][api.id()]["x-secret"],
            json!(true)
        );
    }
    let usage = &doc["commands"][0]["usage"];
    assert_eq!(usage["panel"], json!(true));
    assert!(
        usage.get("subcommands").is_none(),
        "/web-search ignores its arguments"
    );
}

#[test]
fn the_sample_config_loads_without_errors() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let (root, agent, cwd) = dirs("config");
    write(&config::global_path(&agent), &value);
    let loaded = config::load(&agent, &cwd, true);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(loaded.invalid, None);
    let config = loaded.config;
    assert_eq!(config.choice("web_search"), Ok(Choice::Auto));
    assert_eq!(config.choice("url_context"), Ok(Choice::Auto));
    assert_eq!(config.search_model.as_deref(), Some("openai/gpt-5.1"));
    for api in Api::ALL {
        assert_eq!(
            config.providers[api.id()],
            ProviderSettings {
                base_url: Some(api.default_base_url().to_owned()),
                max_results: Some(10),
            }
        );
        assert_eq!(config.base_url(api), api.default_base_url());
    }
}

#[test]
fn the_sample_keys_file_parses() {
    let keys = sample(&keys_schema().into_value()).unwrap();
    let (root, agent, _) = dirs("keys");
    write(&keys::keys_path(&agent), &keys);
    let stored = keys::stored(&agent);
    write(&keys::keys_path(&agent), &json!({ "exa": 5 }));
    let bad_keys = keys::stored(&agent);
    std::fs::remove_dir_all(root).unwrap();

    let ids: Vec<&str> = stored.keys().map(String::as_str).collect();
    assert_eq!(ids, ["brave", "exa", "firecrawl", "tavily"]);
    assert_eq!(stored["exa"], "your-exa-key");
    assert!(
        bad_keys.is_empty(),
        "the parser drops a file with a non-string key"
    );
    assert!(!validate(&keys_schema().into_value(), &json!({ "exa": 5 })).is_empty());
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "defaultProvider": 1 }),
        json!({ "tools": { "web_search": 2 } }),
        json!({ "searchModel": ["openai/gpt-5.1"] }),
        json!({ "providers": { "exa": { "maxResults": -1 } } }),
        json!({ "providers": { "exa": { "baseUrl": 5 } } }),
        json!({ "providers": { "exa": "https://api.exa.ai" } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse(&bad).is_err(), "parser accepts {bad}");
    }
    for bad in [
        json!({ "defaultProvider": "google" }),
        json!({ "tools": { "url_context": "bing" } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        let config = parse(&bad).unwrap();
        assert!(config.choice("web_search").is_err() || config.choice("url_context").is_err());
    }
}

#[test]
fn every_choice_the_parser_accepts_is_valid() {
    let schema = schema().into_value();
    for id in ["auto", "native", "exa", "firecrawl", "brave", "tavily"] {
        let doc = json!({ "defaultProvider": id, "tools": { "url_context": id } });
        assert!(validate(&schema, &doc).is_empty(), "{id}");
        let config = parse(&doc).unwrap();
        assert_eq!(config.choice("web_search").unwrap().id(), id);
    }
    for (count, clamped) in [(1, 1), (20, 20)] {
        let doc = json!({ "providers": { "brave": { "maxResults": count } } });
        assert!(validate(&schema, &doc).is_empty());
        assert_eq!(parse(&doc).unwrap().max_results(Api::Brave), clamped);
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
