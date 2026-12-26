//! Agents and workflow scripts that installed pi packages bundle. The packages are the `packages`
//! entries of pi's global settings and, in a trusted project, its project settings. A package
//! lists its files in `package.json` (`pi.agents`, `pi.workflows`) or keeps them in `agents/`
//! and `workflows/`.

use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFile {
    pub package: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Agents,
    Workflows,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Agents => "agents",
            Kind::Workflows => "workflows",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Kind::Agents => "md",
            Kind::Workflows => "js",
        }
    }
}

/// The installed package directories, global first.
pub fn package_dirs(agent_dir: &Path, cwd: &Path, trusted: bool) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut scopes = vec![(agent_dir.join("settings.json"), agent_dir.to_owned())];
    if trusted {
        let base = cwd.join(".pi");
        scopes.push((base.join("settings.json"), base));
    }
    for (settings, base) in scopes {
        for source in sources(&settings) {
            if let Some(dir) = install_dir(&source, agent_dir, &base)
                && dir.is_dir()
                && !dirs.contains(&dir)
            {
                dirs.push(dir);
            }
        }
    }
    dirs
}

fn sources(settings: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(settings) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let entries = value["packages"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| match entry {
            Value::String(source) => Some(source.clone()),
            Value::Object(map) => map.get("source").and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .collect()
}

/// Where pi installs `source` for the scope whose settings directory is `base`.
pub fn install_dir(source: &str, agent_dir: &Path, base: &Path) -> Option<PathBuf> {
    let source = source.trim();
    let user = base == agent_dir;
    if let Some(spec) = source.strip_prefix("npm:") {
        let name = npm_name(spec);
        let root = if user {
            agent_dir.join("npm")
        } else {
            base.join("npm")
        };
        return Some(root.join("node_modules").join(name));
    }
    let git = source
        .strip_prefix("git:")
        .or_else(|| source.strip_prefix("https://"))
        .or_else(|| source.strip_prefix("http://"))
        .or_else(|| source.strip_prefix("ssh://"));
    if let Some(rest) = git {
        let rest = rest.trim_start_matches("git@").replacen(':', "/", 1);
        let rest = rest
            .split('@')
            .next()
            .unwrap_or(&rest)
            .trim_end_matches(".git");
        let (host, path) = rest.split_once('/')?;
        let root = if user {
            agent_dir.join("git")
        } else {
            base.join("git")
        };
        return Some(root.join(host).join(path.trim_matches('/')));
    }
    if source.contains(':') && !looks_like_windows_path(source) {
        return None;
    }
    let path = if let Some(home) = source.strip_prefix("~/") {
        PathBuf::from(std::env::var_os("HOME")?).join(home)
    } else {
        PathBuf::from(source)
    };
    Some(if path.is_absolute() {
        path
    } else {
        base.join(path)
    })
}

fn looks_like_windows_path(source: &str) -> bool {
    let bytes = source.as_bytes();
    bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `@scope/name@1.2.3` → `@scope/name`.
fn npm_name(spec: &str) -> &str {
    let at = spec.char_indices().skip(1).find(|(_, c)| *c == '@');
    at.map_or(spec, |(i, _)| &spec[..i])
}

/// The package's name from `package.json`, else its directory name.
pub fn package_name(dir: &Path) -> String {
    let manifest = std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    manifest
        .as_ref()
        .and_then(|m| m["name"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

/// The files of `kind` in the packages, in package order.
pub fn files(dirs: &[PathBuf], kind: Kind) -> Vec<PackageFile> {
    let mut out = Vec::new();
    for dir in dirs {
        let package = package_name(dir);
        let manifest = std::fs::read_to_string(dir.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let listed = manifest
            .as_ref()
            .and_then(|m| m["pi"][kind.key()].as_array().cloned());
        let entries: Vec<PathBuf> = match listed {
            Some(items) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|item| dir.join(item))
                .collect(),
            None => vec![dir.join(kind.key())],
        };
        for entry in entries {
            for path in expand(&entry, kind.extension()) {
                out.push(PackageFile {
                    package: package.clone(),
                    path,
                });
            }
        }
    }
    out
}

/// A file, or the files with `extension` in a directory, sorted.
fn expand(entry: &Path, extension: &str) -> Vec<PathBuf> {
    if entry.is_file() {
        return vec![entry.to_owned()];
    }
    let Ok(read) = std::fs::read_dir(entry) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == extension))
        .collect();
    files.sort();
    files
}

/// Whether `package/name` passes the allowlist; an empty list allows all.
pub fn allowed(allow: &[String], package: &str, name: &str) -> bool {
    let full = format!("{package}/{name}");
    allow.is_empty()
        || allow.iter().any(|pattern| {
            crate::config::glob_match(pattern, &full) || crate::config::glob_match(pattern, package)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_resolve_to_install_dirs() {
        let agent = Path::new("/home/u/.pi/agent");
        let project = Path::new("/work/.pi");
        assert_eq!(
            install_dir("npm:@acme/agents@1.2.0", agent, agent),
            Some(agent.join("npm/node_modules/@acme/agents"))
        );
        assert_eq!(
            install_dir("npm:tools", agent, project),
            Some(project.join("npm/node_modules/tools"))
        );
        assert_eq!(
            install_dir("git:github.com/acme/pack@v1", agent, agent),
            Some(agent.join("git/github.com/acme/pack"))
        );
        assert_eq!(
            install_dir("https://github.com/acme/pack.git", agent, agent),
            Some(agent.join("git/github.com/acme/pack"))
        );
        assert_eq!(
            install_dir("./local", agent, project),
            Some(project.join("./local"))
        );
        assert_eq!(install_dir("marketplace:todo", agent, agent), None);
    }

    #[test]
    fn manifest_and_conventional_dirs_list_files() {
        let root = std::env::temp_dir().join(format!("subagents-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let listed = root.join("listed");
        std::fs::create_dir_all(listed.join("defs")).unwrap();
        std::fs::write(
            listed.join("package.json"),
            r#"{"name":"listed-pkg","pi":{"agents":["defs"],"workflows":["flow.js"]}}"#,
        )
        .unwrap();
        std::fs::write(listed.join("defs/a.md"), "---\nname: a\n---\n").unwrap();
        std::fs::write(listed.join("flow.js"), "return 1").unwrap();
        let plain = root.join("plain");
        std::fs::create_dir_all(plain.join("agents")).unwrap();
        std::fs::write(plain.join("agents/b.md"), "").unwrap();
        std::fs::write(plain.join("agents/notes.txt"), "").unwrap();
        let dirs = vec![listed.clone(), plain.clone()];
        let agents = files(&dirs, Kind::Agents);
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].package, "listed-pkg");
        assert_eq!(agents[1].package, "plain");
        let flows = files(&dirs, Kind::Workflows);
        assert_eq!(
            flows,
            [PackageFile {
                package: "listed-pkg".into(),
                path: listed.join("flow.js")
            }]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn allowlist_matches_package_or_agent() {
        assert!(allowed(&[], "p", "a"));
        assert!(allowed(&["p/*".into()], "p", "a"));
        assert!(allowed(&["p".into()], "p", "a"));
        assert!(!allowed(&["q/*".into()], "p", "a"));
    }
}
