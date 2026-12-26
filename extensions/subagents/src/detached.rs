//! Detached `async` calls in the extension: the launch, and the tracker that adopts the calls of
//! the current session from disk. The tracker keeps the run table and the bus events current,
//! turns a cancel into a stop command, and sends each call's `subagent-notify` once across pi
//! restarts.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use pi_ext_sdk::prelude::*;

use crate::actions::{NOTIFY_TYPE, notify_message, wake_data};
use crate::app::App;
use crate::call::{self, Call, CallRun, Claim, Claimed, Report, RunReport};
use crate::jobs::{
    Launch, Prepared, START_CHANNEL, STOP_CHANNEL, TODO_SCOPE_CHANNEL, scope_payload,
    start_payload, stop_payload,
};
use crate::messaging::WAKE_CHANNEL;
use crate::runner::DETACH_FLAG;
use crate::runs::{Run, Status};
use crate::spawn::Caller;
use crate::store;

const TICK: Duration = Duration::from_millis(500);
/// A runner whose heartbeat is older than this, without `result.json`, has stopped.
const STALE_MS: u64 = 30_000;
/// How long a heartbeat must stay stale while this process ticks without a pause, so that after
/// a sleep of the machine the runner has time to write a new one.
const STALE_CONFIRM: Duration = Duration::from_secs(5);
/// A call is adopted once its runner wrote `run.json`, or this long after the launch.
const ADOPT_AFTER_MS: u64 = 10_000;
/// A run directory without `call.json` this old never gets one.
const PLAIN_AFTER: Duration = Duration::from_secs(60);
const RETRY_MAX: Duration = Duration::from_secs(30);
/// pi saves a message it accepted before it is idle again, so a sent message that is not in the
/// session after pi was idle this long was lost.
const LOST_AFTER: Duration = Duration::from_secs(10);
const RUNNER_STOPPED: &str = "the background runner stopped before the run finished";

/// Starts the prepared runs as one detached call: `call.json`, then `pi-rust-ext subagents
/// --detach`. Gives the runs back when the session has no id, the extension does not run from
/// the `pi-rust-ext` binary, or the runner does not start; the caller then runs them in this
/// process.
pub async fn launch(
    app: &App,
    caller: &Caller,
    launch: &Launch,
    prepared: Vec<Prepared>,
    mode: &str,
) -> std::result::Result<(), Vec<Prepared>> {
    let Some(exe) = app.runner.clone() else {
        return Err(prepared);
    };
    let snapshot = &caller.snapshot;
    let Some(session_id) = snapshot.session_id.clone().filter(|id| !id.is_empty()) else {
        return Err(prepared);
    };
    let host = &caller.host;
    let transcripts = launch.transcripts == crate::config::Transcripts::Project && launch.trusted;
    let runs: Vec<CallRun> = prepared
        .iter()
        .map(|p| {
            let run = app.runs.get(&p.id);
            CallRun {
                id: p.id.clone(),
                agent: p.meta.agent.clone(),
                task: p.meta.task.clone(),
                session_file: p.meta.session_file.clone(),
                spec: p.spec.clone(),
                meta: Some(p.meta.clone()),
                verify: p.gates.verify.clone(),
                soft_turns: p.gates.wrap_up.as_ref().map(|w| w.soft_turns),
                grace_turns: launch.grace_turns,
                transcripts: transcripts.then(|| p.meta.cwd.clone()),
                notes: run.map(|r| r.notes).unwrap_or_default(),
            }
        })
        .collect();
    let call = Call {
        version: call::VERSION,
        session_id,
        session_file: snapshot.session_file.clone(),
        mode: mode.to_owned(),
        created_ms: call::now_ms(),
        max_parallel: launch.max_background,
        runs,
        slots: Some(launch.slots.clone()),
        max_background: launch.max_background,
        mailbox: Some(crate::messaging::mailbox_root(&launch.agent_dir)),
        async_dir: prepared.first().map(|p| launch.runs_root.join(&p.id)),
    };
    let dir = call.dir();
    store::write_status(&dir, &call.runs(None));
    if let Err(err) = start_runner(&exe, &dir, &call).await {
        pi_ext_sdk::warn!("cannot start the subagents runner, so the runs stay in pi: {err}");
        let _ = std::fs::remove_file(dir.join(call::CALL_FILE));
        return Err(prepared);
    }
    let mut events = Vec::new();
    for run in &call.runs {
        app.runs.update(&run.id, |known| {
            known.detached = true;
            known.async_dir.clone_from(&dir);
        });
        events.push((START_CHANNEL, start_payload(&run.id, &run.agent)));
        let label = format!("{}: {}", run.agent, crate::runs::first_line(&run.task, 60));
        events.push((
            TODO_SCOPE_CHANNEL,
            scope_payload(&run.id, &label, "running", Value::Null),
        ));
    }
    let (app, host) = (app.clone(), host.clone());
    tokio::spawn(async move {
        crate::active_work::publish(&app, &host, false).await;
        for (channel, data) in events {
            emit(&host, channel, data).await;
        }
    });
    Ok(())
}

async fn start_runner(exe: &Path, dir: &Path, call: &Call) -> std::result::Result<(), String> {
    call::write_json(&dir.join(call::CALL_FILE), call).map_err(|err| err.to_string())?;
    let output = tokio::process::Command::new(exe)
        .args([crate::NAME, DETACH_FLAG])
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

async fn emit(host: &Host, channel: &str, data: Value) {
    if let Err(err) = host.emit(channel, data).await {
        pi_ext_sdk::debug!("{channel} emit failed: {}", err.message());
    }
}

/// Adopts and follows the detached calls of the current session until shutdown.
pub async fn serve(app: App, host: Host) -> Result<()> {
    let mut tracker = Tracker::default();
    loop {
        tracker.tick(&app, &host).await;
        tokio::time::sleep(TICK).await;
    }
}

#[derive(Default)]
struct Tracker {
    /// Followed calls by async id.
    calls: BTreeMap<String, Tracked>,
    /// Run directories that hold no undelivered call of `session`.
    skip: HashSet<String>,
    session: Option<String>,
    last_tick: Option<SystemTime>,
}

struct Tracked {
    dir: PathBuf,
    call: Call,
    report: Option<Report>,
    /// `result.json` arrived, or the runner stopped without one.
    finished: bool,
    stale_since: Option<SystemTime>,
    /// Runs whose stop command is written.
    stopping: HashSet<String>,
    claim: Option<Held>,
    retry_at: Instant,
    backoff: Duration,
    /// Since when pi is idle while the sent message is not in the session.
    idle_since: Option<Instant>,
    /// Since when the notice waits for its batch.
    ready_since: Option<Instant>,
}

enum Step {
    Done,
    Wait,
    Send,
}

/// The notify claim of this process.
struct Held {
    claim: Claim,
    refreshed: Instant,
}

impl Tracker {
    async fn tick(&mut self, app: &App, host: &Host) {
        let now = SystemTime::now();
        // A pause of this process (a sleep of the machine) restarts the stale heartbeat checks.
        let paused = self
            .last_tick
            .and_then(|last| now.duration_since(last).ok())
            .is_some_and(|gap| gap > STALE_CONFIRM);
        self.last_tick = Some(now);
        let session = host.snapshot().and_then(|s| s.session_id.clone());
        let session = session.filter(|id| !id.is_empty());
        if session != self.session {
            self.skip.clear();
            self.session.clone_from(&session);
        }
        let root = store::runs_root(&host.agent_dir());
        let adopted = match &session {
            Some(session) => self.adopt(app, host, &root, session).await,
            None => false,
        };
        let config = app.config(host);
        let keep = config.max_recent_runs;
        let ids: Vec<String> = self.calls.keys().cloned().collect();
        let mut ready = Vec::new();
        for id in ids {
            let Some(tracked) = self.calls.get_mut(&id) else {
                continue;
            };
            if !tracked.dir.join(call::CALL_FILE).exists() {
                self.calls.remove(&id);
                continue;
            }
            tracked.refresh(app, host, keep, paused).await;
            let current = session.as_deref() == Some(tracked.call.session_id.as_str());
            if !(tracked.finished && current) {
                continue;
            }
            match tracked.step(host).await {
                Step::Done => {
                    self.calls.remove(&id);
                    self.skip.insert(id);
                }
                Step::Wait => {}
                Step::Send => ready.push(id),
            }
        }
        self.send_batch(app, host, ready, Duration::from_millis(config.batch_ms))
            .await;
        let waiting = self
            .calls
            .values()
            .filter(|t| {
                t.finished
                    && session.as_deref() == Some(t.call.session_id.as_str())
                    && t.claim
                        .as_ref()
                        .is_none_or(|held| held.claim.sent_ms.is_none())
            })
            .count();
        app.set_detached_waiting(waiting);
        if adopted {
            crate::active_work::publish(app, host, false).await;
        }
    }

    /// Sends one notice for the ready detached calls and the waiting in-process calls, once the
    /// newest of them is a batch window old (or the oldest waited four windows).
    async fn send_batch(&mut self, app: &App, host: &Host, ready: Vec<String>, window: Duration) {
        let mut since: Vec<Instant> = ready
            .iter()
            .filter_map(|id| self.calls.get(id).and_then(|t| t.ready_since))
            .collect();
        since.extend(app.outbox.ages());
        let (Some(oldest), Some(newest)) = (since.iter().min(), since.iter().max()) else {
            return;
        };
        if newest.elapsed() < window && oldest.elapsed() < window * 4 {
            return;
        }
        let mut runs = Vec::new();
        let mut mode = "single";
        for id in &ready {
            if let Some(tracked) = self.calls.get(id) {
                let call_runs = tracked.call.runs(tracked.report.as_ref());
                if tracked.call.mode == "parallel" {
                    mode = "parallel";
                }
                runs.extend(call_runs);
            }
        }
        let local = app.outbox.take_ready(Duration::ZERO, true);
        if let Some((local_runs, local_mode)) = &local {
            runs.extend(local_runs.iter().cloned());
            if *local_mode == "parallel" {
                mode = "parallel";
            }
        }
        if runs.is_empty() {
            return;
        }
        if runs.len() > 1 {
            mode = "parallel";
        }
        crate::actions::send_results(host, &runs).await;
        let local_ids: HashSet<String> = local
            .iter()
            .flat_map(|(r, _)| r.iter().map(|run| run.id.clone()))
            .collect();
        let mut sent = true;
        let mut unsent_local = Vec::new();
        for group in crate::actions::by_outcome(runs) {
            let group_mode = if group.len() > 1 { "parallel" } else { mode };
            match host.send_message(notify_message(&group, group_mode)).await {
                Ok(()) => emit(host, WAKE_CHANNEL, wake_data("subagents")).await,
                Err(err) => {
                    pi_ext_sdk::debug!("subagent result not delivered yet: {}", err.message());
                    sent = false;
                    unsent_local
                        .extend(group.into_iter().filter(|run| local_ids.contains(&run.id)));
                }
            }
        }
        if let Some((_, local_mode)) = local {
            app.outbox.push(unsent_local, local_mode);
        }
        for id in ready {
            if let Some(tracked) = self.calls.get_mut(&id) {
                tracked.sent(sent);
            }
        }
    }

    /// Follows the undelivered calls of `session` in `root`; `true` when it adopted one. Their
    /// runs enter the table with the runner's last state, still running, so a run that ended
    /// while no extension followed it ends at the next refresh with its bus events. The child's
    /// todo state goes out again, since it may have changed while pi was down.
    async fn adopt(&mut self, app: &App, host: &Host, root: &Path, session: &str) -> bool {
        let Ok(entries) = std::fs::read_dir(root) else {
            return false;
        };
        let mut adopted = false;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.calls.contains_key(&name) || self.skip.contains(&name) {
                continue;
            }
            let dir = entry.path();
            let Some(call) = call::read_call(&dir) else {
                let old = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                    .is_some_and(|age| age > PLAIN_AFTER);
                if old || dir.join(call::CALL_FILE).exists() {
                    self.skip.insert(name);
                }
                continue;
            };
            if call.session_id != session || call.async_id() != name || call::delivered(&dir) {
                self.skip.insert(name);
                continue;
            }
            let started = dir.join(call::STATE_FILE).exists()
                || dir.join(call::RESULT_FILE).exists()
                || call::now_ms().saturating_sub(call.created_ms) > ADOPT_AFTER_MS;
            if !started {
                continue;
            }
            let report = call::read_report(&dir).map(|(report, _)| report);
            let runs = call.runs(report.as_ref());
            for run in &runs {
                let status = if run.status == Status::Queued {
                    Status::Queued
                } else {
                    Status::Running
                };
                app.runs.insert(Run {
                    status,
                    finished: None,
                    ..run.clone()
                });
            }
            pi_ext_sdk::debug!("adopted the detached subagent call {name}");
            self.calls.insert(name, Tracked::new(dir, call));
            adopted = true;
            for run in runs.iter().filter(|run| run.status.is_active()) {
                if let Some(todo) = &run.progress.todo {
                    let scope = scope_payload(&run.id, &run.label(), "running", todo.clone());
                    emit(host, TODO_SCOPE_CHANNEL, scope).await;
                }
            }
        }
        if adopted {
            app.start_widget(host);
        }
        adopted
    }
}

impl Tracked {
    fn new(dir: PathBuf, call: Call) -> Tracked {
        Tracked {
            dir,
            call,
            report: None,
            finished: false,
            stale_since: None,
            stopping: HashSet::new(),
            claim: None,
            retry_at: Instant::now(),
            backoff: TICK,
            idle_since: None,
            ready_since: None,
        }
    }

    /// Writes stop commands for cancelled runs, reads the runner's state, and applies it to the
    /// run table.
    async fn refresh(&mut self, app: &App, host: &Host, keep: usize, paused: bool) {
        if !self.finished {
            for run in &self.call.runs {
                let cancelled = app
                    .runs
                    .get(&run.id)
                    .is_some_and(|r| r.status.is_active() && r.cancel.is_cancelled());
                if cancelled && !self.stopping.contains(&run.id) {
                    match call::request_stop(&self.dir, &run.id) {
                        Ok(()) => {
                            self.stopping.insert(run.id.clone());
                        }
                        Err(err) => pi_ext_sdk::warn!("cannot stop run {}: {err}", run.id),
                    }
                }
            }
            if let Some((report, last)) = call::read_report(&self.dir) {
                self.report = Some(report);
                self.finished = last;
            }
            if !self.finished && self.runner_stopped(paused) {
                self.report = Some(self.failed_report());
                self.finished = true;
                store::write_status(&self.dir, &self.call.runs(self.report.as_ref()));
            }
        }
        for run in self.call.runs(self.report.as_ref()) {
            apply(app, host, &run, keep).await;
        }
    }

    /// Whether the heartbeat stayed stale for [`STALE_CONFIRM`] without a pause.
    fn runner_stopped(&mut self, paused: bool) -> bool {
        let beat = self
            .report
            .as_ref()
            .map_or(self.call.created_ms, |report| report.heartbeat_ms);
        if paused || call::now_ms().saturating_sub(beat) <= STALE_MS {
            self.stale_since = None;
            return false;
        }
        let now = SystemTime::now();
        let since = *self.stale_since.get_or_insert(now);
        now.duration_since(since)
            .is_ok_and(|stale| stale >= STALE_CONFIRM)
    }

    /// The last state with each running run failed.
    fn failed_report(&self) -> Report {
        let mut report = self.report.clone().unwrap_or_default();
        report.runs = self
            .call
            .runs(self.report.as_ref())
            .into_iter()
            .map(|mut run| {
                if run.status.is_active() {
                    run.status = Status::Failed;
                    run.finished = Some(Instant::now());
                    run.progress.error = Some(RUNNER_STOPPED.into());
                }
                RunReport::of(&run)
            })
            .collect();
        report
    }

    /// Whether the notice of a finished call must go out now. It goes out once: `notify.done`
    /// ends it for every process, a message already in the session counts as sent, and only the
    /// holder of `notify.claim` sends. A message that pi accepted during a turn only waits in
    /// pi's queue, so `notify.done` follows only once the message is in the session entries.
    async fn step(&mut self, host: &Host) -> Step {
        if call::delivered(&self.dir) {
            return Step::Done;
        }
        if self.claim.is_none() {
            let me = Claim::mine();
            let mut held = Held {
                claim: me.clone(),
                refreshed: Instant::now(),
            };
            match call::claim(&self.dir, &me) {
                Claimed::Busy => return Step::Wait,
                Claimed::Fresh => {}
                // The last holder ran in this pi (a `/reload`), so its message waits in the queue.
                Claimed::TakenOver(Some(stale))
                    if stale.sent_ms.is_some() && stale.pi_pid == me.pi_pid =>
                {
                    held.claim.sent_ms = stale.sent_ms;
                    call::refresh_claim(&self.dir, &held.claim);
                }
                Claimed::TakenOver(_) => {}
            }
            self.claim = Some(held);
        }
        let Some(held) = self.claim.as_mut() else {
            return Step::Wait;
        };
        if held.refreshed.elapsed() >= call::HEARTBEAT {
            if !call::refresh_claim(&self.dir, &held.claim) {
                self.claim = None;
                return Step::Wait;
            }
            held.refreshed = Instant::now();
        }
        let sent = held.claim.sent_ms.is_some();
        if sent && !host.is_idle().await.unwrap_or(false) {
            self.idle_since = None;
            return Step::Wait;
        }
        if !sent && Instant::now() < self.retry_at {
            return Step::Wait;
        }
        match self.saved(host).await {
            Some(true) => {
                return if self.mark_delivered() {
                    Step::Done
                } else {
                    Step::Wait
                };
            }
            Some(false) if !sent => {}
            Some(false) => {
                let idle = *self.idle_since.get_or_insert_with(Instant::now);
                if idle.elapsed() < LOST_AFTER {
                    return Step::Wait;
                }
                pi_ext_sdk::warn!(
                    "the subagent result {} was lost; sending it again",
                    self.call.async_id()
                );
                self.idle_since = None;
            }
            None => return Step::Wait,
        }
        self.ready_since.get_or_insert_with(Instant::now);
        Step::Send
    }

    /// Records the send of the batch that held this call.
    fn sent(&mut self, ok: bool) {
        if ok {
            self.ready_since = None;
            if let Some(held) = self.claim.as_mut() {
                held.claim.sent_ms = Some(call::now_ms());
                call::refresh_claim(&self.dir, &held.claim);
                held.refreshed = Instant::now();
            }
        } else {
            self.retry_at = Instant::now() + self.backoff;
            self.backoff = (self.backoff * 2).min(RETRY_MAX);
        }
    }

    /// Whether the session holds a `subagent-notify` message for a run of this call; `None`
    /// when pi does not answer.
    async fn saved(&self, host: &Host) -> Option<bool> {
        let entries = host.entries().await.ok()?;
        let ids: HashSet<&str> = self.call.runs.iter().map(|run| run.id.as_str()).collect();
        let notifies = entries.iter().filter(|entry| {
            entry["type"] == "custom_message" && entry["customType"] == NOTIFY_TYPE
        });
        let mut runs =
            notifies.flat_map(|entry| entry["details"]["runs"].as_array().into_iter().flatten());
        Some(runs.any(|run| run["id"].as_str().is_some_and(|id| ids.contains(id))))
    }

    fn mark_delivered(&mut self) -> bool {
        match call::mark_delivered(&self.dir) {
            Ok(()) => true,
            Err(err) => {
                pi_ext_sdk::warn!(
                    "cannot write {}: {err}",
                    self.dir.join(call::DONE_FILE).display()
                );
                false
            }
        }
    }
}

/// Applies the runner's state of `run` to the run table and emits the bus events of the
/// change: the child's todo state, and when the run ended, the active work, its final scope,
/// and `subagents:stop`.
async fn apply(app: &App, host: &Host, run: &Run, keep: usize) {
    let Some(old) = app.runs.get(&run.id) else {
        return;
    };
    app.runs.update(&run.id, |known| {
        known.progress = run.progress.clone();
        known.stderr.clone_from(&run.stderr);
        known.exit_code = run.exit_code;
        known.model.clone_from(&run.model);
        if run.worktree.is_some() {
            known.worktree.clone_from(&run.worktree);
        }
        for note in &run.notes {
            if !known.notes.contains(note) {
                known.notes.push(note.clone());
            }
        }
    });
    if old.status == Status::Queued && run.status == Status::Running {
        app.runs.start(&run.id);
        crate::bus::run_event(app, host, "run.started", &run.id);
    }
    let delta = crate::stream::Usage {
        input: run
            .progress
            .usage
            .input
            .saturating_sub(old.progress.usage.input),
        output: run
            .progress
            .usage
            .output
            .saturating_sub(old.progress.usage.output),
        cache_read: run
            .progress
            .usage
            .cache_read
            .saturating_sub(old.progress.usage.cache_read),
        cache_write: run
            .progress
            .usage
            .cache_write
            .saturating_sub(old.progress.usage.cache_write),
        cost: (run.progress.usage.cost - old.progress.usage.cost).max(0.0),
    };
    if delta.tokens() > 0 {
        crate::bus::usage_event(app, host, &run.id, &delta);
    }
    let ended = old.status.is_active() && !run.status.is_active();
    if ended {
        app.runs.finish(&run.id, run.status, keep);
        app.runs
            .update(&run.id, |known| known.finished = run.finished);
    }
    if run.progress.todo != old.progress.todo
        && let Some(todo) = &run.progress.todo
    {
        let scope = scope_payload(&run.id, &run.label(), "running", todo.clone());
        emit(host, TODO_SCOPE_CHANNEL, scope).await;
    }
    if !ended {
        return;
    }
    crate::active_work::publish(app, host, false).await;
    let scope = scope_payload(&run.id, &run.label(), run.status.as_str(), Value::Null);
    emit(host, TODO_SCOPE_CHANNEL, scope).await;
    let output = run.progress.output();
    let stop = stop_payload(&run.id, &run.agent, run.status, &output);
    emit(host, STOP_CHANNEL, stop).await;
    crate::bus::run_event(app, host, "run.finished", &run.id);
}
