//! `sessions.json`: the agents as the daemon last saved them. The daemon loads it at start, and the
//! agents view and `pi agents ls` read it while no daemon runs.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::proto::{SessionInfo, State};

#[derive(Serialize, Deserialize, Default)]
struct File {
    version: u32,
    sessions: Vec<SessionInfo>,
}

/// The saved agents, none of which run. Empty without a file.
pub fn read(path: &Path) -> Result<Vec<SessionInfo>, String> {
    let unreadable = |err: &dyn std::fmt::Display| format!("cannot read {}: {err}", path.display());
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(unreadable(&err)),
    };
    let file: File = serde_json::from_slice(&bytes).map_err(|err| unreadable(&err))?;
    let ended = |mut info: SessionInfo| {
        if info.state.is_live() {
            info.state = State::Lost;
            info.ended_at = Some(info.last_activity_at);
            info.exit_reason = Some("ended while no daemon ran".into());
        }
        info.clients.clear();
        info.bridge = false;
        info.pid = None;
        info
    };
    Ok(file.sessions.into_iter().map(ended).collect())
}

/// Renames an unreadable file, so the next save doesn't replace the agents in it.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut kept = path.as_os_str().to_owned();
    kept.push(format!(".bad-{}", crate::util::now_ms()));
    let kept = PathBuf::from(kept);
    std::fs::rename(path, &kept)?;
    Ok(kept)
}

pub fn write(path: &Path, sessions: Vec<SessionInfo>) -> io::Result<()> {
    let file = File {
        version: 1,
        sessions,
    };
    crate::paths::write_private(path, &serde_json::to_vec_pretty(&file)?)
}
