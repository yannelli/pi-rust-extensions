use serde_json::json;

use super::*;
use crate::control::Decision;

#[test]
fn the_extension_describes_valid_usage_and_no_settings() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(doc["settings"], json!([]));
    let command = &doc["commands"][0];
    assert_eq!(command["name"], "workflows");
    // ui::command matches `approve`, `run`, `runs`, `new`, and `edit`; any other word opens
    // that workflow in the editor.
    let subs: Vec<&str> = command["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["new", "runs", "edit", "run", "approve"]);
}

#[test]
fn approve_decisions_are_what_decision_parse_reads() {
    let parsed: Vec<Decision> = DECISIONS
        .iter()
        .map(|(value, _)| Decision::parse(value).unwrap())
        .collect();
    assert_eq!(parsed, [Decision::Run, Decision::Skip, Decision::Stop]);
    assert_eq!(Decision::parse("later"), None);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
