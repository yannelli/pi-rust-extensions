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

/// The rest up to the node arguments, with whether it drops `.JS` from node's `PATHEXT`: cmd-shim 8
/// and 9.0.0 (npm 11), then 9.0.2 (npm 12). The node arguments, the script path and `%*` follow.
const NODE_SHIM_TAILS: [(&str, bool); 2] = [
    ("  SET PATHEXT=%PATHEXT:;.JS;=;%
)

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" ", false),
    (")

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & set PATHEXT=%PATHEXT:;.JS;=;% & \"%_prog%\" ", true),
];

/// A shim is a few hundred bytes.
const MAX_SHIM_BYTES: usize = 4096;

/// What an npm shim for a node script runs.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct NodeShim {
    pub node_args: Vec<String>,
    /// Relative to the shim's folder, with backslashes.
    pub script: String,
    /// cmd-shim 9.0.2 also drops `.JS` from the `PATHEXT` that node inherits.
    pub node_env_without_js: bool,
}

/// The node script behind an npm shim. None for any other batch file.
pub(super) fn parse_node_shim(text: &str) -> Option<NodeShim> {
    let text = text.replace("\r\n", "\n");
    let rest = text.strip_prefix(NODE_SHIM_HEAD)?;
    let (rest, node_env_without_js) = NODE_SHIM_TAILS
        .iter()
        .find_map(|(tail, drops_js)| Some((rest.strip_prefix(tail)?, *drops_js)))?;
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
    let node_args: Vec<String> = node_args
        .split([' ', '\t'])
        .filter(|arg| !arg.is_empty())
        .map(str::to_owned)
        .collect();
    let flag = |arg: &String| {
        arg.starts_with('-')
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=.,:/".contains(c))
    };
    if !node_args.iter().all(flag) {
        return None;
    }
    Some(NodeShim {
        node_args,
        script: script.to_owned(),
        node_env_without_js,
    })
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
/// session's `PATH` without `.JS`, as the shim looks it up. `env` changes as the shim would change
/// it for node. Anything else starts as given.
pub(super) fn direct_command(
    program: &str,
    args: Vec<String>,
    env: &mut BTreeMap<String, String>,
    windows: bool,
) -> (String, Vec<String>) {
    match node_command(program, env, windows) {
        Some((node, shim)) => {
            if shim.node_env_without_js {
                *env = without_js_extension(env);
            }
            let mut node_args = shim.node_args;
            node_args.extend(args);
            (node, node_args)
        }
        None => (program.to_owned(), args),
    }
}

/// The node program and the shim with the script's full path, for an npm shim whose script and
/// node exist.
fn node_command(
    program: &str,
    env: &BTreeMap<String, String>,
    windows: bool,
) -> Option<(String, NodeShim)> {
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
    let mut shim = parse_node_shim(&text)?;
    // node resolves the script in the session's folder, not the daemon's.
    let dir = Path::new(program).parent()?;
    if !dir.is_absolute() {
        return None;
    }
    let script = dir.join(shim.script.replace('\\', MAIN_SEPARATOR_STR));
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
    let node_path = Path::new(&node);
    let node_exe = node_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("node.exe"));
    if !node_exe || !node_path.is_absolute() {
        return None;
    }
    shim.script = script.to_string_lossy().into_owned();
    shim.node_args.push(shim.script.clone());
    Some((node, shim))
}

/// `env` with `.JS` left out of `PATHEXT`, as the shim means to with
/// `SET PATHEXT=%PATHEXT:;.JS;=;%`. cmd-shim 8 restores it with `endLocal` before node starts, so
/// for its node lookup this is the daemon's choice.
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
