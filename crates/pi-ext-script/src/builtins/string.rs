//! String methods and regex-backed operations. Indices count Unicode scalar values.

use super::regexp::{all_matches, captures, match_array, regex_of, replace, split};
use super::{arg, relative_index, to_integer};
use crate::Host;
use crate::error::Pos;
use crate::interp::ops::to_number;
use crate::interp::props::char_count;
use crate::interp::{Machine, R};
use crate::regex::Regex;
use crate::value::Val;
use std::rc::Rc;

pub(super) fn is_method(name: &str) -> bool {
    matches!(
        name,
        "slice"
            | "substring"
            | "substr"
            | "split"
            | "trim"
            | "trimStart"
            | "trimEnd"
            | "toUpperCase"
            | "toLowerCase"
            | "includes"
            | "startsWith"
            | "endsWith"
            | "indexOf"
            | "lastIndexOf"
            | "replace"
            | "replaceAll"
            | "repeat"
            | "padStart"
            | "padEnd"
            | "charAt"
            | "charCodeAt"
            | "codePointAt"
            | "at"
            | "match"
            | "matchAll"
            | "search"
            | "concat"
            | "toString"
            | "valueOf"
            | "localeCompare"
    )
}

/// Byte offset of character index `i` (clamped to the end).
fn byte_at(s: &str, i: usize) -> usize {
    if s.is_ascii() {
        i.min(s.len())
    } else {
        s.char_indices().nth(i).map_or(s.len(), |(b, _)| b)
    }
}

pub(super) fn char_index(s: &str, byte: usize) -> usize {
    if s.is_ascii() {
        byte
    } else {
        s[..byte].chars().count()
    }
}

fn chars_range(s: &str, start: usize, end: usize) -> &str {
    if start >= end {
        return "";
    }
    &s[byte_at(s, start)..byte_at(s, end)]
}

fn pad(m: &mut Machine, s: &str, args: &[Val], at_start: bool, pos: Pos) -> R<Val> {
    let target = to_integer(&arg(args, 0)).max(0.0) as usize;
    let filler = match arg(args, 1) {
        Val::Undefined => Rc::from(" "),
        f => m.text(&f, pos)?,
    };
    let len = char_count(s);
    if target <= len || filler.is_empty() {
        return Ok(Val::string(s));
    }
    if target > m.limits.max_string_bytes {
        return Err(m.limit("string too long", pos));
    }
    let padding: String = filler.chars().cycle().take(target - len).collect();
    m.make_str(
        if at_start {
            padding + s
        } else {
            s.to_string() + &padding
        },
        pos,
    )
}

pub(super) fn call(
    m: &mut Machine,
    h: &mut dyn Host,
    s: &Rc<str>,
    name: &str,
    args: Vec<Val>,
    pos: Pos,
) -> R<Val> {
    let a0 = arg(&args, 0);
    let a1 = arg(&args, 1);
    let len = || char_count(s);
    Ok(match name {
        "slice" => {
            let n = len();
            Val::string(chars_range(
                s,
                relative_index(&a0, n, 0),
                relative_index(&a1, n, n),
            ))
        }
        "substring" => {
            let n = len();
            let clamp = |v: &Val, d: usize| {
                if matches!(v, Val::Undefined) {
                    d
                } else {
                    to_integer(v).clamp(0.0, n as f64) as usize
                }
            };
            let (a, b) = (clamp(&a0, 0), clamp(&a1, n));
            Val::string(chars_range(s, a.min(b), a.max(b)))
        }
        "substr" => {
            let n = len();
            let start = relative_index(&a0, n, 0);
            let count = if matches!(a1, Val::Undefined) {
                n
            } else {
                to_integer(&a1).max(0.0) as usize
            };
            Val::string(chars_range(s, start, start.saturating_add(count).min(n)))
        }
        "split" => return split(m, s, &a0, &a1, pos),
        "trim" => Val::string(s.trim_matches(crate::numfmt::is_js_space)),
        "trimStart" => Val::string(s.trim_start_matches(crate::numfmt::is_js_space)),
        "trimEnd" => Val::string(s.trim_end_matches(crate::numfmt::is_js_space)),
        "toUpperCase" => return m.make_str(s.to_uppercase(), pos),
        "toLowerCase" => return m.make_str(s.to_lowercase(), pos),
        "includes" => Val::Bool(
            s[byte_at(s, relative_index(&a1, len(), 0))..].contains(m.text(&a0, pos)?.as_ref()),
        ),
        "startsWith" => Val::Bool(
            s[byte_at(s, relative_index(&a1, len(), 0))..].starts_with(m.text(&a0, pos)?.as_ref()),
        ),
        "endsWith" => {
            let end = relative_index(&a1, len(), len());
            Val::Bool(s[..byte_at(s, end)].ends_with(m.text(&a0, pos)?.as_ref()))
        }
        "indexOf" => {
            let from = byte_at(s, relative_index(&a1, len(), 0));
            Val::Num(
                s[from..]
                    .find(m.text(&a0, pos)?.as_ref())
                    .map_or(-1.0, |i| char_index(s, from + i) as f64),
            )
        }
        "lastIndexOf" => Val::Num(
            s.rfind(m.text(&a0, pos)?.as_ref())
                .map_or(-1.0, |i| char_index(s, i) as f64),
        ),
        "replace" => return replace(m, h, s, &a0, &a1, false, pos),
        "replaceAll" => return replace(m, h, s, &a0, &a1, true, pos),
        "repeat" => {
            let count = to_number(&a0);
            if count < 0.0 || count.is_infinite() {
                return Err(m.throw("RangeError", "invalid repeat count", pos));
            }
            let count = count as usize;
            if s.len().saturating_mul(count) > m.limits.max_string_bytes {
                return Err(m.limit("string too long", pos));
            }
            return m.make_str(s.repeat(count), pos);
        }
        "padStart" => return pad(m, s, &args, true, pos),
        "padEnd" => return pad(m, s, &args, false, pos),
        "charAt" => Val::string(chars_range(
            s,
            to_integer(&a0).max(0.0) as usize,
            to_integer(&a0).max(0.0) as usize + 1,
        )),
        "charCodeAt" | "codePointAt" => {
            let i = to_integer(&a0);
            let c = if i < 0.0 {
                None
            } else {
                crate::interp::props::char_at(s, i as usize)
            };
            c.map_or(
                if name == "charCodeAt" {
                    Val::Num(f64::NAN)
                } else {
                    Val::Undefined
                },
                |c| Val::Num(f64::from(u32::from(c))),
            )
        }
        "at" => {
            let n = len() as f64;
            let i = to_integer(&a0);
            let i = if i < 0.0 { n + i } else { i };
            if i < 0.0 || i >= n {
                Val::Undefined
            } else {
                Val::string(chars_range(s, i as usize, i as usize + 1))
            }
        }
        "match" | "matchAll" | "search" => {
            let re = match regex_of(&a0) {
                Some(re) => re,
                None => {
                    let source = if matches!(a0, Val::Undefined) {
                        Rc::from("(?:)")
                    } else {
                        m.text(&a0, pos)?
                    };
                    let flags = if name == "matchAll" { "g" } else { "" };
                    Rc::new(
                        Regex::with_flags(&source, flags)
                            .map_err(|e| m.throw("SyntaxError", e, pos))?,
                    )
                }
            };
            match name {
                "search" => {
                    let found = captures(m, &re, s, 0, pos)?.and_then(|c| c[0]);
                    Val::Num(found.map_or(-1.0, |(a, _)| char_index(s, a) as f64))
                }
                "matchAll" => {
                    if !re.is_global() {
                        return Err(m.type_error("matchAll requires a global regex", pos));
                    }
                    let all = all_matches(m, &re, s, pos)?;
                    Val::new_array(all.iter().map(|c| match_array(s, c)).collect())
                }
                _ if re.is_global() => {
                    let all = all_matches(m, &re, s, pos)?;
                    if all.is_empty() {
                        Val::Null
                    } else {
                        Val::new_array(
                            all.iter()
                                .filter_map(|c| c[0].map(|(a, b)| Val::string(&s[a..b])))
                                .collect(),
                        )
                    }
                }
                _ => captures(m, &re, s, 0, pos)?.map_or(Val::Null, |c| match_array(s, &c)),
            }
        }
        "concat" => {
            let mut out = s.to_string();
            for a in &args {
                out.push_str(&m.text(a, pos)?);
                if out.len() > m.limits.max_string_bytes {
                    return Err(m.limit("string too long", pos));
                }
            }
            return m.make_str(out, pos);
        }
        "localeCompare" => Val::Num(match s.as_ref().cmp(m.text(&a0, pos)?.as_ref()) {
            std::cmp::Ordering::Less => -1.0,
            std::cmp::Ordering::Equal => 0.0,
            std::cmp::Ordering::Greater => 1.0,
        }),
        _ => Val::Str(s.clone()),
    })
}
