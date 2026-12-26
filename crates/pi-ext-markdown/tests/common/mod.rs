#![allow(dead_code)]

use pi_ext_markdown::{Options, Style, render};
use pi_ext_sdk::style::visible_width;

pub fn options(width: usize, style: Style) -> Options {
    Options {
        width,
        style,
        max_code_lines: None,
    }
}

pub fn plain(markdown: &str, width: usize) -> Vec<String> {
    render(markdown, &options(width, Style::plain()))
}

pub fn ansi(markdown: &str, width: usize) -> Vec<String> {
    render(markdown, &options(width, Style::ansi()))
}

pub fn assert_fits(lines: &[String], width: usize) {
    for line in lines {
        assert!(
            visible_width(line) <= width,
            "{} columns > {width}: {line:?}",
            visible_width(line)
        );
    }
}

/// Every SGR attribute a line opens is closed by its specific close before the line ends.
pub fn assert_balanced(lines: &[String]) {
    for line in lines {
        let mut bold = false;
        let mut italic = false;
        let mut strike = false;
        let mut fg = false;
        let mut rest = line.as_str();
        while let Some(start) = rest.find('\x1b') {
            let body = rest[start..]
                .strip_prefix("\x1b[")
                .unwrap_or_else(|| panic!("non-CSI escape in {line:?}"));
            let end = body
                .find('m')
                .unwrap_or_else(|| panic!("unterminated SGR in {line:?}"));
            let params = &body[..end];
            assert!(
                !params.is_empty() && params != "0",
                "global reset in {line:?}"
            );
            let mut codes = params.split(';').map(|p| p.parse::<u16>().unwrap());
            while let Some(code) = codes.next() {
                let (flag, open) = match code {
                    1 | 2 => (&mut bold, true),
                    22 => (&mut bold, false),
                    3 => (&mut italic, true),
                    23 => (&mut italic, false),
                    9 => (&mut strike, true),
                    29 => (&mut strike, false),
                    30..=37 | 90..=97 => (&mut fg, true),
                    38 => {
                        let skip = if codes.next() == Some(5) { 1 } else { 3 };
                        codes.by_ref().take(skip).for_each(drop);
                        (&mut fg, true)
                    }
                    39 => (&mut fg, false),
                    other => panic!("unexpected SGR {other} in {line:?}"),
                };
                assert!(open || *flag, "close {code} without an open in {line:?}");
                *flag = open;
            }
            rest = &body[end + 1..];
        }
        assert!(
            !(bold || italic || strike || fg),
            "unclosed style in {line:?}"
        );
    }
}

pub fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|l| (*l).to_owned()).collect()
}
