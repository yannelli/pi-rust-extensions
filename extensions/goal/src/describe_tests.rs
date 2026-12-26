use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{self, Settings as Parsed};

fn parse(value: &Value) -> Result<Parsed, serde_json::Error> {
    serde_json::from_value(value.clone())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    let locations: Vec<&Value> = doc["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["location"])
        .collect();
    assert_eq!(
        locations,
        [
            &json!({ "kind": "file", "path": "ext/goal.json" }),
            &json!({ "kind": "setting", "key": "goal" }),
        ]
    );
    let names: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c.get("usage").is_some())
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    let expected: Vec<&str> = crate::commands::COMMANDS.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, expected);
}

/// Source of truth: `commands::completions`, which lists the words `report::status` and
/// `report::recovery` match.
#[test]
fn subcommands_match_the_command_completions() {
    let app = crate::app::App::default();
    for command in ["goal-status", "goal-recovery"] {
        let subs: Vec<String> = usage(command)
            .subcommands
            .into_iter()
            .map(|s| s.name)
            .collect();
        let completions: Vec<String> = crate::commands::completions(&app, command, "")
            .unwrap()
            .into_iter()
            .map(|c| c.value)
            .collect();
        assert_eq!(subs, completions, "/{command}");
    }
}

#[test]
fn the_sample_parses_with_the_settings_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let expected = Parsed {
        max_autonomous_runs: Some(20),
        objective_max_chars: Some(2000),
        provider: Some("anthropic".into()),
        model: Some("anthropic/claude-opus-5-5".into()),
        thinking_level: Some("high".into()),
        goals_root: Some(".pi/goals".into()),
        ..Parsed::default()
    };
    assert_eq!(parse(&value).unwrap(), expected);

    let dir = std::env::temp_dir().join(format!("goal-describe-{}", std::process::id()));
    let (agent, cwd) = (dir.join("agent"), dir.join("work"));
    std::fs::create_dir_all(agent.join("ext")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(agent.join("ext/goal.json"), value.to_string()).unwrap();
    let loaded = config::load(&agent, &cwd, None, true);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(loaded.settings, expected);
    assert!(loaded.ignored.is_empty());
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "disableTasks": "yes" }),
        json!({ "showAutonomousRuns": 1 }),
        json!({ "maxAutonomousRuns": -1 }),
        json!({ "maxAutonomousRuns": 4_294_967_296_u64 }),
        json!({ "maxAutonomousRuns": 1.5 }),
        json!({ "objectiveMaxChars": "100" }),
        json!({ "model": 5 }),
        json!({ "goalsRoot": [".pi"] }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse(&bad).is_err(), "parser accepts {bad}");
    }
}

#[test]
fn edge_values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({ "maxAutonomousRuns": 0 }),
        json!({ "maxAutonomousRuns": u32::MAX }),
        json!({ "objectiveMaxChars": 0 }),
        json!({ "model": "claude-opus-5-5", "provider": "anthropic" }),
        json!({ "unknownKey": true }),
        json!({}),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert!(parse(&good).is_ok(), "parser rejects {good}");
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
