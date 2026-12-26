//! The optional login service (`pi daemon install`): a systemd user unit on Linux, a launchd agent
//! on macOS, a scheduled task on Windows. It runs `pi daemon run`, and pi finds the installed
//! extension, so an update of the extension does not break the service.

use std::io;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[cfg(unix)]
use super::location_env;
use super::unit_hash;
use crate::paths::Paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Installed,
    NotInstalled,
}

fn run(program: &str, args: &[&str]) -> io::Result<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| io::Error::new(err.kind(), format!("{program}: {err}")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    Err(io::Error::other(format!(
        "{program} {}: {}",
        args.first().copied().unwrap_or_default(),
        crate::util::first_line(&text, 200)
    )))
}

#[cfg(target_os = "linux")]
fn unit_name(paths: &Paths) -> String {
    format!("pi-daemon-{}.service", unit_hash(paths))
}

#[cfg(target_os = "linux")]
fn unit_path(paths: &Paths) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| pi_ext_sdk::paths::home_dir().join(".config"));
    config.join("systemd").join("user").join(unit_name(paths))
}

#[cfg(target_os = "macos")]
fn label(paths: &Paths) -> String {
    format!("dev.pi-rust.daemon.{}", unit_hash(paths))
}

#[cfg(target_os = "macos")]
fn plist_path(paths: &Paths) -> PathBuf {
    pi_ext_sdk::paths::home_dir()
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{}.plist", label(paths)))
}

#[cfg(windows)]
fn task_name(paths: &Paths) -> String {
    format!("pi daemon {}", unit_hash(paths))
}

pub fn service_state(paths: &Paths) -> ServiceState {
    #[cfg(target_os = "linux")]
    {
        if unit_path(paths).is_file() {
            ServiceState::Installed
        } else {
            ServiceState::NotInstalled
        }
    }
    #[cfg(target_os = "macos")]
    {
        if plist_path(paths).is_file() {
            ServiceState::Installed
        } else {
            ServiceState::NotInstalled
        }
    }
    #[cfg(windows)]
    {
        if run("schtasks", &["/Query", "/TN", &task_name(paths)]).is_ok() {
            ServiceState::Installed
        } else {
            ServiceState::NotInstalled
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = paths;
        ServiceState::NotInstalled
    }
}

/// Starts the installed service now.
pub(super) fn start(paths: &Paths) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        run("systemctl", &["--user", "start", &unit_name(paths)]).map(drop)
    }
    #[cfg(target_os = "macos")]
    {
        let uid = rustix::process::getuid().as_raw();
        run(
            "launchctl",
            &["kickstart", &format!("gui/{uid}/{}", label(paths))],
        )
        .map(drop)
    }
    #[cfg(windows)]
    {
        run("schtasks", &["/Run", "/TN", &task_name(paths)]).map(drop)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = paths;
        Err(io::Error::other("no login service on this platform"))
    }
}

/// Installs and enables the login service, which runs the program `pi`. Returns what was done,
/// for the user.
pub fn install(paths: &Paths, pi: Option<&Path>) -> io::Result<String> {
    let pi = pi.ok_or_else(|| {
        io::Error::other("the login service needs a pi that runs `pi daemon`; update pi first")
    })?;
    paths.ensure_dir()?;
    let log = paths.log.to_string_lossy().into_owned();
    #[cfg(target_os = "linux")]
    {
        let path = unit_path(paths);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let env: String = location_env(paths)
            .into_iter()
            .map(|(k, v)| format!("Environment=\"{k}={}\"\n", v.replace('"', "\\\"")))
            .collect();
        let text = format!(
            "[Unit]\n\
             Description=pi daemon ({dir})\n\
             Documentation=https://github.com/yannelli/pi-rust-extensions/tree/main/extensions/daemon\n\n\
             [Service]\n\
             Type=simple\n\
             ExecStart=\"{pi}\" daemon run --launched-by service\n\
             {env}\
             Restart=on-failure\n\
             RestartSec=2\n\
             KillMode=mixed\n\
             TimeoutStopSec=20\n\
             StandardOutput=append:{log}\n\
             StandardError=append:{log}\n\n\
             [Install]\n\
             WantedBy=default.target\n",
            dir = paths.dir.display(),
            pi = pi.display(),
        );
        std::fs::write(&path, text)?;
        run("systemctl", &["--user", "daemon-reload"])?;
        run("systemctl", &["--user", "enable", &unit_name(paths)])?;
        let mut done = format!("Installed {} (starts at login).", path.display());
        if super::linger_enabled() == Some(false) {
            done.push_str(
                "\nLinger is off: systemd stops the service at your last logout. To keep agents running after you log out, run: loginctl enable-linger",
            );
        }
        Ok(done)
    }
    #[cfg(target_os = "macos")]
    {
        let path = plist_path(paths);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let env: String = location_env(paths)
            .into_iter()
            .map(|(k, v)| format!("    <key>{}</key><string>{}</string>\n", xml(&k), xml(&v)))
            .collect();
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n\
             \x20 <key>Label</key><string>{label}</string>\n\
             \x20 <key>ProgramArguments</key>\n  <array>\n\
             \x20   <string>{pi}</string><string>daemon</string><string>run</string><string>--launched-by</string><string>service</string>\n\
             \x20 </array>\n\
             \x20 <key>EnvironmentVariables</key>\n  <dict>\n{env}  </dict>\n\
             \x20 <key>RunAtLoad</key><true/>\n\
             \x20 <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n\
             \x20 <key>ProcessType</key><string>Interactive</string>\n\
             \x20 <key>StandardOutPath</key><string>{log}</string>\n\
             \x20 <key>StandardErrorPath</key><string>{log}</string>\n\
             </dict>\n</plist>\n",
            label = label(paths),
            pi = xml(&pi.to_string_lossy()),
            log = xml(&log),
        );
        std::fs::write(&path, text)?;
        let uid = rustix::process::getuid().as_raw();
        let domain = format!("gui/{uid}");
        let path_text = path.to_string_lossy().into_owned();
        let _ = run("launchctl", &["bootout", &domain, &path_text]);
        run("launchctl", &["bootstrap", &domain, &path_text])?;
        Ok(format!("Installed {} (starts at login).", path.display()))
    }
    #[cfg(windows)]
    {
        let _ = log;
        // A task cannot set variables, so the arguments select the directories.
        let mut action = format!(
            "\"{}\" --agent-dir \"{}\" daemon start --detach",
            pi.display(),
            paths.agent_dir.display()
        );
        if let Some(dir) = crate::paths::custom_state_dir() {
            action.push_str(&format!(" --state-dir \"{}\"", dir.display()));
        }
        run(
            "schtasks",
            &[
                "/Create",
                "/F",
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/TN",
                &task_name(paths),
                "/TR",
                &action,
            ],
        )?;
        Ok(format!(
            "Created the scheduled task \"{}\" (starts at logon).",
            task_name(paths)
        ))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (pi, log);
        Err(io::Error::other("no login service on this platform"))
    }
}

/// Disables and removes the login service. A running daemon keeps running.
pub fn uninstall(paths: &Paths) -> io::Result<String> {
    #[cfg(target_os = "linux")]
    {
        let path = unit_path(paths);
        if !path.exists() {
            return Ok("No login service is installed.".into());
        }
        let _ = run("systemctl", &["--user", "disable", &unit_name(paths)]);
        std::fs::remove_file(&path)?;
        let _ = run("systemctl", &["--user", "daemon-reload"]);
        Ok(format!("Removed {}.", path.display()))
    }
    #[cfg(target_os = "macos")]
    {
        let path = plist_path(paths);
        if !path.exists() {
            return Ok("No login service is installed.".into());
        }
        std::fs::remove_file(&path)?;
        Ok(format!(
            "Removed {}. The running daemon keeps running until it stops.",
            path.display()
        ))
    }
    #[cfg(windows)]
    {
        if service_state(paths) != ServiceState::Installed {
            return Ok("No login service is installed.".into());
        }
        run("schtasks", &["/Delete", "/F", "/TN", &task_name(paths)])?;
        Ok(format!(
            "Deleted the scheduled task \"{}\".",
            task_name(paths)
        ))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = paths;
        Ok("No login service is installed.".into())
    }
}

#[cfg(target_os = "macos")]
fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
