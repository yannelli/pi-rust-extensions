//! `<binary> <extension> --describe`: a JSON description of what an extension offers, so a host
//! such as Paseo can draw its settings forms and command menus without parsing its README.
//! The format is in `docs/describe.md`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::extension::Extension;
use crate::protocol::PROTOCOL_VERSION;

mod usage;

pub use usage::{Arg, ArgKind, Choice, Opt, Subcommand, Usage};

/// Bumped when a field changes meaning. Hosts ignore fields they do not know.
pub const DESCRIBE_VERSION: u32 = 1;
pub const FLAG: &str = "--describe";

/// Where a settings document lives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Location {
    /// `<agentDir>/<path>`, and `<cwd>/.pi/<path>` for the project scope.
    File { path: String },
    /// The `key` of `<agentDir>/settings.json`, and of `<cwd>/.pi/settings.json` for the
    /// project scope. pi merges the project value only in a trusted project.
    Setting { key: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Global,
    Project,
}

/// One settings document of an extension and its schema ([`crate::schema`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    pub location: Location,
    pub scopes: Vec<Scope>,
    pub schema: Value,
    /// A slash command that applies a change in a running session, such as `/deferred reload`.
    /// Without one, a change applies to new sessions and after `/reload`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reload: Option<String>,
}

impl From<Settings> for Vec<Settings> {
    fn from(settings: Settings) -> Self {
        vec![settings]
    }
}

/// What `--describe` adds to the registered commands: their usages and the settings documents.
/// An extension builds it in tests and commits its JSON, which [`Extension::description`] embeds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Description {
    #[serde(default)]
    usages: Vec<(String, Usage)>,
    #[serde(default)]
    settings: Vec<Settings>,
}

impl Description {
    pub fn new() -> Self {
        Self::default()
    }

    /// The usage of `command`. The document leaves out a command this config did not register.
    pub fn usage(mut self, command: &str, usage: Usage) -> Self {
        self.usages.retain(|(name, _)| name != command);
        self.usages.push((command.to_owned(), usage));
        self
    }

    /// One settings document or an array of them; a later one with the same id replaces it.
    pub fn settings(mut self, settings: impl Into<Vec<Settings>>) -> Self {
        for settings in settings.into() {
            self.settings.retain(|known| known.id != settings.id);
            self.settings.push(settings);
        }
        self
    }
}

/// The description a dispatcher such as `pi-rust-ext` supplies before it runs an extension.
static PROVIDED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Supplies the description JSON of the extension this process runs, when [`requested`] is
/// true. A dispatcher that runs several extensions keeps their descriptions out of each crate,
/// so the crates carry no `--describe` data. [`Extension::description`] takes precedence.
pub fn provide(json: &'static str) {
    let _ = PROVIDED.set(json);
}

fn description_of(ext: &Extension) -> Result<Description, String> {
    match ext.registry.description.or_else(|| PROVIDED.get().copied()) {
        Some(json) => {
            serde_json::from_str(json).map_err(|err| format!("invalid description: {err}"))
        }
        None => Ok(Description::default()),
    }
}

/// Checks that `committed` (the embedded `describe.json`) equals `built`, the description the
/// builders make. With `PI_EXT_DESCRIBE_UPDATE=1` it writes `built` to `path` instead, so
/// `PI_EXT_DESCRIBE_UPDATE=1 cargo test` refreshes every extension's file.
pub fn assert_current(built: &Description, path: &str, committed: &str) {
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(built).expect("a description serializes")
    );
    if std::env::var_os("PI_EXT_DESCRIBE_UPDATE").is_some() {
        std::fs::write(path, &text).unwrap_or_else(|err| panic!("cannot write {path}: {err}"));
        return;
    }
    let committed: Description = serde_json::from_str(committed)
        .unwrap_or_else(|err| panic!("{path} is not a description: {err}"));
    assert!(
        &committed == built,
        "{path} is out of date; run PI_EXT_DESCRIBE_UPDATE=1 cargo test to refresh it"
    );
}

impl Settings {
    /// A JSON file under the agent dir, such as `ext/plan-mode.json`. Global scope only until
    /// [`Settings::project`].
    pub fn file(id: &str, path: &str, schema: impl Into<Value>) -> Self {
        Self::at(
            id,
            Location::File {
                path: path.to_owned(),
            },
            schema.into(),
        )
    }

    /// A key of pi's `settings.json`, such as `deferred`.
    pub fn setting(id: &str, key: &str, schema: impl Into<Value>) -> Self {
        Self::at(
            id,
            Location::Setting {
                key: key.to_owned(),
            },
            schema.into(),
        )
    }

    fn at(id: &str, location: Location, schema: Value) -> Self {
        Self {
            id: id.to_owned(),
            title: "Settings".to_owned(),
            description: None,
            location,
            scopes: vec![Scope::Global],
            schema,
            reload: None,
        }
    }

    pub fn title(mut self, title: &str) -> Self {
        self.title = title.to_owned();
        self
    }

    pub fn describe(mut self, description: &str) -> Self {
        self.description = Some(description.to_owned());
        self
    }

    /// The extension also reads the project copy.
    pub fn project(mut self) -> Self {
        if !self.scopes.contains(&Scope::Project) {
            self.scopes.push(Scope::Project);
        }
        self
    }

    pub fn reload(mut self, command: &str) -> Self {
        self.reload = Some(command.to_owned());
        self
    }
}

/// True when the process was started with [`FLAG`]. A `main` that does slow work before
/// [`Extension::run`], such as a network probe, skips it when this is true.
pub fn requested() -> bool {
    std::env::args_os().skip(1).any(|arg| arg == FLAG)
}

/// The `--describe` document of `ext`.
pub fn document(ext: &Extension) -> Value {
    let registry = &ext.registry;
    let description = description_of(ext).unwrap_or_else(|err| {
        crate::warn!("{}: {err}", ext.name);
        Description::default()
    });
    let commands: Vec<Value> = registry
        .commands
        .iter()
        .map(|command| {
            let mut entry = json!({
                "name": command.spec.name,
                "description": command.spec.description,
                "completions": command.spec.completions,
            });
            let usage = description
                .usages
                .iter()
                .find(|(name, _)| *name == command.spec.name);
            if let Some((_, usage)) = usage {
                entry["usage"] = json!(usage);
            }
            entry
        })
        .collect();
    let tools: Vec<Value> = registry
        .tools
        .iter()
        .map(|(spec, _)| json!({ "name": spec.name, "label": spec.label, "description": spec.description }))
        .collect();
    let shortcuts: Vec<Value> = registry
        .shortcuts
        .iter()
        .map(|(spec, _)| json!(spec))
        .collect();
    json!({
        "describeVersion": DESCRIBE_VERSION,
        "name": ext.name,
        "sdkVersion": env!("CARGO_PKG_VERSION"),
        "protocolVersion": PROTOCOL_VERSION,
        "commands": commands,
        "tools": tools,
        "flags": registry.flags,
        "shortcuts": shortcuts,
        "settings": description.settings,
    })
}

/// Keys of pi's `settings.json` that pi itself or its package manager owns.
const RESERVED_KEYS: &[&str] = &[
    "packages",
    "extensions",
    "skills",
    "prompts",
    "themes",
    "defaultProvider",
    "defaultModel",
    "defaultThinkingLevel",
    "enabledModels",
    "fastMode",
    "trustedProjects",
];

/// Why hosts would refuse to write `location`: files stay `.json` under `ext/`, and keys are
/// plain names that pi does not own.
fn location_problem(location: &Location) -> Option<String> {
    match location {
        Location::File { path } => {
            let parts: Vec<&str> = path.split('/').collect();
            let bad = parts[0] != "ext"
                || parts
                    .iter()
                    .any(|part| part.is_empty() || *part == "." || *part == "..")
                || path.contains('\\')
                || !path.ends_with(".json");
            bad.then(|| format!("file {path} is not a .json file under ext/"))
        }
        Location::Setting { key } => {
            let plain = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !plain {
                Some(format!("setting key {key} is not a plain name"))
            } else if RESERVED_KEYS.contains(&key.as_str()) {
                Some(format!("setting key {key} belongs to pi"))
            } else {
                None
            }
        }
    }
}

/// Checks the schemas, locations, and usages of `ext`, for an extension's own tests.
pub fn check(ext: &Extension) -> Result<(), String> {
    let description = description_of(ext)?;
    for settings in &description.settings {
        if let Some(problem) = location_problem(&settings.location) {
            return Err(format!("{}: {problem}", settings.id));
        }
        crate::schema::check(&settings.schema).map_err(|err| format!("{}: {err}", settings.id))?;
        if settings.schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(format!(
                "{}: settings must be an object schema",
                settings.id
            ));
        }
    }
    // A usage of a command this config did not register is left out of the document.
    for (name, usage) in &description.usages {
        usage.check().map_err(|err| format!("/{name}: {err}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
