use super::{program_for, start_args, strip_session_flags};
use crate::proto::{CreateRequest, Kind, SessionInfo};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn session(kind: Kind, args: &[&str]) -> SessionInfo {
    SessionInfo {
        kind,
        args: strings(args),
        pi_session_id: Some("id-1".into()),
        ..SessionInfo::default()
    }
}

#[test]
fn the_first_start_opens_a_new_session_id_and_types_the_prompt() {
    let info = session(Kind::Pty, &["--model", "m"]);
    assert_eq!(
        start_args(&info, Some("fix it"), true),
        strings(&["--session-id", "id-1", "--model", "m", "--", "fix it"])
    );
    let rpc = session(Kind::Rpc, &[]);
    assert_eq!(
        start_args(&rpc, Some("ignored"), true),
        strings(&["--mode", "rpc", "--session-id", "id-1"])
    );
}

#[test]
fn the_first_start_keeps_a_session_flag_of_the_user() {
    let mut info = session(Kind::Acp, &["--session", "/s.jsonl"]);
    info.pi_session_id = None;
    assert_eq!(
        start_args(&info, None, true),
        strings(&["--mode", "acp", "--session", "/s.jsonl"])
    );
}

#[test]
fn a_revive_opens_the_reported_file_or_the_session_id() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let path = file.path().to_string_lossy().into_owned();
    let mut info = session(Kind::Pty, &["--continue", "--session-id=old", "-e", "x"]);
    info.pi_session_file = Some(path.clone());
    assert_eq!(
        start_args(&info, Some("go on"), false),
        strings(&["--session", &path, "-e", "x", "--", "go on"])
    );
    // pi reads an argument that starts with @ as a file.
    let args = start_args(&info, Some("@src explain"), false);
    assert_eq!(args.last().unwrap(), " @src explain");
    info.pi_session_file = Some("/does/not/exist.jsonl".into());
    assert_eq!(
        start_args(&info, None, false),
        strings(&["--session-id", "id-1", "-e", "x"])
    );
    info.pi_session_id = None;
    assert_eq!(start_args(&info, None, false), info.args);
}

#[test]
fn no_session_stays_without_a_session() {
    let info = session(Kind::Pty, &["--no-session"]);
    assert_eq!(start_args(&info, None, true), strings(&["--no-session"]));
    assert_eq!(start_args(&info, None, false), strings(&["--no-session"]));
}

#[test]
fn stripping_session_flags_keeps_everything_after_the_separator() {
    let args = strings(&[
        "--session",
        "a",
        "--fork",
        "b",
        "-c",
        "--resume",
        "--model",
        "m",
        "--",
        "--session",
        "x",
    ]);
    assert_eq!(
        strip_session_flags(&args),
        strings(&["--model", "m", "--", "--session", "x"])
    );
}

#[test]
fn the_program_comes_from_the_request_the_setting_or_pi_bin() {
    let mut request = CreateRequest::default();
    assert_eq!(program_for(&request, None), "pi");
    request.env.insert("PI_BIN".into(), "/env/pi".into());
    assert_eq!(program_for(&request, None), "/env/pi");
    assert_eq!(program_for(&request, Some("/setting/pi")), "/setting/pi");
    request.program = Some("/request/pi".into());
    assert_eq!(program_for(&request, Some("/setting/pi")), "/request/pi");
}

#[cfg(unix)]
#[test]
fn programs_resolve_in_the_session_path() {
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;

    use super::resolve_program;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-pi");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = BTreeMap::from([("PATH".to_owned(), dir.path().to_string_lossy().into_owned())]);
    assert_eq!(
        resolve_program("fake-pi", &env).unwrap(),
        bin.to_string_lossy()
    );
    let missing = resolve_program("not-there", &env).unwrap_err();
    assert!(missing.contains("not on PATH"), "{missing}");
    assert!(
        resolve_program("/no/such/pi", &env)
            .unwrap_err()
            .contains("does not exist")
    );
}
