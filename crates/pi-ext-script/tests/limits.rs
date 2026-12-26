mod common;

use common::{eval, eval_with, ok};
use pi_ext_script::{ErrorKind, Limits, ScriptError, compile};
use serde_json::{Value, json};

fn small(max_steps: u64) -> Limits {
    Limits {
        max_steps,
        ..Limits::default()
    }
}

fn limit_err(r: Result<Value, ScriptError>) -> String {
    match r {
        Err(e) if e.kind == ErrorKind::Limit => e.message,
        other => panic!("expected a limit error, got {other:?}"),
    }
}

/// Runs `f` on a thread with a normal 2 MiB stack.
fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(f)
        .expect("spawn thread")
        .join()
        .expect("thread must not crash")
}

#[test]
fn step_limit_stops_infinite_loops() {
    assert_eq!(limit_err(eval("while (true) {}")), "step limit exceeded");
    assert_eq!(
        limit_err(eval_with("for (let i = 0; i < 1000; i++) {}", small(100))),
        "step limit exceeded"
    );
    assert_eq!(
        limit_err(eval("for (;;) { try { } catch (e) { } }")),
        "step limit exceeded"
    );
    assert_eq!(
        limit_err(eval(
            "try { while (true) {} } catch (e) { return 'caught' } finally { return 'fin' }"
        )),
        "step limit exceeded"
    );
    assert_eq!(
        limit_err(eval_with(
            "[1, 2, 3].map(function f(x) { while (true) {} })",
            small(1000)
        )),
        "step limit exceeded"
    );
    assert!(
        eval_with(
            "let s = 0; for (let i = 0; i < 100; i++) s += i; return s",
            small(1000)
        )
        .is_ok()
    );
}

#[test]
fn call_depth_limit() {
    // With default limits, debug builds may hit the native stack budget before max_depth;
    // both end as a Limit error.
    limit_err(eval("function f() { return f() } f()"));
    limit_err(eval(
        "function f() { try { return f() } catch (e) { return 'caught' } } return f()",
    ));
    let shallow = Limits {
        max_depth: 10,
        ..Limits::default()
    };
    assert_eq!(
        limit_err(eval_with(
            "const f = n => n ? f(n - 1) : 0; return f(20)",
            shallow.clone()
        )),
        "call depth exceeded"
    );
    assert_eq!(
        eval_with("const f = n => n ? f(n - 1) : 0; return f(5)", shallow).unwrap(),
        json!(0)
    );
}

#[test]
fn size_limits() {
    assert_eq!(
        limit_err(eval("return 'x'.repeat(5 * 1024 * 1024)")),
        "string too long"
    );
    assert_eq!(
        limit_err(eval("let s = 'ab'; while (true) s += s")),
        "string too long"
    );
    assert_eq!(
        limit_err(eval("let s = 'ab'; while (true) s = `${s}${s}`")),
        "string too long"
    );
    assert_eq!(
        limit_err(eval("return Array(300000)")),
        "too many items in array or object"
    );
    assert_eq!(
        limit_err(eval("const a = []; a[300000] = 1")),
        "too many items in array or object"
    );
    let tiny = Limits {
        max_items: 10,
        max_string_bytes: 32,
        ..Limits::default()
    };
    assert_eq!(
        limit_err(eval_with(
            "const a = []; for (let i = 0; i < 20; i++) a.push(i)",
            tiny.clone()
        )),
        "too many items in array or object"
    );
    assert_eq!(
        limit_err(eval_with(
            "const o = {}; for (let i = 0; i < 20; i++) o['k' + i] = i",
            tiny.clone()
        )),
        "too many items in array or object"
    );
    assert_eq!(
        limit_err(eval_with(
            "return [1, 2, 3].join('-'.repeat(20))",
            tiny.clone()
        )),
        "string too long"
    );
    assert_eq!(
        limit_err(eval_with("return 'x'.padStart(100)", tiny)),
        "string too long"
    );
}

#[test]
fn catastrophic_regex_is_a_catchable_error() {
    let src = "try { return /(a+)+$/.test('a'.repeat(30) + '!') } catch (e) { return e.message }";
    assert_eq!(ok(src), json!("regex is too complex for this input"));
}

#[test]
fn deep_recursion_on_a_2mib_stack_is_a_limit_not_a_crash() {
    let result = on_small_stack(|| {
        let generous = Limits {
            max_depth: 1_000_000,
            ..Limits::default()
        };
        let deep = eval_with(
            "function f(n) { return n === 0 ? 0 : 1 + f(n - 1) } return f(100000)",
            generous.clone(),
        );
        let nested_callbacks = eval_with("const f = n => [n].map(x => f(x + 1)); f(0)", generous);
        let fine = eval("function f(n) { return n === 0 ? 0 : 1 + f(n - 1) } return f(50)");
        (
            deep.map_err(|e| e.kind),
            nested_callbacks.map_err(|e| e.kind),
            fine,
        )
    });
    assert_eq!(result.0, Err(ErrorKind::Limit));
    assert_eq!(result.1, Err(ErrorKind::Limit));
    assert_eq!(result.2.unwrap(), json!(50));
}

#[test]
fn deeply_nested_source_is_rejected_on_a_2mib_stack() {
    let sources = vec![
        format!("return {}1{}", "(".repeat(100_000), ")".repeat(100_000)),
        format!("return {}", "[".repeat(100_000)),
        format!("{}{}", "{".repeat(100_000), "}".repeat(100_000)),
        format!("return {}x", "!".repeat(100_000)),
        format!("return {}1", "-".repeat(100_001)),
        format!("let a; {}1", "a = ".repeat(100_000)),
        format!("return {}", "`${".repeat(50_000)),
        format!("return {}0", "x => ".repeat(100_000)),
        format!("return 2{}", " ** 2".repeat(100_000)),
        format!("return {}c", "a ? b : ".repeat(100_000)),
        "if (1) ".repeat(100_000) + ";",
    ];
    let kinds = on_small_stack(move || {
        sources
            .iter()
            .map(|s| compile(s).err().map(|e| e.kind))
            .collect::<Vec<_>>()
    });
    for (i, kind) in kinds.iter().enumerate() {
        assert!(
            matches!(kind, Some(ErrorKind::Limit | ErrorKind::Syntax)),
            "source {i}: {kind:?}"
        );
    }
}

#[test]
fn moderately_nested_source_still_parses() {
    let src = format!("return {}1{}", "(".repeat(40), ")".repeat(40));
    assert_eq!(ok(&src), json!(1));
    let arr = format!("return {}{}", "[".repeat(40), "]".repeat(40));
    assert!(eval(&arr).is_ok());
}

#[test]
fn deep_and_cyclic_values_do_not_crash() {
    let result = on_small_stack(|| {
        let chain = eval("let a = []; for (let i = 0; i < 100000; i++) a = [a]; return 1");
        let obj_chain =
            eval("let o = {}; for (let i = 0; i < 100000; i++) o = {next: o}; o = null; return 2");
        let closures = eval(
            "let f = () => 0; for (let i = 0; i < 100000; i++) { const g = f; f = () => g() } return 3",
        );
        let returned = eval("let a = []; for (let i = 0; i < 1000; i++) a = [a]; return a")
            .map_err(|e| e.kind);
        let cyclic =
            eval("const a = {}; a.self = a; a.list = [a]; return a").map_err(|e| e.message);
        let to_text = eval("const a = [1]; a.push(a); return String(a)");
        (chain, obj_chain, closures, returned, cyclic, to_text)
    });
    assert_eq!(result.0.unwrap(), json!(1));
    assert_eq!(result.1.unwrap(), json!(2));
    assert_eq!(result.2.unwrap(), json!(3));
    assert_eq!(result.3, Err(ErrorKind::Runtime));
    assert_eq!(result.4, Err("result value contains a cycle".into()));
    assert_eq!(result.5.unwrap(), json!("1,"));
}

#[test]
fn program_is_reusable_and_runs_are_independent() {
    let program =
        compile("let n = (typeof counter === 'number' ? counter : 0) + 1; return n").unwrap();
    for _ in 0..3 {
        let v = pi_ext_script::run(
            &program,
            &mut common::NoHost,
            pi_ext_script::RunOptions::default(),
        )
        .unwrap();
        assert_eq!(v, json!(1));
    }
}
