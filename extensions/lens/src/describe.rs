//! `--describe`: `ext/lens.json`, the `ext/lens-lsp.json` server file, and the `/lens` commands.

use pi_ext_sdk::prelude::*;
use serde_json::json;

use crate::config::Config;
use crate::servers::{FILE as SERVER_FILE, MAX_SHUTDOWN_MS};

pub const FILE: &str = "ext/lens.json";
const LANGUAGES: [&str; 4] = ["rust", "javascript", "python", "go"];
const STAGES: &[(&str, &str)] = &[
    ("format", "Runs first"),
    ("lint", "Runs after format"),
    ("types", "Runs last"),
];

fn flag(title: &str, help: &str) -> Schema {
    Schema::boolean().title(title).describe(help).default(true)
}

fn milliseconds(title: &str, help: &str) -> Schema {
    Schema::integer().min(1).title(title).describe(help)
}

/// Any JSON value; the server receives it as is.
fn any_json(title: &str, help: &str) -> Schema {
    Schema::any_of([
        Schema::object(),
        Schema::array(Schema::any_of([
            Schema::object(),
            Schema::string(),
            Schema::number(),
            Schema::boolean(),
            Schema::null(),
        ])),
        Schema::string(),
        Schema::number(),
        Schema::boolean(),
    ])
    .title(title)
    .describe(help)
}

fn toggles(title: &str, help: &str, example: Value) -> Schema {
    Schema::map(Schema::object().prop("enabled", flag("Enabled", "Turns it off when false.")))
        .title(title)
        .describe(help)
        .examples([example])
}

/// One LSP server. `languages` and `extensionToLanguage` have no default, as a server needs
/// one of them. `restartOnCrash` and `maxRestarts` are left out: Lens reads them but does
/// not apply them, and setting either one shows a notice.
fn server(named: bool) -> Schema {
    let mut schema = Schema::object();
    if named {
        schema = schema.prop(
            "name",
            Schema::string()
                .title("Name")
                .describe("Names the server in findings; the command without it.")
                .examples([json!("rust-analyzer")]),
        );
    }
    schema
        .prop(
            "plugin",
            Schema::string()
                .title("Owner")
                .describe("The owner of the entry, such as plugin@marketplace.")
                .examples([json!("zig-lsp@acme")]),
        )
        .prop(
            "command",
            Schema::string()
                .min_length(1)
                .title("Command")
                .describe("The server binary.")
                .examples([json!("rust-analyzer")]),
        )
        .prop(
            "args",
            Schema::array(Schema::string().examples([json!("--stdio")]))
                .title("Arguments")
                .describe("Arguments, without a shell.")
                .default(json!([])),
        )
        .prop(
            "languages",
            Schema::array(Schema::string().min_length(1).examples([json!("rust")]))
                .title("Languages")
                .describe("Lens languages the server checks; a server needs these or extensionToLanguage.")
                .examples([json!(["rust"])]),
        )
        .prop(
            "extensionToLanguage",
            Schema::map(Schema::string().min_length(1))
                .title("Extensions")
                .describe("A file extension such as .zig to the LSP language ID Lens sends.")
                .examples([json!({ ".zig": "zig" })]),
        )
        .prop(
            "env",
            Schema::map(Schema::string())
                .title("Environment")
                .describe("Variables added to the pi environment of the server.")
                .default(json!({})),
        )
        .prop(
            "initializationOptions",
            any_json("Init options", "Sent in initialize."),
        )
        .prop(
            "settings",
            any_json(
                "Server settings",
                "Sent in workspace/didChangeConfiguration and answers workspace/configuration.",
            ),
        )
        .prop(
            "workspaceFolder",
            Schema::string()
                .title("Workspace folder")
                .describe("The server root and working directory, relative to the cwd; the project root without it.")
                .suggest("path")
                .examples([json!(".")]),
        )
        .prop(
            "startupTimeout",
            milliseconds("Startup timeout", "Milliseconds to wait for the initialize response.")
                .examples([json!(10_000)]),
        )
        .prop(
            "requestTimeout",
            milliseconds("Request timeout", "Milliseconds to wait for each other response.")
                .examples([json!(10_000)]),
        )
        .prop(
            "shutdownTimeout",
            milliseconds(
                "Shutdown timeout",
                &format!("Milliseconds to wait after shutdown and exit; more than {MAX_SHUTDOWN_MS} counts as {MAX_SHUTDOWN_MS}."),
            )
            .default(500),
        )
        .prop(
            "diagnostics",
            flag(
                "After edits",
                "With false, only lens_diagnostics with source lsp runs the server.",
            ),
        )
        .prop(
            "transport",
            Schema::choice(&["stdio", "socket"])
                .title("Transport")
                .describe("Lens runs both over stdio.")
                .default("stdio"),
        )
        .prop("enabled", flag("Enabled", "Runs the server."))
        .required(&["command"])
}

fn command() -> Schema {
    Schema::object()
        .prop(
            "name",
            Schema::string()
                .min_length(1)
                .title("Name")
                .describe("A new name, or the name of a detected tool to replace.")
                .examples([json!("custom-lint")]),
        )
        .prop(
            "language",
            Schema::string()
                .min_length(1)
                .title("Language")
                .describe("rust, javascript, python, go, or an LSP language ID.")
                .examples([json!("python")]),
        )
        .prop(
            "stage",
            Schema::choice_described(STAGES)
                .title("Stage")
                .describe("When the command runs after a write or edit."),
        )
        .prop(
            "command",
            Schema::string()
                .min_length(1)
                .title("Command")
                .describe("The binary to run.")
                .examples([json!("custom-linter")]),
        )
        .prop(
            "args",
            Schema::array(Schema::string().examples([json!("{path}")]))
                .title("Arguments")
                .describe("{path} and {root} expand without a shell.")
                .default(json!([])),
        )
        .prop("enabled", flag("Enabled", "Runs the command."))
        .required(&["name", "language", "stage", "command"])
}

pub fn schema() -> Schema {
    let defaults = Config::default();
    Schema::object()
        .prop("enabled", flag("Enabled", "Runs the pipeline and the read guard."))
        .prop("context", flag("Context", "Adds findings to model requests."))
        .prop("readGuard", flag("Read guard", "Requires a read before an edit of an existing file."))
        .prop("autoDetect", flag("Auto-detect", "Detects tools from language and project files; never in an untrusted project."))
        .prop(
            "timeoutMs",
            milliseconds("Command timeout", "Limit for each command and LSP server.")
                .max(300_000)
                .default(defaults.timeout_ms),
        )
        .prop(
            "pipelineTimeoutMs",
            milliseconds("Scan timeout", "Limit for all steps after one write or edit, and for one lens_diagnostics LSP request.")
                .max(600_000)
                .default(defaults.pipeline_timeout_ms),
        )
        .prop(
            "languages",
            toggles(
                "Languages",
                &format!("{}, or an LSP language ID, to enabled.", LANGUAGES.join(", ")),
                json!({ "go": { "enabled": false } }),
            ),
        )
        .prop(
            "tools",
            toggles(
                "Tools",
                "A detected or configured tool, such as clippy, to enabled.",
                json!({ "clippy": { "enabled": false } }),
            ),
        )
        .prop(
            "commands",
            Schema::array(command())
                .title("Commands")
                .describe("Add commands, or replace detected ones by name. Ignored in an untrusted project file.")
                .default(json!([])),
        )
        .prop(
            "lsp",
            Schema::object()
                .title("LSP")
                .describe("Ignored in an untrusted project file.")
                .prop(
                    "servers",
                    Schema::array(server(true))
                        .title("LSP servers")
                        .describe("Stdio LSP servers that check files after a write or edit.")
                        .default(json!([])),
                ),
        )
}

pub fn server_file_schema() -> Schema {
    Schema::object().prop(
        "servers",
        Schema::map(server(false))
            .title("Servers")
            .describe("Server name to server; an invalid entry is skipped with a notice.")
            .examples([json!({ "plugin_zig-lsp_zls": {
                "plugin": "zig-lsp@acme",
                "command": "zls",
                "extensionToLanguage": { ".zig": "zig" }
            } })]),
    )
}

pub fn settings() -> [Settings; 2] {
    [
        Settings::file("settings", FILE, schema())
            .title("lens.json")
            .describe("After PI_LENS_CONFIG_PATH; then .pi-lens.json above the cwd and the project file override it. Applies when /lens opens or the session starts.")
            .project(),
        Settings::file("servers", SERVER_FILE, server_file_schema())
            .title("lens-lsp.json")
            .describe("LSP servers other extensions add. The project file needs a trusted project. A change applies at the next scan.")
            .project(),
    ]
}

pub fn lens() -> Usage {
    Usage::new().panel().changes()
}

pub fn allow_edit() -> Usage {
    Usage::new().arg(
        Arg::text("path")
            .describe("The file one edit may change without a read")
            .suggest("path"),
    )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("lens", lens())
        .usage("lens-allow-edit", allow_edit())
        .usage("lens-toggle", Usage::new())
        .usage("lens-context-toggle", Usage::new())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
