//! Tokenizer. Produces the whole token list up front; template literals and regex
//! literals are resolved here using brace tracking and the previous token.

mod literal;

use crate::error::{ErrorKind, Pos, ScriptError};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Num(f64),
    Str(Rc<str>),
    Ident(Rc<str>),
    Punct(&'static str),
    /// A template chunk; `head` when it starts at a backtick, `tail` when it ends at one.
    Template {
        text: Rc<str>,
        head: bool,
        tail: bool,
    },
    Regex {
        pattern: Rc<str>,
        flags: Rc<str>,
    },
    Eof,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub tok: Tok,
    pub pos: Pos,
    pub nl_before: bool,
}

const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "**", "<<", ">>", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%",
    "&", "|", "^", "!", "~", "?", ":", "=", ".",
];

const REGEX_AFTER_KEYWORDS: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "await",
    "yield",
];

pub(crate) fn tokenize(source: &str) -> Result<Vec<Token>, ScriptError> {
    let mut lx = Lexer {
        chars: source.chars().collect(),
        i: 0,
        line: 1,
        col: 1,
        names: HashMap::new(),
        braces: Vec::new(),
        out: Vec::new(),
    };
    lx.run()?;
    Ok(lx.out)
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    names: HashMap<String, Rc<str>>,
    /// One entry per open `{`; `true` marks a template substitution `${`.
    braces: Vec<bool>,
    out: Vec<Token>,
}

fn is_id_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_id_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '\u{200c}' || c == '\u{200d}'
}

impl Lexer {
    fn peek(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.i).copied()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
        }
    }

    fn err(&self, pos: Pos, message: impl Into<String>) -> ScriptError {
        ScriptError::new(ErrorKind::Syntax, message, pos)
    }

    fn intern(&mut self, s: String) -> Rc<str> {
        if let Some(rc) = self.names.get(&s) {
            return rc.clone();
        }
        let rc: Rc<str> = Rc::from(s.as_str());
        self.names.insert(s, rc.clone());
        rc
    }

    /// Skips whitespace and comments; reports whether a line break was crossed.
    fn skip_trivia(&mut self) -> Result<bool, ScriptError> {
        let mut nl = false;
        if self.i == 0 && self.peek(0) == Some('#') && self.peek(1) == Some('!') {
            while self.peek(0).is_some_and(|c| c != '\n') {
                self.bump();
            }
        }
        while let Some(c) = self.peek(0) {
            if c == '\n' || c == '\u{2028}' || c == '\u{2029}' {
                nl = true;
                self.bump();
            } else if c.is_whitespace() || c == '\u{feff}' {
                self.bump();
            } else if c == '/' && self.peek(1) == Some('/') {
                while self.peek(0).is_some_and(|c| c != '\n') {
                    self.bump();
                }
            } else if c == '/' && self.peek(1) == Some('*') {
                let start = self.pos();
                self.bump();
                self.bump();
                loop {
                    match self.bump() {
                        None => return Err(self.err(start, "unterminated comment")),
                        Some('*') if self.peek(0) == Some('/') => {
                            self.bump();
                            break;
                        }
                        Some('\n') => nl = true,
                        Some(_) => {}
                    }
                }
            } else {
                break;
            }
        }
        Ok(nl)
    }

    fn regex_allowed(&self) -> bool {
        match self.out.last().map(|t| &t.tok) {
            None => true,
            Some(Tok::Num(_) | Tok::Str(_) | Tok::Regex { .. }) => false,
            Some(Tok::Template { tail, .. }) => !tail,
            Some(Tok::Ident(name)) => REGEX_AFTER_KEYWORDS.contains(&name.as_ref()),
            Some(Tok::Punct(p)) => !matches!(*p, ")" | "]" | "}"),
            Some(Tok::Eof) => false,
        }
    }

    fn push(&mut self, tok: Tok, pos: Pos, nl_before: bool) {
        self.out.push(Token {
            tok,
            pos,
            nl_before,
        });
    }

    fn run(&mut self) -> Result<(), ScriptError> {
        loop {
            let nl = self.skip_trivia()?;
            let pos = self.pos();
            let Some(c) = self.peek(0) else {
                self.push(Tok::Eof, pos, true);
                return Ok(());
            };
            let tok = if c.is_ascii_digit()
                || (c == '.' && self.peek(1).is_some_and(|d| d.is_ascii_digit()))
            {
                self.number(pos)?
            } else if c == '"' || c == '\'' {
                self.bump();
                Tok::Str(self.string(c, pos)?)
            } else if c == '`' {
                self.bump();
                self.template(true, pos)?
            } else if is_id_start(c) || c == '\\' {
                self.ident(pos)?
            } else if c == '/' && self.regex_allowed() {
                self.regex(pos)?
            } else if c == '}' && self.braces.last() == Some(&true) {
                self.braces.pop();
                self.bump();
                self.template(false, pos)?
            } else {
                self.punct(pos)?
            };
            self.push(tok, pos, nl);
        }
    }

    fn punct(&mut self, pos: Pos) -> Result<Tok, ScriptError> {
        for p in PUNCTS {
            let matches = p
                .chars()
                .enumerate()
                .all(|(k, ch)| self.peek(k) == Some(ch));
            if !matches {
                continue;
            }
            // `a?.5:b` is a conditional, not optional chaining.
            if *p == "?." && self.peek(2).is_some_and(|d| d.is_ascii_digit()) {
                continue;
            }
            for _ in 0..p.len() {
                self.bump();
            }
            match *p {
                "{" => self.braces.push(false),
                "}" => {
                    self.braces.pop();
                }
                _ => {}
            }
            return Ok(Tok::Punct(p));
        }
        let c = self.peek(0).unwrap_or(' ');
        Err(self.err(pos, format!("unexpected character '{c}'")))
    }

    fn ident(&mut self, pos: Pos) -> Result<Tok, ScriptError> {
        let mut s = String::new();
        while let Some(c) = self.peek(0) {
            if c == '\\' {
                return Err(self.err(pos, "escapes in identifiers are not supported"));
            }
            if !is_id_part(c) {
                break;
            }
            s.push(c);
            self.bump();
        }
        Ok(Tok::Ident(self.intern(s)))
    }
}
