use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::settings::Settings as Parsed;

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let dir = std::env::temp_dir().join(format!("plan-mode-describe-{}", std::process::id()));
    let ext = crate::extension(&dir).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/plan-mode.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global"]));
    let usage = &doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "plan")
        .unwrap()["usage"];
    let subs: Vec<&str> = usage["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    let completions: Vec<String> = crate::command::complete("")
        .unwrap()
        .into_iter()
        .map(|c| c.value)
        .collect();
    for name in subs {
        assert!(
            completions.iter().any(|c| c == name),
            "{name} is not a /plan completion"
        );
    }
}

#[test]
fn the_sample_parses_with_the_settings_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let parsed = Parsed::from_value(&value).unwrap();
    assert_eq!(parsed.thinking_level, "inherit");
    assert_eq!(parsed.default_plan_tools, Some(vec!["read".to_owned()]));
    assert_eq!(parsed.retention(), "clear-on-start");
    assert_eq!(parsed.toggle_shortcut.as_deref(), Some("ctrl+alt+p"));
    assert_eq!(parsed.safe_subcommands["kubectl"], ["get", "describe"]);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "thinkingLevel": "huge" }),
        json!({ "implementationPlanRetention": "forever" }),
        json!({ "defaultImplementationModel": { "provider": "a" } }),
        json!({ "defaultImplementationModel": { "provider": "a", "modelId": "b", "x": 1 } }),
        json!({ "defaultPlanTools": [""] }),
        json!({ "safeSubcommands": { "git": "status" } }),
        json!({ "planPane": "top" }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(Parsed::from_value(&bad).is_err(), "parser accepts {bad}");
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
