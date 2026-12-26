mod common;

use common::{lines, plain};
use pi_ext_markdown::{Options, Style, render};

#[test]
fn empty_input_renders_nothing() {
    assert!(plain("", 40).is_empty());
    assert!(plain("  \n\n\t\n", 40).is_empty());
}

#[test]
fn atx_and_setext_headings() {
    let md = "# One\n###### Six ###\n####### seven\n#no\n\nTwo\n===\nThree\n---";
    assert_eq!(
        plain(md, 40),
        lines(&[
            "One",
            "",
            "Six",
            "",
            "####### seven #no",
            "",
            "Two",
            "",
            "Three"
        ])
    );
}

#[test]
fn paragraphs_join_soft_breaks() {
    assert_eq!(
        plain("one\ntwo\n  three\n\nnext", 40),
        lines(&["one two three", "", "next"])
    );
}

#[test]
fn hard_breaks() {
    assert_eq!(
        plain("one  \ntwo\\\nthree", 40),
        lines(&["one", "two", "three"])
    );
}

#[test]
fn fenced_code_with_language() {
    let md = "```rust\nfn main() {\n\tlet x = 1;\n}\n```\nafter";
    assert_eq!(
        plain(md, 40),
        lines(&[
            "┌─ rust",
            "│ fn main() {",
            "│     let x = 1;",
            "│ }",
            "",
            "after"
        ])
    );
}

#[test]
fn tilde_fence_without_language() {
    assert_eq!(
        plain("~~~\n*not em*\n\n~~~", 40),
        lines(&["│ *not em*", "│"])
    );
}

#[test]
fn code_lines_truncate_instead_of_wrapping() {
    let md = "```\nabcdefghijklmnopqrstuvwxyz\n```";
    assert_eq!(plain(md, 12), lines(&["│ abcdefghi…"]));
}

#[test]
fn max_code_lines_collapses() {
    let md = "```\n1\n2\n3\n4\n5\n```";
    let options = Options {
        width: 40,
        style: Style::plain(),
        max_code_lines: Some(2),
    };
    assert_eq!(
        render(md, &options),
        lines(&["│ 1", "│ 2", "│ … 3 more lines"])
    );
    let md = "```\n1\n2\n3\n```";
    assert_eq!(
        render(md, &options),
        lines(&["│ 1", "│ 2", "│ … 1 more line"])
    );
}

#[test]
fn unclosed_fence_renders_as_code() {
    assert_eq!(
        plain("text\n```py\nprint(1)\n# still code", 40),
        lines(&["text", "", "┌─ py", "│ print(1)", "│ # still code"])
    );
}

#[test]
fn indented_code_block() {
    assert_eq!(
        plain("para\n\n    code  here\n      more\n\nafter", 40),
        lines(&["para", "", "│ code  here", "│   more", "", "after"])
    );
}

#[test]
fn nested_quotes_and_lazy_lines() {
    let md = "> outer\nlazy\n>\n> > inner\n> back";
    assert_eq!(
        plain(md, 40),
        lines(&["▌ outer lazy", "▌", "▌ ▌ inner back"])
    );
}

#[test]
fn quote_content_wraps_inside_prefix() {
    assert_eq!(
        plain("> aaa bbb ccc ddd", 9),
        lines(&["▌ aaa bbb", "▌ ccc ddd"])
    );
}

#[test]
fn unordered_lists_and_nesting() {
    let md = "- one\n* two\n- three\n  + nested\n    - deeper\n- four";
    assert_eq!(
        plain(md, 40),
        lines(&[
            "• one",
            "",
            "• two",
            "",
            "• three",
            "  • nested",
            "    • deeper",
            "• four"
        ])
    );
}

#[test]
fn ordered_lists_keep_numbers() {
    assert_eq!(
        plain("3. three\n4. four\n\n1) a\n1) b", 40),
        lines(&["3. three", "4. four", "", "1) a", "2) b"])
    );
    let md = (1..=10)
        .map(|n| format!("{n}. x"))
        .collect::<Vec<_>>()
        .join("\n");
    let out = plain(&md, 40);
    assert_eq!(out[0], " 1. x");
    assert_eq!(out[9], "10. x");
}

#[test]
fn nested_list_under_ordered_item_with_two_spaces() {
    assert_eq!(
        plain("1. first\n  - sub\n2. second", 40),
        lines(&["1. first", "   • sub", "2. second"])
    );
}

#[test]
fn task_items() {
    assert_eq!(
        plain("- [ ] todo\n- [x] done\n- [X] also\n- [y] no", 40),
        lines(&["☐ todo", "☑ done", "☑ also", "• [y] no"])
    );
}

#[test]
fn list_items_wrap_with_hanging_indent() {
    assert_eq!(
        plain("- aaa bbb ccc\n- d", 9),
        lines(&["• aaa bbb", "  ccc", "• d"])
    );
}

#[test]
fn loose_lists_keep_blank_lines() {
    assert_eq!(
        plain("- a\n\n- b\n\n  para", 40),
        lines(&["• a", "", "• b", "", "  para"])
    );
}

#[test]
fn list_inside_quote_and_quote_inside_list() {
    assert_eq!(
        plain("> - a\n> - b\n\n- item\n\n  > quoted", 40),
        lines(&["▌ • a", "▌ • b", "", "• item", "", "  ▌ quoted"])
    );
}

#[test]
fn thematic_breaks_fill_the_width() {
    let rule = "─".repeat(12);
    assert_eq!(
        plain("a\n\n---\n***\n_ _ _", 12),
        lines(&["a", "", &rule, "", &rule, "", &rule])
    );
}

#[test]
fn html_shown_as_text() {
    assert_eq!(
        plain(
            "<div class=\"x\">\n  *raw*\n</div>\n\nan <b>inline</b> tag",
            40
        ),
        lines(&[
            "<div class=\"x\">",
            "  *raw*",
            "</div>",
            "",
            "an <b>inline</b> tag"
        ])
    );
}

#[test]
fn deep_nesting_stays_within_width() {
    let md = format!("{}deep text here", "> ".repeat(100));
    let out = plain(&md, 20);
    common::assert_fits(&out, 20);
    let text: String = out
        .concat()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    assert!(text.ends_with("deeptexthere"), "{out:?}");
}
