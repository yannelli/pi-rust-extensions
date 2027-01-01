//! Tree-walking evaluator: machine state, scopes, calls and error plumbing.

mod assign;
mod expr;
pub(crate) mod ops;
mod pattern;
pub(crate) mod props;
mod stmt;
pub(crate) mod text;

use crate::ast::{Body, FnDef, Name};
use crate::builtins;
use crate::error::{ErrorKind, Pos, STACK_BUDGET, ScriptError, stack_address};
use crate::heap;
use crate::value::{Class, FuncKind, Props, Val};
use crate::{Host, Limits};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(crate) use pattern::Bind;

pub(crate) struct Binding {
    pub name: Name,
    pub value: Val,
    pub constant: bool,
}

pub(crate) struct Scope {
    pub vars: RefCell<Vec<Binding>>,
    pub parent: Option<Rc<Scope>>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        let vars = std::mem::take(self.vars.get_mut());
        if vars.iter().any(|b| heap::holds_containers(&b.value)) {
            heap::release(vars.into_iter().map(|b| b.value).collect(), Vec::new());
        }
    }
}

impl Scope {
    pub(crate) fn new(parent: Option<Rc<Scope>>) -> Rc<Scope> {
        Rc::new(Scope {
            vars: RefCell::new(Vec::new()),
            parent,
        })
    }

    pub(crate) fn declare(&self, name: Name, value: Val, constant: bool) {
        let mut vars = self.vars.borrow_mut();
        if let Some(b) = vars.iter_mut().find(|b| same(&b.name, &name)) {
            b.value = value;
            b.constant = constant;
        } else {
            vars.push(Binding {
                name,
                value,
                constant,
            });
        }
    }

    pub(crate) fn has_own(&self, name: &Name) -> bool {
        self.vars.borrow().iter().any(|b| same(&b.name, name))
    }

    /// Fresh scope with the same parent and copies of the bindings (per-iteration `let`).
    pub(crate) fn copy(&self) -> Rc<Scope> {
        let vars = self
            .vars
            .borrow()
            .iter()
            .map(|b| Binding {
                name: b.name.clone(),
                value: b.value.clone(),
                constant: b.constant,
            })
            .collect();
        Rc::new(Scope {
            vars: RefCell::new(vars),
            parent: self.parent.clone(),
        })
    }
}

fn same(a: &Name, b: &Name) -> bool {
    Rc::ptr_eq(a, b) || a == b
}

pub(crate) enum Exc {
    Throw {
        val: Val,
        kind: ErrorKind,
        pos: Pos,
    },
    Fatal(ScriptError),
    /// Optional chain hit a nullish link; caught by the enclosing `OptChain`.
    Short,
}

pub(crate) type R<T> = Result<T, Exc>;

pub(crate) enum Flow {
    Normal,
    Return(Val),
    Break(Option<Name>),
    Continue(Option<Name>),
}

pub(crate) struct Machine {
    pub limits: Limits,
    steps: u64,
    depth: usize,
    stack_base: usize,
    pub globals: HashMap<Rc<str>, Val>,
    pub has_log: bool,
    fatal: Option<ScriptError>,
}

/// Lets a host function call script closures back.
pub struct Cx<'a> {
    m: &'a mut Machine,
    pos: Pos,
}

struct NoHost;

impl Host for NoHost {
    fn call(&mut self, name: &str, _args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        Err(cx.error(format!(
            "host function '{name}' cannot run inside Cx::call; the host must use Cx::call_with_host"
        )))
    }
}

impl Cx<'_> {
    /// Calls a script function value. Host functions are unavailable inside; use `call_with_host` for that.
    pub fn call(&mut self, func: &Val, args: Vec<Val>) -> Result<Val, ScriptError> {
        self.call_with_host(&mut NoHost, func, args)
    }

    /// Calls a script function value, dispatching its host-function calls to `host`.
    pub fn call_with_host(
        &mut self,
        host: &mut dyn Host,
        func: &Val,
        args: Vec<Val>,
    ) -> Result<Val, ScriptError> {
        let pos = self.pos;
        let result = self.m.call_function(host, func, args, pos);
        result.map_err(|e| self.m.exc_to_error(e))
    }

    /// Runs `program` with `host` inside this host call, as a nested workflow. It shares this
    /// run's native stack budget and step count: nested runs on one thread would otherwise each
    /// get a full stack budget, and could overflow the thread's stack.
    pub fn run(
        &mut self,
        program: &crate::Program,
        host: &mut dyn Host,
        options: crate::RunOptions<'_>,
    ) -> Result<crate::Json, ScriptError> {
        let mut limits = options.limits.clone();
        limits.max_steps = limits.max_steps.min(self.m.limits.max_steps);
        let session = heap::Session::begin();
        let mut nested = Machine::new(limits, &session);
        nested.stack_base = self.m.stack_base;
        nested.steps = self.m.steps;
        let result = crate::run_on(&mut nested, program, host, options);
        self.m.steps = nested.steps;
        result
    }

    /// JSON form of a host call argument within this run's limits. Unlike [`Val::to_json`], a
    /// value that is too large fails instead of becoming null.
    pub fn to_json(&self, value: &Val) -> Result<crate::Json, ScriptError> {
        value
            .to_json_within(self.m.limits.max_json_bytes())
            .map_err(|message| ScriptError::new(ErrorKind::Runtime, message, self.pos))
    }

    /// `ErrorKind::Host` error at the current call site.
    pub fn error(&self, message: impl Into<String>) -> ScriptError {
        ScriptError::new(ErrorKind::Host, message, self.pos)
    }
}

impl Machine {
    /// Takes the run's `session` so the builtins it installs are tracked and freed with the run.
    pub(crate) fn new(limits: Limits, _session: &heap::Session) -> Machine {
        let mut globals = HashMap::new();
        builtins::install(&mut globals);
        Machine {
            limits,
            steps: 0,
            depth: 0,
            stack_base: stack_address(),
            globals,
            has_log: false,
            fatal: None,
        }
    }

    pub(crate) fn limit(&mut self, message: &str, pos: Pos) -> Exc {
        let err = ScriptError::new(ErrorKind::Limit, message, pos);
        self.fatal = Some(err.clone());
        Exc::Fatal(err)
    }

    #[inline]
    pub(crate) fn tick(&mut self, pos: Pos) -> R<()> {
        self.charge(1, pos)
    }

    #[inline]
    pub(crate) fn charge(&mut self, n: u64, pos: Pos) -> R<()> {
        self.steps = self.steps.saturating_add(n);
        if self.steps > self.limits.max_steps {
            return Err(self.limit("step limit exceeded", pos));
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn check_stack(&mut self, pos: Pos) -> R<()> {
        if stack_address().abs_diff(self.stack_base) > STACK_BUDGET {
            return Err(self.limit("recursion too deep", pos));
        }
        Ok(())
    }

    pub(crate) fn check_items(&mut self, len: usize, pos: Pos) -> R<()> {
        if len > self.limits.max_items {
            return Err(self.limit("too many items in array or object", pos));
        }
        Ok(())
    }

    pub(crate) fn make_str(&mut self, s: String, pos: Pos) -> R<Val> {
        if s.len() > self.limits.max_string_bytes {
            return Err(self.limit("string too long", pos));
        }
        self.charge((s.len() / 1024) as u64, pos)?;
        Ok(Val::Str(Rc::from(s)))
    }

    pub(crate) fn error_value(name: &str, message: &str) -> Val {
        let mut props = Props::default();
        props.set(Rc::from("message"), Val::string(message));
        if name != "Error" {
            props.set(Rc::from("name"), Val::string(name));
        }
        Val::new_object(props, Class::Error)
    }

    pub(crate) fn throw(&self, name: &str, message: impl AsRef<str>, pos: Pos) -> Exc {
        Exc::Throw {
            val: Machine::error_value(name, message.as_ref()),
            kind: ErrorKind::Runtime,
            pos,
        }
    }

    pub(crate) fn type_error(&self, message: impl AsRef<str>, pos: Pos) -> Exc {
        self.throw("TypeError", message, pos)
    }

    pub(crate) fn exc_to_error(&mut self, e: Exc) -> ScriptError {
        if let Some(f) = &self.fatal {
            return f.clone();
        }
        match e {
            Exc::Throw { val, kind, pos } => ScriptError::new(kind, ops::message_of(&val), pos),
            Exc::Fatal(err) => err,
            Exc::Short => ScriptError::new(
                ErrorKind::Runtime,
                "optional chain escaped its expression",
                Pos::default(),
            ),
        }
    }

    fn host_error_to_exc(&mut self, err: ScriptError) -> Exc {
        if let Some(f) = &self.fatal {
            return Exc::Fatal(f.clone());
        }
        if err.kind == ErrorKind::Limit {
            self.fatal = Some(err.clone());
            return Exc::Fatal(err);
        }
        Exc::Throw {
            val: Machine::error_value("Error", &err.message),
            kind: err.kind,
            pos: Pos {
                line: err.line,
                col: err.column,
            },
        }
    }

    pub(crate) fn lookup(&self, env: &Rc<Scope>, name: &Name) -> Option<Val> {
        let mut scope = Some(env);
        while let Some(s) = scope {
            if let Some(b) = s.vars.borrow().iter().find(|b| same(&b.name, name)) {
                return Some(b.value.clone());
            }
            scope = s.parent.as_ref();
        }
        self.globals.get(name.as_ref()).cloned()
    }

    pub(crate) fn assign(&mut self, env: &Rc<Scope>, name: &Name, value: Val, pos: Pos) -> R<()> {
        let mut scope = Some(env);
        while let Some(s) = scope {
            if let Some(b) = s.vars.borrow_mut().iter_mut().find(|b| same(&b.name, name)) {
                if b.constant {
                    return Err(
                        self.type_error(format!("assignment to constant variable '{name}'"), pos)
                    );
                }
                b.value = value;
                return Ok(());
            }
            scope = s.parent.as_ref();
        }
        match self.globals.get_mut(name.as_ref()) {
            Some(slot) => {
                *slot = value;
                Ok(())
            }
            None => Err(self.throw("ReferenceError", format!("{name} is not defined"), pos)),
        }
    }

    pub(crate) fn run_program(&mut self, h: &mut dyn Host, def: &Rc<FnDef>) -> R<Val> {
        let env = Scope::new(None);
        self.call_closure(h, def, env, Vec::new(), def.pos)
    }

    pub(crate) fn call_function(
        &mut self,
        h: &mut dyn Host,
        f: &Val,
        args: Vec<Val>,
        pos: Pos,
    ) -> R<Val> {
        let Val::Func(func) = f else {
            return Err(self.type_error(format!("{} is not a function", ops::describe(f)), pos));
        };
        self.tick(pos)?;
        if self.depth >= self.limits.max_depth {
            return Err(self.limit("call depth exceeded", pos));
        }
        self.check_stack(pos)?;
        self.depth += 1;
        let result = match &func.kind {
            FuncKind::Closure { def, env } => match env.borrow().clone() {
                Some(env) => {
                    let env = match &def.name {
                        Some(name) if def.binds_name => {
                            let own = Scope::new(Some(env));
                            own.declare(name.clone(), f.clone(), true);
                            own
                        }
                        _ => env,
                    };
                    self.call_closure(h, def, env, args, pos)
                }
                None => Err(self.type_error("function is no longer available", pos)),
            },
            FuncKind::Host(name) => self.call_host(h, name, args, pos),
            FuncKind::Native(native) => builtins::call_native(self, h, *native, args, pos),
            FuncKind::Method { this, name } => {
                let this = this.borrow().clone();
                builtins::call_method(self, h, &this, name, args, pos)
            }
        };
        self.depth -= 1;
        result
    }

    #[inline(never)]
    fn call_host(&mut self, h: &mut dyn Host, name: &Rc<str>, args: Vec<Val>, pos: Pos) -> R<Val> {
        let result = h.call(name, args, &mut Cx { m: self, pos });
        if let Some(f) = &self.fatal {
            return Err(Exc::Fatal(f.clone()));
        }
        result.map_err(|e| self.host_error_to_exc(e))
    }

    #[inline(never)]
    fn call_closure(
        &mut self,
        h: &mut dyn Host,
        def: &Rc<FnDef>,
        env: Rc<Scope>,
        args: Vec<Val>,
        pos: Pos,
    ) -> R<Val> {
        let scope = Scope::new(Some(env));
        let mut args = args.into_iter();
        for (pat, default) in &def.params {
            let mut v = args.next().unwrap_or(Val::Undefined);
            if let (Val::Undefined, Some(d)) = (&v, default) {
                v = self.eval(h, &scope, d)?;
            }
            self.bind(h, &scope, pat, v, Bind::Let)?;
        }
        if let Some(rest) = &def.rest {
            let rest_vals: Vec<Val> = args.collect();
            self.bind(h, &scope, rest, Val::new_array(rest_vals), Bind::Let)?;
        }
        for name in &def.vars {
            if !scope.has_own(name) {
                scope.declare(name.clone(), Val::Undefined, false);
            }
        }
        match &def.body {
            Body::Expr(e) => self.eval(h, &scope, e),
            Body::Block(stmts) => {
                self.hoist(&scope, stmts);
                for s in stmts {
                    match self.exec(h, &scope, s)? {
                        Flow::Normal => {}
                        Flow::Return(v) => return Ok(v),
                        Flow::Break(_) | Flow::Continue(_) => {
                            return Err(self.throw(
                                "SyntaxError",
                                "break or continue outside a loop",
                                pos,
                            ));
                        }
                    }
                }
                Ok(Val::Undefined)
            }
        }
    }

    pub(crate) fn closure(&self, def: &Rc<FnDef>, env: &Rc<Scope>) -> Val {
        Val::new_function(FuncKind::Closure {
            def: def.clone(),
            env: RefCell::new(Some(env.clone())),
        })
    }
}
