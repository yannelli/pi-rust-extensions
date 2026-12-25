//! The daemon with a scripted pi: sessions that outlive their client, stop and revive, `run`
//! for RPC and ACP clients, and the daemon's restart.

#![cfg(unix)]

mod common;

use common::{Daemon, eventually, lines};
use serde_json::json;

fn live(session: &serde_json::Value) -> bool {
    matches!(
        session["state"].as_str(),
        Some("starting" | "idle" | "working" | "asking")
    )
}

#[test]
fn a_session_runs_detached_stops_and_comes_back_with_its_conversation() {
    let daemon = Daemon::new(json!({}));
    let events = daemon.spawn_events(&["session.created"]);
    let out = daemon.ok(&["new", "-d", "-n", "one", "--", "--flag"]);
    assert!(out.contains("started one"), "{out}");
    let created = events.line();
    assert!(
        created.contains("\"topic\":\"session.created\""),
        "{created}"
    );

    let args = daemon.path("args");
    let first = eventually("pi started", || lines(&args).first().cloned()).unwrap();
    let id = first
        .strip_prefix("--session-id ")
        .and_then(|rest| rest.strip_suffix(" --flag"))
        .unwrap_or_else(|| panic!("{first}"))
        .to_owned();
    let session = daemon.wait_for("one", "running", live);
    assert_eq!(
        (session["kind"].as_str(), session["piSessionId"].as_str()),
        (Some("pty"), Some(id.as_str()))
    );

    daemon.ok(&["send", "one", "hello there", "--keys"]);
    let input = daemon.path("input");
    eventually("pi read the keys", || {
        lines(&input)
            .contains(&"hello there".to_owned())
            .then_some(())
    })
    .expect("the typed line reached pi");

    daemon.ok(&["stop", "one"]);
    let stopped = daemon.wait_for("one", "stopped", |s| s["state"] == "stopped");
    assert_eq!(stopped["exitReason"], "stopped");
    assert!(stopped["pid"].is_null());

    daemon.ok(&["revive", "one", "-d"]);
    daemon.wait_for("one", "running again", live);
    let second = eventually("pi started again", || lines(&args).get(1).cloned()).unwrap();
    assert_eq!(
        second,
        format!("--session-id {id} --flag"),
        "the revive opens the same conversation"
    );

    daemon.ok(&["rename", "one", "two"]);
    daemon.ok(&["rm", "-f", "two"]);
    assert!(daemon.sessions().is_empty());
}

#[test]
fn restart_brings_back_the_sessions_that_ran() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["new", "-d", "-n", "keep"]);
    daemon.ok(&["new", "-d", "-n", "ended"]);
    let before = daemon.wait_for("keep", "running", live)["pid"].clone();
    daemon.wait_for("ended", "running", live);
    daemon.ok(&["stop", "ended"]);
    daemon.wait_for("ended", "stopped", |s| s["state"] == "stopped");
    let out = daemon.ok(&["restart"]);
    assert!(out.contains("revived 1 of 1"), "{out}");
    let after = daemon.wait_for("keep", "running after the restart", live);
    assert_ne!(after["pid"], before);
    assert_eq!(daemon.session("ended").unwrap()["state"], "stopped");
}

#[test]
fn run_pipes_stdio_and_an_unnamed_session_stops_when_its_client_left() {
    let daemon = Daemon::new(json!({}));
    let mut pipe = daemon.spawn_run(&["--mode", "rpc", "--model", "m"]);
    pipe.send(r#"{"type":"get_state"}"#);
    assert_eq!(pipe.line(), r#"echo:{"type":"get_state"}"#);
    let args = lines(&daemon.path("args"));
    assert!(args[0].starts_with("--mode rpc --session-id "), "{args:?}");
    assert!(args[0].ends_with(" --model m"), "{args:?}");

    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");
    let name = daemon.sessions()[0]["name"].as_str().unwrap().to_owned();
    let ended = daemon.wait_for(&name, "stopped", |s| s["state"] == "stopped");
    assert_eq!(ended["exitReason"], "stopped after its connection closed");
    assert_eq!(ended["transient"], true);
}

#[test]
fn a_named_run_reconnects_and_the_newest_connection_takes_over() {
    let daemon = Daemon::new(json!({}));
    let mut first = daemon.spawn_run(&["--daemon-name", "editor", "--mode", "acp"]);
    first.send("a");
    assert_eq!(first.line(), "echo:a");
    let pid = daemon.wait_for("editor", "attached", |s| {
        s["clients"].as_array().is_some_and(|c| c.len() == 1)
    })["pid"]
        .clone();

    let mut second = daemon.spawn_run(&["--daemon-name", "editor", "--mode", "acp"]);
    second.send("b");
    assert_eq!(second.line(), "echo:b");
    let (code, stderr) = first.wait();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("another connection took over"), "{stderr}");

    let (code, _) = second.finish();
    assert_eq!(code, Some(0));
    let session = daemon.wait_for("editor", "no client", |s| {
        s["clients"].as_array().is_some_and(|c| c.is_empty())
    });
    assert_eq!(session["pid"], pid, "one pi served both connections");
    assert!(live(&session), "a named session keeps running");
    assert_eq!(lines(&daemon.path("args")).len(), 1);

    let mut wrong = daemon.spawn_run(&["--daemon-name", "editor", "--mode", "rpc"]);
    let (code, stderr) = wrong.wait();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("acp mode, not rpc"), "{stderr}");
}

#[test]
fn an_unnamed_run_reconnects_to_the_pi_of_its_conversation() {
    let daemon = Daemon::new(json!({}));
    let id = "11111111-2222-4333-8444-555555555555";
    let mut first = daemon.spawn_run(&["--mode", "rpc", "--session-id", id]);
    first.send("one");
    assert_eq!(first.line(), "echo:one");
    let mut second = daemon.spawn_run(&["--mode", "rpc", "--session-id", id]);
    second.send("two");
    assert_eq!(second.line(), "echo:two");
    assert_eq!(first.wait().0, Some(1));
    assert_eq!(
        daemon.sessions().len(),
        1,
        "no second pi on the same session"
    );
    assert_eq!(lines(&daemon.path("input")), ["one", "two"]);
}

#[test]
fn the_cli_reports_bad_input_plainly() {
    let daemon = Daemon::new(json!({}));
    let out = daemon.run(&["run", "--model", "m"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--mode rpc or --mode acp"));
    let out = daemon.run(&["a", "nothing-here"]);
    assert!(!out.status.success());
    let out = daemon.run(&["config", "set", "detachKey", "ctrl+c"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pi needs"));
    daemon.ok(&["config", "set", "keepEnded", "5"]);
    assert_eq!(daemon.ok(&["config", "get", "keepEnded"]).trim(), "5");
}
