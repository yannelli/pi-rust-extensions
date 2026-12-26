mod common;

use common::ok;
use pi_ext_script::regex::Regex;
use serde_json::json;

fn find(p: &str, s: &str) -> Option<(usize, usize)> {
    Regex::new(p).unwrap_or_else(|e| panic!("{p}: {e}")).find(s)
}

fn flags(p: &str, f: &str, s: &str) -> bool {
    Regex::with_flags(p, f)
        .unwrap_or_else(|e| panic!("{p}: {e}"))
        .is_match(s)
}

#[test]
fn literals_dot_anchors_alternation() {
    assert_eq!(find("lo w", "hello world"), Some((3, 7)));
    assert_eq!(find("h.llo", "hallo"), Some((0, 5)));
    assert_eq!(find("^abc", "xabc"), None);
    assert_eq!(find("abc$", "abcx"), None);
    assert_eq!(find("^$", ""), Some((0, 0)));
    assert_eq!(find("cat|dog", "hotdog"), Some((3, 6)));
    assert_eq!(find("gr(a|e)y", "grey"), Some((0, 4)));
    assert_eq!(find("(?:ab)+", "xababab"), Some((1, 7)));
    assert_eq!(
        find("é.", "café!"),
        Some((3, 6)),
        "byte offsets over multi-byte chars"
    );
}

#[test]
fn quantifiers_greedy_lazy_counted() {
    assert_eq!(find("a*", "aaab"), Some((0, 3)));
    assert_eq!(find("a+", "baaa"), Some((1, 4)));
    assert_eq!(find("colou?r", "color"), Some((0, 5)));
    assert_eq!(find("<.+>", "<a><b>"), Some((0, 6)));
    assert_eq!(find("<.+?>", "<a><b>"), Some((0, 3)));
    assert_eq!(find("a*?b", "aaab"), Some((0, 4)));
    assert_eq!(find("ab??", "ab"), Some((0, 1)));
    assert_eq!(find("\\d{3}", "12 345"), Some((3, 6)));
    assert_eq!(find("\\d{2,}", "1 22 333"), Some((2, 4)));
    assert_eq!(find("x{1,2}", "xxx"), Some((0, 2)));
    assert_eq!(find("x{1,2}?", "xxx"), Some((0, 1)));
    assert_eq!(find("(a|ab)(c|bcd)(d*)", "abcd"), Some((0, 4)));
}

#[test]
fn classes_and_escapes() {
    assert_eq!(find("[abc]+", "xxbcay"), Some((2, 5)));
    assert_eq!(find("[a-z0-9_]+", "AB_c9!"), Some((2, 5)));
    assert_eq!(find("[^0-9]+", "12ab3"), Some((2, 4)));
    assert_eq!(find("[-.]", "a.b"), Some((1, 2)));
    assert_eq!(find("[\\d.]+", "v1.25"), Some((1, 5)));
    assert_eq!(find("\\w+", "  hi_9 "), Some((2, 6)));
    assert_eq!(find("\\W", "ab-c"), Some((2, 3)));
    assert_eq!(find("\\s+", "a \t\nb"), Some((1, 4)));
    assert_eq!(find("\\S+", "  xy "), Some((2, 4)));
    assert_eq!(find("\\D+", "12ab"), Some((2, 4)));
    assert_eq!(find("\\bis\\b", "this is"), Some((5, 7)));
    assert_eq!(find("\\Bis", "this"), Some((2, 4)));
    assert_eq!(find("a\\.b\\\\c\\/d", "a.b\\c/d"), Some((0, 7)));
    assert_eq!(find("\\n\\t", "x\n\ty"), Some((1, 3)));
    assert_eq!(find("\\x41\\u0042\\u{43}", "ABC"), Some((0, 3)));
    assert_eq!(find("[]", "a"), None);
    assert_eq!(
        find("\\$\\^\\(\\)\\[\\]\\{\\}\\|\\?\\*\\+", "$^()[]{}|?*+"),
        Some((0, 12))
    );
}

#[test]
fn flags_i_m_s() {
    assert!(flags("hello", "i", "HeLLo"));
    assert!(flags("[a-z]+$", "i", "ABC"));
    assert!(!flags("hello", "", "HeLLo"));
    assert!(flags("^two", "m", "one\ntwo"));
    assert!(flags("one$", "m", "one\ntwo"));
    assert!(!flags("one$", "", "one\ntwo"));
    assert!(flags("a.b", "s", "a\nb"));
    assert!(!flags("a.b", "", "a\nb"));
    assert!(Regex::with_flags("x", "g").unwrap().is_global());
    assert!(Regex::with_flags("x", "gg").is_err());
}

#[test]
fn lookahead_and_empty_loops() {
    assert_eq!(find("\\d+(?=px)", "10em 20px"), Some((5, 7)));
    assert_eq!(find("\\d+(?!px|\\d)", "10px 20em"), Some((5, 7)));
    assert_eq!(find("^(?=.*[A-Z])(?=.*\\d).{6,}$", "abcD12"), Some((0, 6)));
    assert_eq!(find("^(?=.*[A-Z])(?=.*\\d).{6,}$", "abcd12"), None);
    assert_eq!(find("(a?)*$", "aa"), Some((0, 2)));
    assert_eq!(find("(?:)*x", "x"), Some((0, 1)));
}

#[test]
fn invalid_patterns_are_errors() {
    for bad in [
        "(abc", "abc)", "[a-", "a{2,1}", "?", "+a", "(?<=x)", "\\2", "[z-a]", "a{2000}",
    ] {
        assert!(Regex::new(bad).is_err(), "{bad} should not compile");
    }
}

#[test]
fn backtracking_budget_prevents_hangs() {
    let started = std::time::Instant::now();
    let re = Regex::new("^(a|a)*$").unwrap();
    let input = format!("{}b", "a".repeat(64));
    assert!(!re.is_match(&input));
    assert!(re.captures_at(&input, 0).is_err());
    assert!(started.elapsed().as_secs() < 10);
}

#[test]
fn script_regex_literals() {
    let src = r#"
        const re = /(\w+)@(\w+)\.com/i;
        const m = 'Mail: Bob@Example.com'.match(re);
        return {
            test: [/^\d+$/.test('123'), /^\d+$/.test('12a'), /a/i.test('A')],
            props: [re.source, re.flags, /x/g.global],
            match: m,
            exec: /b(.)/.exec('abcbd'),
            none: /z/.exec('abc'),
            split: 'a, b,c'.split(/,\s*/),
            replace: 'aaa'.replace(/a/g, (m, off) => off),
            div: 10 / 2 / 5,
            str: String(/a\/b/g),
            classes: 'x [y] z'.replace(/[[\]]/g, ''),
        };
    "#;
    assert_eq!(
        ok(src),
        json!({
            "test": [true, false, true],
            "props": ["(\\w+)@(\\w+)\\.com", "i", true],
            "match": ["Bob@Example.com", "Bob", "Example"],
            "exec": ["bc", "c"],
            "none": null,
            "split": ["a", "b", "c"],
            "replace": "012",
            "div": 1,
            "str": "/a\\/b/g",
            "classes": "x y z"
        })
    );
}
