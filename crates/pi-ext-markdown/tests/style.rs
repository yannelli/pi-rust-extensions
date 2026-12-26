mod common;

use std::collections::BTreeMap;

use common::{assert_balanced, options};
use pi_ext_markdown::{Style, render};
use pi_ext_sdk::Theme;

const DOC: &str = "# H\n\n**b** *i* ~~s~~ `c` [l](u)\n\n> q\n\n- x\n\n---\n\n```\ncode\n```\n\n| a |\n|---|\n| b |";

#[test]
fn plain_style_has_no_escapes() {
    let out = render(DOC, &options(40, Style::plain()));
    assert!(!out.is_empty());
    assert!(out.iter().all(|l| !l.contains('\x1b')), "{out:?}");
}

#[test]
fn ansi_style_balances_every_line() {
    let out = render(DOC, &options(40, Style::ansi()));
    assert_balanced(&out);
    assert!(out.iter().any(|l| l.contains("\x1b[1m")));
    assert!(out.iter().all(|l| !l.contains("\x1b[0m")));
}

#[test]
fn from_theme_falls_back_to_accent_then_ansi() {
    let accent = "\x1b[38;2;1;2;3m".to_owned();
    let theme = Theme {
        fg: BTreeMap::from([("accent".to_owned(), accent.clone())]),
        ..Theme::default()
    };
    let style = Style::from_theme(&theme);
    let ansi = Style::ansi();
    assert_eq!(style.heading, accent);
    assert_eq!(style.code, accent);
    assert_eq!(style.link, accent);
    assert_eq!(style.bullet, accent);
    assert_eq!(style.quote, ansi.quote);
    assert_eq!(style.code_block_border, ansi.code_block_border);
    assert_eq!(style.rule, ansi.rule);
    assert_eq!(style.table_border, ansi.table_border);
    let out = render("# Title", &options(40, style));
    assert_eq!(out, vec![format!("{accent}\x1b[1mTitle\x1b[22m\x1b[39m")]);
}

#[test]
fn from_theme_uses_markdown_tokens_and_dim() {
    let theme = Theme {
        fg: BTreeMap::from([
            ("mdHeading".to_owned(), "\x1b[35m".to_owned()),
            ("accent".to_owned(), "\x1b[36m".to_owned()),
            ("dim".to_owned(), "\x1b[38;5;245m".to_owned()),
        ]),
        dim: vec!["dim".to_owned()],
        ..Theme::default()
    };
    let style = Style::from_theme(&theme);
    assert_eq!(style.heading, "\x1b[35m");
    assert_eq!(style.code, "\x1b[36m");
    assert_eq!(style.rule, "\x1b[38;5;245m\x1b[2m");
    let out = render("---", &options(3, style));
    assert_eq!(
        out,
        vec!["\x1b[38;5;245m\x1b[2m───\x1b[22m\x1b[39m".to_owned()]
    );
    assert_balanced(&out);
}
