//! npm's Windows shims. An npm install puts `pi.cmd` on `PATH`, which runs pi's node script
//! through cmd.exe. cmd.exe cannot take an argument with a line break, such as a multi-line first
//! prompt, so the daemon starts node with the script itself, as the shim would.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{MAIN_SEPARATOR_STR, Path};

/// What `cmd-shim` 8 (npm 11) writes for a `#!/usr/bin/env node` script, up to the node
/// arguments, with `\n` line breaks. The script path and `%*` follow.
const NODE_SHIM_HEAD: &str = "@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0

IF EXIST \"%dp0%\\node.exe\" (
  SET \"_prog=%dp0%\\node.exe\"
) ELSE (
  SET \"_prog=node\"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" ";

/// A shim is a few hundred bytes.
const MAX_SHIM_BYTES: u64 = 4096;

/// The node arguments and the script path, relative to the shim's folder, of an npm shim for a
/// node script. None for any other batch file.
pub(super) fn parse_node_shim(text: &str) -> Option<(Vec<String>, String)> {
    let text = text.replace("\r\n", "\n");
    let rest = text.strip_prefix(NODE_SHIM_HEAD)?;
    let line = rest.strip_suffix('\n').unwrap_or(rest);
    if line.contains('\n') {
        return None;
    }
    let line = line.strip_suffix(" %*")?;
    let (node_args, script) = line.rsplit_once("\"%dp0%\\")?;
    let script = script.strip_suffix('"')?;
    if script.is_empty() || script.contains(['"', '%']) {
        return None;
    }
    // The shebang's node flags, such as `--no-warnings`. Anything cmd.exe would expand or split
    // differently keeps the shim.
    let node_args: Vec<String> = node_args.split_whitespace().map(str::to_owned).collect();
    let plain = |arg: &String| {
        arg.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=.,:/".contains(c))
    };
    if !node_args.iter().all(plain) {
        return None;
    }
    Some((node_args, script.to_owned()))
}

/// The program and arguments that start `program` with `args`. On Windows, an npm shim for a
/// node script becomes node with the script: `node.exe` next to the shim, else `node` on the
/// session's `PATH` without `.JS`, as the shim looks it up. Anything else starts as given.
pub(super) fn direct_command(
    program: &str,
    args: Vec<String>,
    env: &BTreeMap<String, String>,
    windows: bool,
) -> (String, Vec<String>) {
    match node_command(program, env, windows) {
        Some((node, mut node_args)) => {
            node_args.extend(args);
            (node, node_args)
        }
        None => (program.to_owned(), args),
    }
}

fn node_command(
    program: &str,
    env: &BTreeMap<String, String>,
    windows: bool,
) -> Option<(String, Vec<String>)> {
    if !windows || !crate::pty::is_batch_file(program) {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(program)
        .ok()?
        .take(MAX_SHIM_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let (mut node_args, script) = parse_node_shim(&text)?;
    let dir = Path::new(program).parent()?;
    let script = dir.join(script.replace('\\', MAIN_SEPARATOR_STR));
    if !script.is_file() {
        return None;
    }
    let local = dir.join("node.exe");
    let node = if local.is_file() {
        local.to_string_lossy().into_owned()
    } else {
        super::spawn::resolve_program_on("node", &without_js_extension(env), windows).ok()?
    };
    // A node.cmd from a version manager is a batch file again.
    if crate::pty::is_batch_file(&node) {
        return None;
    }
    node_args.push(script.to_string_lossy().into_owned());
    Some((node, node_args))
}

/// `env` with `.JS` left out of `PATHEXT`, as `SET PATHEXT=%PATHEXT:;.JS;=;%` in the shim.
fn without_js_extension(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut env = env.clone();
    if let Some((_, pathext)) = env
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
    {
        *pathext = pathext
            .split(';')
            .filter(|ext| !ext.eq_ignore_ascii_case(".JS"))
            .collect::<Vec<_>>()
            .join(";");
    }
    env
}

#[cfg(test)]
#[path = "shim_tests.rs"]
mod tests;
