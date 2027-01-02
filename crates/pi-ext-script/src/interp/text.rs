//! Values as text within a budget. An array that holds another array twice, as `a = [a, a]`
//! repeated, renders exponentially long text from a small value, so the writer counts bytes and
//! visited values as it goes and stops at the budget.

use super::{Machine, R};
use crate::error::Pos;
use crate::numfmt::{number_to_string, string_to_number};
use crate::value::{Class, FuncKind, Val};
use std::rc::Rc;

const MAX_JOIN_DEPTH: usize = 64;

/// What one conversion may write and visit. Values that write nothing, as empty arrays, still
/// count as visits.
pub(crate) struct TextBudget {
    max_bytes: usize,
    max_visits: usize,
    visits_left: usize,
}

/// The text passed its budget.
pub(crate) struct Exceeded;

impl TextBudget {
    pub(crate) fn new(max_bytes: usize) -> TextBudget {
        let max_visits = max_bytes.max(1024);
        TextBudget {
            max_bytes,
            max_visits,
            visits_left: max_visits,
        }
    }

    fn visits_used(&self) -> usize {
        self.max_visits - self.visits_left
    }
}

/// Appends `v` as text to `out`. Stops once `out` is longer than the budget.
pub(crate) fn write_text(
    v: &Val,
    out: &mut String,
    budget: &mut TextBudget,
) -> Result<(), Exceeded> {
    write(v, out, &mut Vec::new(), budget)
}

fn write(
    v: &Val,
    out: &mut String,
    seen: &mut Vec<usize>,
    budget: &mut TextBudget,
) -> Result<(), Exceeded> {
    budget.visits_left = budget.visits_left.checked_sub(1).ok_or(Exceeded)?;
    match v {
        Val::Undefined => out.push_str("undefined"),
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Num(n) => out.push_str(&number_to_string(*n)),
        Val::Str(s) => out.push_str(s),
        Val::Arr(a) => {
            let id = Rc::as_ptr(a) as usize;
            if seen.contains(&id) || seen.len() >= MAX_JOIN_DEPTH {
                return Ok(());
            }
            seen.push(id);
            // Writing text runs no script code, so nothing changes the items meanwhile.
            let items = a.items.borrow();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !item.is_nullish() {
                    write(item, out, seen, budget)?;
                }
                if out.len() > budget.max_bytes {
                    return Err(Exceeded);
                }
            }
            seen.pop();
        }
        Val::Obj(o) => match &o.class {
            Class::Plain => out.push_str("[object Object]"),
            Class::Regex(re) => {
                out.push('/');
                out.push_str(re.source());
                out.push('/');
                out.push_str(re.flags());
            }
            Class::Error => {
                let props = o.props.borrow();
                let name = error_field(props.get("name"), "Error");
                let message = error_field(props.get("message"), "");
                out.push_str(&name);
                if !message.is_empty() {
                    out.push_str(": ");
                    out.push_str(&message);
                }
            }
        },
        Val::Func(f) => match &f.kind {
            FuncKind::Closure { def, .. } => {
                out.push_str("function ");
                out.push_str(def.name.as_deref().unwrap_or(""));
                out.push_str("() { [code] }");
            }
            _ => out.push_str("function () { [native code] }"),
        },
    }
    if out.len() > budget.max_bytes {
        return Err(Exceeded);
    }
    Ok(())
}

/// Text of `v` without recursing into arrays and objects, which read as `[object Object]`. Text
/// of an array or object goes through [`Machine::text`], which charges steps and fails past
/// `max_string_bytes`.
pub(crate) fn flat_text(v: &Val) -> Rc<str> {
    match v {
        Val::Str(s) => s.clone(),
        Val::Arr(_) | Val::Obj(_) => Rc::from("[object Object]"),
        other => {
            let mut out = String::new();
            let _ = write_text(other, &mut out, &mut TextBudget::new(usize::MAX));
            Rc::from(out)
        }
    }
}

/// `Number(v)`.
pub(crate) fn to_number(v: &Val) -> f64 {
    match v {
        Val::Undefined | Val::Func(_) => f64::NAN,
        Val::Null => 0.0,
        Val::Bool(b) => f64::from(u8::from(*b)),
        Val::Num(n) => *n,
        Val::Str(s) => string_to_number(s),
        Val::Arr(_) => joined_number(v, &mut Vec::new()),
        Val::Obj(o) => match &o.class {
            // `name: message` holds a colon, which no number does.
            Class::Error => {
                let props = o.props.borrow();
                if error_field(props.get("message"), "").is_empty() {
                    string_to_number(&error_field(props.get("name"), "Error"))
                } else {
                    f64::NAN
                }
            }
            Class::Plain | Class::Regex(_) => f64::NAN,
        },
    }
}

/// The number that `v` reads as once [`write_text`] writes it inside an array. An array with two
/// or more items writes a comma, which no number holds, so no text is needed: only a chain of
/// single items is followed.
fn joined_number(v: &Val, seen: &mut Vec<usize>) -> f64 {
    match v {
        Val::Undefined | Val::Null => 0.0,
        Val::Bool(_) => f64::NAN,
        // Text drops the sign of -0.
        Val::Num(n) => n + 0.0,
        Val::Arr(a) => {
            let id = Rc::as_ptr(a) as usize;
            if seen.contains(&id) || seen.len() >= MAX_JOIN_DEPTH {
                return 0.0;
            }
            seen.push(id);
            match a.items.borrow().as_slice() {
                [] => 0.0,
                [item] => joined_number(item, seen),
                _ => f64::NAN,
            }
        }
        other => to_number(other),
    }
}

fn error_field(v: Option<&Val>, default: &str) -> Rc<str> {
    v.map_or_else(|| Rc::from(default), flat_text)
}

impl Machine {
    /// `v` as text. Text built from a value fails with a limit error once it passes
    /// `max_string_bytes`; a string is returned as it is.
    pub(crate) fn text(&mut self, v: &Val, pos: Pos) -> R<Rc<str>> {
        if let Val::Str(s) = v {
            return Ok(s.clone());
        }
        let mut out = String::new();
        let mut budget = TextBudget::new(self.limits.max_string_bytes);
        if write_text(v, &mut out, &mut budget).is_err() {
            return Err(self.limit("string too long", pos));
        }
        self.charge((out.len() / 1024 + budget.visits_used() / 64) as u64, pos)?;
        Ok(Rc::from(out))
    }

    /// The primitive of `v`: arrays, objects and functions become text within the text limit.
    pub(crate) fn primitive(&mut self, v: &Val, pos: Pos) -> R<Val> {
        match v {
            Val::Arr(_) | Val::Obj(_) | Val::Func(_) => Ok(Val::Str(self.text(v, pos)?)),
            other => Ok(other.clone()),
        }
    }

    /// `v` as a property key. Keys built from arrays and objects cost what [`Machine::text`] costs.
    pub(crate) fn key(&mut self, v: &Val, pos: Pos) -> R<Rc<str>> {
        match v {
            Val::Num(n) => Ok(Rc::from(number_to_string(*n))),
            other => self.text(other, pos),
        }
    }
}
