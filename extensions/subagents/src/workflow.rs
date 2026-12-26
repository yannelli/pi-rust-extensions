//! Scripted workflows: JavaScript files that start and combine agent runs with `agent`, `parallel`,
//! `pipeline`, verification gates, schema checks, and nested workflows. Scripts run in the
//! sandboxed interpreter of `pi-ext-script`: no I/O, clock, or randomness besides these functions,
//! so a script with the same agent answers does the same thing.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use pi_ext_script::{Json, Limits, RunOptions};
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{CancellationToken, DeliverAs};

use crate::app::App;
use crate::spawn::Origin;
use crate::workflow_host::{FUNCTIONS, WorkflowHost};

pub const TOOL: &str = "subagent_workflow";
pub const FLAG: &str = "subagent-workflow";
pub const MESSAGE_TYPE: &str = "subagent-workflow";
pub const SKILL: &str = "subagent-workflows";
const KEEP: usize = 20;

pub const DOCS: &str = include_str!("../docs/workflows.md");

/// A workflow script and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub description: String,
    pub code: String,
    /// `global`, `project`, `package <name>`, or `inline`.
    pub origin: String,
    pub path: Option<PathBuf>,
}

/// The first `//` comment lines of a script.
fn description(code: &str) -> String {
    let lines: Vec<&str> = code
        .lines()
        .map(str::trim)
        .take_while(|l| l.starts_with("//"))
        .map(|l| l.trim_start_matches('/').trim())
        .collect();
    lines.join(" ")
}

fn scripts(dir: &Path, origin: &str) -> Vec<Source> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "js"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| source_of(&path, origin))
        .collect()
}

fn source_of(path: &Path, origin: &str) -> Option<Source> {
    let code = std::fs::read_to_string(path).ok()?;
    let name = crate::registry::sanitize_name(&path.file_stem()?.to_string_lossy());
    Some(Source {
        name,
        description: description(&code),
        code,
        origin: origin.to_owned(),
        path: Some(path.to_owned()),
    })
}

pub fn global_dir(agent_dir: &Path) -> PathBuf {
    agent_dir.join("ext/subagents/workflows")
}

pub fn project_dir(project_base: &Path) -> PathBuf {
    pi_ext_sdk::paths::project_path(project_base, "ext/subagents/workflows")
}

/// Package workflows, then global, then project; a later one with the same name wins.
pub fn sources(app: &App, host: &Host) -> Vec<Source> {
    let config = app.config(host);
    let trusted = crate::app::project_trusted(host);
    let mut out: Vec<Source> = Vec::new();
    let mut add = |found: Vec<Source>| {
        for source in found {
            out.retain(|s| s.name != source.name);
            out.push(source);
        }
    };
    if config.package_workflows {
        let dirs = crate::packages::package_dirs(&host.agent_dir(), &host.cwd(), trusted);
        let files = crate::packages::files(&dirs, crate::packages::Kind::Workflows);
        add(files
            .into_iter()
            .filter_map(|f| {
                let source = source_of(&f.path, &format!("package {}", f.package))?;
                crate::packages::allowed(&config.package_allow, &f.package, &source.name)
                    .then_some(source)
            })
            .collect());
    }
    add(scripts(&global_dir(&host.agent_dir()), "global"));
    if trusted {
        add(scripts(&project_dir(&host.project_dir()), "project"));
    }
    out
}

pub fn find(app: &App, host: &Host, name: &str) -> Option<Source> {
    let wanted = crate::registry::sanitize_name(name);
    let found = sources(app, host).into_iter().find(|s| s.name == wanted);
    found.or_else(|| {
        let path = PathBuf::from(name);
        let path = if path.is_absolute() {
            path
        } else {
            host.cwd().join(path)
        };
        (path.extension().is_some_and(|e| e == "js") && path.is_file())
            .then(|| source_of(&path, "file"))
            .flatten()
    })
}

pub fn list(app: &App, host: &Host) -> Vec<Value> {
    sources(app, host)
        .iter()
        .map(|s| json!({ "name": s.name, "description": s.description, "origin": s.origin, "path": s.path }))
        .collect()
}

#[derive(Debug, Clone)]
pub struct WorkflowRun {
    pub id: String,
    pub name: String,
    pub status: crate::runs::Status,
    pub background: bool,
    pub started: Instant,
    pub finished: Option<Instant>,
    pub log: Vec<String>,
    pub runs: Vec<String>,
    pub result: Option<Json>,
    pub error: Option<String>,
    pub cancel: CancellationToken,
}

impl WorkflowRun {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "status": self.status, "background": self.background,
            "durationMs": self.finished.unwrap_or_else(Instant::now).saturating_duration_since(self.started).as_millis() as u64,
            "log": self.log, "runs": self.runs, "result": self.result, "error": self.error,
        })
    }
}

/// The workflow runs of this process.
#[derive(Clone, Default)]
pub struct Workflows(Arc<Mutex<Vec<WorkflowRun>>>);

impl Workflows {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<WorkflowRun>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn insert(&self, run: WorkflowRun) {
        let mut runs = self.lock();
        runs.push(run);
        let finished = runs.iter().filter(|r| !r.status.is_active()).count();
        let mut excess = finished.saturating_sub(KEEP);
        runs.retain(|r| {
            let drop = excess > 0 && !r.status.is_active();
            excess -= usize::from(drop);
            !drop
        });
    }

    pub fn get(&self, id: &str) -> Option<WorkflowRun> {
        self.lock().iter().find(|r| r.id == id).cloned()
    }

    pub fn all(&self) -> Vec<WorkflowRun> {
        self.lock().clone()
    }

    pub fn log(&self, id: &str, line: &str) {
        if let Some(run) = self.lock().iter_mut().find(|r| r.id == id) {
            run.log.push(line.to_owned());
        }
    }

    pub fn add_runs(&self, id: &str, ids: &[String]) {
        if let Some(run) = self.lock().iter_mut().find(|r| r.id == id) {
            run.runs.extend(ids.iter().cloned());
        }
    }

    fn finish(&self, id: &str, result: Result<Json, String>) {
        if let Some(run) = self.lock().iter_mut().find(|r| r.id == id) {
            run.finished = Some(Instant::now());
            match result {
                Ok(value) => {
                    run.status = crate::runs::Status::Completed;
                    run.result = Some(value);
                }
                Err(err) => {
                    run.status = if run.cancel.is_cancelled() {
                        crate::runs::Status::Cancelled
                    } else {
                        crate::runs::Status::Failed
                    };
                    run.error = Some(err);
                }
            }
        }
    }

    pub fn stop(&self, id: &str) -> bool {
        let runs = self.lock();
        match runs.iter().find(|r| r.id == id && r.status.is_active()) {
            Some(run) => {
                run.cancel.cancel();
                true
            }
            None => false,
        }
    }
}

/// Runs `code` with `input` on this thread; the result or the error text.
pub fn execute(host: &mut WorkflowHost, code: &str, input: Json) -> Result<Json, String> {
    let program = pi_ext_script::compile(code).map_err(|e| format!("syntax error at {e}"))?;
    let cwd = host.cwd.display().to_string();
    let options = RunOptions {
        globals: vec![
            ("input", input),
            ("env", json!({ "cwd": cwd, "workflow": host.workflow })),
        ],
        host_functions: FUNCTIONS.to_vec(),
        limits: Limits::default(),
    };
    pi_ext_script::run(&program, host, options).map_err(|e| e.to_string())
}

/// Whether the workflow tool is on: the `workflows` key, else on unless another extension has a
/// `workflow` tool (the workflows extension).
pub async fn enabled(app: &App, host: &Host) -> bool {
    match app.config(host).workflows {
        Some(on) => on,
        None => {
            let tools = host.all_tools().await.unwrap_or_default();
            !tools.iter().any(|t| t["name"] == "workflow")
        }
    }
}

/// The skill directory for `workflowDocs: skill`, written on first use.
pub fn skill_dir(agent_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = agent_dir.join("ext/subagents/skills");
    let file = dir.join(SKILL).join("SKILL.md");
    let text = format!(
        "---\nname: {SKILL}\ndescription: The script API of the {TOOL} tool: agent, job, parallel, pipeline, verify, sh, validate, workflow.\n---\n\n{DOCS}"
    );
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        crate::registry::write_atomic(&file, &text)?;
    }
    Ok(dir)
}

/// The deferred context entry for `workflowDocs: deferred`.
pub fn docs_entry() -> Value {
    json!({
        "kind": "doc",
        "name": "subagent workflow script API",
        "description": "How to write scripts for the subagent_workflow tool.",
        "usage": DOCS,
        "exposure": "deferred",
    })
}

/// Starts a workflow; a background one reports with a message, a foreground one returns its
/// result.
pub async fn start(
    app: &App,
    host: &Host,
    source: Source,
    input: Json,
    background: bool,
    cancel: CancellationToken,
    tool_call: Option<String>,
) -> (String, tokio::task::JoinHandle<Result<Json, String>>) {
    let id = format!("wf{}", app.runs.next_id().trim_start_matches("sa"));
    app.workflows.insert(WorkflowRun {
        id: id.clone(),
        name: source.name.clone(),
        status: crate::runs::Status::Running,
        background,
        started: Instant::now(),
        finished: None,
        log: Vec::new(),
        runs: Vec::new(),
        result: None,
        error: None,
        cancel: cancel.clone(),
    });
    crate::bus::emit(
        app,
        host,
        "workflow.started",
        json!({ "id": id, "name": source.name, "background": background }),
    );
    let mut script_host = WorkflowHost {
        app: app.clone(),
        host: host.clone(),
        runtime: tokio::runtime::Handle::current(),
        workflow: id.clone(),
        background,
        cancel: cancel.clone(),
        depth: 0,
        cwd: host.cwd(),
        tool_call,
        name: source.name.clone(),
    };
    let code = source.code.clone();
    let (app2, host2, id2, name) = (app.clone(), host.clone(), id.clone(), source.name.clone());
    let handle = tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || execute(&mut script_host, &code, input))
            .await
            .unwrap_or_else(|err| Err(format!("the workflow stopped: {err}")));
        if result.is_err() {
            for run in app2.workflows.get(&id2).map(|w| w.runs).unwrap_or_default() {
                app2.runs.cancel(&run);
            }
        }
        app2.workflows.finish(&id2, result.clone());
        let summary = app2
            .workflows
            .get(&id2)
            .map(|w| w.to_json())
            .unwrap_or_default();
        crate::bus::emit(&app2, &host2, "workflow.finished", summary.clone());
        if background {
            let text = report_text(&name, &id2, &result);
            let message = CustomMessage::new(MESSAGE_TYPE, text)
                .display(true)
                .details(summary)
                .deliver_as(DeliverAs::FollowUp)
                .trigger_turn(true);
            crate::actions::deliver_with_retry(&host2, message, "subagents").await;
        }
        result
    });
    (id, handle)
}

pub fn report_text(name: &str, id: &str, result: &Result<Json, String>) -> String {
    match result {
        Ok(value) => format!(
            "Workflow **{name}** ({id}) finished.\n\n```json\n{}\n```",
            serde_json::to_string_pretty(value).unwrap_or_default()
        ),
        Err(err) => format!("Workflow **{name}** ({id}) failed: {err}"),
    }
}

pub fn source_from(
    app: &App,
    host: &Host,
    name: Option<&str>,
    script: Option<&str>,
) -> Result<Source, String> {
    match (
        script.filter(|s| !s.trim().is_empty()),
        name.filter(|n| !n.trim().is_empty()),
    ) {
        (Some(code), name) => Ok(Source {
            name: name.unwrap_or("inline").to_owned(),
            description: description(code),
            code: code.to_owned(),
            origin: "inline".into(),
            path: None,
        }),
        (None, Some(name)) => find(app, host, name).ok_or_else(|| {
            let known: Vec<String> = sources(app, host).into_iter().map(|s| s.name).collect();
            format!(
                "No workflow {name}. Saved workflows: {}.",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )
        }),
        (None, None) => Err("Pass `name` or `script`.".into()),
    }
}

/// `workflows.run` of RPC and the CLI flag: starts in the background, returns the id.
pub async fn start_from_params(
    app: &App,
    host: &Host,
    params: &Value,
    _origin: Origin,
) -> Result<Value, String> {
    let source = source_from(
        app,
        host,
        params["name"].as_str(),
        params["script"].as_str(),
    )?;
    pi_ext_script::compile(&source.code).map_err(|e| format!("syntax error at {e}"))?;
    let background = params["async"]
        .as_bool()
        .or(params["background"].as_bool())
        .unwrap_or(true);
    let (id, handle) = start(
        app,
        host,
        source,
        params["input"].clone(),
        background,
        CancellationToken::new(),
        None,
    )
    .await;
    if background {
        return Ok(json!({ "id": id, "background": true }));
    }
    let result = handle.await.unwrap_or_else(|err| Err(err.to_string()))?;
    Ok(json!({ "id": id, "result": result }))
}

pub fn status_json(app: &App, id: Option<&str>) -> Value {
    match id {
        Some(id) => app
            .workflows
            .get(id)
            .map(|w| w.to_json())
            .unwrap_or(Value::Null),
        None => {
            json!({ "workflows": app.workflows.all().iter().map(WorkflowRun::to_json).collect::<Vec<_>>() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_come_from_leading_comments() {
        assert_eq!(
            description("// Review a PR\n// in two passes\nreturn 1"),
            "Review a PR in two passes"
        );
        assert_eq!(description("return 1"), "");
    }

    #[test]
    fn docs_cover_every_function() {
        for name in FUNCTIONS {
            assert!(
                DOCS.contains(&format!("`{name}(")),
                "the docs do not cover {name}"
            );
        }
    }
}
