//! Global functions and static namespaces: Error, Number, String, Array, Object, Math, Promise, console.

use super::{MathFn, Native, arg, to_integer};
use crate::Host;
use crate::error::Pos;
use crate::interp::ops::{describe, property_key, to_number, to_string};
use crate::interp::props::own_keys;
use crate::interp::{Machine, R};
use crate::numfmt;
use crate::value::{Class, FuncKind, Props, Val};
use std::rc::Rc;

fn math(f: MathFn, args: &[Val]) -> f64 {
    let x = to_number(&arg(args, 0));
    match f {
        MathFn::Abs => x.abs(),
        MathFn::Floor => x.floor(),
        MathFn::Ceil => x.ceil(),
        MathFn::Round => {
            let floor = x.floor();
            if x - floor >= 0.5 { floor + 1.0 } else { floor }
        }
        MathFn::Trunc => x.trunc(),
        MathFn::Sign => {
            if x.is_nan() || x == 0.0 {
                x
            } else {
                x.signum()
            }
        }
        MathFn::Pow => {
            crate::interp::ops::arith(crate::ast::BinOp::Pow, x, to_number(&arg(args, 1)))
        }
        MathFn::Sqrt => x.sqrt(),
        MathFn::Cbrt => x.cbrt(),
        MathFn::Log => x.ln(),
        MathFn::Log2 => x.log2(),
        MathFn::Log10 => x.log10(),
        MathFn::Exp => x.exp(),
        MathFn::Min | MathFn::Max | MathFn::Hypot => {
            let nums: Vec<f64> = args.iter().map(to_number).collect();
            match f {
                MathFn::Hypot => nums.iter().map(|n| n * n).sum::<f64>().sqrt(),
                _ if nums.iter().any(|n| n.is_nan()) => f64::NAN,
                MathFn::Min => nums.into_iter().fold(f64::INFINITY, f64::min),
                _ => nums.into_iter().fold(f64::NEG_INFINITY, f64::max),
            }
        }
    }
}

fn entries_of(m: &mut Machine, v: &Val, pos: Pos) -> R<Vec<(Rc<str>, Val)>> {
    if v.is_nullish() {
        return Err(m.type_error(format!("cannot convert {} to object", describe(v)), pos));
    }
    let keys = own_keys(v);
    m.charge(keys.len() as u64 / 8, pos)?;
    let mut out = Vec::with_capacity(keys.len());
    for k in keys {
        let item = m.get_named(v, &k, pos)?;
        out.push((k, item));
    }
    Ok(out)
}

fn array_from(m: &mut Machine, h: &mut dyn Host, args: &[Val], pos: Pos) -> R<Val> {
    let source = arg(args, 0);
    let items = match &source {
        Val::Arr(_) | Val::Str(_) => m.iterate(&source, pos)?,
        Val::Num(n) => {
            let len = to_integer(&Val::Num(*n)).max(0.0) as usize;
            m.check_items(len, pos)?;
            vec![Val::Undefined; len]
        }
        Val::Obj(_) => {
            let len_val = m.get_named(&source, &Rc::from("length"), pos)?;
            let len = to_integer(&len_val).max(0.0) as usize;
            m.check_items(len, pos)?;
            m.charge(len as u64 / 8, pos)?;
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                out.push(m.get_named(&source, &Rc::from(i.to_string()), pos)?);
            }
            out
        }
        _ => Vec::new(),
    };
    let map = arg(args, 1);
    if matches!(map, Val::Undefined) {
        return Ok(Val::new_array(items));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.into_iter().enumerate() {
        out.push(m.call_function(h, &map, vec![item, Val::Num(i as f64)], pos)?);
    }
    Ok(Val::new_array(out))
}

pub(super) fn call(
    m: &mut Machine,
    h: &mut dyn Host,
    n: Native,
    args: Vec<Val>,
    pos: Pos,
) -> R<Val> {
    let a0 = arg(&args, 0);
    Ok(match n {
        Native::Error(t) => {
            let message = if a0.is_nullish() {
                Rc::from("")
            } else {
                to_string(&a0)
            };
            Machine::error_value(t.name(), &message)
        }
        Native::Number => Val::Num(if args.is_empty() { 0.0 } else { to_number(&a0) }),
        Native::String => {
            if args.is_empty() {
                Val::string("")
            } else {
                let s = to_string(&a0);
                if s.len() > m.limits.max_string_bytes {
                    return Err(m.limit("string too long", pos));
                }
                Val::Str(s)
            }
        }
        Native::Boolean => Val::Bool(a0.truthy()),
        Native::Array => {
            if let (Val::Num(len), 1) = (&a0, args.len()) {
                let Some(len) = crate::interp::ops::num_index(*len) else {
                    return Err(m.throw("RangeError", "invalid array length", pos));
                };
                m.check_items(len, pos)?;
                m.charge(len as u64 / 8, pos)?;
                Val::new_array(vec![Val::Undefined; len])
            } else {
                Val::new_array(args)
            }
        }
        Native::ArrayOf => Val::new_array(args),
        Native::Object => match a0 {
            Val::Arr(_) | Val::Obj(_) | Val::Func(_) => a0,
            _ => Val::new_object(Props::default(), Class::Plain),
        },
        Native::IsNaN => Val::Bool(to_number(&a0).is_nan()),
        Native::IsFinite => Val::Bool(to_number(&a0).is_finite()),
        Native::ParseInt => {
            let radix = match arg(&args, 1) {
                Val::Undefined => 0,
                r => to_integer(&r) as i64,
            };
            Val::Num(numfmt::parse_int(&to_string(&a0), radix))
        }
        Native::ParseFloat => Val::Num(numfmt::parse_float(&to_string(&a0))),
        Native::NumberIsInteger => {
            Val::Bool(matches!(a0, Val::Num(x) if x.is_finite() && x.fract() == 0.0))
        }
        Native::NumberIsSafeInteger => Val::Bool(
            matches!(a0, Val::Num(x) if x.is_finite() && x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0),
        ),
        Native::NumberIsFinite => Val::Bool(matches!(a0, Val::Num(x) if x.is_finite())),
        Native::NumberIsNaN => Val::Bool(matches!(a0, Val::Num(x) if x.is_nan())),
        Native::ArrayIsArray => Val::Bool(matches!(a0, Val::Arr(_))),
        Native::ArrayFrom => return array_from(m, h, &args, pos),
        Native::ObjectKeys => {
            let keys = entries_of(m, &a0, pos)?
                .into_iter()
                .map(|(k, _)| Val::Str(k))
                .collect();
            Val::new_array(keys)
        }
        Native::ObjectValues => Val::new_array(
            entries_of(m, &a0, pos)?
                .into_iter()
                .map(|(_, v)| v)
                .collect(),
        ),
        Native::ObjectEntries => {
            let pairs = entries_of(m, &a0, pos)?
                .into_iter()
                .map(|(k, v)| Val::new_array(vec![Val::Str(k), v]))
                .collect();
            Val::new_array(pairs)
        }
        Native::ObjectAssign => {
            if !matches!(a0, Val::Obj(_)) {
                return Err(m.type_error("Object.assign target must be an object", pos));
            }
            for source in args.iter().skip(1) {
                if source.is_nullish() {
                    continue;
                }
                for (k, v) in entries_of(m, source, pos)? {
                    m.set_prop(&a0, &Val::Str(k), v, pos)?;
                }
            }
            a0
        }
        Native::ObjectFromEntries => {
            let mut props = Props::default();
            for entry in m.iterate(&a0, pos)? {
                let key = m.get_prop(&entry, &Val::Num(0.0), pos)?;
                let value = m.get_prop(&entry, &Val::Num(1.0), pos)?;
                props.set(property_key(&key), value);
                m.check_items(props.len(), pos)?;
            }
            Val::new_object(props, Class::Plain)
        }
        Native::ObjectFreeze | Native::PromiseResolve => a0,
        Native::Math(f) => Val::Num(math(f, &args)),
        Native::PromiseAll => Val::new_array(m.iterate(&a0, pos)?),
        Native::PromiseAllSettled => {
            let settled = m
                .iterate(&a0, pos)?
                .into_iter()
                .map(|value| {
                    let mut props = Props::default();
                    props.set(Rc::from("status"), Val::string("fulfilled"));
                    props.set(Rc::from("value"), value);
                    Val::new_object(props, Class::Plain)
                })
                .collect();
            Val::new_array(settled)
        }
        Native::ConsoleLog => {
            if m.has_log {
                let log = Val::new_function(FuncKind::Host(Rc::from("log")));
                m.call_function(h, &log, args, pos)?;
            }
            Val::Undefined
        }
        Native::JsonStringify => return super::json::stringify(m, &args, pos),
        Native::JsonParse => return super::json::parse(m, &args, pos),
    })
}
