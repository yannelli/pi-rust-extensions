//! Agent memory and preloaded skills: text added to a child's system prompt.

use std::path::{Path, PathBuf};

use crate::agent::{AgentDef, MemoryScope};

const MEMORY_FILE: &str = "MEMORY.md";
const MEMORY_LINES: usize = 200;
const SKILL_BYTES: usize = 64 * 1024;

pub fn memory_dir(scope: MemoryScope, agent: &str, cwd: &Path, agent_dir: &Path) -> PathBuf {
    match scope {
        MemoryScope::Project => cwd.join(".pi/agent-memory").join(agent),
        MemoryScope::Local => cwd.join(".pi/agent-memory-local").join(agent),
        MemoryScope::User => agent_dir.join("agent-memory").join(agent),
    }
}

/// The memory section of the child's prompt. An agent that cannot write files gets its memory
/// read-only.
pub fn memory_prompt(agent: &AgentDef, cwd: &Path, agent_dir: &Path) -> Option<String> {
    let scope = agent.memory?;
    let dir = memory_dir(scope, &agent.name, cwd, agent_dir);
    let writable = agent.can_write();
    if writable && let Err(err) = std::fs::create_dir_all(&dir) {
        pi_ext_sdk::warn!("subagents: cannot make {}: {err}", dir.display());
    }
    if scope == MemoryScope::Local {
        ignore_local_memory(cwd);
    }
    let file = dir.join(MEMORY_FILE);
    let content = std::fs::read_to_string(&file).unwrap_or_default();
    let lines: Vec<&str> = content.lines().collect();
    let shown = lines[..lines.len().min(MEMORY_LINES)].join("\n");
    let more = lines.len().saturating_sub(MEMORY_LINES);
    let mut text = format!(
        "## Agent memory ({} scope)\n\nYour memory directory is {}.",
        scope.as_str(),
        dir.display()
    );
    if writable {
        text.push_str(&format!(
            " Read {MEMORY_FILE} there before you start. Before you finish, record what a later run \
of you should know (conventions, decisions, pitfalls) in {MEMORY_FILE}; keep it short and current, \
and put details in other files of the directory."
        ));
    } else {
        text.push_str(" It is read-only for you: you have no tools that write files.");
    }
    if shown.trim().is_empty() {
        text.push_str(&format!("\n\n{MEMORY_FILE} is empty."));
    } else {
        text.push_str(&format!("\n\nContents of {MEMORY_FILE}:\n\n{shown}"));
        if more > 0 {
            text.push_str(&format!("\n\n... {more} more lines in {}", file.display()));
        }
    }
    Some(text)
}

/// Keeps `.pi/agent-memory-local` out of git with a `.gitignore` inside it.
fn ignore_local_memory(cwd: &Path) {
    let dir = cwd.join(".pi/agent-memory-local");
    let ignore = dir.join(".gitignore");
    if !ignore.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(ignore, "*\n");
    }
}

/// Where a skill named `name` can live, in search order.
fn skill_candidates(name: &str, cwd: &Path, agent_dir: &Path, trusted: bool) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if trusted {
        bases.push(cwd.join(".pi/skills"));
        bases.push(cwd.join(".agents/skills"));
    }
    bases.push(agent_dir.join("skills"));
    if let Some(home) = std::env::var_os("HOME") {
        bases.push(PathBuf::from(home).join(".agents/skills"));
    }
    bases
        .into_iter()
        .flat_map(|base| {
            [
                base.join(name).join("SKILL.md"),
                base.join(format!("{name}.md")),
            ]
        })
        .collect()
}

pub fn find_skill(name: &str, cwd: &Path, agent_dir: &Path, trusted: bool) -> Option<PathBuf> {
    skill_candidates(name, cwd, agent_dir, trusted)
        .into_iter()
        .find(|path| path.is_file())
}

/// The skills section of the child's prompt, and the names that were not found.
pub fn skills_prompt(
    names: &[String],
    cwd: &Path,
    agent_dir: &Path,
    trusted: bool,
) -> (Option<String>, Vec<String>) {
    let mut sections = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        let Some(path) = find_skill(name, cwd, agent_dir, trusted) else {
            missing.push(name.clone());
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            missing.push(name.clone());
            continue;
        };
        let body = crate::frontmatter::Frontmatter::parse(&text).body;
        let body: String = body.chars().take(SKILL_BYTES).collect();
        let dir = path
            .parent()
            .map(Path::display)
            .map(|d| d.to_string())
            .unwrap_or_default();
        sections.push(format!(
            "### Skill: {name}\n\nFiles of this skill are in {dir}.\n\n{body}"
        ));
    }
    let prompt =
        (!sections.is_empty()).then(|| format!("## Preloaded skills\n\n{}", sections.join("\n\n")));
    (prompt, missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Source;

    #[test]
    fn memory_is_read_only_without_write_tools() {
        let root = std::env::temp_dir().join(format!("subagents-mem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (cwd, agent_dir) = (root.join("w"), root.join("a"));
        let mut agent = AgentDef::new("reviewer", Source::Project);
        agent.memory = Some(MemoryScope::User);
        let dir = memory_dir(MemoryScope::User, "reviewer", &cwd, &agent_dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MEMORY_FILE), "- use tabs").unwrap();
        let text = memory_prompt(&agent, &cwd, &agent_dir).unwrap();
        assert!(
            text.contains("Read MEMORY.md") && text.contains("- use tabs"),
            "{text}"
        );
        agent.tools = Some(vec!["read".into()]);
        let text = memory_prompt(&agent, &cwd, &agent_dir).unwrap();
        assert!(text.contains("read-only"), "{text}");
        agent.memory = Some(MemoryScope::Local);
        agent.tools = None;
        memory_prompt(&agent, &cwd, &agent_dir).unwrap();
        assert!(cwd.join(".pi/agent-memory-local/.gitignore").is_file());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn skills_load_from_project_and_global_dirs() {
        let root = std::env::temp_dir().join(format!("subagents-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (cwd, agent_dir) = (root.join("w"), root.join("a"));
        std::fs::create_dir_all(cwd.join(".pi/skills/review")).unwrap();
        std::fs::write(
            cwd.join(".pi/skills/review/SKILL.md"),
            "---\nname: review\n---\nCheck tests.",
        )
        .unwrap();
        std::fs::create_dir_all(agent_dir.join("skills")).unwrap();
        std::fs::write(agent_dir.join("skills/rust.md"), "Use clippy.").unwrap();
        let names = vec!["review".to_owned(), "rust".to_owned(), "nope".to_owned()];
        let (prompt, missing) = skills_prompt(&names, &cwd, &agent_dir, true);
        let prompt = prompt.unwrap();
        assert!(prompt.contains("### Skill: review") && prompt.contains("Check tests."));
        assert!(prompt.contains("Use clippy.") && !prompt.contains("name: review"));
        assert_eq!(missing, ["nope"]);
        let (_, missing) = skills_prompt(&names[..1], &cwd, &agent_dir, false);
        assert_eq!(missing, ["review"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
