//! npm's Windows shims. An npm install puts `pi.cmd` on `PATH`, which runs pi's node script
//! through cmd.exe. cmd.exe cannot take an argument with a line break, such as a multi-line first
//! prompt, so the daemon starts node with the script itself, as the shim would.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{MAIN_SEPARATOR_STR, Path};

/// What `cmd-shim` writes for a `#!/usr/bin/env node` script up to where its versions differ,
/// with `\n` line breaks.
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
";

/// The rest up to the node arguments: cmd-shim 8 and 9.0.0 (npm 11), then 9.0.2 (npm 12). The
/// node arguments, the script path and `%*` follow.
const NODE_SHIM_TAILS: [&str; 2] = [
    "  SET PATHEXT=%PATHEXT:;.JS;=;%
)

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" ",
    ")

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & set PATHEXT=%PATHEXT:;.JS;=;% & \"%_prog%\" ",
];

/// A shim is a few hundred bytes.
const MAX_SHIM_BYTES: usize = 4096;

/// The node arguments and the script path, relative to the shim's folder, of an npm shim for a
/// node script. None for any other batch file.
pub(super) fn parse_node_shim(text: &str) -> Option<(Vec<String>, String)> {
    let text = text.replace("\r\n", "\n");
    let rest = text.strip_prefix(NODE_SHIM_HEAD)?;
    let rest = NODE_SHIM_TAILS
        .iter()
        .find_map(|tail| rest.strip_prefix(tail))?;
    let line = rest.strip_suffix('\n').unwrap_or(rest);
    if line.contains('\n') {
        return None;
    }
    let line = line.strip_suffix(" %*")?;
    let (node_args, script) = line.rsplit_once(" \"%dp0%\\")?;
    let script = script.strip_suffix('"')?;
    if !is_relative_script(script) {
        return None;
    }
    // The shebang's node flags, such as `--no-warnings`. Anything cmd.exe would expand or split
    // differently, or that isn't a flag, keeps the shim.
    let node_args: Vec<String> = node_args.split_whitespace().map(str::to_owned).collect();
    let flag = |arg: &String| {
        arg.starts_with('-')
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=.,:/".contains(c))
    };
    if !node_args.iter().all(flag) {
        return None;
    }
    Some((node_args, script.to_owned()))
}

/// Whether `script` is a path below or beside the shim's folder as npm writes it: backslashes, no
/// drive, root or stream, and nothing cmd.exe would expand.
fn is_relative_script(script: &str) -> bool {
    !script.is_empty()
        && !script.starts_with('\\')
        && !script
            .chars()
            .any(|c| matches!(c, '"' | '%' | ':' | '/') || c.is_control())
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
    let name = program.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    if !windows || !name.ends_with(".cmd") {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(program)
        .ok()?
        .take(MAX_SHIM_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() > MAX_SHIM_BYTES {
        return None;
    }
    let (mut node_args, script) = parse_node_shim(&text)?;
    // node resolves the script in the session's folder, not the daemon's.
    let dir = Path::new(program).parent()?;
    if !dir.is_absolute() {
        return None;
    }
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
    // A node.cmd from a version manager is a batch file again, and CreateProcess can't run a
    // node.vbs or node.ps1. A relative PATH entry would resolve against the daemon's folder.
    let native = node.to_ascii_lowercase().ends_with(".exe") && Path::new(&node).is_absolute();
    if !native {
        return None;
    }
    node_args.push(script.to_string_lossy().into_owned());
    Some((node, node_args))
}

/// `env` with `.JS` left out of `PATHEXT`, as the shim means to with
/// `SET PATHEXT=%PATHEXT:;.JS;=;%`. cmd-shim 8 restores it with `endLocal` before node starts, so
/// for those shims this is the daemon's choice.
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
