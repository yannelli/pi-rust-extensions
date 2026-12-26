//! `pi daemon` and its commands.

use std::io::{Read, Seek, SeekFrom, Write};
use std::process::ExitCode;
use std::time::Duration;

use pi_ext_sdk::style::Color;
use serde_json::{Value, json};

use super::{Args, Outcome, Paint, daemon_hint, service_pi, started_by_pi};
use crate::config::Config;
use crate::control::{self, running};
use crate::launcher::{self, ServiceState};
use crate::paths::Paths;
use crate::util;

pub fn serve(mut args: Args) -> ExitCode {
    let launched_by = match args.value(&["--launched-by"]) {
        Ok(value) => value.unwrap_or_else(|| "foreground".into()),
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };
    #[cfg(unix)]
    if launched_by == "detach" {
        // No controlling terminal: closing the terminal that started the daemon sends it nothing.
        let _ = rustix::process::setsid();
    }
    let exe = if cfg!(target_os = "linux") {
        // Still runs this binary after an update removed its file.
        std::path::PathBuf::from("/proc/self/exe")
    } else {
        match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                eprintln!("pi daemon: {err}");
                return ExitCode::FAILURE;
            }
        }
    };
    crate::server::run(crate::server::Options {
        paths: Paths::from_env(),
        launched_by,
        trampoline: crate::pty::Trampoline {
            exe,
            args: vec![crate::NAME.into()],
        },
    })
}

pub async fn status(paths: &Paths, mut args: Args) -> Outcome {
    let json = args.flag(&["--json"]);
    args.positionals()?;
    let paint = Paint::stdout();
    let Some(client) = running(paths).await? else {
        if json {
            say!("{}", json!({ "running": false }));
        } else {
            let (config, _) = Config::load(&paths.config);
            say!(
                "The daemon is not running. The next agent starts it ({}).",
                launcher::method(paths, &config).label()
            );
        }
        return Ok(ExitCode::SUCCESS);
    };
    let info = client.info().await.map_err(|err| err.message)?;
    if json {
        let mut value = serde_json::to_value(&info).unwrap_or_default();
        value["running"] = json!(true);
        say!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
        return Ok(ExitCode::SUCCESS);
    }
    let up = util::fmt_duration(util::now_ms().saturating_sub(info.started_at));
    let memory = info.memory_bytes.map(util::fmt_bytes).unwrap_or_default();
    say!(
        "{} {} · up {up} · pid {}{}",
        paint.bold("pi daemon"),
        info.version,
        info.pid,
        if memory.is_empty() {
            String::new()
        } else {
            format!(" · {memory}")
        }
    );
    let row = |key: &str, value: String| say!("  {}  {value}", paint.dim(&format!("{key:<9}")));
    // `clients` counts this connection too.
    let others = info.clients.saturating_sub(1);
    row(
        "agents",
        format!(
            "{} ({} running) · {others} other clients",
            info.sessions, info.live
        ),
    );
    row(
        "started",
        match info.launched_by.as_str() {
            "systemd" => "systemd-run --user".into(),
            "service" => "login service".into(),
            "detach" => "detached process".into(),
            other => other.to_owned(),
        },
    );
    row("socket", util::tilde(&info.endpoint));
    row("config", util::tilde(&info.config_path));
    row("log", util::tilde(&paths.log.to_string_lossy()));
    if info.idle_exit_minutes > 0 && info.launched_by != "service" {
        row(
            "idle exit",
            format!("after {} min without agents", info.idle_exit_minutes),
        );
    }
    if let Some(warning) = info.config_warning {
        say!("  {} {warning}", paint.fg(Color::Yellow, "warning"));
    }
    if info.version != crate::VERSION {
        say!(
            "  {} the daemon runs {}, this command {}; `{}` updates it",
            paint.fg(Color::Yellow, "note"),
            info.version,
            crate::VERSION,
            daemon_hint("restart")
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn doctor(paths: &Paths, mut args: Args) -> Outcome {
    args.positionals()?;
    let paint = Paint::stdout();
    let mut problems = 0;
    let mut check = |level: u8, title: &str, detail: String| {
        let mark = match level {
            0 => paint.fg(Color::Green, "✓"),
            1 => paint.fg(Color::Yellow, "!"),
            _ => {
                problems += 1;
                paint.fg(Color::Red, "✗")
            }
        };
        if detail.is_empty() {
            say!("{mark} {title}");
        } else {
            say!("{mark} {title}\n    {}", paint.dim(&detail));
        }
    };

    let (config, warning) = Config::load(&paths.config);
    match warning {
        Some(warning) => check(2, "settings are invalid; the defaults apply", warning),
        None => check(0, "settings", util::tilde(&paths.config.to_string_lossy())),
    }

    match running(paths).await {
        Ok(Some(client)) => {
            let info = client.info().await.map_err(|err| err.message)?;
            if info.version == crate::VERSION {
                check(
                    0,
                    &format!("daemon {} runs (pid {})", info.version, info.pid),
                    String::new(),
                );
            } else {
                check(
                    1,
                    &format!(
                        "daemon {} runs; this command is {}",
                        info.version,
                        crate::VERSION
                    ),
                    format!(
                        "`{}` moves the agents to the new version",
                        daemon_hint("restart")
                    ),
                );
            }
            let sessions = client.list().await.map_err(|err| err.to_string())?;
            let silent: Vec<&str> = sessions
                .iter()
                .filter(|s| {
                    s.state.is_live()
                        && !s.bridge
                        && util::now_ms().saturating_sub(s.started_at.unwrap_or(0)) > 15_000
                })
                .map(|s| s.label())
                .collect();
            if !silent.is_empty() {
                check(
                    1,
                    &format!("{} running agent(s) report no status", silent.len()),
                    format!(
                        "{}: enable the daemon extension in pi for status, prompts, and notices",
                        silent.join(", ")
                    ),
                );
            }
        }
        Ok(None) => check(
            0,
            "the daemon is not running",
            format!(
                "the next agent starts it ({})",
                launcher::method(paths, &config).label()
            ),
        ),
        Err(err) => check(2, "the daemon does not answer", err),
    }

    let pi = config
        .pi_bin
        .clone()
        .or_else(|| std::env::var("PI_BIN").ok().filter(|p| !p.is_empty()))
        .unwrap_or_else(|| "pi".into());
    let found = if std::path::Path::new(&pi).is_absolute() {
        Some(std::path::PathBuf::from(&pi)).filter(|p| p.is_file())
    } else {
        launcher::find_on_path(&pi).or_else(|| launcher::find_on_path(&format!("{pi}.exe")))
    };
    match found {
        Some(path) => {
            let version = std::process::Command::new(&path)
                .arg("--version")
                .stdin(std::process::Stdio::null())
                .output()
                .ok()
                .map(|o| util::first_line(&String::from_utf8_lossy(&o.stdout), 60))
                .unwrap_or_default();
            check(
                0,
                &format!("pi: {}", util::tilde(&path.to_string_lossy())),
                version,
            );
        }
        None => check(
            2,
            &format!("{pi} is not on PATH"),
            "set piBin in the settings or PI_BIN".into(),
        ),
    }

    let method = launcher::method(paths, &config);
    let service = launcher::service_state(paths);
    if cfg!(target_os = "linux") {
        let linger = launcher::linger_enabled();
        let kill = launcher::kill_user_processes();
        match (linger, kill, method) {
            (Some(true), _, _) => check(0, "linger is on: agents survive logout", String::new()),
            (Some(false), Some(true), _) => check(
                2,
                "logind ends all your processes at logout, agents included",
                "run `loginctl enable-linger` to keep agents running after you log out".into(),
            ),
            (Some(false), _, launcher::Method::Detach) => check(
                0,
                "agents survive SSH drops and terminal closes",
                format!(
                    "they end at reboot; `loginctl enable-linger` and `{}` start the daemon at boot",
                    daemon_hint("install")
                ),
            ),
            (Some(false), _, _) => check(
                1,
                "linger is off: systemd stops the daemon at your last logout",
                "run `loginctl enable-linger`, or set \"launcher\": \"detach\"".into(),
            ),
            (None, _, _) => check(
                0,
                "no systemd: the daemon runs as a detached process",
                String::new(),
            ),
        }
    }
    match service {
        ServiceState::Installed => check(0, "the login service is installed", String::new()),
        ServiceState::NotInstalled => check(
            0,
            &format!("the daemon starts on demand ({})", method.label()),
            format!("`{}` starts it at login", daemon_hint("install")),
        ),
    }

    if started_by_pi() {
        check(0, "`pi agents` and `pi daemon` work", String::new());
    } else {
        check(
            1,
            "this command was not started by pi",
            "`pi agents` needs a pi that runs extension commands; `pi update` gets it".into(),
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match std::fs::metadata(&paths.dir) {
            Ok(meta) if meta.mode() & 0o077 != 0 => check(
                2,
                "the state directory is open to other users",
                util::tilde(&paths.dir.to_string_lossy()),
            ),
            Ok(_) => check(
                0,
                "the state directory is private",
                util::tilde(&paths.dir.to_string_lossy()),
            ),
            Err(_) => {}
        }
    }

    Ok(if problems > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

pub async fn start(paths: &Paths, mut args: Args) -> Outcome {
    let detach = args.flag(&["--detach"]);
    args.positionals()?;
    if running(paths).await?.is_some() {
        say!("The daemon already runs.");
        return Ok(ExitCode::SUCCESS);
    }
    if detach {
        launcher::start_detached(paths).map_err(|err| err.to_string())?;
    }
    let client = control::connect_or_start(paths).await?;
    say!(
        "pi daemon {} started (pid {}).",
        client.daemon.version,
        client.daemon.pid
    );
    Ok(ExitCode::SUCCESS)
}

pub async fn stop(paths: &Paths, mut args: Args) -> Outcome {
    args.positionals()?;
    let Some(client) = running(paths).await? else {
        say!("The daemon is not running.");
        return Ok(ExitCode::SUCCESS);
    };
    match control::stop(paths, client).await? {
        0 => say!("The daemon stopped."),
        n => say!(
            "The daemon stopped with {n} running agent(s). Opening an agent continues its conversation."
        ),
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn restart(paths: &Paths, mut args: Args) -> Outcome {
    args.positionals()?;
    let done = control::restart(paths).await?;
    for problem in &done.problems {
        eprintln!("{problem}");
    }
    say!(
        "pi daemon {} runs (pid {}); {} of {} agent(s) run again.",
        done.client.daemon.version,
        done.client.daemon.pid,
        done.again,
        done.before
    );
    Ok(ExitCode::SUCCESS)
}

/// The end of the daemon's log; `-f` follows it.
pub async fn logs(paths: &Paths, mut args: Args) -> Outcome {
    let follow = args.flag(&["-f", "--follow"]);
    let count = args.number(&["-n"])?.unwrap_or(50) as usize;
    args.positionals()?;
    let text = std::fs::read(&paths.log).unwrap_or_default();
    let mut at = text.len() as u64;
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    for line in &lines[lines.len().saturating_sub(count)..] {
        say!("{line}");
    }
    if !follow {
        return Ok(ExitCode::SUCCESS);
    }
    let mut stdout = std::io::stdout();
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let Ok(mut file) = std::fs::File::open(&paths.log) else {
            continue;
        };
        // A shorter file is a new log after a rotation.
        if file.metadata().is_ok_and(|meta| meta.len() < at) {
            at = 0;
        }
        let mut more = Vec::new();
        file.seek(SeekFrom::Start(at))
            .map_err(|err| err.to_string())?;
        file.read_to_end(&mut more).map_err(|err| err.to_string())?;
        at += more.len() as u64;
        if stdout
            .write_all(&more)
            .and_then(|()| stdout.flush())
            .is_err()
        {
            return Ok(ExitCode::SUCCESS);
        }
    }
}

pub async fn events(paths: &Paths, mut args: Args) -> Outcome {
    let topics = args.positionals()?;
    let client = control::connect_or_start(paths).await?;
    let topics: Vec<&str> = topics.iter().map(String::as_str).collect();
    let mut events = client.subscribe(&topics).await.map_err(|err| err.message)?;
    let mut stdout = std::io::stdout();
    while let Some(event) = events.recv().await {
        let line = serde_json::to_string(&event).unwrap_or_default();
        if writeln!(stdout, "{line}")
            .and_then(|_| stdout.flush())
            .is_err()
        {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Tells a running daemon to read the settings again.
pub async fn reload(paths: &Paths) -> Option<String> {
    let client = running(paths).await.ok()??;
    let reply = client
        .call_value(crate::proto::methods::DAEMON_RELOAD, json!({}))
        .await
        .ok()?;
    reply["warning"].as_str().map(str::to_owned)
}

pub async fn config(paths: &Paths, mut args: Args) -> Outcome {
    let words = args.positionals()?;
    match words
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => {
            let (config, warning) = Config::load(&paths.config);
            if let Some(warning) = warning {
                eprintln!("warning: {warning}");
            }
            say!(
                "{}",
                serde_json::to_string_pretty(&config).unwrap_or_default()
            );
        }
        ["path"] => say!("{}", paths.config.display()),
        ["get", key] => {
            let (config, _) = Config::load(&paths.config);
            let value = serde_json::to_value(&config).unwrap_or_default();
            let pointer = format!("/{}", key.replace('.', "/"));
            match value.pointer(&pointer) {
                Some(Value::String(text)) => say!("{text}"),
                Some(other) => say!("{other}"),
                None => return Err(format!("no setting {key}")),
            }
        }
        ["set", key, value] => {
            let mut root = crate::config::read_value(&paths.config)?;
            crate::config::set_path(&mut root, key, value)?;
            crate::config::write_value(&paths.config, &root)?;
            if let Some(warning) = reload(paths).await {
                eprintln!("warning: {warning}");
            }
            say!("{key} = {value}");
        }
        ["unset", key] => {
            let mut root = crate::config::read_value(&paths.config)?;
            crate::config::set_path(&mut root, key, "")?;
            crate::config::write_value(&paths.config, &root)?;
            reload(paths).await;
        }
        ["edit"] => {
            if !paths.config.exists() {
                crate::config::write_value(&paths.config, &json!({}))?;
            }
            let editor = std::env::var("VISUAL")
                .or_else(|_| std::env::var("EDITOR"))
                .unwrap_or_else(|_| {
                    if cfg!(windows) {
                        "notepad".into()
                    } else {
                        "vi".into()
                    }
                });
            let mut parts = editor.split_whitespace();
            let program = parts.next().unwrap_or("vi");
            let status = std::process::Command::new(program)
                .args(parts)
                .arg(&paths.config)
                .status()
                .map_err(|err| format!("{program}: {err}"))?;
            if !status.success() {
                return Ok(ExitCode::FAILURE);
            }
            let (_, warning) = Config::load(&paths.config);
            if let Some(warning) = warning {
                return Err(warning);
            }
            reload(paths).await;
        }
        _ => return Err("config [path|edit|get KEY|set KEY VALUE|unset KEY]".into()),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn install(paths: &Paths, mut args: Args) -> Outcome {
    args.positionals()?;
    let done = launcher::install(paths, service_pi().as_deref()).map_err(|err| err.to_string())?;
    say!("{done}");
    Ok(ExitCode::SUCCESS)
}

pub fn uninstall(paths: &Paths, mut args: Args) -> Outcome {
    args.positionals()?;
    let done = launcher::uninstall(paths).map_err(|err| err.to_string())?;
    say!("{done}");
    Ok(ExitCode::SUCCESS)
}
