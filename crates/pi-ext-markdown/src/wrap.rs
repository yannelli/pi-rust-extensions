//! Styled text and its wrapping into balanced lines.

use pi_ext_sdk::style::char_width;

use crate::out::Out;
use crate::paint::Painter;

const TAB: &str = "    ";

/// Text with inline style flags per byte range. A `\n` is a hard line break.
#[derive(Debug, Default)]
pub(crate) struct Styled {
    pub(crate) text: String,
    runs: Vec<Run>,
}

#[derive(Debug, Clone, Copy)]
struct Run {
    end: usize,
    flags: u8,
}

impl Styled {
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.runs.clear();
    }

    pub(crate) fn push(&mut self, text: &str, flags: u8) {
        self.text.push_str(text);
        self.mark(flags);
    }

    /// Pushes `text` without control characters; tabs become spaces and newlines a space.
    pub(crate) fn push_clean(&mut self, text: &str, flags: u8) {
        push_clean(&mut self.text, text);
        self.mark(flags);
    }

    pub(crate) fn append(&mut self, other: &Styled) {
        let mut start = 0;
        for run in &other.runs {
            self.push(&other.text[start..run.end], run.flags);
            start = run.end;
        }
    }

    pub(crate) fn width(&self) -> usize {
        text_width(&self.text)
    }

    fn mark(&mut self, flags: u8) {
        let end = self.text.len();
        match self.runs.last_mut() {
            Some(run) if run.end == end => {}
            Some(run) if run.flags == flags => run.end = end,
            _ => self.runs.push(Run { end, flags }),
        }
    }
}

fn is_clean(text: &str) -> bool {
    text.bytes().all(|b| b >= 0x20 && b != 0x7f && b != 0xc2)
}

pub(crate) fn push_clean(out: &mut String, text: &str) {
    if is_clean(text) {
        out.push_str(text);
        return;
    }
    for c in text.chars() {
        match c {
            '\t' => out.push_str(TAB),
            '\n' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
}

pub(crate) fn text_width(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().map(char_width).sum()
    }
}

/// Wraps `text` at the content width of `out`, breaking words longer than a line.
pub(crate) fn wrap(text: &Styled, out: &mut Out, paint: &Painter) {
    let width = out.content_width();
    let s = text.text.as_str();
    let bytes = s.as_bytes();
    let mut w = Writer::new(text, paint, out.begin());
    // Leading spaces count only at the start of the text or after a hard break.
    let mut keep_indent = true;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            w.break_line(out);
            keep_indent = true;
            i += 1;
            continue;
        }
        let space_start = i;
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        let word_start = i;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\n') {
            i += 1;
        }
        if word_start == i {
            continue;
        }
        let word_width = text_width(&s[word_start..i]);
        let lead = if w.used == 0 && !keep_indent {
            0
        } else {
            word_start - space_start
        };
        keep_indent = false;
        if w.used + lead + word_width <= width {
            w.emit(if lead == 0 { word_start } else { space_start }, i);
            w.used += lead + word_width;
            continue;
        }
        if w.used > 0 {
            w.break_line(out);
        }
        if word_width <= width {
            w.emit(word_start, i);
            w.used += word_width;
        } else {
            w.emit_broken(word_start, i, width, out);
        }
    }
    w.finish(out);
}

/// Appends all of `text` on one line, closing its styles at the end.
pub(crate) fn paint_styled(line: &mut String, text: &Styled, paint: &Painter) {
    let mut w = Writer::new(text, paint, std::mem::take(line));
    w.emit(0, text.text.len());
    paint.switch(&mut w.line, w.active, 0);
    *line = w.line;
}

/// Appends a code line, expanding tabs and cutting it to `budget` columns with `…`.
pub(crate) fn push_code(line: &mut String, text: &str, budget: usize) {
    let width_of = |c: char, col: usize| {
        if c == '\t' {
            4 - col % 4
        } else {
            char_width(c)
        }
    };
    let mut total = 0;
    for c in text.chars() {
        total += width_of(c, total);
    }
    let limit = if total > budget {
        budget.saturating_sub(1)
    } else {
        total
    };
    let mut used = 0;
    for c in text.chars() {
        let w = width_of(c, used);
        if used + w > limit {
            break;
        }
        match c {
            '\t' => line.push_str(&TAB[..w]),
            c if c.is_control() => {}
            c => line.push(c),
        }
        used += w;
    }
    if total > budget && budget > 0 {
        line.push('…');
    }
}

struct Writer<'t, 'p> {
    text: &'t Styled,
    paint: &'p Painter<'p>,
    line: String,
    run: usize,
    active: u8,
    used: usize,
}

impl<'t, 'p> Writer<'t, 'p> {
    fn new(text: &'t Styled, paint: &'p Painter<'p>, line: String) -> Self {
        Writer {
            text,
            paint,
            line,
            run: 0,
            active: 0,
            used: 0,
        }
    }

    fn emit(&mut self, mut pos: usize, end: usize) {
        while pos < end {
            let Some(run) = self.text.runs.get(self.run).copied() else {
                return;
            };
            if run.end <= pos {
                self.run += 1;
                continue;
            }
            let stop = run.end.min(end);
            self.paint.switch(&mut self.line, self.active, run.flags);
            self.active = run.flags;
            self.line.push_str(&self.text.text[pos..stop]);
            pos = stop;
        }
    }

    fn emit_broken(&mut self, start: usize, end: usize, width: usize, out: &mut Out) {
        for (offset, c) in self.text.text[start..end].char_indices() {
            let w = char_width(c);
            if self.used + w > width && self.used > 0 {
                self.break_line(out);
            }
            let at = start + offset;
            self.emit(at, at + c.len_utf8());
            self.used += w;
        }
    }

    fn break_line(&mut self, out: &mut Out) {
        self.paint.switch(&mut self.line, self.active, 0);
        self.active = 0;
        let next = out.begin();
        out.push(std::mem::replace(&mut self.line, next));
        self.used = 0;
    }

    fn finish(mut self, out: &mut Out) {
        self.paint.switch(&mut self.line, self.active, 0);
        out.push(self.line);
    }
}
