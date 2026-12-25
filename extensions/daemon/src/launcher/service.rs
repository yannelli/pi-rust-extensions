//! The optional login service (`daemon install`): a systemd user unit on Linux, a launchd agent on
//! macOS, a scheduled task on Windows. It runs a shim that finds the installed `pi-rust-ext`
//! through the marketplace manifest, so an update of the extension does not break the service.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{location_env, unit_hash};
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

/// The marketplace manifest of this extension, which names the installed binary.
fn manifest(paths: &Paths) -> PathBuf {
    paths
        .agent_dir
        .join("marketplace")
        .join("packages")
        .join(crate::NAME)
        .join("package.json")
}

fn shim_path(paths: &Paths) -> PathBuf {
    if cfg!(windows) {
        paths.dir.join("pi-daemon.cmd")
    } else {
        paths.dir.join("pi-daemon")
    }
}

/// Writes the shim that runs `pi-rust-ext daemon <args>`: the binary of the marketplace
/// manifest, else `exe`.
pub fn write_shim(paths: &Paths, exe: &Path) -> io::Result<PathBuf> {
    paths.ensure_dir()?;
    let shim = shim_path(paths);
    // Windows tasks cannot set variables, so the service shim selects the directories itself.
    write_shim_at(paths, &shim, exe, None, &location_env(paths))?;
    Ok(shim)
}

/// `daemon link`: a `pi-daemon` command on `PATH`. Returns its path and whether its directory is
/// on `PATH`.
pub fn link(paths: &Paths, dir: Option<PathBuf>, name: &str) -> io::Result<(PathBuf, bool)> {
    let dir = match dir {
        Some(dir) => dir,
        None if cfg!(windows) => std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("LOCALAPPDATA is not set; pass --dir"))?
            .join("Microsoft")
            .join("WindowsApps"),
        None => pi_ext_sdk::paths::home_dir().join(".local").join("bin"),
    };
    std::fs::create_dir_all(&dir)?;
    let file = if cfg!(windows) {
        format!("{name}.cmd")
    } else {
        name.to_owned()
    };
    let path = dir.join(file);
    write_shim_at(paths, &path, &std::env::current_exe()?, Some(name), &[])?;
    let on_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|entry| entry == dir));
    Ok((path, on_path))
}

fn write_shim_at(
    paths: &Paths,
    shim: &Path,
    exe: &Path,
    prog: Option<&str>,
    env: &[(String, String)],
) -> io::Result<()> {
    let exe = exe.to_string_lossy();
    let mut vars: Vec<(String, String)> = prog
        .map(|p| ("PI_DAEMON_PROG".to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    vars.extend(env.iter().cloned());
    let manifest = manifest(paths);
    let manifest = manifest.to_string_lossy();
    #[cfg(unix)]
    let text = format!(
        "#!/bin/sh\n\
         # Written by `pi-rust-ext daemon`. Runs the installed pi-rust-ext.\n\
         manifest={manifest}\n\
         exe=\n\
         if [ -f \"$manifest\" ]; then\n\
         \x20 exe=$(sed -n 's/^ *\"command\": *\"\\(.*\\)\",\\{{0,1\\}}$/\\1/p' \"$manifest\" | head -n 1)\n\
         fi\n\
         [ -x \"$exe\" ] || exe={fallback}\n\
         {prog}exec \"$exe\" {name} \"$@\"\n",
        manifest = crate::util::shell_quote(&manifest),
        fallback = crate::util::shell_quote(&exe),
        name = crate::NAME,
        prog = vars
            .iter()
            .map(|(k, v)| format!("{k}={} export {k}\n", crate::util::shell_quote(v)))
            .collect::<String>(),
    );
    #[cfg(windows)]
    let text = format!(
        "@echo off\r\n\
         rem Written by `pi-rust-ext daemon`. Runs the installed pi-rust-ext.\r\n\
         setlocal\r\n\
         set \"exe={exe}\"\r\n\
         for /f \"usebackq delims=\" %%e in (`powershell -NoProfile -Command \"try {{ (Get-Content -Raw '{manifest}' | ConvertFrom-Json).pi.native[0].command }} catch {{ }}\"`) do set \"exe=%%e\"\r\n\
         {prog}\"%exe%\" {name} %*\r\n",
        name = crate::NAME,
        prog = vars
            .iter()
            .map(|(k, v)| format!("set \"{k}={v}\"\r\n"))
            .collect::<String>(),
    );
    crate::paths::write_private(shim, text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(shim, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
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

/// Installs and enables the login service. Returns what was done, for the user.
pub fn install(paths: &Paths) -> io::Result<String> {
    let exe = std::env::current_exe()?;
    let shim = write_shim(paths, &exe)?;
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
             ExecStart=\"{shim}\" serve --launched-by service\n\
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
            shim = shim.display(),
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
             \x20   <string>{shim}</string><string>serve</string><string>--launched-by</string><string>service</string>\n\
             \x20 </array>\n\
             \x20 <key>EnvironmentVariables</key>\n  <dict>\n{env}  </dict>\n\
             \x20 <key>RunAtLoad</key><true/>\n\
             \x20 <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n\
             \x20 <key>ProcessType</key><string>Interactive</string>\n\
             \x20 <key>StandardOutPath</key><string>{log}</string>\n\
             \x20 <key>StandardErrorPath</key><string>{log}</string>\n\
             </dict>\n</plist>\n",
            label = label(paths),
            shim = xml(&shim.to_string_lossy()),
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
        let action = format!("\"{}\" start --detach", shim.display());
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
        let _ = (shim, log);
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
