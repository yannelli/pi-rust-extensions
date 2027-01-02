//! Text and JSON writers stop at their limits while they write (#111), and nested runs share the
//! stack and step budget of the run that calls them.

mod common;

use std::time::{Duration, Instant};

use common::{eval, eval_with, ok};
use pi_ext_script::{
    Cx, ErrorKind, Host, Json, Limits, RunOptions, ScriptError, Val, compile, run,
};
use serde_json::json;

/// Debug builds on slow CI machines stay far below this; before #111 these took 7 to 20 s.
const FAST: Duration = Duration::from_secs(5);

fn fails_fast(src: &str) -> ScriptError {
    let started = Instant::now();
    let err = eval(src).expect_err("the script must fail");
    let took = started.elapsed();
    assert!(took < FAST, "took {took:?}: {src}");
    err
}

fn limit(src: &str) -> String {
    let err = fails_fast(src);
    assert_eq!(err.kind, ErrorKind::Limit, "{err}");
    err.message
}

const DOUBLED: &str = r#"let a = ["x".repeat(16)]; for (let i = 0; i < 24; i++) a = [a, a];"#;
/// Doubled arrays whose leaves write nothing as text, under a chain that writes nothing either.
const EMPTY_DOUBLED: &str = "let b = []; for (let i = 0; i < 60; i++) b = [b]; \
     let a = [b, b]; for (let i = 0; i < 40; i++) a = [a, a];";

#[test]
fn concatenating_a_doubled_array_stops_at_the_string_limit() {
    assert_eq!(
        limit(&format!("{DOUBLED} return a + ''")),
        "string too long"
    );
    assert_eq!(
        limit(&format!("{DOUBLED} return `${{a}}`")),
        "string too long"
    );
    assert_eq!(
        limit(&format!("{DOUBLED} return String(a)")),
        "string too long"
    );
    assert_eq!(
        limit(&format!("{DOUBLED} return a.join('-')")),
        "string too long"
    );
}

#[test]
fn values_that_write_nothing_still_count() {
    // The budgets scale with the text limit; a small one keeps debug builds fast.
    let small = Limits {
        max_string_bytes: 64 * 1024,
        ..Limits::default()
    };
    let setup = format!("{EMPTY_DOUBLED} let o = {{}};");
    for expr in ["a + ''", "JSON.stringify(a)", "a < 'x'", "o[a]", "a == 'x'"] {
        let started = Instant::now();
        let err = eval_with(&format!("{setup} return {expr}"), small.clone()).expect_err(expr);
        assert!(
            started.elapsed() < FAST,
            "{expr} took {:?}",
            started.elapsed()
        );
        assert_eq!(err.kind, ErrorKind::Limit, "{expr}: {err}");
        assert_eq!(err.message, "string too long", "{expr}");
    }
    assert_eq!(
        eval_with(&format!("{EMPTY_DOUBLED} return a == a && a != b"), small).unwrap(),
        json!(true)
    );
}

#[test]
fn stringify_stops_at_the_item_that_passes_the_limit() {
    let src = r#"let s = "x".repeat(4 * 1024 * 1024); let a = [];
        for (let i = 0; i < 200; i++) a.push(s);
        return JSON.stringify(a).length"#;
    assert_eq!(limit(src), "string too long");
    assert_eq!(
        limit(&format!("{DOUBLED} return JSON.stringify(a)")),
        "string too long"
    );
}

#[test]
fn a_result_that_doubles_per_round_is_refused() {
    let src = r#"let a = ["x".repeat(16)]; for (let i = 0; i < 22; i++) a = [a, a]; return a"#;
    let err = fails_fast(src);
    assert_eq!(err.kind, ErrorKind::Runtime, "{err}");
    assert_eq!(err.message, "result value is too large");
    assert!(
        fails_fast(&format!("{EMPTY_DOUBLED} return a"))
            .message
            .contains("too large")
    );
}

#[test]
fn large_values_within_the_limits_still_work() {
    assert_eq!(
        ok(r#"return JSON.stringify("x".repeat(1024 * 1024)).length"#),
        json!(1024 * 1024 + 2)
    );
    assert_eq!(
        ok("let a = []; for (let i = 0; i < 100000; i++) a.push(i); return a.join(',').length"),
        json!(588_889)
    );
    assert_eq!(
        ok("let a = []; for (let i = 0; i < 1000; i++) a.push([1, 2]); return String(a).length"),
        json!(3999)
    );
    assert_eq!(
        ok(r#"return "y".repeat(1024 * 1024)"#)
            .as_str()
            .map(str::len),
        Some(1024 * 1024)
    );
    assert_eq!(
        ok("return [[3, 1], [2]].sort().map(String)"),
        json!(["2", "3,1"])
    );
}

#[test]
fn arrays_of_large_arrays_fit_the_result_limit() {
    let src = "let a = []; for (let i = 0; i < 150000; i++) a.push(i); return [a, a.slice()]";
    let result = ok(src);
    assert_eq!(result[0].as_array().map(Vec::len), Some(150_000));
    assert_eq!(result[1][149_999], json!(149_999));
}

/// Runs `nest()` as a nested run of `src`, up to `max` levels, as the workflow host runs a nested
/// `workflow()`.
struct Nest {
    src: &'static str,
    depth: usize,
    max: usize,
    limits: Limits,
}

impl Host for Nest {
    fn call(&mut self, _name: &str, _args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        if self.depth >= self.max {
            return Ok(Val::Null);
        }
        self.depth += 1;
        let program = compile(self.src)?;
        let options = RunOptions {
            host_functions: vec!["nest"],
            limits: self.limits.clone(),
            ..RunOptions::default()
        };
        let result = cx.run(&program, self, options);
        self.depth -= 1;
        result.map(|json| Val::from_json(&json))
    }
}

fn run_nested(src: &'static str, max: usize, outer: Limits) -> Result<Json, ScriptError> {
    let mut host = Nest {
        src,
        depth: 0,
        max,
        limits: Limits::default(),
    };
    let options = RunOptions {
        host_functions: vec!["nest"],
        limits: outer,
        ..RunOptions::default()
    };
    run(&compile(src).unwrap(), &mut host, options)
}

#[test]
fn nested_runs_share_the_step_budget() {
    let outer = Limits {
        max_steps: 20_000,
        ..Limits::default()
    };
    let src = "nest(); for (let i = 0; i < 3000; i++) {} return 1";
    let err = run_nested(src, 8, outer.clone()).expect_err("8 runs pass 20k steps");
    assert_eq!(err.kind, ErrorKind::Limit, "{err}");
    assert_eq!(err.message, "step limit exceeded");
    assert_eq!(run_nested(src, 1, outer).unwrap(), json!(1));
}

#[test]
fn nested_runs_share_the_stack_budget() {
    // In debug builds 60 calls take more than half of the stack budget. With a budget per level,
    // 16 levels would overflow a 2 MiB thread and abort.
    let src = "function f(n) { return n == 0 ? nest() : f(n - 1) } return f(60)";
    let result = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || run_nested(src, 16, Limits::default()))
        .unwrap()
        .join()
        .expect("the thread must not crash");
    if let Err(err) = result {
        assert_eq!(err.kind, ErrorKind::Limit, "{err}");
        assert_eq!(err.message, "recursion too deep");
    }
}

#[test]
fn input_strings_past_the_limit_still_parse_and_sort() {
    let limits = Limits {
        max_string_bytes: 1024,
        ..Limits::default()
    };
    let long = "x".repeat(2000);
    let options = RunOptions {
        globals: vec![("input", json!(json!(long).to_string()))],
        limits,
        ..RunOptions::default()
    };
    let src = "let s = JSON.parse(input); return [s, 'a'].sort()[1].length";
    let result = run(&compile(src).unwrap(), &mut common::NoHost, options);
    assert_eq!(result.unwrap(), json!(2000));
}

#[test]
fn conversions_fail_past_the_string_limit_instead_of_cutting() {
    let setup = format!("{DOUBLED} let o = {{}}; let x = 'x';");
    for expr in [
        "o[a] = 1",
        "o[a]",
        "a in o",
        "delete o[a]",
        "o.hasOwnProperty(a)",
        "({ [a]: 1 })",
        "(({ [a]: v }) => v)(o)",
        "Object.fromEntries([[a, 1]])",
        "Error(a)",
        "parseInt(a)",
        "parseFloat(a)",
        "x.concat(a)",
        "x.indexOf(a)",
        "x.includes(a)",
        "x.split(a)",
        "x.replace(a, '')",
        "x.replace('x', a)",
        "/x/.test(a)",
    ] {
        let err = fails_fast(&format!("{setup} return {expr}"));
        assert_eq!(err.kind, ErrorKind::Limit, "{expr}: {err}");
        assert_eq!(err.message, "string too long", "{expr}");
    }
}

#[test]
fn array_keys_cost_steps() {
    let limits = Limits {
        max_steps: 50_000,
        ..Limits::default()
    };
    let src = r#"let s = "x".repeat(1024 * 1024); let o = {};
        for (let i = 0; i < 100; i++) o[[i, [s]]] = 1;
        return 1"#;
    let err = eval_with(src, limits).expect_err("100 keys of 1 MB pass 50k steps");
    assert_eq!(err.kind, ErrorKind::Limit, "{err}");
    assert_eq!(err.message, "step limit exceeded");
}

#[test]
fn arrays_become_numbers_without_writing_text() {
    let src = format!(
        "{EMPTY_DOUBLED} let n = 0; for (let i = 0; i < 10; i++) n += Math.max(a) + Number(a);
         return [Number.isNaN(n), Number.isNaN(-a), isNaN(a), 'x'.repeat([[2]])]"
    );
    let started = Instant::now();
    assert_eq!(ok(&src), json!([true, true, true, "xx"]));
    assert!(started.elapsed() < FAST, "took {:?}", started.elapsed());
    assert_eq!(
        ok(r#"let c = []; c.push(c); let e = Error(); e.name = " 7 ";
            return [+[[" 12 "]], +[[]], +[null], +[1, 2], 1 / +[-0] > 0, +[true], +c, +e, +[e],
                +[{}], Number([Error("m")]), [[5]] * 2]"#),
        json!([12, 0, 0, null, true, null, 0, 7, 7, null, null, 10])
    );
}
