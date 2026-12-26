use std::sync::Arc;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{
    AccountPolicy, ChainEntry, Exhaustion, Indicator, ModelRef, Policy, Strategy, parse_config,
};
use crate::state::State;

fn command<'a>(doc: &'a Value, name: &str) -> &'a Value {
    doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap()
}

fn names(usage: &Value) -> Vec<&str> {
    usage["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let dir = std::env::temp_dir().join(format!("router-describe-{}", std::process::id()));
    let ext =
        crate::extension(Arc::new(State::new(&dir))).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/subscription-router.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global"]));
    assert!(doc["settings"][0].get("reload").is_none());
    let router = &command(&doc, "router")["usage"];
    // Source of truth: commands::ACTIONS, the /router completion list.
    let actions: Vec<&str> = crate::commands::ACTIONS.iter().map(|(n, _)| *n).collect();
    assert_eq!(names(router), actions);
    // Source of truth: the match arms of headless::login.
    let login = router["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "login")
        .unwrap();
    assert_eq!(names(login), ["start", "finish"]);
    for name in ["codex-status", "codex-switch"] {
        assert!(command(&doc, name).get("usage").is_some(), "{name}");
    }
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse_config(&value).unwrap();
    assert!(config.auto_switch_on_429);
    assert_eq!(config.indicator, Indicator::default());
    assert_eq!(config.accounts.len(), 2);
    for policy in config.accounts.values() {
        assert_eq!(policy, &AccountPolicy::default());
    }
    assert_eq!(config.profiles.len(), 1);
    assert_eq!(config.profiles[0].id, "opus");
}

#[test]
fn a_sampled_profile_and_fallback_entries_parse() {
    let schema = schema().into_value();
    let profile = sample(&schema["properties"]["profiles"]["additionalProperties"]).unwrap();
    let accounts = &schema["properties"]["accounts"]["properties"];
    let fallback =
        |provider: &str| sample(&accounts[provider]["properties"]["fallback"]["items"]).unwrap();
    let doc = json!({
        "profiles": { "main": profile },
        "accounts": {
            "anthropic": { "fallback": [fallback("anthropic")] },
            "openai-codex": { "fallback": [fallback("openai-codex")] },
        },
    });
    assert!(validate(&schema, &doc).is_empty());
    let config = parse_config(&doc).unwrap();
    let main = &config.profiles[0];
    assert_eq!(main.name, "Opus first");
    assert_eq!(main.strategy, Some(Strategy::Ordered));
    assert_eq!(
        main.chain,
        [ChainEntry {
            model: ModelRef::new("anthropic", "claude-opus-5-5"),
            thinking: Some("off".into()),
        }]
    );
    assert_eq!(
        main.exhaustion,
        Some(Exhaustion {
            policy: Policy::Wait,
            max_wait_minutes: Some(30.0),
        })
    );
    assert_eq!(
        config.accounts["anthropic"].fallback[0].model,
        ModelRef::new("openai-codex", "gpt-5.5")
    );
    assert_eq!(
        config.accounts["openai-codex"].fallback[0].model,
        ModelRef::new("anthropic", "claude-opus-5-5")
    );
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    let chain = |entry: Value| json!({ "profiles": { "p": { "chain": [entry] } } });
    for bad in [
        json!({ "autoSwitchOn429": "yes" }),
        json!({ "profiles": { "p": {} } }),
        json!({ "profiles": { "p": { "chain": [] } } }),
        json!({ "profiles": { "p": { "chain": [{ "model": "a/b" }], "strategy": "random" } } }),
        json!({ "profiles": { "p": { "chain": [{ "model": "a/b" }], "exhaustionPolicy": "retry" } } }),
        json!({ "profiles": { "p": { "chain": [{ "model": "a/b" }, { "model": "a/b" }] } } }),
        chain(json!({ "thinking": "off" })),
        chain(json!({ "model": "anthropic/x", "thinking": "huge" })),
        chain(json!({ "model": "anthropic/x", "account": 0 })),
        chain(json!({ "model": "anthropic/x", "account": 100 })),
        json!({ "accounts": { "gemini": {} } }),
        json!({ "accounts": { "anthropic": { "strategy": "random" } } }),
        json!({ "accounts": { "anthropic": { "switchAt": 150 } } }),
        json!({ "accounts": { "anthropic": { "returnWhenAvailable": "no" } } }),
        json!({ "accounts": { "openai-codex": { "useResets": "always" } } }),
        json!({ "accounts": { "openai-codex": { "resetMinWaitMinutes": -1 } } }),
        json!({ "indicator": { "window": "1d" } }),
        json!({ "indicator": { "accounts": "some" } }),
        json!({ "indicator": { "show": 1 } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse_config(&bad).is_err(), "parser accepts {bad}");
    }
}

#[test]
fn edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    let entry = |entry: Value| json!({ "profiles": { "p": { "chain": [entry] } } });
    for good in [
        json!({ "profiles": {} }),
        json!({ "indicator": {} }),
        entry(json!({ "model": "anthropic/x", "account": 1 })),
        entry(json!({ "model": "openai-codex/x", "account": 99, "thinking": "max" })),
        entry(json!({ "model": "openrouter/a/b" })),
        json!({ "accounts": { "anthropic": { "switchAt": 100, "account": 99, "strategy": "threshold" } } }),
        json!({ "accounts": { "openai-codex": { "resetMinWaitMinutes": 0, "useResets": "when-all-full" } } }),
        json!({ "accounts": { "anthropic": { "fallback": [] } } }),
        json!({ "indicator": { "accounts": "all", "window": "5h", "percent": "used" } }),
        json!({ "profiles": { "p": { "chain": [{ "model": "a/b" }], "exhaustionPolicy": "fail", "maxWaitMinutes": 0.5 } } }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(parse_config(&good).is_ok(), "parser rejects {good}");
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
