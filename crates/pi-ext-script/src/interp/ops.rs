//! Type conversions and operator semantics.

pub(crate) use super::text::{flat_text, to_number};
use super::{Machine, R};
use crate::ast::BinOp;
use crate::error::Pos;
use crate::value::{FuncKind, Val};
use std::cmp::Ordering;
use std::rc::Rc;

/// Short description of a value for error messages.
pub(crate) fn describe(v: &Val) -> String {
    match v {
        Val::Str(s) => {
            let short: String = s.chars().take(40).collect();
            format!("\"{short}\"")
        }
        Val::Arr(_) => "array".into(),
        Val::Obj(_) => "object".into(),
        other => flat_text(other).to_string(),
    }
}

/// Message for an uncaught thrown value: `.message` if present, else the value as text.
pub(crate) fn message_of(v: &Val) -> String {
    match v {
        Val::Obj(o) => {
            if let Some(m) = o.props.borrow().get("message") {
                return flat_text(m).to_string();
            }
            v.to_json().to_string()
        }
        Val::Arr(_) => v.to_json().to_string(),
        other => flat_text(other).to_string(),
    }
}

fn is_object(v: &Val) -> bool {
    matches!(v, Val::Arr(_) | Val::Obj(_) | Val::Func(_))
}

/// Array index for a numeric value, if it is a non-negative integer.
pub(crate) fn num_index(n: f64) -> Option<usize> {
    (n >= 0.0 && n.fract() == 0.0 && n < 4_294_967_295.0).then_some(n as usize)
}

/// Array index for a canonical numeric string key such as "0" or "12".
pub(crate) fn key_index(key: &str) -> Option<usize> {
    let b = key.as_bytes();
    if b.is_empty()
        || b.len() > 10
        || (b.len() > 1 && b[0] == b'0')
        || !b.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    key.parse::<u64>()
        .ok()
        .filter(|n| *n < 4_294_967_295)
        .map(|n| n as usize)
}

pub(crate) fn strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Undefined, Val::Undefined) | (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Arr(x), Val::Arr(y)) => Rc::ptr_eq(x, y),
        (Val::Obj(x), Val::Obj(y)) => Rc::ptr_eq(x, y),
        (Val::Func(x), Val::Func(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// `SameValueZero`, used by `includes`.
pub(crate) fn same_value_zero(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Num(x), Val::Num(y)) if x.is_nan() && y.is_nan() => true,
        _ => strict_eq(a, b),
    }
}

/// `==` once [`Machine::binary`] has turned an object compared with a primitive into text.
fn loose_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (x, y) if x.is_nullish() || y.is_nullish() => x.is_nullish() && y.is_nullish(),
        (Val::Num(x), Val::Str(_)) => *x == to_number(b),
        (Val::Str(_), Val::Num(y)) => to_number(a) == *y,
        (Val::Bool(_), _) => loose_eq(&Val::Num(to_number(a)), b),
        (_, Val::Bool(_)) => loose_eq(a, &Val::Num(to_number(b))),
        _ => strict_eq(a, b),
    }
}

/// `<` and friends on primitives; [`Machine::binary`] turns objects into text first.
fn compare(a: &Val, b: &Val) -> Option<Ordering> {
    match (a, b) {
        (Val::Str(x), Val::Str(y)) => Some(x.cmp(y)),
        _ => to_number(a).partial_cmp(&to_number(b)),
    }
}

pub(crate) fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    (n.trunc().rem_euclid(4_294_967_296.0) as u32) as i32
}

fn pow(base: f64, exp: f64) -> f64 {
    if exp.is_nan() || (base.abs() == 1.0 && exp.is_infinite()) {
        return f64::NAN;
    }
    base.powf(exp)
}

pub(crate) fn arith(op: BinOp, x: f64, y: f64) -> f64 {
    match op {
        BinOp::Sub => x - y,
        BinOp::Mul => x * y,
        BinOp::Div => x / y,
        BinOp::Rem => x % y,
        BinOp::Pow => pow(x, y),
        BinOp::BitAnd => f64::from(to_int32(x) & to_int32(y)),
        BinOp::BitOr => f64::from(to_int32(x) | to_int32(y)),
        BinOp::BitXor => f64::from(to_int32(x) ^ to_int32(y)),
        BinOp::Shl => f64::from(to_int32(x).wrapping_shl(to_int32(y) as u32 & 31)),
        BinOp::Shr => f64::from(to_int32(x) >> (to_int32(y) as u32 & 31)),
        BinOp::UShr => f64::from((to_int32(x) as u32) >> (to_int32(y) as u32 & 31)),
        _ => f64::NAN,
    }
}

impl Machine {
    pub(crate) fn add(&mut self, a: &Val, b: &Val, pos: Pos) -> R<Val> {
        if let (Val::Num(x), Val::Num(y)) = (a, b) {
            return Ok(Val::Num(x + y));
        }
        let (pa, pb) = (self.primitive(a, pos)?, self.primitive(b, pos)?);
        if matches!(pa, Val::Str(_)) || matches!(pb, Val::Str(_)) {
            let (sa, sb) = (flat_text(&pa), flat_text(&pb));
            let mut s = String::with_capacity(sa.len() + sb.len());
            s.push_str(&sa);
            s.push_str(&sb);
            return self.make_str(s, pos);
        }
        Ok(Val::Num(to_number(&pa) + to_number(&pb)))
    }

    pub(crate) fn binary(&mut self, op: BinOp, a: &Val, b: &Val, pos: Pos) -> R<Val> {
        let ordering = matches!(op, BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge);
        let equality = matches!(op, BinOp::Eq | BinOp::Ne);
        // Arrays and objects become text here, within the run's limits, rather than in the
        // conversions below, which have no limits to charge. `==` between two of them compares
        // identity and converts nothing.
        let converts = (ordering && (is_object(a) || is_object(b)))
            || (equality && is_object(a) != is_object(b));
        let (pa, pb);
        let (a, b) = if converts {
            (pa, pb) = (self.primitive(a, pos)?, self.primitive(b, pos)?);
            (&pa, &pb)
        } else {
            (a, b)
        };
        Ok(match op {
            BinOp::Add => return self.add(a, b, pos),
            BinOp::Eq => Val::Bool(loose_eq(a, b)),
            BinOp::Ne => Val::Bool(!loose_eq(a, b)),
            BinOp::StrictEq => Val::Bool(strict_eq(a, b)),
            BinOp::StrictNe => Val::Bool(!strict_eq(a, b)),
            BinOp::Lt => Val::Bool(compare(a, b) == Some(Ordering::Less)),
            BinOp::Gt => Val::Bool(compare(a, b) == Some(Ordering::Greater)),
            BinOp::Le => Val::Bool(matches!(
                compare(a, b),
                Some(Ordering::Less | Ordering::Equal)
            )),
            BinOp::Ge => Val::Bool(matches!(
                compare(a, b),
                Some(Ordering::Greater | Ordering::Equal)
            )),
            BinOp::In => Val::Bool(self.has_property(b, a, pos)?),
            BinOp::InstanceOf => Val::Bool(self.instance_of(a, b, pos)?),
            _ => match (a, b) {
                (Val::Num(x), Val::Num(y)) => Val::Num(arith(op, *x, *y)),
                _ => Val::Num(arith(op, to_number(a), to_number(b))),
            },
        })
    }

    fn instance_of(&mut self, v: &Val, ctor: &Val, pos: Pos) -> R<bool> {
        let Val::Func(f) = ctor else {
            return Err(self.type_error("right-hand side of instanceof is not callable", pos));
        };
        Ok(match &f.kind {
            FuncKind::Native(n) => crate::builtins::is_instance(*n, v),
            _ => false,
        })
    }
}
