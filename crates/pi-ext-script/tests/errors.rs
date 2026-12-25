mod common;

use common::{eval, ok};
use pi_ext_script::{ErrorKind, compile};
use serde_json::json;

fn syntax(src: &str) -> (u32, u32, String) {
    match compile(src) {
        Ok(_) => panic!("expected a syntax error for {src:?}"),
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Syntax, "{e}");
            (e.line, e.column, e.message)
        }
    }
}

#[test]
fn parse_errors_report_line_and_column() {
    assert_eq!(syntax("let x = ;"), (1, 9, "unexpected ';'".into()));
    assert_eq!(
        syntax("const ok = 1\nconst = 5"),
        (2, 7, "expected identifier but found '='".into())
    );
    assert_eq!(
        syntax("let a = 1\n  let s = 'abc"),
        (2, 11, "unterminated string".into())
    );
    assert_eq!(syntax("if (x {\n}").0, 1);
    assert_eq!(
        syntax("foo(1, 2"),
        (1, 9, "expected ',' but found end of input".into())
    );
    assert_eq!(syntax("let y = 1 2"), (1, 11, "unexpected number".into()));
    assert_eq!(syntax("/* never closed").2, "unterminated comment");
    assert_eq!(
        syntax("x = /a(/").2,
        "invalid regular expression: missing ')'"
    );
    assert_eq!(syntax("1 = 2").2, "invalid assignment target");
    assert_eq!(syntax("class A {}").2, "classes are not supported");
    assert_eq!(syntax("const c;").2, "missing initializer in declaration");
    assert_eq!(syntax("let t = `abc${1 + }`").0, 1);
    assert_eq!(syntax("10n").2, "identifier directly after number");
    let e = compile("\n\n   @").err().map(|e| e.to_string());
    assert_eq!(e.as_deref(), Some("3:4: unexpected character '@'"));
}

#[test]
fn uncaught_throw_reports_message_and_position() {
    let e = eval("const a = 1\n  throw new Error('bad thing')").unwrap_err();
    assert_eq!(
        (e.kind, e.message.as_str(), e.line, e.column),
        (ErrorKind::Thrown, "bad thing", 2, 3)
    );
    assert_eq!(e.to_string(), "2:3: bad thing");
    assert_eq!(eval("throw 'plain'").unwrap_err().message, "plain");
    assert_eq!(
        eval("throw {code: 7}").unwrap_err().message,
        r#"{"code":7}"#
    );
    assert_eq!(eval("throw 42").unwrap_err().message, "42");
    let boxed: Box<dyn std::error::Error> = Box::new(eval("throw 1").unwrap_err());
    assert_eq!(boxed.to_string(), "1:1: 1");
}

#[test]
fn runtime_errors_are_catchable_and_typed() {
    let e = eval("const o = {}\no.missing()").unwrap_err();
    assert_eq!((e.kind, e.line), (ErrorKind::Runtime, 2));
    assert_eq!(e.message, "o.missing is not a function");
    assert_eq!(
        eval("undefinedFn()").unwrap_err().message,
        "undefinedFn is not defined"
    );
    assert_eq!(
        eval("let u; u.x").unwrap_err().message,
        "cannot read properties of undefined (reading 'x')"
    );
    assert_eq!(
        ok("try { (void 0).y } catch (e) { return [e.name, e instanceof TypeError] }"),
        json!(["TypeError", true])
    );
    assert_eq!(
        ok("try { nope } catch (e) { return e.name }"),
        json!("ReferenceError")
    );
    assert_eq!(
        ok("try { for (const x of 5) {} } catch (e) { return e.message }"),
        json!("5 is not iterable")
    );
    assert_eq!(
        ok("try { 'abc'.repeat(-1) } catch (e) { return e.name }"),
        json!("RangeError")
    );
}

#[test]
fn try_catch_finally_semantics() {
    let src = r#"
        const log = [];
        function f() {
            try { log.push('try'); return 'from try' }
            finally { log.push('finally') }
        }
        const r1 = f();
        function g() {
            try { throw new Error('x') }
            catch (e) { log.push('catch ' + e.message); return 'from catch' }
            finally { log.push('finally2') }
        }
        const r2 = g();
        function h() { try { return 1 } finally { return 2 } }
        let r3;
        try { try { throw 'inner' } finally { log.push('cleanup') } } catch (e) { r3 = e }
        try { throw 1 } catch { log.push('no binding') }
        let r4;
        try { try { throw new Error('a') } catch (e) { throw new Error(e.message + 'b') } } catch (e) { r4 = e.message }
        const loop = [];
        for (let i = 0; i < 3; i++) { try { if (i === 1) continue; loop.push(i) } finally { loop.push('f' + i) } }
        return {log, r1, r2, r3: h() + r3, r4, loop};
    "#;
    assert_eq!(
        ok(src),
        json!({"log": ["try", "finally", "catch x", "finally2", "cleanup", "no binding"],
               "r1": "from try", "r2": "from catch", "r3": "2inner", "r4": "ab", "loop": [0, "f0", "f1", 2, "f2"]})
    );
}

#[test]
fn thrown_values_keep_identity_when_caught() {
    assert_eq!(
        ok("const v = {tag: 1}; try { throw v } catch (e) { return e === v }"),
        json!(true)
    );
    assert_eq!(
        ok("try { throw [1, 2] } catch ([a, b]) { return a + b }"),
        json!(3)
    );
}
