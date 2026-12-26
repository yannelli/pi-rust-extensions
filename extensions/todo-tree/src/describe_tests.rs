use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::Notify;
use crate::board::Scope;

/// The file parser: `Config::load` reads `ext/todo-tree.json` with serde and clamps the numbers.
fn load(value: &Value) -> Config {
    let dir = std::env::temp_dir().join(format!(
        "todo-tree-describe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("ext")).unwrap();
    std::fs::write(Config::path(&dir), value.to_string()).unwrap();
    let config = Config::load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    config
}

fn command_names(doc: &Value) -> Vec<&str> {
    doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension(Config::default(), Scope::default())
        .description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/todo-tree.json" })
    );
    assert_eq!(doc["settings"][0]["scopes"], json!(["global"]));
    assert_eq!(command_names(&doc), ["todo-tree"]);
    // Store::command matches `settings KEY VALUE`, `comment ID TEXT`, `list`, and `settings`.
    let subs: Vec<&str> = doc["commands"][0]["usage"]["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sub| sub["name"].as_str().unwrap())
        .collect();
    assert_eq!(subs, ["list", "settings", "comment"]);

    let replace = Config {
        override_todo: true,
        ..Config::default()
    };
    let ext =
        crate::extension(replace, Scope::default()).description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(command_names(&doc), ["todo-tree", "todos"]);
    assert_eq!(doc["commands"][0]["usage"], doc["commands"][1]["usage"]);
}

#[test]
fn the_settings_keys_are_the_keys_config_set_takes() {
    let summary = Config::default().summary();
    let mut keys: Vec<&str> = summary
        .lines()
        .map(|line| line.split_once(':').unwrap().0)
        .collect();
    let mut described = KEYS.to_vec();
    keys.sort_unstable();
    described.sort_unstable();
    assert_eq!(keys, described);
    let properties = schema().into_value()["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(properties, KEYS);
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(load(&value), Config::default());
    assert_eq!(serde_json::to_value(Config::default()).unwrap(), value);
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    // Any of these makes serde fail, and Config::load falls back to the defaults.
    for bad in [
        json!({ "widget": "yes" }),
        json!({ "notify": "loud" }),
        json!({ "maxLines": -1 }),
        json!({ "stalePercent": 300 }),
        json!({ "guide": 1 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(
            serde_json::from_value::<Config>(bad.clone()).is_err(),
            "parser accepts {bad}"
        );
        let mut with_valid_key = bad.clone();
        with_valid_key["collapsed"] = json!(true);
        assert_eq!(load(&with_valid_key), Config::default(), "{bad}");
    }
    for (good, check) in [
        (
            json!({ "maxLines": 3 }),
            Config {
                max_lines: 3,
                ..Config::default()
            },
        ),
        (
            json!({ "maxLines": 20 }),
            Config {
                max_lines: 20,
                ..Config::default()
            },
        ),
        (
            json!({ "stalePercent": 1 }),
            Config {
                stale_percent: 1,
                ..Config::default()
            },
        ),
        (
            json!({ "notify": "nextItem" }),
            Config {
                notify: Notify::NextItem,
                ..Config::default()
            },
        ),
        (
            json!({ "overrideTodo": true, "unknown": 1 }),
            Config {
                override_todo: true,
                ..Config::default()
            },
        ),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        assert_eq!(load(&good), check, "{good}");
    }
    // The parser clamps numbers past the bounds instead of rejecting them.
    assert!(!validate(&schema, &json!({ "maxLines": 21 })).is_empty());
    assert_eq!(load(&json!({ "maxLines": 21 })).max_lines, 20);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
