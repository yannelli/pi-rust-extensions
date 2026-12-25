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
    let notice = host.until_method("session.sendMessage").await;
    assert_eq!(notice["customType"], "subagent-notify");
    assert!(notice["content"].as_str().unwrap().contains("done later"));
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
    host.request(9, "event", json!({ "name": "session_start", "event": { "type": "session_start" }, "ctx": ctx(&d.cwd) })).await;
    let registered = seen_or_next(&mut host, "register.tool", |p| {
        p["name"] == "subagent_workflow"
    })
    .await;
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
