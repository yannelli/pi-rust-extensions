//! The daemon's wire protocol, version [`PROTOCOL_VERSION`].
//!
//! A connection carries JSON-RPC 2.0 messages, one JSON object per line, as the native extension
//! protocol does. The first message is the request `hello` with a [`Hello`]. Its `mode` decides
//! the rest of the connection:
//!
//! - `rpc`: requests such as `sessions.list`, and `event` notifications after `events.subscribe`.
//! - `bridge`: the extension inside a daemon session; both sides send requests.
//! - `attach`: after the `hello` answer, binary frames ([`frame`]) carry the terminal.
//!
//! The README of the extension lists every method and event.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: u32 = 1;

/// Request methods of an `rpc` connection.
pub mod methods {
    pub const HELLO: &str = "hello";
    pub const DAEMON_INFO: &str = "daemon.info";
    pub const DAEMON_SHUTDOWN: &str = "daemon.shutdown";
    pub const DAEMON_RELOAD: &str = "daemon.reloadConfig";
    pub const LIST: &str = "sessions.list";
    pub const GET: &str = "sessions.get";
    pub const CREATE: &str = "sessions.create";
    pub const REVIVE: &str = "sessions.revive";
    pub const STOP: &str = "sessions.stop";
    pub const KILL: &str = "sessions.kill";
    pub const REMOVE: &str = "sessions.remove";
    pub const RENAME: &str = "sessions.rename";
    pub const SEND: &str = "sessions.send";
    pub const ABORT: &str = "sessions.abort";
    pub const TRANSCRIPT: &str = "sessions.transcript";
    pub const SET_META: &str = "sessions.setMeta";
    pub const DETACH_CLIENTS: &str = "sessions.detachClients";
    pub const SWITCH: &str = "sessions.switch";
    pub const MARK_SEEN: &str = "sessions.markSeen";
    pub const PIN: &str = "sessions.pin";
    pub const SHOW_AGENTS: &str = "sessions.showAgents";
    pub const RELEASED: &str = "sessions.released";
    pub const SUBSCRIBE: &str = "events.subscribe";
    pub const PUBLISH: &str = "events.publish";
    /// Notification from the daemon with an [`super::Event`].
    pub const EVENT: &str = "event";

    /// Bridge to daemon: notification with a [`super::StatusUpdate`].
    pub const BRIDGE_STATUS: &str = "bridge.status";
    /// Daemon to bridge requests.
    pub const BRIDGE_PROMPT: &str = "bridge.prompt";
    pub const BRIDGE_ABORT: &str = "bridge.abort";
    pub const BRIDGE_NOTIFY: &str = "bridge.notify";
    pub const BRIDGE_TRANSCRIPT: &str = "bridge.transcript";
}

/// Error codes beyond those of JSON-RPC.
pub mod codes {
    pub const NOT_FOUND: i64 = -32010;
    pub const BAD_STATE: i64 = -32011;
    pub const UNAUTHORIZED: i64 = -32012;
    pub const NO_BRIDGE: i64 = -32013;
    pub const PROTOCOL: i64 = -32014;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ConnMode {
    Rpc,
    Attach,
    Bridge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub protocol: u32,
    pub mode: ConnMode,
    pub client: ClientHello,
    /// The daemon token. Unix socket clients may omit it: the daemon checks their user id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge: Option<BridgeHello>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientHello {
    /// For example `cli`, `agents`, or the name of another tool.
    pub name: String,
    pub version: String,
    pub pid: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term_program: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachRequest {
    /// Session id, unique id prefix, or name.
    pub session: String,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeHello {
    pub session: String,
    /// `PI_DAEMON_SESSION_TOKEN` of the session's environment.
    pub token: String,
    /// The pi process that started the extension. Nested pi processes (subagents) inherit the
    /// session's environment; the daemon accepts only the session's own pi.
    pub parent_pid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloReply {
    pub protocol: u32,
    pub daemon: DaemonInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DaemonInfo {
    pub version: String,
    pub protocol: u32,
    pub pid: u32,
    pub started_at: u64,
    pub endpoint: String,
    pub state_dir: String,
    pub agent_dir: String,
    /// How the daemon started: `systemd`, `detach`, `service`, or `foreground`.
    pub launched_by: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    pub sessions: usize,
    pub live: usize,
    pub clients: usize,
    pub config_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_warning: Option<String>,
    /// Minutes without sessions or clients before this daemon exits; 0 never.
    pub idle_exit_minutes: u64,
}

/// What a session's pi does. The daemon sets `starting` and the ended states; the bridge reports
/// `idle`, `working`, and `asking`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Starting,
    Idle,
    Working,
    /// A tool waits for the user's answer, such as `ask_user_question`.
    Asking,
    /// pi exited by itself with code 0.
    Exited,
    /// pi exited with an error or a signal.
    Failed,
    /// Stopped by a user or by idle eviction.
    Stopped,
    /// The process ended while no daemon watched it, for example at a reboot.
    Lost,
}

impl State {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            State::Starting | State::Idle | State::Working | State::Asking
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Idle => "idle",
            State::Working => "working",
            State::Asking => "asking",
            State::Exited => "exited",
            State::Failed => "failed",
            State::Stopped => "stopped",
            State::Lost => "lost",
        }
    }
}

/// Why a session wants the user: it finished, asks a question, or failed. Cleared when a client
/// attaches or sends input.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Attention {
    Done,
    Input,
    Error,
}

impl Attention {
    pub fn label(self) -> &'static str {
        match self {
            Attention::Done => "done",
            Attention::Input => "needs input",
            Attention::Error => "error",
        }
    }
}

/// `pty` sessions run pi's TUI in a pseudo-terminal; `rpc` and `acp` sessions run pi in those
/// modes for a stdio client such as Paseo or an editor.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Pty,
    Rpc,
    Acp,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionStatus {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// The tool that runs now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// The start of the last assistant text, at most 600 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_text: Option<String>,
    /// The start of the last user prompt, at most 200 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_version: Option<String>,
    /// When the current run started (Unix ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub id: u64,
    pub name: String,
    pub read_only: bool,
    pub cols: u16,
    pub rows: u16,
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// A badge that a tool or extension puts on a session with `sessions.setMeta`, such as
/// `{ "text": "3/7 tasks" }`. The browser shows it next to the session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MetaItem {
    pub text: String,
    /// A theme token (`accent`, `success`, `warning`, `error`, `muted`) or `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub at: u64,
}

/// One session as clients see it. It never carries the session's environment.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub cwd: String,
    pub program: String,
    pub args: Vec<String>,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attention: Option<Attention>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_session_file: Option<String>,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    pub last_activity_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_reason: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub clients: Vec<ClientInfo>,
    pub bridge: bool,
    pub status: SessionStatus,
    pub meta: BTreeMap<String, MetaItem>,
    pub restarts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Stops once no client is attached and pi is not working.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub transient: bool,
    /// Stays at the top of the agents view, and neither idle stops nor `keepEnded` apply.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

impl SessionInfo {
    /// The name, or the id when the name is empty.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CreateRequest {
    pub cwd: String,
    pub name: Option<String>,
    /// The pi program. Default: the daemon's `piBin` setting, else `pi`.
    pub program: Option<String>,
    /// pi arguments after the daemon's `defaultArgs`.
    pub args: Vec<String>,
    /// The client's environment. The daemon gives it to pi and never stores or returns it.
    pub env: BTreeMap<String, String>,
    /// A first prompt for pi's TUI.
    pub prompt: Option<String>,
    pub cols: Option<u16>,
    pub rows: Option<u16>,
    /// Creates a git worktree of `cwd` and runs the session in it.
    pub worktree: Option<WorktreeRequest>,
    pub kind: Kind,
    /// Starts pi once this process exited or `sessions.released` came, at most 15 seconds later:
    /// `/background` hands its own conversation to the daemon, and two pi processes must not write
    /// one session file.
    pub wait_pid: Option<u32>,
    /// Stops the session once no client is attached and pi is not working: a proxy without a name
    /// must not leave a pi behind each time an editor restarts.
    pub transient: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeRequest {
    /// Branch name. Default: `pi/<session name>`.
    pub branch: Option<String>,
}

/// What the bridge reports. Fields that are `None` keep their earlier value.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StatusUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_session_file: Option<String>,
    /// Merged into [`SessionStatus`]; `tool` is cleared when the update has `clearTool`.
    pub status: SessionStatus,
    pub clear_tool: bool,
    /// Badges from other extensions of the session (`daemon:meta`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, Option<MetaItem>>,
}

/// A notification of `events.subscribe`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// `session.created`, `session.updated`, `session.removed`, `attention`, `client.attached`,
    /// `client.detached`, `daemon.shutdown`, or `ext.<name>...` from `events.publish`.
    pub topic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub at: u64,
    #[serde(default)]
    pub data: Value,
}

/// One message of a transcript, simplified for previews and `tail`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptItem {
    /// `user`, `assistant`, `tool`, or `notice`.
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

/// Messages in the `control` frames of an attach connection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Control {
    /// Daemon to client: the session ended.
    Exited {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        reason: String,
    },
    /// Daemon to client: attach to another session (`sessions.switch`).
    Switch { to: String },
    /// Daemon to client: show the agents view (`sessions.showAgents`).
    Agents,
    /// Daemon to client: the daemon detached this client.
    Detached { reason: String },
    /// Daemon to client: another session wants attention.
    Notice {
        session: String,
        name: String,
        kind: Attention,
        text: String,
    },
    /// Client to daemon: detach this client.
    Detach,
}

/// Binary frames of an attach connection: `kind` (1 byte), length (4 bytes, big endian), payload.
pub mod frame {
    use super::*;

    /// Daemon to client: terminal output.
    pub const OUTPUT: u8 = 1;
    /// Client to daemon: keyboard input.
    pub const INPUT: u8 = 2;
    /// Client to daemon: 4 bytes, columns and rows (u16 big endian each).
    pub const RESIZE: u8 = 3;
    /// Both ways: one JSON [`Control`].
    pub const CONTROL: u8 = 4;
    pub const MAX_LEN: usize = 4 << 20;

    pub async fn write<W: AsyncWrite + Unpin>(
        writer: &mut W,
        kind: u8,
        payload: &[u8],
    ) -> std::io::Result<()> {
        let mut header = [0u8; 5];
        header[0] = kind;
        header[1..].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        writer.write_all(&header).await?;
        writer.write_all(payload).await
    }

    /// Reads frames. [`Reader::next`] is cancel safe, so it can wait in `select!` beside other
    /// input without losing half a frame.
    pub struct Reader<R> {
        inner: R,
        buf: Vec<u8>,
    }

    impl<R: AsyncRead + Unpin> Reader<R> {
        pub fn new(inner: R) -> Reader<R> {
            Reader {
                inner,
                buf: Vec::with_capacity(16 * 1024),
            }
        }

        /// The next frame, or `None` at a clean end of the stream.
        pub async fn next(&mut self) -> std::io::Result<Option<(u8, Vec<u8>)>> {
            loop {
                if let Some(frame) = self.take()? {
                    return Ok(Some(frame));
                }
                if self.buf.capacity() - self.buf.len() < 4096 {
                    self.buf.reserve(16 * 1024);
                }
                if self.inner.read_buf(&mut self.buf).await? == 0 {
                    if self.buf.is_empty() {
                        return Ok(None);
                    }
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
            }
        }

        fn take(&mut self) -> std::io::Result<Option<(u8, Vec<u8>)>> {
            let Some(header) = self.buf.get(..5) else {
                return Ok(None);
            };
            let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
            if len > MAX_LEN {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("frame of {len} bytes"),
                ));
            }
            if self.buf.len() < 5 + len {
                self.buf.reserve(5 + len - self.buf.len());
                return Ok(None);
            }
            let kind = self.buf[0];
            let payload = self.buf[5..5 + len].to_vec();
            self.buf.drain(..5 + len);
            Ok(Some((kind, payload)))
        }
    }

    pub fn resize(cols: u16, rows: u16) -> [u8; 4] {
        let mut out = [0u8; 4];
        out[..2].copy_from_slice(&cols.to_be_bytes());
        out[2..].copy_from_slice(&rows.to_be_bytes());
        out
    }

    pub fn parse_resize(payload: &[u8]) -> Option<(u16, u16)> {
        let bytes: [u8; 4] = payload.try_into().ok()?;
        let cols = u16::from_be_bytes([bytes[0], bytes[1]]);
        let rows = u16::from_be_bytes([bytes[2], bytes[3]]);
        (cols > 0 && rows > 0).then_some((cols, rows))
    }
}

#[cfg(test)]
#[path = "proto_tests.rs"]
mod tests;
