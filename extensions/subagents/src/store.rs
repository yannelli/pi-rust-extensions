//! Run directories under `<agentDir>/ext/subagents/runs`: child session files, the async
//! `status.json`, and removal of old run directories.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pi_ext_sdk::prelude::*;

use crate::runs::{Run, Status};

pub const RETENTION: Duration = Duration::from_secs(14 * 24 * 60 * 60);
pub const STATUS_FILE: &str = "status.json";

pub fn runs_root(agent_dir: &Path) -> PathBuf {
    agent_dir.join("ext/subagents/runs")
}

pub fn session_file(root: &Path, run_id: &str) -> PathBuf {
    root.join(run_id).join("session.jsonl")
}

/// Makes the directory of a new run and returns its id. The directory must not exist, so an id
/// that another process made too (same clock and counter) goes to one process only.
pub fn claim_run_dir(root: &Path, mut next_id: impl FnMut() -> String) -> std::io::Result<String> {
    std::fs::create_dir_all(root)?;
    let mut attempts = 0;
    loop {
        let id = next_id();
        match std::fs::create_dir(root.join(&id)) {
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && attempts < 1000 => {
                attempts += 1;
            }
            result => return result.map(|()| id),
        }
    }
}

/// Deletes run directories in `root` last modified more than `max_age` ago, except the runs of
/// detached calls that run or wait for their notify.
pub fn prune(root: &Path, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let dirs: Vec<std::fs::DirEntry> = entries.flatten().collect();
    let kept: HashSet<String> = dirs
        .iter()
        .flat_map(|entry| crate::call::undelivered_runs(&entry.path()))
        .collect();
    let now = SystemTime::now();
    for entry in dirs {
        if kept.contains(entry.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        let expired = entry
            .metadata()
            .ok()
            .filter(|meta| meta.is_dir())
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > max_age);
        if expired && let Err(err) = std::fs::remove_dir_all(entry.path()) {
            pi_ext_sdk::warn!("cannot remove {}: {err}", entry.path().display());
        }
    }
}

/// `running` until every run ends, then `complete`, `stopped` (any cancelled), or `failed`.
pub fn call_state(runs: &[Run]) -> &'static str {
    if runs.iter().any(|r| r.status.is_active()) {
        "running"
    } else if runs.iter().all(|r| r.status == Status::Completed) {
        "complete"
    } else if runs.iter().any(|r| r.status == Status::Cancelled) {
        "stopped"
    } else {
        "failed"
    }
}

pub fn step_status(status: Status) -> &'static str {
    match status {
        Status::Running => "running",
        Status::Queued => "queued",
        Status::Completed => "completed",
        Status::Failed => "failed",
        Status::Cancelled => "stopped",
    }
}

pub fn status_json(runs: &[Run]) -> Value {
    let steps: Vec<Value> = runs
        .iter()
        .map(|r| {
            json!({ "agent": r.agent, "status": step_status(r.status), "sessionFile": r.session_file })
        })
        .collect();
    json!({ "state": call_state(runs), "steps": steps })
}

/// Writes `<dir>/status.json` through a rename, so readers see a whole file.
pub fn write_status(dir: &Path, runs: &[Run]) {
    let path = dir.join(STATUS_FILE);
    let written = crate::registry::write_atomic(&path, &status_json(runs).to_string());
    if let Err(err) = written {
        pi_ext_sdk::warn!("cannot write {}: {err}", path.display());
    }
}

pub const STATE_FILE: &str = "state.json";
pub const CONTROL_DIR: &str = "control";
pub const STATE_VERSION: u64 = 1;

/// The public state of a run for other programs, such as the Paseo plugin: the run fields of
/// the bus events, its run directory, the writing process, and wall-clock times.
pub fn state_json(run: &Run, run_dir: &Path) -> Value {
    let mut state = crate::bus::run_json(run);
    if let Some(map) = state.as_object_mut() {
        map.remove("durationMs");
        map.insert("v".into(), json!(STATE_VERSION));
        map.insert("runDir".into(), json!(run_dir));
        map.insert("asyncDir".into(), json!(run.call_dir()));
        map.insert("createdMs".into(), json!(run.created_ms));
        let finished = run.finished.map(crate::call::ms_at);
        map.insert("finishedMs".into(), json!(finished));
        map.insert("pid".into(), json!(std::process::id()));
        map.insert("output".into(), json!(run.progress.output()));
        map.insert("task".into(), json!(run.task));
    }
    state
}

/// Writes `<run dir>/state.json` for each run whose state changed since the last call.
#[derive(Default)]
pub struct StateFiles {
    written: std::collections::HashMap<String, String>,
}

/// Writes `<run dir>/state.json` of one run at once, for a lifecycle change: a short run in a
/// child process can end before the next pass of [`serve`].
pub fn write_state(root: &Path, run: &Run) {
    let dir = root.join(&run.id);
    if !dir.is_dir() {
        return;
    }
    let text = state_json(run, &dir).to_string();
    if let Err(err) = crate::registry::write_atomic(&dir.join(STATE_FILE), &text) {
        pi_ext_sdk::debug!("cannot write the state of {}: {err}", run.id);
    }
}

impl StateFiles {
    pub fn write(&mut self, root: &Path, runs: &[Run]) {
        for run in runs {
            let dir = root.join(&run.id);
            if !dir.is_dir() {
                continue;
            }
            let text = state_json(run, &dir).to_string();
            if self.written.get(&run.id) == Some(&text) {
                continue;
            }
            match crate::registry::write_atomic(&dir.join(STATE_FILE), &text) {
                Ok(()) => drop(self.written.insert(run.id.clone(), text)),
                Err(err) => pi_ext_sdk::debug!("cannot write the state of {}: {err}", run.id),
            }
        }
        let ids: HashSet<&str> = runs.iter().map(|r| r.id.as_str()).collect();
        self.written.retain(|id, _| ids.contains(id.as_str()));
    }
}

/// Keeps the `state.json` of this process's runs current and applies the control files of every
/// active run, until shutdown. Detached runs get theirs from the runner.
pub async fn serve(app: crate::app::App, host: Host) -> Result<()> {
    tokio::spawn(async move {
        let mut files = StateFiles::default();
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let root = runs_root(&host.agent_dir());
            let runs = app.runs.all();
            let own: Vec<Run> = runs.iter().filter(|r| !r.detached).cloned().collect();
            files.write(&root, &own);
            for run in runs.iter().filter(|r| r.status.is_active()) {
                if take_control(&root, &run.id, "stop") {
                    app.runs.cancel(&run.id);
                }
                if take_control(&root, &run.id, "background") {
                    crate::actions::background(&app, &host, std::slice::from_ref(&run.id));
                }
            }
        }
    });
    Ok(())
}

/// The control files other programs drop into `<run dir>/control/`: `stop` and `background`.
/// Each is taken (removed) when it is read.
pub fn take_control(root: &Path, id: &str, name: &str) -> bool {
    let file = root.join(id).join(CONTROL_DIR).join(name);
    file.exists() && std::fs::remove_file(&file).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::Runs;

    #[test]
    fn state_files_change_only_with_the_run_and_controls_are_taken_once() {
        let root = std::env::temp_dir().join(format!("subagents-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut run = Run::new("sa1", "build", "Fix it", true);
        run.handle = "build-1".into();
        std::fs::create_dir_all(root.join("sa1")).unwrap();
        let mut files = StateFiles::default();
        files.write(&root, std::slice::from_ref(&run));
        let file = root.join("sa1").join(STATE_FILE);
        let state: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            (
                state["v"].as_u64(),
                state["handle"].as_str(),
                state["status"].as_str()
            ),
            (Some(1), Some("build-1"), Some("running"))
        );
        assert_eq!(state["runDir"], json!(root.join("sa1")));
        std::fs::remove_file(&file).unwrap();
        files.write(&root, std::slice::from_ref(&run));
        assert!(!file.exists(), "unchanged state is not written again");
        run.progress.turns = 2;
        files.write(&root, std::slice::from_ref(&run));
        assert!(file.exists());
        std::fs::create_dir_all(root.join("sa1/control")).unwrap();
        std::fs::write(root.join("sa1/control/stop"), "").unwrap();
        assert!(take_control(&root, "sa1", "stop"));
        assert!(!take_control(&root, "sa1", "stop"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn runs_with(statuses: &[Status]) -> Vec<Run> {
        let runs = Runs::default();
        for status in statuses {
            let id = runs.next_id();
            runs.insert(Run::new(&id, "explore", "t", true));
            if !status.is_active() {
                runs.finish(&id, *status, 10);
            }
        }
        runs.all()
    }

    #[test]
    fn call_state_follows_the_runs() {
        use Status::*;
        let cases: [(&[Status], &str); 5] = [
            (&[Running, Completed], "running"),
            (&[Completed, Completed], "complete"),
            (&[Completed, Failed], "failed"),
            (&[Failed, Cancelled], "stopped"),
            (&[Cancelled], "stopped"),
        ];
        for (statuses, state) in cases {
            assert_eq!(call_state(&runs_with(statuses)), state, "{statuses:?}");
        }
        let steps = status_json(&runs_with(&[Cancelled, Failed]))["steps"].clone();
        assert_eq!(steps[0]["status"], "stopped");
        assert_eq!(steps[1]["status"], "failed");
    }

    #[cfg(unix)]
    #[test]
    fn prune_removes_only_old_run_directories() {
        use crate::call::{CALL_FILE, mark_delivered};
        let root = std::env::temp_dir().join(format!("subagents-prune-{}", std::process::id()));
        let names = ["old", "new", "call", "call-run", "done"];
        let [old, new, call, call_run, done] = names.map(|name| root.join(name));
        let detached = json!({ "runs": [{ "id": "call" }, { "id": "call-run" }] });
        for dir in [&call, &done] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(CALL_FILE), detached.to_string()).unwrap();
        }
        mark_delivered(&done).unwrap();
        let past = SystemTime::now() - RETENTION - Duration::from_secs(60);
        for dir in [&old, &new, &call, &call_run, &done] {
            std::fs::create_dir_all(dir).unwrap();
            if dir != &new {
                std::fs::File::open(dir)
                    .unwrap()
                    .set_modified(past)
                    .unwrap();
            }
        }
        prune(&root, RETENTION);
        assert!(!old.exists() && !done.exists());
        assert!(new.exists() && call.exists() && call_run.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn run_ids_do_not_collide_across_processes() {
        let root = std::env::temp_dir().join(format!("subagents-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claim = |root: std::path::PathBuf| {
            // A fresh `Runs` per thread stands for a process: its own counter, the same clock.
            std::thread::spawn(move || {
                let runs = Runs::default();
                let ids: Vec<String> = (0..50)
                    .map(|_| claim_run_dir(&root, || runs.next_id()).unwrap())
                    .collect();
                ids
            })
        };
        let threads: Vec<_> = (0..4).map(|_| claim(root.clone())).collect();
        let ids: Vec<String> = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect();
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), 200);
        assert!(ids.iter().all(|id| root.join(id).is_dir()));
        // Two processes that make the same first id: the second one moves on to its next id.
        let mut first = ["sa1", "sa2"].into_iter().map(String::from);
        let mut second = ["sa1", "sa3"].into_iter().map(String::from);
        let claimed = claim_run_dir(&root, || first.next().unwrap()).unwrap();
        assert_eq!(claimed, "sa1");
        let claimed = claim_run_dir(&root, || second.next().unwrap()).unwrap();
        assert_eq!(claimed, "sa3");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
