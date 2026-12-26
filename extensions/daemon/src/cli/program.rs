//! The pi that started this program, and the commands to show in hints.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::config::Config;

/// Set by pi for the programs of its extension commands.
const PI_CLI_PROGRAM: &str = "PI_CLI_PROGRAM";

/// Whether the pi that runs this extension also runs its shell commands (host feature `cli`).
static HOST_RUNS_COMMANDS: OnceLock<bool> = OnceLock::new();

pub fn host_runs_commands(yes: bool) {
    let _ = HOST_RUNS_COMMANDS.set(yes);
}

fn from_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

/// Whether `pi agents` and `pi daemon` work in the pi that started this program.
pub fn started_by_pi() -> bool {
    from_env(PI_CLI_PROGRAM).is_some() || HOST_RUNS_COMMANDS.get() == Some(&true)
}

/// `pi attach NAME`, `pi agents send NAME`: how to run a command of the agents.
pub fn agents_hint(command: &str) -> String {
    const SHORT: &[&str] = &["attach", "logs", "stop", "respawn", "rm"];
    let verb = command.split(' ').next().unwrap_or_default();
    let hint = match (started_by_pi(), SHORT.contains(&verb)) {
        (true, true) => format!("pi {command}"),
        (true, false) => format!("pi agents {command}"),
        (false, _) => format!("pi-rust-ext daemon agents {command}"),
    };
    hint.trim_end().to_owned()
}

/// `pi daemon restart`: how to run a command of the daemon.
pub fn daemon_hint(command: &str) -> String {
    let program = if started_by_pi() { "pi" } else { "pi-rust-ext" };
    format!("{program} daemon {command}").trim_end().to_owned()
}

/// The pi that started this program: from its environment, else the parent process. The parent of
/// an extension is pi under any file name.
pub fn pi_file() -> Option<PathBuf> {
    from_env(PI_CLI_PROGRAM).or_else(|| {
        let exe = parent_exe()?;
        let name = exe.file_stem()?.to_str()?.to_ascii_lowercase();
        let is_pi = name == "pi" || HOST_RUNS_COMMANDS.get().is_some();
        (is_pi && exe.is_file()).then_some(exe)
    })
}

/// The pi for the login service, which needs one that runs `pi daemon`. The `pi` on `PATH` is
/// used when it is the same file, because an update may move the file itself.
pub fn service_pi() -> Option<PathBuf> {
    let exe = pi_file().filter(|_| started_by_pi())?;
    let on_path = crate::launcher::find_on_path(if cfg!(windows) { "pi.exe" } else { "pi" });
    let same =
        |path: &PathBuf| std::fs::canonicalize(path).ok() == std::fs::canonicalize(&exe).ok();
    Some(on_path.filter(same).unwrap_or(exe))
}

/// The pi of new sessions: `None` leaves it to the daemon when the settings name one.
pub fn pi_program(config: &Config) -> Option<String> {
    if config
        .pi_bin
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
    {
        return None;
    }
    let pi = from_env("PI_BIN").or_else(pi_file)?;
    Some(pi.to_string_lossy().into_owned())
}

#[cfg(unix)]
fn parent_exe() -> Option<PathBuf> {
    let pid = crate::sys::parent_pid();
    if let Ok(path) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        return Some(path);
    }
    if std::path::Path::new("/proc/self/exe").exists() {
        return None;
    }
    let output = std::process::Command::new("ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    path.is_absolute().then_some(path)
}

#[cfg(windows)]
fn parent_exe() -> Option<PathBuf> {
    crate::sys::windows::process_path(crate::sys::parent_pid())
}
