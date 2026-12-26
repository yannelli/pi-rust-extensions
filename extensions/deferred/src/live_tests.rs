use std::time::{Duration, SystemTime};

use serde_json::json;

use super::*;
use crate::catalog::{Body, Item};
use crate::config::Mode;

#[test]
fn the_document_counts_what_the_plan_kept_out() {
    let mut session = Session {
        plan: Some(Plan {
            items: vec![Item {
                kind: Kind::Tool,
                name: "mcp__gh__pr".into(),
                description: String::new(),
                mode: Mode::Deferred,
                tokens: 120,
                body: Body::Tool,
            }],
            off: vec![(Kind::Tool, "bash".into(), 30)],
            user: vec![(Kind::Skill, "deploy".into(), 7)],
            auto: true,
            ..Plan::default()
        }),
        ..Session::default()
    };
    session.loaded.insert("mcp__gh__issue".into());
    let snapshot = Snapshot::of(&session).unwrap();
    let doc = document(&snapshot, "s", Path::new("/w"));
    assert_eq!(doc["tokensKeptOut"], 157);
    assert_eq!(doc["auto"], true);
    assert_eq!(
        doc["items"],
        json!([{ "kind": "tools", "name": "mcp__gh__pr", "mode": "deferred", "tokens": 120 }])
    );
    assert_eq!(
        doc["off"],
        json!([{ "kind": "tools", "name": "bash", "tokens": 30 }])
    );
    assert_eq!(
        doc["user"],
        json!([{ "kind": "skills", "name": "deploy", "tokens": 7 }])
    );
    assert_eq!(doc["loaded"], json!(["mcp__gh__issue"]));
    assert!(
        Snapshot::of(&Session::default()).is_none(),
        "nothing before a prompt"
    );
}

#[test]
fn prune_removes_only_files_idle_for_two_weeks() {
    let agent = tempfile::tempdir().unwrap();
    let dir = dir(agent.path());
    std::fs::create_dir_all(&dir).unwrap();
    let (old, fresh) = (dir.join("old.json"), dir.join("fresh.json"));
    std::fs::write(&old, "{}").unwrap();
    std::fs::write(&fresh, "{}").unwrap();
    let stale = SystemTime::now() - Duration::from_secs(15 * 24 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    prune_daily(&dir);
    assert!(!old.exists());
    assert!(fresh.exists());
    assert!(dir.join(".pruned").exists());
    // Within a day of the last run, nothing is removed.
    std::fs::write(&old, "{}").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    prune_daily(&dir);
    assert!(old.exists());
}
