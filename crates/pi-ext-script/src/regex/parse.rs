//! Regex pattern parser producing a small syntax tree.

#[derive(Debug, Clone)]
pub(super) enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone)]
pub(super) struct Class {
    pub items: Vec<ClassItem>,
    pub negated: bool,
}

#[derive(Debug, Clone)]
pub(super) enum Node {
    Empty,
    Char(char),
    Any,
    Class(Class),
    Start,
    End,
    WordBoundary(bool),
    Group(Box<Node>, Option<usize>),
    Look(Box<Node>, bool),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

const MAX_NESTING: usize = 100;
const MAX_REPEAT: u32 = 1000;

pub(super) struct Parsed {
    pub node: Node,
    pub groups: usize,
}

pub(super) fn parse(pattern: &str) -> Result<Parsed, String> {
    let mut p = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
        groups: 0,
        depth: 0,
    };
    let node = p.alternation()?;
    if p.pos < p.chars.len() {
        return Err("unmatched ')'".into());
    }
    Ok(Parsed {
        node,
        groups: p.groups,
    })
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    groups: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn alternation(&mut self) -> Result<Node, String> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err("pattern nested too deeply".into());
        }
        let mut alts = vec![self.concat()?];
        while self.eat('|') {
            alts.push(self.concat()?);
        }
        self.depth -= 1;
        Ok(if alts.len() == 1 {
            alts.pop().unwrap_or(Node::Empty)
        } else {
            Node::Alt(alts)
        })
    }

    fn concat(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.quantifier(atom)?);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Concat(items),
        })
    }

    fn atom(&mut self) -> Result<Node, String> {
        let Some(c) = self.peek() else {
            return Err("unexpected end of pattern".into());
        };
        self.pos += 1;
        match c {
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '.' => Ok(Node::Any),
            '(' => self.group(),
            '[' => self.class().map(Node::Class),
            '\\' => self.escape(),
            '*' | '+' | '?' => Err(format!("nothing to repeat before '{c}'")),
            '{' if self.quantifier_ahead() => Err("nothing to repeat before '{'".into()),
            _ => Ok(Node::Char(c)),
        }
    }

    fn group(&mut self) -> Result<Node, String> {
        let node = if self.eat('?') {
            match self.peek() {
                Some(':') => {
                    self.pos += 1;
                    Node::Group(Box::new(self.alternation()?), None)
                }
                Some('=') | Some('!') => {
                    let negate = self.peek() == Some('!');
                    self.pos += 1;
                    Node::Look(Box::new(self.alternation()?), negate)
                }
                Some('<') if !matches!(self.peek_at(1), Some('=') | Some('!')) => {
                    self.pos += 1;
                    while let Some(c) = self.peek() {
                        self.pos += 1;
                        if c == '>' {
                            break;
                        }
                        if !(c.is_alphanumeric() || c == '_' || c == '$') {
                            return Err("invalid group name".into());
                        }
                    }
                    self.groups += 1;
                    let index = self.groups;
                    Node::Group(Box::new(self.alternation()?), Some(index))
                }
                Some('<') => return Err("lookbehind is not supported".into()),
                _ => return Err("invalid group".into()),
            }
        } else {
            self.groups += 1;
            let index = self.groups;
            Node::Group(Box::new(self.alternation()?), Some(index))
        };
        if !self.eat(')') {
            return Err("missing ')'".into());
        }
        Ok(node)
    }

    fn quantifier_ahead(&self) -> bool {
        let mut i = self.pos;
        let mut digits = 0;
        while self.chars.get(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
            digits += 1;
        }
        if digits == 0 {
            return false;
        }
        if self.chars.get(i) == Some(&',') {
            i += 1;
            while self.chars.get(i).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
            }
        }
        self.chars.get(i) == Some(&'}')
    }

    fn number(&mut self) -> u32 {
        let mut n: u32 = 0;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(d);
            self.pos += 1;
        }
        n
    }

    fn quantifier(&mut self, atom: Node) -> Result<Node, String> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                self.pos += 1;
                if !self.quantifier_ahead() {
                    self.pos -= 1;
                    return Ok(atom);
                }
                let min = self.number();
                let max = if self.eat(',') {
                    if self.peek() == Some('}') {
                        None
                    } else {
                        Some(self.number())
                    }
                } else {
                    Some(min)
                };
                if max.is_some_and(|m| m < min) {
                    return Err("numbers out of order in {} quantifier".into());
                }
                if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
                    return Err("repetition count too large".into());
                }
                (min, max)
            }
            _ => return Ok(atom),
        };
        self.pos += 1;
        if matches!(
            atom,
            Node::Start | Node::End | Node::WordBoundary(_) | Node::Empty
        ) {
            return Err("nothing to repeat".into());
        }
        let greedy = !self.eat('?');
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }

    fn hex(&mut self, count: usize) -> Option<u32> {
        let mut n = 0;
        for i in 0..count {
            n = n * 16 + self.peek_at(i)?.to_digit(16)?;
        }
        self.pos += count;
        Some(n)
    }

    fn escaped_char(&mut self, c: char) -> Result<char, String> {
        Ok(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' => '\0',
            'x' => self
                .hex(2)
                .and_then(char::from_u32)
                .ok_or("invalid \\x escape")?,
            'u' if self.peek() == Some('{') => {
                self.pos += 1;
                let mut n: u32 = 0;
                while let Some(d) = self.peek().and_then(|c| c.to_digit(16)) {
                    n = n.saturating_mul(16).saturating_add(d);
                    self.pos += 1;
                }
                if !self.eat('}') {
                    return Err("invalid \\u{} escape".into());
                }
                char::from_u32(n).ok_or("invalid code point")?
            }
            'u' => self
                .hex(4)
                .and_then(char::from_u32)
                .ok_or("invalid \\u escape")?,
            _ => c,
        })
    }

    fn escape(&mut self) -> Result<Node, String> {
        let Some(c) = self.peek() else {
            return Err("pattern ends with '\\'".into());
        };
        self.pos += 1;
        let set = |item| {
            Node::Class(Class {
                items: vec![item],
                negated: false,
            })
        };
        Ok(match c {
            'd' | 'D' => set(ClassItem::Digit(c == 'D')),
            'w' | 'W' => set(ClassItem::Word(c == 'W')),
            's' | 'S' => set(ClassItem::Space(c == 'S')),
            'b' => Node::WordBoundary(false),
            'B' => Node::WordBoundary(true),
            '1'..='9' => return Err("backreferences are not supported".into()),
            _ => Node::Char(self.escaped_char(c)?),
        })
    }

    fn class(&mut self) -> Result<Class, String> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("missing ']'".into());
            };
            self.pos += 1;
            if c == ']' {
                break;
            }
            let start = if c == '\\' {
                let Some(e) = self.peek() else {
                    return Err("missing ']'".into());
                };
                self.pos += 1;
                match e {
                    'd' | 'D' => {
                        items.push(ClassItem::Digit(e == 'D'));
                        continue;
                    }
                    'w' | 'W' => {
                        items.push(ClassItem::Word(e == 'W'));
                        continue;
                    }
                    's' | 'S' => {
                        items.push(ClassItem::Space(e == 'S'));
                        continue;
                    }
                    'b' => '\u{8}',
                    _ => self.escaped_char(e)?,
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|n| n != ']') {
                self.pos += 1;
                let mut end = self.peek().unwrap_or(']');
                self.pos += 1;
                if end == '\\' {
                    let e = self.peek().ok_or("missing ']'")?;
                    self.pos += 1;
                    if matches!(e, 'd' | 'D' | 'w' | 'W' | 's' | 'S') {
                        return Err("invalid class range".into());
                    }
                    end = if e == 'b' {
                        '\u{8}'
                    } else {
                        self.escaped_char(e)?
                    };
                }
                if end < start {
                    return Err("class range out of order".into());
                }
                items.push(ClassItem::Range(start, end));
            } else {
                items.push(ClassItem::Range(start, start));
            }
        }
        Ok(Class { items, negated })
    }
}
