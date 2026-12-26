//! Running and recent child runs, shared by the tool, the widgets, the fleet, and `/agents`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pi_ext_sdk::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::stream::Progress;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Waiting for a slot of its pool.
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Running => "running",
            Status::Completed => "completed",
            Status::Failed => "failed",
            Status::Cancelled => "cancelled",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Status::Queued => "\u{25cc}",
            Status::Running => "\u{25d0}",
            Status::Completed => "\u{2713}",
            Status::Failed => "\u{2717}",
            Status::Cancelled => "\u{2298}",
        }
    }

    /// Queued or running.
    pub fn is_active(self) -> bool {
        matches!(self, Status::Queued | Status::Running)
    }
}

/// The git worktree a run works in, and the branch its changes go to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    /// The repository the worktree belongs to.
    pub repo: PathBuf,
    /// The commit with the run's changes, once made.
    pub commit: Option<String>,
}

/// The facts of a run that do not change while it runs, written to `<run dir>/meta.json` so a
/// later process can resume it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunMeta {
    pub id: String,
    pub handle: String,
    pub agent: String,
    pub task: String,
    pub cwd: PathBuf,
    pub session_file: PathBuf,
    /// The session id or the run id of the agent that started the run.
    pub owner: String,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub color: Option<String>,
    pub resumed_from: Option<String>,
    pub workflow: Option<String>,
    pub worktree: Option<Worktree>,
    pub created_ms: u64,
    /// The Todo Tree task the run is assigned to.
    pub todo_id: Option<u64>,
    /// The parent's tool call that started the run.
    pub tool_call_id: Option<String>,
    pub workflow_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub id: String,
    /// The name for `@` mentions, such as `explore-2`.
    pub handle: String,
    pub agent: String,
    pub task: String,
    pub background: bool,
    pub status: Status,
    /// When the run was queued; `running_since` is when it got its slot.
    pub started: Instant,
    pub running_since: Option<Instant>,
    pub finished: Option<Instant>,
    pub progress: Progress,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub cancel: CancellationToken,
    /// The child's pi session file.
    pub session_file: PathBuf,
    /// A runner process runs the child, so the run outlives this process.
    pub detached: bool,
    pub cwd: PathBuf,
    pub color: Option<String>,
    pub owner: String,
    pub resumed_from: Option<String>,
    pub workflow: Option<String>,
    pub worktree: Option<Worktree>,
    /// Turns before the wrap-up warning.
    pub soft_turns: Option<u32>,
    pub grace_turns: u32,
    pub wrap_up_sent: bool,
    /// Warnings of the call, such as a fallback agent or a model outside the scope.
    pub notes: Vec<String>,
    pub created_ms: u64,
    pub todo_id: Option<u64>,
    /// The parent's tool call that started the run.
    pub tool_call_id: Option<String>,
    /// The name of the workflow that started the run, beside its id in `workflow`.
    pub workflow_name: Option<String>,
    /// The directory of the background call the run belongs to (`asyncDir`): its first run's
    /// directory, with `status.json`. Empty for a foreground run.
    pub async_dir: PathBuf,
    /// The run is a child of a `status: "batch"`/`"started"` result, whose readers (Paseo)
    /// settle it from a `subagent_result` message.
    pub batch_child: bool,
}

impl Run {
    pub fn new(id: &str, agent: &str, task: &str, background: bool) -> Run {
        Run {
            id: id.to_owned(),
            handle: id.to_owned(),
            agent: agent.to_owned(),
            task: task.to_owned(),
            background,
            status: Status::Running,
            started: Instant::now(),
            running_since: Some(Instant::now()),
            finished: None,
            progress: Progress::default(),
            stderr: String::new(),
            exit_code: None,
            model: None,
            thinking: None,
            cancel: CancellationToken::new(),
            session_file: PathBuf::new(),
            detached: false,
            cwd: PathBuf::new(),
            color: None,
            owner: String::new(),
            resumed_from: None,
            workflow: None,
            worktree: None,
            soft_turns: None,
            grace_turns: 0,
            wrap_up_sent: false,
            notes: Vec::new(),
            created_ms: now_ms(),
            todo_id: None,
            tool_call_id: None,
            workflow_name: None,
            async_dir: PathBuf::new(),
            batch_child: false,
        }
    }

    pub fn from_meta(meta: &RunMeta, background: bool) -> Run {
        Run {
            handle: meta.handle.clone(),
            session_file: meta.session_file.clone(),
            cwd: meta.cwd.clone(),
            owner: meta.owner.clone(),
            model: meta.model.clone(),
            thinking: meta.thinking.clone(),
            color: meta.color.clone(),
            resumed_from: meta.resumed_from.clone(),
            workflow: meta.workflow.clone(),
            worktree: meta.worktree.clone(),
            created_ms: meta.created_ms,
            todo_id: meta.todo_id,
            tool_call_id: meta.tool_call_id.clone(),
            workflow_name: meta.workflow_name.clone(),
            ..Run::new(&meta.id, &meta.agent, &meta.task, background)
        }
    }

    pub fn meta(&self) -> RunMeta {
        RunMeta {
            id: self.id.clone(),
            handle: self.handle.clone(),
            agent: self.agent.clone(),
            task: self.task.clone(),
            cwd: self.cwd.clone(),
            session_file: self.session_file.clone(),
            owner: self.owner.clone(),
            model: self.model.clone(),
            thinking: self.thinking.clone(),
            color: self.color.clone(),
            resumed_from: self.resumed_from.clone(),
            workflow: self.workflow.clone(),
            worktree: self.worktree.clone(),
            created_ms: self.created_ms,
            todo_id: self.todo_id,
            tool_call_id: self.tool_call_id.clone(),
            workflow_name: self.workflow_name.clone(),
        }
    }

    pub fn dir(&self) -> &Path {
        self.session_file.parent().unwrap_or(Path::new(""))
    }

    /// The call directory Paseo and other readers know the run by.
    pub fn call_dir(&self) -> &Path {
        if self.async_dir.as_os_str().is_empty() {
            self.dir()
        } else {
            &self.async_dir
        }
    }

    /// Time since the run got its slot, or since it was queued while it waits.
    pub fn elapsed(&self) -> Duration {
        let from = self.running_since.unwrap_or(self.started);
        self.finished
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(from)
    }

    pub fn label(&self) -> String {
        format!("{}: {}", self.agent, first_line(&self.task, 60))
    }

    /// The text the parent gets: the child's answer, or the failure reason, then the notes.
    pub fn result_text(&self) -> String {
        let output = self.progress.output();
        let mut text = match self.status {
            Status::Completed if output.is_empty() => "(no output)".into(),
            Status::Completed => output,
            Status::Cancelled => join_nonempty("Cancelled.", &output),
            Status::Failed => {
                let reason = self.progress.error.clone().unwrap_or_else(|| {
                    let tail = tail_lines(&self.stderr, 8);
                    match self.exit_code {
                        Some(code) => format!("pi exited with code {code}. {tail}"),
                        None => format!("pi stopped. {tail}"),
                    }
                });
                join_nonempty(&format!("Failed: {}", reason.trim()), &output)
            }
            Status::Queued => "Queued.".into(),
            Status::Running => output,
        };
        if let Some(limit) = &self.progress.limit {
            text = format!("{text}\n\n[{limit}; the answer may be partial]");
        }
        if let Some(tree) = &self.worktree {
            let commit = tree
                .commit
                .as_deref()
                .map_or(String::new(), |c| format!(" at {c}"));
            text = format!("{text}\n\n[changes on branch {}{commit}]", tree.branch);
        }
        for note in &self.notes {
            text = format!("{text}\n\n[{note}]");
        }
        text
    }

    /// The child's todo progress, from its last `todo` or `todo_tree` result.
    pub fn todo(&self) -> Option<crate::stream::TodoProgress> {
        self.progress
            .todo
            .as_ref()
            .and_then(crate::stream::todo_progress)
    }

    /// Own usage plus the usage of the run's children.
    pub fn total_usage(&self) -> crate::stream::Usage {
        self.progress.usage.plus(&self.progress.nested)
    }
}

#[derive(Clone, Default)]
pub struct Runs {
    inner: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    runs: Vec<Run>,
    next: u64,
    /// Handles given per agent, for the next number.
    handles: std::collections::HashMap<String, u32>,
}

impl Runs {
    /// A new run id: `sa`, the clock in hex, and a counter of this process. Another process can
    /// make the same id; `store::claim_run_dir` makes it unique.
    pub fn next_id(&self) -> String {
        let mut state = self.lock();
        state.next += 1;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        format!("sa{:x}{}", millis % 0xff_ffff, state.next)
    }

    /// `wanted` when free, else `<agent>-<n>` with the next free number.
    pub fn next_handle(&self, agent: &str, wanted: Option<&str>) -> String {
        let mut state = self.lock();
        let taken = |state: &State, handle: &str| {
            state
                .runs
                .iter()
                .any(|r| r.handle.eq_ignore_ascii_case(handle) || r.id == handle)
        };
        if let Some(wanted) = wanted
            .map(crate::registry::sanitize_name)
            .filter(|w| !w.is_empty())
            && !taken(&state, &wanted)
        {
            return wanted;
        }
        loop {
            let n = state.handles.entry(agent.to_owned()).or_insert(0);
            *n += 1;
            let handle = format!("{agent}-{n}");
            if !taken(&state, &handle) {
                return handle;
            }
        }
    }

    /// Gives `handle` to a new run that continues the run `from`; the old run keeps its id.
    pub fn take_handle(&self, from: &str, handle: &str) -> String {
        let mut state = self.lock();
        if let Some(old) = state.runs.iter_mut().find(|r| r.id == from) {
            old.handle = old.id.clone();
        }
        let taken = state
            .runs
            .iter()
            .any(|r| r.handle.eq_ignore_ascii_case(handle));
        drop(state);
        if taken {
            self.next_handle(handle, None)
        } else {
            handle.to_owned()
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds `run`; `false` when a run with its id is already there.
    pub fn insert(&self, run: Run) -> bool {
        let mut state = self.lock();
        let known = state.runs.iter().any(|known| known.id == run.id);
        if !known {
            state.runs.push(run);
        }
        !known
    }

    pub fn update<R>(&self, id: &str, change: impl FnOnce(&mut Run) -> R) -> Option<R> {
        let mut state = self.lock();
        state.runs.iter_mut().find(|run| run.id == id).map(change)
    }

    pub fn get(&self, id: &str) -> Option<Run> {
        self.update(id, |run| run.clone())
    }

    /// The run with this id or handle (any case), newest first.
    pub fn find(&self, key: &str) -> Option<Run> {
        let key = key.trim().trim_start_matches('@');
        let state = self.lock();
        let by_id = state.runs.iter().find(|r| r.id == key);
        by_id
            .or_else(|| {
                state
                    .runs
                    .iter()
                    .rev()
                    .find(|r| r.handle.eq_ignore_ascii_case(key))
            })
            .cloned()
    }

    pub fn all(&self) -> Vec<Run> {
        self.lock().runs.clone()
    }

    /// Marks a queued run running.
    pub fn start(&self, id: &str) {
        self.update(id, |run| {
            if run.status == Status::Queued {
                run.status = Status::Running;
                run.running_since = Some(Instant::now());
            }
        });
    }

    pub fn finish(&self, id: &str, status: Status, keep: usize) {
        let mut state = self.lock();
        if let Some(run) = state.runs.iter_mut().find(|run| run.id == id) {
            run.status = status;
            run.finished = Some(Instant::now());
        }
        let finished = state.runs.iter().filter(|r| !r.status.is_active()).count();
        let mut excess = finished.saturating_sub(keep);
        state.runs.retain(|run| {
            let drop = excess > 0 && !run.status.is_active();
            excess -= usize::from(drop);
            !drop
        });
    }

    /// Cancels a queued or running run; `false` when it is neither.
    pub fn cancel(&self, id: &str) -> bool {
        self.update(id, |run| {
            let active = run.status.is_active();
            run.cancel.cancel();
            active
        })
        .unwrap_or(false)
    }

    /// Moves a foreground run to the background; `false` when it is not an active foreground run.
    pub fn to_background(&self, id: &str) -> bool {
        self.update(id, |run| {
            let moved = run.status.is_active() && !run.background;
            run.background = true;
            moved
        })
        .unwrap_or(false)
    }

    /// Whether a run of this process is active; detached runs do not count.
    pub fn any_in_process_running(&self) -> bool {
        let state = self.lock();
        let mut in_process = state.runs.iter().filter(|run| !run.detached);
        in_process.any(|run| run.status.is_active())
    }

    /// Whether any background run is active.
    pub fn any_background_active(&self) -> bool {
        let state = self.lock();
        state
            .runs
            .iter()
            .any(|r| r.background && r.status.is_active())
    }

    /// Cancels the runs of this process. Detached runs go on in their runner.
    pub fn cancel_in_process(&self) {
        let state = self.lock();
        for run in state.runs.iter().filter(|run| !run.detached) {
            run.cancel.cancel();
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn first_line(text: &str, max: usize) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}\u{2026}")
    } else {
        line.to_owned()
    }
}

pub fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.trim().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn join_nonempty(head: &str, body: &str) -> String {
    if body.trim().is_empty() {
        head.to_owned()
    } else {
        format!("{head}\n\n{body}")
    }
}

pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 3600 {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

/// `12.3k`, `1.2M`, `950`.
pub fn format_tokens(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{:.1}k", tokens as f64 / 1_000.0),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_count_per_agent_and_respect_wanted_names() {
        let runs = Runs::default();
        let a = runs.next_handle("explore", None);
        let mut run = Run::new("sa1", "explore", "t", false);
        run.handle = a.clone();
        runs.insert(run);
        assert_eq!(a, "explore-1");
        assert_eq!(runs.next_handle("explore", None), "explore-2");
        assert_eq!(
            runs.next_handle("build", Some("Auth Review")),
            "auth-review"
        );
        assert_eq!(runs.next_handle("explore", Some("explore-1")), "explore-3");
        assert_eq!(runs.find("@EXPLORE-1").map(|r| r.id), Some("sa1".into()));
        assert_eq!(runs.find("sa1").map(|r| r.handle), Some("explore-1".into()));
    }

    #[test]
    fn queued_runs_count_as_active_and_move_to_background() {
        let runs = Runs::default();
        let mut run = Run::new("sa1", "build", "t", false);
        run.status = Status::Queued;
        runs.insert(run);
        assert!(runs.any_in_process_running());
        assert!(runs.to_background("sa1"));
        assert!(!runs.to_background("sa1"));
        runs.start("sa1");
        assert_eq!(runs.get("sa1").unwrap().status, Status::Running);
        assert!(runs.cancel("sa1"));
        runs.finish("sa1", Status::Cancelled, 5);
        assert!(!runs.cancel("sa1"));
    }

    #[test]
    fn numbers_format_compactly() {
        assert_eq!(format_tokens(950), "950");
        assert_eq!(format_tokens(12_345), "12.3k");
        assert_eq!(format_tokens(2_500_000), "2.5M");
        assert_eq!(format_duration(Duration::from_secs(3725)), "1h02m");
    }
}
