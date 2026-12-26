//! `<agentDir>/ext/deferred/sessions/<session id>.json`: what the last prompt of a session kept
//! out of the prompt and what the model loaded, for hosts such as Paseo that show it live. A
//! background task writes it 250 ms after a prompt when it changed, and once a day removes the
//! files of sessions idle for 14 days.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::tokio;
use pi_ext_sdk::tokio::sync::watch;

use crate::catalog::Plan;
use crate::config::Kind;
use crate::{Session, Shared, lock};

pub const VERSION: u32 = 1;
const KEEP: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the writer waits after the last change before it writes.
const SETTLE: Duration = Duration::from_millis(250);

pub fn dir(agent_dir: &Path) -> PathBuf {
    agent_dir.join("ext").join("deferred").join("sessions")
}

/// What the state file shows, copied from the session without formatting so that a prompt
/// pays only for the copy. The writer task builds, compares, and writes the document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub repo: Option<String>,
    pub sources: Vec<String>,
    pub auto_percent: Option<f64>,
    pub auto: bool,
    /// `(kind, name, mode, tokens)` of each searchable item.
    pub items: Vec<(Kind, String, &'static str, usize)>,
    pub off: Vec<(Kind, String, usize)>,
    pub user: Vec<(Kind, String, usize)>,
    pub loaded: Vec<String>,
    pub warnings: Vec<String>,
}

impl Snapshot {
    /// The parts of `session` the file shows; `None` before its first prompt.
    pub fn of(session: &Session) -> Option<Self> {
        let plan: &Plan = session.plan.as_ref()?;
        Some(Self {
            repo: session.config.repo.clone(),
            sources: session.sources.clone(),
            auto_percent: session.config.auto_percent,
            auto: plan.auto,
            items: plan
                .items
                .iter()
                .map(|item| {
                    (
                        item.kind,
                        item.name.clone(),
                        item.mode.as_str(),
                        item.tokens,
                    )
                })
                .collect(),
            off: plan.off.clone(),
            user: plan.user.clone(),
            loaded: session.loaded.iter().cloned().collect(),
            warnings: session.config.warnings.clone(),
        })
    }
}

fn named(list: &[(Kind, String, usize)]) -> Vec<Value> {
    list.iter()
        .map(|(kind, name, tokens)| json!({ "kind": kind.key(), "name": name, "tokens": tokens }))
        .collect()
}

/// The state document, without the time it was written.
pub fn document(state: &Snapshot, session_id: &str, cwd: &Path) -> Value {
    let items: Vec<Value> = state
        .items
        .iter()
        .map(|(kind, name, mode, tokens)| {
            json!({ "kind": kind.key(), "name": name, "mode": mode, "tokens": tokens })
        })
        .collect();
    let kept_out: usize = state.items.iter().map(|item| item.3).sum::<usize>()
        + state
            .off
            .iter()
            .chain(&state.user)
            .map(|(_, _, t)| t)
            .sum::<usize>();
    json!({
        "version": VERSION,
        "sessionId": session_id,
        "cwd": cwd.display().to_string(),
        "repo": state.repo,
        "sources": state.sources,
        "autoPercent": state.auto_percent,
        "auto": state.auto,
        "prompted": true,
        "items": items,
        "off": named(&state.off),
        "user": named(&state.user),
        "loaded": state.loaded,
        "tokensKeptOut": kept_out,
        "warnings": state.warnings,
    })
}

/// One write: where, for which session, and what.
#[derive(Clone)]
struct Job {
    dir: PathBuf,
    session_id: String,
    cwd: PathBuf,
    state: Snapshot,
}

/// The background writer of one extension process. Jobs replace each other until it writes,
/// so a burst of prompts costs one write, and no handler formats JSON or waits on the disk.
/// It writes on a blocking thread, off the runtime that serves pi.
pub(crate) struct Writer {
    jobs: watch::Sender<Option<Job>>,
}

impl Writer {
    fn start() -> Self {
        let (jobs, mut rx) = watch::channel(None::<Job>);
        tokio::spawn(async move {
            let mut pruned = false;
            let mut last: Option<(String, Snapshot)> = None;
            while rx.changed().await.is_ok() {
                // Writes wait for a quiet moment, so a prompt never shares the runtime with one.
                tokio::time::sleep(SETTLE).await;
                let Some(job) = rx.borrow_and_update().clone() else {
                    continue;
                };
                if last
                    .as_ref()
                    .is_some_and(|(id, state)| *id == job.session_id && *state == job.state)
                {
                    continue;
                }
                last = Some((job.session_id.clone(), job.state.clone()));
                let prune = !std::mem::replace(&mut pruned, true);
                let done = tokio::task::spawn_blocking(move || {
                    if prune {
                        prune_daily(&job.dir);
                    }
                    write_job(&job);
                })
                .await;
                if let Err(err) = done {
                    pi_ext_sdk::warn!("deferred state write failed: {err}");
                }
            }
        });
        Self { jobs }
    }
}

fn write_job(job: &Job) {
    let mut doc = document(&job.state, &job.session_id, &job.cwd);
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    doc["updatedAt"] = json!(at);
    let file = job.dir.join(format!("{}.json", job.session_id));
    let temp = job.dir.join(format!(".{}.json.tmp", job.session_id));
    let result = std::fs::create_dir_all(&job.dir)
        .and_then(|()| std::fs::write(&temp, format!("{doc:#}\n")))
        .and_then(|()| std::fs::rename(&temp, &file));
    if let Err(err) = result {
        pi_ext_sdk::warn!("cannot write {}: {err}", file.display());
    }
}

/// Hands the state of the session in `host`'s snapshot to the writer, once a prompt ran.
/// Sessions that never prompt, such as a host's probes, write nothing.
pub(crate) fn write(host: &Host, state: &Shared) {
    let Some(session_id) = host.snapshot().and_then(|s| s.session_id.clone()) else {
        return;
    };
    if session_id.is_empty() || session_id.contains(['/', '\\']) || session_id.starts_with('.') {
        return;
    }
    let mut session = lock(state);
    let Some(snapshot) = Snapshot::of(&session) else {
        return;
    };
    let job = Job {
        dir: dir(&host.agent_dir()),
        session_id,
        cwd: host.cwd(),
        state: snapshot,
    };
    session
        .live
        .get_or_insert_with(Writer::start)
        .jobs
        .send_replace(Some(job));
}

/// [`prune`], at most once a day across processes: `.pruned` in the directory records the last run.
fn prune_daily(dir: &Path) {
    let marker = dir.join(".pruned");
    let recent = std::fs::metadata(&marker)
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| SystemTime::now().duration_since(at).unwrap_or_default() < DAY);
    if recent {
        return;
    }
    if let Err(err) = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&marker, b"")) {
        pi_ext_sdk::warn!("cannot write {}: {err}", marker.display());
        return;
    }
    prune(dir);
}

/// Removes state files in `dir` not written for 14 days.
pub(crate) fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| now.duration_since(modified).unwrap_or_default() > KEEP);
        if stale && entry.path().extension().is_some_and(|ext| ext == "json") {
            if let Err(err) = std::fs::remove_file(entry.path()) {
                pi_ext_sdk::warn!("cannot remove {}: {err}", entry.path().display());
            }
        }
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
