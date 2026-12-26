use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::backends::from_values;
use crate::credentials::Env;
use crate::gate::{GateConfig, OnError};
use crate::state::{Config, State};
use crate::testutil::TempDir;

/// What the extension makes of one file: serde rejects the whole file on a wrong type, the
/// backend name must be known, and the gate parser drops bad keys.
fn parse(value: &Value) -> Result<(Config, GateConfig), String> {
    let config: Config = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    from_values(config.backend.as_deref(), None).map_err(|e| e.message)?;
    let gate = GateConfig::parse(config.gate.as_ref());
    Ok((config, gate))
}

fn names(usage: &Usage) -> Vec<&str> {
    usage.subcommands.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let dir = TempDir::new();
    let ext = crate::extension_with(State::new(Env::fixed::<&str, &str>([]), dir.path()))
        .description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/typesafe.json" })
    );
    // Project::load reads project_ext_config(cwd, "typesafe").
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    assert!(doc["commands"][0]["usage"].is_object());
}

#[test]
fn subcommands_match_the_completions() {
    let usage = usage();
    // Source of truth: commands::complete, which lists ACTIONS and the gate actions.
    let mut actions: Vec<String> = crate::commands::complete("")
        .unwrap()
        .into_iter()
        .map(|c| c.value)
        .collect();
    let mut described: Vec<String> = names(&usage).into_iter().map(str::to_owned).collect();
    actions.sort();
    described.sort();
    assert_eq!(described, actions);
    let gate = usage.subcommands.iter().find(|s| s.name == "gate").unwrap();
    let gate_actions: Vec<String> = crate::commands::complete("gate ")
        .unwrap()
        .into_iter()
        .map(|c| c.value.trim_start_matches("gate ").to_owned())
        .collect();
    assert_eq!(names(&gate.usage), gate_actions);
    let backends: Vec<String> = crate::commands::complete("backend ")
        .unwrap()
        .into_iter()
        .map(|c| c.value.trim_start_matches("backend ").to_owned())
        .collect();
    let backend = usage
        .subcommands
        .iter()
        .find(|s| s.name == "backend")
        .unwrap();
    let choices: Vec<&str> = backend.usage.args[0]
        .choices
        .iter()
        .map(|c| c.value.as_str())
        .collect();
    assert_eq!(choices, backends);
}

#[test]
fn the_sample_parses_with_the_config_parsers() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let (config, gate) = parse(&value).unwrap();
    assert_eq!(config.enabled, Some(false));
    assert_eq!(config.backend.as_deref(), Some("typesafe"));
    assert_eq!(config.model.as_deref(), Some("jev-latest"));
    assert_eq!(config.price_usd_per_mtok, Some(0.05));
    assert_eq!(config.max_requests_per_day, Some(0));
    assert_eq!(config.max_input_tokens_per_day, Some(0));
    assert_eq!(config.max_usd_per_day, Some(0.0));
    assert_eq!(
        gate,
        GateConfig {
            enabled: Some(false),
            tools: Some(vec!["bash".to_owned()]),
            block_at: Some(0.8),
            ask_at: Some(0.5),
            on_error: Some(OnError::Allow),
            rules: vec![(
                "no_prod".to_owned(),
                Some("The command changes production systems or prod databases".to_owned())
            )],
        }
    );
}

#[test]
fn values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    let good = json!({ "backend": "subq", "maxUsdPerDay": 2.5, "maxRequestsPerDay": 100 });
    assert!(validate(&schema, &good).is_empty());
    let (config, _) = parse(&good).unwrap();
    assert_eq!(
        (config.max_usd_per_day, config.max_requests_per_day),
        (Some(2.5), Some(100))
    );
    let edges = json!({ "gate": {
        "blockAt": 0, "askAt": 1, "onError": "block", "tools": ["*"],
        "rules": { "old": null, "new": "No force pushes" }
    } });
    assert!(validate(&schema, &edges).is_empty());
    let (_, gate) = parse(&edges).unwrap();
    assert_eq!((gate.block_at, gate.ask_at), (Some(0.0), Some(1.0)));
    assert_eq!(gate.on_error, Some(OnError::Block));
    assert_eq!(gate.tools, Some(vec!["*".to_owned()]));
    assert_eq!(gate.rules.len(), 2);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "enabled": "yes" }),
        json!({ "backend": "openai" }),
        json!({ "maxRequestsPerDay": -1 }),
        json!({ "maxInputTokensPerDay": 2.5 }),
        json!({ "priceUsdPerMtok": "cheap" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse(&bad).is_err(), "parser accepts {bad}");
    }
    // The gate parser drops a bad key instead of failing.
    for bad in [
        json!({ "gate": { "blockAt": 1.5 } }),
        json!({ "gate": { "askAt": -0.1 } }),
        json!({ "gate": { "onError": "warn" } }),
        json!({ "gate": { "enabled": "on" } }),
        json!({ "gate": { "rules": { "x": "" } } }),
        json!({ "gate": { "rules": { "x": 3 } } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            parse(&bad).unwrap().1,
            GateConfig::default(),
            "gate accepts {bad}"
        );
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
