use pi_ext_sdk::schema;
use serde_json::json;

use crate::Config;

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}

#[test]
fn describes_registered_commands_and_global_settings() {
    let ext = crate::bridge::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    let commands = doc["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0]["name"], "daemon");
    assert_eq!(commands[0]["usage"]["panel"], true);
    assert_eq!(commands[1]["name"], "background");
    assert_eq!(commands[1]["usage"]["args"][0]["name"], "task");
    let file = &doc["settings"][0];
    assert_eq!(file["location"]["path"], "ext/daemon.json");
    assert_eq!(file["scopes"], json!(["global"]));
    let schema = &file["schema"];
    let sample = schema::sample(schema).unwrap();
    let config: Config = serde_json::from_value(sample).unwrap();
    config.validate().unwrap();
    let defaults = json!(Config::default());
    assert!(schema::validate(schema, &defaults).is_empty());
    for (key, value) in defaults.as_object().unwrap() {
        let property = &schema["properties"][key];
        assert!(property.is_object(), "{key}");
        if !value.is_object() {
            assert_eq!(&property["default"], value, "{key}");
        }
    }
}

#[test]
fn rejects_invalid_daemon_settings() {
    let schema = super::settings().into_value();
    for invalid in [
        json!({"launcher": "unknown"}),
        json!({"detachKey": "ctrl+c"}),
        json!({"idleStopMinutes": -1}),
        json!({"hooks": [{"command": []}]}),
        json!({"notify": {"terminal": "invalid"}}),
    ] {
        assert!(!schema::validate(&schema, &invalid).is_empty(), "{invalid}");
        assert!(!serde_json::from_value::<Config>(invalid).is_ok_and(|c| c.validate().is_ok()));
    }
}
