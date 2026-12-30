//! Builds one extension of the index from its `marketplace.json` entry.

use serde_json::{Map, Value, json};

use crate::archives::{BINARIES, DEFAULT_BINARY, TARGETS};
use crate::catalog::{
    as_object, is_extension_name, is_version, optional_string, reject_unknown_keys,
    required_string, string_list,
};
use crate::external::External;

const EXTENSION_KEYS: [&str; 13] = [
    "npmParity",
    "binary",
    "name",
    "displayName",
    "description",
    "version",
    "args",
    "cli",
    "tags",
    "author",
    "website",
    "portedFrom",
    "inspiredBy",
];
const EXTERNAL_KEYS: [&str; 14] = [
    "npmParity",
    "binary",
    "name",
    "displayName",
    "description",
    "args",
    "cli",
    "tags",
    "author",
    "website",
    "portedFrom",
    "inspiredBy",
    "external",
    "platforms",
];
const COMMAND_KEYS: [&str; 5] = ["name", "flags", "usage", "description", "args"];

/// The fields that differ between an extension in this workspace and an external one.
struct Build<'a> {
    version: &'a str,
    binary: &'a str,
    platforms: Vec<&'a str>,
    source: Option<Value>,
}

fn workspace_build<'a>(
    entry: &'a Map<String, Value>,
    version: &'a str,
    context: &str,
) -> Result<Build<'a>, String> {
    reject_unknown_keys(entry, &EXTENSION_KEYS, context)?;
    let binary = optional_string(entry, "binary", context)?.unwrap_or(DEFAULT_BINARY);
    if !BINARIES.contains(&binary) {
        return Err(format!("{context}: unknown binary {binary:?}"));
    }
    Ok(Build {
        version: optional_string(entry, "version", context)?.unwrap_or(version),
        binary,
        platforms: TARGETS.to_vec(),
        source: None,
    })
}

fn external_build<'a>(
    entry: &'a Map<String, Value>,
    externals: &'a [External],
    name: &str,
    context: &str,
) -> Result<Build<'a>, String> {
    reject_unknown_keys(entry, &EXTERNAL_KEYS, context)?;
    let binary = required_string(entry, "binary", context)?;
    if !is_extension_name(binary) || binary.starts_with(DEFAULT_BINARY) {
        return Err(format!("{context}: invalid external binary {binary:?}"));
    }
    let external = externals
        .iter()
        .find(|external| external.name == name && external.binary == binary)
        .ok_or_else(|| format!("{context}: `cargo xtask external` does not list it"))?;
    let platforms: Vec<&str> = external.platforms.iter().map(String::as_str).collect();
    if platforms.is_empty() || platforms.iter().any(|target| !TARGETS.contains(target)) {
        return Err(format!("{context}: invalid platforms {platforms:?}"));
    }
    Ok(Build {
        version: &external.version,
        binary,
        platforms,
        source: Some(json!({ "repository": external.repository, "commit": external.commit })),
    })
}

pub fn build_extension(
    entry: &Value,
    externals: &[External],
    version: &str,
) -> Result<Value, String> {
    let entry = as_object(entry, "extension")?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_extension_name(name) {
        return Err(format!("marketplace.json: invalid extension name {name:?}"));
    }
    let context = format!("extension {name:?}");
    let build = match entry.get("external") {
        None => workspace_build(entry, version, &context)?,
        Some(Value::Bool(true)) => external_build(entry, externals, name, &context)?,
        Some(_) => return Err(format!("{context}: external must be true")),
    };
    let display_name = required_string(entry, "displayName", &context)?;
    let description = required_string(entry, "description", &context)?;
    if !is_version(build.version) {
        return Err(format!("{context}: invalid version {:?}", build.version));
    }
    // The shared binaries select an extension by its first argument. External binaries do not.
    let first_arg = build.source.is_none().then_some(name);
    let args = match entry.get("args") {
        None => first_arg.map(str::to_string).into_iter().collect(),
        Some(value) => string_list(value, &context, "args")?,
    };
    check_first_arg(&args, first_arg, &context)?;
    let tags = match entry.get("tags") {
        None => Vec::new(),
        Some(value) => string_list(value, &context, "tags")?,
    };
    let mut extension = json!({
        "name": name,
        "displayName": display_name,
        "description": description,
        "version": build.version,
        "binary": build.binary,
        "args": args,
        "tags": tags,
        "platforms": build.platforms,
    });
    if let Some(source) = build.source {
        extension["source"] = source;
    }
    if let Some(cli) = entry.get("cli") {
        let commands = cli
            .as_array()
            .ok_or_else(|| format!("{context}: cli must be an array"))?;
        let commands: Result<Vec<Value>, String> = commands
            .iter()
            .map(|command| shell_command(command, first_arg, &context))
            .collect();
        extension["cli"] = Value::Array(commands?);
    }
    Ok(extension)
}

fn check_first_arg(args: &[String], expected: Option<&str>, context: &str) -> Result<(), String> {
    if expected.is_some() && args.first().map(String::as_str) != expected {
        return Err(format!(
            "{context}: args must start with the extension name"
        ));
    }
    Ok(())
}

/// A shell command that pi adds for the extension (`pi <name>` or `pi --<flag>`).
fn shell_command(command: &Value, first_arg: Option<&str>, context: &str) -> Result<Value, String> {
    let context = format!("{context}: cli");
    let fields = as_object(command, &context)?;
    reject_unknown_keys(fields, &COMMAND_KEYS, &context)?;
    let is_word = |word: &str| {
        word.len() <= 32
            && word.starts_with(|c: char| c.is_ascii_lowercase())
            && is_extension_name(word)
    };
    let name = optional_string(fields, "name", &context)?;
    if let Some(name) = name.filter(|name| !is_word(name)) {
        return Err(format!("{context}: invalid command name {name:?}"));
    }
    let flags = match fields.get("flags") {
        None => Vec::new(),
        Some(value) => string_list(value, &context, "flags")?,
    };
    if let Some(flag) = flags
        .iter()
        .find(|flag| !flag.strip_prefix("--").is_some_and(is_word))
    {
        return Err(format!("{context}: invalid flag {flag:?}"));
    }
    if name.is_none() && flags.is_empty() {
        return Err(format!("{context}: a command needs a name or flags"));
    }
    required_string(fields, "description", &context)?;
    optional_string(fields, "usage", &context)?;
    let args = fields.get("args").unwrap_or(&Value::Null);
    check_first_arg(&string_list(args, &context, "args")?, first_arg, &context)?;
    Ok(command.clone())
}
