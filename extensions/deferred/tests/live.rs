mod common;

use common::{Fake, before, ctx};
use pi_ext_deferred::{extension, live};
use pi_ext_sdk::test_util::TestHost;
use serde_json::{Value, json};

fn with_session(cwd: &str, session: &str) -> Value {
    let mut ctx = ctx(cwd);
    ctx["sessionId"] = json!(session);
    ctx
}

async fn event(host: &mut TestHost, fake: &Fake, id: u64, name: &str, event: Value, ctx: Value) {
    let params = json!({ "name": name, "event": event, "ctx": ctx });
    host.drive(id, "event", params, |m, p| fake.answer(m, p))
        .await;
}

fn file(agent: &std::path::Path, session: &str) -> std::path::PathBuf {
    live::dir(agent).join(format!("{session}.json"))
}

/// The state file once the background writer has written one where `done` holds.
async fn state(agent: &std::path::Path, session: &str, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let text = std::fs::read_to_string(file(agent, session)).unwrap_or_default();
        if let Ok(doc) = serde_json::from_str::<Value>(&text) {
            if done(&doc) {
                return doc;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the state file of {session} was not written");
}

#[tokio::test]
async fn each_prompt_and_load_updates_the_session_state_file() {
    let agent = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cwd = work.path().display().to_string();
    let setting =
        json!({ "tools": { "mcp__*": "names", "bash": "off" }, "skills": { "docx": "user" } });
    let fake = Fake::new(
        setting,
        &[
            "read",
            "bash",
            "mcp__gh__issue",
            "mcp__gh__pr",
            "deferred_search",
        ],
    );
    let mut host = TestHost::start(extension()).agent_dir(agent.path().display().to_string());
    host.initialize().await;
    let ctx = with_session(&cwd, "s-1");
    event(
        &mut host,
        &fake,
        1,
        "session_start",
        json!({ "type": "session_start", "reason": "startup" }),
        ctx.clone(),
    )
    .await;
    // Before a prompt there is nothing to show, so a session that never prompts writes nothing.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!file(agent.path(), "s-1").exists());

    event(
        &mut host,
        &fake,
        2,
        "before_agent_start",
        before(&cwd),
        ctx.clone(),
    )
    .await;
    let doc = state(agent.path(), "s-1", |_| true).await;
    assert_eq!(doc["version"], 1);
    assert_eq!(doc["cwd"], cwd);
    assert_eq!(doc["sessionId"], "s-1");
    assert_eq!(doc["prompted"], true);
    let items: Vec<(&str, &str, &str)> = doc["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap(),
                i["name"].as_str().unwrap(),
                i["mode"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            ("tools", "mcp__gh__issue", "names"),
            ("tools", "mcp__gh__pr", "names")
        ]
    );
    assert_eq!(doc["off"][0]["name"], "bash");
    assert_eq!(
        doc["user"][0],
        json!({ "kind": "skills", "name": "docx", "tokens": doc["user"][0]["tokens"] })
    );
    assert!(doc["tokensKeptOut"].as_u64().unwrap() > 0);
    assert!(doc["updatedAt"].as_u64().unwrap() > 0);
    assert_eq!(doc["loaded"], json!([]));

    let params = json!({ "toolCallId": "c3", "name": "deferred_search", "params": { "query": "select:mcp__gh__pr" }, "ctx": ctx });
    host.drive(3, "tool.execute", params, |m, p| fake.answer(m, p))
        .await;
    let doc = state(agent.path(), "s-1", |doc| doc["loaded"] != json!([])).await;
    assert_eq!(doc["loaded"], json!(["mcp__gh__pr"]));
    assert_eq!(doc["items"].as_array().unwrap().len(), 1);
    host.finish().await.unwrap();
}

#[tokio::test]
async fn a_session_without_an_id_writes_nothing() {
    let agent = tempfile::tempdir().unwrap();
    let fake = Fake::new(json!({ "tools": { "bash": "off" } }), &["read", "bash"]);
    let mut host = TestHost::start(extension()).agent_dir(agent.path().display().to_string());
    host.initialize().await;
    event(
        &mut host,
        &fake,
        1,
        "session_start",
        json!({ "type": "session_start" }),
        ctx("/work"),
    )
    .await;
    event(
        &mut host,
        &fake,
        2,
        "before_agent_start",
        before("/work"),
        ctx("/work"),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!live::dir(agent.path()).exists());
    host.finish().await.unwrap();
}
