#![allow(dead_code)]

use pi_ext_script::{Cx, Host, Json, Limits, RunOptions, ScriptError, Val, compile, run};

pub struct NoHost;

impl Host for NoHost {
    fn call(&mut self, name: &str, _args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        Err(cx.error(format!("unknown host function {name}")))
    }
}

pub fn eval_with(src: &str, limits: Limits) -> Result<Json, ScriptError> {
    let program = compile(src)?;
    run(
        &program,
        &mut NoHost,
        RunOptions {
            limits,
            ..RunOptions::default()
        },
    )
}

pub fn eval(src: &str) -> Result<Json, ScriptError> {
    eval_with(src, Limits::default())
}

/// Evaluates `src` and panics with the error on failure.
pub fn ok(src: &str) -> Json {
    match eval(src) {
        Ok(v) => v,
        Err(e) => panic!("script failed: {e}\n{src}"),
    }
}

/// Evaluates `return (<expr>)`.
pub fn expr(e: &str) -> Json {
    ok(&format!("return ({e})"))
}
