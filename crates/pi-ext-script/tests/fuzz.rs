//! Garbage and mutated input must never panic, hang, or overflow the stack.

use pi_ext_script::{Cx, Host, Limits, RunOptions, ScriptError, Val, compile, run, schema};

struct Echo;

impl Host for Echo {
    fn call(&mut self, _name: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        match args.first() {
            Some(f) if f.is_callable() => cx.call_with_host(self, f, vec![Val::Num(1.0)]),
            Some(v) => Ok(v.clone()),
            None => Err(cx.error("no args")),
        }
    }
}

/// Deterministic xorshift generator so failures reproduce.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const TOKENS: &[&str] = &[
    "let ",
    "const ",
    "var ",
    "x",
    "y",
    "f",
    "=",
    "==",
    "===",
    "=>",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ";",
    ",",
    ".",
    "?.",
    "?",
    ":",
    "+",
    "-",
    "*",
    "/",
    "%",
    "**",
    "!",
    "&&",
    "||",
    "??",
    "...",
    "`",
    "${",
    "'",
    "\"",
    "\\",
    "/re/g",
    "1",
    "0.5",
    "1e3",
    "0x",
    "function ",
    "return ",
    "if ",
    "else ",
    "for ",
    "of ",
    "in ",
    "while ",
    "do ",
    "try ",
    "catch ",
    "finally ",
    "throw ",
    "switch ",
    "case ",
    "default:",
    "break ",
    "continue ",
    "new Error('e')",
    "async ",
    "await ",
    "typeof ",
    "\n",
    " ",
    "agent",
    "[1,2,3]",
    "{a:1}",
    ".map(",
    ".push(",
    "JSON.stringify(",
    "'s'.repeat(",
    "x++",
    "--y",
    "/*",
    "*/",
    "//",
    "label:",
    "delete ",
    "void ",
    "null",
    "undefined",
    "true",
    "NaN",
    "Infinity",
    "é",
    "\u{1F600}",
    "#",
];

const SEEDS: &[&str] = &[
    "const xs = [3, 1, 2]; xs.sort((a, b) => a - b); return xs.map(x => `${x}`).join(',')",
    "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } return fib(10)",
    "let o = {a: {b: [1, {c: 2}]}}; const {a: {b: [, {c}]}} = o; return c",
    "try { throw new Error('x') } catch (e) { return e.message } finally { }",
    "const r = await agent(x => x + 1); return 'ab'.replace(/b/g, m => m.toUpperCase())",
    "let s = 0; for (let i = 0; i < 10; i++) { if (i % 2) continue; s += i } return s",
    "switch (1) { case 1: return [...'abc'].reverse(); default: return null }",
];

fn exercise(src: &str) {
    let limits = Limits {
        max_steps: 20_000,
        max_depth: 50,
        max_string_bytes: 64 * 1024,
        max_items: 2_000,
    };
    if let Ok(program) = compile(src) {
        let options = RunOptions {
            globals: vec![("x", serde_json::json!({"k": [1, "two", null]}))],
            host_functions: vec!["agent", "log"],
            limits,
        };
        let _ = run(&program, &mut Echo, options);
    }
    let _ = schema::extract_json(src);
    let _ = pi_ext_script::regex::Regex::new(src).map(|re| re.is_match(src));
}

fn fuzz_cases() -> Vec<String> {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut cases = Vec::new();
    for _ in 0..1500 {
        let n = 1 + rng.below(40);
        cases.push((0..n).map(|_| TOKENS[rng.below(TOKENS.len())]).collect());
    }
    for _ in 0..500 {
        let n = rng.below(80);
        cases.push(
            (0..n)
                .map(|_| char::from_u32((rng.below(0x80) + 1) as u32).unwrap_or('?'))
                .collect(),
        );
    }
    for seed in SEEDS {
        let chars: Vec<char> = seed.chars().collect();
        for _ in 0..200 {
            let mut c = chars.clone();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(c.len().max(1));
                match rng.below(3) {
                    0 if !c.is_empty() => {
                        c.remove(at.min(c.len() - 1));
                    }
                    1 => c.insert(
                        at.min(c.len()),
                        TOKENS[rng.below(TOKENS.len())]
                            .chars()
                            .next()
                            .unwrap_or(' '),
                    ),
                    _ => c.truncate(at),
                }
            }
            cases.push(c.into_iter().collect());
        }
        cases.push(seed.to_string());
    }
    cases
}

#[test]
fn garbage_input_never_panics() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            for case in fuzz_cases() {
                exercise(&case);
            }
        })
        .expect("spawn fuzz thread");
    assert!(handle.join().is_ok(), "a fuzz case panicked or overflowed");
}
