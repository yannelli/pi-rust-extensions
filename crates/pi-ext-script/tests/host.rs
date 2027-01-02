use pi_ext_script::{
    Cx, ErrorKind, Host, Json, Limits, RunOptions, ScriptError, Val, compile, run,
};
use serde_json::json;

/// Test host: `agent` echoes prompts, `parallel` runs closures, `pipeline` threads items through stage closures.
#[derive(Default)]
struct Workflow {
    prompts: Vec<String>,
    logs: Vec<Json>,
}

impl Host for Workflow {
    fn call(&mut self, name: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        match name {
            "agent" => {
                let prompt = args.first().map(Val::to_json).unwrap_or(Json::Null);
                let text = prompt.as_str().unwrap_or("").to_string();
                self.prompts.push(text.clone());
                if text.contains("FAIL") {
                    return Err(cx.error(format!("agent failed on: {text}")));
                }
                let options = args.get(1).map(Val::to_json).unwrap_or(Json::Null);
                Ok(Val::from_json(
                    &json!({"text": format!("reply to: {text}"), "options": options}),
                ))
            }
            "parallel" => {
                let tasks = args.first().map(Val::array_items).unwrap_or_default();
                let mut results = Vec::new();
                for task in &tasks {
                    if !task.is_callable() {
                        return Err(cx.error("parallel expects an array of functions"));
                    }
                    results.push(cx.call_with_host(self, task, Vec::new())?.to_json());
                }
                Ok(Val::from_json(&Json::Array(results)))
            }
            "pipeline" => {
                let items = args.first().map(Val::array_items).unwrap_or_default();
                let stages = args.get(1).map(Val::array_items).unwrap_or_default();
                let mut out = Vec::new();
                for item in items {
                    let mut value = item;
                    for stage in &stages {
                        value = cx.call_with_host(self, stage, vec![value])?;
                    }
                    out.push(value.to_json());
                }
                Ok(Val::from_json(&Json::Array(out)))
            }
            "callWithoutHost" => {
                let f = args.first().cloned().unwrap_or(Val::Undefined);
                cx.call(&f, vec![Val::string("x")])
            }
            "swallow" => {
                let f = args.first().cloned().unwrap_or(Val::Undefined);
                let _ = cx.call_with_host(self, &f, Vec::new());
                Ok(Val::string("swallowed"))
            }
            "jsonLength" => {
                let value = cx.to_json(args.first().unwrap_or(&Val::Undefined))?;
                Ok(Val::from_json(&json!(value.to_string().len())))
            }
            "log" => {
                self.logs
                    .push(Json::Array(args.iter().map(Val::to_json).collect()));
                Ok(Val::Undefined)
            }
            other => Err(cx.error(format!("unknown host function {other}"))),
        }
    }
}

const HOST_FNS: [&str; 7] = [
    "agent",
    "parallel",
    "pipeline",
    "callWithoutHost",
    "swallow",
    "jsonLength",
    "log",
];

fn run_host(src: &str, host: &mut Workflow) -> Result<Json, ScriptError> {
    run_with(src, host, Limits::default())
}

fn run_with(src: &str, host: &mut Workflow, limits: Limits) -> Result<Json, ScriptError> {
    let program = compile(src)?;
    let options = RunOptions {
        globals: vec![("input", json!({"topic": "rust", "items": ["a", "b"]}))],
        host_functions: HOST_FNS.to_vec(),
        limits,
    };
    run(&program, host, options)
}

#[test]
fn agent_calls_and_globals() {
    let mut host = Workflow::default();
    let src = r#"
        const r = await agent(`write about ${input.topic}`, {model: 'fast'});
        return [r.text, r.options.model, typeof agent, input.items.length];
    "#;
    assert_eq!(
        run_host(src, &mut host).unwrap(),
        json!(["reply to: write about rust", "fast", "function", 2])
    );
    assert_eq!(host.prompts, vec!["write about rust"]);
}

#[test]
fn parallel_runs_each_closure_with_host_access() {
    let mut host = Workflow::default();
    let src = r#"
        const results = await parallel(input.items.map(item => async () => (await agent('summarize ' + item)).text));
        return results;
    "#;
    assert_eq!(
        run_host(src, &mut host).unwrap(),
        json!(["reply to: summarize a", "reply to: summarize b"])
    );
}

#[test]
fn pipeline_calls_stage_closures_back() {
    let mut host = Workflow::default();
    let src = r#"
        const seen = [];
        const out = await pipeline(['x', 'y'], [
            s => { seen.push(s); return agent('draft ' + s) },
            r => r.text.toUpperCase(),
            t => t + '!',
        ]);
        return {out, seen};
    "#;
    assert_eq!(
        run_host(src, &mut host).unwrap(),
        json!({"out": ["REPLY TO: DRAFT X!", "REPLY TO: DRAFT Y!"], "seen": ["x", "y"]})
    );
}

#[test]
fn host_arguments_past_the_json_limit_fail() {
    let small = Limits {
        max_string_bytes: 64 * 1024,
        ..Limits::default()
    };
    let s = "let s = 'x'.repeat(64 * 1024);";
    let fits = format!("{s} return jsonLength([s, s, s])");
    assert_eq!(
        run_with(&fits, &mut Workflow::default(), small.clone()).unwrap(),
        json!(3 * (64 * 1024 + 3) + 1)
    );
    let big = format!("{s} return jsonLength([s, s, s, s, s])");
    let err = run_with(&big, &mut Workflow::default(), small).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Runtime, "{err}");
    assert_eq!(err.message, "value is too large");
}

#[test]
fn host_errors_are_catchable_in_scripts() {
    let mut host = Workflow::default();
    let src = r#"
        try { await agent('please FAIL') } catch (e) { return [e.message, e instanceof Error] }
    "#;
    assert_eq!(
        run_host(src, &mut host).unwrap(),
        json!(["agent failed on: please FAIL", true])
    );
    let src = "const r = await pipeline(['a'], [s => { throw new Error('stage broke') }])";
    let err = run_host(src, &mut host).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Thrown);
    assert_eq!(err.message, "stage broke");
}

#[test]
fn uncaught_host_error_has_host_kind_and_call_site() {
    let mut host = Workflow::default();
    let err = run_host("let x = 1\nconst r = await agent('FAIL now')", &mut host).unwrap_err();
    assert_eq!((err.kind, err.line, err.column), (ErrorKind::Host, 2, 17));
    assert_eq!(err.message, "agent failed on: FAIL now");
}

#[test]
fn cx_call_without_host_reports_how_to_fix() {
    let mut host = Workflow::default();
    assert_eq!(
        run_host("return callWithoutHost(s => s + '!')", &mut host).unwrap(),
        json!("x!")
    );
    let err = run_host("return callWithoutHost(s => agent(s))", &mut host).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Host);
    assert!(err.message.contains("call_with_host"), "{}", err.message);
}

#[test]
fn limits_survive_a_host_that_swallows_errors() {
    let mut host = Workflow::default();
    let limits = Limits {
        max_steps: 5_000,
        ..Limits::default()
    };
    let err = run_with(
        "swallow(() => { while (true) {} }); return 'after'",
        &mut host,
        limits,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Limit);
}

#[test]
fn console_routes_to_log_host_function() {
    let mut host = Workflow::default();
    run_host(
        "console.log('a', 1, {k: [true]}); console.error('e'); return null",
        &mut host,
    )
    .unwrap();
    assert_eq!(
        host.logs,
        vec![json!(["a", 1, {"k": [true]}]), json!(["e"])]
    );
}

#[test]
fn unknown_host_functions_are_not_globals() {
    let mut host = Workflow::default();
    let err = run_host("return fetch('x')", &mut host).unwrap_err();
    assert_eq!(err.message, "fetch is not defined");
}
