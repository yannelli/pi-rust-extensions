mod common;

use common::{ansi, assert_balanced, plain};

fn one(markdown: &str) -> String {
    plain(markdown, 200).join("\n")
}

#[test]
fn emphasis_markers_are_removed() {
    assert_eq!(one("*a* _b_ **c** __d__ ***e*** ~~f~~"), "a b c d e f");
}

#[test]
fn emphasis_styles() {
    let line = ansi("*a* **b** ***c*** ~~d~~ `e`", 80).join("");
    assert_eq!(
        line,
        "\x1b[3ma\x1b[23m \x1b[1mb\x1b[22m \x1b[1m\x1b[3mc\x1b[23m\x1b[22m \
         \x1b[9md\x1b[29m \x1b[33me\x1b[39m"
    );
}

#[test]
fn intraword_underscores_do_not_italicize() {
    assert_eq!(
        one("snake_case_words and __init__"),
        "snake_case_words and init"
    );
    let line = ansi("snake_case_words", 80).join("");
    assert_eq!(line, "snake_case_words");
    assert_eq!(one("intra*word*star"), "intrawordstar");
}

#[test]
fn unclosed_or_unflanked_emphasis_is_literal() {
    assert_eq!(one("an *open"), "an *open");
    assert_eq!(one("**bold"), "**bold");
    assert_eq!(one("a * b * c"), "a * b * c");
    assert_eq!(one("~single~ ~~~three~~~"), "~single~ ~~~three~~~");
    assert_eq!(one("**a*"), "*a");
}

#[test]
fn nested_emphasis() {
    let line = ansi("**bold *both* bold**", 80).join("");
    assert_eq!(
        line,
        "\x1b[1mbold \x1b[22m\x1b[1m\x1b[3mboth\x1b[23m\x1b[22m\x1b[1m bold\x1b[22m"
    );
}

#[test]
fn code_spans() {
    assert_eq!(one("`a` ``b ` c`` ` d ` `unclosed"), "a b ` c d `unclosed");
    assert_eq!(one("`*no* [x](y)`"), "*no* [x](y)");
}

#[test]
fn links() {
    assert_eq!(one("[text](https://x.io)"), "text (https://x.io)");
    assert_eq!(one("[https://x.io](https://x.io)"), "https://x.io");
    assert_eq!(one("[t](<a b> \"title\")"), "t (a b)");
    assert_eq!(one("[*em*](u)"), "em (u)");
    assert_eq!(one("[no link] (u)"), "[no link] (u)");
    let line = ansi("[t](u)", 80).join("");
    assert_eq!(line, "\x1b[34mt (u)\x1b[39m");
}

#[test]
fn autolinks_and_images() {
    assert_eq!(one("<https://a.b/c?d>"), "https://a.b/c?d");
    assert_eq!(one("<me@x.io>"), "me@x.io");
    assert_eq!(one("<not a link>"), "<not a link>");
    assert_eq!(one("![a cat](cat.png)"), "[image: a cat]");
}

#[test]
fn escapes_and_entities() {
    assert_eq!(one(r"\*a\* \_b\_ \` \\ \q"), r"*a* _b_ ` \ \q");
    assert_eq!(
        one("&amp; &lt; &gt; &quot; &#39; &#x41; &nbsp;| &copy;"),
        "& < > \" ' A \u{a0}| &copy;"
    );
}

#[test]
fn control_characters_are_dropped() {
    assert_eq!(one("a\x1b[31mb\x07c"), "a[31mbc");
}

#[test]
fn inline_styles_balance_across_wrapped_lines() {
    let out = ansi(
        "**one two three four** and *five six seven* `eight nine ten`",
        10,
    );
    assert!(out.len() > 3);
    assert_balanced(&out);
    assert_eq!(out[0], "\x1b[1mone two\x1b[22m");
    assert_eq!(out[1], "\x1b[1mthree four\x1b[22m");
}
