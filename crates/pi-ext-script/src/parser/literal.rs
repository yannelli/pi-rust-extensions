//! Primary expressions: literals, templates, array and object literals.

use super::{Parser, RESERVED, describe};
use crate::ast::{Arg, E, Expr, Prop, PropKey};
use crate::error::ScriptError;
use crate::lexer::Tok;
use crate::regex::Regex;
use std::rc::Rc;

impl Parser {
    pub(super) fn primary(&mut self) -> Result<Expr, ScriptError> {
        let tok = self.next();
        let pos = tok.pos;
        let kind = match tok.tok {
            Tok::Num(n) => E::Num(n),
            Tok::Str(s) => E::Str(s),
            Tok::Template {
                text,
                head: true,
                tail,
            } => self.template(text, tail)?,
            Tok::Regex { pattern, flags } => {
                let re = Regex::with_flags(&pattern, &flags)
                    .map_err(|e| self.err_at(pos, format!("invalid regular expression: {e}")))?;
                E::Regex(Rc::new(re))
            }
            Tok::Punct("(") => {
                let save = self.no_in;
                self.no_in = false;
                let e = self.expr();
                self.no_in = save;
                let e = e?;
                self.expect_p(")")?;
                return Ok(e);
            }
            Tok::Punct("[") => self.array_literal()?,
            Tok::Punct("{") => self.object_literal()?,
            Tok::Ident(name) => match name.as_ref() {
                "true" => E::Bool(true),
                "false" => E::Bool(false),
                "null" => E::Null,
                "undefined" => E::Undefined,
                "function" => {
                    let fname = match &self.peek().tok {
                        Tok::Ident(_) if !self.is_p("(") => Some(self.binding_name()?),
                        _ => None,
                    };
                    E::Func(self.function_rest(fname, true, pos)?)
                }
                "async" if self.is_kw("function") && !self.peek().nl_before => {
                    self.next();
                    let fname = match &self.peek().tok {
                        Tok::Ident(_) => Some(self.binding_name()?),
                        _ => None,
                    };
                    E::Func(self.function_rest(fname, true, pos)?)
                }
                "this" => return Err(self.err_at(pos, "'this' is not supported")),
                "class" => return Err(self.err_at(pos, "classes are not supported")),
                n if RESERVED.contains(&n) => {
                    return Err(self.err_at(pos, format!("unexpected '{n}'")));
                }
                _ => E::Ident(name),
            },
            other => return Err(self.err_at(pos, format!("unexpected {}", describe(&other)))),
        };
        Ok(Expr { pos, kind })
    }

    fn template(&mut self, first: Rc<str>, mut tail: bool) -> Result<E, ScriptError> {
        let mut quasis = vec![first];
        let mut exprs = Vec::new();
        let save = self.no_in;
        self.no_in = false;
        while !tail {
            exprs.push(self.expr()?);
            match self.next().tok {
                Tok::Template {
                    text,
                    head: false,
                    tail: t,
                } => {
                    quasis.push(text);
                    tail = t;
                }
                other => {
                    return Err(self.err_at(
                        self.pos(),
                        format!("unexpected {} in template", describe(&other)),
                    ));
                }
            }
        }
        self.no_in = save;
        Ok(E::Template(quasis, exprs))
    }

    fn array_literal(&mut self) -> Result<E, ScriptError> {
        let save = self.no_in;
        self.no_in = false;
        let mut items = Vec::new();
        loop {
            if self.eat_p("]") {
                break;
            }
            if self.eat_p(",") {
                items.push(None);
                continue;
            }
            let spread = self.eat_p("...");
            let expr = self.assign()?;
            items.push(Some(Arg { expr, spread }));
            if !self.is_p("]") {
                self.expect_p(",")?;
            }
        }
        self.no_in = save;
        Ok(E::Array(items))
    }

    fn object_key(&mut self) -> Result<PropKey, ScriptError> {
        let tok = self.next();
        Ok(match tok.tok {
            Tok::Ident(n) | Tok::Str(n) => PropKey::Static(n),
            Tok::Num(n) => PropKey::Static(Rc::from(crate::numfmt::number_to_string(n))),
            Tok::Punct("[") => self.computed()?,
            other => {
                return Err(self.err_at(
                    tok.pos,
                    format!("unexpected {} in object literal", describe(&other)),
                ));
            }
        })
    }

    fn object_literal(&mut self) -> Result<E, ScriptError> {
        let save = self.no_in;
        self.no_in = false;
        let mut props = Vec::new();
        while !self.eat_p("}") {
            if self.eat_p("...") {
                props.push(Prop::Spread(self.assign()?));
            } else {
                let follows_key = |p: &Parser| {
                    !matches!(p.peek_at(1).tok, Tok::Punct("(" | ":" | "," | "}" | "="))
                };
                if (self.is_kw("get") || self.is_kw("set")) && follows_key(self) {
                    return Err(self.err_at(self.pos(), "getters and setters are not supported"));
                }
                if self.is_kw("async") && follows_key(self) {
                    self.next();
                }
                let key_pos = self.pos();
                let shorthand = match &self.peek().tok {
                    Tok::Ident(n) if !RESERVED.contains(&n.as_ref()) => Some(n.clone()),
                    _ => None,
                };
                let key = self.object_key()?;
                if self.eat_p(":") {
                    props.push(Prop::Init(key, self.assign()?));
                } else if self.is_p("(") {
                    let name = match &key {
                        PropKey::Static(n) => Some(n.clone()),
                        PropKey::Computed(_) => None,
                    };
                    let f = self.function_rest(name, false, key_pos)?;
                    props.push(Prop::Init(
                        key,
                        Expr {
                            pos: key_pos,
                            kind: E::Func(f),
                        },
                    ));
                } else if let Some(name) = shorthand {
                    let default = if self.eat_p("=") {
                        Some(Box::new(self.assign()?))
                    } else {
                        None
                    };
                    props.push(Prop::Shorthand(name, default));
                } else {
                    return Err(self.unexpected());
                }
            }
            if !self.is_p("}") {
                self.expect_p(",")?;
            }
        }
        self.no_in = save;
        Ok(E::Object(props))
    }
}
