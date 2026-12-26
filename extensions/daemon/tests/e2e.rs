//! The daemon with the real pi (`PI_BIN`) and the mock model: the bridge reports the agent, also a
//! run that began before it connected, `send` reaches pi through it, and the proxy serves RPC. The
//! tests skip without a pi binary.

#![cfg(unix)]

mod common;

use common::{Daemon, binary};
use pi_ext_e2e::{MockProvider, Turn, pi_bin_or_skip};
use serde_json::{Value, json};

/// A daemon whose pi uses the mock model and loads this extension from a package.
fn daemon_with_pi(provider: &MockProvider) -> Option<Daemon> {
    let pi = pi_bin_or_skip()?;
    let daemon = Daemon::new(json!({"piBin": pi}));
    let pkg = daemon.path("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    let native = json!({"command": binary(), "args": ["daemon"], "env": {}});
    std::fs::write(
        pkg.join("package.json"),
        json!({"name": "e2e", "pi": {"native": [native]}}).to_string(),
    )
    .unwrap();
    let models = json!({"providers": {"mock": {"baseUrl": provider.url(), "api": "openai-completions", "apiKey": "e2e-key",
        "models": [{"id": "mock-model", "contextWindow": 100000, "maxTokens": 4000}]}}});
    std::fs::write(daemon.agent.join("models.json"), models.to_string()).unwrap();
    let settings =
        json!({"defaultProvider": "mock", "defaultModel": "mock-model", "packages": [pkg]});
    std::fs::write(daemon.agent.join("settings.json"), settings.to_string()).unwrap();
    Some(daemon)
}

fn bridged(session: &Value) -> bool {
    session["bridge"] == true
        && session["state"] == "idle"
        && session["status"]["piVersion"].is_string()
}

#[test]
fn a_terminal_session_reports_through_the_bridge_and_takes_prompts() {
    let provider = MockProvider::start(vec![Turn::text("all done")]).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    daemon.agents(&["new", "-d", "-n", "e2e"]);
    let session = daemon.wait_for("e2e", "the bridge reported", bridged);
    assert_eq!(session["status"]["model"], "mock/mock-model");
    assert!(session["piSessionFile"].is_string(), "{session:#}");

    let out = daemon.run(&["agents", "send", "e2e", "say done", "--wait"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let session = daemon.wait_for("e2e", "the reply arrived", |s| {
        s["status"]["lastText"] == "all done"
    });
    assert_eq!(session["status"]["lastPrompt"], "say done");
    assert_eq!(session["state"], "idle");
    assert_eq!(provider.requests().len(), 1);

    let tail = daemon.agents(&["logs", "e2e"]);
    assert!(
        tail.contains("say done") && tail.contains("all done"),
        "{tail}"
    );
}

#[test]
fn a_task_from_the_command_line_ends_as_done_and_goes_on_after_a_stop() {
    let turns = vec![Turn::text("first answer"), Turn::text("second answer")];
    let provider = MockProvider::start(turns).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    daemon.agents(&["bg", "--bg", "--", "check the build"]);
    let said = |text: &'static str| {
        move |s: &Value| s["attention"] == "done" && s["status"]["lastText"] == text
    };
    daemon.wait_for("check-build", "the first run ended", said("first answer"));
    daemon.agents(&["stop", "check-build"]);
    daemon.agents(&["send", "check-build", "go on"]);
    let session = daemon.wait_for("check-build", "the second run", said("second answer"));
    assert_eq!(session["status"]["lastPrompt"], "go on");
    let messages = provider.requests()[1]["messages"].to_string();
    assert!(
        messages.contains("first answer"),
        "one conversation: {messages}"
    );
}

#[test]
fn the_proxy_serves_rpc_from_a_pi_in_the_daemon() {
    let provider = MockProvider::start(Vec::new()).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
    pipe.send(r#"{"id":"state-1","type":"get_state"}"#);
    let response = (0..50)
        .map(|_| pipe.line())
        .find(|line| line.contains("\"state-1\""))
        .expect("a response to get_state");
    let response: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(response["success"], true, "{response}");
    let name = daemon.sessions()[0]["name"].as_str().unwrap().to_owned();
    let session = daemon.wait_for(&name, "the bridge reported", bridged);
    assert_eq!(session["kind"], "rpc");
    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");
    daemon.wait_for(&name, "stopped after the client left", |s| {
        s["state"] == "stopped"
    });
}
