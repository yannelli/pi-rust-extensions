//! Expression evaluation.

use super::ops::to_number;
use super::props::own_keys;
use super::{Exc, Machine, R, Scope};
use crate::Host;
use crate::ast::{Arg, BinOp, E, Expr, LogicOp, Name, Prop, PropKey, UnOp};
use crate::builtins;
use crate::error::Pos;
use crate::value::{Class, FuncKind, Props, Val};
use std::rc::Rc;

fn callee_name(e: &Expr) -> String {
    match &e.kind {
        E::Ident(n) => n.to_string(),
        E::Member {
            obj,
            prop: PropKey::Static(p),
            ..
        } => format!("{}.{p}", callee_name(obj)),
        E::Member { obj, .. } => format!("{}[...]", callee_name(obj)),
        _ => "expression".into(),
    }
}

impl Machine {
    pub(crate) fn eval(&mut self, h: &mut dyn Host, env: &Rc<Scope>, e: &Expr) -> R<Val> {
        self.check_stack(e.pos)?;
        match &e.kind {
            E::Num(n) => Ok(Val::Num(*n)),
            E::Str(s) => Ok(Val::Str(s.clone())),
            E::Bool(b) => Ok(Val::Bool(*b)),
            E::Null => Ok(Val::Null),
            E::Undefined => Ok(Val::Undefined),
            E::Ident(name) => self.read_ident(env, name, e.pos),
            E::Template(quasis, exprs) => self.eval_template(h, env, quasis, exprs, e.pos),
            E::Regex(re) => Ok(Val::new_object(Props::default(), Class::Regex(re.clone()))),
            E::Array(items) => self.eval_array(h, env, items, e.pos),
            E::Object(props) => self.eval_object(h, env, props, e.pos),
            E::Func(def) => Ok(self.closure(def, env)),
            E::Unary(op, arg) => self.eval_unary(h, env, *op, arg, e.pos),
            E::Update {
                inc,
                prefix,
                target,
            } => self.eval_update(h, env, *inc, *prefix, target, e.pos),
            E::Binary(op, a, b) => self.eval_binary(h, env, *op, a, b, e.pos),
            E::Logic(op, a, b) => self.eval_logic(h, env, *op, a, b),
            E::Cond(test, cons, alt) => self.eval_cond(h, env, test, cons, alt),
            E::Assign(op, target, value) => self.eval_assign(h, env, *op, target, value, e.pos),
            E::Seq(items) => self.eval_seq(h, env, items),
            E::Member {
                obj,
                prop,
                optional,
            } => self.eval_member(h, env, obj, prop, *optional, e.pos),
            E::Call {
                callee,
                args,
                optional,
            } => self.eval_call(h, env, callee, args, *optional, e.pos),
            E::New(callee, args) => self.eval_new(h, env, callee, args, e.pos),
            E::OptChain(inner) => self.eval_opt_chain(h, env, inner),
        }
    }

    #[inline(never)]
    fn eval_binary(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        op: BinOp,
        a: &Expr,
        b: &Expr,
        pos: Pos,
    ) -> R<Val> {
        let x = self.eval(h, env, a)?;
        let y = self.eval(h, env, b)?;
        self.binary(op, &x, &y, pos)
    }

    #[inline(never)]
    fn eval_logic(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        op: LogicOp,
        a: &Expr,
        b: &Expr,
    ) -> R<Val> {
        let x = self.eval(h, env, a)?;
        let take_left = match op {
            LogicOp::And => !x.truthy(),
            LogicOp::Or => x.truthy(),
            LogicOp::Nullish => !x.is_nullish(),
        };
        if take_left {
            Ok(x)
        } else {
            self.eval(h, env, b)
        }
    }

    #[inline(never)]
    fn eval_cond(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        test: &Expr,
        cons: &Expr,
        alt: &Expr,
    ) -> R<Val> {
        if self.eval(h, env, test)?.truthy() {
            self.eval(h, env, cons)
        } else {
            self.eval(h, env, alt)
        }
    }

    #[inline(never)]
    fn eval_seq(&mut self, h: &mut dyn Host, env: &Rc<Scope>, items: &[Expr]) -> R<Val> {
        let mut last = Val::Undefined;
        for item in items {
            last = self.eval(h, env, item)?;
        }
        Ok(last)
    }

    #[inline(never)]
    fn eval_member(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        obj: &Expr,
        prop: &PropKey,
        optional: bool,
        pos: Pos,
    ) -> R<Val> {
        let o = self.eval(h, env, obj)?;
        if optional && o.is_nullish() {
            return Err(Exc::Short);
        }
        let k = self.prop_key(h, env, prop)?;
        self.get_prop(&o, &k, pos)
    }

    #[inline(never)]
    fn eval_opt_chain(&mut self, h: &mut dyn Host, env: &Rc<Scope>, inner: &Expr) -> R<Val> {
        match self.eval(h, env, inner) {
            Err(Exc::Short) => Ok(Val::Undefined),
            other => other,
        }
    }

    pub(super) fn read_ident(&self, env: &Rc<Scope>, name: &Name, pos: Pos) -> R<Val> {
        match self.lookup(env, name) {
            Some(v) => Ok(v),
            None => Err(self.throw("ReferenceError", format!("{name} is not defined"), pos)),
        }
    }

    #[inline(never)]
    fn eval_template(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        quasis: &[Name],
        exprs: &[Expr],
        pos: Pos,
    ) -> R<Val> {
        let mut out = String::new();
        for (i, q) in quasis.iter().enumerate() {
            out.push_str(q);
            if let Some(e) = exprs.get(i) {
                let v = self.eval(h, env, e)?;
                out.push_str(&self.text(&v, pos)?);
                if out.len() > self.limits.max_string_bytes {
                    return Err(self.limit("string too long", pos));
                }
            }
        }
        self.make_str(out, pos)
    }

    #[inline(never)]
    pub(crate) fn eval_args(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        args: &[Arg],
        pos: Pos,
    ) -> R<Vec<Val>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let v = self.eval(h, env, &arg.expr)?;
            if arg.spread {
                out.extend(self.iterate(&v, pos)?);
                self.check_items(out.len(), pos)?;
            } else {
                out.push(v);
            }
        }
        Ok(out)
    }

    #[inline(never)]
    fn eval_array(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        items: &[Option<Arg>],
        pos: Pos,
    ) -> R<Val> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match item {
                None => out.push(Val::Undefined),
                Some(arg) => {
                    let v = self.eval(h, env, &arg.expr)?;
                    if arg.spread {
                        out.extend(self.iterate(&v, pos)?);
                        self.check_items(out.len(), pos)?;
                    } else {
                        out.push(v);
                    }
                }
            }
        }
        self.check_items(out.len(), pos)?;
        Ok(Val::new_array(out))
    }

    #[inline(never)]
    fn eval_object(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        props: &[Prop],
        pos: Pos,
    ) -> R<Val> {
        let mut out = Props::default();
        for prop in props {
            match prop {
                Prop::Init(key, value) => {
                    let k = self.prop_key(h, env, key)?;
                    let k = self.key(&k, pos)?;
                    let v = self.eval(h, env, value)?;
                    out.set(k, v);
                }
                Prop::Shorthand(name, None) => {
                    let v = self.read_ident(env, name, pos)?;
                    out.set(name.clone(), v);
                }
                Prop::Shorthand(_, Some(d)) => {
                    return Err(self.throw(
                        "SyntaxError",
                        "invalid shorthand property initializer",
                        d.pos,
                    ));
                }
                Prop::Spread(e) => {
                    let v = self.eval(h, env, e)?;
                    if matches!(v, Val::Obj(_) | Val::Arr(_) | Val::Str(_)) {
                        for k in own_keys(&v) {
                            let item = self.get_named(&v, &k, pos)?;
                            out.set(k, item);
                        }
                    }
                }
            }
            self.check_items(out.len(), pos)?;
        }
        Ok(Val::new_object(out, Class::Plain))
    }

    #[inline(never)]
    fn eval_unary(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        op: UnOp,
        arg: &Expr,
        pos: Pos,
    ) -> R<Val> {
        match op {
            UnOp::Typeof => {
                if let E::Ident(name) = &arg.kind {
                    return Ok(Val::string(
                        self.lookup(env, name).map_or("undefined", |v| v.type_of()),
                    ));
                }
                let v = self.eval(h, env, arg)?;
                Ok(Val::string(v.type_of()))
            }
            UnOp::Delete => {
                if let E::Member { obj, prop, .. } = &arg.kind {
                    let o = self.eval(h, env, obj)?;
                    let k = self.prop_key(h, env, prop)?;
                    return Ok(Val::Bool(self.delete_prop(&o, &k, pos)?));
                }
                Ok(Val::Bool(true))
            }
            _ => {
                let v = self.eval(h, env, arg)?;
                Ok(match op {
                    UnOp::Not => Val::Bool(!v.truthy()),
                    UnOp::Neg => Val::Num(-to_number(&v)),
                    UnOp::Plus => Val::Num(to_number(&v)),
                    UnOp::BitNot => Val::Num(f64::from(!super::ops::to_int32(to_number(&v)))),
                    _ => Val::Undefined,
                })
            }
        }
    }

    #[inline(never)]
    fn eval_call(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        callee: &Expr,
        args: &[Arg],
        optional: bool,
        pos: Pos,
    ) -> R<Val> {
        if let E::Member {
            obj,
            prop,
            optional: member_optional,
        } = &callee.kind
        {
            let recv = self.eval(h, env, obj)?;
            if *member_optional && recv.is_nullish() {
                return Err(Exc::Short);
            }
            let key = self.prop_key(h, env, prop)?;
            if let Val::Str(name) = &key {
                let direct = match &recv {
                    Val::Obj(o) => {
                        !o.props.borrow().contains(name) && builtins::has_method(&recv, name)
                    }
                    Val::Arr(_) | Val::Str(_) | Val::Num(_) | Val::Bool(_) => {
                        builtins::has_method(&recv, name)
                    }
                    _ => false,
                };
                if direct {
                    let argv = self.eval_args(h, env, args, pos)?;
                    self.tick(pos)?;
                    return builtins::call_method(self, h, &recv, name, argv, pos);
                }
            }
            let f = self.get_prop(&recv, &key, pos)?;
            if optional && f.is_nullish() {
                return Err(Exc::Short);
            }
            if !f.is_callable() {
                return Err(
                    self.type_error(format!("{} is not a function", callee_name(callee)), pos)
                );
            }
            let argv = self.eval_args(h, env, args, pos)?;
            return self.call_function(h, &f, argv, pos);
        }
        let f = self.eval(h, env, callee)?;
        if optional && f.is_nullish() {
            return Err(Exc::Short);
        }
        if !f.is_callable() {
            return Err(self.type_error(format!("{} is not a function", callee_name(callee)), pos));
        }
        let argv = self.eval_args(h, env, args, pos)?;
        self.call_function(h, &f, argv, pos)
    }

    #[inline(never)]
    fn eval_new(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        callee: &Expr,
        args: &[Arg],
        pos: Pos,
    ) -> R<Val> {
        let f = self.eval(h, env, callee)?;
        let constructible = matches!(&f, Val::Func(func) if matches!(func.kind, FuncKind::Native(n) if builtins::is_constructor(n)));
        if !constructible {
            return Err(self.type_error(
                format!(
                    "{} is not a supported constructor (only Error types)",
                    callee_name(callee)
                ),
                pos,
            ));
        }
        let argv = self.eval_args(h, env, args, pos)?;
        self.call_function(h, &f, argv, pos)
    }
}
