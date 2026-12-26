//! `pi --mode rpc|acp --daemon[=NAME]`: pi in RPC or ACP mode, run by the daemon, on this
//! process's stdin and stdout. Paseo or an editor starts it in place of `pi --mode rpc|acp`, and pi
//! keeps working when that connection drops. With a name, the next start with that name reconnects
//! to the same pi; without one, a start with `--session` or `--session-id` reconnects to the pi
//! that runs that conversation, as when Paseo stops pi and resumes its session.
//!
//! Output that pi writes while no connection is attached is dropped: replayed responses could
//! answer a new client's requests with the same ids. A client that reconnects asks pi for the
//! state instead (`get_state` and `get_messages` in RPC mode, `session/load` in ACP mode).

use std::io::{Read, Write};
use std::process::ExitCode;

use tokio::sync::mpsc;

use crate::cli::{Args, Outcome, pi_program, session_env};
use crate::client::{self, Client};
use crate::config::Config;
use crate::paths::Paths;
use crate::proto::{AttachRequest, Control, CreateRequest, Kind, SessionInfo, frame};

const CLIENT: &str = "proxy";
const CHUNK: usize = 64 * 1024;

/// pi gives `--daemon[=NAME]`, its options, and the messages after `--`.
pub async fn run(paths: &Paths, mut args: Args) -> Outcome {
    let name = args
        .optional_value("--daemon")
        .flatten()
        .or_else(|| std::env::var("PI_DAEMON_NAME").ok())
        .filter(|name| !name.trim().is_empty());
    let mut pi_args = args.options();
    let kind = take_mode(&mut pi_args)?;
    let messages = args.rest();
    if !messages.is_empty() {
        pi_args.push("--".into());
        pi_args.extend(messages);
    }
    let client = Client::connect_or_start(paths, CLIENT)
        .await
        .map_err(|err| format!("cannot reach the daemon: {err}"))?;
    let program = pi_program(&Config::load(&paths.config).0);
    let new = |name| create(&client, name, kind, pi_args.clone(), program.clone());
    let info = match name {
        Some(name) => match reconnect(&client, &name, kind).await? {
            Some(info) => info,
            None => new(Some(name)).await?,
        },
        None => match same_conversation(&client, kind, &pi_args).await? {
            Some(info) => info,
            None => new(None).await?,
        },
    };
    drop(client);
    pipe(paths, &info).await
}

/// The session kind from pi's `--mode`, which the daemon passes to pi itself.
fn take_mode(args: &mut Vec<String>) -> Result<Kind, String> {
    let needs = || {
        "--daemon needs --mode rpc or --mode acp; --bg \"TASK\" starts a background agent"
            .to_owned()
    };
    let mut end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut kind = None;
    let mut i = 0;
    while i < end {
        let (mode, width) = if args[i] == "--mode" {
            (args.get(i + 1).filter(|_| i + 1 < end).cloned(), 2)
        } else if let Some(mode) = args[i].strip_prefix("--mode=") {
            (Some(mode.to_owned()), 1)
        } else {
            i += 1;
            continue;
        };
        kind = Some(match mode.as_deref() {
            Some("rpc") => Kind::Rpc,
            Some("acp") => Kind::Acp,
            _ => return Err(needs()),
        });
        args.drain(i..i + width);
        end -= width;
    }
    kind.ok_or_else(needs)
}

/// The session of this name, started again when it ended; `None` when there is none.
async fn reconnect(client: &Client, name: &str, kind: Kind) -> Result<Option<SessionInfo>, String> {
    let sessions = client.list().await.map_err(|err| err.to_string())?;
    let Some(found) = sessions.into_iter().find(|s| s.name == name) else {
        return Ok(None);
    };
    if found.kind != kind {
        return Err(format!(
            "{name} runs pi in {} mode, not {}; choose another --daemon=NAME",
            mode_name(found.kind),
            mode_name(kind)
        ));
    }
    if found.state.is_live() {
        return Ok(Some(found));
    }
    let revived = client.revive(&found.id, &session_env()).await;
    revived.map(Some).map_err(|err| err.message)
}

/// A live session of `kind` that runs the conversation that `--session` or `--session-id` in
/// `args` names. Two pi processes must not write one session file.
async fn same_conversation(
    client: &Client,
    kind: Kind,
    args: &[String],
) -> Result<Option<SessionInfo>, String> {
    let Some(wanted) = session_arg(args) else {
        return Ok(None);
    };
    let wanted_path = std::fs::canonicalize(&wanted).ok();
    let same_file = |file: &str| {
        file == wanted
            || wanted_path
                .as_ref()
                .is_some_and(|path| std::fs::canonicalize(file).ok().as_ref() == Some(path))
    };
    let sessions = client.list().await.map_err(|err| err.to_string())?;
    Ok(sessions.into_iter().find(|s| {
        s.kind == kind
            && s.state.is_live()
            && (s.pi_session_id.as_deref() == Some(wanted.as_str())
                || s.pi_session_file.as_deref().is_some_and(same_file)
                || session_arg(&s.args).is_some_and(|arg| same_file(&arg)))
    }))
}

/// The value of `--session` or `--session-id` before any `--`.
fn session_arg(args: &[String]) -> Option<String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let args = &args[..end];
    for (i, arg) in args.iter().enumerate() {
        for flag in ["--session", "--session-id"] {
            if arg == flag {
                return args.get(i + 1).cloned();
            }
            if let Some(value) = arg
                .strip_prefix(flag)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// A new session. Without a name it is transient: it stops once this connection closed and pi
/// finished its run, so each editor start does not leave a pi behind.
async fn create(
    client: &Client,
    name: Option<String>,
    kind: Kind,
    args: Vec<String>,
    program: Option<String>,
) -> Result<SessionInfo, String> {
    let cwd = std::env::current_dir().map_err(|err| err.to_string())?;
    let request = CreateRequest {
        cwd: cwd.to_string_lossy().into_owned(),
        transient: name.is_none(),
        name,
        program,
        args,
        env: session_env(),
        kind,
        ..CreateRequest::default()
    };
    client.create(&request).await.map_err(|err| err.message)
}

fn mode_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Pty => "terminal",
        Kind::Rpc => "rpc",
        Kind::Acp => "acp",
    }
}

/// Copies stdin to pi and pi's output to stdout until either side ends.
async fn pipe(paths: &Paths, info: &SessionInfo) -> Outcome {
    let request = AttachRequest {
        session: info.id.clone(),
        cols: 80,
        rows: 24,
        read_only: false,
    };
    let stream = client::attach(paths, request, CLIENT)
        .await
        .map_err(|err| format!("cannot connect to {}: {err}", info.label()))?;
    let mut reader = frame::Reader::new(stream.reader);
    let mut writer = stream.writer;
    let mut input = stdin_chunks().map_err(|err| format!("cannot read stdin: {err}"))?;
    let (output, output_thread) =
        stdout_writer().map_err(|err| format!("cannot write stdout: {err}"))?;
    let lost = || Err("lost the connection to the daemon".to_owned());
    let result = loop {
        tokio::select! {
            chunk = input.recv() => match chunk {
                Some(bytes) => {
                    if frame::write(&mut writer, frame::INPUT, &bytes).await.is_err() {
                        break lost();
                    }
                }
                None => {
                    // The client closed its end. pi keeps running in the daemon.
                    let payload = serde_json::to_vec(&Control::Detach).unwrap_or_default();
                    let _ = frame::write(&mut writer, frame::CONTROL, &payload).await;
                    break Ok(ExitCode::SUCCESS);
                }
            },
            frame = reader.next() => match frame {
                Ok(Some((frame::OUTPUT, data))) => {
                    if output.send(data).await.is_err() {
                        // stdout closed: the client is gone.
                        break Ok(ExitCode::SUCCESS);
                    }
                }
                Ok(Some((frame::CONTROL, payload))) => match serde_json::from_slice(&payload) {
                    Ok(Control::Exited { code, reason }) => {
                        eprintln!("pi daemon: {} {reason}", info.label());
                        break Ok(code.map_or(ExitCode::FAILURE, |code| {
                            ExitCode::from(code.clamp(0, 255) as u8)
                        }));
                    }
                    Ok(Control::Detached { reason }) => {
                        eprintln!("pi daemon: {reason}");
                        break Ok(ExitCode::FAILURE);
                    }
                    _ => {}
                },
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break lost(),
            },
        }
    };
    // Everything pi wrote before the end reaches stdout before this process exits.
    drop(output);
    let _ = output_thread.join();
    result
}

/// stdin in chunks, read on its own thread. The channel closes at the end of stdin.
fn stdin_chunks() -> std::io::Result<mpsc::Receiver<Vec<u8>>> {
    let (tx, rx) = mpsc::channel(16);
    std::thread::Builder::new()
        .name("proxy-stdin".into())
        .spawn(move || {
            let mut stdin = std::io::stdin().lock();
            let mut buf = vec![0u8; CHUNK];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.blocking_send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        eprintln!("pi daemon: reading stdin: {err}");
                        break;
                    }
                }
            }
        })?;
    Ok(rx)
}

/// Writes pi's output on its own thread, so a client that is slow to read cannot keep its own
/// requests from reaching pi.
fn stdout_writer() -> std::io::Result<(mpsc::Sender<Vec<u8>>, std::thread::JoinHandle<()>)> {
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(16);
    let handle = std::thread::Builder::new()
        .name("proxy-stdout".into())
        .spawn(move || {
            let mut stdout = std::io::stdout().lock();
            while let Some(bytes) = rx.blocking_recv() {
                if stdout
                    .write_all(&bytes)
                    .and_then(|()| stdout.flush())
                    .is_err()
                {
                    break;
                }
            }
        })?;
    Ok((tx, handle))
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod tests;
