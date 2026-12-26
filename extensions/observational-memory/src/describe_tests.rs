use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{ConfiguredModel, merge};

fn parse(value: &Value) -> Config {
    merge(std::slice::from_ref(value), None)
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/observational-memory.json" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "setting", "key": "observational-memory" })
    );
    let names: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            assert!(c.get("usage").is_some(), "{} has no usage", c["name"]);
            c["name"].as_str().unwrap()
        })
        .collect();
    assert_eq!(names, ["om:status", "om:view"]);
}

/// Source of truth: the match arms of `commands::view_text`.
#[test]
fn view_subcommands_are_the_modes_view_text_accepts() {
    let subs: Vec<String> = view_usage()
        .subcommands
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(subs, VIEW_MODES);
    for mode in VIEW_MODES {
        assert!(crate::commands::view_text(&[], mode).is_some(), "{mode}");
    }
    assert!(crate::commands::view_text(&[], "all").is_none());
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let expected = Config {
        observer_chunk_max_tokens: Some(60_000),
        model: Some(ConfiguredModel {
            provider: "anthropic".into(),
            id: "claude-haiku-5-5".into(),
            thinking: Some("low".into()),
        }),
        ..Config::default()
    };
    assert_eq!(parse(&value), expected);
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "observeAfterTokens": 0 }),
        json!({ "reflectAfterTokens": -5 }),
        json!({ "compactAfterTokens": 1.5 }),
        json!({ "agentMaxTokens": "32000" }),
        json!({ "compactAfterTokensMode": "auto" }),
        json!({ "compactAfterTokensRatio": 1.5 }),
        json!({ "passive": "yes" }),
        json!({ "model": { "provider": "anthropic" } }),
        json!({ "model": { "provider": "", "id": "x" } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), Config::default(), "parser reads {bad}");
    }
    let bad_thinking = json!({ "model": { "provider": "a", "id": "b", "thinking": "huge" } });
    assert!(!validate(&schema, &bad_thinking).is_empty());
    assert_eq!(parse(&bad_thinking).model.unwrap().thinking, None);
}

#[test]
fn edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for (good, expected) in [
        (
            json!({ "observeAfterTokens": 10_001.0 }),
            Config {
                observe_after_tokens: 10_001,
                ..Config::default()
            },
        ),
        (
            json!({ "observeAfterTokens": 1 }),
            Config {
                observe_after_tokens: 1,
                ..Config::default()
            },
        ),
        (
            json!({ "compactAfterTokensMode": "ratio", "compactAfterTokensRatio": 0.5 }),
            Config {
                compact_after_tokens_mode: "ratio".into(),
                compact_after_tokens_ratio: 0.5,
                ..Config::default()
            },
        ),
        (
            json!({ "observationsPoolMaxTokens": 4000, "observationsPoolTargetTokens": 3999 }),
            Config {
                observations_pool_max_tokens: 4000,
                observations_pool_target_tokens: 3999,
                ..Config::default()
            },
        ),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_eq!(parse(&good), expected, "parser misreads {good}");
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
