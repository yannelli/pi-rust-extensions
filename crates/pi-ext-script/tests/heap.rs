use pi_ext_script::{Cx, Host, Object, RunOptions, ScriptError, Val, compile, run};
use std::rc::{Rc, Weak};

/// `probe(v)` records a weak handle to the object `v`; `nested()` runs `NESTED` as a nested run
/// and checks that its probed objects are freed when the nested run returns.
#[derive(Default)]
struct Probe {
    probed: Vec<Weak<Object>>,
    nested_survivors: Option<usize>,
}

const CYCLE_THROUGH_BUILTINS: &str = "
    for (const b of [Math, JSON, Promise, console]) { b.self = b; probe(b) }
    Math.big = 'x'.repeat(1000);
";

impl Host for Probe {
    fn call(&mut self, name: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        match name {
            "probe" => match args.first() {
                Some(Val::Obj(o)) => {
                    self.probed.push(Rc::downgrade(o));
                    Ok(Val::Undefined)
                }
                _ => Err(cx.error("probe expects an object")),
            },
            "nested" => {
                let program = compile(CYCLE_THROUGH_BUILTINS)?;
                let mut inner = Probe::default();
                cx.run(&program, &mut inner, options())?;
                self.nested_survivors = Some(survivors(&inner.probed));
                Ok(Val::Undefined)
            }
            other => Err(cx.error(format!("unknown host function {other}"))),
        }
    }
}

fn options() -> RunOptions<'static> {
    RunOptions {
        host_functions: vec!["probe", "nested"],
        ..RunOptions::default()
    }
}

fn survivors(probed: &[Weak<Object>]) -> usize {
    probed.iter().filter(|w| w.upgrade().is_some()).count()
}

#[test]
fn run_frees_cycles_through_builtin_objects() {
    let program = compile(CYCLE_THROUGH_BUILTINS).unwrap();
    let mut host = Probe::default();
    run(&program, &mut host, options()).unwrap();
    assert_eq!(host.probed.len(), 4);
    assert_eq!(survivors(&host.probed), 0, "builtins leaked past the run");
}

#[test]
fn nested_run_frees_cycles_through_its_builtin_objects() {
    let program = compile("nested()").unwrap();
    let mut host = Probe::default();
    run(&program, &mut host, options()).unwrap();
    assert_eq!(
        host.nested_survivors,
        Some(0),
        "nested builtins outlived the nested run"
    );
}
