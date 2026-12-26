//! Output lines and the container prefixes (quote bars, list markers) each one starts with.

use crate::paint::{Painter, Slot};
use crate::wrap::text_width;

/// Columns kept for content; deeper nesting drops its prefix instead.
const MIN_CONTENT: usize = 2;

pub(crate) struct Out {
    pub(crate) lines: Vec<String>,
    prefixes: Vec<Prefix>,
    prefix_width: usize,
    width: usize,
}

#[derive(Default)]
struct Prefix {
    first: String,
    rest: String,
    /// `rest` without trailing spaces, for blank lines.
    blank: String,
    width: usize,
    used: bool,
}

impl Out {
    pub(crate) fn new(width: usize) -> Self {
        Out {
            lines: Vec::new(),
            prefixes: Vec::new(),
            prefix_width: 0,
            width,
        }
    }

    pub(crate) fn content_width(&self) -> usize {
        self.width.saturating_sub(self.prefix_width).max(1)
    }

    /// Starts a container: its first line begins with `first`, later ones with `rest`.
    /// Both must have the same width.
    pub(crate) fn push_prefix(&mut self, paint: &Painter, slot: Slot, first: &str, rest: &str) {
        let width = text_width(first);
        if self.prefix_width + width + MIN_CONTENT > self.width {
            self.prefixes.push(Prefix::default());
            return;
        }
        let painted = |text: &str| {
            let mut out = String::new();
            if !text.trim().is_empty() {
                paint.paint(&mut out, slot, text);
            } else {
                out.push_str(text);
            }
            out
        };
        self.prefixes.push(Prefix {
            first: painted(first),
            rest: painted(rest),
            blank: painted(rest.trim_end()),
            width,
            used: false,
        });
        self.prefix_width += width;
    }

    pub(crate) fn pop_prefix(&mut self) {
        if let Some(prefix) = self.prefixes.pop() {
            self.prefix_width -= prefix.width;
        }
    }

    /// A new line holding the prefixes.
    pub(crate) fn begin(&mut self) -> String {
        let mut line = String::with_capacity(self.width * 2 + 32);
        for prefix in &mut self.prefixes {
            line.push_str(if prefix.used {
                &prefix.rest
            } else {
                &prefix.first
            });
            prefix.used = true;
        }
        line
    }

    pub(crate) fn push(&mut self, line: String) {
        self.lines.push(line);
    }

    /// A line with only the prefixes, without trailing spaces.
    pub(crate) fn blank(&mut self) {
        let mut line = String::new();
        if let Some(last) = self.prefixes.iter().rposition(|p| !p.blank.is_empty()) {
            for prefix in &self.prefixes[..last] {
                line.push_str(&prefix.rest);
            }
            line.push_str(&self.prefixes[last].blank);
        }
        self.lines.push(line);
    }
}
