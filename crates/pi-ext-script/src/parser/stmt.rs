//! Statement parsing.

use super::{Parser, RESERVED, make_block};
use crate::ast::{Block, Case, DeclKind, ForInit, Pattern, S, Stmt};
use crate::error::ScriptError;
use crate::lexer::Tok;

impl Parser {
    pub(super) fn stmt(&mut self) -> Result<Stmt, ScriptError> {
        self.enter()?;
        let pos = self.pos();
        let kind = self.stmt_kind()?;
        self.leave();
        Ok(Stmt { pos, kind })
    }

    fn stmt_kind(&mut self) -> Result<S, ScriptError> {
        let tok = self.peek().tok.clone();
        let Tok::Ident(word) = &tok else {
            if self.is_p("{") {
                return Ok(S::Block(self.block()?));
            }
            if self.eat_p(";") {
                return Ok(S::Empty);
            }
            return self.expr_stmt();
        };
        match word.as_ref() {
            "var" | "let" | "const" => {
                let kind = self.decl_kind();
                let decls = self.decl_list(kind)?;
                self.semicolon()?;
                Ok(S::Decl(kind, decls))
            }
            "function" => {
                let pos = self.pos();
                self.next();
                let name = self.binding_name()?;
                Ok(S::Func(self.function_rest(Some(name), false, pos)?))
            }
            "async"
                if matches!(&self.peek_at(1).tok, Tok::Ident(n) if n.as_ref() == "function")
                    && !self.peek_at(1).nl_before =>
            {
                let pos = self.pos();
                self.next();
                self.next();
                let name = self.binding_name()?;
                Ok(S::Func(self.function_rest(Some(name), false, pos)?))
            }
            "if" => {
                self.next();
                self.expect_p("(")?;
                let test = self.expr()?;
                self.expect_p(")")?;
                let cons = Box::new(self.stmt()?);
                let alt = if self.is_kw("else") {
                    self.next();
                    Some(Box::new(self.stmt()?))
                } else {
                    None
                };
                Ok(S::If(test, cons, alt))
            }
            "for" => self.for_stmt(),
            "while" => {
                self.next();
                self.expect_p("(")?;
                let test = self.expr()?;
                self.expect_p(")")?;
                Ok(S::While(test, Box::new(self.stmt()?)))
            }
            "do" => {
                self.next();
                let body = Box::new(self.stmt()?);
                if !self.is_kw("while") {
                    return Err(self.unexpected());
                }
                self.next();
                self.expect_p("(")?;
                let test = self.expr()?;
                self.expect_p(")")?;
                self.eat_p(";");
                Ok(S::DoWhile(body, test))
            }
            "return" => {
                self.next();
                let value = if self.is_p(";") || self.is_p("}") || self.peek().nl_before {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.semicolon()?;
                Ok(S::Return(value))
            }
            "throw" => {
                self.next();
                if self.peek().nl_before {
                    return Err(self.err_at(self.pos(), "line break after throw"));
                }
                let value = self.expr()?;
                self.semicolon()?;
                Ok(S::Throw(value))
            }
            "break" | "continue" => {
                let is_break = word.as_ref() == "break";
                self.next();
                let label = match &self.peek().tok {
                    Tok::Ident(n) if !self.peek().nl_before && !RESERVED.contains(&n.as_ref()) => {
                        let n = n.clone();
                        self.next();
                        Some(n)
                    }
                    _ => None,
                };
                self.semicolon()?;
                Ok(if is_break {
                    S::Break(label)
                } else {
                    S::Continue(label)
                })
            }
            "try" => self.try_stmt(),
            "switch" => self.switch_stmt(),
            "class" => Err(self.err_at(self.pos(), "classes are not supported")),
            "import" | "export" => Err(self.err_at(self.pos(), "modules are not supported")),
            "with" => Err(self.err_at(self.pos(), "'with' is not supported")),
            _ if !RESERVED.contains(&word.as_ref())
                && matches!(self.peek_at(1).tok, Tok::Punct(":")) =>
            {
                let label = word.clone();
                self.next();
                self.next();
                Ok(S::Labeled(label, Box::new(self.stmt()?)))
            }
            _ => self.expr_stmt(),
        }
    }

    fn expr_stmt(&mut self) -> Result<S, ScriptError> {
        let e = self.expr()?;
        self.semicolon()?;
        Ok(S::Expr(e))
    }

    fn decl_kind(&mut self) -> DeclKind {
        match &self.next().tok {
            Tok::Ident(n) if n.as_ref() == "var" => DeclKind::Var,
            Tok::Ident(n) if n.as_ref() == "let" => DeclKind::Let,
            _ => DeclKind::Const,
        }
    }

    fn record_vars(&mut self, kind: DeclKind, pattern: &Pattern) {
        if kind == DeclKind::Var
            && let Some(scope) = self.vars.last_mut()
        {
            pattern.names(scope);
        }
    }

    fn decl_list(
        &mut self,
        kind: DeclKind,
    ) -> Result<Vec<(Pattern, Option<crate::ast::Expr>)>, ScriptError> {
        let mut decls = Vec::new();
        loop {
            let pos = self.pos();
            let pattern = self.binding()?;
            self.record_vars(kind, &pattern);
            let init = if self.eat_p("=") {
                Some(self.assign()?)
            } else {
                None
            };
            if init.is_none() && (kind == DeclKind::Const || !matches!(pattern, Pattern::Ident(..)))
            {
                return Err(self.err_at(pos, "missing initializer in declaration"));
            }
            decls.push((pattern, init));
            if !self.eat_p(",") {
                return Ok(decls);
            }
        }
    }

    pub(crate) fn block(&mut self) -> Result<Block, ScriptError> {
        self.expect_p("{")?;
        let mut stmts = Vec::new();
        while !self.is_p("}") {
            if matches!(self.peek().tok, Tok::Eof) {
                return Err(self.unexpected());
            }
            stmts.push(self.stmt()?);
        }
        self.next();
        Ok(make_block(stmts))
    }

    fn for_stmt(&mut self) -> Result<S, ScriptError> {
        self.next();
        if self.is_kw("await") {
            self.next();
        }
        self.expect_p("(")?;
        let funcs_before = self.funcs_created;
        let mut init = None;
        if self.is_kw("var") || self.is_kw("let") || self.is_kw("const") {
            let kind = self.decl_kind();
            if self.is_kw("of") || self.is_kw("in") {
                return Err(self.unexpected());
            }
            let save = self.i;
            let pattern = self.binding()?;
            if self.is_kw("of") || self.is_kw("in") {
                self.record_vars(kind, &pattern);
                return self.for_in_rest(Some(kind), pattern);
            }
            self.i = save;
            self.no_in = true;
            let decls = self.decl_list(kind);
            self.no_in = false;
            init = Some(ForInit::Decl(kind, decls?));
        } else if !self.is_p(";") {
            self.no_in = true;
            let e = self.expr();
            self.no_in = false;
            let e = e?;
            if self.is_kw("of") || self.is_kw("in") {
                let target = self.to_pattern(e, true)?;
                return self.for_in_rest(None, target);
            }
            init = Some(ForInit::Expr(e));
        }
        self.expect_p(";")?;
        let test = if self.is_p(";") {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect_p(";")?;
        let update = if self.is_p(")") {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect_p(")")?;
        let body = Box::new(self.stmt()?);
        Ok(S::For {
            init,
            test,
            update,
            body,
            per_iteration: self.funcs_created > funcs_before,
        })
    }

    fn for_in_rest(&mut self, decl: Option<DeclKind>, target: Pattern) -> Result<S, ScriptError> {
        let of = self.is_kw("of");
        self.next();
        let iter = if of { self.assign()? } else { self.expr()? };
        self.expect_p(")")?;
        let body = Box::new(self.stmt()?);
        Ok(S::ForIn {
            decl,
            target,
            iter,
            body,
            of,
        })
    }

    fn try_stmt(&mut self) -> Result<S, ScriptError> {
        self.next();
        let block = self.block()?;
        let (mut param, mut handler, mut finalizer) = (None, None, None);
        if self.is_kw("catch") {
            self.next();
            if self.eat_p("(") {
                param = Some(self.binding()?);
                self.expect_p(")")?;
            }
            handler = Some(self.block()?);
        }
        if self.is_kw("finally") {
            self.next();
            finalizer = Some(self.block()?);
        }
        if handler.is_none() && finalizer.is_none() {
            return Err(self.err_at(self.pos(), "expected catch or finally after try"));
        }
        Ok(S::Try {
            block,
            param,
            handler,
            finalizer,
        })
    }

    fn switch_stmt(&mut self) -> Result<S, ScriptError> {
        self.next();
        self.expect_p("(")?;
        let disc = self.expr()?;
        self.expect_p(")")?;
        self.expect_p("{")?;
        let mut cases = Vec::new();
        while !self.eat_p("}") {
            let test = if self.is_kw("case") {
                self.next();
                Some(self.expr()?)
            } else if self.is_kw("default") {
                self.next();
                None
            } else {
                return Err(self.unexpected());
            };
            self.expect_p(":")?;
            let mut body = Vec::new();
            while !self.is_kw("case") && !self.is_kw("default") && !self.is_p("}") {
                if matches!(self.peek().tok, Tok::Eof) {
                    return Err(self.unexpected());
                }
                body.push(self.stmt()?);
            }
            cases.push(Case { test, body });
        }
        Ok(S::Switch(disc, cases))
    }
}
