//! Where the daemon keeps its socket, token, lock, registry, and log.
//!
//! State lives under `<agentDir>/ext/daemon/` (override with `PI_DAEMON_DIR`), not in
//! `$XDG_RUNTIME_DIR`: logind removes that directory when the last login session ends, which would
//! hide a daemon that survived the logout. Each agent directory gets its own daemon.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Sets the state directory of this process, as `PI_DAEMON_DIR` does.
pub fn set_state_dir(dir: PathBuf) {
    let _ = STATE_DIR.set(dir);
}

/// The state directory that the user chose; `None` for the one in the agent directory.
pub fn custom_state_dir() -> Option<PathBuf> {
    let from_env = || std::env::var_os("PI_DAEMON_DIR").filter(|d| !d.is_empty());
    STATE_DIR
        .get()
        .cloned()
        .or_else(|| from_env().map(PathBuf::from))
}

/// The files of one daemon.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `<agentDir>/ext/daemon`, private to the user (0700 on Unix).
    pub dir: PathBuf,
    /// The agent directory that pi sessions of this daemon use.
    pub agent_dir: PathBuf,
    /// `<agentDir>/ext/daemon.json`, the user's settings.
    pub config: PathBuf,
    /// Unix socket path, or the Windows named pipe name.
    pub endpoint: String,
    /// Secret that named pipe and remote clients present in `hello` (0600).
    pub token: PathBuf,
    /// Held with an exclusive lock while a daemon runs.
    pub lock: PathBuf,
    /// The saved sessions.
    pub registry: PathBuf,
    /// The daemon's log, rotated at start when it grows past 1 MB.
    pub log: PathBuf,
}

impl Paths {
    /// From `PI_DAEMON_DIR`, else the agent directory of `PI_CODING_AGENT_DIR` or `~/.pi/agent`.
    pub fn from_env() -> Paths {
        Self::for_agent_dir(&pi_ext_sdk::paths::agent_dir())
    }

    pub fn for_agent_dir(agent_dir: &Path) -> Paths {
        let dir = custom_state_dir().unwrap_or_else(|| agent_dir.join("ext").join("daemon"));
        let endpoint = endpoint_for(&dir);
        Paths {
            agent_dir: agent_dir.to_path_buf(),
            config: agent_dir.join("ext").join("daemon.json"),
            endpoint,
            token: dir.join("token"),
            lock: dir.join("daemon.lock"),
            registry: dir.join("sessions.json"),
            log: dir.join("daemon.log"),
            dir,
        }
    }

    /// Creates the state directory with owner-only access.
    pub fn ensure_dir(&self) -> io::Result<()> {
        ensure_private_dir(&self.dir)
    }

    /// The token, created on first use.
    pub fn token(&self) -> io::Result<String> {
        if let Ok(text) = std::fs::read_to_string(&self.token) {
            let text = text.trim();
            if text.len() >= 32 {
                return Ok(text.to_owned());
            }
        }
        self.ensure_dir()?;
        let token = crate::util::hex(&crate::util::random_bytes::<32>()?);
        write_private(&self.token, token.as_bytes())?;
        Ok(token)
    }
}

#[cfg(unix)]
fn endpoint_for(dir: &Path) -> String {
    let socket = dir.join("daemon.sock");
    let text = socket.to_string_lossy().into_owned();
    // sun_path holds 104 bytes on macOS and 108 on Linux, with the terminating NUL.
    if text.len() < 100 {
        return text;
    }
    let uid = rustix::process::getuid().as_raw();
    let hash = crate::util::fnv1a(&dir.to_string_lossy());
    format!("/tmp/pi-daemon-{uid}/{hash:016x}.sock")
}

#[cfg(windows)]
fn endpoint_for(dir: &Path) -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let hash = crate::util::fnv1a(&format!("{user}\0{}", dir.to_string_lossy()));
    format!(r"\\.\pipe\pi-daemon-{hash:016x}")
}

/// Creates `dir` and its parents; on Unix sets mode 0700 and refuses a directory of another user.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = std::fs::symlink_metadata(dir)?;
        if meta.uid() != rustix::process::getuid().as_raw() || !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a directory of this user", dir.display()),
            ));
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// Writes a file readable only by the user, through a temporary file and a rename.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
