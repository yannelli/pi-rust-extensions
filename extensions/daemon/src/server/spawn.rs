//! Starting pi for a session: `sessions.create`, `sessions.revive`, and restarts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use super::session::{Live, Session};
use super::{Daemon, dlog};
use crate::peer::RpcError;
use crate::proto::{CreateRequest, Kind, SessionInfo, State, codes};
use crate::pty::{self, Spec};
use crate::term::ModeTracker;
use crate::util::{self, now_ms};

/// pi flags that choose the conversation. A session that has none gets `--session-id`, so a
/// revive opens the same conversation.
const SESSION_FLAGS: &[&str] = &[
    "--session",
    "--session-id",
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--fork",
    "--no-session",
];
/// Session flags followed by a value.
const VALUE_FLAGS: &[&str] = &["--session", "--session-id", "--fork"];

const DEFAULT_COLS: u16 = 120;
const DEFAULT_ROWS: u16 = 36;

fn flag_name(arg: &str) -> &str {
    arg.split_once('=').map_or(arg, |(name, _)| name)
}

fn has_session_flag(args: &[String]) -> bool {
    args.iter()
        .take_while(|a| a.as_str() != "--")
        .any(|a| SESSION_FLAGS.contains(&flag_name(a)))
}

/// `args` without the session flags and their values.
fn strip_session_flags(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            out.push(arg.clone());
            out.extend(iter.cloned());
            break;
        }
        let name = flag_name(arg);
        if SESSION_FLAGS.contains(&name) {
            if VALUE_FLAGS.contains(&name) && !arg.contains('=') {
                iter.next();
            }
            continue;
        }
        out.push(arg.clone());
    }
    out
}

/// The arguments of one start. The first start uses the session's own flags, or a new
/// `--session-id`; later starts open the conversation pi reported last. A `prompt` follows as
/// the first message.
fn start_args(info: &SessionInfo, prompt: Option<&str>, first: bool) -> Vec<String> {
    let no_session = info.args.iter().any(|a| a == "--no-session");
    let mut args = if first || no_session {
        info.args.clone()
    } else {
        let file = info
            .pi_session_file
            .as_deref()
            .filter(|f| Path::new(f).is_file());
        match (file, info.pi_session_id.as_deref()) {
            (Some(file), _) => {
                let mut args = strip_session_flags(&info.args);
                args.splice(0..0, ["--session".to_owned(), file.to_owned()]);
                args
            }
            (None, Some(id)) => {
                let mut args = strip_session_flags(&info.args);
                args.splice(0..0, ["--session-id".to_owned(), id.to_owned()]);
                args
            }
            (None, None) => info.args.clone(),
        }
    };
    if first
        && !has_session_flag(&args)
        && let Some(id) = &info.pi_session_id
    {
        args.splice(0..0, ["--session-id".to_owned(), id.clone()]);
    }
    match info.kind {
        Kind::Pty => {}
        Kind::Rpc => args
            .splice(0..0, ["--mode".to_owned(), "rpc".to_owned()])
            .for_each(drop),
        Kind::Acp => args
            .splice(0..0, ["--mode".to_owned(), "acp".to_owned()])
            .for_each(drop),
    }
    if info.kind == Kind::Pty
        && let Some(prompt) = prompt.filter(|p| !p.trim().is_empty())
    {
        if !args.iter().any(|a| a == "--") {
            args.push("--".into());
        }
        // pi reads an argument that starts with @ as a file.
        let space = if prompt.starts_with('@') { " " } else { "" };
        args.push(format!("{space}{prompt}"));
    }
    args
}

/// The program for new sessions: the request, `piBin`, `$PI_BIN` of the client, else `pi`.
fn program_for(request: &CreateRequest, pi_bin: Option<&str>) -> String {
    request
        .program
        .clone()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| pi_bin.map(str::to_owned).filter(|p| !p.trim().is_empty()))
        .or_else(|| request.env.get("PI_BIN").cloned().filter(|p| !p.is_empty()))
        .unwrap_or_else(|| "pi".into())
}

/// The suffixes to try after `program`. Windows tries the `PATHEXT` extensions, and the name as
/// given only when it already has one of them: npm puts an extensionless shell script next to
/// `pi.cmd`, and CreateProcess cannot run it.
fn program_suffixes(program: &str, windows: bool, pathext: Option<&str>) -> Vec<String> {
    if !windows {
        return vec![String::new()];
    }
    let exts: Vec<String> = pathext
        .unwrap_or(".COM;.EXE;.BAT;.CMD")
        .split(';')
        .filter(|e| !e.is_empty())
        .map(str::to_owned)
        .collect();
    let has_ext = Path::new(program)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            exts.iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext))
        });
    has_ext.then(String::new).into_iter().chain(exts).collect()
}

/// The absolute path of `program`, searched in the session's `PATH` as the session would.
fn resolve_program(program: &str, env: &BTreeMap<String, String>) -> Result<String, String> {
    resolve_program_on(program, env, cfg!(windows))
}

/// [`resolve_program`] with the `PATHEXT` rules of Windows when `windows` is set.
pub(super) fn resolve_program_on(
    program: &str,
    env: &BTreeMap<String, String>,
    windows: bool,
) -> Result<String, String> {
    let path = Path::new(program);
    let pathext = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
        .map(|(_, v)| v.as_str());
    let exts = program_suffixes(program, windows, pathext);
    let candidates = |base: &Path| -> Option<PathBuf> {
        exts.iter()
            .map(|ext| {
                let mut name = base.as_os_str().to_owned();
                name.push(ext);
                PathBuf::from(name)
            })
            .find(|candidate| candidate.is_file())
    };
    if path.components().count() > 1 || path.is_absolute() {
        return candidates(path)
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| format!("{program} does not exist"));
    }
    let search = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    std::env::split_paths(&search)
        .find_map(|dir| candidates(&dir.join(program)))
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| format!("{program} is not on PATH; set the pi program in /daemon"))
}

impl Daemon {
    /// A name for a new session that no other session has: the requested or directory name, with
    /// `-2`, `-3`, ... when taken.
    fn unique_name(&self, wanted: &str) -> String {
        let base = match util::clean_name(wanted) {
            name if name.is_empty() => "pi".to_owned(),
            name => name,
        };
        if !self.name_taken(&base, None) {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|name| !self.name_taken(name, None))
            .unwrap_or(base)
    }

    pub fn create(self: &Arc<Self>, mut request: CreateRequest) -> Result<SessionInfo, RpcError> {
        // A client that sends no environment, such as a script, gets the daemon's.
        if request.env.is_empty() {
            request.env = std::env::vars().collect();
        }
        if self.shutdown.is_cancelled() {
            return Err(RpcError::new(codes::BAD_STATE, "the daemon is stopping"));
        }
        let mut cwd = PathBuf::from(&request.cwd);
        if request.cwd.is_empty() || !cwd.is_absolute() {
            return Err(RpcError::invalid_params("cwd must be an absolute path"));
        }
        if !cwd.is_dir() {
            return Err(RpcError::invalid_params(format!(
                "{} is not a directory",
                cwd.display()
            )));
        }
        let config = self.config();
        let mut name = self.unique_name(
            request
                .name
                .as_deref()
                .unwrap_or(&util::base_name(&request.cwd)),
        );
        let mut worktree = None;
        if let Some(wt) = &request.worktree {
            let branch = wt.branch.clone().unwrap_or_else(|| format!("pi/{name}"));
            let dir = create_worktree(&cwd, &branch, config.worktree_dir.as_deref())
                .map_err(|err| RpcError::new(codes::BAD_STATE, err))?;
            if request.name.is_none() {
                name = self.unique_name(&util::base_name(&dir.to_string_lossy()));
            }
            cwd = dir;
            worktree = Some(branch);
        }
        let mut args = config.default_args.clone();
        args.extend(request.args.iter().cloned());
        let id = loop {
            let id = util::short_id();
            if self.find(&id).is_err() {
                break id;
            }
        };
        let now = now_ms();
        let info = SessionInfo {
            id: id.clone(),
            name,
            kind: request.kind,
            cwd: cwd.to_string_lossy().into_owned(),
            program: resolve_program(
                &util::expand_home(&program_for(&request, config.pi_bin.as_deref())),
                &request.env,
            )
            .map_err(RpcError::invalid_params)?,
            pi_session_id: (!has_session_flag(&args)).then(util::uuid_v4),
            args,
            state: State::Starting,
            created_at: now,
            last_activity_at: now,
            cols: request.cols.unwrap_or(DEFAULT_COLS).max(10),
            rows: request.rows.unwrap_or(DEFAULT_ROWS).max(4),
            worktree,
            transient: request.transient,
            ..SessionInfo::default()
        };
        let token = util::hex(&util::random_bytes::<16>().map_err(RpcError::internal)?);
        let session = Arc::new(Session::new(info, request.env, token));
        session.lock().prompt = request.prompt;
        match request.wait_pid {
            Some(pid) if crate::sys::process_alive(pid) => {
                session.lock().wait_pid = Some(pid);
                self.insert(session.clone());
                self.arm_start_after(session.clone(), pid);
            }
            _ => {
                self.start(&session, true)?;
                self.insert(session.clone());
            }
        }
        let info = session.info();
        dlog!(
            "session {} ({}) created in {}",
            info.id,
            info.name,
            info.cwd
        );
        self.emit("session.created", Some(&info.id), json!(info));
        Ok(info)
    }

    pub(crate) fn arm_start_after(self: &Arc<Self>, session: Arc<Session>, pid: u32) {
        let daemon = self.clone();
        tokio::spawn(async move { daemon.start_after(&session, pid).await });
    }

    /// Starts a new session once process `pid` gave its conversation up. A pi that hands its
    /// terminal to another program keeps its process id, so that program reports it instead.
    async fn start_after(self: &Arc<Self>, session: &Arc<Session>, pid: u32) {
        let exited = async {
            while crate::sys::process_alive(pid) {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        let given_up = async {
            tokio::select! {
                () = exited => {}
                () = session.released.notified() => {}
            }
        };
        let limit = std::time::Duration::from_secs(15);
        let given_up = tokio::time::timeout(limit, given_up).await.is_ok();
        let _work = self.busy.work().await;
        // Another waiter of this session, as one that a handover started again, may be first.
        let waiting = {
            let mut inner = session.lock();
            inner.live.is_none() && inner.wait_pid.take() == Some(pid)
        };
        if !waiting {
            return;
        }
        let started = if given_up {
            self.start(session, true)
        } else {
            let message = format!("pi (pid {pid}) still has this conversation open");
            Err(RpcError::new(codes::BAD_STATE, message))
        };
        if let Err(err) = started {
            dlog!("session {}: {err}", session.id);
            let mut inner = session.lock();
            inner.info.state = State::Failed;
            inner.info.ended_at = Some(now_ms());
            inner.info.exit_reason = Some(err.message);
        }
        self.updated(session);
    }

    /// Starts pi again for an ended session, with the same conversation. `env` replaces the
    /// environment after a cold start. `prompt` continues the conversation.
    pub fn revive(
        self: &Arc<Self>,
        session: &Arc<Session>,
        env: Option<BTreeMap<String, String>>,
        prompt: Option<String>,
    ) -> Result<SessionInfo, RpcError> {
        if self.shutdown.is_cancelled() {
            return Err(RpcError::new(codes::BAD_STATE, "the daemon is stopping"));
        }
        {
            let mut inner = session.lock();
            if inner.live.is_some() {
                return Err(RpcError::new(codes::BAD_STATE, "the session is running"));
            }
            if let Some(env) = env.filter(|e| !e.is_empty()) {
                inner.env = env;
            }
            if inner.env.is_empty() {
                return Err(RpcError::new(
                    codes::BAD_STATE,
                    "the daemon restarted since this session ran; open it from a terminal",
                ));
            }
            if inner.token.is_empty() {
                inner.token = util::hex(&util::random_bytes::<16>().map_err(RpcError::internal)?);
            }
            if !Path::new(&inner.info.cwd).is_dir() {
                return Err(RpcError::new(
                    codes::BAD_STATE,
                    format!("{} no longer exists", inner.info.cwd),
                ));
            }
            // An update may have moved the program that the session started with.
            if !Path::new(&inner.info.program).is_file() {
                inner.info.program =
                    resolve_program("pi", &inner.env).map_err(RpcError::invalid_params)?;
            }
            inner.prompt = prompt;
        }
        self.start(session, false)?;
        self.updated(session);
        let info = session.info();
        dlog!("session {} ({}) revived", info.id, info.name);
        Ok(info)
    }

    /// Spawns pi and the threads that move its output and input.
    fn start(self: &Arc<Self>, session: &Arc<Session>, first: bool) -> Result<(), RpcError> {
        let (spec, kind) = {
            let mut inner = session.lock();
            let prompt = inner.prompt.take();
            if let Some(prompt) = &prompt {
                inner.info.status.last_prompt = Some(util::first_line(prompt, 200));
            }
            let info = &inner.info;
            let mut env = inner.env.clone();
            env.insert("PI_DAEMON_SESSION".into(), info.id.clone());
            env.insert("PI_DAEMON_SESSION_TOKEN".into(), inner.token.clone());
            env.insert("PI_DAEMON_SOCKET".into(), self.paths.endpoint.clone());
            env.insert(
                "PI_DAEMON_DIR".into(),
                self.paths.dir.to_string_lossy().into_owned(),
            );
            env.insert(
                "PI_CODING_AGENT_DIR".into(),
                self.paths.agent_dir.to_string_lossy().into_owned(),
            );
            if info.kind == Kind::Pty {
                let term = env.entry("TERM".into()).or_default();
                if term.is_empty() || term == "dumb" {
                    *term = "xterm-256color".into();
                }
            }
            let (program, args) = super::shim::direct_command(
                &info.program,
                start_args(info, prompt.as_deref(), first),
                &mut env,
                cfg!(windows),
            );
            let spec = Spec {
                program,
                args,
                cwd: PathBuf::from(&info.cwd),
                env,
                cols: info.cols.max(10),
                rows: info.rows.max(4),
            };
            (spec, info.kind)
        };
        let spawned = match kind {
            Kind::Pty => pty::spawn(&spec, &self.trampoline),
            Kind::Rpc | Kind::Acp => pty::spawn_pipes(&spec),
        }
        .map_err(|err| {
            RpcError::new(
                codes::BAD_STATE,
                format!("cannot start {}: {err}", spec.program),
            )
        })?;
        let pid = spawned.control.pid();
        let control = spawned.control.clone();
        let generation = session.next_generation();
        {
            let mut inner = session.lock();
            let input = self.run_io(session, spawned, generation, Vec::new());
            let input = match input {
                Ok(input) => input,
                Err(err) => {
                    drop(inner);
                    control.kill();
                    return Err(RpcError::internal(format!("cannot start threads: {err}")));
                }
            };
            let now = now_ms();
            inner.stopping = None;
            inner.live = Some(Live {
                control,
                input,
                clients: Vec::new(),
                modes: ModeTracker::new(),
                output_seq: 0,
                size: (spec.cols, spec.rows),
                pty: kind == Kind::Pty,
                generation,
            });
            let info = &mut inner.info;
            info.state = State::Starting;
            info.pid = Some(pid);
            info.started_at = Some(now);
            info.last_activity_at = now;
            info.ended_at = None;
            info.exit_code = None;
            info.exit_reason = None;
            info.attention = None;
            info.cols = spec.cols;
            info.rows = spec.rows;
        }
        self.settle_without_bridge(session, generation);
        Ok(())
    }
}

impl Daemon {
    /// A pi without the daemon extension reports nothing; after a few seconds its session counts
    /// as idle instead of starting.
    fn settle_without_bridge(self: &Arc<Self>, session: &Arc<Session>, generation: u64) {
        self.arm_settle(session.clone(), generation, now_ms() + 5_000);
    }

    /// At `at`, a pi that never reported counts as idle.
    pub(crate) fn arm_settle(self: &Arc<Self>, session: Arc<Session>, generation: u64, at: u64) {
        let daemon = self.clone();
        tokio::spawn(async move {
            let wait = at.saturating_sub(now_ms());
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            let _work = daemon.busy.work().await;
            let settled = {
                let mut inner = session.lock();
                let same = inner
                    .live
                    .as_ref()
                    .is_some_and(|l| l.generation == generation);
                if same && inner.bridge.is_none() && inner.info.state == State::Starting {
                    inner.info.state = State::Idle;
                    true
                } else {
                    false
                }
            };
            if settled {
                daemon.updated(&session);
                daemon.stop_if_left(&session);
            }
        });
    }
}

/// `git worktree add -b <branch> <dir>` from `repo`. The directory is `<worktreeDir>/<name>`, or
/// `<repo>-worktrees/<name>` next to the repository.
fn create_worktree(
    repo: &Path,
    branch: &str,
    worktree_dir: Option<&str>,
) -> Result<PathBuf, String> {
    let top = git(repo, &["rev-parse", "--show-toplevel"])
        .map_err(|err| format!("{} is not in a git repository: {err}", repo.display()))?;
    let top = PathBuf::from(top.trim());
    let leaf = util::clean_name(branch.rsplit('/').next().unwrap_or(branch));
    let leaf = if leaf.is_empty() {
        util::short_id()
    } else {
        leaf
    };
    let parent = match worktree_dir {
        Some(dir) if !dir.is_empty() => PathBuf::from(util::expand_home(dir)),
        _ => {
            let repo_name = util::base_name(&top.to_string_lossy());
            top.parent()
                .unwrap_or(&top)
                .join(format!("{repo_name}-worktrees"))
        }
    };
    let mut dir = parent.join(&leaf);
    let mut n = 2;
    while dir.exists() {
        dir = parent.join(format!("{leaf}-{n}"));
        n += 1;
    }
    std::fs::create_dir_all(&parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    let dir_text = dir.to_string_lossy().into_owned();
    let exists = git(
        &top,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok();
    let result = if exists {
        git(&top, &["worktree", "add", &dir_text, branch])
    } else {
        git(&top, &["worktree", "add", "-b", branch, &dir_text])
    };
    result.map_err(|err| format!("git worktree add: {err}"))?;
    Ok(dir)
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(util::first_line(&stderr, 200))
    }
}

#[cfg(test)]
#[path = "spawn_tests.rs"]
mod tests;
