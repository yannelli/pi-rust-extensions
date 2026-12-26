//! `pi agents` and its commands.

use std::io::Read;
use std::process::ExitCode;
use std::time::Duration;

use pi_ext_sdk::style::{Color, fit, truncate, visible_width};

use super::{Args, Outcome, Paint, agents_hint, pi_program, session_env, started_by_pi};
use crate::client::Client;
use crate::config::Config;
use crate::control::{connect_or_start as connect, running};
use crate::paths::Paths;
use crate::proto::{CreateRequest, Kind, SessionInfo, State, WorktreeRequest, methods as m};
use crate::tui::terminal::{self, Start};
use crate::{util, view};

/// `pi agents`: the agents view. `--cwd DIR` shows the agents of a directory.
pub async fn view(paths: Paths, mut args: Args) -> Outcome {
    let cwd = args.value(&["--cwd", "-C"])?;
    args.positionals()?;
    let cwd = match cwd {
        Some(dir) => {
            let dir = util::canonical(&dir).map_err(|err| format!("{dir}: {err}"))?;
            Some(dir.to_string_lossy().into_owned())
        }
        None => None,
    };
    let start = Start {
        find: cwd.clone(),
        cwd,
        ..Start::default()
    };
    Ok(terminal::agents(paths, start).await)
}

/// The daemon starts the conversation `id` of the pi that this program replaced.
async fn release(paths: &Paths, id: &str) -> Result<SessionInfo, String> {
    let client = connect(paths).await?;
    let params = serde_json::json!({ "id": id });
    let released = client.call_value(m::RELEASED, params).await;
    released.map_err(|err| err.message)?;
    client.get(id).await.map_err(|err| err.message)
}

/// Opens an agent on the terminal of a pi whose conversation moved to `--moved ID`. Leaving the
/// agent shows the view.
pub async fn open(paths: Paths, mut args: Args) -> Outcome {
    if let Some(moved) = args.value(&["--moved"])? {
        release(&paths, &moved).await?;
    }
    let start = Start {
        open: Some(args.one("agent")?),
        view_after: true,
        ..Start::default()
    };
    Ok(terminal::agents(paths, start).await)
}

/// What the terminal shows after `/background`.
pub async fn moved(paths: &Paths, mut args: Args) -> Outcome {
    let info = release(paths, &args.one("agent")?).await?;
    announce(info.label(), "runs in the background");
    Ok(ExitCode::SUCCESS)
}

fn announce(name: &str, what: &str) {
    let paint = Paint::stdout();
    say!("{} {what}", paint.bold(name));
    let commands = [
        (agents_hint(""), "show all agents"),
        (agents_hint(&format!("attach {name}")), "open it here"),
        (
            agents_hint(&format!("logs {name}")),
            "read the conversation",
        ),
        (agents_hint(&format!("stop {name}")), "stop it"),
    ];
    let widest = commands.iter().map(|(command, _)| visible_width(command));
    let width = widest.max().unwrap_or(0);
    for (command, help) in commands {
        say!("  {}  {}", fit(&command, width), paint.dim(help));
    }
}

fn config(paths: &Paths) -> Config {
    let (config, warning) = Config::load(&paths.config);
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }
    config
}

struct New {
    name: Option<String>,
    cwd: Option<String>,
    prompt: String,
    args: Vec<String>,
    worktree: Option<WorktreeRequest>,
}

async fn create(paths: &Paths, new: New) -> Result<SessionInfo, String> {
    let cwd = match new.cwd {
        Some(dir) => util::canonical(&dir).map_err(|err| format!("{dir}: {err}"))?,
        None => std::env::current_dir().map_err(|err| err.to_string())?,
    };
    let (cols, rows) = crate::term::size();
    let request = CreateRequest {
        cwd: cwd.to_string_lossy().into_owned(),
        name: new.name.or_else(|| view::name_for(&new.prompt)),
        program: pi_program(&config(paths)),
        args: new.args,
        env: session_env(),
        prompt: Some(new.prompt).filter(|p| !p.is_empty()),
        cols: Some(cols),
        rows: Some(rows),
        worktree: new.worktree,
        ..CreateRequest::default()
    };
    let client = connect(paths).await?;
    client.create(&request).await.map_err(|err| err.message)
}

pub async fn new(paths: &Paths, mut args: Args) -> Outcome {
    let name = args.value(&["-n", "--name"])?;
    let cwd = args.value(&["-C", "--cwd"])?;
    let worktree = args
        .optional_value("--worktree")
        .map(|branch| WorktreeRequest { branch });
    let detached = args.flag(&["-d", "--detach"]);
    let json = args.flag(&["--json"]);
    let prompt = args.positionals()?.join(" ");
    let new = New {
        name,
        cwd,
        prompt,
        args: args.rest(),
        worktree,
    };
    let info = create(paths, new).await?;
    if json {
        say!("{}", serde_json::to_string(&info).unwrap_or_default());
        return Ok(ExitCode::SUCCESS);
    }
    let interactive = crate::term::stdin_is_terminal() && crate::term::stdout_is_terminal();
    if detached || !interactive {
        announce(info.label(), "started");
        return Ok(ExitCode::SUCCESS);
    }
    let start = Start {
        open: Some(info.id),
        ..Start::default()
    };
    Ok(terminal::agents(paths.clone(), start).await)
}

/// `pi --bg "TASK"`: pi gives its options, then the messages after `--`.
pub async fn background(paths: &Paths, mut args: Args) -> Outcome {
    let name = args.optional_value("--bg").flatten();
    let prompt = args.rest().join(" ");
    if prompt.is_empty() {
        return Err("--bg needs a task: pi --bg \"fix the failing test\"".into());
    }
    let new = New {
        name,
        cwd: None,
        prompt,
        args: args.options(),
        worktree: None,
    };
    let info = create(paths, new).await?;
    announce(info.label(), "started in the background");
    Ok(ExitCode::SUCCESS)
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
                .ok_or_else(|| format!("no agent runs; `{}` starts one", agents_hint("new")))?
        }
        _ => return Err("attach takes one agent".into()),
    };
    if target.kind != Kind::Pty {
        return Err(format!(
            "{} belongs to an editor or Paseo and has no terminal; see `{}`",
            target.label(),
            agents_hint(&format!("logs {}", target.label()))
        ));
    }
    if !target.state.is_live() {
        client
            .revive(&target.id, &session_env())
            .await
            .map_err(|err| err.message)?;
    }
    drop(client);
    let start = Start {
        open: Some(target.id),
        read_only,
        ..Start::default()
    };
    Ok(terminal::agents(paths.clone(), start).await)
}

pub async fn list(paths: &Paths, mut args: Args) -> Outcome {
    let json = args.flag(&["--json"]);
    let cwd = args.value(&["--cwd", "-C"])?;
    args.positionals()?;
    let mut sessions = match running(paths).await? {
        Some(client) => client.list().await.map_err(|err| err.to_string())?,
        None => crate::saved::read(&paths.registry)?,
    };
    if let Some(dir) = cwd {
        let dir = util::canonical(&dir).map_err(|err| format!("{dir}: {err}"))?;
        sessions.retain(|s| std::path::Path::new(&s.cwd).starts_with(&dir));
    }
    view::sort(&mut sessions);
    if json {
        say!(
            "{}",
            serde_json::to_string_pretty(&sessions).unwrap_or_default()
        );
    } else if sessions.is_empty() {
        let start = if started_by_pi() {
            "pi --bg \"TASK\"".to_owned()
        } else {
            agents_hint("new TASK")
        };
        say!("No agents. `{start}` starts one.");
    } else {
        say!(
            "{}",
            table(&sessions, crate::term::size().0 as usize).trim_end()
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn table(sessions: &[SessionInfo], width: usize) -> String {
    let paint = Paint::stdout();
    let now = util::now_ms();
    let name_w = sessions
        .iter()
        .map(|s| visible_width(s.label()))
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
        return Err("send AGENT TEXT".into());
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
        .send_or_start(&session, &text, mode, &session_env())
        .await
        .map_err(|err| err.message)?;
    let via = reply["via"].as_str().unwrap_or("bridge");
    if via == "keys" && mode != "keys" {
        eprintln!("note: the pi of this agent has no daemon extension, so the text was typed");
    }
    if wait {
        return wait_for(&client, &session, None, true).await;
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn logs(paths: &Paths, mut args: Args) -> Outcome {
    let follow = args.flag(&["-f", "--follow"]);
    let limit = args.number(&["-n"])?.unwrap_or(20) as usize;
    let session = args.one("agent")?;
    let client = connect(paths).await?;
    let info = client.get(&session).await.map_err(|err| err.message)?;
    let items = client
        .transcript(&info.id, limit)
        .await
        .map_err(|err| err.message)?;
    let paint = Paint::stdout();
    let print = |item: &crate::proto::TranscriptItem| match item.role.as_str() {
        "user" => say!("{} {}", paint.fg(Color::Cyan, "›"), item.text),
        "tool" => say!(
            "{}",
            paint.dim(&format!(
                "  ⚙ {} {}",
                item.tool.as_deref().unwrap_or("tool"),
                item.text
            ))
        ),
        _ => say!("{}\n", item.text),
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
    let session = args.one("agent")?;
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
            say!("{} {}", current.label(), view::state_label(&current));
            if let Some(text) = current.status.last_text.as_deref() {
                say!("{}", util::first_line(text, 400));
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

/// The agents named on the command line, and a connection to a running daemon.
async fn named(paths: &Paths, args: &mut Args) -> Result<(Client, Vec<String>), String> {
    let agents = args.positionals()?;
    if agents.is_empty() {
        return Err(format!("which agent? see `{}`", agents_hint("ls")));
    }
    let client = running(paths).await?.ok_or("no agent runs")?;
    Ok((client, agents))
}

/// Prints each result and gives the exit code of all.
fn results(done: Vec<(String, Result<String, String>)>) -> Outcome {
    let mut code = ExitCode::SUCCESS;
    for (agent, result) in done {
        match result {
            Ok(text) => say!("{} {text}", Paint::stdout().bold(&agent)),
            Err(err) => {
                eprintln!("{agent}: {err}");
                code = ExitCode::FAILURE;
            }
        }
    }
    Ok(code)
}

pub async fn stop(paths: &Paths, mut args: Args) -> Outcome {
    let now = args.flag(&["--now"]);
    let (client, agents) = named(paths, &mut args).await?;
    let mut done = Vec::new();
    for agent in agents {
        let result = if now {
            client.kill(&agent).await
        } else {
            client.stop(&agent).await
        };
        done.push(match result {
            Ok(info) => (
                info.label().to_owned(),
                Ok(view::state_label(&info).to_owned()),
            ),
            Err(err) => (agent, Err(err.message)),
        });
    }
    results(done)
}

/// Starts agents again with their conversations; running ones stop first. `--all` takes the
/// running ones, for example after an update of pi.
pub async fn respawn(paths: &Paths, mut args: Args) -> Outcome {
    let (client, agents) = if args.flag(&["--all"]) {
        args.positionals()?;
        let Some(client) = running(paths).await? else {
            say!("No agent runs.");
            return Ok(ExitCode::SUCCESS);
        };
        let sessions = client.list().await.map_err(|err| err.to_string())?;
        let live = sessions.into_iter().filter(|s| s.state.is_live());
        (client, live.map(|s| s.id).collect())
    } else {
        let agents = args.positionals()?;
        if agents.is_empty() {
            return Err("respawn AGENT... or --all".into());
        }
        (connect(paths).await?, agents)
    };
    let env = session_env();
    let mut done = Vec::new();
    for agent in agents {
        let result = async {
            let info = client.get(&agent).await?;
            if info.state.is_live() {
                client.stop(&info.id).await?;
            }
            client.revive(&info.id, &env).await
        };
        done.push(match result.await {
            Ok(info) => (info.label().to_owned(), Ok("runs again".to_owned())),
            Err(err) => (agent, Err(err.message)),
        });
    }
    results(done)
}

pub async fn pin(paths: &Paths, mut args: Args, pinned: bool) -> Outcome {
    let (client, agents) = named(paths, &mut args).await?;
    let mut done = Vec::new();
    for agent in agents {
        let params = serde_json::json!({ "id": agent, "pinned": pinned });
        done.push(match client.call::<SessionInfo>(m::PIN, params).await {
            Ok(info) => {
                let text = if pinned { "is pinned" } else { "is not pinned" };
                (info.label().to_owned(), Ok(text.to_owned()))
            }
            Err(err) => (agent, Err(err.message)),
        });
    }
    results(done)
}

pub async fn rename(paths: &Paths, mut args: Args) -> Outcome {
    let words = args.positionals()?;
    let [session, name] = words.as_slice() else {
        return Err("rename AGENT NAME".into());
    };
    let client = connect(paths).await?;
    let info = client
        .rename(session, name)
        .await
        .map_err(|err| err.message)?;
    say!("{} is now {}", info.id, info.name);
    Ok(ExitCode::SUCCESS)
}

pub async fn remove(paths: &Paths, mut args: Args) -> Outcome {
    let force = args.flag(&["-f", "--force"]);
    let (client, agents) = named(paths, &mut args).await?;
    let mut done = Vec::new();
    for agent in agents {
        let params = serde_json::json!({ "id": agent, "force": force });
        let result = client.call_value(m::REMOVE, params).await;
        let result = result
            .map(|_| "removed".to_owned())
            .map_err(|err| err.message);
        done.push((agent, result));
    }
    results(done)
}
