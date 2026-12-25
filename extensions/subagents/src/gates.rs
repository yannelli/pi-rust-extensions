//! Checks around a child run: the wrap-up warning at the soft turn limit, and the verification
//! command that sends the agent back to work while it fails.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::messaging::{self, KIND_WRAP_UP, Letter};

const OUTPUT_TAIL: usize = 4000;

/// A command that must succeed after the run, with the runs that may fix a failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Verify {
    pub command: String,
    /// Follow-up runs after a failure; default 2.
    pub retries: u32,
    pub timeout_secs: u64,
}

impl Verify {
    pub fn new(command: &str) -> Verify {
        Verify {
            command: command.to_owned(),
            retries: 2,
            timeout_secs: 600,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VerifyResult {
    pub command: String,
    pub passed: bool,
    /// Verification runs, including the last.
    pub attempts: u32,
    pub code: Option<i32>,
    /// The end of the command's output.
    pub output: String,
}

/// Runs `command` with the shell in `cwd`; the exit code (`None` after a timeout) and the end
/// of its stdout and stderr.
pub async fn run_command(command: &str, cwd: &Path, timeout: Duration) -> (Option<i32>, String) {
    #[cfg(unix)]
    let mut process = {
        let mut p = tokio::process::Command::new("sh");
        p.arg("-c").arg(command);
        p
    };
    #[cfg(windows)]
    let mut process = {
        let mut p = tokio::process::Command::new("cmd");
        p.arg("/C").arg(command);
        p
    };
    process
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(timeout, process.output()).await {
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            (output.status.code(), tail(&text))
        }
        Ok(Err(err)) => (Some(127), format!("cannot run the command: {err}")),
        Err(_) => (None, format!("timed out after {}s", timeout.as_secs())),
    }
}

fn tail(text: &str) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= OUTPUT_TAIL {
        return text.to_owned();
    }
    let skip = count - OUTPUT_TAIL;
    format!("\u{2026}{}", text.chars().skip(skip).collect::<String>())
}

/// The follow-up task after a failed verification.
pub fn follow_up(verify: &Verify, code: Option<i32>, output: &str) -> String {
    let code = code.map_or("a timeout".to_owned(), |c| format!("exit code {c}"));
    format!(
        "The verification command `{}` failed with {code}. Fix the cause, run the command yourself to \
check it, and then give your final answer again.\n\nOutput:\n```\n{output}\n```",
        verify.command
    )
}

/// Sends the wrap-up warning once, when the soft turn limit is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapUp {
    pub mailbox: PathBuf,
    pub run_id: String,
    pub soft_turns: u32,
    pub grace_turns: u32,
    pub sent: bool,
}

impl WrapUp {
    /// Posts the warning when `turns_done` reaches the soft limit; `true` when it posted.
    pub fn on_turn(&mut self, turns_done: u32) -> bool {
        if self.sent || self.grace_turns == 0 || turns_done < self.soft_turns {
            return false;
        }
        self.sent = true;
        let letter = Letter {
            from: "parent".into(),
            agent: "parent".into(),
            text: warning_text(self.soft_turns, self.grace_turns),
            sent_at: messaging::now_ms(),
            kind: Some(KIND_WRAP_UP.into()),
        };
        match messaging::post(&self.mailbox, &self.run_id, &letter) {
            Ok(_) => true,
            Err(err) => {
                pi_ext_sdk::warn!("subagents: cannot send the wrap-up warning: {err}");
                false
            }
        }
    }
}

pub fn warning_text(soft: u32, grace: u32) -> String {
    let turns = if grace == 1 { "turn" } else { "turns" };
    format!(
        "<turn-limit>\nYou used your {soft} turns. You have {grace} more {turns} before you are \
stopped. Stop exploring now: finish or undo the change in progress, and give your final answer \
with what you have, saying what is not done.\n</turn-limit>"
    )
}

/// The hard turn cap for a soft cap and its grace turns.
pub fn hard_turns(soft: Option<u32>, grace: u32) -> Option<u32> {
    soft.map(|soft| soft + grace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_up_posts_once_at_the_soft_limit() {
        let root = std::env::temp_dir().join(format!("subagents-wrap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut wrap = WrapUp {
            mailbox: root.clone(),
            run_id: "sa1".into(),
            soft_turns: 3,
            grace_turns: 2,
            sent: false,
        };
        assert!(!wrap.on_turn(2));
        assert!(wrap.on_turn(3));
        assert!(!wrap.on_turn(4));
        let letters = messaging::pending(&root, "sa1");
        assert_eq!(letters.len(), 1);
        assert_eq!(letters[0].1.kind.as_deref(), Some(KIND_WRAP_UP));
        assert!(messaging::delivery_text(&letters[0].1).contains("2 more turns"));
        assert_eq!(hard_turns(Some(3), 2), Some(5));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn verification_reports_exit_codes_and_output() {
        let dir = std::env::temp_dir();
        let (code, out) = run_command("echo ok; exit 3", &dir, Duration::from_secs(10)).await;
        assert_eq!(code, Some(3));
        assert_eq!(out, "ok");
        let (code, _) = run_command("true", &dir, Duration::from_secs(10)).await;
        assert_eq!(code, Some(0));
        let (code, out) = run_command("sleep 5", &dir, Duration::from_millis(100)).await;
        assert_eq!(code, None);
        assert!(out.contains("timed out"));
        let text = follow_up(&Verify::new("cargo test"), Some(101), "boom");
        assert!(text.contains("`cargo test` failed with exit code 101") && text.contains("boom"));
    }
}
