//! Property reads, writes, `in`, `delete`, and key enumeration.

use super::ops::{describe, key_index, num_index, property_key, to_number};
use super::{Machine, R};
use crate::builtins;
use crate::error::Pos;
use crate::value::{Array, Class, FuncKind, Val};
use std::rc::Rc;

/// Length in characters (strings index by Unicode scalar values).
pub(crate) fn char_count(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().count()
    }
}

pub(crate) fn char_at(s: &str, i: usize) -> Option<char> {
    if s.is_ascii() {
        s.as_bytes().get(i).map(|b| *b as char)
    } else {
        s.chars().nth(i)
    }
}

fn char_val(c: char) -> Val {
    let mut buf = [0u8; 4];
    Val::string(c.encode_utf8(&mut buf))
}

pub(crate) fn own_keys(v: &Val) -> Vec<Rc<str>> {
    match v {
        Val::Obj(o) => o.props.borrow().keys(),
        Val::Arr(a) => (0..a.items.borrow().len())
            .map(|i| Rc::from(i.to_string()))
            .collect(),
        Val::Str(s) => (0..char_count(s))
            .map(|i| Rc::from(i.to_string()))
            .collect(),
        _ => Vec::new(),
    }
}

impl Machine {
    pub(crate) fn get_prop(&mut self, obj: &Val, key: &Val, pos: Pos) -> R<Val> {
        if let Val::Num(n) = key
            && let Some(i) = num_index(*n)
        {
            match obj {
                Val::Arr(a) => {
                    return Ok(a.items.borrow().get(i).cloned().unwrap_or(Val::Undefined));
                }
                Val::Str(s) => return Ok(char_at(s, i).map_or(Val::Undefined, char_val)),
                _ => {}
            }
        }
        let key = property_key(key);
        self.get_named(obj, &key, pos)
    }

    pub(crate) fn get_named(&mut self, obj: &Val, key: &Rc<str>, pos: Pos) -> R<Val> {
        let k = key.as_ref();
        let method = || {
            if builtins::has_method(obj, k) {
                builtins::method_value(obj, key)
            } else {
                Val::Undefined
            }
        };
        Ok(match obj {
            Val::Undefined | Val::Null => {
                return Err(self.type_error(
                    format!(
                        "cannot read properties of {} (reading '{k}')",
                        describe(obj)
                    ),
                    pos,
                ));
            }
            Val::Arr(a) => {
                if k == "length" {
                    Val::Num(a.items.borrow().len() as f64)
                } else if let Some(i) = key_index(k) {
                    a.items.borrow().get(i).cloned().unwrap_or(Val::Undefined)
                } else {
                    method()
                }
            }
            Val::Str(s) => {
                if k == "length" {
                    Val::Num(char_count(s) as f64)
                } else if let Some(i) = key_index(k) {
                    char_at(s, i).map_or(Val::Undefined, char_val)
                } else {
                    method()
                }
            }
            Val::Obj(o) => {
                if let Some(v) = o.props.borrow().get(k) {
                    return Ok(v.clone());
                }
                match (&o.class, k) {
                    (Class::Error, "name") => Val::string("Error"),
                    (Class::Error, "stack") => Val::string(""),
                    (Class::Regex(re), "source") => Val::string(re.source()),
                    (Class::Regex(re), "flags") => Val::string(re.flags()),
                    (Class::Regex(re), "global") => Val::Bool(re.is_global()),
                    (Class::Regex(re), "ignoreCase") => Val::Bool(re.flags().contains('i')),
                    (Class::Regex(re), "multiline") => Val::Bool(re.flags().contains('m')),
                    (Class::Regex(_), "lastIndex") => Val::Num(0.0),
                    _ => method(),
                }
            }
            Val::Func(f) => match &f.kind {
                FuncKind::Native(n) => builtins::static_member(*n, k).unwrap_or(Val::Undefined),
                FuncKind::Closure { def, .. } if k == "name" => {
                    Val::string(def.name.as_deref().unwrap_or(""))
                }
                FuncKind::Host(name) if k == "name" => Val::Str(name.clone()),
                _ => Val::Undefined,
            },
            Val::Num(_) | Val::Bool(_) => method(),
        })
    }

    pub(crate) fn set_prop(&mut self, obj: &Val, key: &Val, value: Val, pos: Pos) -> R<()> {
        if let (Val::Arr(a), Val::Num(n)) = (obj, key)
            && let Some(i) = num_index(*n)
        {
            return self.set_index(a, i, value, pos);
        }
        let key = property_key(key);
        match obj {
            Val::Arr(a) => {
                if key.as_ref() == "length" {
                    let n = to_number(&value);
                    let Some(len) = num_index(n) else {
                        return Err(self.throw("RangeError", "invalid array length", pos));
                    };
                    self.check_items(len, pos)?;
                    let old = a.items.borrow().len();
                    self.charge(len.saturating_sub(old) as u64, pos)?;
                    let removed: Vec<Val> = {
                        let mut items = a.items.borrow_mut();
                        if len < items.len() {
                            items.split_off(len)
                        } else {
                            items.resize(len, Val::Undefined);
                            Vec::new()
                        }
                    };
                    drop(removed);
                    Ok(())
                } else if let Some(i) = key_index(&key) {
                    self.set_index(a, i, value, pos)
                } else {
                    Err(self.type_error(format!("cannot set property '{key}' on an array"), pos))
                }
            }
            Val::Obj(o) => {
                let len = o.props.borrow().len();
                if len >= self.limits.max_items && !o.props.borrow().contains(&key) {
                    return Err(self.limit("too many items in array or object", pos));
                }
                let old = {
                    let mut props = o.props.borrow_mut();
                    let old = props.get(&key).cloned();
                    props.set(key, value);
                    old
                };
                drop(old);
                Ok(())
            }
            Val::Undefined | Val::Null => Err(self.type_error(
                format!(
                    "cannot set properties of {} (setting '{key}')",
                    describe(obj)
                ),
                pos,
            )),
            other => Err(self.type_error(
                format!("cannot set property '{key}' on a {}", other.type_of()),
                pos,
            )),
        }
    }

    fn set_index(&mut self, a: &Rc<Array>, i: usize, value: Val, pos: Pos) -> R<()> {
        let len = a.items.borrow().len();
        if i >= len {
            self.check_items(i + 1, pos)?;
            self.charge((i - len) as u64, pos)?;
        }
        let old = {
            let mut items = a.items.borrow_mut();
            if i < items.len() {
                Some(std::mem::replace(&mut items[i], value))
            } else {
                items.resize(i, Val::Undefined);
                items.push(value);
                None
            }
        };
        drop(old);
        Ok(())
    }

    pub(crate) fn has_property(&mut self, obj: &Val, key: &Val, pos: Pos) -> R<bool> {
        let k = property_key(key);
        Ok(match obj {
            Val::Obj(o) => {
                o.props.borrow().contains(&k)
                    || matches!(
                        (&o.class, k.as_ref()),
                        (Class::Error, "name" | "message" | "stack")
                    )
                    || builtins::has_method(obj, &k)
            }
            Val::Arr(a) => {
                k.as_ref() == "length"
                    || key_index(&k).is_some_and(|i| i < a.items.borrow().len())
                    || builtins::has_method(obj, &k)
            }
            Val::Func(f) => match &f.kind {
                FuncKind::Native(n) => builtins::static_member(*n, &k).is_some(),
                _ => false,
            },
            other => {
                return Err(self.type_error(
                    format!("cannot use 'in' to search for '{k}' in {}", describe(other)),
                    pos,
                ));
            }
        })
    }

    pub(crate) fn delete_prop(&mut self, obj: &Val, key: &Val, pos: Pos) -> R<bool> {
        let k = property_key(key);
        match obj {
            Val::Obj(o) => {
                let removed = o.props.borrow_mut().remove(&k);
                drop(removed);
            }
            Val::Arr(a) => {
                if let Some(i) = key_index(&k) {
                    let old = a
                        .items
                        .borrow_mut()
                        .get_mut(i)
                        .map(|slot| std::mem::replace(slot, Val::Undefined));
                    drop(old);
                }
            }
            Val::Undefined | Val::Null => {
                return Err(self.type_error(
                    format!("cannot delete property '{k}' of {}", describe(obj)),
                    pos,
                ));
            }
            _ => {}
        }
        Ok(true)
    }
}
