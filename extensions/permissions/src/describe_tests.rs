use std::path::Path;

use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::json;

use super::*;
use crate::Paths;
use crate::load::{Env, Loaded, load};
use crate::mode::{Mode, effective};
use crate::rules::Decision;
use crate::settings::{PiFile, Scope};

/// `PiFile::load` of `value` written as the global file.
fn read(dir: &Path, value: &Value) -> Result<PiFile, String> {
    let path = dir.join("agent").join(FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, value.to_string()).unwrap();
    PiFile::load(&path)
}

/// `load` with `value` as the global file and no Claude or Codex files.
fn load_with(dir: &Path, value: &Value) -> Loaded {
    read(dir, value).unwrap();
    let cwd = dir.join("project");
    std::fs::create_dir_all(&cwd).unwrap();
    let paths = Paths {
        home: dir.join("home"),
        claude_dir: dir.join("home/.claude"),
        claude_managed: dir.join("managed/managed-settings.json"),
        codex_home: dir.join("home/.codex"),
        codex_system: dir.join("etc/codex"),
        codex_requirements: vec![dir.join("etc/codex/requirements.toml")],
        agent_dir: Some(dir.join("agent")),
    };
    load(&Env {
        paths: &paths,
        agent_dir: dir.join("agent"),
        cwd,
        trusted: true,
    })
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension(Paths::from_env()).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/permissions.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        crate::settings::global_file(dir.path()),
        dir.path().join(FILE)
    );
}

#[test]
fn subcommands_match_the_completion_list() {
    // Source of truth: the `/permissions` completion list in lib.rs, which `ui::command` matches
    // as `list` and a `test ` prefix.
    let source = include_str!("lib.rs");
    let start = source.find("[\"list\"").unwrap();
    let end = start + source[start..].find(']').unwrap();
    let completions: Vec<&str> = source[start + 1..end]
        .split(',')
        .map(|item| item.trim().trim_matches('"').trim())
        .collect();
    let usage = usage();
    let names: Vec<&str> = usage.subcommands.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, completions);
}

#[test]
fn every_source_key_is_described() {
    let schema = schema().into_value();
    let described = schema["properties"]["sources"]["properties"]
        .as_object()
        .unwrap();
    for source in Source::ALL {
        assert!(described.contains_key(source.key()), "{}", source.key());
    }
}

#[test]
fn the_sample_parses_and_loads_without_notes() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let dir = tempfile::tempdir().unwrap();
    let file = read(dir.path(), &value).unwrap();
    assert_eq!(file.scope, Some(Scope::Global));
    assert_eq!(file.default_mode.as_deref(), Some("claude"));
    assert!(file.allow.is_empty() && file.ask.is_empty() && file.deny.is_empty());
    assert!(file.sources.values().all(|on| *on));
    assert!(file.extra.is_empty());
    let loaded = load_with(dir.path(), &value);
    assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);
}

#[test]
fn the_rule_examples_load_without_notes() {
    let schema = schema().into_value();
    let mut value = json!({});
    for list in ["allow", "ask", "deny"] {
        let item = sample(&schema["properties"][list]["items"]).unwrap();
        value[list] = json!([item]);
    }
    assert!(validate(&schema, &value).is_empty());
    let dir = tempfile::tempdir().unwrap();
    let loaded = load_with(dir.path(), &value);
    assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);
    let texts = |decision: Decision| -> Vec<&str> {
        loaded
            .rules
            .iter()
            .filter(|rule| rule.decision == decision)
            .map(|rule| rule.text.as_str())
            .collect()
    };
    assert_eq!(texts(Decision::Allow), ["Bash(npm test *)"]);
    assert_eq!(texts(Decision::Ask), ["Bash(git push *)"]);
    assert_eq!(texts(Decision::Deny), ["Read(./.env)"]);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        json!({ "sources": { "pi": "no" } }),
        json!({ "sources": { "other": 0 } }),
        json!({ "scope": "both" }),
        json!({ "allow": "Bash" }),
        json!({ "deny": [1] }),
        json!({ "defaultMode": 5 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(read(dir.path(), &bad).is_err(), "parser accepts {bad}");
    }
    let unknown = json!({ "defaultMode": "yolo" });
    assert!(!validate(&schema, &unknown).is_empty());
    assert_eq!(
        effective(Some("yolo"), None),
        None,
        "an unknown mode applies nothing"
    );
}

#[test]
fn every_mode_name_the_parser_reads_is_valid() {
    let schema = schema().into_value();
    for (name, _) in MODES {
        assert!(validate(&schema, &json!({ "defaultMode": name })).is_empty());
        let applies = !matches!(*name, "claude" | "pi");
        assert_eq!(Mode::parse(name).is_some(), applies, "{name}");
    }
    let dir = tempfile::tempdir().unwrap();
    let extra = json!({ "sources": { "codex-user": false, "future": true }, "note": "kept" });
    assert!(validate(&schema, &extra).is_empty());
    let file = read(dir.path(), &extra).unwrap();
    assert_eq!(file.extra["note"], "kept");
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
