//! Array methods.

use super::{arg, relative_index, to_integer};
use crate::Host;
use crate::error::Pos;
use crate::interp::ops::{describe, same_value_zero, strict_eq, to_number, to_string};
use crate::interp::{Machine, R};
use crate::value::{Array, Val};
use std::rc::Rc;

pub(super) fn is_method(name: &str) -> bool {
    matches!(
        name,
        "push"
            | "pop"
            | "shift"
            | "unshift"
            | "slice"
            | "splice"
            | "concat"
            | "join"
            | "toString"
            | "map"
            | "filter"
            | "reduce"
            | "reduceRight"
            | "find"
            | "findIndex"
            | "findLast"
            | "findLastIndex"
            | "some"
            | "every"
            | "includes"
            | "indexOf"
            | "lastIndexOf"
            | "flat"
            | "flatMap"
            | "forEach"
            | "sort"
            | "reverse"
            | "fill"
            | "at"
            | "keys"
            | "values"
            | "entries"
    )
}

fn item_at(a: &Array, i: usize) -> Option<Val> {
    a.items.borrow().get(i).cloned()
}

fn callback(m: &mut Machine, args: &[Val], pos: Pos) -> R<Val> {
    let f = arg(args, 0);
    if f.is_callable() {
        Ok(f)
    } else {
        Err(m.type_error(format!("{} is not a function", describe(&f)), pos))
    }
}

fn join(m: &mut Machine, a: &Array, sep: &str, pos: Pos) -> R<Val> {
    let items = a.items.borrow().clone();
    let mut out = String::new();
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        if !v.is_nullish() {
            out.push_str(&to_string(v));
        }
        if out.len() > m.limits.max_string_bytes {
            return Err(m.limit("string too long", pos));
        }
    }
    m.make_str(out, pos)
}

fn flatten(
    m: &mut Machine,
    items: &[Val],
    depth: f64,
    level: usize,
    out: &mut Vec<Val>,
    pos: Pos,
) -> R<()> {
    for item in items {
        match item {
            Val::Arr(inner) if depth >= 1.0 && level < 64 => {
                let inner = inner.items.borrow().clone();
                flatten(m, &inner, depth - 1.0, level + 1, out, pos)?;
            }
            other => out.push(other.clone()),
        }
        m.check_items(out.len(), pos)?;
    }
    Ok(())
}

fn sort_default(m: &mut Machine, items: Vec<Val>, pos: Pos) -> R<Vec<Val>> {
    m.charge(items.len() as u64, pos)?;
    let mut keyed: Vec<(Rc<str>, Val)> = items.into_iter().map(|v| (to_string(&v), v)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(keyed.into_iter().map(|(_, v)| v).collect())
}

/// Stable bottom-up merge sort; the comparator may throw, so std's sort cannot be used.
fn sort_with(
    m: &mut Machine,
    h: &mut dyn Host,
    items: Vec<Val>,
    cmp: &Val,
    pos: Pos,
) -> R<Vec<Val>> {
    let n = items.len();
    let mut src = items;
    let mut dst: Vec<Val> = Vec::with_capacity(n);
    let mut width = 1;
    while width < n {
        dst.clear();
        let mut i = 0;
        while i < n {
            let mid = (i + width).min(n);
            let end = (i + 2 * width).min(n);
            let (mut l, mut r) = (i, mid);
            while l < mid && r < end {
                let c = m.call_function(h, cmp, vec![src[l].clone(), src[r].clone()], pos)?;
                if to_number(&c) > 0.0 {
                    dst.push(src[r].clone());
                    r += 1;
                } else {
                    dst.push(src[l].clone());
                    l += 1;
                }
            }
            dst.extend_from_slice(&src[l..mid]);
            dst.extend_from_slice(&src[r..end]);
            i = end;
        }
        std::mem::swap(&mut src, &mut dst);
        width *= 2;
    }
    Ok(src)
}

pub(super) fn call(
    m: &mut Machine,
    h: &mut dyn Host,
    a: &Rc<Array>,
    recv: &Val,
    name: &str,
    args: Vec<Val>,
    pos: Pos,
) -> R<Val> {
    let len = a.items.borrow().len();
    let a0 = arg(&args, 0);
    let a1 = arg(&args, 1);
    Ok(match name {
        "push" => {
            m.check_items(len + args.len(), pos)?;
            let mut items = a.items.borrow_mut();
            items.extend(args);
            Val::Num(items.len() as f64)
        }
        "pop" => {
            let v = a.items.borrow_mut().pop();
            v.unwrap_or(Val::Undefined)
        }
        "shift" => {
            m.charge(len as u64 / 16, pos)?;
            if len == 0 {
                Val::Undefined
            } else {
                a.items.borrow_mut().remove(0)
            }
        }
        "unshift" => {
            m.check_items(len + args.len(), pos)?;
            m.charge(len as u64 / 16, pos)?;
            let mut items = a.items.borrow_mut();
            items.splice(0..0, args);
            Val::Num(items.len() as f64)
        }
        "slice" => {
            let start = relative_index(&a0, len, 0);
            let end = relative_index(&a1, len, len);
            m.charge(end.saturating_sub(start) as u64 / 8, pos)?;
            let part = a
                .items
                .borrow()
                .get(start..end.max(start))
                .map(<[Val]>::to_vec)
                .unwrap_or_default();
            Val::new_array(part)
        }
        "splice" => {
            let start = relative_index(&a0, len, 0);
            let delete = match args.len() {
                0 => 0,
                1 => len - start,
                _ => to_integer(&a1).clamp(0.0, (len - start) as f64) as usize,
            };
            let inserted: Vec<Val> = args.into_iter().skip(2).collect();
            m.check_items(len - delete + inserted.len(), pos)?;
            m.charge(len as u64 / 16, pos)?;
            let removed: Vec<Val> = a
                .items
                .borrow_mut()
                .splice(start..start + delete, inserted)
                .collect();
            Val::new_array(removed)
        }
        "concat" => {
            let mut out = a.items.borrow().clone();
            for x in args {
                match x {
                    Val::Arr(b) => out.extend(b.items.borrow().iter().cloned()),
                    other => out.push(other),
                }
                m.check_items(out.len(), pos)?;
            }
            m.charge(out.len() as u64 / 8, pos)?;
            Val::new_array(out)
        }
        "join" => {
            let sep = if matches!(a0, Val::Undefined) {
                Rc::from(",")
            } else {
                to_string(&a0)
            };
            return join(m, a, &sep, pos);
        }
        "toString" => return join(m, a, ",", pos),
        "reverse" => {
            a.items.borrow_mut().reverse();
            recv.clone()
        }
        "fill" => {
            let start = relative_index(&a1, len, 0);
            let end = relative_index(&arg(&args, 2), len, len);
            m.charge(end.saturating_sub(start) as u64 / 8, pos)?;
            let mut items = a.items.borrow_mut();
            for slot in items.iter_mut().take(end).skip(start) {
                *slot = a0.clone();
            }
            recv.clone()
        }
        "at" => {
            let i = to_integer(&a0);
            let idx = if i < 0.0 { len as f64 + i } else { i };
            if idx < 0.0 {
                Val::Undefined
            } else {
                item_at(a, idx as usize).unwrap_or(Val::Undefined)
            }
        }
        "includes" | "indexOf" => {
            let from = relative_index(&a1, len, 0);
            m.charge(len as u64 / 8, pos)?;
            let items = a.items.borrow();
            let found = items
                .iter()
                .enumerate()
                .skip(from)
                .find(|(_, v)| {
                    if name == "includes" {
                        same_value_zero(v, &a0)
                    } else {
                        strict_eq(v, &a0)
                    }
                })
                .map(|(i, _)| i);
            if name == "includes" {
                Val::Bool(found.is_some())
            } else {
                Val::Num(found.map_or(-1.0, |i| i as f64))
            }
        }
        "lastIndexOf" => {
            m.charge(len as u64 / 8, pos)?;
            let from = if args.len() > 1 {
                to_integer(&a1)
            } else {
                len as f64 - 1.0
            };
            let from = if from < 0.0 {
                len as f64 + from
            } else {
                from.min(len as f64 - 1.0)
            };
            let items = a.items.borrow();
            let found = (0..=from.max(-1.0) as isize)
                .rev()
                .filter_map(|i| usize::try_from(i).ok())
                .find(|i| items.get(*i).is_some_and(|v| strict_eq(v, &a0)));
            Val::Num(found.map_or(-1.0, |i| i as f64))
        }
        "keys" => Val::new_array((0..len).map(|i| Val::Num(i as f64)).collect()),
        "values" => Val::new_array(a.items.borrow().clone()),
        "entries" => {
            let items = a.items.borrow().clone();
            Val::new_array(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| Val::new_array(vec![Val::Num(i as f64), v]))
                    .collect(),
            )
        }
        "flat" => {
            let depth = if matches!(a0, Val::Undefined) {
                1.0
            } else {
                to_number(&a0)
            };
            let items = a.items.borrow().clone();
            let mut out = Vec::new();
            flatten(m, &items, depth, 0, &mut out, pos)?;
            Val::new_array(out)
        }
        "sort" => {
            if !matches!(a0, Val::Undefined) && !a0.is_callable() {
                return Err(m.type_error("sort comparator must be a function", pos));
            }
            let items = a.items.borrow().clone();
            let (defined, undefined): (Vec<Val>, Vec<Val>) = items
                .into_iter()
                .partition(|v| !matches!(v, Val::Undefined));
            let mut sorted = if matches!(a0, Val::Undefined) {
                sort_default(m, defined, pos)?
            } else {
                sort_with(m, h, defined, &a0, pos)?
            };
            sorted.extend(undefined);
            *a.items.borrow_mut() = sorted;
            recv.clone()
        }
        "reduce" | "reduceRight" => {
            let f = callback(m, &args, pos)?;
            let order: Vec<usize> = if name == "reduce" {
                (0..len).collect()
            } else {
                (0..len).rev().collect()
            };
            let mut iter = order.into_iter();
            let mut acc = if args.len() > 1 {
                a1
            } else {
                match iter.next().and_then(|i| item_at(a, i)) {
                    Some(v) => v,
                    None => {
                        return Err(
                            m.type_error("reduce of empty array with no initial value", pos)
                        );
                    }
                }
            };
            for i in iter {
                let Some(item) = item_at(a, i) else { continue };
                acc = m.call_function(
                    h,
                    &f,
                    vec![acc, item, Val::Num(i as f64), recv.clone()],
                    pos,
                )?;
            }
            acc
        }
        _ => return iterate_with(m, h, a, recv, name, &args, pos),
    })
}

/// Methods that call a predicate or mapper for each element.
fn iterate_with(
    m: &mut Machine,
    h: &mut dyn Host,
    a: &Rc<Array>,
    recv: &Val,
    name: &str,
    args: &[Val],
    pos: Pos,
) -> R<Val> {
    let f = callback(m, args, pos)?;
    let len = a.items.borrow().len();
    let reverse = matches!(name, "findLast" | "findLastIndex");
    let mut out = Vec::new();
    for step in 0..len {
        let i = if reverse { len - 1 - step } else { step };
        let Some(item) = item_at(a, i) else { continue };
        let r = m.call_function(
            h,
            &f,
            vec![item.clone(), Val::Num(i as f64), recv.clone()],
            pos,
        )?;
        match name {
            "map" => out.push(r),
            "filter" if r.truthy() => out.push(item),
            "flatMap" => {
                match r {
                    Val::Arr(inner) => out.extend(inner.items.borrow().iter().cloned()),
                    other => out.push(other),
                }
                m.check_items(out.len(), pos)?;
            }
            "find" | "findLast" if r.truthy() => return Ok(item),
            "findIndex" | "findLastIndex" if r.truthy() => return Ok(Val::Num(i as f64)),
            "some" if r.truthy() => return Ok(Val::Bool(true)),
            "every" if !r.truthy() => return Ok(Val::Bool(false)),
            _ => {}
        }
    }
    Ok(match name {
        "map" | "filter" | "flatMap" => Val::new_array(out),
        "findIndex" | "findLastIndex" => Val::Num(-1.0),
        "some" => Val::Bool(false),
        "every" => Val::Bool(true),
        _ => Val::Undefined,
    })
}
