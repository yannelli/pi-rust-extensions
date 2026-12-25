//! Scheduled background runs: cron expressions, intervals, and one-shot times. Each session has
//! `<agentDir>/ext/subagents/schedules/<session id>.json`, read and written under a file lock, so
//! two pi processes on one session never start the same run twice. A schedule whose time passed
//! while pi was not running fires once when the session loads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pi_ext_clock::{Trigger, lock};
use pi_ext_sdk::prelude::*;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::spawn::{self, Caller, Origin, Request, TaskRequest};

const LOCK_WAIT: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleParam {
    pub cron: Option<String>,
    pub every: Option<String>,
    #[serde(rename = "in")]
    pub after: Option<String>,
    pub at: Option<String>,
    pub max_runs: Option<u32>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub trigger: Trigger,
    pub next_ms: i64,
    #[serde(default)]
    pub runs: u32,
    #[serde(default)]
    pub max_runs: Option<u32>,
    pub tasks: Vec<TaskRequest>,
    pub created_ms: i64,
    #[serde(default)]
    pub last_ms: Option<i64>,
    /// The run ids of the last start.
    #[serde(default)]
    pub last_runs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub schedules: Vec<Entry>,
}

/// Whether the scheduler loop runs.
#[derive(Clone, Default)]
pub struct Schedules(Arc<AtomicBool>);

pub fn path(agent_dir: &Path, session: Option<&str>) -> PathBuf {
    let name = session.filter(|s| !s.is_empty()).unwrap_or("no-session");
    agent_dir
        .join("ext/subagents/schedules")
        .join(format!("{name}.json"))
}

fn session_path(host: &Host) -> PathBuf {
    let session = host.snapshot().and_then(|s| s.session_id.clone());
    path(&host.agent_dir(), session.as_deref())
}

fn new_id() -> String {
    format!("sch{:x}", pi_ext_clock::now_ms() % 0xff_ffff_ffff)
}

/// Adds a schedule for `request` and says when it first fires.
pub fn create(
    file: &Path,
    param: &ScheduleParam,
    request: &Request,
    now: i64,
) -> std::result::Result<Entry, String> {
    let zone = pi_ext_clock::local_cached();
    let trigger = Trigger::from_input(
        param.at.as_deref(),
        param.after.as_deref(),
        param.every.as_deref(),
        param.cron.as_deref(),
        now,
        zone,
    )?;
    let next_ms = trigger
        .next_after(now, zone)
        .ok_or("The schedule never fires.")?;
    let entry = Entry {
        id: new_id(),
        name: param.name.clone().filter(|n| !n.trim().is_empty()),
        trigger,
        next_ms,
        runs: 0,
        max_runs: param.max_runs.filter(|n| *n > 0),
        tasks: request.tasks.clone(),
        created_ms: now,
        last_ms: None,
        last_runs: Vec::new(),
    };
    let saved = entry.clone();
    lock::update_json(file, LOCK_WAIT, |book: &mut Book| {
        book.schedules.push(saved);
        (true, ())
    })
    .map_err(|err| format!("Cannot save the schedule: {err}"))?;
    Ok(entry)
}

/// Removes the schedule `id` (or name); `false` when there is none.
pub fn cancel(file: &Path, id: &str) -> std::io::Result<bool> {
    lock::update_json(file, LOCK_WAIT, |book: &mut Book| {
        let before = book.schedules.len();
        book.schedules
            .retain(|e| e.id != id && e.name.as_deref() != Some(id));
        let removed = book.schedules.len() != before;
        (removed, removed)
    })
}

/// Takes the schedules due at `now` and moves them on: a one-shot or spent schedule goes, a
/// repeating one gets its next time after `now`.
pub fn take_due(file: &Path, now: i64) -> std::io::Result<Vec<Entry>> {
    if !file.exists() {
        return Ok(Vec::new());
    }
    let zone = pi_ext_clock::local_cached();
    lock::update_json(file, LOCK_WAIT, |book: &mut Book| {
        let mut due = Vec::new();
        let mut keep = Vec::new();
        for mut entry in book.schedules.drain(..) {
            if entry.next_ms > now {
                keep.push(entry);
                continue;
            }
            entry.runs += 1;
            entry.last_ms = Some(now);
            let spent = entry.max_runs.is_some_and(|max| entry.runs >= max);
            let next = entry
                .trigger
                .next_after(now, zone)
                .filter(|_| entry.trigger.is_repeating());
            due.push(entry.clone());
            if let (Some(next), false) = (next, spent) {
                entry.next_ms = next;
                keep.push(entry);
            }
        }
        book.schedules = keep;
        (!due.is_empty(), due)
    })
}

pub fn read(file: &Path) -> std::io::Result<Book> {
    lock::load_json(file)
}

/// Starts the due schedules of the current session every second while scheduling is on.
pub async fn serve(app: App, host: Host) -> Result<()> {
    if app.schedules.0.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    tokio::spawn(async move {
        let mut reported: Option<String> = None;
        loop {
            tokio::time::sleep(TICK).await;
            if !app.config(&host).scheduling {
                continue;
            }
            let file = session_path(&host);
            let due = match take_due(&file, pi_ext_clock::now_ms()) {
                Ok(due) => {
                    reported = None;
                    due
                }
                Err(err) => {
                    let text = format!("Schedules are paused: {err}");
                    if reported.as_deref() != Some(text.as_str()) {
                        pi_ext_sdk::warn!("subagents: {text}");
                        if host.has_ui() {
                            let _ = host.notify_warning(text.clone()).await;
                        }
                        reported = Some(text);
                    }
                    continue;
                }
            };
            for entry in due {
                fire(&app, &host, &file, entry).await;
            }
        }
    });
    Ok(())
}

async fn fire(app: &App, host: &Host, file: &Path, entry: Entry) {
    let request = Request {
        tasks: entry.tasks.clone(),
        background: Some(true),
        mode: if entry.tasks.len() > 1 {
            "parallel"
        } else {
            "single"
        },
        workflow: None,
    };
    let label = entry.name.clone().unwrap_or_else(|| entry.id.clone());
    match spawn::spawn(app, Caller::new(host, Origin::Schedule), request).await {
        Ok(outcome) => {
            let ids = outcome.ids.clone();
            let _ = lock::update_json(file, LOCK_WAIT, |book: &mut Book| {
                let found = book.schedules.iter_mut().find(|e| e.id == entry.id);
                let changed = found.is_some();
                if let Some(known) = found {
                    known.last_runs.clone_from(&ids);
                }
                (changed, ())
            });
            crate::bus::emit(
                app,
                host,
                "schedule.fired",
                json!({ "schedule": entry.id, "name": entry.name, "runs": ids }),
            );
            if host.has_ui() {
                let _ = host
                    .notify_info(format!("Schedule {label} started {}", ids.join(", ")))
                    .await;
            }
        }
        Err(err) => {
            pi_ext_sdk::warn!("subagents: schedule {label} could not start: {err}");
            if host.has_ui() {
                let _ = host
                    .notify_warning(format!("Schedule {label} could not start: {err}"))
                    .await;
            }
        }
    }
}

fn describe(entry: &Entry) -> String {
    let zone = pi_ext_clock::local_cached();
    let what: Vec<String> = entry
        .tasks
        .iter()
        .map(|t| {
            format!(
                "{}: {}",
                t.agent.as_deref().unwrap_or("explore"),
                crate::runs::first_line(&t.task, 50)
            )
        })
        .collect();
    let runs = match entry.max_runs {
        Some(max) => format!(", run {} of {max}", entry.runs),
        None => String::new(),
    };
    format!(
        "{}{} · {} · next {}{runs} · {}",
        entry.id,
        entry
            .name
            .as_ref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default(),
        entry.trigger.describe(zone),
        pi_ext_clock::format_local(entry.next_ms, zone),
        what.join("; ")
    )
}

pub fn create_result(
    app: &App,
    host: &Host,
    param: &ScheduleParam,
    request: &Request,
    origin: Origin,
) -> ToolResult {
    let config = app.config(host);
    if !config.scheduling {
        return ToolResult::error("Scheduling is off (config scheduling: false).");
    }
    if origin == Origin::Model
        && config.block_main_spawn
        && !crate::command::Nesting::from_env().is_child()
    {
        return ToolResult::error(
            "The main agent cannot start subagents here (blockMainSpawn is on).",
        );
    }
    let file = session_path(host);
    match create(&file, param, request, pi_ext_clock::now_ms()) {
        Ok(entry) => {
            crate::bus::emit(
                app,
                host,
                "schedule.created",
                json!({ "schedule": entry.id, "name": entry.name }),
            );
            ToolResult::text(format!(
                "Scheduled {}. The runs start in the background and their results arrive as messages. \
Cancel with action unschedule and id {}.",
                describe(&entry),
                entry.id
            ))
            .details(json!({ "schedule": entry }))
        }
        Err(err) => ToolResult::error(err),
    }
}

pub fn list_result(_app: &App, host: &Host) -> ToolResult {
    let book = match read(&session_path(host)) {
        Ok(book) => book,
        Err(err) => return ToolResult::error(format!("Cannot read the schedules: {err}")),
    };
    if book.schedules.is_empty() {
        return ToolResult::text("No schedules in this session.");
    }
    let lines: Vec<String> = book
        .schedules
        .iter()
        .map(|e| format!("- {}", describe(e)))
        .collect();
    ToolResult::text(lines.join("\n")).details(json!({ "schedules": book.schedules }))
}

pub fn cancel_result(app: &App, host: &Host, id: Option<&str>) -> ToolResult {
    let Some(id) = id else {
        return ToolResult::error("unschedule needs `id`.");
    };
    match cancel(&session_path(host), id) {
        Ok(true) => {
            crate::bus::emit(app, host, "schedule.cancelled", json!({ "schedule": id }));
            ToolResult::text(format!("Cancelled schedule {id}."))
        }
        Ok(false) => ToolResult::error(format!("No schedule {id}.")),
        Err(err) => ToolResult::error(format!("Cannot change the schedules: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            tasks: vec![TaskRequest {
                agent: Some("explore".into()),
                task: "Check CI".into(),
                ..TaskRequest::default()
            }],
            background: Some(true),
            mode: "single",
            workflow: None,
        }
    }

    #[test]
    fn schedules_fire_once_per_due_time_and_expire() {
        let dir = std::env::temp_dir().join(format!("subagents-sched-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("s.json");
        let now = 1_800_000_000_000;
        let every = ScheduleParam {
            every: Some("15m".into()),
            max_runs: Some(2),
            ..ScheduleParam::default()
        };
        let repeating = create(&file, &every, &request(), now).unwrap();
        assert_eq!(repeating.next_ms, now + 15 * 60_000);
        let once = ScheduleParam {
            after: Some("5m".into()),
            ..ScheduleParam::default()
        };
        create(&file, &once, &request(), now).unwrap();
        assert!(take_due(&file, now + 60_000).unwrap().is_empty());
        assert_eq!(take_due(&file, now + 5 * 60_000).unwrap().len(), 1);
        assert_eq!(read(&file).unwrap().schedules.len(), 1);
        assert_eq!(take_due(&file, now + 15 * 60_000).unwrap().len(), 1);
        assert!(
            take_due(&file, now + 15 * 60_000).unwrap().is_empty(),
            "no second fire"
        );
        assert_eq!(take_due(&file, now + 30 * 60_000).unwrap()[0].runs, 2);
        assert!(
            read(&file).unwrap().schedules.is_empty(),
            "spent after max runs"
        );
        std::fs::write(&file, "{damaged").unwrap();
        let err = create(&file, &every, &request(), now).unwrap_err();
        assert!(err.contains("not valid JSON"), "{err}");
        assert!(take_due(&file, now + 60 * 60_000).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{damaged",
            "a damaged file stays as it is"
        );
        std::fs::remove_file(&file).unwrap();
        let bad = ScheduleParam {
            every: Some("10s".into()),
            ..ScheduleParam::default()
        };
        assert!(create(&file, &bad, &request(), now).is_err());
        let none = ScheduleParam::default();
        assert!(create(&file, &none, &request(), now).is_err());
        let cron = ScheduleParam {
            cron: Some("0 9 * * 1-5".into()),
            name: Some("standup".into()),
            ..ScheduleParam::default()
        };
        create(&file, &cron, &request(), now).unwrap();
        assert!(cancel(&file, "standup").unwrap());
        assert!(!cancel(&file, "standup").unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_processes_do_not_fire_the_same_schedule() {
        let dir = std::env::temp_dir().join(format!("subagents-sched2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("s.json");
        let now = 1_800_000_000_000;
        let once = ScheduleParam {
            after: Some("1m".into()),
            ..ScheduleParam::default()
        };
        create(&file, &once, &request(), now).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let file = file.clone();
                std::thread::spawn(move || take_due(&file, now + 60_000).unwrap().len())
            })
            .collect();
        let fired: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
        assert_eq!(fired, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
