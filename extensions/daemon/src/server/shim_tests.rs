use std::collections::BTreeMap;
use std::path::Path;

use super::{NodeShim, direct_command, parse_node_shim};

const CLI: &str = r"node_modules\@earendil-works\pi-coding-agent\dist\cli.js";

/// What npm 11 (cmd-shim 8) writes for a bin with `#!/usr/bin/env node <flags>`.
fn npm_shim(flags: &str, target: &str) -> String {
    let head = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\n\
        SETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  \
        SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  \
        SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\n";
    format!(
        "{head}endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" {flags} \"%dp0%\\{target}\" %*\r\n"
    )
}

/// What npm 12 (cmd-shim 9.0.2) writes: `PATHEXT` moves to the last line.
fn npm12_shim(flags: &str, target: &str) -> String {
    npm_shim(flags, target)
        .replace("  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n", "")
        .replace(
            "title %COMSPEC% & ",
            "title %COMSPEC% & set PATHEXT=%PATHEXT:;.JS;=;% & ",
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

/// `pi.cmd` as npm 12's cmd-shim 9.0.2 writes it for `dist/cli.js`.
const WRITTEN_BY_NPM_12: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & set PATHEXT=%PATHEXT:;.JS;=;% & \"%_prog%\"  \"%dp0%\\node_modules\\@earendil-works\\pi-coding-agent\\dist\\cli.js\" %*\r\n";

#[test]
fn npm_shims_name_their_node_script() {
    assert_eq!(npm_shim("", CLI), WRITTEN_BY_NPM);
    assert_eq!(npm12_shim("", CLI), WRITTEN_BY_NPM_12);
    for (shim, node_env_without_js) in [
        (npm_shim as fn(&str, &str) -> String, false),
        (npm12_shim, true),
    ] {
        assert_eq!(
            parse_node_shim(&shim("", CLI)),
            Some(NodeShim {
                node_args: Vec::new(),
                script: CLI.to_owned(),
                node_env_without_js,
            })
        );
        assert_eq!(
            parse_node_shim(&shim("--no-warnings\t--x=1", r"..\pi\cli.js")),
            Some(NodeShim {
                node_args: strings(&["--no-warnings", "--x=1"]),
                script: r"..\pi\cli.js".to_owned(),
                node_env_without_js,
            })
        );
    }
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
    // The CRT reads `--x"%dp0%\cli.js"` as one argument.
    let no_separator = npm_shim("--x", CLI).replace("--x \"", "--x\"");
    let positional = npm_shim("other.js", CLI);
    // The CRT splits only on spaces and tabs.
    let no_break_space = npm_shim("--title=pi\u{a0}--no-warnings", CLI);
    let bare_cr = npm_shim("--title=pi\r--no-warnings", CLI);
    let both_pathext = npm12_shim("", CLI).replace(
        "  SET \"_prog=node\"\r\n",
        "  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n",
    );
    let targets = [
        r"C:\evil\cli.js",
        r"\evil\cli.js",
        "lib/cli.js",
        r"lib\cli.js:x",
        "",
    ];
    let targets = targets.map(|target| npm_shim("", target));
    for text in [
        "@echo off\r\n\"%~dp0\\pi.exe\" %*\r\n",
        &extra_line,
        &percent,
        &quoted_flag,
        &expanded_flag,
        &other_program,
        &env_vars,
        &no_separator,
        &positional,
        &no_break_space,
        &bare_cr,
        &both_pathext,
    ]
    .into_iter()
    .chain(targets.iter().map(String::as_str))
    {
        assert_eq!(parse_node_shim(text), None, "{text}");
    }
}

#[test]
fn npm_shims_start_node_next_to_the_shim_with_the_prompt_intact() {
    start_node_next_to_the_shim(&npm_shim("", CLI), ".COM;.EXE;.JS;.CMD");
    // npm 12's shim drops `.JS` from the `PATHEXT` that node inherits.
    start_node_next_to_the_shim(&npm12_shim("", CLI), ".COM;.EXE;.CMD");
}

fn start_node_next_to_the_shim(text: &str, node_pathext: &str) {
    let dir = tempfile::tempdir().unwrap();
    let shim = dir.path().join("pi.cmd");
    std::fs::write(&shim, text).unwrap();
    touch(&dir.path().join(native(CLI)));
    touch(&dir.path().join("node.exe"));
    let args = strings(&["--session-id", "x", "--", "first line\r\nsecond & %PATH%"]);
    let mut env = BTreeMap::from([("PATHEXT".to_owned(), ".COM;.EXE;.JS;.CMD".to_owned())]);
    let (program, node_args) =
        direct_command(&shim.to_string_lossy(), args.clone(), &mut env, true);
    assert_eq!(program, dir.path().join("node.exe").to_string_lossy());
    assert_eq!(env["PATHEXT"], node_pathext);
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
    let second_node = dir.path().join("second").join("node.exe");
    let (program, _) = direct_command(&shim_text, Vec::new(), &mut env.clone(), true);
    assert_eq!(program, second_node.to_string_lossy());
    std::fs::write(&shim, npm12_shim("", CLI)).unwrap();
    let mut node_env = env.clone();
    let (program, _) = direct_command(&shim_text, Vec::new(), &mut node_env, true);
    assert_eq!(program, second_node.to_string_lossy());
    assert_eq!(node_env["PATHEXT"], ".exe;.cmd");

    // Another program named node comes first, so the shim runs through cmd.exe as before.
    for other in ["node.cmd", "node.vbs", "node.test.exe"] {
        touch(&dir.path().join("first").join(other));
    }
    let args = strings(&["--", "hi"]);
    for pathext in [".cmd;.exe", ".vbs;.exe", ".test.exe;.exe"] {
        env.insert("PATHEXT".into(), pathext.into());
        let mut session_env = env.clone();
        assert_eq!(
            direct_command(&shim_text, args.clone(), &mut session_env, true),
            (shim_text.clone(), args.clone()),
            "{pathext}"
        );
        assert_eq!(session_env, env);
    }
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
        direct_command(&shim, args.clone(), &mut BTreeMap::new(), true),
        (shim.clone(), args.clone())
    );
    touch(&dir.path().join(native(CLI)));
    assert_eq!(
        direct_command(&shim, args.clone(), &mut BTreeMap::new(), false),
        (shim.clone(), args.clone())
    );
    let exe = dir.path().join("node.exe").to_string_lossy().into_owned();
    assert_eq!(
        direct_command(&exe, args.clone(), &mut BTreeMap::new(), true),
        (exe, args.clone())
    );
    // npm writes only `.cmd` shims.
    let bat = dir.path().join("pi.bat");
    std::fs::write(&bat, npm_shim("", CLI)).unwrap();
    let bat = bat.to_string_lossy().into_owned();
    assert_eq!(
        direct_command(&bat, args.clone(), &mut BTreeMap::new(), true),
        (bat, args)
    );
}

/// Runs a real npm shim target with node on the command line ConPTY gets, so Windows itself
/// checks that each argument arrives intact.
#[cfg(windows)]
#[test]
fn node_gets_a_multi_line_prompt_from_an_npm_shim() {
    use std::os::windows::process::CommandExt;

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
    let mut env: BTreeMap<String, String> = std::env::vars().collect();
    let args = strings(&[
        "--",
        "line one\r\nline \"two\" & %PATH%\n",
        "",
        r#"a\\"b"#,
        r"trailing\\",
        "tab\tand space\\",
    ]);
    let (program, node_args) =
        direct_command(&shim.to_string_lossy(), args.clone(), &mut env, true);
    assert!(
        program.to_ascii_lowercase().ends_with("node.exe"),
        "{program}"
    );
    let cmdline = crate::pty::cmdline::command_line;
    let line = cmdline(&program, &node_args, "cmd.exe").unwrap();
    let head = cmdline(&program, &[], "cmd.exe").unwrap();
    let tail = line.strip_prefix(&head).unwrap().strip_prefix(' ').unwrap();
    let output = std::process::Command::new(&program)
        .raw_arg(tail)
        .output()
        .unwrap();
    let printed: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed, args);
}
