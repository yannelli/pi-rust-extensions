//! `--describe`: `ext/chrome.json` and `/chrome` usage.

use pi_ext_sdk::prelude::*;

use crate::config::DEFAULT_PORT;

pub const FILE: &str = "ext/chrome.json";

const MODES: &[(&str, &str)] = &[
    (
        "auto",
        "Use a running Chrome, else start the managed profile",
    ),
    ("connect", "Use a running Chrome only"),
    ("launch", "Start the managed profile when no Chrome answers"),
];
pub const BACKGROUND: &[(&str, &str)] = &[
    ("status", "Show background mode"),
    ("on", "New tabs open in the background"),
    ("off", "New tabs open in the front"),
    ("toggle", "Switch background mode"),
];

pub fn schema() -> Schema {
    Schema::object()
        .prop(
            "mode",
            Schema::choice_described(MODES)
                .title("Mode")
                .describe("How the extension finds Chrome; an unknown value counts as auto.")
                .default("auto"),
        )
        .prop(
            "host",
            Schema::string()
                .min_length(1)
                .title("DevTools host")
                .describe("A loopback host: 127.0.0.0/8, ::1, or localhost. Other hosts are refused when Chrome connects.")
                .default("127.0.0.1")
                .examples([json!("localhost"), json!("::1")]),
        )
        .prop(
            "port",
            Schema::integer()
                .min(1)
                .max(65_535)
                .title("DevTools port")
                .describe("The remote debugging port.")
                .default(DEFAULT_PORT),
        )
        .prop(
            "chromePath",
            Schema::string()
                .min_length(1)
                .title("Chrome binary")
                .describe("Chrome to start for the managed profile; found on its own without it. CHROME_PATH also works.")
                .suggest("path")
                .examples([json!("/usr/bin/google-chrome")]),
        )
        .prop(
            "userDataDir",
            Schema::string()
                .min_length(1)
                .title("Profile folder")
                .describe("The managed profile; <agentDir>/ext/chrome/profile without it.")
                .suggest("path")
                .examples([json!("/home/me/.pi-chrome-profile")]),
        )
        .prop(
            "headless",
            Schema::boolean()
                .title("Headless")
                .describe("Starts the managed Chrome with --headless=new.")
                .default(false),
        )
        .prop(
            "extraArgs",
            Schema::array(Schema::string().examples([json!("--disable-gpu")]))
                .title("Extra arguments")
                .describe("More arguments for the managed Chrome.")
                .default(json!([])),
        )
        .prop(
            "background",
            Schema::boolean()
                .title("Background mode")
                .describe("At session start: new tabs open in the background and tools do not focus tabs.")
                .default(true),
        )
        .prop(
            "defaultAuthorizeMinutes",
            Schema::integer()
                .min(0)
                .title("Authorize minutes")
                .describe("How long /chrome authorize without a duration lets pi open tabs, read pages, click, type, and run JavaScript in Chrome, after a confirmation; 0 is until revoked, at most 7 days.")
                .default(15),
        )
        .prop(
            "closeOnExit",
            Schema::boolean()
                .title("Close on exit")
                .describe("Closes the Chrome the extension started when pi quits.")
                .default(true),
        )
}

pub fn settings() -> Settings {
    Settings::file("settings", FILE, schema())
        .title("chrome.json")
        .describe("The project file wins per key and applies only in a trusted project, as it can start programs.")
        .project()
        .reload("/chrome doctor")
}

pub fn usage() -> Usage {
    Usage::new()
        .sub(
            "authorize",
            "Allow Chrome control for this session",
            Usage::new().arg(
                Arg::string("duration")
                    .describe("15m, 2h, minutes such as 45, or indefinite; at most 7 days. Without it, defaultAuthorizeMinutes.")
                    .optional(),
            ),
        )
        .sub(
            "revoke",
            "Lock the tools and close this session's tabs",
            Usage::new(),
        )
        .sub(
            "doctor",
            "Show connection, config, and authorization",
            Usage::new(),
        )
        .sub(
            "background",
            "Set background mode for this session",
            Usage::new().arg(
                Arg::choice_described("mode", BACKGROUND)
                    .optional()
                    .default("status"),
            ),
        )
        .sub(
            "launch",
            "Connect, or start the managed profile",
            Usage::new(),
        )
        .sub(
            "config",
            "Edit global or project settings",
            Usage::new().changes(),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("chrome", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
