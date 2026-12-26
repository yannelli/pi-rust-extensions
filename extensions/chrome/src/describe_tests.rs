use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::auth::parse_duration;
use crate::browser::is_loopback;
use crate::config::{Config, ConfigFile, Mode};

/// `read_file` runs serde on the file, and `Config::resolve` applies the defaults.
fn parse(value: &Value) -> Result<Config, String> {
    let file: ConfigFile = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    Ok(Config::resolve(
        file,
        std::path::Path::new("/agent/ext/chrome"),
    ))
}

fn completions(prefix: &str) -> Vec<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime
        .block_on(crate::command::complete(prefix.to_owned()))
        .unwrap()
        .unwrap()
        .into_iter()
        .map(|c| c.value)
        .collect()
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/chrome.json" })
    );
    // Chrome::reload_config reads config::project_path(cwd) in a trusted project.
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
}

#[test]
fn subcommands_match_the_completions() {
    // Source of truth: command::complete, which lists command::SUBCOMMANDS, the words
    // command::run matches.
    let usage = usage();
    let names: Vec<&str> = usage.subcommands.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, completions(""));
    let background = usage
        .subcommands
        .iter()
        .find(|s| s.name == "background")
        .unwrap();
    let mut modes: Vec<String> = background.usage.args[0]
        .choices
        .iter()
        .map(|c| format!("background {}", c.value))
        .collect();
    let mut completed = completions("background ");
    modes.sort();
    completed.sort();
    assert_eq!(modes, completed);
    for duration in ["15m", "2h", "45", "indefinite", "forever", "10080"] {
        assert!(parse_duration(duration, 15).is_ok(), "{duration}");
    }
}

#[test]
fn the_sample_parses_with_the_config_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    let config = parse(&value).unwrap();
    assert_eq!(config.mode, Mode::Auto);
    assert_eq!((config.host.as_str(), config.port), ("127.0.0.1", 9222));
    assert_eq!(
        config.chrome_path.as_deref(),
        Some("/usr/bin/google-chrome")
    );
    assert_eq!(
        config.user_data_dir,
        std::path::PathBuf::from("/home/me/.pi-chrome-profile")
    );
    assert!(!config.headless && config.background && config.close_on_exit);
    assert!(config.extra_args.is_empty());
    assert_eq!(config.default_authorize_minutes, 15);
}

#[test]
fn values_the_parser_accepts_are_valid() {
    let schema = schema().into_value();
    for good in [
        json!({ "mode": "connect", "port": 65535, "defaultAuthorizeMinutes": 0 }),
        json!({ "mode": "launch", "host": "::1", "defaultAuthorizeMinutes": 20000 }),
        json!({ "host": "localhost", "extraArgs": ["--disable-gpu"] }),
    ] {
        assert!(validate(&schema, &good).is_empty(), "schema rejects {good}");
        let config = parse(&good).unwrap();
        assert!(is_loopback(&config.host), "{good}");
    }
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "port": 99999 }),
        json!({ "port": -1 }),
        json!({ "port": "9222" }),
        json!({ "headless": "yes" }),
        json!({ "extraArgs": "--disable-gpu" }),
        json!({ "defaultAuthorizeMinutes": -5 }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert!(parse(&bad).is_err(), "parser accepts {bad}");
    }
    // An unknown mode falls back to auto.
    let bad = json!({ "mode": "remote" });
    assert!(!validate(&schema, &bad).is_empty());
    assert_eq!(parse(&bad).unwrap().mode, Mode::Auto);
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
