use std::collections::BTreeMap;
use std::path::Path;

use super::{direct_command, parse_node_shim};

const CLI: &str = r"node_modules\@earendil-works\pi-coding-agent\dist\cli.js";

/// What npm 11 writes for a bin with `#!/usr/bin/env node <flags>`.
fn npm_shim(flags: &str, target: &str) -> String {
    let head = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\n\
        SETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  \
        SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  \
        SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\n";
    format!(
        "{head}endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" {flags} \"%dp0%\\{target}\" %*\r\n"
    )
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
}

fn native(relative: &str) -> String {
    relative.replace('\\', std::path::MAIN_SEPARATOR_STR)
}

/// `pi.cmd` as npm 11's cmd-shim 8.0.0 writes it for `dist/cli.js`.
const WRITTEN_BY_NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@earendil-works\\pi-coding-agent\\dist\\cli.js\" %*\r\n";

#[test]
fn npm_shims_name_their_node_script() {
    assert_eq!(npm_shim("", CLI), WRITTEN_BY_NPM);
    assert_eq!(
        parse_node_shim(&npm_shim("", CLI)),
        Some((Vec::new(), CLI.to_owned()))
    );
    assert_eq!(
        parse_node_shim(&npm_shim("--no-warnings", r"..\pi\cli.js")),
        Some((strings(&["--no-warnings"]), r"..\pi\cli.js".to_owned()))
    );
    // Line endings that a copy turned into `\n`.
    assert!(parse_node_shim(&npm_shim("", CLI).replace("\r\n", "\n")).is_some());
}

#[test]
fn other_batch_files_are_not_node_shims() {
    let extra_line = npm_shim("", CLI) + "echo done %*\r\n";
    let percent = npm_shim("", r"node_modules\%USERNAME%\cli.js");
    let quoted_flag = npm_shim("\"--x\"", CLI);
    let expanded_flag = npm_shim("%NODE_FLAGS%", CLI);
    let other_program = npm_shim("", CLI).replace("SET \"_prog=node\"", "SET \"_prog=bun\"");
    let env_vars = npm_shim("", CLI).replace(
        "CALL :find_dp0\r\n",
        "CALL :find_dp0\r\n@SET NODE_OPTIONS=--x\r\n",
    );
    for text in [
        "@echo off\r\n\"%~dp0\\pi.exe\" %*\r\n",
        &extra_line,
        &percent,
        &quoted_flag,
        &expanded_flag,
        &other_program,
        &env_vars,
    ] {
        assert_eq!(parse_node_shim(text), None, "{text}");
    }
}

#[test]
fn npm_shims_start_node_next_to_the_shim_with_the_prompt_intact() {
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("pi.cmd");
    std::fs::write(&shim, npm_shim("", CLI)).unwrap();
    touch(&dir.path().join(native(CLI)));
    touch(&dir.path().join("node.exe"));
    let args = strings(&["--session-id", "x", "--", "first line\r\nsecond & %PATH%"]);
    let (program, node_args) = direct_command(
        &shim.to_string_lossy(),
        args.clone(),
        &BTreeMap::new(),
        true,
    );
    assert_eq!(program, dir.path().join("node.exe").to_string_lossy());
    let script = dir.path().join(native(CLI)).to_string_lossy().into_owned();
    assert_eq!(node_args[0], script);
    assert_eq!(node_args[1..], args[..]);
}

#[test]
fn npm_shims_find_node_on_the_session_path_without_js() {
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("npm").join("pi.cmd");
    touch(&shim);
    std::fs::write(&shim, npm_shim("", CLI)).unwrap();
    touch(&dir.path().join("npm").join(native(CLI)));
    // The shim drops `.JS` from PATHEXT, so cmd.exe skips `first\node.js`.
    touch(&dir.path().join("first").join("node.js"));
    touch(&dir.path().join("second").join("node.exe"));
    let path = std::env::join_paths([dir.path().join("first"), dir.path().join("second")]).unwrap();
    let mut env = BTreeMap::from([
        ("Path".to_owned(), path.to_string_lossy().into_owned()),
        ("PATHEXT".to_owned(), ".js;.exe;.cmd".to_owned()),
    ]);
    let shim_text = shim.to_string_lossy().into_owned();
    let (program, _) = direct_command(&shim_text, Vec::new(), &env, true);
    assert_eq!(
        program,
        dir.path().join("second").join("node.exe").to_string_lossy()
    );

    // A node.cmd comes first, so the shim runs through cmd.exe as before.
    touch(&dir.path().join("first").join("node.cmd"));
    env.insert("PATHEXT".into(), ".cmd;.exe".into());
    let args = strings(&["--", "hi"]);
    assert_eq!(
        direct_command(&shim_text, args.clone(), &env, true),
        (shim_text.clone(), args)
    );
}

#[test]
fn other_programs_start_as_given() {
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("pi.cmd");
    std::fs::write(&shim, npm_shim("", CLI)).unwrap();
    touch(&dir.path().join("node.exe"));
    let shim = shim.to_string_lossy().into_owned();
    let args = strings(&["--", "hi"]);
    // The script is missing.
    assert_eq!(
        direct_command(&shim, args.clone(), &BTreeMap::new(), true),
        (shim.clone(), args.clone())
    );
    touch(&dir.path().join(native(CLI)));
    assert_eq!(
        direct_command(&shim, args.clone(), &BTreeMap::new(), false),
        (shim.clone(), args.clone())
    );
    let exe = dir.path().join("node.exe").to_string_lossy().into_owned();
    assert_eq!(
        direct_command(&exe, args.clone(), &BTreeMap::new(), true),
        (exe, args)
    );
}

/// Runs a real npm shim target with node, so Windows itself checks that the prompt arrives as
/// one argument.
#[cfg(windows)]
#[test]
fn node_gets_a_multi_line_prompt_from_an_npm_shim() {
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("pi.cmd");
    std::fs::write(&shim, npm_shim("", r"lib\cli.js")).unwrap();
    let script = dir.path().join("lib").join("cli.js");
    touch(&script);
    std::fs::write(
        &script,
        "process.stdout.write(JSON.stringify(process.argv.slice(2)))",
    )
    .unwrap();
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let args = strings(&["--", "line one\r\nline \"two\" & %PATH%\n"]);
    let (program, node_args) = direct_command(&shim.to_string_lossy(), args.clone(), &env, true);
    assert!(
        program.to_ascii_lowercase().ends_with("node.exe"),
        "{program}"
    );
    let output = std::process::Command::new(&program)
        .args(&node_args)
        .output()
        .unwrap();
    let printed: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed, args);
}
