//! Compiles the regex tree to a backtracking program and runs it with an explicit stack.

use super::parse::{Class, ClassItem, Node};

const MAX_INSTS: usize = 50_000;

#[derive(Debug, Clone)]
pub(super) enum Inst {
    Match,
    Char(char),
    Any,
    Class(usize),
    Start,
    End,
    WordBoundary(bool),
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Mark(usize),
    Check(usize),
    Look { negate: bool, end: usize },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Flags {
    pub icase: bool,
    pub multiline: bool,
    pub dotall: bool,
}

#[derive(Debug)]
pub(super) struct Prog {
    insts: Vec<Inst>,
    classes: Vec<Class>,
    pub slots: usize,
    regs: usize,
    flags: Flags,
}

pub(super) struct Exhausted;

struct Compiler {
    insts: Vec<Inst>,
    classes: Vec<Class>,
    regs: usize,
    icase: bool,
}

pub(super) fn compile(node: &Node, groups: usize, flags: Flags) -> Result<Prog, String> {
    let mut c = Compiler {
        insts: Vec::new(),
        classes: Vec::new(),
        regs: 0,
        icase: flags.icase,
    };
    c.insts.push(Inst::Save(0));
    c.emit(node)?;
    c.insts.push(Inst::Save(1));
    c.insts.push(Inst::Match);
    Ok(Prog {
        insts: c.insts,
        classes: c.classes,
        slots: (groups + 1) * 2,
        regs: c.regs,
        flags,
    })
}

fn nullable(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Start | Node::End | Node::WordBoundary(_) | Node::Look(..) => true,
        Node::Char(_) | Node::Any | Node::Class(_) => false,
        Node::Group(n, _) => nullable(n),
        Node::Concat(items) => items.iter().all(nullable),
        Node::Alt(items) => items.iter().any(nullable),
        Node::Repeat { node, min, .. } => *min == 0 || nullable(node),
    }
}

impl Compiler {
    fn push(&mut self, inst: Inst) -> Result<usize, String> {
        if self.insts.len() >= MAX_INSTS {
            return Err("pattern too large".into());
        }
        self.insts.push(inst);
        Ok(self.insts.len() - 1)
    }

    fn emit(&mut self, node: &Node) -> Result<(), String> {
        match node {
            Node::Empty => {}
            Node::Char(ch) => {
                let ch = if self.icase { fold(*ch) } else { *ch };
                self.push(Inst::Char(ch))?;
            }
            Node::Any => {
                self.push(Inst::Any)?;
            }
            Node::Class(class) => {
                self.classes.push(class.clone());
                self.push(Inst::Class(self.classes.len() - 1))?;
            }
            Node::Start => {
                self.push(Inst::Start)?;
            }
            Node::End => {
                self.push(Inst::End)?;
            }
            Node::WordBoundary(neg) => {
                self.push(Inst::WordBoundary(*neg))?;
            }
            Node::Group(inner, index) => match index {
                Some(i) => {
                    self.push(Inst::Save(i * 2))?;
                    self.emit(inner)?;
                    self.push(Inst::Save(i * 2 + 1))?;
                }
                None => self.emit(inner)?,
            },
            Node::Look(inner, negate) => {
                let at = self.push(Inst::Look {
                    negate: *negate,
                    end: 0,
                })?;
                self.emit(inner)?;
                self.push(Inst::Match)?;
                let end = self.insts.len();
                self.insts[at] = Inst::Look {
                    negate: *negate,
                    end,
                };
            }
            Node::Concat(items) => {
                for item in items {
                    self.emit(item)?;
                }
            }
            Node::Alt(alts) => {
                let mut jumps = Vec::new();
                for (i, alt) in alts.iter().enumerate() {
                    if i + 1 < alts.len() {
                        let split = self.push(Inst::Split(0, 0))?;
                        self.emit(alt)?;
                        jumps.push(self.push(Inst::Jmp(0))?);
                        let next = self.insts.len();
                        self.insts[split] = Inst::Split(split + 1, next);
                    } else {
                        self.emit(alt)?;
                    }
                }
                let end = self.insts.len();
                for j in jumps {
                    self.insts[j] = Inst::Jmp(end);
                }
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.repeat(node, *min, *max, *greedy)?,
        }
        Ok(())
    }

    fn split(&self, body: usize, exit: usize, greedy: bool) -> Inst {
        if greedy {
            Inst::Split(body, exit)
        } else {
            Inst::Split(exit, body)
        }
    }

    fn repeat(
        &mut self,
        node: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    ) -> Result<(), String> {
        for _ in 0..min {
            self.emit(node)?;
        }
        match max {
            None => {
                let guard = nullable(node).then(|| {
                    self.regs += 1;
                    self.regs - 1
                });
                let top = self.push(Inst::Split(0, 0))?;
                if let Some(r) = guard {
                    self.push(Inst::Mark(r))?;
                }
                self.emit(node)?;
                if let Some(r) = guard {
                    self.push(Inst::Check(r))?;
                }
                self.push(Inst::Jmp(top))?;
                let exit = self.insts.len();
                self.insts[top] = self.split(top + 1, exit, greedy);
            }
            Some(max) => {
                let mut splits = Vec::new();
                for _ in min..max {
                    splits.push(self.push(Inst::Split(0, 0))?);
                    self.emit(node)?;
                }
                let exit = self.insts.len();
                for s in splits {
                    self.insts[s] = self.split(s + 1, exit, greedy);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn upper(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

pub(super) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn items_have(class: &Class, c: char) -> bool {
    class.items.iter().any(|item| match item {
        ClassItem::Range(a, b) => *a <= c && c <= *b,
        ClassItem::Digit(neg) => c.is_ascii_digit() != *neg,
        ClassItem::Word(neg) => is_word(c) != *neg,
        ClassItem::Space(neg) => is_space(c) != *neg,
    })
}

enum Backtrack {
    Alt(usize, usize),
    Slot(usize, Option<usize>),
    Reg(usize, usize),
}

impl Prog {
    fn class_matches(&self, idx: usize, c: char) -> bool {
        let class = &self.classes[idx];
        let hit = items_have(class, c)
            || (self.flags.icase && (items_have(class, fold(c)) || items_have(class, upper(c))));
        hit != class.negated
    }

    /// Tries to match starting exactly at `pos`; fills `slots` on success.
    pub(super) fn run(
        &self,
        s: &str,
        pos: usize,
        slots: &mut [Option<usize>],
        budget: &mut u64,
    ) -> Result<bool, Exhausted> {
        let mut regs = vec![usize::MAX; self.regs];
        self.run_from(s, pos, 0, slots, &mut regs, budget)
    }

    fn run_from(
        &self,
        s: &str,
        mut pos: usize,
        mut pc: usize,
        slots: &mut [Option<usize>],
        regs: &mut [usize],
        budget: &mut u64,
    ) -> Result<bool, Exhausted> {
        let mut stack: Vec<Backtrack> = Vec::new();
        loop {
            if *budget == 0 {
                return Err(Exhausted);
            }
            *budget -= 1;
            let next = s.get(pos..).and_then(|rest| rest.chars().next());
            let ok = match &self.insts[pc] {
                Inst::Match => return Ok(true),
                Inst::Char(want) => match next {
                    Some(c) if c == *want || (self.flags.icase && fold(c) == *want) => {
                        pos += c.len_utf8();
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Any => match next {
                    Some(c) if self.flags.dotall || !is_line_terminator(c) => {
                        pos += c.len_utf8();
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Class(idx) => match next {
                    Some(c) if self.class_matches(*idx, c) => {
                        pos += c.len_utf8();
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Start => {
                    let prev = s[..pos].chars().next_back();
                    let ok = prev.is_none()
                        || (self.flags.multiline && prev.is_some_and(is_line_terminator));
                    pc += 1;
                    ok
                }
                Inst::End => {
                    let ok = next.is_none()
                        || (self.flags.multiline && next.is_some_and(is_line_terminator));
                    pc += 1;
                    ok
                }
                Inst::WordBoundary(negate) => {
                    let before = s[..pos].chars().next_back().is_some_and(is_word);
                    let after = next.is_some_and(is_word);
                    pc += 1;
                    (before != after) != *negate
                }
                Inst::Split(a, b) => {
                    stack.push(Backtrack::Alt(*b, pos));
                    pc = *a;
                    true
                }
                Inst::Jmp(to) => {
                    pc = *to;
                    true
                }
                Inst::Save(slot) => {
                    stack.push(Backtrack::Slot(*slot, slots[*slot]));
                    slots[*slot] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Mark(r) => {
                    stack.push(Backtrack::Reg(*r, regs[*r]));
                    regs[*r] = pos;
                    pc += 1;
                    true
                }
                Inst::Check(r) => {
                    pc += 1;
                    regs[*r] != pos
                }
                Inst::Look { negate, end } => {
                    let mut sub = slots.to_vec();
                    let mut sub_regs = regs.to_vec();
                    let matched = self.run_from(s, pos, pc + 1, &mut sub, &mut sub_regs, budget)?;
                    if matched && !negate {
                        for (i, value) in sub.into_iter().enumerate() {
                            if slots[i] != value {
                                stack.push(Backtrack::Slot(i, slots[i]));
                                slots[i] = value;
                            }
                        }
                    }
                    pc = *end;
                    matched != *negate
                }
            };
            if ok {
                continue;
            }
            loop {
                match stack.pop() {
                    None => return Ok(false),
                    Some(Backtrack::Alt(to, at)) => {
                        pc = to;
                        pos = at;
                        break;
                    }
                    Some(Backtrack::Slot(slot, value)) => slots[slot] = value,
                    Some(Backtrack::Reg(r, value)) => regs[r] = value,
                }
            }
        }
    }
}
