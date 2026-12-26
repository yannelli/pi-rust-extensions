//! One session: its record, and while pi runs, the terminal and the attached clients.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{Notify, mpsc};

use crate::config::SizePolicy;
use crate::peer::Peer;
use crate::proto::{
    Attention, ClientHello, ClientInfo, Control, MetaItem, SessionInfo, State, StatusUpdate,
};
use crate::pty;
use crate::term::ModeTracker;
use crate::util::now_ms;

/// Frames queued for one attached client.
pub enum Out {
    Data(Arc<[u8]>),
    Control(Control),
    Close,
}

/// Output chunks queued per client before it counts as lagging; a lagging client skips output
/// and gets a full redraw once it catches up.
const CLIENT_QUEUE: usize = 512;

pub struct Slot {
    pub info: ClientInfo,
    pub tx: mpsc::Sender<Out>,
    pub lagged: Arc<AtomicBool>,
    /// Ends the connection of a detached client whose queue is too full for the Close.
    pub kick: Arc<Notify>,
    pub active_at: u64,
}

/// An attached client: its id, its queue, and the signals of [`Slot`].
pub struct NewClient {
    pub id: u64,
    pub rx: mpsc::Receiver<Out>,
    pub lagged: Arc<AtomicBool>,
    pub kick: Arc<Notify>,
}

pub struct Live {
    /// Counts the starts of the session; output of an earlier pi is ignored.
    pub generation: u64,
    /// A terminal session; `false` for `rpc` and `acp` sessions on pipes, whose output is JSON.
    pub pty: bool,
    pub control: Arc<dyn pty::Control>,
    pub input: std::sync::mpsc::Sender<Vec<u8>>,
    pub clients: Vec<Slot>,
    pub modes: ModeTracker,
    pub output_seq: u64,
    pub size: (u16, u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopKind {
    User,
    Kill,
    Idle,
    Shutdown,
    /// A transient session whose client left.
    Left,
}

pub struct Inner {
    pub info: SessionInfo,
    /// The environment of pi. Kept in memory for restarts; never stored or sent.
    pub env: BTreeMap<String, String>,
    /// `PI_DAEMON_SESSION_TOKEN`, which the bridge presents.
    pub token: String,
    /// The first message of the next start.
    pub prompt: Option<String>,
    pub bridge: Option<Peer>,
    /// The connection id of `bridge`, so a closing older bridge does not unset a newer one.
    pub bridge_conn: u64,
    pub live: Option<Live>,
    pub stopping: Option<StopKind>,
    pub restart_times: Vec<u64>,
}

pub struct Session {
    pub id: String,
    inner: Mutex<Inner>,
    /// Notified when pi exits.
    pub ended: Notify,
    /// Notified when the pi of `waitPid` gave the conversation up.
    pub released: Notify,
    next_client: std::sync::atomic::AtomicU64,
    generation: std::sync::atomic::AtomicU64,
}

/// Which clients set the terminal size.
fn target_size(clients: &[Slot], policy: SizePolicy) -> Option<(u16, u16)> {
    let writers: Vec<&Slot> = clients.iter().filter(|c| !c.info.read_only).collect();
    let pool: Vec<&Slot> = if writers.is_empty() {
        clients.iter().collect()
    } else {
        writers
    };
    match policy {
        SizePolicy::Latest => pool
            .iter()
            .max_by_key(|c| c.active_at)
            .map(|c| (c.info.cols, c.info.rows)),
        SizePolicy::Smallest => {
            let cols = pool.iter().map(|c| c.info.cols).min()?;
            let rows = pool.iter().map(|c| c.info.rows).min()?;
            Some((cols, rows))
        }
    }
}

impl Session {
    pub fn new(info: SessionInfo, env: BTreeMap<String, String>, token: String) -> Session {
        Session {
            id: info.id.clone(),
            inner: Mutex::new(Inner {
                info,
                env,
                token,
                prompt: None,
                bridge: None,
                bridge_conn: 0,
                live: None,
                stopping: None,
                restart_times: Vec::new(),
            }),
            ended: Notify::new(),
            released: Notify::new(),
            next_client: std::sync::atomic::AtomicU64::new(1),
            generation: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn info(&self) -> SessionInfo {
        self.lock().info.clone()
    }

    pub fn is_live(&self) -> bool {
        self.lock().live.is_some()
    }

    /// Feeds pi's output to the mode tracker and the clients. Runs on the reader thread.
    pub fn on_output(&self, generation: u64, bytes: &[u8]) {
        let mut inner = self.lock();
        let Some(live) = inner
            .live
            .as_mut()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        if live.pty {
            live.modes.feed(bytes);
        }
        live.output_seq = live.output_seq.wrapping_add(1);
        let mut pipe_clients = Vec::new();
        let mut chunk: Option<Arc<[u8]>> = None;
        if !live.clients.is_empty() {
            let data: Arc<[u8]> = Arc::from(bytes);
            if live.pty {
                for slot in &live.clients {
                    if slot.lagged.load(Ordering::Relaxed) {
                        continue;
                    }
                    if slot.tx.try_send(Out::Data(data.clone())).is_err() {
                        slot.lagged.store(true, Ordering::Relaxed);
                    }
                }
            } else {
                pipe_clients.extend(live.clients.iter().map(|slot| slot.tx.clone()));
            }
            chunk = Some(data);
        }
        let now = now_ms();
        if now.saturating_sub(inner.info.last_activity_at) > 1000 {
            inner.info.last_activity_at = now;
        }
        drop(inner);
        // RPC and ACP output is a protocol, where a lost byte breaks a message, so pi waits for
        // a slow client as it would wait on a pipe. This runs on the reader thread, never on
        // the runtime.
        if let Some(chunk) = chunk {
            for tx in pipe_clients {
                let _ = tx.blocking_send(Out::Data(chunk.clone()));
            }
        }
    }

    pub fn is_pty(&self) -> bool {
        self.lock().info.kind == crate::proto::Kind::Pty
    }

    pub fn output_seq(&self) -> u64 {
        self.lock().live.as_ref().map_or(0, |live| live.output_seq)
    }

    /// Adds an attached client. Its queue starts with the terminal modes and a cleared screen;
    /// the caller then asks pi to redraw with [`Session::redraw`].
    pub fn add_client(
        &self,
        hello: &ClientHello,
        cols: u16,
        rows: u16,
        read_only: bool,
    ) -> Option<NewClient> {
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(CLIENT_QUEUE);
        let lagged = Arc::new(AtomicBool::new(false));
        let kick = Arc::new(Notify::new());
        let mut inner = self.lock();
        let live = inner.live.as_mut()?;
        if live.pty {
            let _ = tx.try_send(Out::Data(Arc::from(live.modes.replay())));
        }
        let now = now_ms();
        live.clients.push(Slot {
            info: ClientInfo {
                id,
                name: hello.name.clone(),
                read_only,
                cols: cols.max(1),
                rows: rows.max(1),
                since: now,
                host: hello.host.clone(),
            },
            tx,
            lagged: lagged.clone(),
            kick: kick.clone(),
            active_at: now,
        });
        inner.info.attention = None;
        Self::sync_clients(&mut inner);
        Some(NewClient {
            id,
            rx,
            lagged,
            kick,
        })
    }

    pub fn remove_client(&self, client: u64, policy: SizePolicy) {
        let mut inner = self.lock();
        if let Some(live) = inner.live.as_mut() {
            live.clients.retain(|slot| slot.info.id != client);
        }
        Self::sync_clients(&mut inner);
        drop(inner);
        self.apply_size(policy);
    }

    fn sync_clients(inner: &mut Inner) {
        inner.info.clients = inner
            .live
            .as_ref()
            .map(|live| live.clients.iter().map(|c| c.info.clone()).collect())
            .unwrap_or_default();
    }

    /// Writes keyboard input of a client. Read-only clients write nothing.
    pub fn input(&self, client: u64, bytes: Vec<u8>, policy: SizePolicy) {
        let mut inner = self.lock();
        let Some(live) = inner.live.as_mut() else {
            return;
        };
        let Some(slot) = live.clients.iter_mut().find(|s| s.info.id == client) else {
            return;
        };
        if slot.info.read_only {
            return;
        }
        slot.active_at = now_ms();
        let resize =
            policy == SizePolicy::Latest && Some(live.size) != target_size(&live.clients, policy);
        let _ = live.input.send(bytes);
        inner.info.attention = None;
        drop(inner);
        if resize {
            self.apply_size(policy);
        }
    }

    /// Writes bytes into the terminal as if typed, for `sessions.send` without a bridge.
    pub fn type_text(&self, bytes: Vec<u8>) -> bool {
        let inner = self.lock();
        inner
            .live
            .as_ref()
            .is_some_and(|live| live.input.send(bytes).is_ok())
    }

    pub fn resize_client(&self, client: u64, cols: u16, rows: u16, policy: SizePolicy) {
        {
            let mut inner = self.lock();
            let Some(live) = inner.live.as_mut() else {
                return;
            };
            if let Some(slot) = live.clients.iter_mut().find(|s| s.info.id == client) {
                slot.info.cols = cols.max(1);
                slot.info.rows = rows.max(1);
                slot.active_at = now_ms();
            }
            Self::sync_clients(&mut inner);
        }
        self.apply_size(policy);
    }

    /// Resizes the terminal to the size the clients ask for. True when the size changed.
    pub fn apply_size(&self, policy: SizePolicy) -> bool {
        let mut inner = self.lock();
        let Some(live) = inner.live.as_mut() else {
            return false;
        };
        let Some(size) = target_size(&live.clients, policy) else {
            return false;
        };
        let changed = live.size != size;
        if !changed {
            return false;
        }
        live.size = size;
        let _ = live.control.resize(size.0, size.1);
        inner.info.cols = size.0;
        inner.info.rows = size.1;
        changed
    }

    /// Makes pi draw its whole screen again: a resize to the clients' size when it differs, else a
    /// brief change of the width. pi redraws everything when the width changes; a resize to the
    /// same size sends no SIGWINCH.
    pub fn redraw(self: &Arc<Self>, policy: SizePolicy) {
        if self.apply_size(policy) {
            return;
        }
        let (control, (cols, rows), seq) = {
            let inner = self.lock();
            let Some(live) = inner.live.as_ref().filter(|live| live.pty) else {
                return;
            };
            (live.control.clone(), live.size, live.output_seq)
        };
        let jiggle = if cols > 2 { cols - 1 } else { cols + 1 };
        let _ = control.resize(jiggle, rows);
        let session = self.clone();
        tokio::spawn(async move {
            for _ in 0..30 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                if session.output_seq() != seq {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            let inner = session.lock();
            if let Some(live) = inner.live.as_ref() {
                let _ = live.control.resize(live.size.0, live.size.1);
            }
        });
    }

    /// Queues the modes and a cleared screen for one client that lagged, then redraws.
    pub fn resync(self: &Arc<Self>, client: u64, policy: SizePolicy) {
        {
            let inner = self.lock();
            let Some(live) = inner.live.as_ref().filter(|live| live.pty) else {
                return;
            };
            if let Some(slot) = live.clients.iter().find(|s| s.info.id == client) {
                let _ = slot.tx.try_send(Out::Data(Arc::from(live.modes.replay())));
            }
        }
        self.redraw(policy);
    }

    /// Whether pi turned on bracketed paste, so multi-line text can be typed as one paste.
    pub fn bracketed_paste(&self) -> bool {
        self.lock()
            .live
            .as_ref()
            .is_some_and(|live| live.pty && live.modes.bracketed_paste)
    }

    /// Detaches the attached clients, all or all but `except`.
    pub fn detach_clients(&self, reason: &str, except: Option<u64>) -> usize {
        let inner = self.lock();
        let Some(live) = inner.live.as_ref() else {
            return 0;
        };
        let control = Control::Detached {
            reason: reason.to_owned(),
        };
        let mut sent = 0;
        for slot in live.clients.iter().filter(|s| Some(s.info.id) != except) {
            let _ = slot.tx.try_send(Out::Control(control.clone()));
            let _ = slot.tx.try_send(Out::Close);
            slot.kick.notify_one();
            sent += 1;
        }
        sent
    }

    /// The connected bridge of the running pi.
    pub fn bridge(&self) -> Option<Peer> {
        let inner = self.lock();
        inner.bridge.clone().filter(|peer| !peer.is_closed())
    }

    /// Sends a control message to the attached clients, all or all but `except`.
    pub fn tell_clients(&self, control: Control, except: Option<u64>) -> usize {
        let inner = self.lock();
        let Some(live) = inner.live.as_ref() else {
            return 0;
        };
        let mut sent = 0;
        for slot in live.clients.iter().filter(|s| Some(s.info.id) != except) {
            if slot.tx.try_send(Out::Control(control.clone())).is_ok() {
                sent += 1;
            }
        }
        sent
    }

    /// Asks the terminal that was used last to show the agents view. False when none is attached.
    pub fn show_agents(&self) -> bool {
        let inner = self.lock();
        let clients = inner.live.iter().filter(|live| live.pty);
        let newest = clients
            .flat_map(|live| &live.clients)
            .max_by_key(|slot| slot.active_at);
        newest.is_some_and(|slot| slot.tx.try_send(Out::Control(Control::Agents)).is_ok())
    }

    /// Merges a bridge report. Returns an attention event the report raised.
    pub fn apply_status(&self, update: StatusUpdate) -> Option<(Attention, String)> {
        let mut inner = self.lock();
        let watched = inner
            .live
            .as_ref()?
            .clients
            .iter()
            .any(|c| !c.info.read_only);
        let info = &mut inner.info;
        if let Some(id) = update.pi_session_id {
            info.pi_session_id = Some(id);
        }
        if let Some(file) = update.pi_session_file {
            info.pi_session_file = Some(file);
        }
        merge_status(&mut info.status, update.status, update.clear_tool);
        for (key, item) in update.meta {
            match item {
                Some(item) => {
                    info.meta.insert(key, item);
                }
                None => {
                    info.meta.remove(&key);
                }
            }
        }
        let mut raised = None;
        if let Some(state) = update.state {
            let before = info.state;
            info.state = state;
            info.last_activity_at = now_ms();
            let attention = match (before, state) {
                (_, State::Asking) if before != State::Asking => Some(Attention::Input),
                (State::Working | State::Asking, State::Idle) if info.status.error.is_some() => {
                    Some(Attention::Error)
                }
                (State::Working, State::Idle) => Some(Attention::Done),
                _ => None,
            };
            if state == State::Working {
                info.attention = None;
            }
            if let Some(attention) = attention
                && !watched
            {
                info.attention = Some(attention);
                let text = match attention {
                    Attention::Error => info.status.error.clone().unwrap_or_default(),
                    _ => info.status.last_text.clone().unwrap_or_default(),
                };
                raised = Some((attention, crate::util::first_line(&text, 160)));
            }
        }
        raised
    }

    pub fn set_meta(&self, key: &str, item: Option<MetaItem>) {
        let mut inner = self.lock();
        match item {
            Some(item) => {
                inner.info.meta.insert(key.to_owned(), item);
            }
            None => {
                inner.info.meta.remove(key);
            }
        }
    }
}

fn merge_status(
    into: &mut crate::proto::SessionStatus,
    from: crate::proto::SessionStatus,
    clear_tool: bool,
) {
    macro_rules! take {
        ($($field:ident),*) => {
            $(if from.$field.is_some() { into.$field = from.$field; })*
        };
    }
    take!(
        model,
        thinking,
        context_percent,
        cost,
        tokens,
        tool,
        last_text,
        last_prompt,
        git_branch,
        session_name,
        pi_version,
        run_started_at
    );
    if clear_tool {
        into.tool = None;
    }
    // An error belongs to the run that reported it.
    if from.error.is_some() || from.run_started_at.is_some() {
        into.error = from.error;
    }
}
