//! Binding patterns (declarations, parameters) and assignment-target conversion.

use super::Parser;
use crate::ast::{AssignOp, E, Expr, Pattern, Prop, PropKey};
use crate::error::ScriptError;
use crate::lexer::Tok;
use std::rc::Rc;

type Params = (Vec<(Pattern, Option<Expr>)>, Option<Pattern>);

impl Parser {
    pub(crate) fn binding(&mut self) -> Result<Pattern, ScriptError> {
        self.enter()?;
        let result = self.binding_inner();
        self.leave();
        result
    }

    fn default_value(&mut self) -> Result<Option<Expr>, ScriptError> {
        if !self.eat_p("=") {
            return Ok(None);
        }
        let save = self.no_in;
        self.no_in = false;
        let e = self.assign();
        self.no_in = save;
        e.map(Some)
    }

    fn binding_inner(&mut self) -> Result<Pattern, ScriptError> {
        let pos = self.pos();
        if self.eat_p("[") {
            let mut items = Vec::new();
            let mut rest = None;
            loop {
                if self.eat_p("]") {
                    break;
                }
                if self.eat_p(",") {
                    items.push(None);
                    continue;
                }
                if self.eat_p("...") {
                    rest = Some(Box::new(self.binding()?));
                    self.expect_p("]")?;
                    break;
                }
                let p = self.binding()?;
                let d = self.default_value()?;
                items.push(Some((p, d)));
                if !self.is_p("]") {
                    self.expect_p(",")?;
                }
            }
            return Ok(Pattern::Array { items, rest });
        }
        if self.eat_p("{") {
            let mut props = Vec::new();
            let mut rest = None;
            loop {
                if self.eat_p("}") {
                    break;
                }
                if self.eat_p("...") {
                    let p = self.pos();
                    rest = Some(Box::new(Pattern::Ident(self.binding_name()?, p)));
                    self.expect_p("}")?;
                    break;
                }
                let key_pos = self.pos();
                let shorthand = match &self.peek().tok {
                    Tok::Ident(n) => Some(n.clone()),
                    _ => None,
                };
                let key = if self.eat_p("[") {
                    let e = self.assign()?;
                    self.expect_p("]")?;
                    PropKey::Computed(Box::new(e))
                } else {
                    match self.next().tok {
                        Tok::Ident(n) | Tok::Str(n) => PropKey::Static(n),
                        Tok::Num(n) => {
                            PropKey::Static(Rc::from(crate::numfmt::number_to_string(n)))
                        }
                        _ => return Err(self.err_at(key_pos, "expected property name in pattern")),
                    }
                };
                let target = if self.eat_p(":") {
                    self.binding()?
                } else {
                    match (shorthand, &key) {
                        (Some(n), PropKey::Static(_)) if !super::RESERVED.contains(&n.as_ref()) => {
                            Pattern::Ident(n, key_pos)
                        }
                        _ => return Err(self.err_at(key_pos, "expected ':' in pattern")),
                    }
                };
                let d = self.default_value()?;
                props.push((key, target, d));
                if !self.is_p("}") {
                    self.expect_p(",")?;
                }
            }
            return Ok(Pattern::Object { props, rest });
        }
        Ok(Pattern::Ident(self.binding_name()?, pos))
    }

    pub(crate) fn params(&mut self) -> Result<Params, ScriptError> {
        self.expect_p("(")?;
        let mut params = Vec::new();
        let mut rest = None;
        while !self.eat_p(")") {
            if self.eat_p("...") {
                rest = Some(self.binding()?);
                self.expect_p(")")?;
                break;
            }
            let p = self.binding()?;
            let d = self.default_value()?;
            params.push((p, d));
            if !self.is_p(")") {
                self.expect_p(",")?;
            }
        }
        Ok((params, rest))
    }

    /// Converts a parsed expression into an assignment target (cover grammar).
    pub(crate) fn to_pattern(&self, e: Expr, destructure: bool) -> Result<Pattern, ScriptError> {
        let pos = e.pos;
        match e.kind {
            E::Ident(n) => Ok(Pattern::Ident(n, pos)),
            E::Member {
                optional: false, ..
            } => Ok(Pattern::Member(Box::new(e))),
            E::Array(items) if destructure => {
                let mut out = Vec::new();
                let mut rest = None;
                let count = items.len();
                for (k, item) in items.into_iter().enumerate() {
                    match item {
                        None => out.push(None),
                        Some(arg) if arg.spread => {
                            if k + 1 != count {
                                return Err(self.err_at(arg.expr.pos, "rest element must be last"));
                            }
                            rest = Some(Box::new(self.to_pattern(arg.expr, true)?));
                        }
                        Some(arg) => out.push(Some(self.with_default(arg.expr)?)),
                    }
                }
                Ok(Pattern::Array { items: out, rest })
            }
            E::Object(props) if destructure => {
                let mut out = Vec::new();
                let mut rest = None;
                let count = props.len();
                for (k, prop) in props.into_iter().enumerate() {
                    match prop {
                        Prop::Init(key, value) => {
                            let (p, d) = self.with_default(value)?;
                            out.push((key, p, d));
                        }
                        Prop::Shorthand(name, d) => {
                            out.push((
                                PropKey::Static(name.clone()),
                                Pattern::Ident(name, pos),
                                d.map(|b| *b),
                            ));
                        }
                        Prop::Spread(value) => {
                            if k + 1 != count {
                                return Err(self.err_at(value.pos, "rest element must be last"));
                            }
                            rest = Some(Box::new(self.to_pattern(value, true)?));
                        }
                    }
                }
                Ok(Pattern::Object { props: out, rest })
            }
            _ => Err(self.err_at(pos, "invalid assignment target")),
        }
    }

    fn with_default(&self, e: Expr) -> Result<(Pattern, Option<Expr>), ScriptError> {
        match e.kind {
            E::Assign(AssignOp::Assign, target, value) => Ok((*target, Some(*value))),
            _ => Ok((self.to_pattern(e, true)?, None)),
        }
    }
}
