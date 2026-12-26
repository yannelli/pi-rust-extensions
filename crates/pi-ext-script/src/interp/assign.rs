//! Assignment, compound assignment and `++`/`--`.

use super::ops::to_number;
use super::{Bind, Machine, R, Scope};
use crate::Host;
use crate::ast::{AssignOp, E, Expr, LogicOp, Pattern};
use crate::error::Pos;
use crate::value::Val;
use std::rc::Rc;

impl Machine {
    #[inline(never)]
    pub(super) fn eval_update(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        inc: bool,
        prefix: bool,
        target: &Expr,
        pos: Pos,
    ) -> R<Val> {
        let delta = if inc { 1.0 } else { -1.0 };
        match &target.kind {
            E::Ident(name) => {
                let old = to_number(&self.read_ident(env, name, pos)?);
                self.assign(env, name, Val::Num(old + delta), pos)?;
                Ok(Val::Num(if prefix { old + delta } else { old }))
            }
            E::Member { obj, prop, .. } => {
                let o = self.eval(h, env, obj)?;
                let k = self.prop_key(h, env, prop)?;
                let old = to_number(&self.get_prop(&o, &k, pos)?);
                self.set_prop(&o, &k, Val::Num(old + delta), pos)?;
                Ok(Val::Num(if prefix { old + delta } else { old }))
            }
            _ => Err(self.throw("SyntaxError", "invalid update target", pos)),
        }
    }

    #[inline(never)]
    pub(super) fn eval_assign(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        op: AssignOp,
        target: &Pattern,
        value: &Expr,
        pos: Pos,
    ) -> R<Val> {
        match (op, target) {
            (AssignOp::Assign, Pattern::Ident(name, p)) => {
                let v = self.eval(h, env, value)?;
                self.assign(env, name, v.clone(), *p)?;
                Ok(v)
            }
            (_, Pattern::Member(m)) => {
                let E::Member { obj, prop, .. } = &m.kind else {
                    return Err(self.throw("SyntaxError", "invalid assignment target", pos));
                };
                let o = self.eval(h, env, obj)?;
                let k = self.prop_key(h, env, prop)?;
                let v = match op {
                    AssignOp::Assign => self.eval(h, env, value)?,
                    _ => {
                        let cur = self.get_prop(&o, &k, pos)?;
                        match self.compound(h, env, op, cur, value, pos)? {
                            Ok(v) => v,
                            Err(unchanged) => return Ok(unchanged),
                        }
                    }
                };
                self.set_prop(&o, &k, v.clone(), pos)?;
                Ok(v)
            }
            (AssignOp::Assign, pattern) => {
                let v = self.eval(h, env, value)?;
                self.bind(h, env, pattern, v.clone(), Bind::Assign)?;
                Ok(v)
            }
            (_, Pattern::Ident(name, p)) => {
                let cur = self.read_ident(env, name, *p)?;
                let v = match self.compound(h, env, op, cur, value, pos)? {
                    Ok(v) => v,
                    Err(unchanged) => return Ok(unchanged),
                };
                self.assign(env, name, v.clone(), *p)?;
                Ok(v)
            }
            _ => Err(self.throw("SyntaxError", "invalid assignment target", pos)),
        }
    }

    /// Result of a compound assignment: `Ok(new)` to store, or `Err(current)` when a logical
    /// assignment short-circuits and nothing is stored.
    fn compound(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        op: AssignOp,
        cur: Val,
        value: &Expr,
        pos: Pos,
    ) -> R<Result<Val, Val>> {
        match op {
            AssignOp::Bin(b) => {
                let rhs = self.eval(h, env, value)?;
                Ok(Ok(self.binary(b, &cur, &rhs, pos)?))
            }
            AssignOp::Logic(l) => {
                let keep = match l {
                    LogicOp::And => !cur.truthy(),
                    LogicOp::Or => cur.truthy(),
                    LogicOp::Nullish => !cur.is_nullish(),
                };
                if keep {
                    Ok(Err(cur))
                } else {
                    Ok(Ok(self.eval(h, env, value)?))
                }
            }
            AssignOp::Assign => Ok(Ok(self.eval(h, env, value)?)),
        }
    }
}
