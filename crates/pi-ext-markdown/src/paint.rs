//! Inline style flags and the escapes that open and close them.

use crate::style::Style;

pub(crate) const BOLD: u8 = 1;
pub(crate) const ITALIC: u8 = 2;
pub(crate) const STRIKE: u8 = 4;
pub(crate) const CODE: u8 = 8;
pub(crate) const LINK: u8 = 16;
pub(crate) const HEADING: u8 = 32;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Slot {
    Heading,
    Code,
    CodeBorder,
    Quote,
    Link,
    Bullet,
    Rule,
    TableBorder,
}

pub(crate) struct Painter<'s> {
    opens: [&'s str; 8],
    closes: [String; 8],
    attributes: bool,
}

impl<'s> Painter<'s> {
    pub(crate) fn new(style: &'s Style) -> Self {
        let opens = [
            style.heading.as_str(),
            style.code.as_str(),
            style.code_block_border.as_str(),
            style.quote.as_str(),
            style.link.as_str(),
            style.bullet.as_str(),
            style.rule.as_str(),
            style.table_border.as_str(),
        ];
        Painter {
            opens,
            closes: opens.map(close_sequence),
            attributes: opens.iter().any(|open| !open.is_empty()),
        }
    }

    pub(crate) fn open(&self, line: &mut String, slot: Slot) {
        line.push_str(self.opens[slot as usize]);
    }

    pub(crate) fn close(&self, line: &mut String, slot: Slot) {
        line.push_str(&self.closes[slot as usize]);
    }

    pub(crate) fn paint(&self, line: &mut String, slot: Slot, text: &str) {
        self.open(line, slot);
        line.push_str(text);
        self.close(line, slot);
    }

    /// Moves from the inline styles `from` to `to`; `to == 0` closes everything.
    pub(crate) fn switch(&self, line: &mut String, from: u8, to: u8) {
        if from == to {
            return;
        }
        if self.attributes {
            for (flag, close) in [
                (STRIKE, "\x1b[29m"),
                (ITALIC, "\x1b[23m"),
                (BOLD, "\x1b[22m"),
            ] {
                if from & flag != 0 {
                    line.push_str(close);
                }
            }
        }
        if let Some(slot) = color_slot(from) {
            self.close(line, slot);
        }
        if let Some(slot) = color_slot(to) {
            self.open(line, slot);
        }
        if self.attributes {
            for (flag, open) in [(BOLD, "\x1b[1m"), (ITALIC, "\x1b[3m"), (STRIKE, "\x1b[9m")] {
                if to & flag != 0 {
                    line.push_str(open);
                }
            }
        }
    }
}

fn color_slot(flags: u8) -> Option<Slot> {
    if flags & CODE != 0 {
        Some(Slot::Code)
    } else if flags & LINK != 0 {
        Some(Slot::Link)
    } else if flags & HEADING != 0 {
        Some(Slot::Heading)
    } else {
        None
    }
}

/// The specific closes for every attribute an SGR open sequence sets, innermost first.
fn close_sequence(open: &str) -> String {
    let mut closes: Vec<&'static str> = Vec::new();
    let mut rest = open;
    while let Some(start) = rest.find("\x1b[") {
        let body = &rest[start + 2..];
        let Some(end) = body.bytes().position(|b| (0x40..=0x7e).contains(&b)) else {
            break;
        };
        if body.as_bytes()[end] == b'm' {
            sgr_closes(&body[..end], &mut closes);
        }
        rest = &body[end + 1..];
    }
    closes.iter().rev().map(|c| format!("\x1b[{c}m")).collect()
}

fn sgr_closes(params: &str, closes: &mut Vec<&'static str>) {
    let mut parts = params.split(';');
    while let Some(part) = parts.next() {
        let colon_form = part.contains(':');
        let code: u16 = part.split(':').next().unwrap_or("").parse().unwrap_or(0);
        let close = match code {
            1 | 2 => "22",
            3 => "23",
            4 | 21 => "24",
            5 | 6 => "25",
            7 => "27",
            8 => "28",
            9 => "29",
            30..=39 | 90..=97 => "39",
            40..=49 | 100..=107 => "49",
            53 => "55",
            58 => "59",
            _ => continue,
        };
        if matches!(code, 38 | 48 | 58) && !colon_form {
            let skip = match parts.next() {
                Some("5") => 1,
                Some("2") => 3,
                _ => 0,
            };
            for _ in 0..skip {
                parts.next();
            }
        }
        if !closes.contains(&close) {
            closes.push(close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::close_sequence;

    #[test]
    fn closes_each_attribute_of_an_open_sequence() {
        assert_eq!(close_sequence(""), "");
        assert_eq!(close_sequence("\x1b[36m"), "\x1b[39m");
        assert_eq!(close_sequence("\x1b[38;5;245m\x1b[2m"), "\x1b[22m\x1b[39m");
        assert_eq!(close_sequence("\x1b[38;2;1;2;3;1m"), "\x1b[22m\x1b[39m");
        assert_eq!(close_sequence("\x1b[38:2::1:2:3m"), "\x1b[39m");
        assert_eq!(
            close_sequence("\x1b[1;4;48;5;9m"),
            "\x1b[49m\x1b[24m\x1b[22m"
        );
    }
}
