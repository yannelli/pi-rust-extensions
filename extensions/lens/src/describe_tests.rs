use pi_ext_sdk::schema::{check, sample, validate};
use serde_json::{Value, json};

use super::*;
use crate::config::{self, Stage};
use crate::tests::Project;

/// `config::load` over a temp agent dir and a trusted project with `lens` as the global file
/// and `servers` as the global server file.
fn load(lens: &Value, servers: &Value) -> pi_ext_sdk::Result<Config> {
    let project = Project::new();
    project.write("agent/ext/lens.json", &lens.to_string());
    project.write("agent/ext/lens-lsp.json", &servers.to_string());
    let cwd = project.0.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    config::load(&project.0.join("agent"), &cwd, true).map(|(config, _)| config)
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/lens.json" })
    );
    assert_eq!(
        doc["settings"][1]["location"],
        json!({ "kind": "file", "path": "ext/lens-lsp.json" })
    );
    // config::paths and servers::paths both read the <cwd>/.pi copy.
    assert_eq!(doc["settings"][0]["scopes"], json!(["global", "project"]));
    assert_eq!(doc["settings"][1]["scopes"], json!(["global", "project"]));
    let names: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "lens",
            "lens-allow-edit",
            "lens-toggle",
            "lens-context-toggle"
        ]
    );
    // The command handlers take no subcommands; /lens-allow-edit reads the whole line as a path.
    assert_eq!(
        doc["commands"][1]["usage"]["args"][0]["type"],
        json!("text")
    );
}

#[test]
fn the_samples_parse_without_warnings() {
    let lens = schema().into_value();
    let servers = server_file_schema().into_value();
    check(&lens).unwrap();
    check(&servers).unwrap();
    let mut lens_value = sample(&lens).unwrap();
    // commands and lsp.servers default to [], so their items are sampled on their own.
    let item = |pointer: &str| sample(lens.pointer(pointer).unwrap()).unwrap();
    lens_value["commands"] = json!([item("/properties/commands/items")]);
    lens_value["lsp"]["servers"] = json!([item("/properties/lsp/properties/servers/items")]);
    let servers_value = sample(&servers).unwrap();
    assert!(validate(&lens, &lens_value).is_empty());
    assert!(validate(&servers, &servers_value).is_empty());
    let config = load(&lens_value, &servers_value).unwrap();
    assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    assert_eq!(
        (config.timeout_ms, config.pipeline_timeout_ms),
        (30_000, 30_000)
    );
    assert!(!config.language_enabled("go"));
    assert!(!config.tool_enabled("clippy"));
    assert_eq!(config.commands.len(), 1);
    let command = &config.commands[0];
    assert_eq!(
        (
            command.name.as_str(),
            command.language.as_str(),
            command.stage
        ),
        ("custom-lint", "python", Stage::Format)
    );
    assert!(command.args.is_empty());
    let servers: Vec<&str> = config.lsp.servers.iter().map(|s| s.label()).collect();
    assert_eq!(servers, ["rust-analyzer", "plugin_zig-lsp_zls"]);
    let inline = &config.lsp.servers[0];
    assert_eq!(inline.languages, ["rust"]);
    assert_eq!(inline.workspace_folder.as_deref(), Some("."));
    assert_eq!(inline.startup_timeout, Some(10_000));
    assert_eq!(inline.shutdown_timeout, Some(500));
    assert_eq!(inline.transport.as_deref(), Some("stdio"));
    let file = &config.lsp.servers[1];
    assert_eq!(file.extension_to_language[".zig"], "zig");
    assert_eq!(file.plugin.as_deref(), Some("zig-lsp@acme"));
}

#[test]
fn edge_values_the_parser_accepts_are_valid() {
    let lens = schema().into_value();
    for good in [
        json!({ "timeoutMs": 1, "pipelineTimeoutMs": 600_000 }),
        json!({ "timeoutMs": 300_000 }),
        json!({ "lsp": { "servers": [{
            "command": "zls", "extensionToLanguage": { ".zig": "zig" },
            "shutdownTimeout": 9000, "settings": "x", "initializationOptions": [1]
        }] } }),
    ] {
        assert!(validate(&lens, &good).is_empty(), "schema rejects {good}");
        let config = load(&good, &json!({})).unwrap();
        assert!(config.warnings.is_empty(), "{good}: {:?}", config.warnings);
    }
}

#[test]
fn values_the_parser_rejects_are_invalid() {
    let lens = schema().into_value();
    for bad in [
        json!({ "timeoutMs": 0 }),
        json!({ "timeoutMs": 300_001 }),
        json!({ "pipelineTimeoutMs": 600_001 }),
        json!({ "enabled": "yes" }),
        json!({ "commands": [{ "name": "x", "language": "go", "stage": "build", "command": "x" }] }),
        json!({ "commands": [{ "name": "", "language": "go", "stage": "lint", "command": "x" }] }),
        json!({ "commands": [{ "name": "x", "stage": "lint", "command": "x" }] }),
        json!({ "lsp": { "servers": [{ "languages": ["rust"] }] } }),
        json!({ "lsp": { "servers": [{ "command": "x", "languages": ["rust"], "startupTimeout": 0 }] } }),
    ] {
        assert!(!validate(&lens, &bad).is_empty(), "schema accepts {bad}");
        assert!(load(&bad, &json!({})).is_err(), "parser accepts {bad}");
    }
    // The server file skips a bad entry with a notice instead of failing.
    let servers = server_file_schema().into_value();
    for bad in [
        json!({ "servers": { "a": { "languages": ["rust"] } } }),
        json!({ "servers": { "a": { "command": "x", "languages": "rust" } } }),
        json!({ "servers": { "a": { "command": "x", "languages": ["rust"], "transport": "tcp" } } }),
        json!({ "servers": [] }),
    ] {
        assert!(!validate(&servers, &bad).is_empty(), "schema accepts {bad}");
        let config = load(&json!({}), &bad).unwrap();
        assert!(!config.warnings.is_empty(), "parser accepts {bad}");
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
