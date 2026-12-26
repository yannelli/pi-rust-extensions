//! Inline Markdown: code spans, emphasis, links, autolinks, escapes, entities, line breaks.

use crate::emphasis::{self, Delim, Match, Piece};
use crate::paint::{BOLD, CODE, ITALIC, LINK, STRIKE};
use crate::scan::{self, ENTITIES, run_len, skip_spaces};
use crate::wrap::{Styled, push_clean};

/// Bytes the tokenizer handles one by one; everything else is copied in runs.
const SPECIAL: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = 0;
    while b < 0x20 {
        table[b] = true;
        b += 1;
    }
    let bytes = b"\\`*_~![<&\x7f\xc2";
    let mut i = 0;
    while i < bytes.len() {
        table[bytes[i] as usize] = true;
        i += 1;
    }
    table
};

/// Reusable parser; keeps its buffers between calls.
#[derive(Default)]
pub(crate) struct Inline {
    pieces: Vec<Piece>,
    buf: String,
    stack: Vec<usize>,
    matches: Vec<Match>,
    depth: Vec<[i32; 3]>,
}

impl Inline {
    /// Appends `src` to `out` with `base` added to every style.
    pub(crate) fn parse(&mut self, src: &str, base: u8, out: &mut Styled) {
        self.pieces.clear();
        self.buf.clear();
        self.matches.clear();
        self.tokenize(src, base, false);
        emphasis::resolve(&mut self.pieces, &mut self.stack, &mut self.matches);
        self.emit(out);
    }

    fn emit(&mut self, out: &mut Styled) {
        self.depth.clear();
        self.depth.resize(self.pieces.len() + 1, [0; 3]);
        for m in &self.matches {
            self.depth[m.opener + 1][m.style] += 1;
            self.depth[m.closer][m.style] -= 1;
        }
        let mut active = [0i32; 3];
        for (index, piece) in self.pieces.iter().enumerate() {
            for (level, change) in active.iter_mut().zip(self.depth[index]) {
                *level += change;
            }
            let dynamic = [ITALIC, BOLD, STRIKE]
                .iter()
                .zip(active)
                .filter(|(_, level)| *level > 0)
                .fold(0, |acc, (flag, _)| acc | flag);
            match *piece {
                Piece::Text { start, end, flags } => {
                    out.push(&self.buf[start..end], flags | dynamic)
                }
                Piece::Delim(d) => {
                    let mark = match d.byte {
                        b'*' => "*",
                        b'_' => "_",
                        _ => "~",
                    };
                    for _ in 0..d.count {
                        out.push(mark, d.flags | dynamic);
                    }
                }
            }
        }
    }

    fn tokenize(&mut self, src: &str, flags: u8, in_link: bool) {
        let bytes = src.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            while i < bytes.len() && !SPECIAL[bytes[i] as usize] {
                i += 1;
            }
            if i > start {
                self.text(&src[start..i], flags);
            }
            let Some(&b) = bytes.get(i) else {
                break;
            };
            i = match b {
                b'\\' => self.escape(src, i, flags),
                b'`' => self.code(src, i, flags),
                b'*' | b'_' | b'~' => self.delim(src, i, flags),
                b'!' if bytes.get(i + 1) == Some(&b'[') => self.image(src, i, flags),
                b'[' if !in_link => self.link(src, i, flags),
                b'<' => self.autolink(src, i, flags),
                b'&' => self.entity(src, i, flags),
                b'\n' => self.newline(src, i, flags),
                _ => self.other(src, i, flags),
            };
        }
    }

    fn text(&mut self, text: &str, flags: u8) {
        let start = self.buf.len();
        self.buf.push_str(text);
        self.mark(start, flags);
    }

    fn text_clean(&mut self, text: &str, flags: u8) {
        let start = self.buf.len();
        push_clean(&mut self.buf, text);
        self.mark(start, flags);
    }

    fn mark(&mut self, start: usize, flags: u8) {
        let end = self.buf.len();
        if end == start {
            return;
        }
        if let Some(Piece::Text {
            end: last,
            flags: f,
            ..
        }) = self.pieces.last_mut()
            && *f == flags
            && *last == start
        {
            *last = end;
            return;
        }
        self.pieces.push(Piece::Text { start, end, flags });
    }

    fn other(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let Some(c) = src[i..].chars().next() else {
            return src.len();
        };
        let mut utf8 = [0; 4];
        self.text_clean(c.encode_utf8(&mut utf8), flags);
        i + c.len_utf8()
    }

    fn escape(&mut self, src: &str, i: usize, flags: u8) -> usize {
        match src.as_bytes().get(i + 1) {
            Some(b) if b.is_ascii_punctuation() => {
                self.text(&src[i + 1..i + 2], flags);
                i + 2
            }
            Some(b'\n') => {
                self.line_break(true, flags);
                skip_spaces(src, i + 2)
            }
            _ => {
                self.text("\\", flags);
                i + 1
            }
        }
    }

    fn newline(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let spaces = match self.pieces.last() {
            Some(Piece::Text { start, end, .. }) if *end == self.buf.len() => {
                self.buf[*start..*end].len() - self.buf[*start..*end].trim_end_matches(' ').len()
            }
            _ => 0,
        };
        self.line_break(spaces >= 2, flags);
        skip_spaces(src, i + 1)
    }

    /// Drops trailing spaces, then adds a hard break or a space.
    fn line_break(&mut self, hard: bool, flags: u8) {
        if let Some(Piece::Text { start, end, .. }) = self.pieces.last_mut()
            && *end == self.buf.len()
        {
            let kept = self.buf[*start..*end].trim_end_matches(' ').len();
            *end = *start + kept;
            self.buf.truncate(*end);
            if *end == *start {
                self.pieces.pop();
            }
        }
        self.text(if hard { "\n" } else { " " }, flags);
    }

    fn code(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let run = run_len(src, i, b'`');
        let mut j = i + run;
        while let Some(found) = src[j..].find('`') {
            let at = j + found;
            let len = run_len(src, at, b'`');
            if len == run {
                let mut content = &src[i + run..at];
                let edge = |b: Option<&u8>| matches!(b, Some(b' ' | b'\n'));
                let bytes = content.as_bytes();
                if bytes.len() >= 2
                    && edge(bytes.first())
                    && edge(bytes.last())
                    && !bytes.iter().all(|&b| b == b' ' || b == b'\n')
                {
                    content = &content[1..content.len() - 1];
                }
                self.text_clean(content, flags | CODE);
                return at + run;
            }
            j = at + len;
        }
        self.text(&src[i..i + run], flags);
        i + run
    }

    fn delim(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let byte = src.as_bytes()[i];
        let run = run_len(src, i, byte);
        let before = src[..i].chars().next_back();
        let after = src[i + run..].chars().next();
        let (open, close) = emphasis::flanking(byte, before, after);
        if (byte == b'~' && run != 2) || !(open || close) {
            self.text(&src[i..i + run], flags);
        } else {
            self.pieces.push(Piece::Delim(Delim {
                byte,
                count: run,
                orig: run,
                open,
                close,
                flags,
            }));
        }
        i + run
    }

    fn link(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let Some(link) = scan::link(src, i) else {
            self.text("[", flags);
            return i + 1;
        };
        let label = &src[link.label.0..link.label.1];
        let url = &src[link.url.0..link.url.1];
        if label.trim().is_empty() {
            self.text_clean(url, flags | LINK);
        } else {
            self.tokenize(label, flags | LINK, true);
            if !url.is_empty() && label != url {
                self.text(" (", flags | LINK);
                self.text_clean(url, flags | LINK);
                self.text(")", flags | LINK);
            }
        }
        link.end
    }

    fn image(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let Some(link) = scan::link(src, i + 1) else {
            self.text("!", flags);
            return i + 1;
        };
        self.text("[image: ", flags);
        self.text_clean(&src[link.label.0..link.label.1], flags);
        self.text("]", flags);
        link.end
    }

    fn autolink(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let rest = &src[i + 1..];
        let end = rest.find(|c: char| c == '>' || c == '<' || c.is_whitespace() || c.is_control());
        match end {
            Some(end) if rest.as_bytes()[end] == b'>' && scan::is_autolink(&rest[..end]) => {
                self.text(&rest[..end], flags | LINK);
                i + end + 2
            }
            _ => {
                self.text("<", flags);
                i + 1
            }
        }
    }

    fn entity(&mut self, src: &str, i: usize, flags: u8) -> usize {
        let rest = &src[i..];
        if let Some((name, value)) = ENTITIES.iter().find(|(name, _)| rest.starts_with(name)) {
            self.text(value, flags);
            return i + name.len();
        }
        if let Some((value, len)) = scan::numeric_entity(rest) {
            let mut utf8 = [0; 4];
            self.text_clean(value.encode_utf8(&mut utf8), flags);
            return i + len;
        }
        self.text("&", flags);
        i + 1
    }
}
