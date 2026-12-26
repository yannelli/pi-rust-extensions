//! Binding of values to identifiers and destructuring patterns.

use super::ops::{describe, property_key};
use super::props::own_keys;
use super::{Machine, R, Scope};
use crate::Host;
use crate::ast::{E, Pattern, PropKey};
use crate::error::Pos;
use crate::value::{Class, Props, Val};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bind {
    Let,
    Const,
    /// Plain assignment to existing bindings (also used for hoisted `var`).
    Assign,
}

impl Machine {
    pub(crate) fn prop_key(&mut self, h: &mut dyn Host, env: &Rc<Scope>, key: &PropKey) -> R<Val> {
        match key {
            PropKey::Static(n) => Ok(Val::Str(n.clone())),
            PropKey::Computed(e) => self.eval(h, env, e),
        }
    }

    /// Elements of an iterable (arrays and strings).
    pub(crate) fn iterate(&mut self, v: &Val, pos: Pos) -> R<Vec<Val>> {
        match v {
            Val::Arr(a) => {
                let items = a.items.borrow().clone();
                self.charge(items.len() as u64 / 8, pos)?;
                Ok(items)
            }
            Val::Str(s) => {
                self.charge(s.len() as u64 / 8, pos)?;
                Ok(s.chars()
                    .map(|c| Val::string(c.encode_utf8(&mut [0u8; 4])))
                    .collect())
            }
            other => Err(self.type_error(format!("{} is not iterable", describe(other)), pos)),
        }
    }

    pub(crate) fn bind(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        pat: &Pattern,
        value: Val,
        mode: Bind,
    ) -> R<()> {
        match pat {
            Pattern::Ident(name, pos) => match mode {
                Bind::Let => {
                    env.declare(name.clone(), value, false);
                    Ok(())
                }
                Bind::Const => {
                    env.declare(name.clone(), value, true);
                    Ok(())
                }
                Bind::Assign => self.assign(env, name, value, *pos),
            },
            Pattern::Member(e) => {
                let E::Member { obj, prop, .. } = &e.kind else {
                    return Err(self.throw("SyntaxError", "invalid assignment target", e.pos));
                };
                let target = self.eval(h, env, obj)?;
                let key = self.prop_key(h, env, prop)?;
                self.set_prop(&target, &key, value, e.pos)
            }
            Pattern::Object { props, rest } => {
                let pos = pattern_pos(pat);
                if value.is_nullish() {
                    return Err(
                        self.type_error(format!("cannot destructure {}", describe(&value)), pos)
                    );
                }
                let mut used: Vec<Rc<str>> = Vec::new();
                for (key, target, default) in props {
                    let k = self.prop_key(h, env, key)?;
                    let name = property_key(&k);
                    let mut v = self.get_named(&value, &name, pos)?;
                    used.push(name);
                    if let (Val::Undefined, Some(d)) = (&v, default) {
                        v = self.eval(h, env, d)?;
                    }
                    self.bind(h, env, target, v, mode)?;
                }
                if let Some(rest) = rest {
                    let mut out = Props::default();
                    for k in own_keys(&value) {
                        if !used.contains(&k) {
                            let v = self.get_named(&value, &k, pos)?;
                            out.set(k, v);
                        }
                    }
                    self.bind(h, env, rest, Val::new_object(out, Class::Plain), mode)?;
                }
                Ok(())
            }
            Pattern::Array { items, rest } => {
                let pos = pattern_pos(pat);
                let list = self.iterate(&value, pos)?;
                for (i, item) in items.iter().enumerate() {
                    if let Some((target, default)) = item {
                        let mut v = list.get(i).cloned().unwrap_or(Val::Undefined);
                        if let (Val::Undefined, Some(d)) = (&v, default) {
                            v = self.eval(h, env, d)?;
                        }
                        self.bind(h, env, target, v, mode)?;
                    }
                }
                if let Some(rest) = rest {
                    let tail = list
                        .get(items.len()..)
                        .map(<[Val]>::to_vec)
                        .unwrap_or_default();
                    self.bind(h, env, rest, Val::new_array(tail), mode)?;
                }
                Ok(())
            }
        }
    }
}

fn pattern_pos(p: &Pattern) -> Pos {
    match p {
        Pattern::Ident(_, pos) => *pos,
        Pattern::Member(e) => e.pos,
        Pattern::Object { props, rest } => props
            .first()
            .map(|(_, t, _)| pattern_pos(t))
            .or_else(|| rest.as_deref().map(pattern_pos))
            .unwrap_or_default(),
        Pattern::Array { items, rest } => items
            .iter()
            .flatten()
            .next()
            .map(|(t, _)| pattern_pos(t))
            .or_else(|| rest.as_deref().map(pattern_pos))
            .unwrap_or_default(),
    }
}
