//! `JSON.stringify` and `JSON.parse`.

use super::{arg, to_integer};
use crate::error::Pos;
use crate::interp::ops::to_string;
use crate::interp::{Machine, R};
use crate::numfmt::number_to_string;
use crate::value::{Class, Val};
use std::fmt::Write as _;
use std::rc::Rc;

const MAX_DEPTH: usize = 256;

fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Writer<'a> {
    m: &'a mut Machine,
    indent: String,
    ancestors: Vec<usize>,
    out: String,
    pos: Pos,
}

impl Writer<'_> {
    fn newline(&mut self, depth: usize) {
        if !self.indent.is_empty() {
            self.out.push('\n');
            for _ in 0..depth {
                self.out.push_str(&self.indent);
            }
        }
    }

    fn enter(&mut self, id: usize) -> R<()> {
        if self.ancestors.contains(&id) {
            return Err(self
                .m
                .type_error("converting circular structure to JSON", self.pos));
        }
        if self.ancestors.len() >= MAX_DEPTH {
            return Err(self
                .m
                .limit("value is nested too deeply for JSON", self.pos));
        }
        if self.out.len() > self.m.limits.max_string_bytes {
            return Err(self.m.limit("string too long", self.pos));
        }
        self.ancestors.push(id);
        Ok(())
    }

    /// Writes `v`; returns false (writing nothing) for values JSON omits.
    fn write(&mut self, v: &Val, depth: usize) -> R<bool> {
        match v {
            Val::Undefined | Val::Func(_) => return Ok(false),
            Val::Null => self.out.push_str("null"),
            Val::Bool(b) => self.out.push_str(if *b { "true" } else { "false" }),
            Val::Num(n) if n.is_finite() => self.out.push_str(&number_to_string(*n)),
            Val::Num(_) => self.out.push_str("null"),
            Val::Str(s) => quote(s, &mut self.out),
            Val::Arr(a) => {
                self.enter(Rc::as_ptr(a) as usize)?;
                let items = a.items.borrow().clone();
                self.m.charge(items.len() as u64 / 8, self.pos)?;
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.newline(depth + 1);
                    if !self.write(item, depth + 1)? {
                        self.out.push_str("null");
                    }
                }
                if !items.is_empty() {
                    self.newline(depth);
                }
                self.out.push(']');
                self.ancestors.pop();
            }
            Val::Obj(o) => {
                self.enter(Rc::as_ptr(o) as usize)?;
                let entries: Vec<(Rc<str>, Val)> = match o.class {
                    Class::Regex(_) => Vec::new(),
                    _ => o.props.borrow().iter().cloned().collect(),
                };
                self.m.charge(entries.len() as u64 / 8, self.pos)?;
                self.out.push('{');
                let mut first = true;
                for (k, item) in &entries {
                    if matches!(item, Val::Undefined | Val::Func(_)) {
                        continue;
                    }
                    if !first {
                        self.out.push(',');
                    }
                    first = false;
                    self.newline(depth + 1);
                    quote(k, &mut self.out);
                    self.out.push(':');
                    if !self.indent.is_empty() {
                        self.out.push(' ');
                    }
                    self.write(item, depth + 1)?;
                }
                if !first {
                    self.newline(depth);
                }
                self.out.push('}');
                self.ancestors.pop();
            }
        }
        Ok(true)
    }
}

pub(super) fn stringify(m: &mut Machine, args: &[Val], pos: Pos) -> R<Val> {
    if !arg(args, 1).is_nullish() {
        return Err(m.type_error("JSON.stringify replacer is not supported", pos));
    }
    let indent = match arg(args, 2) {
        Val::Num(n) => " ".repeat(to_integer(&Val::Num(n)).clamp(0.0, 10.0) as usize),
        Val::Str(s) => s.chars().take(10).collect(),
        _ => String::new(),
    };
    let mut w = Writer {
        m: &mut *m,
        indent,
        ancestors: Vec::new(),
        out: String::new(),
        pos,
    };
    if !w.write(&arg(args, 0), 0)? {
        return Ok(Val::Undefined);
    }
    let out = std::mem::take(&mut w.out);
    m.make_str(out, pos)
}

pub(super) fn parse(m: &mut Machine, args: &[Val], pos: Pos) -> R<Val> {
    if !matches!(arg(args, 1), Val::Undefined) {
        return Err(m.type_error("JSON.parse reviver is not supported", pos));
    }
    let text = to_string(&arg(args, 0));
    m.charge(text.len() as u64 / 64, pos)?;
    match serde_json::from_str::<crate::Json>(&text) {
        Ok(json) => Ok(Val::from_json(&json)),
        Err(e) => Err(m.throw("SyntaxError", format!("JSON.parse: {e}"), pos)),
    }
}
