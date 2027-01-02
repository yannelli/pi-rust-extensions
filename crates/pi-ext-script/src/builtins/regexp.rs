//! Regex-backed string operations: match, replace, split, test, exec.

use super::string::char_index;
use crate::Host;
use crate::error::Pos;
use crate::interp::ops::to_number;
use crate::interp::props::char_count;
use crate::interp::{Machine, R};
use crate::regex::{Captures, Regex};
use crate::value::{Class, Val};
use std::rc::Rc;

pub(super) fn regex_of(v: &Val) -> Option<Rc<Regex>> {
    match v {
        Val::Obj(o) => match &o.class {
            Class::Regex(re) => Some(re.clone()),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn captures(
    m: &mut Machine,
    re: &Regex,
    s: &str,
    from: usize,
    pos: Pos,
) -> R<Option<Captures>> {
    m.charge(1 + (s.len() - from.min(s.len())) as u64 / 64, pos)?;
    re.captures_at(s, from)
        .map_err(|e| m.throw("Error", e, pos))
}

pub(super) fn match_array(s: &str, caps: &Captures) -> Val {
    Val::new_array(
        caps.iter()
            .map(|c| c.map_or(Val::Undefined, |(a, b)| Val::string(&s[a..b])))
            .collect(),
    )
}

/// All non-overlapping matches (empty matches advance by one character).
pub(super) fn all_matches(m: &mut Machine, re: &Regex, s: &str, pos: Pos) -> R<Vec<Captures>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at <= s.len() {
        let Some(caps) = captures(m, re, s, at, pos)? else {
            break;
        };
        let Some((start, end)) = caps[0] else { break };
        at = if end == start {
            end + s[end..].chars().next().map_or(1, char::len_utf8)
        } else {
            end
        };
        out.push(caps);
        m.check_items(out.len(), pos)?;
    }
    Ok(out)
}

pub(super) fn regex_method(
    m: &mut Machine,
    re: &Regex,
    name: &str,
    input: &Val,
    pos: Pos,
) -> R<Val> {
    let s = m.text(input, pos)?;
    let caps = captures(m, re, &s, 0, pos)?;
    Ok(match (name, caps) {
        ("test", c) => Val::Bool(c.is_some()),
        (_, Some(c)) => match_array(&s, &c),
        (_, None) => Val::Null,
    })
}

fn expand(template: &str, s: &str, caps: &Captures) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some('&') => {
                chars.next();
                if let Some((a, b)) = caps[0] {
                    out.push_str(&s[a..b]);
                }
            }
            Some(d)
                if d.is_ascii_digit() && d != '0' && (d as usize - '0' as usize) < caps.len() =>
            {
                chars.next();
                if let Some((a, b)) = caps[d as usize - '0' as usize] {
                    out.push_str(&s[a..b]);
                }
            }
            _ => out.push('$'),
        }
    }
    out
}

pub(super) fn replace(
    m: &mut Machine,
    h: &mut dyn Host,
    s: &Rc<str>,
    pattern: &Val,
    replacement: &Val,
    all: bool,
    pos: Pos,
) -> R<Val> {
    let found: Vec<Captures> = match regex_of(pattern) {
        Some(re) => {
            if all && !re.is_global() {
                return Err(m.type_error("replaceAll requires a global regex", pos));
            }
            if all || re.is_global() {
                all_matches(m, &re, s, pos)?
            } else {
                captures(m, &re, s, 0, pos)?.into_iter().collect()
            }
        }
        None => {
            let needle = m.text(pattern, pos)?;
            m.charge(s.len() as u64 / 64, pos)?;
            let mut hits = Vec::new();
            let mut at = 0;
            while let Some(i) = s.get(at..).and_then(|rest| rest.find(needle.as_ref())) {
                let start = at + i;
                hits.push(vec![Some((start, start + needle.len()))]);
                if !all {
                    break;
                }
                at = start + needle.len().max(1);
                if needle.is_empty() {
                    at = start + s[start..].chars().next().map_or(1, char::len_utf8);
                }
                if at > s.len() {
                    break;
                }
            }
            hits
        }
    };
    let template = if replacement.is_callable() {
        None
    } else {
        Some(m.text(replacement, pos)?)
    };
    let mut out = String::new();
    let mut last = 0;
    for caps in &found {
        let Some((start, end)) = caps[0] else {
            continue;
        };
        out.push_str(&s[last..start]);
        let piece = if let Some(template) = &template {
            expand(template, s, caps)
        } else {
            let mut call_args: Vec<Val> = caps
                .iter()
                .map(|c| c.map_or(Val::Undefined, |(a, b)| Val::string(&s[a..b])))
                .collect();
            call_args.push(Val::Num(char_index(s, start) as f64));
            call_args.push(Val::Str(s.clone()));
            let piece = m.call_function(h, replacement, call_args, pos)?;
            m.text(&piece, pos)?.to_string()
        };
        out.push_str(&piece);
        if out.len() > m.limits.max_string_bytes {
            return Err(m.limit("string too long", pos));
        }
        last = end;
    }
    out.push_str(&s[last..]);
    m.make_str(out, pos)
}

pub(super) fn split(m: &mut Machine, s: &str, sep: &Val, limit: &Val, pos: Pos) -> R<Val> {
    let limit = if matches!(limit, Val::Undefined) {
        usize::MAX
    } else {
        to_number(limit).max(0.0) as usize
    };
    let mut out: Vec<Val> = Vec::new();
    m.charge(s.len() as u64 / 64, pos)?;
    if let Some(re) = regex_of(sep) {
        if s.is_empty() {
            let hit = captures(m, &re, s, 0, pos)?.is_some();
            return Ok(Val::new_array(if hit {
                Vec::new()
            } else {
                vec![Val::string("")]
            }));
        }
        let (mut p, mut q) = (0, 0);
        while q < s.len() && out.len() < limit {
            let Some(caps) = captures(m, &re, s, q, pos)? else {
                break;
            };
            let Some((start, end)) = caps[0] else { break };
            if start >= s.len() {
                break;
            }
            if end == p {
                q = start + s[start..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            out.push(Val::string(&s[p..start]));
            out.extend(
                caps[1..]
                    .iter()
                    .map(|c| c.map_or(Val::Undefined, |(a, b)| Val::string(&s[a..b]))),
            );
            m.check_items(out.len(), pos)?;
            p = end;
            q = p;
        }
        if out.len() < limit {
            out.push(Val::string(&s[p..]));
        }
    } else if matches!(sep, Val::Undefined) {
        out.push(Val::string(s));
    } else {
        let sep = m.text(sep, pos)?;
        if sep.is_empty() {
            m.check_items(char_count(s), pos)?;
            out.extend(s.chars().map(|c| Val::string(c.encode_utf8(&mut [0u8; 4]))));
        } else {
            for part in s.split(sep.as_ref()) {
                out.push(Val::string(part));
                m.check_items(out.len(), pos)?;
            }
        }
    }
    out.truncate(limit);
    Ok(Val::new_array(out))
}
