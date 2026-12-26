//! Git worktrees for runs that edit files: the run works on a branch of its own, and its changes
//! are committed there when it ends.

use std::path::{Path, PathBuf};

use tokio::process::Command;

use crate::runs::Worktree;

const FALLBACK_IDENTITY: [&str; 4] = [
    "-c",
    "user.name=pi subagent",
    "-c",
    "user.email=subagent@pi.invalid",
];

async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|err| format!("cannot run git: {err}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The branch name of a run: `subagent/<agent>-<run id>`.
pub fn branch_name(agent: &str, id: &str) -> String {
    format!("subagent/{agent}-{id}")
}

/// Adds a worktree at `<run dir>/worktree` on a new branch from `HEAD`, and returns it with the
/// child's working directory inside it (the same place relative to the repository root as `cwd`).
pub async fn prepare(
    cwd: &Path,
    run_dir: &Path,
    agent: &str,
    id: &str,
) -> Result<(Worktree, PathBuf), String> {
    let repo = git(cwd, &["rev-parse", "--show-toplevel"])
        .await
        .map_err(|err| {
            format!(
                "worktree: {} is not in a git repository ({err})",
                cwd.display()
            )
        })?;
    let repo = PathBuf::from(repo);
    let path = run_dir.join("worktree");
    let branch = branch_name(agent, id);
    let target = path.display().to_string();
    git(&repo, &["worktree", "add", "-b", &branch, &target, "HEAD"])
        .await
        .map_err(|err| format!("worktree: cannot add {target}: {err}"))?;
    let inner = cwd
        .canonicalize()
        .ok()
        .zip(repo.canonicalize().ok())
        .and_then(|(cwd, repo)| cwd.strip_prefix(&repo).ok().map(Path::to_path_buf))
        .unwrap_or_default();
    let child_cwd = path.join(inner);
    Ok((
        Worktree {
            path,
            branch,
            repo,
            commit: None,
        },
        child_cwd,
    ))
}

/// Commits the run's changes on its branch and removes the worktree directory. The branch stays
/// when it has a commit, and goes when the run changed nothing. Returns the commit.
pub async fn finish(tree: &Worktree, message: &str) -> Result<Option<String>, String> {
    let dir = &tree.path;
    git(dir, &["add", "-A"]).await?;
    let changed = !git(dir, &["status", "--porcelain"]).await?.is_empty();
    let mut commit = None;
    if changed {
        let args = ["commit", "-q", "--no-verify", "-m", message];
        if git(dir, &args).await.is_err() {
            let mut with_identity: Vec<&str> = FALLBACK_IDENTITY.to_vec();
            with_identity.extend(args);
            git(dir, &with_identity).await?;
        }
        commit = Some(git(dir, &["rev-parse", "--short", "HEAD"]).await?);
    }
    let target = dir.display().to_string();
    git(&tree.repo, &["worktree", "remove", "--force", &target]).await?;
    if commit.is_none() {
        let _ = git(&tree.repo, &["branch", "-D", &tree.branch]).await;
    }
    Ok(commit)
}

/// The commit message of a run.
pub fn commit_message(agent: &str, task: &str, id: &str) -> String {
    let subject = crate::runs::first_line(task, 60);
    format!("subagent {agent}: {subject}\n\nRun {id}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            ok.status.success(),
            "{}",
            String::from_utf8_lossy(&ok.stderr)
        );
    }

    #[tokio::test]
    async fn changes_land_on_the_run_branch() {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("subagents-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        sh(&repo, &["init", "-q"]);
        std::fs::write(repo.join("src/a.txt"), "a").unwrap();
        sh(&repo, &["add", "."]);
        sh(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "init",
            ],
        );
        let run_dir = root.join("run");
        std::fs::create_dir_all(&run_dir).unwrap();
        let (tree, cwd) = prepare(&repo.join("src"), &run_dir, "build", "sa1")
            .await
            .unwrap();
        assert!(cwd.ends_with("worktree/src"), "{}", cwd.display());
        std::fs::write(cwd.join("b.txt"), "b").unwrap();
        let commit = finish(&tree, &commit_message("build", "Add b", "sa1"))
            .await
            .unwrap();
        assert!(commit.is_some());
        assert!(!tree.path.exists());
        let log = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["log", "-1", "--format=%s", &tree.branch])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&log.stdout).trim(),
            "subagent build: Add b"
        );
        let (empty, _) = prepare(&repo, &root.join("run2"), "build", "sa2")
            .await
            .unwrap();
        assert_eq!(finish(&empty, "none").await.unwrap(), None);
        let branches = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["branch"])
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&branches.stdout).contains("sa2"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
