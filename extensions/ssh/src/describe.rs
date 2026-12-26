//! `--describe`: `ext/ssh.json` and `/ssh` usage.

use pi_ext_sdk::prelude::*;

pub const FILE: &str = "ext/ssh.json";

/// A string or `null`; an `Option<String>` with `#[serde(default)]` takes both.
fn optional_text(title: &str, help: &str, example: &str) -> Schema {
    Schema::any_of([
        Schema::string().min_length(1).examples([json!(example)]),
        Schema::null(),
    ])
    .title(title)
    .describe(help)
}

/// `config::Profile` and the checks of `config::validate`.
pub fn profile() -> Schema {
    Schema::object()
        .prop(
            "host",
            Schema::string()
                .min_length(1)
                .pattern("^[^-\\s][^\\s]*$")
                .title("Host")
                .describe("Host name or address; no spaces and no leading dash.")
                .examples([json!("dev.example.com")]),
        )
        .prop(
            "user",
            optional_text("User", "Remote user; ssh's default without it.", "developer"),
        )
        .prop(
            "port",
            Schema::integer()
                .min(1)
                .max(65535)
                .title("Port")
                .default(22),
        )
        .prop(
            "identityFile",
            optional_text(
                "Identity file",
                "Absolute path of a local private key.",
                "/home/developer/.ssh/id_ed25519",
            ),
        )
        .prop(
            "jumpHost",
            optional_text("Jump host", "Passed to ssh -J.", "bastion.example.com"),
        )
        .prop(
            "cwd",
            optional_text(
                "Remote directory",
                "Directory commands start in when the call gives none.",
                "/srv/app",
            ),
        )
        .prop(
            "env",
            Schema::map(Schema::string())
                .title("Environment")
                .describe("Variables exported before each command; names are letters, digits, and _ and do not start with a digit.")
                .default(json!({})),
        )
        .prop(
            "options",
            Schema::map(Schema::string())
                .title("SSH options")
                .describe("OpenSSH option names (letters only) to values; Control*, BatchMode, RequestTTY, RemoteCommand, SessionType, ForkAfterAuthentication, and StdinNull are not allowed.")
                .default(json!({})),
        )
        .prop(
            "enabled",
            Schema::boolean()
                .title("Enabled")
                .describe("A disabled profile cannot run commands.")
                .default(true),
        )
        .required(&["host"])
        .closed()
}

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "controlPersist",
            Schema::integer()
                .min(1)
                .title("Control persist")
                .describe("Seconds an idle shared connection stays open.")
                .default(600),
        )
        .prop(
            "profiles",
            Schema::map(profile())
                .title("Profiles")
                .describe("Profile names (no control characters) to profiles.")
                .default(json!({})),
        )
        .closed()
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("ssh.json")
        .describe("Project keys override global keys; the project file applies in a trusted project. Each use reads it again.")
        .project()
}

fn with_profile(help: &str) -> Usage {
    Usage::new().arg(Arg::string("profile").describe(help))
}

pub fn usage() -> Usage {
    Usage::new()
        .panel()
        .changes()
        .sub(
            "remote",
            "Run built-in bash through a profile",
            with_profile("A configured, enabled profile"),
        )
        .sub("off", "Run bash locally again", Usage::new())
        .sub(
            "connect",
            "Open the shared connection",
            with_profile("A configured, enabled profile"),
        )
        .sub(
            "disconnect",
            "Close the shared connection",
            with_profile("A configured profile"),
        )
        .sub(
            "test",
            "Test the connection",
            with_profile("A configured, enabled profile"),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("ssh", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
