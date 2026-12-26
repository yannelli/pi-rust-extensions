use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::config::{Config, Judge, from_map};

fn parse(value: &Value) -> Config {
    from_map(value.as_object().expect("an object"))
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": FILE })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let command = &doc["commands"][0];
    assert_eq!(command["name"], crate::actions::COMMAND);
    let subs: Vec<&str> = command["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    // The non-empty match arms of `actions::run_command`; any other text is the objective.
    assert_eq!(subs, ["clear", "resume"]);
}

#[test]
fn the_sample_parses_to_the_same_values() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value);
    assert_eq!(
        config,
        Config {
            model: Some("anthropic/claude-haiku-4-5".into()),
            thinking: Some("low".into()),
            system_prompt: Some("You judge whether a coding task is done.".into()),
            instructions: Some("Done means cargo test passes.".into()),
            max_rounds: value["maxRounds"].as_u64().unwrap() as u32,
            judge: Judge::Auto,
            typesafe_threshold: value["typesafeThreshold"].as_f64().unwrap(),
        }
    );
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    // `from_map` has no errors: a value it cannot use leaves the default in place.
    for bad in [
        json!({ "maxRounds": -1 }),
        json!({ "maxRounds": 2.5 }),
        json!({ "typesafeThreshold": 1.5 }),
        json!({ "typesafeThreshold": "0.5" }),
        json!({ "judge": "gpt" }),
        json!({ "model": "" }),
        json!({ "model": 5 }),
        json!({ "instructions": "" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), Config::default(), "parser uses {bad}");
    }
}

#[test]
fn edge_values_the_parser_uses_are_valid() {
    let schema = schema().into_value();
    let with = |change: fn(&mut Config)| {
        let mut config = Config::default();
        change(&mut config);
        config
    };
    for (value, expected) in [
        (json!({ "maxRounds": 1 }), with(|c| c.max_rounds = 1)),
        (
            json!({ "maxRounds": u32::MAX }),
            with(|c| c.max_rounds = u32::MAX),
        ),
        (
            json!({ "typesafeThreshold": 0 }),
            with(|c| c.typesafe_threshold = 0.0),
        ),
        (
            json!({ "typesafeThreshold": 1 }),
            with(|c| c.typesafe_threshold = 1.0),
        ),
        (json!({ "judge": "llm" }), with(|c| c.judge = Judge::Llm)),
        (
            json!({ "judge": "typesafe" }),
            with(|c| c.judge = Judge::Typesafe),
        ),
    ] {
        assert!(
            validate(&schema, &value).is_empty(),
            "schema rejects {value}"
        );
        assert_eq!(parse(&value), expected, "{value}");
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
