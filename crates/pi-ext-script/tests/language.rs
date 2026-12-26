mod common;

use common::{eval, expr, ok};
use pi_ext_script::ErrorKind;
use serde_json::json;

#[test]
fn arithmetic_and_number_formatting() {
    assert_eq!(expr("1 + 2 * 3 - 4 / 2"), json!(5));
    assert_eq!(expr("2 ** 10"), json!(1024));
    assert_eq!(expr("2 ** 3 ** 2"), json!(512));
    assert_eq!(expr("7 % 3"), json!(1));
    assert_eq!(expr("-7 % 3"), json!(-1));
    assert_eq!(
        expr("0x1F + 0b101 + 0o17 + 1_000"),
        json!(31 + 5 + 15 + 1000)
    );
    assert_eq!(expr("1.5e3 + .5"), json!(1500.5));
    assert_eq!(expr("String(0.1 + 0.2)"), json!("0.30000000000000004"));
    assert_eq!(expr("String(1e21)"), json!("1e+21"));
    assert_eq!(expr("String(123e-20)"), json!("1.23e-18"));
    assert_eq!(expr("String(100)"), json!("100"));
    assert_eq!(expr("String(-0)"), json!("0"));
    assert_eq!(
        expr("String(1/0) + String(-1/0) + String(0/0)"),
        json!("Infinity-InfinityNaN")
    );
    assert_eq!(expr("'5' * '2'"), json!(10));
    assert_eq!(expr("'5' + 2"), json!("52"));
    assert_eq!(expr("5 + 2 + '1'"), json!("71"));
    assert_eq!(expr("'3' - 1"), json!(2));
    assert_eq!(expr("+'' + +' 12 ' + +true"), json!(13));
    assert_eq!(expr("typeof (+'abc')"), json!("number"));
    assert_eq!(expr("isNaN(+'abc')"), json!(true));
    assert_eq!(expr("[1] + [2]"), json!("12"));
    assert_eq!(expr("({}) + ''"), json!("[object Object]"));
    assert_eq!(expr("null + 1"), json!(1));
    assert_eq!(expr("(5 & 3) | (1 << 4) ^ 2"), json!(19));
    assert_eq!(expr("-1 >>> 28"), json!(15));
    assert_eq!(expr("~5"), json!(-6));
    assert_eq!(expr("1 / 0 > 1e308"), json!(true));
    assert_eq!(expr("NaN === NaN"), json!(false));
}

#[test]
fn comparisons_and_loose_equality() {
    let truthy = [
        "null == undefined",
        "1 == '1'",
        "0 == ''",
        "0 == false",
        "'1' == true",
        "[1] == 1",
        "'a' < 'b'",
        "'10' < '9'",
        "10 > '9'",
        "undefined === undefined",
        "null !== undefined",
        "'abc' != 'abd'",
    ];
    for t in truthy {
        assert_eq!(expr(t), json!(true), "{t}");
    }
    let falsy = [
        "null == 0",
        "undefined == 0",
        "null == false",
        "NaN == NaN",
        "'' == null",
        "1 === '1'",
        "({}) == ({})",
        "NaN < 1",
        "undefined < 1",
    ];
    for f in falsy {
        assert_eq!(expr(f), json!(false), "{f}");
    }
    assert_eq!(
        ok("const o = {}; const p = o; return o === p && o == p"),
        json!(true)
    );
}

#[test]
fn variables_scoping_and_const() {
    assert_eq!(ok("let x = 1; { let x = 2; } return x"), json!(1));
    assert_eq!(ok("var x = 1; { var x = 2; } return x"), json!(2));
    assert_eq!(
        ok("function f() { if (true) { var v = 3 } return v } return f()"),
        json!(3)
    );
    let err = eval("const c = 1; c = 2").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Runtime);
    assert!(err.message.contains("constant"), "{}", err.message);
    assert_eq!(
        ok("const c = 1; try { c++ } catch (e) { return e.name }"),
        json!("TypeError")
    );
    assert_eq!(
        eval("return missing").unwrap_err().message,
        "missing is not defined"
    );
    assert_eq!(ok("return typeof missing"), json!("undefined"));
    assert_eq!(
        ok("return hoisted(); function hoisted() { return 'up' }"),
        json!("up")
    );
}

#[test]
fn closures_capture_by_reference() {
    let src = r#"
        function counter() {
            let n = 0;
            return { inc: () => ++n, get: () => n };
        }
        const c = counter();
        c.inc(); c.inc();
        const fns = [];
        for (let i = 0; i < 3; i++) fns.push(() => i);
        let shared = 0;
        const bump = () => { shared += 10 };
        bump();
        return [c.get(), fns.map(f => f()), shared];
    "#;
    assert_eq!(ok(src), json!([2, [0, 1, 2], 10]));
    let adder = "const make = a => b => c => a + b + c; return make(1)(2)(3)";
    assert_eq!(ok(adder), json!(6));
    let recursive = "const fact = n => n <= 1 ? 1 : n * fact(n - 1); return fact(10)";
    assert_eq!(ok(recursive), json!(3628800));
}

#[test]
fn functions_params_and_spread() {
    assert_eq!(
        ok("function f(a, b = a * 2, ...rest) { return [a, b, rest] } return f(1)"),
        json!([1, 2, []])
    );
    assert_eq!(
        ok("function f(a, b = 5, ...rest) { return [a, b, rest] } return f(1, undefined, 3, 4)"),
        json!([1, 5, [3, 4]])
    );
    assert_eq!(
        ok("const f = ({x, y = 2}, [z]) => x + y + z; return f({x: 1}, [3])"),
        json!(6)
    );
    assert_eq!(
        ok("const f = (...xs) => xs.length; return f(...[1, 2], 3, ...'ab')"),
        json!(5)
    );
    assert_eq!(ok("return Math.max(...[3, 9, 2])"), json!(9));
    assert_eq!(
        ok("const f = function named(n) { return n ? named(n - 1) + 1 : 0 }; return f(4)"),
        json!(4)
    );
    assert_eq!(
        ok("const o = { m(x) { return x * 2 }, async n() { return 1 } }; return o.m(4) + o.n()"),
        json!(9)
    );
    assert_eq!(
        ok("const f = async (x) => await x + 1; return await f(1)"),
        json!(2)
    );
    assert_eq!(
        ok("async function g() { return 5 } return await g()"),
        json!(5)
    );
    assert_eq!(ok("function f() {} return f()"), json!(null));
    assert_eq!(ok("return typeof (() => 1)"), json!("function"));
}

#[test]
fn destructuring() {
    let src = r#"
        const {a, b = 2, ...rest} = {a: 1, c: 3, d: 4};
        const [p, , q, ...more] = [10, 20, 30, 40, 50];
        const {n: {deep}, list: [first]} = {n: {deep: 'yes'}, list: ['f']};
        let x = 1, y = 2;
        [x, y] = [y, x];
        const o = {};
        ({k: o.k, z: o.z = 9} = {k: 'K'});
        const out = [];
        for (const [key, value] of Object.entries({u: 1, v: 2})) out.push(key + value);
        for (const {id} of [{id: 7}, {id: 8}]) out.push(id);
        return {a, b, rest, p, q, more, deep, first, x, y, o, out};
    "#;
    assert_eq!(
        ok(src),
        json!({"a": 1, "b": 2, "rest": {"c": 3, "d": 4}, "p": 10, "q": 30, "more": [40, 50],
               "deep": "yes", "first": "f", "x": 2, "y": 1, "o": {"k": "K", "z": 9}, "out": ["u1", "v2", 7, 8]})
    );
    let err = eval("const {a} = null").unwrap_err();
    assert!(err.message.contains("destructure"), "{}", err.message);
}

#[test]
fn template_literals() {
    assert_eq!(
        ok("const n = 3; return `n=${n}, next=${n + 1}`"),
        json!("n=3, next=4")
    );
    assert_eq!(
        ok("return `outer ${`inner ${1 + 1} ${`deepest`}`} end`"),
        json!("outer inner 2 deepest end")
    );
    assert_eq!(
        ok("return `obj: ${ {a: 1}.a } ${[1, 2]}`"),
        json!("obj: 1 1,2")
    );
    assert_eq!(
        ok(r#"return `line1\nline2\t\u{41}\x42\u0043 \${x} \\`"#),
        json!("line1\nline2\tABC ${x} \\")
    );
    assert_eq!(ok("return `multi\nline`"), json!("multi\nline"));
    assert_eq!(ok("return ``"), json!(""));
}

#[test]
fn strings_and_escapes() {
    assert_eq!(
        expr(r#"'it\'s' + "\"q\"" + '\u{1F600}'.length + '\uD83D\uDE00'"#),
        json!("it's\"q\"1😀")
    );
    assert_eq!(
        expr(
            r#"'a\
b'"#
        ),
        json!("ab")
    );
    assert_eq!(expr("'héllo'.length"), json!(5));
    assert_eq!(expr("'abc'[1] + 'abc'.at(-1)"), json!("bc"));
}

#[test]
fn control_flow() {
    let src = r#"
        const out = [];
        for (let i = 0; i < 10; i++) {
            if (i % 2) continue;
            if (i > 6) break;
            out.push(i);
        }
        let j = 0;
        while (true) { if (++j >= 3) break }
        let k = 0;
        do { k++ } while (k < 5)
        outer: for (const a of [1, 2, 3]) {
            for (const b of [1, 2, 3]) {
                if (b === 2) continue outer;
                if (a === 3) break outer;
                out.push(a * 10 + b);
            }
        }
        const keys = [];
        for (const key in {x: 1, y: 2}) keys.push(key);
        for (const idx in ['a', 'b']) keys.push(idx);
        for (var v = 0, w = 10; v < w; v += 5) keys.push(v);
        return {out, j, k, keys};
    "#;
    assert_eq!(
        ok(src),
        json!({"out": [0, 2, 4, 6, 11, 21], "j": 3, "k": 5, "keys": ["x", "y", "0", "1", 0, 5]})
    );
}

#[test]
fn switch_statement() {
    let src = r#"
        function kind(x) {
            switch (x) {
                case 1:
                case 2: return 'small';
                case 'a': { let r = 'letter'; return r }
                default: return 'other';
                case 10: return 'ten';
            }
        }
        let fall = [];
        switch (3) { case 3: fall.push(3); case 4: fall.push(4); break; case 5: fall.push(5) }
        return [kind(1), kind(2), kind('a'), kind(10), kind('1'), fall];
    "#;
    assert_eq!(
        ok(src),
        json!(["small", "small", "letter", "ten", "other", [3, 4]])
    );
}

#[test]
fn objects_and_arrays_literals() {
    let src = r#"
        const key = 'dyn';
        const base = {a: 1, b: 2};
        const o = {...base, b: 3, [key + 'Key']: true, 'quoted key': 1, 42: 'n', nested: {x: [1, {y: 2}]}};
        o.added = 'later';
        o['bracket'] = 5;
        const alias = o;
        alias.a = 100;
        const arr = [1, , 3, ...[4, 5]];
        arr[7] = 8;
        const ks = Object.keys(o);
        delete o.bracket;
        return {o, arr, ks, len: arr.length, has: 'a' in o, missing: 'zz' in o, idx: 0 in arr};
    "#;
    let v = ok(src);
    assert_eq!(v["o"]["a"], json!(100));
    assert_eq!(v["o"]["dynKey"], json!(true));
    assert_eq!(v["o"]["nested"]["x"][1]["y"], json!(2));
    assert!(v["o"].get("bracket").is_none());
    assert_eq!(v["arr"], json!([1, null, 3, 4, 5, null, null, 8]));
    assert_eq!(
        v["ks"],
        json!([
            "a",
            "b",
            "dynKey",
            "quoted key",
            "42",
            "nested",
            "added",
            "bracket"
        ])
    );
    assert_eq!(v["len"], json!(8));
    assert_eq!(
        (v["has"].clone(), v["missing"].clone(), v["idx"].clone()),
        (json!(true), json!(false), json!(true))
    );
    assert_eq!(
        ok("const a = [1, 2, 3, 4]; a.length = 2; return a"),
        json!([1, 2])
    );
}

#[test]
fn operators_assignment_and_optional_chaining() {
    let src = r#"
        let a = 5; a += 2; a -= 1; a *= 3; a /= 2; a %= 5; a **= 2;
        let n = null; n ??= 'set'; let t = 'keep'; t ??= 'no';
        let o1 = 0; o1 ||= 7; let a1 = 1; a1 &&= 9;
        const obj = {count: 1, inner: {list: [1, 2]}};
        obj.count += 1; obj.count++; ++obj.count;
        const post = obj.count--;
        const opt = [obj?.inner?.list?.[1], obj.nope?.deep.deeper, obj.fn?.(), obj.inner?.list.length];
        const ternary = a > 3 ? (a > 100 ? 'huge' : 'big') : 'small';
        const seq = (1, 2, 3);
        return {a, n, t, o1, a1, count: obj.count, post, opt, ternary, seq, v: void 0, nn: null ?? 0 ?? 1, ao: 0 || null || 'x' && 'y'};
    "#;
    assert_eq!(
        ok(src),
        json!({"a": 16, "n": "set", "t": "keep", "o1": 7, "a1": 9, "count": 3, "post": 4,
               "opt": [2, null, null, 2], "ternary": "big", "seq": 3, "nn": 0, "ao": "y"})
    );
}

#[test]
fn typeof_names() {
    assert_eq!(
        ok(
            "return [1, 'a', null, undefined, {}, [], () => 1, true, Math.max, JSON, String].map(x => typeof x)"
        ),
        json!([
            "number",
            "string",
            "object",
            "undefined",
            "object",
            "object",
            "function",
            "boolean",
            "function",
            "object",
            "function"
        ])
    );
}

#[test]
fn automatic_semicolon_insertion() {
    let src = "let a = 1\nlet b = a\n+1\nconst f = () => {\n  return\n  42\n}\nlet c = 0\nc++\nreturn [a, b, f(), c]";
    assert_eq!(ok(src), json!([1, 2, null, 1]));
    assert_eq!(ok("const x = 1; const y = 2\nreturn x + y"), json!(3));
}

#[test]
fn comments_and_shebang() {
    assert_eq!(
        ok("#!/usr/bin/env node\n// line\n/* block\n */ return 1 /* tail */"),
        json!(1)
    );
}

#[test]
fn objects_are_references() {
    let src =
        "const a = {list: []}; const b = a; b.list.push(1); const c = [a, a]; c[0].x = 2; return a";
    assert_eq!(ok(src), json!({"list": [1], "x": 2}));
}

#[test]
fn top_level_return_and_null_result() {
    assert_eq!(ok("1 + 1"), json!(null));
    assert_eq!(ok("return undefined"), json!(null));
    assert_eq!(
        ok("return {f: () => 1, u: undefined, n: NaN, i: Infinity}"),
        json!({"n": null, "i": null})
    );
}
