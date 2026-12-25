//! Starting the daemon when a client needs it.
//!
//! `auto` picks, in order: the installed login service (`daemon install`); on Linux with linger
//! on, a transient `systemd-run --user` unit, which survives every logout; else a detached
//! process. Without linger, the user's systemd stops its units at the last logout, while a
//! detached process outlives an SSH drop unless logind kills all user processes (`doctor`
//! reports that).

mod service;

use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub use service::{ServiceState, install, link, service_state, uninstall};

use crate::config::{Config, Launcher};
use crate::paths::Paths;

/// The log is moved to `daemon.log.1` at start past this size.
const LOG_ROTATE: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Service,
    SystemdRun,
    Detach,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Method::Service => "login service",
            Method::SystemdRun => "systemd-run --user",
            Method::Detach => "detached process",
        }
    }
}

/// The way [`start`] starts the daemon with this config.
pub fn method(paths: &Paths, config: &Config) -> Method {
    match config.launcher {
        Launcher::Detach => Method::Detach,
        Launcher::Systemd => Method::SystemdRun,
        // The Windows logon task would open a console window for each start.
        Launcher::Auto if !cfg!(windows) && service_state(paths) == ServiceState::Installed => {
            Method::Service
        }
        Launcher::Auto if systemd_user_available() && linger_enabled() == Some(true) => {
            Method::SystemdRun
        }
        Launcher::Auto => Method::Detach,
    }
}

/// Starts a daemon in the background and returns at once; the caller connects when it listens.
pub fn start(paths: &Paths, config: &Config) -> io::Result<()> {
    start_with(paths, method(paths, config), config.launcher)
}

/// Starts a detached daemon, as the Windows logon task does.
pub fn start_detached(paths: &Paths) -> io::Result<()> {
    start_with(paths, Method::Detach, Launcher::Detach)
}

fn start_with(paths: &Paths, method: Method, launcher: Launcher) -> io::Result<()> {
    paths.ensure_dir()?;
    rotate_log(paths);
    let exe = std::env::current_exe()?;
    match method {
        Method::Service => service::start(paths).or_else(|err| {
            log_line(
                paths,
                &format!("login service did not start ({err}); starting a detached daemon"),
            );
            detach(paths, &exe)
        }),
        Method::SystemdRun => match systemd_run(paths, &exe) {
            Ok(()) => Ok(()),
            Err(err) if launcher == Launcher::Systemd => Err(err),
            Err(err) => {
                log_line(
                    paths,
                    &format!("systemd-run failed ({err}); starting a detached daemon"),
                );
                detach(paths, &exe)
            }
        },
        Method::Detach => detach(paths, &exe),
    }
}

fn rotate_log(paths: &Paths) {
    if std::fs::metadata(&paths.log).is_ok_and(|m| m.len() > LOG_ROTATE) {
        let _ = std::fs::rename(&paths.log, paths.log.with_extension("log.1"));
    }
}

fn open_log(paths: &Paths) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&paths.log)
}

fn log_line(paths: &Paths, text: &str) {
    use std::io::Write;
    if let Ok(mut file) = open_log(paths) {
        let _ = writeln!(
            file,
            "{} {text}",
            crate::util::fmt_utc(crate::util::now_ms())
        );
    }
}

/// The variables that select this daemon's directories, for daemons that do not inherit the
/// client's environment.
pub(crate) fn location_env(paths: &Paths) -> Vec<(String, String)> {
    let mut env = vec![(
        "PI_CODING_AGENT_DIR".to_owned(),
        paths.agent_dir.to_string_lossy().into_owned(),
    )];
    if std::env::var_os("PI_DAEMON_DIR").is_some_and(|d| !d.is_empty()) {
        env.push((
            "PI_DAEMON_DIR".into(),
            paths.dir.to_string_lossy().into_owned(),
        ));
    }
    env
}

/// A short name for this daemon's units and tasks, stable per state directory.
pub(crate) fn unit_hash(paths: &Paths) -> String {
    format!(
        "{:08x}",
        crate::util::fnv1a(&paths.dir.to_string_lossy()) as u32
    )
}

fn detach(paths: &Paths, exe: &std::path::Path) -> io::Result<()> {
    let log = open_log(paths)?;
    let mut command = Command::new(exe);
    command
        .args([crate::NAME, "serve", "--launched-by", "detach"])
        .envs(location_env(paths))
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        command.creation_flags(
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB,
        );
        let child = match command.spawn() {
            Ok(child) => child,
            // A job that forbids breaking away: the daemon then ends with that job.
            Err(_) => {
                command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
                command.spawn()?
            }
        };
        reap(child);
        Ok(())
    }
    #[cfg(unix)]
    {
        // `serve --launched-by detach` calls setsid, which a process group leader cannot.
        reap(command.spawn()?);
        Ok(())
    }
}

/// Waits for the daemon in the background, so a long-lived client leaves no zombie.
fn reap(mut child: std::process::Child) {
    let _ = std::thread::Builder::new()
        .name("pi-daemon-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

/// Whether `systemd-run --user` can reach a user manager.
pub fn systemd_user_available() -> bool {
    if !cfg!(target_os = "linux") || find_on_path("systemd-run").is_none() {
        return false;
    }
    runtime_dir().is_some_and(|dir| dir.join("systemd").join("private").exists())
}

fn runtime_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    #[cfg(unix)]
    {
        let dir = PathBuf::from(format!("/run/user/{}", rustix::process::getuid().as_raw()));
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

/// Whether systemd keeps this user's manager running without a login; `None` off systemd.
pub fn linger_enabled() -> Option<bool> {
    if !cfg!(target_os = "linux") || !std::path::Path::new("/run/systemd/system").exists() {
        return None;
    }
    let user = user_name()?;
    Some(
        std::path::Path::new("/var/lib/systemd/linger")
            .join(user)
            .exists(),
    )
}

/// Whether logind kills a user's processes when their login session ends; `None` when unknown.
pub fn kill_user_processes() -> Option<bool> {
    if !cfg!(target_os = "linux") || !std::path::Path::new("/run/systemd/system").exists() {
        return None;
    }
    let mut value = None;
    let mut files = vec![PathBuf::from("/etc/systemd/logind.conf")];
    if let Ok(dir) = std::fs::read_dir("/etc/systemd/logind.conf.d") {
        let mut extra: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
        extra.sort();
        files.extend(extra);
    }
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("KillUserProcesses=") {
                value = Some(matches!(v.trim(), "yes" | "true" | "1" | "on"));
            }
        }
    }
    // systemd's own default is `yes`; distributions such as Debian and Ubuntu build with `no`.
    value.or(Some(false))
}

fn user_name() -> Option<String> {
    ["USER", "LOGNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
}

pub(crate) fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn systemd_run(paths: &Paths, exe: &std::path::Path) -> io::Result<()> {
    let log = paths.log.to_string_lossy().into_owned();
    let unit = format!("pi-daemon-{}-run", unit_hash(paths));
    let mut command = Command::new("systemd-run");
    command.args([
        "--user",
        "--quiet",
        "--collect",
        &format!("--unit={unit}"),
        &format!("--description=pi daemon ({})", paths.dir.display()),
        "--property=KillMode=mixed",
        "--property=TimeoutStopSec=20",
        &format!("--property=StandardOutput=append:{log}"),
        &format!("--property=StandardError=append:{log}"),
    ]);
    for (key, value) in location_env(paths) {
        command.arg(format!("--setenv={key}={value}"));
    }
    command
        .arg("--")
        .arg(exe)
        .args([crate::NAME, "serve", "--launched-by", "systemd"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let output = command.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(crate::util::first_line(&stderr, 200)));
    }
    // systemd-run returns once the unit started; a unit that cannot open its log or binary ends
    // right after.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let active = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", &unit])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if active {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{unit} stopped at once; see journalctl --user -u {unit}"
        )))
    }
}
