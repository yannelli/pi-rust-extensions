//! Statement execution.

use super::ops::strict_eq;
use super::props::own_keys;
use super::{Bind, Exc, Flow, Machine, R, Scope};
use crate::Host;
use crate::ast::{Block, Case, DeclKind, Expr, ForInit, Name, Pattern, S, Stmt};
use crate::error::{ErrorKind, Pos};
use crate::value::Val;
use std::rc::Rc;

enum LoopStep {
    Next,
    Stop,
    Exit(Flow),
}

fn loop_step(flow: Flow, label: Option<&Name>) -> LoopStep {
    let mine = |l: &Option<Name>| l.as_ref().is_none_or(|l| label == Some(l));
    match flow {
        Flow::Normal => LoopStep::Next,
        Flow::Break(l) if mine(&l) => LoopStep::Stop,
        Flow::Continue(l) if mine(&l) => LoopStep::Next,
        other => LoopStep::Exit(other),
    }
}

fn bind_mode(kind: DeclKind) -> Bind {
    match kind {
        DeclKind::Let => Bind::Let,
        DeclKind::Const => Bind::Const,
        DeclKind::Var => Bind::Assign,
    }
}

impl Machine {
    pub(crate) fn hoist(&mut self, env: &Rc<Scope>, stmts: &[Stmt]) {
        for s in stmts {
            if let S::Func(def) = &s.kind
                && let Some(name) = &def.name
            {
                let f = self.closure(def, env);
                env.declare(name.clone(), f, false);
            }
        }
    }

    pub(crate) fn exec_block(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        block: &Block,
    ) -> R<Flow> {
        if block.scoped {
            let scope = Scope::new(Some(env.clone()));
            self.hoist(&scope, &block.stmts);
            self.exec_list(h, &scope, &block.stmts)
        } else {
            self.exec_list(h, env, &block.stmts)
        }
    }

    fn exec_list(&mut self, h: &mut dyn Host, env: &Rc<Scope>, stmts: &[Stmt]) -> R<Flow> {
        for s in stmts {
            let flow = self.exec(h, env, s)?;
            if !matches!(flow, Flow::Normal) {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    #[inline(never)]
    fn exec_decl(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        kind: DeclKind,
        decls: &[(Pattern, Option<Expr>)],
    ) -> R<()> {
        for (pat, init) in decls {
            let value = match init {
                Some(e) => self.eval(h, env, e)?,
                None if kind == DeclKind::Var => continue,
                None => Val::Undefined,
            };
            self.bind(h, env, pat, value, bind_mode(kind))?;
        }
        Ok(())
    }

    pub(crate) fn exec(&mut self, h: &mut dyn Host, env: &Rc<Scope>, s: &Stmt) -> R<Flow> {
        self.tick(s.pos)?;
        self.check_stack(s.pos)?;
        match &s.kind {
            S::Expr(e) => {
                self.eval(h, env, e)?;
                Ok(Flow::Normal)
            }
            S::Decl(kind, decls) => {
                self.exec_decl(h, env, *kind, decls)?;
                Ok(Flow::Normal)
            }
            S::Func(_) | S::Empty => Ok(Flow::Normal),
            S::Return(value) => Ok(Flow::Return(match value {
                Some(e) => self.eval(h, env, e)?,
                None => Val::Undefined,
            })),
            S::If(test, cons, alt) => {
                if self.eval(h, env, test)?.truthy() {
                    self.exec(h, env, cons)
                } else if let Some(alt) = alt {
                    self.exec(h, env, alt)
                } else {
                    Ok(Flow::Normal)
                }
            }
            S::Block(block) => self.exec_block(h, env, block),
            S::Break(label) => Ok(Flow::Break(label.clone())),
            S::Continue(label) => Ok(Flow::Continue(label.clone())),
            S::Throw(e) => {
                let val = self.eval(h, env, e)?;
                Err(Exc::Throw {
                    val,
                    kind: ErrorKind::Thrown,
                    pos: s.pos,
                })
            }
            S::Try {
                block,
                param,
                handler,
                finalizer,
            } => self.exec_try(
                h,
                env,
                block,
                param.as_ref(),
                handler.as_ref(),
                finalizer.as_ref(),
            ),
            S::Switch(disc, cases) => self.exec_switch(h, env, disc, cases),
            S::Labeled(label, body) => {
                let flow = self.exec_loop(h, env, body, Some(label))?;
                Ok(match flow {
                    Flow::Break(Some(l)) if l == *label => Flow::Normal,
                    other => other,
                })
            }
            _ => self.exec_loop(h, env, s, None),
        }
    }

    #[inline(never)]
    fn exec_loop(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        s: &Stmt,
        label: Option<&Name>,
    ) -> R<Flow> {
        let pos = s.pos;
        match &s.kind {
            S::For {
                init,
                test,
                update,
                body,
                per_iteration,
            } => {
                let lexical = matches!(
                    init,
                    Some(ForInit::Decl(DeclKind::Let | DeclKind::Const, _))
                );
                let mut loop_env = if lexical {
                    Scope::new(Some(env.clone()))
                } else {
                    env.clone()
                };
                match init {
                    Some(ForInit::Decl(kind, decls)) => {
                        self.exec_decl(h, &loop_env, *kind, decls)?
                    }
                    Some(ForInit::Expr(e)) => {
                        self.eval(h, &loop_env, e)?;
                    }
                    None => {}
                }
                loop {
                    self.tick(pos)?;
                    if let Some(t) = test
                        && !self.eval(h, &loop_env, t)?.truthy()
                    {
                        break;
                    }
                    match loop_step(self.exec(h, &loop_env, body)?, label) {
                        LoopStep::Next => {}
                        LoopStep::Stop => break,
                        LoopStep::Exit(f) => return Ok(f),
                    }
                    if lexical && *per_iteration {
                        loop_env = loop_env.copy();
                    }
                    if let Some(u) = update {
                        self.eval(h, &loop_env, u)?;
                    }
                }
                Ok(Flow::Normal)
            }
            S::ForIn {
                decl,
                target,
                iter,
                body,
                of,
            } => self.exec_for_in(h, env, *decl, target, iter, body, *of, label, pos),
            S::While(test, body) => {
                loop {
                    self.tick(pos)?;
                    if !self.eval(h, env, test)?.truthy() {
                        break;
                    }
                    match loop_step(self.exec(h, env, body)?, label) {
                        LoopStep::Next => {}
                        LoopStep::Stop => break,
                        LoopStep::Exit(f) => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            S::DoWhile(body, test) => {
                loop {
                    self.tick(pos)?;
                    match loop_step(self.exec(h, env, body)?, label) {
                        LoopStep::Next => {}
                        LoopStep::Stop => break,
                        LoopStep::Exit(f) => return Ok(f),
                    }
                    if !self.eval(h, env, test)?.truthy() {
                        break;
                    }
                }
                Ok(Flow::Normal)
            }
            _ => self.exec(h, env, s),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_for_in(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        decl: Option<DeclKind>,
        target: &Pattern,
        iter: &Expr,
        body: &Stmt,
        of: bool,
        label: Option<&Name>,
        pos: Pos,
    ) -> R<Flow> {
        let coll = self.eval(h, env, iter)?;
        let live_array = match (&coll, of) {
            (Val::Arr(a), true) => Some(a.clone()),
            _ => None,
        };
        let snapshot: Vec<Val> = match (&coll, of) {
            (Val::Arr(_), true) => Vec::new(),
            (_, true) => self.iterate(&coll, pos)?,
            (_, false) => own_keys(&coll).into_iter().map(Val::Str).collect(),
        };
        let mode = decl.map_or(Bind::Assign, bind_mode);
        let mut i = 0;
        loop {
            let item = match &live_array {
                Some(a) => a.items.borrow().get(i).cloned(),
                None => snapshot.get(i).cloned(),
            };
            let Some(item) = item else { break };
            i += 1;
            self.tick(pos)?;
            let scope = if matches!(decl, Some(DeclKind::Let | DeclKind::Const)) {
                Scope::new(Some(env.clone()))
            } else {
                env.clone()
            };
            self.bind(h, &scope, target, item, mode)?;
            match loop_step(self.exec(h, &scope, body)?, label) {
                LoopStep::Next => {}
                LoopStep::Stop => break,
                LoopStep::Exit(f) => return Ok(f),
            }
        }
        Ok(Flow::Normal)
    }

    #[inline(never)]
    fn exec_try(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        block: &Block,
        param: Option<&Pattern>,
        handler: Option<&Block>,
        finalizer: Option<&Block>,
    ) -> R<Flow> {
        let mut result = self.exec_block(h, env, block);
        if let Some(handler) = handler {
            result = match result {
                Err(Exc::Throw { val, .. }) => {
                    let scope = Scope::new(Some(env.clone()));
                    match param {
                        Some(p) => self
                            .bind(h, &scope, p, val, Bind::Let)
                            .and_then(|()| self.exec_block(h, &scope, handler)),
                        None => self.exec_block(h, &scope, handler),
                    }
                }
                other => other,
            };
        }
        if let Some(fin) = finalizer {
            if matches!(result, Err(Exc::Fatal(_))) {
                return result;
            }
            match self.exec_block(h, env, fin)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        result
    }

    #[inline(never)]
    fn exec_switch(
        &mut self,
        h: &mut dyn Host,
        env: &Rc<Scope>,
        disc: &Expr,
        cases: &[Case],
    ) -> R<Flow> {
        let d = self.eval(h, env, disc)?;
        let scope = Scope::new(Some(env.clone()));
        for c in cases {
            self.hoist(&scope, &c.body);
        }
        let mut start = None;
        for (i, c) in cases.iter().enumerate() {
            if let Some(t) = &c.test
                && strict_eq(&d, &self.eval(h, &scope, t)?)
            {
                start = Some(i);
                break;
            }
        }
        let Some(start) = start.or_else(|| cases.iter().position(|c| c.test.is_none())) else {
            return Ok(Flow::Normal);
        };
        for c in &cases[start..] {
            match self.exec_list(h, &scope, &c.body)? {
                Flow::Normal => {}
                Flow::Break(None) => return Ok(Flow::Normal),
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }
}
