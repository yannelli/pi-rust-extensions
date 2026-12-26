mod common;

use common::{ansi, assert_balanced, assert_fits, lines, plain};

const TABLE: &str =
    "| Name | Qty | Note |\n|:-----|----:|:----:|\n| apple | 3 | ok |\n| kiwi | 12 |\n";

#[test]
fn table_fits_with_box_and_alignment() {
    assert_eq!(
        plain(TABLE, 40),
        lines(&[
            "┌───────┬─────┬──────┐",
            "│ Name  │ Qty │ Note │",
            "├───────┼─────┼──────┤",
            "│ apple │   3 │  ok  │",
            "│ kiwi  │  12 │      │",
            "└───────┴─────┴──────┘",
        ])
    );
    let out = ansi(TABLE, 40);
    assert_balanced(&out);
    assert_fits(&out, 40);
}

#[test]
fn table_cells_use_inline_markdown_and_escaped_pipes() {
    assert_eq!(
        plain("a | b\n--|--\n**x** | `y\\|z`", 40),
        lines(&[
            "┌───┬─────┐",
            "│ a │ b   │",
            "├───┼─────┤",
            "│ x │ y|z │",
            "└───┴─────┘"
        ])
    );
}

#[test]
fn wide_table_falls_back_to_key_value_lines() {
    assert_eq!(
        plain(TABLE, 20),
        lines(&[
            "Name: apple",
            "Qty: 3",
            "Note: ok",
            "",
            "Name: kiwi",
            "Qty: 12",
            "Note:"
        ])
    );
    let out = ansi(TABLE, 20);
    assert_balanced(&out);
    assert_eq!(out[0], "\x1b[1mName:\x1b[22m apple");
}

#[test]
fn fallback_values_wrap() {
    let md = "| key | value |\n|---|---|\n| k | a fairly long value that wraps |";
    let out = plain(md, 14);
    assert_eq!(
        out,
        lines(&["key: k", "value: a", "fairly long", "value that", "wraps"])
    );
}

#[test]
fn table_interrupts_paragraph_and_needs_matching_delimiter() {
    assert_eq!(
        plain("intro\n| a |\n| - |\n| 1 |", 40),
        lines(&["intro", "", "┌───┐", "│ a │", "├───┤", "│ 1 │", "└───┘"])
    );
    assert_eq!(plain("a | b\n--|--|--", 40), lines(&["a | b --|--|--"]));
}
