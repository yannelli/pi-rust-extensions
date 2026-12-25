//! Number, string, template and regex literal scanning.

use super::{Lexer, Tok, is_id_part, is_id_start};
use crate::error::{Pos, ScriptError};
use std::rc::Rc;

impl Lexer {
    fn digits(&mut self, radix: u32, out: &mut String, pos: Pos) -> Result<(), ScriptError> {
        let mut last_sep = true;
        while let Some(c) = self.peek(0) {
            if c == '_' {
                if last_sep {
                    return Err(self.err(pos, "invalid numeric separator"));
                }
                last_sep = true;
            } else if c.is_digit(radix) {
                out.push(c);
                last_sep = false;
            } else {
                break;
            }
            self.bump();
        }
        if last_sep && !out.is_empty() {
            return Err(self.err(pos, "invalid numeric separator"));
        }
        Ok(())
    }

    pub(super) fn number(&mut self, pos: Pos) -> Result<Tok, ScriptError> {
        let radix = match (self.peek(0), self.peek(1)) {
            (Some('0'), Some('x' | 'X')) => 16,
            (Some('0'), Some('o' | 'O')) => 8,
            (Some('0'), Some('b' | 'B')) => 2,
            _ => 10,
        };
        let value = if radix != 10 {
            self.bump();
            self.bump();
            let mut s = String::new();
            self.digits(radix, &mut s, pos)?;
            if s.is_empty() {
                return Err(self.err(pos, "invalid number"));
            }
            s.chars().fold(0.0f64, |acc, d| {
                acc * radix as f64 + d.to_digit(radix).unwrap_or(0) as f64
            })
        } else {
            let mut s = String::new();
            self.digits(10, &mut s, pos)?;
            if self.peek(0) == Some('.') {
                self.bump();
                s.push('.');
                let mut frac = String::new();
                self.digits(10, &mut frac, pos)?;
                s.push_str(&frac);
            }
            if matches!(self.peek(0), Some('e' | 'E'))
                && (self.peek(1).is_some_and(|c| c.is_ascii_digit())
                    || (matches!(self.peek(1), Some('+' | '-'))
                        && self.peek(2).is_some_and(|c| c.is_ascii_digit())))
            {
                self.bump();
                s.push('e');
                if let Some(sign @ ('+' | '-')) = self.peek(0) {
                    s.push(sign);
                    self.bump();
                }
                let mut exp = String::new();
                self.digits(10, &mut exp, pos)?;
                s.push_str(&exp);
            }
            if s.starts_with('.') {
                s.insert(0, '0');
            }
            s.parse::<f64>()
                .map_err(|_| self.err(pos, "invalid number"))?
        };
        if self
            .peek(0)
            .is_some_and(|c| is_id_start(c) || c.is_ascii_digit())
        {
            return Err(self.err(self.pos(), "identifier directly after number"));
        }
        Ok(Tok::Num(value))
    }

    fn hex_digits(&mut self, count: usize, pos: Pos) -> Result<u32, ScriptError> {
        let mut n = 0;
        for _ in 0..count {
            let d = self
                .peek(0)
                .and_then(|c| c.to_digit(16))
                .ok_or_else(|| self.err(pos, "invalid escape"))?;
            n = n * 16 + d;
            self.bump();
        }
        Ok(n)
    }

    fn unicode_escape(&mut self, pos: Pos) -> Result<u32, ScriptError> {
        if self.peek(0) == Some('{') {
            self.bump();
            let mut n: u32 = 0;
            let mut any = false;
            while let Some(d) = self.peek(0).and_then(|c| c.to_digit(16)) {
                n = n.saturating_mul(16).saturating_add(d);
                any = true;
                self.bump();
            }
            if !any || self.bump() != Some('}') || n > 0x10ffff {
                return Err(self.err(pos, "invalid unicode escape"));
            }
            Ok(n)
        } else {
            self.hex_digits(4, pos)
        }
    }

    /// Reads one escape sequence after the backslash; a line continuation adds nothing.
    fn escape(&mut self, out: &mut String, pos: Pos) -> Result<(), ScriptError> {
        let Some(c) = self.bump() else {
            return Err(self.err(pos, "unterminated string"));
        };
        let ch = match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' if !self.peek(0).is_some_and(|d| d.is_ascii_digit()) => '\0',
            'x' => char::from_u32(self.hex_digits(2, pos)?).unwrap_or('\u{fffd}'),
            'u' => {
                let mut code = self.unicode_escape(pos)?;
                if (0xd800..0xdc00).contains(&code)
                    && self.peek(0) == Some('\\')
                    && self.peek(1) == Some('u')
                {
                    let save = (self.i, self.line, self.col);
                    self.bump();
                    self.bump();
                    let low = self.unicode_escape(pos)?;
                    if (0xdc00..0xe000).contains(&low) {
                        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                    } else {
                        (self.i, self.line, self.col) = save;
                    }
                }
                char::from_u32(code).unwrap_or('\u{fffd}')
            }
            '\r' => {
                if self.peek(0) == Some('\n') {
                    self.bump();
                }
                return Ok(());
            }
            '\n' | '\u{2028}' | '\u{2029}' => return Ok(()),
            d if d.is_ascii_digit() => return Err(self.err(pos, "octal escapes are not supported")),
            other => other,
        };
        out.push(ch);
        Ok(())
    }

    pub(super) fn string(&mut self, quote: char, pos: Pos) -> Result<Rc<str>, ScriptError> {
        let mut out = String::new();
        loop {
            match self.bump() {
                None | Some('\n') => return Err(self.err(pos, "unterminated string")),
                Some('\\') => self.escape(&mut out, pos)?,
                Some(c) if c == quote => return Ok(Rc::from(out)),
                Some(c) => out.push(c),
            }
        }
    }

    pub(super) fn template(&mut self, head: bool, pos: Pos) -> Result<Tok, ScriptError> {
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err(pos, "unterminated template literal")),
                Some('`') => {
                    return Ok(Tok::Template {
                        text: Rc::from(out),
                        head,
                        tail: true,
                    });
                }
                Some('$') if self.peek(0) == Some('{') => {
                    self.bump();
                    self.braces.push(true);
                    return Ok(Tok::Template {
                        text: Rc::from(out),
                        head,
                        tail: false,
                    });
                }
                Some('\\') => self.escape(&mut out, pos)?,
                Some('\r') => {
                    if self.peek(0) == Some('\n') {
                        self.bump();
                    }
                    out.push('\n');
                }
                Some(c) => out.push(c),
            }
        }
    }

    pub(super) fn regex(&mut self, pos: Pos) -> Result<Tok, ScriptError> {
        self.bump();
        let mut pattern = String::new();
        let mut in_class = false;
        loop {
            match self.bump() {
                None | Some('\n') => return Err(self.err(pos, "unterminated regex literal")),
                Some('\\') => {
                    pattern.push('\\');
                    match self.bump() {
                        None | Some('\n') => {
                            return Err(self.err(pos, "unterminated regex literal"));
                        }
                        Some(c) => pattern.push(c),
                    }
                }
                Some('/') if !in_class => break,
                Some(c) => {
                    if c == '[' {
                        in_class = true;
                    } else if c == ']' {
                        in_class = false;
                    }
                    pattern.push(c);
                }
            }
        }
        let mut flags = String::new();
        while let Some(c) = self.peek(0).filter(|c| is_id_part(*c)) {
            flags.push(c);
            self.bump();
        }
        Ok(Tok::Regex {
            pattern: Rc::from(pattern),
            flags: Rc::from(flags),
        })
    }
}
