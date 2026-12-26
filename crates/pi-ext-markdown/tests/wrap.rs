mod common;

use common::{ansi, assert_balanced, assert_fits, lines, plain};
use pi_ext_markdown::wrap_plain;

const DOC: &str = "# A heading that is long enough to wrap around\n\n\
Some **bold text that spans** several words, *italic too*, `code spans`, \
~~struck words~~, and a [link with text](https://example.com/a/very/long/path/name) \
plus averyveryverylongwordthatcannotfitanywhere at all.\n\n\
> A quote with *emphasis* that keeps going for a while.\n> > Nested quote text here.\n\n\
- item one with enough words to wrap\n  - nested item **with bold** words\n    1. ordered deep item text\n\
- [x] done task with text\n\n\
```rust\nlet value = compute(a_long_argument, another_long_argument, third_one);\n```\n\n\
| name | description |\n|------|-------------|\n| a | short |\n| b | a much longer cell value |\n\n\
---\n\n日本語のテキストを折り返すテストです。中文字符也需要正确换行。😀😀😀";

#[test]
fn never_exceeds_width() {
    for width in [10, 40, 80] {
        let out = plain(DOC, width);
        assert_fits(&out, width);
        let out = ansi(DOC, width);
        assert_fits(&out, width);
        assert_balanced(&out);
    }
}

#[test]
fn words_wrap_greedily() {
    assert_eq!(
        plain("the quick brown fox jumps over", 10),
        lines(&["the quick", "brown fox", "jumps over"])
    );
}

#[test]
fn long_words_hard_break() {
    assert_eq!(
        plain("ab abcdefghijkl cd", 5),
        lines(&["ab", "abcde", "fghij", "kl cd"])
    );
}

#[test]
fn cjk_counts_two_columns() {
    let out = plain("日本語のテキスト", 5);
    assert_eq!(out, lines(&["日本", "語の", "テキ", "スト"]));
    let out = plain("ab 日本語 cd", 6);
    assert_eq!(out, lines(&["ab", "日本語", "cd"]));
    let out = plain("😀😀😀", 4);
    assert_eq!(out, lines(&["😀😀", "😀"]));
}

#[test]
fn wrap_plain_keeps_lines_and_indentation() {
    assert!(wrap_plain("", 10).is_empty());
    assert_eq!(
        wrap_plain("# not *markdown*\n\n  indented line here\nabcdefghijkl", 10),
        lines(&[
            "# not",
            "*markdown*",
            "",
            "  indented",
            "line here",
            "abcdefghij",
            "kl"
        ])
    );
    assert_eq!(wrap_plain("a\x1b[31mred\x1b[39m b", 10), lines(&["ared b"]));
    assert_fits(&wrap_plain("日本語のテキスト 😀 text", 7), 7);
}
