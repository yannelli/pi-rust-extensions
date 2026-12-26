//! `sessions.json`: the agents as the daemon last saved them. The daemon loads it at start, and the
//! agents view and `pi agents ls` read it while no daemon runs.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::proto::{SessionInfo, State};

#[derive(Serialize, Deserialize, Default)]
struct File {
    version: u32,
    sessions: Vec<SessionInfo>,
}

/// The saved agents, none of which run. Empty without a readable file.
pub fn read(path: &Path) -> Vec<SessionInfo> {
    let file: File = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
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
    file.sessions.into_iter().map(ended).collect()
}

pub fn write(path: &Path, sessions: Vec<SessionInfo>) -> io::Result<()> {
    let file = File {
        version: 1,
        sessions,
    };
    crate::paths::write_private(path, &serde_json::to_vec_pretty(&file)?)
}
