//! The features around a run through the protocol: queueing, steering, resuming, the handoff to
//! the background, verification gates, structured output, scope and resolution, nesting limits,
//! RPC, schedules, mentions, and workflows.

#![cfg(unix)]

mod common;

use std::path::Path;
use std::time::Duration;

use common::{TestHost, ctx, dirs, scripted_events};
use serde_json::{Value, json};

fn execute(params: Value, cwd: &Path) -> Value {
    json!({ "toolCallId": "call-1", "name": "subagent", "params": params, "ctx": ctx(cwd) })
}

fn configure(agent: &Path, keys: Value) {
    let file = agent.join("ext/subagents.json");
    let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for (key, value) in keys.as_object().unwrap() {
        config[key] = value.clone();
    }
    std::fs::write(file, config.to_string()).unwrap();
}

fn text_of(response: &Value) -> String {
    response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The first `method` message whose params pass `hit`, among those seen and those to come.
async fn seen_or_next(host: &mut TestHost, method: &str, hit: impl Fn(&Value) -> bool) -> Value {
    if let Some(found) = host.seen_of(method).into_iter().find(|p| hit(p)) {
        return found;
    }
    loop {
        let params = host.until_method(method).await;
        if hit(&params) {
            return params;
        }
    }
}

/// The args of the fake pi, one entry per line it wrote; multi-line args span several.
fn arg_text(fake: &Path) -> String {
    std::fs::read_to_string(fake.join("args")).unwrap_or_default()
}

async fn call(host: &mut TestHost, id: u64, params: Value, cwd: &Path) -> Value {
    host.request(id, "tool.execute", execute(params, cwd)).await;
    host.until_response(id).await
}

fn args_of(fake: &Path) -> Vec<String> {
    std::fs::read_to_string(fake.join("args"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

#[tokio::test]
async fn case_insensitive_agents_fuzzy_models_and_the_scope() {
    let d = dirs(&scripted_events("ok"), 0);
    configure(&d.agent, json!({ "modelScope": ["anthropic/*"] }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let models = json!([
        { "provider": "anthropic", "id": "claude-sonnet-4", "name": "Sonnet 4" },
        { "provider": "anthropic", "id": "claude-sonnet-4-5", "name": "Sonnet 4.5", "contextWindow": 200000 },
        { "provider": "openai", "id": "gpt-5", "name": "GPT-5" }
    ]);
    host.answer("pi.call", models.clone());
    let response = call(
        &mut host,
        1,
        json!({ "agent": "EXPLORE", "task": "Find main", "model": "sonnet:low" }),
        &d.cwd,
    )
    .await;
    let text = text_of(&response);
    assert!(
        text.contains("[model \"sonnet\" matched anthropic/claude-sonnet-4-5]"),
        "{text}"
    );
    let args = args_of(&d.fake);
    assert_eq!(flag(&args, "--model"), Some("anthropic/claude-sonnet-4-5"));
    assert_eq!(flag(&args, "--thinking"), Some("low"));
    let response = call(
        &mut host,
        2,
        json!({ "agent": "explore", "task": "x", "model": "gpt-5" }),
        &d.cwd,
    )
    .await;
    assert_eq!(response["result"]["isError"], true);
    assert!(
        text_of(&response).contains("outside the model scope"),
        "{}",
        text_of(&response)
    );
    host.finish().await;
}

#[tokio::test]
async fn unavailable_pins_are_listed_and_identify_the_failing_task() {
    let d = dirs(&scripted_events("ok"), 0);
    let agents = d.agent.join("ext/subagents/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("explore.md"),
        "---\nname: explore\nmodel: mock/missing\n---\n",
    )
    .unwrap();
    std::fs::write(
        agents.join("advisor.md"),
        "---\nname: advisor\nmodel: parent:high\n---\n",
    )
    .unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.answer("pi.call", json!([{"provider":"mock","id":"parent-model"}]));
    let listed = call(&mut host, 1, json!({"action":"list"}), &d.cwd).await;
    let text = text_of(&listed);
    assert!(text.contains("mock/missing (unavailable)"), "{text}");
    assert_eq!(text.matches("(unavailable)").count(), 1, "{text}");
    let agents = listed["result"]["details"]["agents"].as_array().unwrap();
    let explore = agents.iter().find(|a| a["name"] == "explore").unwrap();
    assert!(
        explore["modelError"]
            .as_str()
            .unwrap()
            .contains("mock/missing")
    );
    let mut params = json!({"tasks":[{"agent":"general-purpose","task":"first"},{"agent":"explore","task":"second"}]});
    let failed = call(&mut host, 2, params.clone(), &d.cwd).await;
    assert_eq!(failed["result"]["isError"], true);
    let error = text_of(&failed);
    assert!(
        error.contains("Task 2 (explore)") && error.contains("mock/missing"),
        "{error}"
    );
    assert!(!d.fake.join("args").exists());
    params["tasks"][1]["model"] = json!("mock/parent-model");
    let retried = call(&mut host, 3, params, &d.cwd).await;
    let runs = retried["result"]["details"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|r| r["status"] == "completed"), "{retried}");
    host.finish().await;
}

#[tokio::test]
async fn foreground_pool_queues_runs_beyond_the_limit() {
    let d = dirs(&scripted_events("ok"), 1);
    configure(&d.agent, json!({ "maxForeground": 1 }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let tasks = json!([{ "task": "one" }, { "task": "two" }]);
    host.request(
        1,
        "tool.execute",
        execute(json!({ "tasks": tasks }), &d.cwd),
    )
    .await;
    let update = host.until_method("tool.update").await;
    let text = update["partial"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        text.contains("queued"),
        "the second run waits for the first: {text}"
    );
    let response = host.until_response(1).await;
    let runs = response["result"]["details"]["runs"]
        .as_array()
        .unwrap()
        .clone();
    assert!(runs.iter().all(|r| r["status"] == "completed"), "{runs:?}");
    host.finish().await;
}

#[tokio::test]
async fn resume_passes_message_to_the_child_and_rejects_conflicting_text() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let first = call(
        &mut host,
        1,
        json!({"agent":"general-purpose","task":"Remember kestrel"}),
        &d.cwd,
    )
    .await;
    let id = &first["result"]["details"]["id"];
    let message = "What codeword were you asked to remember?";
    let resumed = call(
        &mut host,
        2,
        json!({"action":"resume","id":id,"message":message}),
        &d.cwd,
    )
    .await;
    assert_eq!(
        resumed["result"]["details"]["runs"][0]["resumedFrom"], *id,
        "{resumed}"
    );
    assert_eq!(args_of(&d.fake).last().map(String::as_str), Some(message));
    for params in [
        json!({"action":"resume","id":id,"task":"one","message":"two"}),
        json!({"action":"resume","task":"new task"}),
        json!({"action":"resume","id":id,"message":"one","tasks":[{"task":"two"}]}),
    ] {
        let response = call(&mut host, 3, params, &d.cwd).await;
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
    call(&mut host, 4, json!({"action":"resume","id":id}), &d.cwd).await;
    assert_eq!(
        args_of(&d.fake).last().map(String::as_str),
        Some("Continue.")
    );
    host.finish().await;
}

#[tokio::test]
async fn steer_reaches_a_running_run_and_resume_continues_its_session() {
    let d = dirs(&scripted_events("first answer"), 2);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let started = call(
        &mut host,
        1,
        json!({ "agent": "build", "task": "Fix it", "handle": "fixer", "async": true }),
        &d.cwd,
    )
    .await;
    let id = started["result"]["details"]["asyncId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text_of(&started).contains("(@fixer)"),
        "{}",
        text_of(&started)
    );
    let steered = call(
        &mut host,
        2,
        json!({ "action": "steer", "id": "@FIXER", "message": "Use the new API" }),
        &d.cwd,
    )
    .await;
    assert!(
        text_of(&steered).starts_with("Sent to fixer"),
        "{}",
        text_of(&steered)
    );
    let mailbox = d.agent.join("ext/subagents/mailbox").join(&id);
    let letters: Vec<_> = std::fs::read_dir(&mailbox).unwrap().flatten().collect();
    assert_eq!(letters.len(), 1);
    let letter: Value = serde_json::from_slice(&std::fs::read(letters[0].path()).unwrap()).unwrap();
    assert_eq!(letter["kind"], "steer");
    assert_eq!(letter["text"], "Use the new API");
    host.until_method("session.sendMessage").await;
    let early = call(
        &mut host,
        3,
        json!({ "action": "steer", "id": id, "message": "x" }),
        &d.cwd,
    )
    .await;
    assert!(
        text_of(&early).contains("use action resume"),
        "{}",
        text_of(&early)
    );
    let resumed = call(
        &mut host,
        4,
        json!({ "action": "resume", "id": "fixer", "task": "Now add tests" }),
        &d.cwd,
    )
    .await;
    // Paseo shows a child for a foreground resume from the single-run fields.
    let top = &resumed["result"]["details"];
    let resumed_id = top["runs"][0]["id"].as_str().unwrap();
    assert_eq!(
        (
            top["id"].as_str(),
            top["name"].as_str(),
            top["status"].as_str()
        ),
        (Some(resumed_id), Some("build"), Some("completed")),
        "{top}"
    );
    assert!(
        top["sessionFile"]
            .as_str()
            .is_some_and(|f| f.ends_with(".jsonl")),
        "{top}"
    );
    assert_eq!(top["runs"][0]["toolCallId"], "call-1");
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(
            d.agent
                .join("ext/subagents/runs")
                .join(resumed_id)
                .join("state.json"),
        )
        .expect("the state file is written when the run ends"),
    )
    .unwrap();
    assert_eq!(state["status"], "completed", "{state}");
    let details = &resumed["result"]["details"]["runs"][0];
    assert_eq!(details["resumedFrom"], id.as_str());
    assert_eq!(details["handle"], "fixer");
    let args = args_of(&d.fake);
    let session = d
        .agent
        .join("ext/subagents/runs")
        .join(&id)
        .join("session.jsonl");
    assert_eq!(
        flag(&args, "--session"),
        Some(session.to_str().unwrap()),
        "the resumed run continues the first session"
    );
    assert_eq!(args.last().map(String::as_str), Some("Now add tests"));
    let output = call(
        &mut host,
        5,
        json!({ "action": "output", "id": "fixer", "limit": 5 }),
        &d.cwd,
    )
    .await;
    assert!(
        text_of(&output).starts_with("first"),
        "{}",
        text_of(&output)
    );
    assert!(
        text_of(&output).contains("continue with offset 5"),
        "{}",
        text_of(&output)
    );
    host.finish().await;
}

#[tokio::test]
async fn a_foreground_run_moves_to_the_background() {
    let d = dirs(&scripted_events("done later"), 2);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.request(
        1,
        "tool.execute",
        execute(json!({ "agent": "build", "task": "Long work" }), &d.cwd),
    )
    .await;
    host.until_method("tool.update").await;
    host.request(
        2,
        "tool.execute",
        execute(json!({ "action": "background" }), &d.cwd),
    )
    .await;
    let moved = host.until_response(2).await;
    assert!(
        text_of(&moved).starts_with("Moved sa"),
        "{}",
        text_of(&moved)
    );
    let first = host.until_response(1).await;
    assert!(
        text_of(&first).starts_with("The user moved"),
        "{}",
        text_of(&first)
    );
    assert_eq!(first["result"]["isError"], Value::Null);
    let details = &first["result"]["details"];
    assert_eq!(
        details["results"],
        json!([]),
        "a moved call reports like an async call: {details}"
    );
    let dir = details["asyncDir"].as_str().unwrap().to_owned();
    assert!(std::path::Path::new(&dir).join("status.json").is_file());
    let notice = host.until_method("session.sendMessage").await;
    assert_eq!(notice["customType"], "subagent-notify");
    assert!(notice["content"].as_str().unwrap().contains("done later"));
    assert_eq!(
        notice_dirs(&notice).1,
        [dir],
        "Paseo matches the notice by this directory"
    );
    host.finish().await;
}

#[tokio::test]
async fn verification_failures_send_the_agent_back_and_schemas_are_checked() {
    let d = dirs(&scripted_events("fixed"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let marker = d.cwd.join("passes");
    let command = format!(
        "test -f {} || {{ touch {}; echo not yet; exit 1; }}",
        marker.display(),
        marker.display()
    );
    let response = call(
        &mut host,
        1,
        json!({ "agent": "build", "task": "Fix", "verify": command }),
        &d.cwd,
    )
    .await;
    let run = &response["result"]["details"]["runs"][0];
    assert_eq!(run["status"], "completed", "{run}");
    assert_eq!(run["verify"]["passed"], true);
    assert_eq!(run["verify"]["attempts"], 2);
    let text = arg_text(&d.fake);
    assert!(
        text.contains("failed with exit code 1") && text.contains("not yet"),
        "the follow-up names the failure: {text}"
    );
    let schema = json!({ "type": "object", "required": ["files"] });
    call(
        &mut host,
        2,
        json!({ "agent": "explore", "task": "List", "schema": schema }),
        &d.cwd,
    )
    .await;
    let args = args_of(&d.fake);
    let file = flag(&args, "--output-schema").expect("the schema goes to the child");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(written, schema);
    let bad = call(
        &mut host,
        3,
        json!({ "agent": "explore", "task": "List", "schema": { "type": "nonsense" } }),
        &d.cwd,
    )
    .await;
    assert_eq!(bad["result"]["isError"], true);
    host.finish().await;
}

#[tokio::test]
async fn turn_limits_add_grace_turns_and_profiles_pass_their_options() {
    let d = dirs(&scripted_events("ok"), 0);
    configure(
        &d.agent,
        json!({ "defaultMaxTurns": 6, "graceTurns": 3, "cacheRetention": "long" }),
    );
    let agents = d.agent.join("ext/subagents/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("lean.md"),
        "---\nname: lean\ndescription: Lean.\ncolor: \"#22aa88\"\ntools: read\nextensions: false\nmcp: false\nmaxCost: 0.25\nmemory: user\nskills: [style]\n---\nBe brief.",
    )
    .unwrap();
    std::fs::create_dir_all(d.agent.join("skills/style")).unwrap();
    std::fs::write(
        d.agent.join("skills/style/SKILL.md"),
        "---\nname: style\n---\nUse tabs.",
    )
    .unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    call(
        &mut host,
        1,
        json!({ "agent": "Lean", "task": "Look" }),
        &d.cwd,
    )
    .await;
    let args = args_of(&d.fake);
    assert_eq!(
        flag(&args, "--max-turns"),
        Some("9"),
        "6 turns and 3 grace turns"
    );
    assert_eq!(flag(&args, "--max-cost"), Some("0.25"));
    assert!(
        args.contains(&"--no-extensions".into()) && args.contains(&"--no-mcp".into()),
        "{args:?}"
    );
    assert_eq!(flag(&args, "--append-system-prompt"), Some("Be brief."));
    let prompt = arg_text(&d.fake);
    assert!(
        prompt.contains("### Skill: style") && prompt.contains("Use tabs."),
        "{prompt}"
    );
    assert!(
        prompt.contains("read-only for you"),
        "an agent without write tools reads its memory: {prompt}"
    );
    let env = std::fs::read_to_string(d.fake.join("env")).unwrap();
    assert!(env.contains("PI_CACHE_RETENTION=long"), "{env}");
    assert!(env.contains("PI_SUBAGENT_DEPTH=1"), "{env}");
    host.finish().await;
}

#[tokio::test]
async fn delegation_is_opt_in_and_main_spawn_can_be_blocked() {
    let d = dirs(&scripted_events("ok"), 0);
    let agents = d.agent.join("ext/subagents/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("lead.md"), "---\nname: lead\ndescription: Leads.\ntools: read, bash\nallowedAgents: [explore]\n---\nLead.").unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    call(
        &mut host,
        1,
        json!({ "agent": "lead", "task": "Plan" }),
        &d.cwd,
    )
    .await;
    let args = args_of(&d.fake);
    assert_eq!(
        flag(&args, "--tools"),
        Some("read,bash,subagent"),
        "{args:?}"
    );
    let env = std::fs::read_to_string(d.fake.join("env")).unwrap();
    assert!(
        env.contains("PI_SUBAGENT_ALLOWED=explore") && env.contains("PI_SUBAGENT_MAX_CHILDREN=10"),
        "{env}"
    );
    assert!(arg_text(&d.fake).contains("## Delegation"));
    call(
        &mut host,
        2,
        json!({ "agent": "explore", "task": "Find" }),
        &d.cwd,
    )
    .await;
    assert_eq!(flag(&args_of(&d.fake), "--exclude-tools"), None);
    assert!(
        !flag(&args_of(&d.fake), "--tools")
            .unwrap()
            .contains("subagent"),
        "explore does not delegate"
    );
    configure(&d.agent, json!({ "blockMainSpawn": true }));
    let blocked = call(
        &mut host,
        3,
        json!({ "agent": "explore", "task": "Find" }),
        &d.cwd,
    )
    .await;
    assert_eq!(blocked["result"]["isError"], true);
    assert!(
        text_of(&blocked).contains("blockMainSpawn"),
        "{}",
        text_of(&blocked)
    );
    host.finish().await;
}

#[tokio::test]
async fn rpc_spawns_lists_and_rejects_other_versions() {
    let d = dirs(&scripted_events("via rpc"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.request(1, "event", json!({ "name": "session_start", "event": { "type": "session_start" }, "ctx": ctx(&d.cwd) })).await;
    seen_or_next(&mut host, "events.subscribe", |p| {
        p["channel"] == "subagents:rpc"
    })
    .await;
    let deliver = |data: Value| json!({ "channel": "subagents:rpc", "data": data });
    host.notify(
        "events.message",
        deliver(json!({ "v": 2, "id": "a", "method": "version" })),
    )
    .await;
    let reply = seen_or_next(&mut host, "events.emit", |e| {
        e["channel"] == "subagents:rpc:reply"
    })
    .await["data"]
        .clone();
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"]["code"], "unsupported_version");
    let spawn = json!({ "v": 1, "id": "b", "method": "runs.spawn", "replyTo": "me:reply",
        "params": { "agent": "explore", "task": "Find main", "async": false } });
    host.notify("events.message", deliver(spawn)).await;
    let reply =
        seen_or_next(&mut host, "events.emit", |e| e["channel"] == "me:reply").await["data"]
            .clone();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["id"], "b");
    let id = reply["result"]["ids"][0].as_str().unwrap().to_owned();
    host.notify(
        "events.message",
        deliver(json!({ "v": 1, "id": "c", "method": "runs.get", "params": { "id": id } })),
    )
    .await;
    let reply = seen_or_next(&mut host, "events.emit", |e| {
        e["channel"] == "subagents:rpc:reply" && e["data"]["id"] == "c"
    })
    .await["data"]
        .clone();
    assert_eq!(reply["result"]["output"], "via rpc", "{reply}");
    host.finish().await;
}

#[tokio::test]
async fn schedules_are_created_listed_and_cancelled() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let created = call(&mut host, 1, json!({ "agent": "explore", "task": "Check CI", "schedule": { "every": "30m", "name": "ci" } }), &d.cwd).await;
    assert!(
        text_of(&created).starts_with("Scheduled sch"),
        "{}",
        text_of(&created)
    );
    let file = d.agent.join("ext/subagents/schedules/no-session.json");
    let book: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(book["schedules"][0]["trigger"]["kind"], "every");
    let listed = call(&mut host, 2, json!({ "action": "schedules" }), &d.cwd).await;
    assert!(
        text_of(&listed).contains("(ci) · every 30m"),
        "{}",
        text_of(&listed)
    );
    let cancelled = call(
        &mut host,
        3,
        json!({ "action": "unschedule", "id": "ci" }),
        &d.cwd,
    )
    .await;
    assert_eq!(text_of(&cancelled), "Cancelled schedule ci.");
    configure(&d.agent, json!({ "scheduling": false }));
    let off = call(
        &mut host,
        4,
        json!({ "agent": "explore", "task": "x", "schedule": { "in": "5m" } }),
        &d.cwd,
    )
    .await;
    assert!(
        text_of(&off).contains("Scheduling is off"),
        "{}",
        text_of(&off)
    );
    host.finish().await;
}

#[tokio::test]
async fn mentions_complete_and_route_off_the_chat() {
    let d = dirs(&scripted_events("routed"), 0);
    configure(&d.agent, json!({ "mentions": "direct" }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.request(
        1,
        "autocomplete.suggest",
        json!({ "lines": ["@exp"], "cursorLine": 0, "cursorCol": 4, "ctx": ctx(&d.cwd) }),
    )
    .await;
    let suggest = host.until_response(1).await;
    let items = suggest["result"]["items"].as_array().unwrap();
    assert_eq!(items[0]["value"], "@explore ");
    assert_eq!(suggest["result"]["merge"], true);
    let input = json!({ "type": "input", "text": "@explore find the config loader", "source": "interactive" });
    host.request(
        2,
        "event",
        json!({ "name": "input", "event": input, "ctx": ctx(&d.cwd) }),
    )
    .await;
    let reply = host.until_response(2).await;
    assert_eq!(reply["result"]["result"]["action"], "handled", "{reply}");
    let notice = seen_or_next(&mut host, "ui.notify", |n| {
        n["message"].as_str().unwrap_or("").starts_with("Started @")
    })
    .await;
    assert!(notice["message"].as_str().unwrap().contains("(explore)"));
    seen_or_next(&mut host, "session.sendMessage", |m| {
        m["customType"] == "subagent-notify"
    })
    .await;
    assert_eq!(
        args_of(&d.fake).last().map(String::as_str),
        Some("find the config loader")
    );
    let plain = json!({ "type": "input", "text": "@src/main.rs explain", "source": "interactive" });
    host.request(
        3,
        "event",
        json!({ "name": "input", "event": plain, "ctx": ctx(&d.cwd) }),
    )
    .await;
    let reply = host.until_response(3).await;
    assert!(
        reply["result"]["result"].is_null(),
        "file mentions stay with pi: {reply}"
    );
    host.finish().await;
}

#[tokio::test]
async fn workflows_run_agents_in_parallel_and_pipelines() {
    let d = dirs(&scripted_events("{\"n\": 1}"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.answer("tools.getAll", json!([{ "name": "subagent" }]));
    let start = json!({ "name": "session_start", "event": { "type": "session_start" }, "ctx": ctx(&d.cwd) });
    host.request(9, "event", start.clone()).await;
    host.until_response(9).await;
    let registered = host
        .seen_of("register.tool")
        .into_iter()
        .find(|p| p["name"] == "subagent_workflow")
        .expect("the workflow tool must be registered before session_start returns");
    host.request(10, "event", start).await;
    host.until_response(10).await;
    assert_eq!(
        host.seen_of("register.tool")
            .iter()
            .filter(|p| p["name"] == "subagent_workflow")
            .count(),
        1,
        "a later session_start must not register the tool again"
    );
    assert!(
        registered["description"]
            .as_str()
            .unwrap()
            .contains("## Workflow scripts"),
        "inline docs by default"
    );
    let script = r#"
        const results = await parallel([job("explore", "a"), job("Explore", "b")]);
        const piped = await pipeline([1, 2], (_, item) => job("explore", `item ${item}`), (prev) => prev.output.length);
        await verify("true");
        const gate = sh("exit 4");
        return { ok: results.map((r) => r.ok), piped, gate: gate.code, problems: validate({}, { required: ["x"] }) };
    "#;
    let params = json!({ "toolCallId": "w1", "name": "subagent_workflow", "params": { "script": script }, "ctx": ctx(&d.cwd) });
    host.request(1, "tool.execute", params).await;
    let response = host.until_response(1).await;
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(text.contains("finished"), "{response}");
    let status = &response["result"]["details"];
    assert_eq!(status["result"]["ok"], json!([true, true]), "{status}");
    assert_eq!(status["result"]["piped"], json!([8, 8]));
    assert_eq!(status["result"]["gate"], 4);
    assert_eq!(status["result"]["problems"].as_array().unwrap().len(), 1);
    assert_eq!(status["runs"].as_array().unwrap().len(), 4);
    let first = status["runs"][0].as_str().unwrap();
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(
            d.agent
                .join("ext/subagents/runs")
                .join(first)
                .join("state.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (
            state["toolCallId"].as_str(),
            state["workflowName"].as_str(),
            state["workflow"].as_str()
        ),
        (Some("w1"), Some("inline"), status["id"].as_str()),
        "{state}"
    );
    let failing = json!({ "toolCallId": "w2", "name": "subagent_workflow", "params": { "script": "await verify('exit 3')" }, "ctx": ctx(&d.cwd) });
    host.request(2, "tool.execute", failing).await;
    let response = host.until_response(2).await;
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        text.contains("failed") && text.contains("verification `exit 3` failed"),
        "{text}"
    );
    let saved = json!({ "toolCallId": "w3", "name": "subagent_workflow", "params": { "action": "save", "name": "tiny", "script": "// Says hi\nreturn input" }, "ctx": ctx(&d.cwd) });
    host.request(3, "tool.execute", saved).await;
    host.until_response(3).await;
    let nested = json!({ "toolCallId": "w4", "name": "subagent_workflow", "params": { "script": "return await workflow('tiny', 7)" }, "ctx": ctx(&d.cwd) });
    host.request(4, "tool.execute", nested).await;
    let response = host.until_response(4).await;
    assert_eq!(response["result"]["details"]["result"], 7, "{response}");
    host.finish().await;
}

#[tokio::test]
async fn package_agents_rank_below_user_files_and_can_be_disabled() {
    let d = dirs(&scripted_events("ok"), 0);
    let package = d.root.path().join("pkg");
    std::fs::create_dir_all(package.join("agents")).unwrap();
    std::fs::write(package.join("package.json"), r#"{"name": "acme-agents"}"#).unwrap();
    std::fs::write(
        package.join("agents/auditor.md"),
        "---\nname: auditor\ndescription: Audits.\n---\nAudit.",
    )
    .unwrap();
    std::fs::write(
        package.join("agents/explore.md"),
        "---\nname: explore\ndescription: Package explore.\n---\nNo.",
    )
    .unwrap();
    std::fs::write(
        d.agent.join("settings.json"),
        json!({ "packages": [package] }).to_string(),
    )
    .unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let listed = call(&mut host, 1, json!({ "action": "list" }), &d.cwd).await;
    let text = text_of(&listed);
    assert!(
        text.contains("- auditor (package acme-agents): Audits."),
        "{text}"
    );
    let agents = d.agent.join("ext/subagents/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("auditor.md"),
        "---\nname: auditor\ndescription: Mine.\n---\n",
    )
    .unwrap();
    let text = text_of(&call(&mut host, 2, json!({ "action": "list" }), &d.cwd).await);
    assert!(
        text.contains("- auditor (global): Mine."),
        "a user file wins over the package: {text}"
    );
    configure(
        &d.agent,
        json!({ "disabledAgents": ["auditor"], "unknownAgent": "fail" }),
    );
    let off = call(
        &mut host,
        3,
        json!({ "agent": "auditor", "task": "x" }),
        &d.cwd,
    )
    .await;
    assert!(text_of(&off).contains("is disabled"), "{}", text_of(&off));
    configure(
        &d.agent,
        json!({ "packageAgents": false, "disabledAgents": [] }),
    );
    std::fs::remove_file(agents.join("auditor.md")).unwrap();
    let text = text_of(&call(&mut host, 4, json!({ "action": "list" }), &d.cwd).await);
    assert!(!text.contains("auditor"), "{text}");
    host.finish().await;
}

#[tokio::test]
async fn background_notices_are_batched_into_one_message() {
    let d = dirs(&scripted_events("ok"), 0);
    configure(&d.agent, json!({ "batchMs": 800 }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    call(
        &mut host,
        1,
        json!({ "agent": "explore", "task": "one", "async": true }),
        &d.cwd,
    )
    .await;
    call(
        &mut host,
        2,
        json!({ "agent": "explore", "task": "two", "async": true }),
        &d.cwd,
    )
    .await;
    let notice = host.until_method("session.sendMessage").await;
    assert!(
        notice["content"]
            .as_str()
            .unwrap()
            .starts_with("Background tasks completed (2):"),
        "{notice}"
    );
    assert_eq!(notice["details"]["runs"].as_array().unwrap().len(), 2);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let sent = host.seen_of("session.sendMessage").len();
    assert_eq!(sent, 1, "one message for both calls");
    host.finish().await;
}

#[tokio::test]
async fn the_wrap_up_warning_goes_out_at_the_soft_turn_limit() {
    let mut events = scripted_events("partial");
    let turn_end = json!({ "type": "turn_end" });
    let at = events.len() - 2;
    for _ in 0..3 {
        events.insert(at, turn_end.clone());
    }
    let d = dirs(&events, 0);
    configure(&d.agent, json!({ "graceTurns": 2 }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let response = call(
        &mut host,
        1,
        json!({ "agent": "explore", "task": "Look", "maxTurns": 2 }),
        &d.cwd,
    )
    .await;
    let id = response["result"]["details"]["runs"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(flag(&args_of(&d.fake), "--max-turns"), Some("4"));
    let mailbox = d.agent.join("ext/subagents/mailbox").join(&id);
    let letters = pi_ext_subagents::messaging::pending(mailbox.parent().unwrap(), &id);
    assert_eq!(letters.len(), 1, "one warning at turn 2");
    let text = pi_ext_subagents::messaging::delivery_text(&letters[0].1);
    assert!(
        text.starts_with("<turn-limit>") && text.contains("You have 2 more turns"),
        "{text}"
    );
    host.finish().await;
}

#[tokio::test]
async fn text_clients_get_answers_and_settings_change_the_tools() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let mut rpc = ctx(&d.cwd);
    rpc["mode"] = json!("rpc");
    host.answer("tools.getAll", json!([{ "name": "subagent" }]));
    host.request(
        9,
        "event",
        json!({ "name": "session_start", "event": { "type": "session_start" }, "ctx": rpc }),
    )
    .await;
    seen_or_next(&mut host, "register.tool", |p| {
        p["name"] == "subagent_workflow"
    })
    .await;
    let command = |args: &str| json!({ "name": "agents", "args": args, "ctx": rpc.clone() });

    host.request(1, "command.run", command("")).await;
    host.until_response(1).await;
    let notice = seen_or_next(&mut host, "ui.notify", |n| {
        n["message"].as_str().unwrap_or("").starts_with("- explore")
    })
    .await;
    assert!(
        notice["message"]
            .as_str()
            .unwrap()
            .contains("general-purpose")
    );
    assert!(
        host.seen_of("ui.custom").is_empty(),
        "no panel without a TUI"
    );

    host.answer(
        "tools.getActive",
        json!(["read", "subagent", "subagent_workflow", "agent_message"]),
    );
    host.request(2, "command.run", command("set workflows off"))
        .await;
    host.until_response(2).await;
    let active = seen_or_next(&mut host, "tools.setActive", |_| true).await;
    assert_eq!(
        active["names"],
        json!(["read", "subagent", "agent_message"]),
        "{active}"
    );
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(d.agent.join("ext/subagents.json")).unwrap())
            .unwrap();
    assert_eq!(config["workflows"], false);

    host.request(3, "command.run", command("set scheduling off"))
        .await;
    host.until_response(3).await;
    let tools: Vec<Value> = host
        .seen_of("register.tool")
        .into_iter()
        .filter(|t| t["name"] == "subagent")
        .collect();
    let last = tools.last().expect("subagent registered again");
    assert!(
        last["parameters"]["properties"].get("schedule").is_none(),
        "{last}"
    );

    host.request(4, "command.run", command("set maxDepth 99"))
        .await;
    host.until_response(4).await;
    seen_or_next(&mut host, "ui.notify", |n| {
        n["message"].as_str().unwrap_or("").contains("use 1 to 10")
    })
    .await;

    host.request(5, "command.run", command("settings")).await;
    host.until_response(5).await;
    let list = seen_or_next(&mut host, "ui.notify", |n| {
        n["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("Subagent settings")
    })
    .await;
    let text = list["message"].as_str().unwrap();
    assert!(
        text.contains("- Workflows `workflows`: off (global)")
            && text.contains("- Schedules `scheduling`: off (global)"),
        "{text}"
    );

    host.request(6, "command.run", command("reset workflows"))
        .await;
    host.until_response(6).await;
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(d.agent.join("ext/subagents.json")).unwrap())
            .unwrap();
    assert!(config.get("workflows").is_none(), "{config}");
    host.finish().await;
}

/// The first line and the `Retention-managed async directory:` lines of a notice, as Paseo
/// matches them against the `asyncDir` of the tool result.
fn notice_dirs(notice: &Value) -> (String, Vec<String>) {
    let text = notice["content"].as_str().unwrap();
    let dirs = text
        .lines()
        .filter_map(|l| l.strip_prefix("Retention-managed async directory: "))
        .map(str::to_owned)
        .collect();
    (text.lines().next().unwrap().to_owned(), dirs)
}

#[tokio::test]
async fn notices_name_the_call_directory_and_split_by_outcome() {
    let d = dirs(&scripted_events("ok"), 0);
    configure(&d.agent, json!({ "batchMs": 600 }));
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let first = call(
        &mut host,
        1,
        json!({ "agent": "explore", "task": "a", "async": true }),
        &d.cwd,
    )
    .await;
    let first_dir = first["result"]["details"]["asyncDir"]
        .as_str()
        .unwrap()
        .to_owned();
    let notice = seen_or_next(&mut host, "session.sendMessage", |m| {
        m["customType"] == "subagent-notify"
    })
    .await;
    assert_eq!(notice_dirs(&notice).1, std::slice::from_ref(&first_dir));
    let id = first["result"]["details"]["asyncId"]
        .as_str()
        .unwrap()
        .to_owned();
    // A resumed run continues the old session but is a new call with its own directory.
    let resumed = call(
        &mut host,
        2,
        json!({ "action": "resume", "id": id, "task": "more", "async": true }),
        &d.cwd,
    )
    .await;
    let resumed_dir = resumed["result"]["details"]["asyncDir"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(resumed_dir, first_dir);
    assert!(
        std::path::Path::new(&resumed_dir)
            .join("status.json")
            .is_file()
    );
    let notice = seen_or_next(&mut host, "session.sendMessage", |m| {
        m["customType"] == "subagent-notify" && notice_dirs(m).1 == [resumed_dir.clone()]
    })
    .await;
    assert!(
        notice_dirs(&notice)
            .0
            .starts_with("Background task completed: **explore**")
    );

    // One completed and one failed call in one batch window: one notice per outcome.
    call(
        &mut host,
        3,
        json!({ "agent": "explore", "task": "ok", "async": true }),
        &d.cwd,
    )
    .await;
    call(
        &mut host,
        4,
        json!({ "agent": "explore", "task": "bad", "async": true, "cwd": "missing" }),
        &d.cwd,
    )
    .await;
    let mut headers = Vec::new();
    while headers.len() < 2 {
        let message = host.until_method("session.sendMessage").await;
        if message["customType"] == "subagent-notify" {
            headers.push(notice_dirs(&message).0);
        }
    }
    headers.sort();
    assert!(
        headers[0].starts_with("Background task completed:"),
        "{headers:?}"
    );
    assert!(
        headers[1].starts_with("Background task failed:"),
        "{headers:?}"
    );
    host.finish().await;
}

#[tokio::test]
async fn runs_keep_a_state_file_and_obey_control_files() {
    let d = dirs(&scripted_events("ok"), 3);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let mut session = ctx(&d.cwd);
    session["sessionId"] = json!("sess-1");
    host.request(9, "event", json!({ "name": "session_start", "event": { "type": "session_start" }, "ctx": session.clone() })).await;
    let started = json!({ "toolCallId": "c", "name": "subagent", "params": { "agent": "explore", "task": "Slow", "async": true }, "ctx": session });
    host.request(1, "tool.execute", started).await;
    let response = host.until_response(1).await;
    let id = response["result"]["details"]["asyncId"]
        .as_str()
        .unwrap()
        .to_owned();
    let dir = d.agent.join("ext/subagents/runs").join(&id);
    let state_file = dir.join("state.json");
    let read = || -> Value {
        serde_json::from_str(&std::fs::read_to_string(&state_file).unwrap_or_default())
            .unwrap_or(Value::Null)
    };
    for _ in 0..60 {
        if read()["status"] == "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let state = read();
    assert_eq!(
        (
            state["v"].as_u64(),
            state["owner"].as_str(),
            state["status"].as_str()
        ),
        (Some(1), Some("sess-1"), Some("running")),
        "{state}"
    );
    assert_eq!(state["handle"], "explore-1");
    assert_eq!(state["toolCallId"], "c");
    assert!(
        response["result"]["details"].get("id").is_none(),
        "a background call settles through its directory: {response}"
    );
    std::fs::create_dir_all(dir.join("control")).unwrap();
    std::fs::write(dir.join("control/stop"), "").unwrap();
    let notice = seen_or_next(&mut host, "session.sendMessage", |m| {
        m["customType"] == "subagent-notify"
    })
    .await;
    assert!(
        notice["content"]
            .as_str()
            .unwrap()
            .starts_with("Background task stopped"),
        "{notice}"
    );
    assert!(
        !dir.join("control/stop").exists(),
        "the control file is taken"
    );
    for _ in 0..20 {
        if read()["status"] == "cancelled" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(read()["status"], "cancelled");
    host.finish().await;
}
