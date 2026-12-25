use serde_json::json;

use super::{Config, Launcher, Restart, SizePolicy, read_value, set_path, write_value};

#[test]
fn set_path_parses_json_and_keeps_other_text_as_strings() {
    let mut root = json!({"notify": {"desktop": false}, "custom": 1});
    set_path(&mut root, "idleExitMinutes", "30").unwrap();
    set_path(&mut root, "notify.desktop", "true").unwrap();
    set_path(&mut root, "launcher", "detach").unwrap();
    set_path(&mut root, "defaultArgs", r#"["--model", "m"]"#).unwrap();
    assert_eq!(
        root,
        json!({
            "notify": {"desktop": true},
            "custom": 1,
            "idleExitMinutes": 30,
            "launcher": "detach",
            "defaultArgs": ["--model", "m"],
        })
    );
    set_path(&mut root, "notify.desktop", "").unwrap();
    assert_eq!(root["notify"], json!({}));
    assert!(set_path(&mut root, "..", "1").is_err());
}

#[test]
fn written_settings_are_checked_and_keep_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ext").join("daemon.json");
    assert_eq!(read_value(&path).unwrap(), json!({}));
    let value = json!({"future": {"x": 1}, "restart": "on-failure", "sizePolicy": "smallest"});
    let config = write_value(&path, &value).unwrap();
    assert_eq!(config.restart, Restart::OnFailure);
    assert_eq!(config.size_policy, SizePolicy::Smallest);
    assert_eq!(read_value(&path).unwrap(), value);
    let (loaded, warning) = Config::load(&path);
    assert_eq!((loaded.launcher, warning), (Launcher::Auto, None));

    let bad_key = json!({"detachKey": "ctrl+c"});
    assert!(
        write_value(&path, &bad_key)
            .unwrap_err()
            .contains("detachKey")
    );
    let bad_hook = json!({"hooks": [{"command": []}]});
    assert!(write_value(&path, &bad_hook).is_err());
    assert!(write_value(&path, &json!({"launcher": "cron"})).is_err());
    assert_eq!(
        read_value(&path).unwrap(),
        value,
        "a rejected value is not written"
    );
}

#[test]
fn an_invalid_file_warns_and_uses_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("daemon.json");
    std::fs::write(&path, "{ not json").unwrap();
    let (config, warning) = Config::load(&path);
    assert_eq!(
        config.idle_exit_minutes,
        Config::default().idle_exit_minutes
    );
    assert!(warning.unwrap().contains("daemon.json"));
    std::fs::write(&path, r#"{"detachKey": "ctrl+m"}"#).unwrap();
    assert!(Config::load(&path).1.unwrap().contains("detachKey"));
}
