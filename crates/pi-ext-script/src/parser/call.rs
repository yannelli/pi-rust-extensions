//! Member access, calls, `new`, and argument lists.

use super::{Parser, describe};
use crate::ast::{Arg, E, Expr, PropKey};
use crate::error::ScriptError;
use crate::lexer::Tok;
use std::rc::Rc;

impl Parser {
    fn property_name(&mut self) -> Result<Rc<str>, ScriptError> {
        match &self.peek().tok {
            Tok::Ident(n) => {
                let n = n.clone();
                self.next();
                Ok(n)
            }
            _ => Err(self.err_at(
                self.pos(),
                format!(
                    "expected property name but found {}",
                    describe(&self.peek().tok)
                ),
            )),
        }
    }

    pub(super) fn computed(&mut self) -> Result<PropKey, ScriptError> {
        let save = self.no_in;
        self.no_in = false;
        let e = self.expr();
        self.no_in = save;
        let e = e?;
        self.expect_p("]")?;
        Ok(PropKey::Computed(Box::new(e)))
    }

    pub(super) fn call_chain(&mut self) -> Result<Expr, ScriptError> {
        let mut e = if self.is_kw("new") {
            self.new_expr()?
        } else {
            self.primary()?
        };
        let mut optional_seen = false;
        loop {
            let pos = e.pos;
            if self.eat_p(".") {
                let name = self.property_name()?;
                e = member(e, PropKey::Static(name), false);
            } else if self.eat_p("?.") {
                optional_seen = true;
                if self.is_p("(") {
                    let args = self.args()?;
                    e = Expr {
                        pos,
                        kind: E::Call {
                            callee: Box::new(e),
                            args,
                            optional: true,
                        },
                    };
                } else if self.eat_p("[") {
                    let key = self.computed()?;
                    e = member(e, key, true);
                } else {
                    let name = self.property_name()?;
                    e = member(e, PropKey::Static(name), true);
                }
            } else if self.eat_p("[") {
                let key = self.computed()?;
                e = member(e, key, false);
            } else if self.is_p("(") {
                let args = self.args()?;
                e = Expr {
                    pos,
                    kind: E::Call {
                        callee: Box::new(e),
                        args,
                        optional: false,
                    },
                };
            } else if matches!(self.peek().tok, Tok::Template { head: true, .. }) {
                return Err(self.err_at(self.pos(), "tagged templates are not supported"));
            } else {
                break;
            }
        }
        if optional_seen {
            let pos = e.pos;
            e = Expr {
                pos,
                kind: E::OptChain(Box::new(e)),
            };
        }
        Ok(e)
    }

    fn new_expr(&mut self) -> Result<Expr, ScriptError> {
        let pos = self.pos();
        self.next();
        let mut callee = self.primary()?;
        loop {
            if self.eat_p(".") {
                let name = self.property_name()?;
                callee = member(callee, PropKey::Static(name), false);
            } else if self.eat_p("[") {
                let key = self.computed()?;
                callee = member(callee, key, false);
            } else {
                break;
            }
        }
        let args = if self.is_p("(") {
            self.args()?
        } else {
            Vec::new()
        };
        Ok(Expr {
            pos,
            kind: E::New(Box::new(callee), args),
        })
    }

    pub(crate) fn args(&mut self) -> Result<Vec<Arg>, ScriptError> {
        self.expect_p("(")?;
        let save = self.no_in;
        self.no_in = false;
        let mut args = Vec::new();
        while !self.is_p(")") {
            let spread = self.eat_p("...");
            let expr = self.assign()?;
            args.push(Arg { expr, spread });
            if !self.is_p(")") {
                self.expect_p(",")?;
            }
        }
        self.next();
        self.no_in = save;
        Ok(args)
    }
}

fn member(obj: Expr, prop: PropKey, optional: bool) -> Expr {
    Expr {
        pos: obj.pos,
        kind: E::Member {
            obj: Box::new(obj),
            prop,
            optional,
        },
    }
}
