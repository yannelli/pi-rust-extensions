//! Sandboxed, deterministic interpreter for a JavaScript subset used by model-written
//! multi-agent workflow scripts, plus a JSON Schema validator and a mini regex engine.
//!
//! No I/O, time, or randomness is reachable from scripts; the host decides which functions
//! exist. Every run is bounded by [`Limits`].

mod ast;
mod builtins;
mod error;
mod heap;
mod interp;
mod lexer;
mod numfmt;
mod parser;
pub mod regex;
pub mod schema;
mod value;

pub use error::{ErrorKind, ScriptError};
pub use interp::Cx;
pub use serde_json::Value as Json;
pub use value::{Array, Function, Object, Val};

use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_steps: u64,
    pub max_depth: usize,
    pub max_string_bytes: usize,
    pub max_items: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_steps: 10_000_000,
            max_depth: 200,
            max_string_bytes: 4 * 1024 * 1024,
            max_items: 200_000,
        }
    }
}

impl Limits {
    /// Memory that a result or host call value may take as JSON.
    pub(crate) fn max_json_bytes(&self) -> usize {
        self.max_string_bytes.saturating_mul(4)
    }
}

/// A parsed script, reusable across runs.
pub struct Program {
    body: Rc<ast::FnDef>,
}

pub fn compile(source: &str) -> Result<Program, ScriptError> {
    let body = parser::parse_program(source)?;
    Ok(Program {
        body: Rc::new(body),
    })
}

/// Host functions exposed as globals. `cx` lets the host call script closures back.
pub trait Host {
    fn call(&mut self, name: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError>;
}

#[derive(Default)]
pub struct RunOptions<'a> {
    pub globals: Vec<(&'a str, Json)>,
    pub host_functions: Vec<&'a str>,
    pub limits: Limits,
}

/// Runs the program body as an async-function body: top-level `return x` gives the result;
/// no return gives `Json::Null`.
pub fn run(
    program: &Program,
    host: &mut dyn Host,
    options: RunOptions<'_>,
) -> Result<Json, ScriptError> {
    let session = heap::Session::begin();
    let mut machine = interp::Machine::new(options.limits.clone(), &session);
    run_on(&mut machine, program, host, options)
}

/// [`run`] on `machine`, which [`Cx::run`] prepares with the budgets of the calling run. The
/// caller's heap session must outlive `machine`.
pub(crate) fn run_on(
    machine: &mut interp::Machine,
    program: &Program,
    host: &mut dyn Host,
    options: RunOptions<'_>,
) -> Result<Json, ScriptError> {
    for (name, value) in &options.globals {
        machine
            .globals
            .insert(Rc::from(*name), Val::from_json(value));
    }
    for name in &options.host_functions {
        let name: Rc<str> = Rc::from(*name);
        machine.has_log |= name.as_ref() == "log";
        let f = Val::new_function(value::FuncKind::Host(name.clone()));
        machine.globals.insert(name, f);
    }
    let result = machine.run_program(host, &program.body);
    match result {
        Ok(v) => v
            .to_json_within(machine.limits.max_json_bytes())
            .map_err(|message| {
                ScriptError::new(
                    ErrorKind::Runtime,
                    format!("result {message}"),
                    program.body.pos,
                )
            }),
        Err(e) => Err(machine.exc_to_error(e)),
    }
}
