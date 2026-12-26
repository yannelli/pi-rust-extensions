//! A daemon in a temp directory: its own state, agent dir, settings, and `HOME`, started by the
//! example binary with `launcher: detach`, so no test touches systemd or the user's `~/.pi`.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use pi_ext_e2e::{TempDir, cargo_example};
use serde_json::{Value, json};

pub fn binary() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| cargo_example("pi-ext-daemon", "daemon"))
}

pub struct Daemon {
    pub root: TempDir,
    pub agent: PathBuf,
    pub work: PathBuf,
    env: Vec<(String, String)>,
}

impl Daemon {
    /// A daemon whose sessions run [`fake_pi`] unless `settings` set `piBin`; `settings` are
    /// merged into its config.
    pub fn new(settings: Value) -> Daemon {
        let root = TempDir::new().unwrap();
        let [agent, work, state] = ["agent", "work", "state"].map(|d| root.path().join(d));
        for dir in [&agent, &work] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let program = fake_pi(root.path());
        let mut config = json!({"launcher": "detach", "piBin": program, "idleExitMinutes": 2});
        if let (Some(config), Some(extra)) = (config.as_object_mut(), settings.as_object()) {
            config.extend(extra.clone());
        }
        std::fs::create_dir_all(agent.join("ext")).unwrap();
        std::fs::write(agent.join("ext/daemon.json"), config.to_string()).unwrap();
        let mut env = vec![
            ("HOME".to_owned(), root.path().display().to_string()),
            (
                "PI_CODING_AGENT_DIR".to_owned(),
                agent.display().to_string(),
            ),
            ("PI_DAEMON_DIR".to_owned(), state.display().to_string()),
            ("PI_OFFLINE".to_owned(), "1".to_owned()),
            ("TERM".to_owned(), "xterm-256color".to_owned()),
        ];
        for key in ["PATH", "TMPDIR", "LANG"] {
            if let Ok(value) = std::env::var(key) {
                env.push((key.to_owned(), value));
            }
        }
        Daemon {
            root,
            agent,
            work,
            env,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(binary());
        command
            .arg("daemon")
            .args(args)
            .current_dir(&self.work)
            .env_clear()
            .envs(self.env.iter().cloned())
            .stdin(Stdio::null());
        command
    }

    /// Runs a command and fails the test when it fails.
    pub fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs `agents` with `args` and fails the test when it fails.
    pub fn agents(&self, args: &[&str]) -> String {
        self.ok(&[&["agents"], args].concat())
    }

    pub fn sessions(&self) -> Vec<Value> {
        serde_json::from_str(&self.agents(&["--json"])).unwrap()
    }

    pub fn session(&self, name: &str) -> Option<Value> {
        self.sessions().into_iter().find(|s| s["name"] == name)
    }

    /// Waits until the session `name` passes `check`, and returns it.
    pub fn wait_for(&self, name: &str, what: &str, check: impl Fn(&Value) -> bool) -> Value {
        let mut last = None;
        let found = eventually(what, || {
            last = self.session(name);
            last.as_ref().filter(|s| check(s)).cloned()
        });
        found
            .unwrap_or_else(|| panic!("{name}: {what}; last seen: {last:#?}\nlog:\n{}", self.log()))
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.path("state/daemon.log")).unwrap_or_default()
    }

    /// `events TOPIC...` once its connection is in place.
    pub fn spawn_events(&self, topics: &[&str]) -> Pipe {
        let mut child = self
            .command(&[&["events"], topics].concat())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = lines_of(child.stdout.take().unwrap());
        // The daemon counts the events connection beside this status call; its subscription
        // follows the hello at once.
        eventually("the events client connected", || {
            let info: Value = serde_json::from_str(&self.ok(&["status", "--json"])).ok()?;
            (info["clients"].as_u64()? >= 2).then_some(())
        })
        .expect("events connects");
        std::thread::sleep(Duration::from_millis(300));
        Pipe {
            child,
            stdin: None,
            lines,
        }
    }

    /// `pi <args> --daemon`, as pi starts it, with piped stdin and stdout.
    pub fn spawn_proxy(&self, args: &[&str]) -> Pipe {
        let mut child = self
            .command(&[&["agents", "proxy"], args, &["--"]].concat())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let lines = lines_of(child.stdout.take().unwrap());
        Pipe {
            child,
            stdin,
            lines,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.run(&["stop"]);
    }
}

/// A process of the extension with piped output.
pub struct Pipe {
    pub child: Child,
    pub stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Pipe {
    pub fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    pub fn line(&self) -> String {
        self.lines
            .recv_timeout(Duration::from_secs(20))
            .expect("no output line within 20 seconds")
    }

    /// Closes stdin and waits for the exit; returns the exit code and stderr.
    pub fn finish(mut self) -> (Option<i32>, String) {
        drop(self.stdin.take());
        self.wait()
    }

    pub fn wait(&mut self) -> (Option<i32>, String) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the process did not exit");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
        }
        (status.code(), stderr)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn lines_of(stream: impl std::io::Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

/// Polls `check` for up to 20 seconds.
pub fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = check() {
            return Some(value);
        }
        if Instant::now() > deadline {
            eprintln!("timed out: {what}");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The lines of a file, empty while it does not exist.
pub fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// A shell script that writes its arguments as one line to `args`, then answers each input line
/// with `echo:<line>` and appends the line to `input`.
fn fake_pi(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-pi");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{args}'\nwhile IFS= read -r line; do\n  echo \"echo:$line\"\n  echo \"$line\" >> '{input}'\ndone\n",
        args = dir.join("args").display(),
        input = dir.join("input").display(),
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
