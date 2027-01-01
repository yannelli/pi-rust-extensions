use super::{batch_arguments, command_line};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn programs_get_c_runtime_quoting() {
    let line = command_line(
        r"C:\Program Files\pi\pi.exe",
        &strings(&["--model", "a b", r#"say "hi""#, r"dir\"]),
        "cmd.exe",
    )
    .unwrap();
    assert_eq!(
        line,
        r#""C:\Program Files\pi\pi.exe" --model "a b" "say \"hi\"" dir\"#
    );
}

#[test]
fn batch_files_run_through_cmd_with_the_command_in_outer_quotes() {
    let line = command_line(
        r"C:\npm\pi.CMD",
        &strings(&["--mode", "rpc"]),
        r"C:\Windows\system32\cmd.exe",
    )
    .unwrap();
    assert_eq!(
        line,
        r#"C:\Windows\system32\cmd.exe /e:ON /v:OFF /d /c ""C:\npm\pi.CMD" --mode rpc""#
    );
}

#[test]
fn batch_files_with_trailing_dots_and_spaces_run_through_cmd() {
    for program in [r"C:\npm\pi.cmd.", r"C:\npm\pi.bat ", r"C:\npm\pi.CMD. ."] {
        let line = command_line(program, &strings(&["a&calc"]), "cmd.exe").unwrap();
        assert!(line.starts_with("cmd.exe /e:ON"), "{program}: {line}");
        assert!(line.contains(r#""a&calc""#), "{program}: {line}");
    }
    assert!(!crate::pty::is_batch_file(r"C:\npm\pi.cmd.exe"));
    assert!(!crate::pty::is_batch_file(r"C:\npm\pi.exe."));
}

#[test]
fn batch_arguments_quote_every_cmd_operator() {
    let line = batch_arguments(r"C:\pi.cmd", &strings(&["a&calc", "x|y", "<in>", "^"])).unwrap();
    assert_eq!(
        line,
        r#"/e:ON /v:OFF /d /c ""C:\pi.cmd" "a&calc" "x|y" "<in>" "^"""#
    );
}

#[test]
fn batch_arguments_keep_variables_from_expanding() {
    let line = batch_arguments(r"C:\pi.cmd", &strings(&["%PATH%"])).unwrap();
    assert_eq!(
        line,
        r#"/e:ON /v:OFF /d /c ""C:\pi.cmd" "%%cd:~,%PATH%%cd:~,%"""#
    );
}

#[test]
fn batch_arguments_double_quotes_and_trailing_backslashes() {
    let line = batch_arguments(
        r"C:\pi.cmd",
        &strings(&[r#"say "hi""#, r"C:\dir\", "", "plain"]),
    )
    .unwrap();
    assert_eq!(
        line,
        r#"/e:ON /v:OFF /d /c ""C:\pi.cmd" "say ""hi""" "C:\dir\\" "" plain""#
    );
}

#[test]
fn batch_arguments_refuse_line_breaks_and_bad_paths() {
    for arg in ["line\nbreak", "cr\r", "nul\0"] {
        let err = batch_arguments(r"C:\pi.cmd", &strings(&[arg])).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
    assert!(batch_arguments(r#"C:\a"b.cmd"#, &[]).is_err());
    assert!(batch_arguments(r"C:\dir\", &[]).is_err());
}

/// Runs a real batch file that prints its first argument, so cmd.exe itself checks the escaping.
#[cfg(windows)]
#[test]
fn cmd_passes_hostile_arguments_to_a_batch_file_as_text() {
    use std::os::windows::process::CommandExt;

    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("echo-arg.cmd");
    // `%1` keeps the quotes, so the batch file itself does not parse `&` in the value.
    std::fs::write(&script, "@echo off\r\necho(%1\r\n").unwrap();
    let script = script.to_string_lossy().into_owned();
    let cmd = crate::sys::windows::system_cmd();
    let cases = [
        ("a&echo INJECTED", r#""a&echo INJECTED""#),
        ("x|whoami", r#""x|whoami""#),
        ("%PATH%", r#""%PATH%""#),
        ("<nul", r#""<nul""#),
        (r#"quote"d"#, r#""quote""d""#),
        (r"end\", r#""end\\""#),
    ];
    for (arg, expected) in cases {
        let output = std::process::Command::new(&cmd)
            .raw_arg(batch_arguments(&script, &strings(&[arg])).unwrap())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            stdout.trim_end_matches(['\r', '\n']),
            expected,
            "arg {arg:?}"
        );
    }
}
