use serde_json::json;

use crate::describe::{
    Arg, Description, Location, Opt, Settings, Usage, check, document, location_problem,
};
use crate::prelude::*;

fn description() -> Description {
    Description::new()
        .usage(
            "demo",
            Usage::new()
                .panel()
                .sub("status", "Show the state", Usage::new())
                .sub(
                    "set",
                    "Write one value",
                    Usage::new()
                        .changes()
                        .arg(Arg::choice("kind", &["a", "b"]))
                        .arg(Arg::text("value").describe("The new value"))
                        .opt(Opt::flag("--project", "Write the project file").group("scope")),
                ),
        )
        .settings(
            Settings::file(
                "config",
                "ext/demo.json",
                Schema::object().prop("enabled", Schema::boolean().default(true)),
            )
            .project()
            .reload("/demo reload"),
        )
}

/// The JSON of `description`, leaked for the `'static` lifetime as `include_str!` gives it.
fn json(description: Description) -> &'static str {
    Box::leak(
        serde_json::to_string(&description)
            .unwrap()
            .into_boxed_str(),
    )
}

fn ext() -> Extension {
    Extension::new("demo")
        .tool(
            ToolSpec::new("demo_tool", "Does a thing").label("Demo"),
            |_: Value, _ctx: ToolCtx| async { Ok("done") },
        )
        .command("demo", "Manage the demo", |_args, _ctx| async { Ok(()) })
        .description(json(description()))
}

#[test]
fn the_document_lists_commands_tools_and_settings() {
    let doc = document(&ext());
    assert_eq!(doc["describeVersion"], 1);
    assert_eq!(doc["name"], "demo");
    assert_eq!(
        doc["tools"],
        json!([{ "name": "demo_tool", "label": "Demo", "description": "Does a thing" }])
    );
    let command = &doc["commands"][0];
    assert_eq!(command["name"], "demo");
    assert_eq!(command["usage"]["panel"], true);
    assert_eq!(
        command["usage"]["subcommands"][0],
        json!({ "name": "status", "description": "Show the state" })
    );
    let set = &command["usage"]["subcommands"][1];
    assert_eq!(set["changes"], true);
    assert_eq!(
        set["args"][0]["choices"],
        json!([{ "value": "a" }, { "value": "b" }])
    );
    assert_eq!(
        set["args"][1],
        json!({ "name": "value", "description": "The new value", "type": "text", "required": true })
    );
    assert_eq!(
        set["options"][0],
        json!({ "name": "--project", "description": "Write the project file", "group": "scope" })
    );
    assert_eq!(
        doc["settings"][0],
        json!({
            "id": "config",
            "title": "Settings",
            "location": { "kind": "file", "path": "ext/demo.json" },
            "scopes": ["global", "project"],
            "schema": { "type": "object", "properties": { "enabled": { "type": "boolean", "default": true } } },
            "reload": "/demo reload"
        })
    );
    check(&ext()).unwrap();
}

#[test]
fn a_setting_location_names_its_key() {
    let settings = Settings::setting("rules", "deferred", Schema::object()).title("Rules");
    assert_eq!(
        json!(settings.location),
        json!({ "kind": "setting", "key": "deferred" })
    );
    assert_eq!(settings.scopes, [crate::describe::Scope::Global]);
}

#[test]
fn usage_check_rejects_menus_that_cannot_be_built() {
    let text_first = Usage::new().arg(Arg::text("a")).arg(Arg::string("b"));
    assert_eq!(
        text_first.check().unwrap_err(),
        "text argument a must be the last"
    );
    let optional_first = Usage::new()
        .arg(Arg::string("a").optional())
        .arg(Arg::string("b"));
    assert_eq!(
        optional_first.check().unwrap_err(),
        "required argument b follows an optional one"
    );
    let twice = Usage::new()
        .sub("x", "", Usage::new())
        .sub("x", "", Usage::new());
    assert_eq!(twice.check().unwrap_err(), "subcommand x appears twice");
    let bad_option = Usage::new().sub("x", "", Usage::new().opt(Opt::flag("-p", "")));
    assert_eq!(
        bad_option.check().unwrap_err(),
        "x: option -p must start with --"
    );
}

#[test]
fn check_rejects_a_settings_schema_that_is_not_an_object() {
    let ext = Extension::new("bad").description(json(Description::new().settings(Settings::file(
        "c",
        "ext/bad.json",
        Schema::string(),
    ))));
    assert_eq!(
        check(&ext).unwrap_err(),
        "c: settings must be an object schema"
    );
}

#[test]
fn check_rejects_locations_hosts_will_not_write() {
    assert_eq!(
        location_problem(&Location::File {
            path: "ext/x.json".into()
        }),
        None
    );
    assert_eq!(
        location_problem(&Location::File {
            path: "ext/x/keys.json".into()
        }),
        None
    );
    for path in [
        "x.json",
        "ext/../auth.json",
        "/etc/x.json",
        "ext//x.json",
        "ext/x.txt",
    ] {
        assert_eq!(
            location_problem(&Location::File { path: path.into() }),
            Some(format!("file {path} is not a .json file under ext/"))
        );
    }
    let key = |key: &str| location_problem(&Location::Setting { key: key.into() });
    assert_eq!(key("deferred"), None);
    assert_eq!(
        key("packages").unwrap(),
        "setting key packages belongs to pi"
    );
    assert_eq!(key("a.b").unwrap(), "setting key a.b is not a plain name");
}

#[test]
fn a_usage_for_an_unregistered_command_is_left_out() {
    let ext = Extension::new("x").description(json(Description::new().usage("nope", Usage::new())));
    assert_eq!(ext.describe()["commands"], json!([]));
    assert!(
        check(&ext).is_ok(),
        "a command can be registered only in some configs"
    );
}

#[test]
fn an_extension_without_a_description_describes_its_registrations() {
    let ext = Extension::new("x").command("x", "Do x", |_args, _ctx| async { Ok(()) });
    let doc = ext.describe();
    assert_eq!(
        doc["commands"],
        json!([{ "name": "x", "description": "Do x", "completions": false }])
    );
    assert_eq!(doc["settings"], json!([]));
}

#[test]
fn descriptions_round_trip_through_json() {
    let back: Description = serde_json::from_str(json(description())).unwrap();
    assert_eq!(back, description());
    let bad = Extension::new("x").description("{ not json");
    assert!(check(&bad).unwrap_err().starts_with("invalid description:"));
}
