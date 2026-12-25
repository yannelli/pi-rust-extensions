//! Session commands: new, attach, ls, send, tail, wait, stop, kill, revive, rename, rm.

use std::io::Read;
use std::process::ExitCode;
use std::time::Duration;

use pi_ext_sdk::style::{Color, fit, truncate};

use super::{Args, Outcome, Paint, prog, session_env};
use crate::attach::{self, End};
use crate::client::Client;
use crate::config::Config;
use crate::paths::Paths;
use crate::proto::{CreateRequest, SessionInfo, State, WorktreeRequest};
use crate::{util, view};

const CLIENT: &str = "pi-daemon-cli";

async fn connect(paths: &Paths) -> Result<Client, String> {
    Client::connect_or_start(paths, CLIENT)
        .await
        .map_err(|err| format!("cannot reach the daemon: {err}"))
}

/// Connects without starting a daemon; `None` when none runs.
async fn connect_running(paths: &Paths) -> Result<Option<Client>, String> {
    match Client::connect(paths, CLIENT).await {
        Ok(client) => Ok(Some(client)),
        Err(err) if crate::ipc::not_running(&err) => Ok(None),
        Err(err) => Err(format!("cannot reach the daemon: {err}")),
    }
}

fn config(paths: &Paths) -> Config {
    let (config, warning) = Config::load(&paths.config);
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }
    config
}

pub async fn new(paths: &Paths, mut args: Args) -> Outcome {
    let name = args.value(&["-n", "--name"])?;
    let cwd = args.value(&["-C", "--cwd"])?;
    let prompt = args.value(&["-p", "--prompt"])?;
    let branch = args.value(&["--branch"])?;
    let worktree = args.flag(&["-w", "--worktree"]) || branch.is_some();
    let detached = args.flag(&["-d", "--detach", "--detached"]);
    let json = args.flag(&["--json"]);
    let read_only = args.flag(&["-r", "--read-only"]);
    let extra = args.positionals()?;
    let mut pi_args = args.rest();
    // `new NAME` and `new -- --model x` are both accepted.
    let name = match (name, extra.as_slice()) {
        (Some(name), []) => Some(name),
        (None, [name]) => Some(name.clone()),
        (None, []) => None,
        _ => {
            return Err(format!(
                "unexpected arguments {extra:?}; pi arguments go after --"
            ));
        }
    };
    let cwd = match cwd {
        Some(dir) => std::fs::canonicalize(&dir).map_err(|err| format!("{dir}: {err}"))?,
        None => std::env::current_dir().map_err(|err| err.to_string())?,
    };
    let (cols, rows) = crate::term::size();
    if pi_args.first().is_some_and(|a| a == "pi") {
        pi_args.remove(0);
    }
    let request = CreateRequest {
        cwd: cwd.to_string_lossy().into_owned(),
        name,
        args: pi_args,
        env: session_env(),
        prompt,
        cols: Some(cols),
        rows: Some(rows),
        worktree: worktree.then_some(WorktreeRequest { branch }),
        ..CreateRequest::default()
    };
    let client = connect(paths).await?;
    let info = client.create(&request).await.map_err(|err| err.message)?;
    drop(client);
    let interactive = crate::term::stdin_is_terminal() && crate::term::stdout_is_terminal();
    if json {
        println!("{}", serde_json::to_string(&info).unwrap_or_default());
        return Ok(ExitCode::SUCCESS);
    }
    if detached || !interactive {
        let paint = Paint::stdout();
        println!(
            "{} {} {}",
            paint.fg(Color::Green, "started"),
            paint.bold(info.label()),
            paint.dim(&format!(
                "({}) · attach: {} a {}",
                info.id,
                prog(),
                info.label()
            ))
        );
        return Ok(ExitCode::SUCCESS);
    }
    attach_loop(paths, info.id, read_only).await
}

pub async fn attach(paths: &Paths, mut args: Args) -> Outcome {
    let read_only = args.flag(&["-r", "--read-only"]);
    let wanted = args.positionals()?;
    let client = connect(paths).await?;
    let target = match wanted.as_slice() {
        [one] => client.get(one).await.map_err(|err| err.message)?,
        [] => {
            let sessions = client.list().await.map_err(|err| err.to_string())?;
            view::default_target(&sessions)
                .cloned()
                .ok_or_else(|| format!("no session is running; start one with `{} new`", prog()))?
        }
        _ => return Err("attach takes one session".into()),
    };
    if !target.state.is_live() && target.state != State::Starting {
        eprintln!(
            "{} is {}; reviving it",
            target.label(),
            target.state.label()
        );
        client
            .revive(&target.id, &session_env())
            .await
            .map_err(|err| err.message)?;
    }
    drop(client);
    attach_loop(paths, target.id, read_only).await
}

/// Attaches, follows switches, and says how to come back.
async fn attach_loop(paths: &Paths, mut target: String, read_only: bool) -> Outcome {
    let config = config(paths);
    let paint = Paint::stdout();
    let mut stdin = crate::term::StdinReader::start();
    loop {
        let (info, end) = attach::run(paths, &config, &target, read_only, &mut stdin)
            .await
            .map_err(|err| err.to_string())?;
        let name = info.label().to_owned();
        match end {
            End::Switch(to) => {
                target = to;
                continue;
            }
            End::Detached => println!("{} {}", paint.dim("detached from"), paint.bold(&name)),
            End::Exited(ref reason) => println!("{} {}", paint.bold(&name), paint.dim(reason)),
            End::Kicked(ref reason) => println!("{} {}", paint.dim("detached:"), reason),
            End::Lost => {
                eprintln!(
                    "lost the connection to the daemon; see {}",
                    paths.log.display()
                );
                return Ok(ExitCode::FAILURE);
            }
        }
        if matches!(end, End::Detached | End::Kicked(_)) {
            println!("{}", paint.dim(&format!("back: {} a {name}", prog())));
        }
        return Ok(ExitCode::SUCCESS);
    }
}

pub async fn list(paths: &Paths, mut args: Args) -> Outcome {
    let json = args.flag(&["--json"]);
    args.positionals()?;
    let Some(client) = connect_running(paths).await? else {
        if json {
            println!("[]");
        } else {
            println!(
                "No daemon is running. Start a session with `{} new`.",
                prog()
            );
        }
        return Ok(ExitCode::SUCCESS);
    };
    let mut sessions = client.list().await.map_err(|err| err.to_string())?;
    view::sort(&mut sessions);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&sessions).unwrap_or_default()
        );
        return Ok(ExitCode::SUCCESS);
    }
    if sessions.is_empty() {
        println!("No sessions. Start one with `{} new`.", prog());
        return Ok(ExitCode::SUCCESS);
    }
    print!("{}", table(&sessions, crate::term::size().0 as usize));
    Ok(ExitCode::SUCCESS)
}

fn table(sessions: &[SessionInfo], width: usize) -> String {
    let paint = Paint::stdout();
    let now = util::now_ms();
    let name_w = sessions
        .iter()
        .map(|s| pi_ext_sdk::style::visible_width(s.label()))
        .max()
        .unwrap_or(4)
        .clamp(4, 24);
    let mut out = String::new();
    out.push_str(&paint.dim(&format!(
        "  {:<6}  {}  {:<11}  {:>4}  {}\n",
        "ID",
        fit("NAME", name_w),
        "STATE",
        "AGE",
        "WHERE · DOING"
    )));
    for info in sessions {
        let glyph = paint.fg(view::state_color(info), view::state_glyph(info, 0));
        let state = paint.fg(
            view::state_color(info),
            &format!("{:<11}", view::state_label(info)),
        );
        let fixed = 2 + 6 + 2 + name_w + 2 + 11 + 2 + 4 + 2;
        let room = width.saturating_sub(fixed).max(10);
        let place = view::place(info);
        let doing = view::activity(info);
        let tail = if doing.is_empty() {
            place
        } else {
            format!("{place} · {doing}")
        };
        let clients = if info.clients.is_empty() {
            String::new()
        } else {
            format!(" ⇄{}", info.clients.len())
        };
        out.push_str(&format!(
            "{glyph} {:<6}  {}  {state}  {:>4}  {}\n",
            info.id,
            paint.bold(&fit(info.label(), name_w)),
            view::age(info, now),
            paint.dim(&truncate(&format!("{tail}{clients}"), room)),
        ));
    }
    out
}

pub async fn send(paths: &Paths, mut args: Args) -> Outcome {
    let mode = if args.flag(&["--steer"]) {
        "steer"
    } else if args.flag(&["--follow-up", "--followup"]) {
        "followUp"
    } else if args.flag(&["--keys"]) {
        "keys"
    } else {
        "auto"
    };
    let wait = args.flag(&["--wait"]);
    let mut words = args.positionals()?;
    words.extend(args.rest());
    if words.is_empty() {
        return Err("send SESSION TEXT".into());
    }
    let session = words.remove(0);
    let mut text = words.join(" ");
    if text == "-" || text.is_empty() {
        text.clear();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|err| err.to_string())?;
    }
    let client = connect(paths).await?;
    let reply = client
        .send(&session, &text, mode)
        .await
        .map_err(|err| err.message)?;
    let via = reply["via"].as_str().unwrap_or("bridge");
    if via == "keys" && mode != "keys" {
        eprintln!("note: pi in this session has no daemon extension, so the text was typed");
    }
    if wait {
        return wait_for(&client, &session, None, true).await;
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn tail(paths: &Paths, mut args: Args) -> Outcome {
    let follow = args.flag(&["-f", "--follow"]);
    let limit = args.number(&["-n", "--lines"])?.unwrap_or(20) as usize;
    let session = args.one("session")?;
    let client = connect(paths).await?;
    let info = client.get(&session).await.map_err(|err| err.message)?;
    let items = client
        .transcript(&info.id, limit)
        .await
        .map_err(|err| err.message)?;
    let paint = Paint::stdout();
    let print = |item: &crate::proto::TranscriptItem| match item.role.as_str() {
        "user" => println!("{} {}", paint.fg(Color::Cyan, "›"), item.text),
        "tool" => println!(
            "{}",
            paint.dim(&format!(
                "  ⚙ {} {}",
                item.tool.as_deref().unwrap_or("tool"),
                item.text
            ))
        ),
        _ => println!("{}\n", item.text),
    };
    for item in &items {
        print(item);
    }
    if !follow {
        return Ok(ExitCode::SUCCESS);
    }
    let mut seen = items;
    let mut events = client
        .subscribe(&["session.updated", "session.exited"])
        .await
        .map_err(|err| err.message)?;
    while let Some(event) = events.recv().await {
        if event.session.as_deref() != Some(info.id.as_str()) {
            continue;
        }
        let latest = client
            .transcript(&info.id, 200)
            .await
            .map_err(|err| err.message)?;
        // New items are those after the longest suffix of `seen` that starts `latest`.
        let start = overlap(&seen, &latest);
        for item in &latest[start..] {
            print(item);
        }
        seen = latest;
        if event.topic == "session.exited" {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The index in `latest` after the items that `seen` already showed.
fn overlap(
    seen: &[crate::proto::TranscriptItem],
    latest: &[crate::proto::TranscriptItem],
) -> usize {
    for take in (1..=seen.len().min(latest.len())).rev() {
        if seen[seen.len() - take..] == latest[..take] {
            return take;
        }
    }
    0
}

pub async fn wait(paths: &Paths, mut args: Args) -> Outcome {
    let timeout = args.number(&["--timeout", "-t"])?;
    let session = args.one("session")?;
    let client = connect(paths).await?;
    wait_for(&client, &session, timeout.map(Duration::from_secs), false).await
}

/// Waits until the session is idle, asks, or ended. Exit 0 when idle or exited, 1 when it failed,
/// 2 at the timeout, 3 when it asks a question. After a prompt (`after_send`), idle counts once the
/// run started, or after a grace period.
async fn wait_for(
    client: &Client,
    session: &str,
    timeout: Option<Duration>,
    after_send: bool,
) -> Outcome {
    let info = client.get(session).await.map_err(|err| err.message)?;
    let id = info.id.clone();
    let mut events = client
        .subscribe(&["session."])
        .await
        .map_err(|err| err.message)?;
    let started = tokio::time::Instant::now();
    let mut worked = !after_send;
    let deadline = timeout.map(|t| started + t);
    let mut poll = tokio::time::interval(Duration::from_millis(500));
    loop {
        let current = client.get(&id).await.map_err(|err| err.message)?;
        worked |= current.state == State::Working || started.elapsed() > Duration::from_secs(3);
        let code = match current.state {
            State::Idle if worked => Some(ExitCode::SUCCESS),
            State::Asking => Some(ExitCode::from(3)),
            State::Exited | State::Stopped => Some(ExitCode::SUCCESS),
            State::Failed | State::Lost => Some(ExitCode::FAILURE),
            _ => None,
        };
        if let Some(code) = code {
            println!("{} {}", current.label(), view::state_label(&current));
            if let Some(text) = current.status.last_text.as_deref() {
                println!("{}", util::first_line(text, 400));
            }
            return Ok(code);
        }
        let sleep = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = events.recv() => {}
            _ = poll.tick() => {}
            _ = sleep => {
                eprintln!("timed out; {} is {}", current.label(), view::state_label(&current));
                return Ok(ExitCode::from(2));
            }
        }
    }
}

pub async fn stop(paths: &Paths, mut args: Args, kill: bool) -> Outcome {
    let sessions = args.positionals()?;
    if sessions.is_empty() {
        return Err(format!("which session? see `{} ls`", prog()));
    }
    let Some(client) = connect_running(paths).await? else {
        return Err("no daemon is running".into());
    };
    let paint = Paint::stdout();
    let mut failed = false;
    for session in sessions {
        let result = if kill {
            client.kill(&session).await
        } else {
            client.stop(&session).await
        };
        match result {
            Ok(info) => println!(
                "{} {}",
                paint.bold(info.label()),
                paint.dim(view::state_label(&info))
            ),
            Err(err) => {
                failed = true;
                eprintln!("{session}: {}", err.message);
            }
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

pub async fn revive(paths: &Paths, mut args: Args) -> Outcome {
    let detached = args.flag(&["-d", "--detach", "--detached"]);
    let read_only = args.flag(&["-r", "--read-only"]);
    let session = args.one("session")?;
    let client = connect(paths).await?;
    let info = client
        .revive(&session, &session_env())
        .await
        .map_err(|err| err.message)?;
    drop(client);
    if detached || !crate::term::stdin_is_terminal() {
        println!("revived {}", info.label());
        return Ok(ExitCode::SUCCESS);
    }
    attach_loop(paths, info.id, read_only).await
}

pub async fn rename(paths: &Paths, mut args: Args) -> Outcome {
    let words = args.positionals()?;
    let [session, name] = words.as_slice() else {
        return Err("rename SESSION NAME".into());
    };
    let client = connect(paths).await?;
    let info = client
        .rename(session, name)
        .await
        .map_err(|err| err.message)?;
    println!("{} is now {}", info.id, info.name);
    Ok(ExitCode::SUCCESS)
}

pub async fn remove(paths: &Paths, mut args: Args) -> Outcome {
    let force = args.flag(&["-f", "--force"]);
    let sessions = args.positionals()?;
    if sessions.is_empty() {
        return Err(format!("which session? see `{} ls`", prog()));
    }
    let Some(client) = connect_running(paths).await? else {
        return Err("no daemon is running".into());
    };
    let mut failed = false;
    for session in sessions {
        let params = serde_json::json!({ "id": session, "force": force });
        if let Err(err) = client
            .call_value(crate::proto::methods::REMOVE, params)
            .await
        {
            failed = true;
            eprintln!("{session}: {}", err.message);
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}
