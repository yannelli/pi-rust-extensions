//! Expression parsing.

use super::{Parser, RESERVED};
use crate::ast::{AssignOp, BinOp, Body, E, Expr, FnDef, LogicOp, UnOp};
use crate::error::ScriptError;
use crate::lexer::Tok;
use std::rc::Rc;

enum Infix {
    Bin(BinOp),
    Logic(LogicOp),
}

fn assign_op(p: &str) -> Option<AssignOp> {
    Some(match p {
        "=" => AssignOp::Assign,
        "+=" => AssignOp::Bin(BinOp::Add),
        "-=" => AssignOp::Bin(BinOp::Sub),
        "*=" => AssignOp::Bin(BinOp::Mul),
        "/=" => AssignOp::Bin(BinOp::Div),
        "%=" => AssignOp::Bin(BinOp::Rem),
        "**=" => AssignOp::Bin(BinOp::Pow),
        "&=" => AssignOp::Bin(BinOp::BitAnd),
        "|=" => AssignOp::Bin(BinOp::BitOr),
        "^=" => AssignOp::Bin(BinOp::BitXor),
        "<<=" => AssignOp::Bin(BinOp::Shl),
        ">>=" => AssignOp::Bin(BinOp::Shr),
        ">>>=" => AssignOp::Bin(BinOp::UShr),
        "&&=" => AssignOp::Logic(LogicOp::And),
        "||=" => AssignOp::Logic(LogicOp::Or),
        "??=" => AssignOp::Logic(LogicOp::Nullish),
        _ => return None,
    })
}

impl Parser {
    pub(crate) fn expr(&mut self) -> Result<Expr, ScriptError> {
        let first = self.assign()?;
        if !self.is_p(",") {
            return Ok(first);
        }
        let pos = first.pos;
        let mut items = vec![first];
        while self.eat_p(",") {
            items.push(self.assign()?);
        }
        Ok(Expr {
            pos,
            kind: E::Seq(items),
        })
    }

    pub(crate) fn assign(&mut self) -> Result<Expr, ScriptError> {
        self.enter()?;
        let result = self.assign_inner();
        self.leave();
        result
    }

    fn assign_inner(&mut self) -> Result<Expr, ScriptError> {
        if let Some(arrow) = self.try_arrow()? {
            return Ok(arrow);
        }
        let lhs = self.conditional()?;
        let op = match &self.peek().tok {
            Tok::Punct(p) => assign_op(p),
            _ => None,
        };
        let Some(op) = op else {
            return Ok(lhs);
        };
        self.next();
        let pos = lhs.pos;
        let target = self.to_pattern(lhs, op == AssignOp::Assign)?;
        let value = self.assign()?;
        Ok(Expr {
            pos,
            kind: E::Assign(op, Box::new(target), Box::new(value)),
        })
    }

    /// Index of the `)` matching the `(` at token offset `start`.
    fn matching_paren(&self, start: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (k, t) in self.toks.iter().enumerate().skip(start) {
            match &t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Template {
                    head: true,
                    tail: false,
                    ..
                } => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                Tok::Template {
                    head: false,
                    tail: true,
                    ..
                } => depth = depth.checked_sub(1)?,
                Tok::Eof => return None,
                _ => {}
            }
        }
        None
    }

    fn try_arrow(&mut self) -> Result<Option<Expr>, ScriptError> {
        let mut offset = 0;
        if matches!(&self.peek().tok, Tok::Ident(n) if n.as_ref() == "async")
            && !self.peek_at(1).nl_before
        {
            let next = &self.peek_at(1).tok;
            if matches!(next, Tok::Ident(_) | Tok::Punct("(")) {
                offset = 1;
            }
        }
        let start = self.i + offset;
        let is_arrow = match &self.toks[start.min(self.toks.len() - 1)].tok {
            Tok::Ident(n) if !RESERVED.contains(&n.as_ref()) => {
                matches!(
                    self.toks.get(start + 1).map(|t| &t.tok),
                    Some(Tok::Punct("=>"))
                )
            }
            Tok::Punct("(") => self
                .matching_paren(start)
                .and_then(|end| self.toks.get(end + 1))
                .is_some_and(|t| matches!(t.tok, Tok::Punct("=>")) && !t.nl_before),
            _ => false,
        };
        if !is_arrow {
            return Ok(None);
        }
        let pos = self.pos();
        self.i = start;
        let (params, rest) = if self.is_p("(") {
            self.params()?
        } else {
            let p = self.binding()?;
            (vec![(p, None)], None)
        };
        self.expect_p("=>")?;
        self.vars.push(Vec::new());
        let body = if self.is_p("{") {
            self.block().map(|b| Body::Block(b.stmts))
        } else {
            let save = self.no_in;
            self.no_in = false;
            let e = self.assign().map(Body::Expr);
            self.no_in = save;
            e
        };
        let vars = self.vars.pop().unwrap_or_default();
        self.funcs_created += 1;
        let def = FnDef {
            name: None,
            params,
            rest,
            body: body?,
            vars,
            binds_name: false,
            pos,
        };
        Ok(Some(Expr {
            pos,
            kind: E::Func(Rc::new(def)),
        }))
    }

    fn conditional(&mut self) -> Result<Expr, ScriptError> {
        let test = self.binary(0)?;
        if !self.eat_p("?") {
            return Ok(test);
        }
        let save = self.no_in;
        self.no_in = false;
        let cons = self.assign();
        self.no_in = save;
        let cons = cons?;
        self.expect_p(":")?;
        let alt = self.assign()?;
        Ok(Expr {
            pos: test.pos,
            kind: E::Cond(Box::new(test), Box::new(cons), Box::new(alt)),
        })
    }

    fn infix(&self) -> Option<(Infix, u8)> {
        let op = match &self.peek().tok {
            Tok::Punct(p) => match *p {
                "??" => (Infix::Logic(LogicOp::Nullish), 1),
                "||" => (Infix::Logic(LogicOp::Or), 2),
                "&&" => (Infix::Logic(LogicOp::And), 3),
                "|" => (Infix::Bin(BinOp::BitOr), 4),
                "^" => (Infix::Bin(BinOp::BitXor), 5),
                "&" => (Infix::Bin(BinOp::BitAnd), 6),
                "==" => (Infix::Bin(BinOp::Eq), 7),
                "!=" => (Infix::Bin(BinOp::Ne), 7),
                "===" => (Infix::Bin(BinOp::StrictEq), 7),
                "!==" => (Infix::Bin(BinOp::StrictNe), 7),
                "<" => (Infix::Bin(BinOp::Lt), 8),
                ">" => (Infix::Bin(BinOp::Gt), 8),
                "<=" => (Infix::Bin(BinOp::Le), 8),
                ">=" => (Infix::Bin(BinOp::Ge), 8),
                "<<" => (Infix::Bin(BinOp::Shl), 9),
                ">>" => (Infix::Bin(BinOp::Shr), 9),
                ">>>" => (Infix::Bin(BinOp::UShr), 9),
                "+" => (Infix::Bin(BinOp::Add), 10),
                "-" => (Infix::Bin(BinOp::Sub), 10),
                "*" => (Infix::Bin(BinOp::Mul), 11),
                "/" => (Infix::Bin(BinOp::Div), 11),
                "%" => (Infix::Bin(BinOp::Rem), 11),
                "**" => (Infix::Bin(BinOp::Pow), 12),
                _ => return None,
            },
            Tok::Ident(n) if n.as_ref() == "instanceof" => (Infix::Bin(BinOp::InstanceOf), 8),
            Tok::Ident(n) if n.as_ref() == "in" && !self.no_in => (Infix::Bin(BinOp::In), 8),
            _ => return None,
        };
        Some(op)
    }

    fn binary(&mut self, min: u8) -> Result<Expr, ScriptError> {
        let mut left = self.unary()?;
        while let Some((op, prec)) = self.infix() {
            if prec < min {
                break;
            }
            self.next();
            let right = if matches!(op, Infix::Bin(BinOp::Pow)) {
                self.binary(prec)?
            } else {
                self.binary(prec + 1)?
            };
            let pos = left.pos;
            let kind = match op {
                Infix::Bin(b) => E::Binary(b, Box::new(left), Box::new(right)),
                Infix::Logic(l) => E::Logic(l, Box::new(left), Box::new(right)),
            };
            left = Expr { pos, kind };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, ScriptError> {
        self.enter()?;
        let result = self.unary_inner();
        self.leave();
        result
    }

    fn unary_inner(&mut self) -> Result<Expr, ScriptError> {
        let pos = self.pos();
        let op = match &self.peek().tok {
            Tok::Punct("!") => Some(UnOp::Not),
            Tok::Punct("-") => Some(UnOp::Neg),
            Tok::Punct("+") => Some(UnOp::Plus),
            Tok::Punct("~") => Some(UnOp::BitNot),
            Tok::Ident(n) if n.as_ref() == "typeof" => Some(UnOp::Typeof),
            Tok::Ident(n) if n.as_ref() == "void" => Some(UnOp::Void),
            Tok::Ident(n) if n.as_ref() == "delete" => Some(UnOp::Delete),
            _ => None,
        };
        if let Some(op) = op {
            self.next();
            let arg = self.unary()?;
            return Ok(Expr {
                pos,
                kind: E::Unary(op, Box::new(arg)),
            });
        }
        if self.is_kw("await") {
            self.next();
            return self.unary();
        }
        if self.is_p("++") || self.is_p("--") {
            let inc = self.is_p("++");
            self.next();
            let target = self.unary()?;
            self.check_update_target(&target)?;
            return Ok(Expr {
                pos,
                kind: E::Update {
                    inc,
                    prefix: true,
                    target: Box::new(target),
                },
            });
        }
        let e = self.call_chain()?;
        if (self.is_p("++") || self.is_p("--")) && !self.peek().nl_before {
            let inc = self.is_p("++");
            self.next();
            self.check_update_target(&e)?;
            return Ok(Expr {
                pos,
                kind: E::Update {
                    inc,
                    prefix: false,
                    target: Box::new(e),
                },
            });
        }
        Ok(e)
    }

    fn check_update_target(&self, e: &Expr) -> Result<(), ScriptError> {
        match e.kind {
            E::Ident(_) | E::Member { .. } => Ok(()),
            _ => Err(self.err_at(e.pos, "invalid update target")),
        }
    }
}
