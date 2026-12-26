use std::path::Path;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::Paths;
use crate::config::options::{Options, read_switches};
use crate::config::parse_hooks;
use crate::model::Scope;

fn sub_names(usage: &Usage) -> Vec<&str> {
    usage.subcommands.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension(Paths::from_env()).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/hooks.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let dir = std::env::temp_dir();
    let (global, _) = crate::config::options_files(&dir, &dir);
    assert_eq!(global, dir.join(FILE));
    let names: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c.get("usage").is_some())
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["worktree", "add-dir", "hooks"]);
}

#[test]
fn subcommands_match_the_handlers() {
    // Source of truth for /hooks: its completion list in lib.rs, which `ui::hooks_command`
    // matches as `list`.
    let lib = include_str!("lib.rs");
    let start = lib.find(".completions(\"hooks\"").unwrap();
    let list = &lib[start..];
    let list = &list[list.find('[').unwrap() + 1..list.find(']').unwrap()];
    let completions: Vec<&str> = list
        .split(',')
        .map(|c| c.trim().trim_matches('"'))
        .collect();
    assert_eq!(sub_names(&hooks_usage()), completions);
    // Source of truth for /worktree: `events::worktree::command` matches only `exit` and reads
    // `--force` after it; any other first word is the name.
    let worktree = include_str!("events/worktree.rs");
    assert!(worktree.contains("if first == Some(\"exit\")"));
    assert!(worktree.contains("w == \"--force\""));
    let usage = worktree_usage();
    assert_eq!(sub_names(&usage), ["exit"]);
    assert_eq!(usage.subcommands[0].usage.options[0].name, "--force");
    // `events::watch::add_dir` takes the trimmed rest of the line as one path.
    assert!(sub_names(&add_dir_usage()).is_empty());
}

#[test]
fn every_switch_and_source_is_described() {
    let schema = schema().into_value();
    for switch in SWITCHES {
        let pointer = format!("/properties/{}", switch.key.replace('/', "/properties/"));
        let entry = schema
            .pointer(&pointer)
            .unwrap_or_else(|| panic!("{}", switch.key));
        assert_eq!(entry["default"], json!(switch.default), "{}", switch.key);
    }
    for source in Source::ALL {
        assert!(schema["properties"]["sources"]["properties"][source.name()].is_object());
    }
}

#[test]
fn the_sample_parses_with_the_options_and_hooks_parsers() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let options = Options::merge(&[&value]);
    assert_eq!(options, Options::default());
    let switches = read_switches(&value, SWITCHES);
    for switch in SWITCHES {
        assert_eq!(switches[switch.key], switch.default, "{}", switch.key);
    }
    let defs = parse_hooks(
        Source::Pi,
        Scope::Global,
        Path::new("/h.json"),
        &value["hooks"],
    );
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].event, "PreToolUse");
    assert_eq!(defs[0].matcher.as_deref(), Some("Bash"));
    assert_eq!(defs[0].kind(), "command");
    assert_eq!(defs[0].timeout().as_secs(), 30);
}

#[test]
fn a_sample_handler_parses_as_a_command_hook() {
    let group = &schema().into_value()["properties"]["hooks"]["additionalProperties"]["items"];
    let mut value = sample(group).unwrap();
    value["hooks"] = json!([sample(&group["properties"]["hooks"]["items"]).unwrap()]);
    assert!(validate(group, &value).is_empty());
    let hooks = json!({ "Stop": [value] });
    let defs = parse_hooks(Source::Pi, Scope::Global, Path::new("/h.json"), &hooks);
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].matcher.as_deref(), Some("Bash"));
    assert_eq!(defs[0].str_field("command"), Some("./check.sh"));
    assert!(!defs[0].is_async() && !defs[0].bool_field("once"));
    assert_eq!(defs[0].timeout().as_secs(), 30);
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "sources": { "claude": "no" } }),
        json!({ "scope": "all" }),
        json!({ "trustAll": "yes" }),
        json!({ "conflicts": "replace" }),
        json!({ "disabled": "abc" }),
        json!({ "managed": { "claudeFiles": 0 } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(
            Options::merge(&[&bad]),
            Options::default(),
            "parser uses {bad}"
        );
        let switches = read_switches(&bad, SWITCHES);
        assert!(SWITCHES.iter().all(|s| switches[s.key] == s.default));
    }
    for bad in [
        json!({ "hooks": [] }),
        json!({ "hooks": { "Stop": {} } }),
        json!({ "hooks": { "Stop": [{ "hooks": ["echo"] }] } }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        let defs = parse_hooks(
            Source::Pi,
            Scope::Global,
            Path::new("/h.json"),
            &bad["hooks"],
        );
        assert!(defs.is_empty(), "parser uses {bad}");
    }
}

#[test]
fn values_the_parser_reads_are_valid() {
    let schema = schema().into_value();
    let value = json!({
        "sources": { "codex": false },
        "scope": "project",
        "conflicts": "override",
        "disabled": ["ab12"],
        "codex": { "onFailure": true },
        "hooks": { "Stop": [{ "hooks": [{ "type": "http", "url": "https://h.example/x" }] }] },
        "future": 1
    });
    assert!(validate(&schema, &value).is_empty());
    let options = Options::merge(&[&value]);
    assert!(!options.codex && options.claude);
    assert_eq!(options.scope, ScopeOption::Project);
    assert_eq!(options.conflicts, ConflictMode::Override);
    assert!(options.disabled.contains("ab12"));
    assert!(read_switches(&value, SWITCHES)[crate::config::options::CODEX_ON_FAILURE]);
    let defs = parse_hooks(
        Source::Pi,
        Scope::Global,
        Path::new("/h.json"),
        &value["hooks"],
    );
    assert_eq!(defs[0].kind(), "http");
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
