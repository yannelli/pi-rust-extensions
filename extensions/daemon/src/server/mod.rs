//! The daemon: `pi-rust-ext daemon serve`.

mod attach;
mod busy;
mod conn;
mod conns;
#[cfg(unix)]
pub(crate) mod handover;
mod methods;
mod notify;
mod session;
mod shim;
mod spawn;
mod streams;
pub(crate) mod update;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use crate::config::{Config, Restart};
use crate::ipc::Listener;
use crate::paths::Paths;
use crate::peer::RpcError;
use crate::proto::{DaemonInfo, Event, PROTOCOL_VERSION, SessionInfo, State, codes};
use crate::pty::{ExitInfo, Trampoline};
use crate::util::now_ms;

pub use session::{Session, StopKind};

/// How long an ended session stays in the list at least; longer than the longest restart delay.
const RECENT_MS: u64 = 20_000;

/// Writes a timestamped line to the daemon log (stderr).
macro_rules! dlog {
    ($($arg:tt)*) => {
        eprintln!("{} {}", $crate::util::fmt_utc($crate::util::now_ms()), format!($($arg)*))
    };
}
pub(crate) use dlog;

#[cfg_attr(windows, allow(dead_code))]
pub struct Options {
    pub paths: Paths,
    /// `systemd`, `detach`, `service`, or `foreground`.
    pub launched_by: String,
    pub trampoline: Trampoline,
    /// Take over from the daemon image that ran before this one in this process.
    pub handover: bool,
}

/// A handover that a client or an update asked for.
#[cfg_attr(windows, allow(dead_code))]
pub struct HandoverRequest {
    pub exe: PathBuf,
    pub reason: String,
}

/// How the daemon came to run, carried across handovers.
#[derive(Debug, Clone, Default)]
pub struct Lineage {
    pub started_at: u64,
    pub reloads: u32,
    pub reloaded_at: Option<u64>,
    pub reloaded_from: Option<String>,
}

pub struct Daemon {
    pub paths: Paths,
    pub config: RwLock<Config>,
    config_warning: Mutex<Option<String>>,
    sessions: Mutex<Vec<Arc<Session>>>,
    pub bus: broadcast::Sender<Event>,
    pub started_at: u64,
    pub launched_by: String,
    pub trampoline: Trampoline,
    /// Connected `rpc` and `attach` clients.
    pub clients: AtomicUsize,
    pub shutdown: CancellationToken,
    dirty: AtomicBool,
    pub token: String,
    idle_since: Mutex<Option<u64>>,
    /// Work that a handover waits for.
    pub busy: Arc<busy::Busy>,
    pub conns: Mutex<BTreeMap<u64, conns::Entry>>,
    pub next_conn: AtomicU64,
    /// The program of this image; `exe` of [`DaemonInfo`].
    pub exe: PathBuf,
    pub lineage: Mutex<Lineage>,
    notifier: Mutex<Option<notify::Notifier>>,
    handover_tx: mpsc::Sender<HandoverRequest>,
    /// Programs that an update tried to hand over to, and when: it does not try them again soon.
    tried_handovers: Mutex<BTreeMap<PathBuf, u64>>,
}

/// `serve`: runs the daemon until it is told to stop or stays idle.
pub fn run(options: Options) -> ExitCode {
    if let Err(err) = options.paths.ensure_dir() {
        eprintln!("pi daemon: {}: {err}", options.paths.dir.display());
        return ExitCode::FAILURE;
    }
    #[cfg(unix)]
    if options.handover {
        return handover::take_over(options);
    }
    let lock = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&options.paths.lock)
    {
        Ok(file) => file,
        Err(err) => {
            eprintln!("pi daemon: {}: {err}", options.paths.lock.display());
            return ExitCode::FAILURE;
        }
    };
    if lock.try_lock().is_err() {
        eprintln!(
            "pi daemon: a daemon already runs for {}",
            options.paths.dir.display()
        );
        return ExitCode::SUCCESS;
    }
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("pi daemon: {err}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(async move {
        let token = options.paths.token()?;
        let (handover_tx, handover_rx) = mpsc::channel(1);
        let daemon = Arc::new(Daemon::load(options, token, handover_tx)?);
        let listener = Listener::bind(&daemon.paths)?;
        dlog!(
            "pi daemon {} (pid {}) listens on {} ({})",
            crate::VERSION,
            std::process::id(),
            daemon.paths.endpoint,
            daemon.launched_by
        );
        let events = daemon.bus.subscribe();
        notify::start(&daemon, events, Vec::new());
        serve(daemon, listener, lock, handover_rx).await
    });
    exit_code(result)
}

pub(crate) fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
}

pub(crate) fn exit_code(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            dlog!("stopped: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Accepts connections until the daemon stops. A handover pauses the accepts; on success it
/// replaces this program image, and on failure the daemon goes on here.
pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    mut listener: Listener,
    lock: std::fs::File,
    mut handover_rx: mpsc::Receiver<HandoverRequest>,
) -> io::Result<()> {
    tokio::spawn(daemon.clone().persist_loop());
    tokio::spawn(daemon.clone().maintenance_loop());
    let stop = daemon.shutdown.clone();
    let signals = tokio::spawn(wait_for_signal(stop.clone()));
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(conn) => {
                    // Count the connection even if the handover runs before the task does.
                    let setup = daemon.busy.hold();
                    tokio::spawn(conn::handle(daemon.clone(), conn, setup));
                }
                Err(err) => {
                    dlog!("accept: {err}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            request = handover_rx.recv() => {
                let Some(request) = request else { continue };
                #[cfg(unix)]
                {
                    let reason = handover::run(&daemon, &listener, &lock, request).await;
                    dlog!("handover given up: {reason}; the daemon goes on");
                    daemon.emit("daemon.handoverFailed", None, json!({ "reason": reason }));
                }
                #[cfg(windows)]
                drop(request);
            }
            _ = stop.cancelled() => break,
        }
    }
    signals.abort();
    daemon.stop_all().await;
    daemon.emit("daemon.shutdown", None, json!({}));
    daemon.persist();
    Listener::cleanup(&daemon.paths);
    tokio::time::sleep(Duration::from_millis(50)).await;
    dlog!("stopped");
    drop(lock);
    Ok(())
}

async fn wait_for_signal(stop: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) else {
            return;
        };
        loop {
            tokio::select! {
                _ = term.recv() => break,
                _ = int.recv() => break,
                // A daemon outlives the terminal that started it.
                _ = hup.recv() => continue,
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    dlog!("signal received, stopping sessions");
    stop.cancel();
}

impl Daemon {
    fn load(
        options: Options,
        token: String,
        handover_tx: mpsc::Sender<HandoverRequest>,
    ) -> io::Result<Daemon> {
        let (config, warning) = Config::load(&options.paths.config);
        if let Some(warning) = &warning {
            dlog!("config: {warning}");
        }
        let now = now_ms();
        let saved = crate::saved::read(&options.paths.registry).or_else(|err| {
            let kept = crate::saved::set_aside(&options.paths.registry)?;
            dlog!("{err}; moved it to {}", kept.display());
            io::Result::Ok(Vec::new())
        })?;
        let sessions = saved
            .into_iter()
            .map(|info| Arc::new(Session::new(info, BTreeMap::new(), String::new())))
            .collect();
        let lineage = Lineage {
            started_at: now,
            ..Lineage::default()
        };
        Ok(Daemon::assemble(
            options,
            config,
            warning,
            sessions,
            token,
            lineage,
            handover_tx,
        ))
    }

    /// A daemon with these parts and no connections.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assemble(
        options: Options,
        config: Config,
        warning: Option<String>,
        sessions: Vec<Arc<Session>>,
        token: String,
        lineage: Lineage,
        handover_tx: mpsc::Sender<HandoverRequest>,
    ) -> Daemon {
        let (bus, _) = broadcast::channel(1024);
        Daemon {
            exe: options.trampoline.exe.clone(),
            paths: options.paths,
            config: RwLock::new(config),
            config_warning: Mutex::new(warning),
            sessions: Mutex::new(sessions),
            bus,
            started_at: lineage.started_at,
            launched_by: options.launched_by,
            trampoline: options.trampoline,
            clients: AtomicUsize::new(0),
            shutdown: CancellationToken::new(),
            dirty: AtomicBool::new(true),
            token,
            idle_since: Mutex::new(None),
            busy: busy::Busy::new(),
            conns: Mutex::new(BTreeMap::new()),
            next_conn: AtomicU64::new(1),
            lineage: Mutex::new(lineage),
            notifier: Mutex::new(None),
            handover_tx,
            tried_handovers: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn config(&self) -> Config {
        self.config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn reload_config(&self) -> Option<String> {
        let (config, warning) = Config::load(&self.paths.config);
        *self.config.write().unwrap_or_else(|p| p.into_inner()) = config;
        *self.config_warning.lock().unwrap() = warning.clone();
        warning
    }

    pub fn sessions(&self) -> Vec<Arc<Session>> {
        self.sessions.lock().unwrap().clone()
    }

    pub fn insert(&self, session: Arc<Session>) {
        self.sessions.lock().unwrap().push(session);
        self.trim_ended();
        self.mark_dirty();
    }

    pub fn remove(&self, id: &str) {
        self.sessions.lock().unwrap().retain(|s| s.id != id);
        self.mark_dirty();
        self.emit("session.removed", Some(id), json!({ "id": id }));
    }

    /// Drops the oldest ended sessions beyond `keepEnded`.
    fn trim_ended(&self) {
        let keep = self.config().keep_ended;
        let now = now_ms();
        let mut sessions = self.sessions.lock().unwrap();
        let mut ended: Vec<(bool, u64, String)> = sessions
            .iter()
            .filter(|s| {
                let inner = s.lock();
                let info = &inner.info;
                // A client may still reconnect to it, or `restart` start it again.
                let recent = info
                    .ended_at
                    .is_none_or(|at| now.saturating_sub(at) < RECENT_MS);
                inner.live.is_none() && !info.pinned && !recent
            })
            .map(|s| {
                let info = s.lock();
                // Transient sessions go first: Paseo starts some only to list the models, and they
                // must not push out agents that a user can respawn.
                (
                    !info.info.transient,
                    info.info.ended_at.unwrap_or(info.info.created_at),
                    s.id.clone(),
                )
            })
            .collect();
        if ended.len() <= keep {
            return;
        }
        ended.sort();
        let drop_ids: Vec<String> = ended[..ended.len() - keep]
            .iter()
            .map(|(_, _, id)| id.clone())
            .collect();
        sessions.retain(|s| !drop_ids.contains(&s.id));
    }

    /// The session with this id or name, else the only one whose id or name starts with it.
    pub fn find(&self, key: &str) -> Result<Arc<Session>, RpcError> {
        let sessions = self.sessions();
        let key = key.trim();
        if let Some(found) = sessions
            .iter()
            .find(|s| s.id == key || s.lock().info.name == key)
        {
            return Ok(found.clone());
        }
        let matches: Vec<&Arc<Session>> = sessions
            .iter()
            .filter(|s| s.id.starts_with(key) || s.lock().info.name.starts_with(key))
            .collect();
        match matches.as_slice() {
            [one] if !key.is_empty() => Ok((*one).clone()),
            [] => Err(RpcError::new(
                codes::NOT_FOUND,
                format!("no session matches {key:?}"),
            )),
            _ => Err(RpcError::new(
                codes::NOT_FOUND,
                format!(
                    "{key:?} matches {} sessions; use more of the id",
                    matches.len()
                ),
            )),
        }
    }

    pub fn name_taken(&self, name: &str, except: Option<&str>) -> bool {
        self.sessions()
            .iter()
            .any(|s| Some(s.id.as_str()) != except && s.lock().info.name == name)
    }

    pub fn emit(&self, topic: &str, session: Option<&str>, data: Value) {
        let event = Event {
            topic: topic.to_owned(),
            session: session.map(str::to_owned),
            at: now_ms(),
            data,
        };
        let _ = self.bus.send(event);
    }

    /// Saves the registry soon and tells subscribers the session changed.
    pub fn updated(&self, session: &Session) {
        self.mark_dirty();
        let info = session.info();
        self.emit("session.updated", Some(&info.id), json!(info));
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn info(&self) -> DaemonInfo {
        let sessions = self.sessions();
        let lineage = self.lineage.lock().unwrap().clone();
        DaemonInfo {
            version: crate::VERSION.to_owned(),
            protocol: PROTOCOL_VERSION,
            pid: std::process::id(),
            started_at: self.started_at,
            endpoint: self.paths.endpoint.clone(),
            state_dir: self.paths.dir.to_string_lossy().into_owned(),
            agent_dir: self.paths.agent_dir.to_string_lossy().into_owned(),
            launched_by: self.launched_by.clone(),
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            memory_bytes: crate::sys::memory_bytes(),
            sessions: sessions.len(),
            live: sessions.iter().filter(|s| s.is_live()).count(),
            clients: self.clients.load(Ordering::Relaxed),
            config_path: self.paths.config.to_string_lossy().into_owned(),
            config_warning: self.config_warning.lock().unwrap().clone(),
            idle_exit_minutes: self.config().idle_exit_minutes,
            exe: self.exe.to_string_lossy().into_owned(),
            handover: cfg!(unix),
            reloads: lineage.reloads,
            reloaded_at: lineage.reloaded_at,
            reloaded_from: lineage.reloaded_from,
        }
    }

    pub fn persist(&self) {
        let sessions: Vec<SessionInfo> = self.sessions().iter().map(|s| s.info()).collect();
        if let Err(err) = crate::saved::write(&self.paths.registry, sessions) {
            dlog!("cannot save {}: {err}", self.paths.registry.display());
        }
    }

    async fn persist_loop(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        loop {
            tick.tick().await;
            if self.dirty.swap(false, Ordering::Relaxed) {
                self.persist();
            }
        }
    }

    /// Stops idle sessions without clients (`idleStopMinutes`) and exits an idle daemon
    /// (`idleExitMinutes`).
    async fn maintenance_loop(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        loop {
            tick.tick().await;
            let _work = self.busy.work().await;
            let config = self.config();
            let now = now_ms();
            if config.idle_stop_minutes > 0 {
                let limit = config.idle_stop_minutes * 60_000;
                for session in self.sessions() {
                    let idle = {
                        let mut inner = session.lock();
                        let idle = inner.stopping.is_none()
                            && inner
                                .live
                                .as_ref()
                                .is_some_and(|live| live.clients.is_empty())
                            && inner.info.state == State::Idle
                            && !inner.info.pinned
                            && now.saturating_sub(inner.info.last_activity_at) > limit;
                        if idle {
                            // Marked under the lock, as in `stop_if_left`.
                            inner.stopping = Some(StopKind::Idle);
                        }
                        idle
                    };
                    if idle {
                        dlog!("stopping idle session {}", session.id);
                        let daemon = self.clone();
                        let hold = self.busy.hold();
                        tokio::spawn(async move {
                            let _hold = hold;
                            daemon.stop(&session, StopKind::Idle).await
                        });
                    }
                }
            }
            for session in self.sessions() {
                self.stop_if_left(&session);
            }
            let busy = self.clients.load(Ordering::Relaxed) > 0
                || self.sessions().iter().any(|s| s.is_live());
            let mut idle_since = self.idle_since.lock().unwrap();
            if busy || config.idle_exit_minutes == 0 || self.launched_by == "service" {
                *idle_since = None;
                continue;
            }
            let since = *idle_since.get_or_insert(now);
            if now.saturating_sub(since) > config.idle_exit_minutes * 60_000 {
                dlog!("idle for {} minutes, exiting", config.idle_exit_minutes);
                self.shutdown.cancel();
                return;
            }
        }
    }

    /// Stops a transient session once no client is attached and pi is not working.
    pub fn stop_if_left(self: &Arc<Self>, session: &Arc<Session>) {
        let left = {
            let mut inner = session.lock();
            let left = inner.info.transient
                && inner.stopping.is_none()
                && inner
                    .live
                    .as_ref()
                    .is_some_and(|live| live.clients.is_empty())
                && !matches!(inner.info.state, State::Starting | State::Working);
            if left {
                // Marked under the same lock, so no client attaches between the check and the stop.
                inner.stopping = Some(StopKind::Left);
            }
            left
        };
        if left {
            dlog!("stopping session {}: its connection closed", session.id);
            let daemon = self.clone();
            let session = session.clone();
            let hold = self.busy.hold();
            tokio::spawn(async move {
                let _hold = hold;
                daemon.stop(&session, StopKind::Left).await
            });
        }
    }

    /// Asks pi to exit, then kills it when it does not within 8 seconds.
    pub async fn stop(&self, session: &Arc<Session>, kind: StopKind) -> SessionInfo {
        let _hold = self.busy.hold();
        // Registered before the check, so an exit between the two still wakes this.
        let ended = session.ended.notified();
        tokio::pin!(ended);
        ended.as_mut().enable();
        let control = {
            let mut inner = session.lock();
            let Some(live) = inner.live.as_ref() else {
                return inner.info.clone();
            };
            let control = live.control.clone();
            inner.stopping = Some(kind);
            inner.stop_deadline = Some(now_ms() + 8_000);
            control
        };
        if kind == StopKind::Kill {
            control.kill();
        } else {
            control.terminate();
        }
        if tokio::time::timeout(Duration::from_secs(8), &mut ended)
            .await
            .is_err()
        {
            control.kill();
            let _ = tokio::time::timeout(Duration::from_secs(3), &mut ended).await;
        }
        session.info()
    }

    async fn stop_all(self: &Arc<Self>) {
        let mut stops = tokio::task::JoinSet::new();
        for session in self.sessions().into_iter().filter(|s| s.is_live()) {
            let daemon = self.clone();
            stops.spawn(async move { daemon.stop(&session, StopKind::Shutdown).await });
        }
        while stops.join_next().await.is_some() {}
    }

    /// Records the exit of pi, tells the clients, and restarts it when `restart` asks for it.
    pub fn on_exit(self: &Arc<Self>, session: &Arc<Session>, exit: ExitInfo) {
        let (stopping, name) = {
            let mut inner = session.lock();
            let stopping = inner.stopping.take();
            inner.stop_deadline = None;
            let live = inner.live.take();
            inner.bridge = None;
            let info = &mut inner.info;
            info.state = match stopping {
                Some(_) => State::Stopped,
                None if exit.success() => State::Exited,
                None => State::Failed,
            };
            info.ended_at = Some(now_ms());
            info.exit_code = exit.code;
            info.exit_reason = Some(match stopping {
                Some(StopKind::User) => "stopped".into(),
                Some(StopKind::Kill) => "killed".into(),
                Some(StopKind::Idle) => "stopped while idle".into(),
                Some(StopKind::Shutdown) => "stopped with the daemon".into(),
                Some(StopKind::Left) => crate::proto::CONNECTION_CLOSED.into(),
                None => exit.describe(),
            });
            info.pid = None;
            info.bridge = false;
            info.clients.clear();
            info.status.tool = None;
            if info.state == State::Failed {
                info.attention = Some(crate::proto::Attention::Error);
            }
            if let Some(live) = live {
                let control = crate::proto::Control::Exited {
                    code: exit.code,
                    reason: info.exit_reason.clone().unwrap_or_default(),
                };
                for slot in &live.clients {
                    let _ = slot.tx.try_send(session::Out::Control(control.clone()));
                    let _ = slot.tx.try_send(session::Out::Close);
                }
            }
            (stopping, info.name.clone())
        };
        session.ended.notify_waiters();
        dlog!("session {} ({name}) {}", session.id, exit.describe());
        self.updated(session);
        let info = session.info();
        self.emit("session.exited", Some(&session.id), json!(info));
        if info.state == State::Failed {
            self.emit(
                "attention",
                Some(&session.id),
                json!({ "kind": "error", "name": name, "text": info.exit_reason }),
            );
        }
        self.trim_ended();
        // The client of a transient session went with it, and starts its own pi when it comes back.
        if stopping.is_none()
            && !exit.success()
            && !info.transient
            && self.config().restart == Restart::OnFailure
        {
            self.schedule_restart(session.clone());
        }
    }

    fn schedule_restart(self: &Arc<Self>, session: Arc<Session>) {
        let now = now_ms();
        let attempts = {
            let mut inner = session.lock();
            inner
                .restart_times
                .retain(|t| now.saturating_sub(*t) < 600_000);
            inner.restart_times.push(now);
            inner.restart_times.len() as u32
        };
        if attempts > 5 {
            dlog!(
                "session {} failed 5 times in 10 minutes; not restarting",
                session.id
            );
            return;
        }
        let at = now + (1000u64 << (attempts - 1).min(4));
        session.lock().restart_at = Some(at);
        self.arm_restart(session, at);
    }

    /// Starts pi of `session` again at `at`, unless something else started or removed it.
    pub(crate) fn arm_restart(self: &Arc<Self>, session: Arc<Session>, at: u64) {
        let daemon = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let _work = daemon.busy.work().await;
            let due = {
                let mut inner = session.lock();
                let due = inner.restart_at == Some(at);
                if due {
                    inner.restart_at = None;
                }
                due
            };
            let removed = !daemon.sessions().iter().any(|s| s.id == session.id);
            if !due || session.is_live() || removed || daemon.shutdown.is_cancelled() {
                return;
            }
            match daemon.revive(&session, None, None) {
                Ok(_) => {
                    session.lock().info.restarts += 1;
                    daemon.updated(&session);
                }
                Err(err) => dlog!("cannot restart {}: {err}", session.id),
            }
        });
    }
}
