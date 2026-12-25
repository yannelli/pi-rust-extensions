//! Built-in globals and methods (deterministic only: no time, randomness or I/O).

mod array;
mod global;
mod json;
mod regexp;
mod string;

use crate::Host;
use crate::error::Pos;
use crate::interp::ops::{to_number, to_string};
use crate::interp::{Machine, R};
use crate::numfmt;
use crate::value::{Class, FuncKind, Props, Val};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MathFn {
    Abs,
    Min,
    Max,
    Floor,
    Ceil,
    Round,
    Trunc,
    Sign,
    Pow,
    Sqrt,
    Cbrt,
    Log,
    Log2,
    Log10,
    Exp,
    Hypot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Native {
    Error(ErrorType),
    Number,
    String,
    Boolean,
    Array,
    Object,
    IsNaN,
    IsFinite,
    ParseInt,
    ParseFloat,
    NumberIsInteger,
    NumberIsFinite,
    NumberIsNaN,
    NumberIsSafeInteger,
    ArrayIsArray,
    ArrayFrom,
    ArrayOf,
    ObjectKeys,
    ObjectValues,
    ObjectEntries,
    ObjectAssign,
    ObjectFromEntries,
    ObjectFreeze,
    Math(MathFn),
    JsonStringify,
    JsonParse,
    PromiseAll,
    PromiseAllSettled,
    PromiseResolve,
    ConsoleLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorType {
    Error,
    TypeError,
    RangeError,
    SyntaxError,
    ReferenceError,
}

impl ErrorType {
    pub(crate) fn name(self) -> &'static str {
        match self {
            ErrorType::Error => "Error",
            ErrorType::TypeError => "TypeError",
            ErrorType::RangeError => "RangeError",
            ErrorType::SyntaxError => "SyntaxError",
            ErrorType::ReferenceError => "ReferenceError",
        }
    }
}

fn native(n: Native) -> Val {
    Val::new_function(FuncKind::Native(n))
}

fn namespace(entries: &[(&str, Val)]) -> Val {
    let mut props = Props::default();
    for (k, v) in entries {
        props.set(Rc::from(*k), v.clone());
    }
    Val::new_object(props, Class::Plain)
}

pub(crate) fn install(globals: &mut HashMap<Rc<str>, Val>) {
    let mut put = |k: &str, v: Val| {
        globals.insert(Rc::from(k), v);
    };
    for t in [
        ErrorType::Error,
        ErrorType::TypeError,
        ErrorType::RangeError,
        ErrorType::SyntaxError,
        ErrorType::ReferenceError,
    ] {
        put(t.name(), native(Native::Error(t)));
    }
    put("Number", native(Native::Number));
    put("String", native(Native::String));
    put("Boolean", native(Native::Boolean));
    put("Array", native(Native::Array));
    put("Object", native(Native::Object));
    put("isNaN", native(Native::IsNaN));
    put("isFinite", native(Native::IsFinite));
    put("parseInt", native(Native::ParseInt));
    put("parseFloat", native(Native::ParseFloat));
    put("NaN", Val::Num(f64::NAN));
    put("Infinity", Val::Num(f64::INFINITY));
    use MathFn::*;
    let math: Vec<(&str, Val)> = [
        ("abs", Abs),
        ("min", Min),
        ("max", Max),
        ("floor", Floor),
        ("ceil", Ceil),
        ("round", Round),
        ("trunc", Trunc),
        ("sign", Sign),
        ("pow", Pow),
        ("sqrt", Sqrt),
        ("cbrt", Cbrt),
        ("log", Log),
        ("log2", Log2),
        ("log10", Log10),
        ("exp", Exp),
        ("hypot", Hypot),
    ]
    .into_iter()
    .map(|(k, f)| (k, native(Native::Math(f))))
    .chain([
        ("PI", Val::Num(std::f64::consts::PI)),
        ("E", Val::Num(std::f64::consts::E)),
        ("LN2", Val::Num(std::f64::consts::LN_2)),
        ("LN10", Val::Num(std::f64::consts::LN_10)),
        ("SQRT2", Val::Num(std::f64::consts::SQRT_2)),
    ])
    .collect();
    put("Math", namespace(&math));
    put(
        "JSON",
        namespace(&[
            ("stringify", native(Native::JsonStringify)),
            ("parse", native(Native::JsonParse)),
        ]),
    );
    put(
        "Promise",
        namespace(&[
            ("all", native(Native::PromiseAll)),
            ("allSettled", native(Native::PromiseAllSettled)),
            ("resolve", native(Native::PromiseResolve)),
        ]),
    );
    let log = native(Native::ConsoleLog);
    put(
        "console",
        namespace(&[
            ("log", log.clone()),
            ("info", log.clone()),
            ("warn", log.clone()),
            ("error", log.clone()),
            ("debug", log),
        ]),
    );
}

pub(crate) fn static_member(n: Native, key: &str) -> Option<Val> {
    let f = |n| Some(native(n));
    match (n, key) {
        (Native::Number, "isInteger") => f(Native::NumberIsInteger),
        (Native::Number, "isFinite") => f(Native::NumberIsFinite),
        (Native::Number, "isNaN") => f(Native::NumberIsNaN),
        (Native::Number, "isSafeInteger") => f(Native::NumberIsSafeInteger),
        (Native::Number, "parseFloat") => f(Native::ParseFloat),
        (Native::Number, "parseInt") => f(Native::ParseInt),
        (Native::Number, "MAX_SAFE_INTEGER") => Some(Val::Num(9_007_199_254_740_991.0)),
        (Native::Number, "MIN_SAFE_INTEGER") => Some(Val::Num(-9_007_199_254_740_991.0)),
        (Native::Number, "EPSILON") => Some(Val::Num(f64::EPSILON)),
        (Native::Number, "MAX_VALUE") => Some(Val::Num(f64::MAX)),
        (Native::Number, "MIN_VALUE") => Some(Val::Num(5e-324)),
        (Native::Number, "POSITIVE_INFINITY") => Some(Val::Num(f64::INFINITY)),
        (Native::Number, "NEGATIVE_INFINITY") => Some(Val::Num(f64::NEG_INFINITY)),
        (Native::Number, "NaN") => Some(Val::Num(f64::NAN)),
        (Native::Array, "isArray") => f(Native::ArrayIsArray),
        (Native::Array, "from") => f(Native::ArrayFrom),
        (Native::Array, "of") => f(Native::ArrayOf),
        (Native::Object, "keys") => f(Native::ObjectKeys),
        (Native::Object, "values") => f(Native::ObjectValues),
        (Native::Object, "entries") => f(Native::ObjectEntries),
        (Native::Object, "assign") => f(Native::ObjectAssign),
        (Native::Object, "fromEntries") => f(Native::ObjectFromEntries),
        (Native::Object, "freeze") => f(Native::ObjectFreeze),
        (Native::Error(t), "name") => Some(Val::string(t.name())),
        _ => None,
    }
}

pub(crate) fn is_constructor(n: Native) -> bool {
    matches!(n, Native::Error(_))
}

pub(crate) fn is_instance(n: Native, v: &Val) -> bool {
    match (n, v) {
        (Native::Error(ErrorType::Error), Val::Obj(o)) => matches!(o.class, Class::Error),
        (Native::Error(t), Val::Obj(o)) => {
            matches!(o.class, Class::Error)
                && o.props
                    .borrow()
                    .get("name")
                    .is_some_and(|name| to_string(name).as_ref() == t.name())
        }
        (Native::Array, Val::Arr(_)) => true,
        (Native::Object, Val::Arr(_) | Val::Obj(_) | Val::Func(_)) => true,
        _ => false,
    }
}

pub(crate) fn arg(args: &[Val], i: usize) -> Val {
    args.get(i).cloned().unwrap_or(Val::Undefined)
}

/// `ToIntegerOrInfinity`.
pub(crate) fn to_integer(v: &Val) -> f64 {
    let n = to_number(v);
    if n.is_nan() { 0.0 } else { n.trunc() }
}

/// Resolves a possibly negative relative index against `len`, clamped to `0..=len`.
pub(crate) fn relative_index(v: &Val, len: usize, default: usize) -> usize {
    if matches!(v, Val::Undefined) {
        return default;
    }
    let n = to_integer(v);
    if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        n.min(len as f64) as usize
    }
}

pub(crate) fn has_method(recv: &Val, name: &str) -> bool {
    match recv {
        Val::Arr(_) => array::is_method(name),
        Val::Str(_) => string::is_method(name),
        Val::Num(_) => matches!(name, "toFixed" | "toString" | "valueOf"),
        Val::Bool(_) => matches!(name, "toString" | "valueOf"),
        Val::Obj(o) => {
            matches!(name, "hasOwnProperty" | "toString")
                || (matches!(o.class, Class::Regex(_)) && matches!(name, "test" | "exec"))
        }
        _ => false,
    }
}

pub(crate) fn method_value(recv: &Val, name: &Rc<str>) -> Val {
    Val::new_function(FuncKind::Method {
        this: RefCell::new(recv.clone()),
        name: name.clone(),
    })
}

#[inline(never)]
pub(crate) fn call_method(
    m: &mut Machine,
    h: &mut dyn Host,
    recv: &Val,
    name: &str,
    args: Vec<Val>,
    pos: Pos,
) -> R<Val> {
    match recv {
        Val::Arr(a) => array::call(m, h, a, recv, name, args, pos),
        Val::Str(s) => string::call(m, h, s, name, args, pos),
        Val::Num(n) => match name {
            "toFixed" => {
                let digits = to_integer(&arg(&args, 0));
                if !(0.0..=100.0).contains(&digits) {
                    return Err(m.throw(
                        "RangeError",
                        "toFixed() digits must be between 0 and 100",
                        pos,
                    ));
                }
                Ok(Val::string(&numfmt::to_fixed(*n, digits as usize)))
            }
            "toString" => {
                let radix = match arg(&args, 0) {
                    Val::Undefined => 10.0,
                    r => to_integer(&r),
                };
                if !(2.0..=36.0).contains(&radix) {
                    return Err(m.throw(
                        "RangeError",
                        "toString() radix must be between 2 and 36",
                        pos,
                    ));
                }
                Ok(Val::string(&numfmt::number_to_radix(*n, radix as u32)))
            }
            _ => Ok(recv.clone()),
        },
        Val::Bool(_) if name == "toString" => Ok(Val::Str(to_string(recv))),
        Val::Obj(o) => match (name, &o.class) {
            ("hasOwnProperty", _) => {
                let key = crate::interp::ops::property_key(&arg(&args, 0));
                Ok(Val::Bool(o.props.borrow().contains(&key)))
            }
            ("test" | "exec", Class::Regex(re)) => {
                regexp::regex_method(m, re, name, &arg(&args, 0), pos)
            }
            _ => Ok(Val::Str(to_string(recv))),
        },
        _ => Ok(recv.clone()),
    }
}

#[inline(never)]
pub(crate) fn call_native(
    m: &mut Machine,
    h: &mut dyn Host,
    n: Native,
    args: Vec<Val>,
    pos: Pos,
) -> R<Val> {
    global::call(m, h, n, args, pos)
}
