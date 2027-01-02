//! The script host of workflows: the functions a workflow script calls. The interpreter runs on
//! a blocking thread; each function waits on the async runtime for the runs it starts.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use pi_ext_script::{Cx, Host as ScriptHost, Json, ScriptError, Val};
use pi_ext_sdk::CancellationToken;
use serde_json::json;
use tokio::runtime::Handle;

use crate::app::App;
use crate::runs::{Run, Status};
use crate::spawn::{self, Caller, Origin, Request, TaskRequest};

pub const FUNCTIONS: [&str; 9] = [
    "agent", "job", "parallel", "pipeline", "sh", "verify", "validate", "workflow", "log",
];
const MAX_NESTING: u32 = 3;
const SH_TIMEOUT: Duration = Duration::from_secs(600);

pub struct WorkflowHost {
    pub app: App,
    pub host: pi_ext_sdk::Host,
    pub runtime: Handle,
    pub workflow: String,
    pub background: bool,
    pub cancel: CancellationToken,
    pub depth: u32,
    pub cwd: std::path::PathBuf,
    /// The `subagent_workflow` tool call that started the workflow.
    pub tool_call: Option<String>,
    /// The workflow's name, beside its id in `workflow`.
    pub name: String,
}

fn arg(args: &[Val], i: usize, cx: &Cx<'_>) -> Result<Json, ScriptError> {
    args.get(i).map_or(Ok(Json::Null), |v| cx.to_json(v))
}

fn is_job(value: &Json) -> bool {
    value["__job"] == true
}

/// A job spec from `agent(type, task, opts)` arguments.
fn job_of(agent: &Json, task: &Json, opts: &Json) -> Result<Json, String> {
    let agent = agent.as_str().ok_or("the agent type must be a string")?;
    let task = task
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .ok_or("the task must be a non-empty string")?;
    let mut job = if opts.is_object() {
        opts.clone()
    } else {
        json!({})
    };
    job["__job"] = json!(true);
    job["agent"] = json!(agent);
    job["task"] = json!(task);
    Ok(job)
}

fn task_of(job: &Json) -> Result<TaskRequest, String> {
    let mut job = job.clone();
    if let Some(map) = job.as_object_mut() {
        map.remove("__job");
        map.remove("allowFailure");
    }
    serde_json::from_value(job).map_err(|err| format!("bad agent options: {err}"))
}

/// The script's view of a finished run.
pub fn result_json(run: &Run, schema: Option<&Json>) -> Json {
    let output = run.progress.output();
    let structured = run.progress.structured.clone().or_else(|| {
        schema.and_then(|_| {
            pi_ext_script::schema::extract_json(
                &run.progress.final_text.clone().unwrap_or_default(),
            )
        })
    });
    let mut ok = run.status == Status::Completed;
    let mut error = run.progress.error.clone();
    if let (Some(schema), Some(value)) = (schema, &structured) {
        let problems = pi_ext_script::schema::validate(schema, value);
        if !problems.is_empty() {
            ok = false;
            error = Some(format!(
                "the answer does not match the schema: {}",
                problems.join("; ")
            ));
        }
    } else if schema.is_some() && ok {
        ok = false;
        error = Some("the answer has no JSON value".into());
    }
    if !ok && error.is_none() {
        error = Some(run.result_text());
    }
    json!({
        "id": run.id, "handle": run.handle, "agent": run.agent, "status": run.status, "ok": ok,
        "output": output, "json": structured, "error": error, "usage": run.total_usage(),
        "turns": run.progress.turns, "sessionFile": run.session_file,
        "verified": run.progress.verify.as_ref().map(|v| v.passed),
        "branch": run.worktree.as_ref().map(|t| &t.branch),
    })
}

impl WorkflowHost {
    fn caller(&self) -> Caller {
        let mut caller = Caller::new(&self.host, Origin::Workflow);
        caller.cancel = self.cancel.child_token();
        caller.tool_call = self.tool_call.clone();
        caller.workflow_name = Some(self.name.clone());
        caller
    }

    /// Starts one job and returns a receiver of its result.
    fn launch(&self, job: &Json) -> Result<tokio::task::JoinHandle<Json>, String> {
        let task = task_of(job)?;
        let schema = task.schema.clone();
        let request = Request {
            tasks: vec![task],
            background: Some(self.background),
            mode: "single",
            workflow: Some(self.workflow.clone()),
        };
        let caller = self.caller();
        let app = self.app.clone();
        let started =
            self.runtime
                .block_on(spawn::start_jobs(&app, &caller, request, self.background))?;
        let ids: Vec<String> = started.iter().map(|s| s.id.clone()).collect();
        self.app.workflows.add_runs(&self.workflow, &ids);
        Ok(self.runtime.spawn(async move {
            let mut last = json!(null);
            for s in started {
                let id = s.id.clone();
                let _ = s.handle.await;
                if let Some(run) = app.runs.get(&id) {
                    last = result_json(&run, schema.as_ref());
                }
            }
            last
        }))
    }

    fn wait(&self, handle: tokio::task::JoinHandle<Json>) -> Json {
        self.runtime
            .block_on(handle)
            .unwrap_or_else(|err| json!({ "ok": false, "error": err.to_string() }))
    }

    fn agent(&mut self, args: &[Val], cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        let opts = arg(args, 2, cx)?;
        let job = job_of(&arg(args, 0, cx)?, &arg(args, 1, cx)?, &opts).map_err(|e| cx.error(e))?;
        let handle = self.launch(&job).map_err(|e| cx.error(e))?;
        let result = self.wait(handle);
        if result["ok"] != true && opts["allowFailure"] != true {
            let message = result["error"].as_str().unwrap_or("the agent failed");
            return Err(cx.error(format!(
                "agent {} failed: {message}",
                job["agent"].as_str().unwrap_or("")
            )));
        }
        Ok(Val::from_json(&result))
    }

    /// Calls functions for their jobs, starts all jobs at once, and returns the results in order.
    fn parallel(&mut self, args: &[Val], cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        let Some(Val::Arr(_)) = args.first() else {
            return Err(cx.error("parallel takes an array of jobs or functions"));
        };
        let items = args[0].array_items();
        let mut results: Vec<Option<Json>> = vec![None; items.len()];
        let mut running = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let value = if item.is_callable() {
                let out = cx.call_with_host(self, item, Vec::new())?;
                cx.to_json(&out)?
            } else {
                cx.to_json(item)?
            };
            if is_job(&value) {
                running.push((i, self.launch(&value).map_err(|e| cx.error(e))?));
            } else {
                results[i] = Some(value);
            }
        }
        for (i, handle) in running {
            results[i] = Some(self.wait(handle));
        }
        Ok(Val::from_json(&Json::Array(
            results.into_iter().map(Option::unwrap_or_default).collect(),
        )))
    }

    /// Each item goes through the stages on its own: an item's next stage starts as soon as its
    /// own job ends, without waiting for the other items.
    fn pipeline(&mut self, args: &[Val], cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        let Some(Json::Array(items)) = args.first().map(|v| cx.to_json(v)).transpose()? else {
            return Err(cx.error("pipeline takes an array of items, then stage functions"));
        };
        let stages: Vec<Val> = args[1..]
            .iter()
            .filter(|v| v.is_callable())
            .cloned()
            .collect();
        if stages.is_empty() {
            return Err(cx.error("pipeline needs at least one stage function"));
        }
        let (tx, rx) = mpsc::channel::<(usize, Json)>();
        let mut stage = vec![0usize; items.len()];
        let mut value: Vec<Json> = items.clone();
        let mut done = 0;
        let mut idle: Vec<usize> = (0..items.len()).collect();
        loop {
            for i in std::mem::take(&mut idle) {
                loop {
                    if stage[i] == stages.len() {
                        done += 1;
                        break;
                    }
                    let index = Val::from_json(&json!(i));
                    let stage_fn = stages[stage[i]].clone();
                    let out = cx.call_with_host(
                        self,
                        &stage_fn,
                        vec![Val::from_json(&value[i]), Val::from_json(&items[i]), index],
                    )?;
                    let out = cx.to_json(&out)?;
                    if is_job(&out) {
                        let handle = self.launch(&out).map_err(|e| cx.error(e))?;
                        let tx = tx.clone();
                        self.runtime.spawn(async move {
                            let result = handle.await.unwrap_or_default();
                            let _ = tx.send((i, result));
                        });
                        break;
                    }
                    value[i] = out;
                    stage[i] += 1;
                }
            }
            if done == items.len() {
                break;
            }
            let (i, result) = loop {
                if self.cancel.is_cancelled() {
                    return Err(cx.error("the workflow was stopped"));
                }
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(message) => break message,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(cx.error("a pipeline job was lost"));
                    }
                }
            };
            value[i] = result;
            stage[i] += 1;
            idle.push(i);
        }
        Ok(Val::from_json(&Json::Array(value)))
    }

    fn sh(&self, args: &[Val], cx: &mut Cx<'_>) -> Result<Json, ScriptError> {
        let command = arg(args, 0, cx)?;
        let command = command
            .as_str()
            .ok_or_else(|| cx.error("sh takes a command string"))?;
        let opts = arg(args, 1, cx)?;
        let cwd = match opts["cwd"].as_str() {
            Some(rel) => spawn::child_cwd(&self.cwd, rel).map_err(|e| cx.error(e))?,
            None => self.cwd.clone(),
        };
        let timeout = opts["timeoutSecs"]
            .as_u64()
            .map_or(SH_TIMEOUT, Duration::from_secs);
        let (code, output) = self
            .runtime
            .block_on(crate::gates::run_command(command, &cwd, timeout));
        Ok(json!({ "command": command, "code": code, "ok": code == Some(0), "output": output }))
    }

    fn nested(&mut self, args: &[Val], cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        if self.depth >= MAX_NESTING {
            return Err(cx.error(format!("workflows nest at most {MAX_NESTING} deep")));
        }
        let name = arg(args, 0, cx)?;
        let name = name
            .as_str()
            .ok_or_else(|| cx.error("workflow takes a workflow name"))?;
        let source = crate::workflow::find(&self.app, &self.host, name)
            .ok_or_else(|| cx.error(format!("no workflow {name}")))?;
        let mut inner = WorkflowHost {
            app: self.app.clone(),
            host: self.host.clone(),
            runtime: self.runtime.clone(),
            workflow: self.workflow.clone(),
            background: self.background,
            cancel: self.cancel.clone(),
            depth: self.depth + 1,
            cwd: self.cwd.clone(),
            tool_call: self.tool_call.clone(),
            name: self.name.clone(),
        };
        self.log(&format!("→ workflow {name}"));
        let result =
            crate::workflow::execute_nested(&mut inner, &source.code, arg(args, 1, cx)?, cx)
                .map_err(|e| cx.error(format!("workflow {name}: {e}")))?;
        Ok(Val::from_json(&result))
    }

    fn log(&self, line: &str) {
        self.app.workflows.log(&self.workflow, line);
        crate::bus::emit(
            &self.app,
            &self.host,
            "workflow.log",
            json!({ "id": self.workflow, "line": line }),
        );
    }
}

impl ScriptHost for WorkflowHost {
    fn call(&mut self, name: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
        if self.cancel.is_cancelled() {
            return Err(cx.error("the workflow was stopped"));
        }
        match name {
            "agent" => self.agent(&args, cx),
            "job" => job_of(
                &arg(&args, 0, cx)?,
                &arg(&args, 1, cx)?,
                &arg(&args, 2, cx)?,
            )
            .map(|job| Val::from_json(&job))
            .map_err(|e| cx.error(e)),
            "parallel" => self.parallel(&args, cx),
            "pipeline" => self.pipeline(&args, cx),
            "sh" => self.sh(&args, cx).map(|v| Val::from_json(&v)),
            "verify" => {
                let result = self.sh(&args, cx)?;
                if result["ok"] != true {
                    let code = result["code"]
                        .as_i64()
                        .map_or("timeout".to_owned(), |c| c.to_string());
                    return Err(cx.error(format!(
                        "verification `{}` failed ({code}):\n{}",
                        result["command"].as_str().unwrap_or(""),
                        result["output"].as_str().unwrap_or("")
                    )));
                }
                self.log(&format!("✓ {}", result["command"].as_str().unwrap_or("")));
                Ok(Val::from_json(&result))
            }
            "validate" => {
                let errors =
                    pi_ext_script::schema::validate(&arg(&args, 1, cx)?, &arg(&args, 0, cx)?);
                Ok(Val::from_json(&json!(errors)))
            }
            "workflow" => self.nested(&args, cx),
            "log" => {
                let line: Vec<String> = args
                    .iter()
                    .map(|v| match v.to_json() {
                        Json::String(text) => text,
                        other => other.to_string(),
                    })
                    .collect();
                self.log(&line.join(" "));
                Ok(Val::Undefined)
            }
            other => Err(cx.error(format!("unknown function {other}"))),
        }
    }
}

/// The ids of a workflow's runs that are still active.
pub fn active_runs(app: &App, ids: &[String]) -> Vec<String> {
    let runs: HashMap<String, Run> = app
        .runs
        .all()
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();
    ids.iter()
        .filter(|id| runs.get(*id).is_some_and(|r| r.status.is_active()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_carry_their_options() {
        let job = job_of(
            &json!("Explore"),
            &json!("Find main"),
            &json!({ "model": "sonnet", "verify": "cargo test" }),
        )
        .unwrap();
        assert!(is_job(&job));
        let task = task_of(&job).unwrap();
        assert_eq!(task.agent.as_deref(), Some("Explore"));
        assert_eq!(task.model.as_deref(), Some("sonnet"));
        assert_eq!(task.verify, Some(json!("cargo test")));
        assert!(job_of(&json!("x"), &json!(""), &json!(null)).is_err());
    }

    /// `first(x)` returns its first argument as the workflow host reads it.
    struct FirstArg;

    impl ScriptHost for FirstArg {
        fn call(&mut self, _: &str, args: Vec<Val>, cx: &mut Cx<'_>) -> Result<Val, ScriptError> {
            arg(&args, 0, cx).map(|v| Val::from_json(&v))
        }
    }

    fn run_first(src: &str) -> Result<Json, ScriptError> {
        let options = pi_ext_script::RunOptions {
            host_functions: vec!["first"],
            ..Default::default()
        };
        pi_ext_script::run(&pi_ext_script::compile(src)?, &mut FirstArg, options)
    }

    #[test]
    fn arguments_past_the_json_limit_are_errors() {
        assert_eq!(
            run_first("return first([1, 'a'])").unwrap(),
            json!([1, "a"])
        );
        let src = "let s = 'x'.repeat(4 * 1024 * 1024); return first([s, s, s, s, s])";
        let err = run_first(src).unwrap_err();
        assert_eq!(err.message, "value is too large", "{err}");
    }

    #[test]
    fn results_check_the_schema() {
        let mut run = Run::new("sa1", "explore", "t", false);
        run.status = Status::Completed;
        run.progress.final_text = Some("```json\n{\"files\": [\"a.rs\"]}\n```".into());
        let schema = json!({ "type": "object", "required": ["files"] });
        let ok = result_json(&run, Some(&schema));
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["json"]["files"][0], "a.rs");
        let strict = json!({ "type": "object", "required": ["count"] });
        let bad = result_json(&run, Some(&strict));
        assert_eq!(bad["ok"], false);
        assert!(bad["error"].as_str().unwrap().contains("schema"));
    }
}
