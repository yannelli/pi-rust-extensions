//! The daemon: `pi-rust-ext daemon serve`.

mod conn;
mod methods;
mod notify;
mod session;
mod spawn;

use std::collections::BTreeMap;
use std::io;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::config::{Config, Restart};
use crate::ipc::Listener;
use crate::paths::Paths;
use crate::peer::RpcError;
use crate::proto::{DaemonInfo, Event, PROTOCOL_VERSION, SessionInfo, State, codes};
use crate::pty::{ExitInfo, Trampoline};
use crate::util::now_ms;

pub use session::{Session, StopKind};

/// Writes a timestamped line to the daemon log (stderr).
macro_rules! dlog {
    ($($arg:tt)*) => {
        eprintln!("{} {}", $crate::util::fmt_utc($crate::util::now_ms()), format!($($arg)*))
    };
}
pub(crate) use dlog;

pub struct Options {
    pub paths: Paths,
    /// `systemd`, `detach`, `service`, or `foreground`.
    pub launched_by: String,
    pub trampoline: Trampoline,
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
}

#[derive(Serialize, Deserialize, Default)]
struct RegistryFile {
    version: u32,
    sessions: Vec<SessionInfo>,
}

/// `serve`: runs the daemon until it is told to stop or stays idle.
pub fn run(options: Options) -> ExitCode {
    if let Err(err) = options.paths.ensure_dir() {
        eprintln!("pi daemon: {}: {err}", options.paths.dir.display());
        return ExitCode::FAILURE;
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
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("pi daemon: {err}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(serve(options));
    drop(lock);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            dlog!("stopped: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(options: Options) -> io::Result<()> {
    let token = options.paths.token()?;
    let daemon = Arc::new(Daemon::load(options, token));
    let mut listener = Listener::bind(&daemon.paths)?;
    dlog!(
        "pi daemon {} (pid {}) listens on {} ({})",
        crate::VERSION,
        std::process::id(),
        daemon.paths.endpoint,
        daemon.launched_by
    );
    tokio::spawn(daemon.clone().persist_loop());
    tokio::spawn(daemon.clone().maintenance_loop());
    tokio::spawn(notify::run(daemon.clone()));
    let stop = daemon.shutdown.clone();
    let signals = tokio::spawn(wait_for_signal(stop.clone()));
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(conn) => {
                    tokio::spawn(conn::handle(daemon.clone(), conn));
                }
                Err(err) => {
                    dlog!("accept: {err}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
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
    fn load(options: Options, token: String) -> Daemon {
        let (config, warning) = Config::load(&options.paths.config);
        if let Some(warning) = &warning {
            dlog!("config: {warning}");
        }
        let registry: RegistryFile = std::fs::read(&options.paths.registry)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let now = now_ms();
        let sessions = registry
            .sessions
            .into_iter()
            .map(|mut info| {
                if info.state.is_live() {
                    info.state = State::Lost;
                    info.ended_at = Some(now);
                    info.exit_reason = Some("ended while no daemon ran".into());
                }
                info.clients.clear();
                info.bridge = false;
                info.pid = None;
                Arc::new(Session::new(info, BTreeMap::new(), String::new()))
            })
            .collect();
        let (bus, _) = broadcast::channel(1024);
        Daemon {
            paths: options.paths,
            config: RwLock::new(config),
            config_warning: Mutex::new(warning),
            sessions: Mutex::new(sessions),
            bus,
            started_at: now,
            launched_by: options.launched_by,
            trampoline: options.trampoline,
            clients: AtomicUsize::new(0),
            shutdown: CancellationToken::new(),
            dirty: AtomicBool::new(true),
            token,
            idle_since: Mutex::new(None),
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
        let mut sessions = self.sessions.lock().unwrap();
        let mut ended: Vec<(u64, String)> = sessions
            .iter()
            .filter(|s| !s.is_live())
            .map(|s| {
                let info = s.lock();
                (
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
            .map(|(_, id)| id.clone())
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
        }
    }

    pub fn persist(&self) {
        let sessions: Vec<SessionInfo> = self.sessions().iter().map(|s| s.info()).collect();
        let file = RegistryFile {
            version: 1,
            sessions,
        };
        match serde_json::to_vec_pretty(&file) {
            Ok(bytes) => {
                if let Err(err) = crate::paths::write_private(&self.paths.registry, &bytes) {
                    dlog!("cannot save {}: {err}", self.paths.registry.display());
                }
            }
            Err(err) => dlog!("cannot encode the registry: {err}"),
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
            let config = self.config();
            let now = now_ms();
            if config.idle_stop_minutes > 0 {
                let limit = config.idle_stop_minutes * 60_000;
                for session in self.sessions() {
                    let idle = {
                        let inner = session.lock();
                        inner
                            .live
                            .as_ref()
                            .is_some_and(|live| live.clients.is_empty())
                            && inner.info.state == State::Idle
                            && now.saturating_sub(inner.info.last_activity_at) > limit
                    };
                    if idle {
                        dlog!("stopping idle session {}", session.id);
                        let daemon = self.clone();
                        tokio::spawn(async move { daemon.stop(&session, StopKind::Idle).await });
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

    /// Asks pi to exit, then kills it when it does not within 8 seconds.
    /// Stops a transient session once no client is attached and pi is not working.
    pub fn stop_if_left(self: &Arc<Self>, session: &Arc<Session>) {
        let left = {
            let inner = session.lock();
            inner.info.transient
                && inner.stopping.is_none()
                && inner
                    .live
                    .as_ref()
                    .is_some_and(|live| live.clients.is_empty())
                && !matches!(inner.info.state, State::Starting | State::Working)
        };
        if left {
            dlog!("stopping session {}: its connection closed", session.id);
            let daemon = self.clone();
            let session = session.clone();
            tokio::spawn(async move { daemon.stop(&session, StopKind::Left).await });
        }
    }

    pub async fn stop(&self, session: &Arc<Session>, kind: StopKind) -> SessionInfo {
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
                Some(StopKind::Idle) => "stopped while idle; revive to continue".into(),
                Some(StopKind::Shutdown) => "stopped with the daemon; revive to continue".into(),
                Some(StopKind::Left) => "stopped after its connection closed".into(),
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
        if stopping.is_none() && !exit.success() && self.config().restart == Restart::OnFailure {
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
        let delay = Duration::from_secs(1 << (attempts - 1).min(4));
        let daemon = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            if session.is_live() || daemon.shutdown.is_cancelled() {
                return;
            }
            match daemon.revive(&session, None) {
                Ok(_) => {
                    session.lock().info.restarts += 1;
                    daemon.updated(&session);
                }
                Err(err) => dlog!("cannot restart {}: {err}", session.id),
            }
        });
    }
}
