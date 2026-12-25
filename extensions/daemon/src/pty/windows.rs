use std::io;
use std::sync::Arc;

use super::{Control, ExitInfo, Spawned, Spec};
use crate::sys::windows::ConPty;

impl Control for ConPty {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        ConPty::resize(self, cols, rows)
    }

    fn terminate(&self) {
        self.close();
    }

    fn kill(&self) {
        ConPty::kill(self);
    }

    /// The output pipe of a pseudo console ends only when the console closes.
    fn hangup(&self) {
        self.close();
    }

    fn pid(&self) -> u32 {
        ConPty::pid(self)
    }
}

pub fn spawn(spec: &Spec) -> io::Result<Spawned> {
    let lower = spec.program.to_ascii_lowercase();
    // CreateProcess runs batch files only through the command interpreter.
    let mut line = if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        format!("cmd.exe /d /c {}", quote(&spec.program))
    } else {
        quote(&spec.program)
    };
    for arg in &spec.args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    let (console, input, output) =
        ConPty::spawn(&line, &spec.cwd, &spec.env, spec.cols, spec.rows)?;
    let console = Arc::new(console);
    let waiter = console.clone();
    Ok(Spawned {
        reader: Box::new(output),
        writer: Box::new(input),
        control: console,
        wait: Box::new(move || ExitInfo {
            code: waiter.wait(),
            signal: None,
        }),
    })
}

/// Quotes one argument for `CommandLineToArgvW` and the C runtime.
fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}
