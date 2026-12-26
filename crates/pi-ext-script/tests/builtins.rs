mod common;

use common::{eval, expr, ok};
use serde_json::json;

#[test]
fn json_stringify_and_parse() {
    assert_eq!(
        expr("JSON.stringify({a: [1, 'x', null, true], b: {c: 1.5}})"),
        json!(r#"{"a":[1,"x",null,true],"b":{"c":1.5}}"#)
    );
    assert_eq!(
        expr("JSON.stringify({a: 1, b: [1, 2], e: [], o: {}}, null, 2)"),
        json!("{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ],\n  \"e\": [],\n  \"o\": {}\n}")
    );
    assert_eq!(
        expr("JSON.stringify([undefined, () => 1, NaN])"),
        json!("[null,null,null]")
    );
    assert_eq!(
        expr("JSON.stringify({u: undefined, f() {}, s: 'q\"\\n'})"),
        json!(r#"{"s":"q\"\n"}"#)
    );
    assert_eq!(expr("JSON.stringify('x', null, '--')"), json!("\"x\""));
    assert_eq!(expr("JSON.stringify(undefined)"), json!(null));
    assert_eq!(
        expr("JSON.stringify({a: [1]}, null, '\\t')"),
        json!("{\n\t\"a\": [\n\t\t1\n\t]\n}")
    );
    assert_eq!(
        expr("JSON.parse('{\"a\": [1, 2.5, \"s\", null, false]}').a[1]"),
        json!(2.5)
    );
    assert_eq!(expr("JSON.parse(JSON.stringify({k: 'v'})).k"), json!("v"));
    assert_eq!(
        ok("try { JSON.parse('{bad') } catch (e) { return e.name }"),
        json!("SyntaxError")
    );
    assert_eq!(
        ok("const a = {}; a.self = a; try { JSON.stringify(a) } catch (e) { return e.message }"),
        json!("converting circular structure to JSON")
    );
}

#[test]
fn math() {
    assert_eq!(
        expr(
            "[Math.abs(-2), Math.min(3, 1, 2), Math.max(3, 1, 2), Math.floor(1.7), Math.ceil(1.2), Math.round(2.5), Math.round(-2.5), Math.round(0.49999999999999994), Math.trunc(-1.7), Math.sign(-3), Math.pow(2, 8), Math.sqrt(16), Math.cbrt(27), Math.log(Math.E), Math.exp(0), Math.log2(8), Math.log10(1000), Math.hypot(3, 4)]"
        ),
        json!([2, 1, 3, 1, 2, 3, -2, 0, -1, -1, 256, 4, 3, 1, 1, 3, 3, 5])
    );
    assert_eq!(expr("Math.PI.toFixed(5)"), json!("3.14159"));
    assert_eq!(expr("String(Math.max())"), json!("-Infinity"));
    assert_eq!(expr("isNaN(Math.max(1, NaN))"), json!(true));
    assert_eq!(expr("typeof Math.random"), json!("undefined"));
}

#[test]
fn object_statics() {
    let src = r#"
        const o = {a: 1, b: 2};
        const t = Object.assign({}, o, {c: 3}, null);
        return [Object.keys(o), Object.values(o), Object.entries(o), t,
                Object.fromEntries([['x', 1], ['y', [2]]]), Object.freeze(o) === o,
                Object.keys([5, 6]), Object.keys('ab'), o.hasOwnProperty('a'), o.hasOwnProperty('z')];
    "#;
    assert_eq!(
        ok(src),
        json!([["a", "b"], [1, 2], [["a", 1], ["b", 2]], {"a": 1, "b": 2, "c": 3}, {"x": 1, "y": [2]}, true, ["0", "1"], ["0", "1"], true, false])
    );
    assert!(eval("Object.keys(null)").is_err());
}

#[test]
fn array_statics_and_constructors() {
    assert_eq!(
        expr("[Array.isArray([]), Array.isArray({}), Array.isArray('a')]"),
        json!([true, false, false])
    );
    assert_eq!(expr("Array.from([1, 2], x => x * 2)"), json!([2, 4]));
    assert_eq!(
        expr("Array.from({length: 3}, (_, i) => i * i)"),
        json!([0, 1, 4])
    );
    assert_eq!(expr("Array.from('abc')"), json!(["a", "b", "c"]));
    assert_eq!(expr("Array.from(3).length"), json!(3));
    assert_eq!(expr("Array(3).fill(0)"), json!([0, 0, 0]));
    assert_eq!(
        ok("try { new Array(1) } catch (e) { return e.name }"),
        json!("TypeError")
    );
}

#[test]
fn array_methods() {
    let src = r#"
        const a = [1, 2, 3];
        const pushed = a.push(4, 5);
        const popped = a.pop();
        const shifted = a.shift();
        const unshifted = a.unshift(0);
        const r = {pushed, popped, shifted, unshifted, a: [...a]};
        const b = [1, 2, 3, 4, 5];
        r.slice = [b.slice(1, 3), b.slice(-2), b.slice()];
        const c = [1, 2, 3, 4, 5];
        r.spliced = c.splice(1, 2, 'x', 'y', 'z');
        r.c = c;
        const d = [1, 2, 3];
        r.spliceTail = d.splice(1);
        r.d = d;
        r.concat = [1].concat([2, [3]], 4);
        r.join = [1, null, undefined, 'a'].join('-') + '|' + [1, 2].join() + '|' + [[1, 2], 3].toString();
        r.map = [1, 2, 3].map((x, i, arr) => x * i + arr.length);
        r.filter = [1, 2, 3, 4].filter(x => x % 2 === 0);
        r.reduce = [1, 2, 3].reduce((s, x) => s + x, 10) + [[1], [2]].reduce((s, x) => s.concat(x)).length;
        r.reduceRight = ['a', 'b', 'c'].reduceRight((s, x) => s + x);
        r.find = [[5, 12, 8].find(x => x > 6), [5].find(x => x > 6), [5, 12, 8].findIndex(x => x > 6), [5, 12, 8].findLast(x => x > 6), [1].findIndex(x => x > 6)];
        r.someEvery = [[1, 2].some(x => x > 1), [1, 2].every(x => x > 1), [].every(x => false), [].some(x => true)];
        r.search = [[1, NaN].includes(NaN), [1, NaN].indexOf(NaN), [1, 2, 1].indexOf(1, 1), [1, 2, 1].lastIndexOf(1), ['a'].includes('b')];
        r.flat = [[1, [2, [3, [4]]]].flat(), [1, [2, [3, [4]]]].flat(Infinity), [1, 2].flatMap(x => [x, x * 10])];
        let seen = 0;
        [1, 2, 3].forEach(x => { seen += x });
        r.seen = seen;
        r.reverse = [1, 2, 3].reverse();
        r.fill = [1, 2, 3, 4].fill(0, 1, -1);
        r.at = [[1, 2, 3].at(0), [1, 2, 3].at(-1), [1].at(5)];
        r.iter = [[...['a', 'b'].keys()], ['a', 'b'].entries(), [...[7].values()]];
        return r;
    "#;
    assert_eq!(
        ok(src),
        json!({
            "pushed": 5, "popped": 5, "shifted": 1, "unshifted": 4, "a": [0, 2, 3, 4],
            "slice": [[2, 3], [4, 5], [1, 2, 3, 4, 5]],
            "spliced": [2, 3], "c": [1, "x", "y", "z", 4, 5],
            "spliceTail": [2, 3], "d": [1],
            "concat": [1, 2, [3], 4],
            "join": "1---a|1,2|1,2,3",
            "map": [3, 5, 9],
            "filter": [2, 4],
            "reduce": 18,
            "reduceRight": "cba",
            "find": [12, null, 1, 8, -1],
            "someEvery": [true, false, true, false],
            "search": [true, -1, 2, 2, false],
            "flat": [[1, 2, [3, [4]]], [1, 2, 3, 4], [1, 10, 2, 20]],
            "seen": 6,
            "reverse": [3, 2, 1],
            "fill": [1, 0, 0, 4],
            "at": [1, 3, null],
            "iter": [[0, 1], [[0, "a"], [1, "b"]], [7]]
        })
    );
    assert_eq!(
        ok("try { [].reduce((a, b) => a) } catch (e) { return e.name }"),
        json!("TypeError")
    );
}

#[test]
fn sort_default_comparator_and_stability() {
    assert_eq!(
        expr("[10, 9, 1, 100, undefined, 'b', 'a'].sort()"),
        json!([1, 10, 100, 9, "a", "b", null])
    );
    assert_eq!(expr("[3, 1, 2].sort((a, b) => b - a)"), json!([3, 2, 1]));
    let stable = r#"
        const people = [];
        for (let i = 0; i < 50; i++) people.push({age: i % 5, id: i});
        people.sort((x, y) => x.age - y.age);
        let ok = true;
        for (let i = 1; i < people.length; i++) {
            const p = people[i - 1], q = people[i];
            if (p.age > q.age || (p.age === q.age && p.id > q.id)) ok = false;
        }
        return ok;
    "#;
    assert_eq!(ok(stable), json!(true));
    assert_eq!(
        ok("const a = [2, 1]; const b = a.sort(); return a === b"),
        json!(true)
    );
    assert_eq!(ok("return [3, 1, 2].sort(() => NaN)"), json!([3, 1, 2]));
    assert_eq!(
        ok("try { [2, 1].sort(() => { throw new Error('cmp') }) } catch (e) { return e.message }"),
        json!("cmp")
    );
}

#[test]
fn string_methods() {
    let src = r#"
        const s = '  Hello, World  ';
        const t = 'Hello, World';
        return {
            trim: [s.trim(), s.trimStart(), s.trimEnd()],
            slice: [t.slice(7), t.slice(-5, -1), t.substring(5, 0), t.substr(-5, 3), t.slice(3, 1)],
            caseMap: [t.toUpperCase(), t.toLowerCase()],
            tests: [t.includes('World'), t.startsWith('Hell'), t.endsWith('ld'), t.startsWith('World', 7), t.endsWith('Hello', 5)],
            idx: [t.indexOf('o'), t.lastIndexOf('o'), t.indexOf('o', 5), t.indexOf('zz')],
            split: ['a,b,,c'.split(','), 'abc'.split(''), 'a b'.split(), 'a1b2c'.split(/\d/), 'a,b,c'.split(',', 2), 'a1b'.split(/(\d)/), ''.split(',')],
            replace: ['aaa'.replace('a', 'b'), 'aaa'.replaceAll('a', 'b'), 'a-b-c'.replace(/-/g, '+'), 'abc'.replace(/b/, '[$&]'), 'x1y2'.replace(/(\d)/g, (m, d) => d * 2), 'John Smith'.replace(/(\w+) (\w+)/, '$2 $1')],
            pad: ['5'.padStart(3, '0'), 'ab'.padEnd(5, 'xy'), 'abc'.padStart(2), '7'.padStart(3)],
            misc: ['ab'.repeat(3), 'abc'.charAt(1), 'abc'.charCodeAt(0), 'abc'.at(-1), 'a'.concat('b', 1), 'b'.localeCompare('a'), 'x'.toString()],
            match: ['a1b22'.match(/\d+/g), 'a1b22'.match(/(\d)(\d)/), 'abc'.match(/z/), 'abc'.search(/c/), [...'a1b2'.matchAll(/\d/g)].map(m => m[0])],
            unicode: ['héllo'.slice(1, 3), 'héllo'.toUpperCase(), 'héllo'.indexOf('l')],
        };
    "#;
    assert_eq!(
        ok(src),
        json!({
            "trim": ["Hello, World", "Hello, World  ", "  Hello, World"],
            "slice": ["World", "Worl", "Hello", "Wor", ""],
            "caseMap": ["HELLO, WORLD", "hello, world"],
            "tests": [true, true, true, true, true],
            "idx": [4, 8, 8, -1],
            "split": [["a", "b", "", "c"], ["a", "b", "c"], ["a b"], ["a", "b", "c"], ["a", "b"], ["a", "1", "b"], [""]],
            "replace": ["baa", "bbb", "a+b+c", "a[b]c", "x2y4", "Smith John"],
            "pad": ["005", "abxyx", "abc", "  7"],
            "misc": ["ababab", "b", 97, "c", "ab1", 1, "x"],
            "match": [["1", "22"], ["22", "2", "2"], null, 2, ["1", "2"]],
            "unicode": ["él", "HÉLLO", 2]
        })
    );
}

#[test]
fn number_and_global_functions() {
    let src = r#"
        return [
            Number('42'), Number(''), Number('0x10'), Number(null), Number([7]), isNaN(Number('x')),
            String(12.5), String(null), String([1, [2, 3]]), String({}), Boolean(''), Boolean('0'),
            Number.isInteger(5), Number.isInteger(5.5), Number.isInteger('5'), Number.isFinite(1 / 0), Number.isFinite('1'),
            isNaN('abc'), isFinite('12'), parseInt('42px'), parseInt('ff', 16), parseInt('0x1A'), isNaN(parseInt('px')),
            parseFloat('3.75kg'), parseFloat('.5'), (1.005).toFixed(2), (2.5).toFixed(0), (1234.5678).toFixed(1), (0).toFixed(2),
            (255).toString(16), (5).toString(2), (1e21).toFixed(2), Number.MAX_SAFE_INTEGER, Number.isSafeInteger(2 ** 53),
            (-1.5).toFixed(0), String(Number('1e-7'))
        ];
    "#;
    assert_eq!(
        ok(src),
        json!([
            42,
            0,
            16,
            0,
            7,
            true,
            "12.5",
            "null",
            "1,2,3",
            "[object Object]",
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            true,
            true,
            42,
            255,
            26,
            true,
            3.75,
            0.5,
            "1.00",
            "3",
            "1234.6",
            "0.00",
            "ff",
            "101",
            "1e+21",
            9007199254740991i64,
            false,
            "-2",
            "1e-7"
        ])
    );
}

#[test]
fn promises_are_already_resolved() {
    let src = r#"
        const all = await Promise.all([1, Promise.resolve(2), 3]);
        const settled = await Promise.allSettled(['a']);
        return [all, settled, await Promise.resolve('r')];
    "#;
    assert_eq!(
        ok(src),
        json!([[1, 2, 3], [{"status": "fulfilled", "value": "a"}], "r"])
    );
}

#[test]
fn errors_and_instanceof() {
    let src = r#"
        const e = new Error('boom');
        const t = new TypeError('bad type');
        const plain = Error('no new');
        const empty = new Error();
        return [e.message, e.name, String(e), t.name, String(t), plain.message, empty.message, e instanceof Error,
                t instanceof Error, t instanceof TypeError, e instanceof TypeError, [] instanceof Array, ({}) instanceof Object];
    "#;
    assert_eq!(
        ok(src),
        json!([
            "boom",
            "Error",
            "Error: boom",
            "TypeError",
            "TypeError: bad type",
            "no new",
            "",
            true,
            true,
            true,
            false,
            true,
            true
        ])
    );
}

#[test]
fn console_is_ignored_without_log_host() {
    assert_eq!(
        ok(
            "console.log('x', 1); console.warn('w'); console.error('e'); console.info('i'); return 1"
        ),
        json!(1)
    );
}

#[test]
fn sandbox_has_no_ambient_globals() {
    for name in [
        "eval",
        "Function",
        "globalThis",
        "Date",
        "require",
        "process",
        "setTimeout",
        "fetch",
        "window",
    ] {
        assert_eq!(
            expr(&format!("typeof {name}")),
            json!("undefined"),
            "{name}"
        );
    }
    assert_eq!(ok("Math.floor = () => 0; return Math.floor(5.5)"), json!(0));
    assert_eq!(
        ok("return Math.floor(5.5)"),
        json!(5),
        "global mutation must not leak across runs"
    );
}

#[test]
fn bound_method_values() {
    assert_eq!(
        ok("const a = []; const push = a.push; push(1, 2); return a"),
        json!([1, 2])
    );
    assert_eq!(
        ok("return ['1', '2', 'x'].map(Number)"),
        json!([1, 2, null])
    );
    assert_eq!(
        ok("return [0, 1, '', 'a'].filter(Boolean)"),
        json!([1, "a"])
    );
    assert_eq!(ok("return [1, 2].map(String)"), json!(["1", "2"]));
}
