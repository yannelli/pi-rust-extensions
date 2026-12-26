mod common;

use pi_ext_script::{Limits, RunOptions, compile, run};
use serde_json::json;
use std::time::Instant;

/// Run with `cargo test --release -p pi-ext-script --test bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn loop_of_one_million_iterations() {
    let program =
        compile("let sum = 0; for (let i = 0; i < 1000000; i++) { sum += i % 7 } return sum")
            .unwrap();
    let options = RunOptions {
        limits: Limits {
            max_steps: 100_000_000,
            ..Limits::default()
        },
        ..RunOptions::default()
    };
    let started = Instant::now();
    let result = run(&program, &mut common::NoHost, options).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(result, json!(2999997));
    println!("1e6 loop iterations: {elapsed:?}");
}
