//! Follows the terminal modes a program sets in its output, so a terminal that attaches later
//! gets the same modes, and a terminal that detaches gets them undone.
//!
//! It tracks the alternate screen, autowrap, cursor visibility and style, cursor and keypad keys,
//! bracketed paste, focus reports, mouse reports, kitty keyboard flags, `modifyOtherKeys`, and the title.
//! It inspects only escape sequences, so ordinary output costs one byte comparison per byte.

const MAX_CSI: usize = 64;
const MAX_OSC: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parse {
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
    /// DCS, APC, PM, or SOS: skipped up to the string terminator.
    Skip,
    SkipEsc,
}

#[derive(Debug, Clone)]
pub struct ModeTracker {
    parse: Parse,
    buf: Vec<u8>,
    pub alt_screen: bool,
    pub no_autowrap: bool,
    pub cursor_hidden: bool,
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub focus: bool,
    /// Mouse report modes (9, 1000, 1001, 1002, 1003) and encodings (1005, 1006, 1015, 1016).
    pub mouse: Vec<u16>,
    /// The kitty keyboard flag stack; the last entry applies.
    pub kitty: Vec<u32>,
    pub modify_other_keys: Option<u32>,
    pub cursor_style: Option<u32>,
    pub title: Option<String>,
}

impl Default for ModeTracker {
    fn default() -> Self {
        Self::new()
    }
}

const MOUSE_MODES: [u16; 9] = [9, 1000, 1001, 1002, 1003, 1005, 1006, 1015, 1016];

impl ModeTracker {
    pub fn new() -> Self {
        Self {
            parse: Parse::Ground,
            buf: Vec::with_capacity(MAX_CSI),
            alt_screen: false,
            no_autowrap: false,
            cursor_hidden: false,
            app_cursor: false,
            app_keypad: false,
            bracketed_paste: false,
            focus: false,
            mouse: Vec::new(),
            kitty: Vec::new(),
            modify_other_keys: None,
            cursor_style: None,
            title: None,
        }
    }

    /// Whether the output so far ends outside an escape sequence, where other output may go.
    pub fn at_boundary(&self) -> bool {
        matches!(self.parse, Parse::Ground)
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            if self.parse == Parse::Ground {
                match memchr_esc(&bytes[i..]) {
                    Some(offset) => {
                        i += offset + 1;
                        self.parse = Parse::Esc;
                    }
                    None => return,
                }
                continue;
            }
            self.step(bytes[i]);
            i += 1;
        }
    }

    fn step(&mut self, b: u8) {
        match self.parse {
            Parse::Ground => {
                if b == 0x1b {
                    self.parse = Parse::Esc;
                }
            }
            Parse::Esc => {
                self.parse = Parse::Ground;
                match b {
                    b'[' => {
                        self.buf.clear();
                        self.parse = Parse::Csi;
                    }
                    b']' => {
                        self.buf.clear();
                        self.parse = Parse::Osc;
                    }
                    b'P' | b'_' | b'^' | b'X' => self.parse = Parse::Skip,
                    b'=' => self.app_keypad = true,
                    b'>' => self.app_keypad = false,
                    b'c' => self.reset_all(),
                    0x1b => self.parse = Parse::Esc,
                    _ => {}
                }
            }
            Parse::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    self.csi(b);
                    self.parse = Parse::Ground;
                } else if self.buf.len() < MAX_CSI {
                    self.buf.push(b);
                } else {
                    self.parse = Parse::Ground;
                }
            }
            Parse::Osc => match b {
                0x07 => {
                    self.osc();
                    self.parse = Parse::Ground;
                }
                0x1b => self.parse = Parse::OscEsc,
                _ if self.buf.len() < MAX_OSC => self.buf.push(b),
                _ => {}
            },
            Parse::OscEsc => {
                if b == b'\\' {
                    self.osc();
                }
                self.parse = if b == b'\\' {
                    Parse::Ground
                } else {
                    Parse::Osc
                };
            }
            Parse::Skip => match b {
                0x07 => self.parse = Parse::Ground,
                0x1b => self.parse = Parse::SkipEsc,
                _ => {}
            },
            Parse::SkipEsc => {
                self.parse = if b == b'\\' {
                    Parse::Ground
                } else {
                    Parse::Skip
                };
            }
        }
    }

    fn csi(&mut self, last: u8) {
        let body = std::mem::take(&mut self.buf);
        let (prefix, rest) = match body.first() {
            Some(p @ (b'?' | b'>' | b'<' | b'=')) => (Some(*p), &body[1..]),
            _ => (None, &body[..]),
        };
        let space = rest.last() == Some(&b' ');
        let params_text = std::str::from_utf8(rest)
            .unwrap_or("")
            .trim_end_matches(' ');
        let params: Vec<Option<u32>> = params_text
            .split(';')
            .map(|p| p.split(':').next().and_then(|v| v.parse().ok()))
            .collect();
        let first = params.first().copied().flatten();
        match (prefix, last) {
            (Some(b'?'), b'h') | (Some(b'?'), b'l') => {
                for mode in params.iter().flatten() {
                    self.dec_mode(*mode, last == b'h');
                }
            }
            (Some(b'>'), b'u') => self.kitty.push(first.unwrap_or(0)),
            (Some(b'<'), b'u') => {
                let n = first.unwrap_or(1).max(1) as usize;
                let keep = self.kitty.len().saturating_sub(n);
                self.kitty.truncate(keep);
            }
            (Some(b'='), b'u') => {
                let flags = first.unwrap_or(0);
                let mode = params.get(1).copied().flatten().unwrap_or(1);
                let current = self.kitty.last().copied().unwrap_or(0);
                let next = match mode {
                    2 => current | flags,
                    3 => current & !flags,
                    _ => flags,
                };
                match self.kitty.last_mut() {
                    Some(top) => *top = next,
                    None => self.kitty.push(next),
                }
            }
            (Some(b'>'), b'm') if first == Some(4) => {
                self.modify_other_keys = params.get(1).copied().flatten().filter(|v| *v > 0);
            }
            (None, b'q') if space => {
                self.cursor_style = first.filter(|v| *v > 0);
            }
            _ => {}
        }
        self.buf = body;
        self.buf.clear();
    }

    fn dec_mode(&mut self, mode: u32, on: bool) {
        match mode {
            1 => self.app_cursor = on,
            7 => self.no_autowrap = !on,
            25 => self.cursor_hidden = !on,
            47 | 1047 | 1049 => self.alt_screen = on,
            1004 => self.focus = on,
            2004 => self.bracketed_paste = on,
            m if MOUSE_MODES.contains(&(m as u16)) => {
                let m = m as u16;
                self.mouse.retain(|x| *x != m);
                if on {
                    self.mouse.push(m);
                }
            }
            _ => {}
        }
    }

    fn osc(&mut self) {
        let text = String::from_utf8_lossy(&self.buf);
        if let Some(title) = text.strip_prefix("0;").or_else(|| text.strip_prefix("2;")) {
            self.title = Some(title.to_owned()).filter(|t| !t.is_empty());
        }
        self.buf.clear();
    }

    fn reset_all(&mut self) {
        *self = Self::new();
    }

    /// Bytes that put a fresh terminal into these modes, on a cleared screen.
    pub fn replay(&self) -> Vec<u8> {
        let mut out = String::new();
        if self.alt_screen {
            out.push_str("\x1b[?1049h");
        }
        out.push_str("\x1b[0m\x1b[H\x1b[2J");
        if self.no_autowrap {
            out.push_str("\x1b[?7l");
        }
        if self.cursor_hidden {
            out.push_str("\x1b[?25l");
        }
        if self.app_cursor {
            out.push_str("\x1b[?1h");
        }
        if self.app_keypad {
            out.push_str("\x1b=");
        }
        if self.bracketed_paste {
            out.push_str("\x1b[?2004h");
        }
        if self.focus {
            out.push_str("\x1b[?1004h");
        }
        for mode in &self.mouse {
            out.push_str(&format!("\x1b[?{mode}h"));
        }
        if let Some(flags) = self.kitty.last() {
            out.push_str(&format!("\x1b[>{flags}u"));
        }
        if let Some(level) = self.modify_other_keys {
            out.push_str(&format!("\x1b[>4;{level}m"));
        }
        if let Some(style) = self.cursor_style {
            out.push_str(&format!("\x1b[{style} q"));
        }
        if let Some(title) = &self.title {
            out.push_str(&format!("\x1b]2;{title}\x07"));
        }
        out.into_bytes()
    }

    /// Bytes that undo these modes, for a terminal that returns to its shell.
    pub fn reset(&self) -> Vec<u8> {
        let mut out = String::from("\x1b[?2026l");
        if !self.kitty.is_empty() {
            out.push_str(&format!("\x1b[<{}u", self.kitty.len()));
        }
        if self.modify_other_keys.is_some() {
            out.push_str("\x1b[>4;0m");
        }
        for mode in self.mouse.iter().rev() {
            out.push_str(&format!("\x1b[?{mode}l"));
        }
        if self.focus {
            out.push_str("\x1b[?1004l");
        }
        if self.bracketed_paste {
            out.push_str("\x1b[?2004l");
        }
        if self.app_cursor {
            out.push_str("\x1b[?1l");
        }
        if self.app_keypad {
            out.push_str("\x1b>");
        }
        if self.cursor_style.is_some() {
            out.push_str("\x1b[0 q");
        }
        if self.no_autowrap {
            out.push_str("\x1b[?7h");
        }
        out.push_str("\x1b[0m\x1b[?25h");
        if self.alt_screen {
            out.push_str("\x1b[?1049l");
        }
        out.into_bytes()
    }
}

fn memchr_esc(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|b| *b == 0x1b)
}

#[cfg(test)]
#[path = "modes_tests.rs"]
mod tests;
