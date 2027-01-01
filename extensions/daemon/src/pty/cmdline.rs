//! Windows command lines for `CreateProcessW`. Programs get C runtime quoting. Batch files run
//! through cmd.exe, which parses `&`, `|`, `%` and `"` its own way, so their arguments are
//! escaped as Rust's std escapes them since CVE-2024-24576.

use std::io;

/// The command line that runs `program` with `args`. Batch files run through `cmd`, the path of
/// cmd.exe.
pub fn command_line(program: &str, args: &[String], cmd: &str) -> io::Result<String> {
    if is_batch_file(program) {
        return Ok(format!(
            "{} {}",
            quote(cmd),
            batch_arguments(program, args)?
        ));
    }
    let mut line = quote(program);
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    Ok(line)
}

/// Whether Windows runs `program` through cmd.exe. Windows drops trailing dots and spaces from a
/// file name, so `pi.cmd. ` is a batch file too (CVE-2024-43402).
fn is_batch_file(program: &str) -> bool {
    let name = program.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    name.ends_with(".cmd") || name.ends_with(".bat")
}

/// The arguments of cmd.exe that run `script` with `args`. cmd.exe removes the outer pair of
/// quotes around the command after `/c`.
pub fn batch_arguments(script: &str, args: &[String]) -> io::Result<String> {
    if script.contains('"') || script.ends_with('\\') {
        return Err(invalid(format!("{script} is not a valid batch file path")));
    }
    let mut line = format!("/e:ON /v:OFF /d /c \"\"{script}\"");
    for arg in args {
        line.push(' ');
        push_batch_argument(&mut line, arg)?;
    }
    line.push('"');
    Ok(line)
}

/// ASCII characters other than letters and digits that cmd.exe takes literally outside quotes.
const BATCH_LITERAL: &str = r"#$*+-./:?@\_";

fn push_batch_argument(line: &mut String, arg: &str) -> io::Result<()> {
    // cmd.exe ends the command at a line break, so the rest would run as another command.
    if arg.contains(['\r', '\n', '\0']) {
        return Err(invalid(
            "a batch file cannot take an argument with a line break",
        ));
    }
    let quoted = arg.is_empty()
        || arg.ends_with('\\')
        || arg.chars().any(|c| {
            (c.is_ascii() && !c.is_ascii_alphanumeric() && !BATCH_LITERAL.contains(c))
                || c.is_control()
        });
    if quoted {
        line.push('"');
    }
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                line.extend(std::iter::repeat_n('\\', backslashes));
                line.push('"');
                backslashes = 0;
            }
            // `%cd:~,%` expands to nothing, which keeps cmd.exe from reading `%name%` as a
            // variable.
            '%' => {
                line.push_str("%%cd:~,");
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        line.push(c);
    }
    if quoted {
        line.extend(std::iter::repeat_n('\\', backslashes));
        line.push('"');
    }
    Ok(())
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

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
#[path = "cmdline_tests.rs"]
mod tests;
