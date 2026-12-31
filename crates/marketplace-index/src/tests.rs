use serde_json::{Value, json};

use crate::archives::{self, Archive, TARGETS};
use crate::catalog::{is_extension_name, is_version, render};
use crate::external::External;

const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn sample_archives() -> Vec<Archive> {
    archives_with(&[])
}

fn archives_with(externals: &[External]) -> Vec<Archive> {
    archives::archive_keys(externals)
        .map(|(binary, target)| Archive {
            binary: binary.to_string(),
            target,
            file_name: archives::archive_name(binary, target),
            sha256: DIGEST.to_string(),
            size: 10,
        })
        .collect()
}

fn build_index(
    catalog: &Value,
    tag: &str,
    version: &str,
    archives: &[Archive],
) -> Result<Value, String> {
    crate::catalog::build_index(catalog, &[], tag, version, archives)
}

fn sample_external(name: &str, binary: &str) -> External {
    External {
        name: name.into(),
        binary: binary.into(),
        version: "2.3.4".into(),
        repository: format!("https://github.com/acme/{name}"),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        platforms: vec!["x86_64-unknown-linux-musl".into()],
    }
}

fn sample_catalog() -> Value {
    json!({
        "schemaVersion": 1,
        "minPiVersion": "0.8.0",
        "extensions": [
            { "name": "todo", "displayName": "Todo", "description": "Tracks tasks.", "tags": ["tui"] }
        ]
    })
}

fn repository_index() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../marketplace.json");
    let catalog: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let externals: Vec<External> = catalog["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["external"] == true)
        .map(|entry| {
            sample_external(
                entry["name"].as_str().unwrap(),
                entry["binary"].as_str().unwrap(),
            )
        })
        .collect();
    crate::catalog::build_index(
        &catalog,
        &externals,
        &format!("v{version}"),
        version,
        &archives_with(&externals),
    )
    .expect("marketplace.json must pass the release index generator")
}

#[test]
fn repository_catalog_is_valid() {
    let index = repository_index();
    let entries = index["extensions"].as_array().unwrap();
    for binary in archives::BINARIES {
        assert!(entries.iter().any(|entry| entry["binary"] == binary));
    }
    for entry in entries {
        assert!(entry["author"]["name"].is_string(), "{}", entry["name"]);
    }
}

// pi keys a disabled extension by args[0], so changing it re-enables rewind.
#[test]
fn repository_rewind_keeps_its_native_path() {
    let index = repository_index();
    let rewind = index["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "rewind")
        .expect("marketplace.json lists rewind");
    assert_eq!(rewind["binary"], "pi-rust-rewind");
    assert_eq!(rewind["args"], json!(["rewind"]));
}

fn build_error(catalog: &Value) -> String {
    build_index(catalog, "v0.1.0", "0.1.0", &sample_archives()).unwrap_err()
}

#[test]
fn builds_contract_index() {
    let index = build_index(&sample_catalog(), "v0.1.0", "0.1.0", &sample_archives()).unwrap();
    let base = "https://github.com/yannelli/pi-rust-extensions/releases/download/v0.1.0";
    assert_eq!(index["schemaVersion"], 1);
    assert_eq!(index["repository"], "yannelli/pi-rust-extensions");
    assert_eq!(index["tag"], "v0.1.0");
    assert_eq!(index["protocolVersion"], 1);
    assert_eq!(index["minPiVersion"], "0.8.0");
    let binaries = index["binaries"]["pi-rust-ext"].as_object().unwrap();
    assert_eq!(binaries.len(), 5);
    assert_eq!(
        binaries["x86_64-pc-windows-msvc"],
        json!({ "url": format!("{base}/pi-rust-ext-x86_64-pc-windows-msvc.zip"), "sha256": DIGEST, "size": 10 })
    );
    assert_eq!(
        binaries["aarch64-apple-darwin"]["url"],
        format!("{base}/pi-rust-ext-aarch64-apple-darwin.tar.gz")
    );
    assert_eq!(
        index["extensions"][0],
        json!({
            "name": "todo", "displayName": "Todo", "description": "Tracks tasks.", "version": "0.1.0",
            "binary": "pi-rust-ext", "args": ["todo"], "tags": ["tui"], "platforms": TARGETS,
            "sourceUrl": "https://github.com/yannelli/pi-rust-extensions/tree/v0.1.0/extensions/todo",
        })
    );
    let keys: Vec<&str> = index
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "schemaVersion",
            "repository",
            "tag",
            "protocolVersion",
            "minPiVersion",
            "binaries",
            "extensions"
        ]
    );
}

#[test]
fn publishes_only_unambiguous_exact_npm_parity() {
    let mut catalog = sample_catalog();
    let specs = json!(["pi-example@0.36.0", "@scope/example@1.0.0-rc.1"]);
    catalog["extensions"][0]["npmParity"] = specs.clone();
    let index = build_index(&catalog, "v0.1.0", "0.1.0", &sample_archives()).unwrap();
    assert_eq!(index["extensions"][0]["npmParity"], specs);
    for bad in [
        "pkg",
        "pkg@latest",
        "pkg@^1.0.0",
        "npm:pkg@1.0.0",
        "@pkg@1.0.0",
        "a/b@1.0.0",
        "@scope/../b@1.0.0",
    ] {
        catalog["extensions"][0]["npmParity"] = json!([bad]);
        assert!(build_error(&catalog).contains("npmParity"), "{bad}");
    }
    catalog["extensions"][0]["npmParity"] = specs.clone();
    catalog["extensions"].as_array_mut().unwrap().push(json!({
        "name":"second", "displayName":"Second", "description":"Another port", "npmParity": specs
    }));
    assert!(build_error(&catalog).contains("duplicate npmParity"));
}

#[test]
fn separate_binaries_keep_their_own_archives() {
    let mut catalog = sample_catalog();
    let extra = "pi-rust-ext-extra";
    catalog["extensions"].as_array_mut().unwrap().push(json!({
        "name": "chrome", "displayName": "Chrome", "description": "Browser", "binary": extra
    }));
    let mut archives = sample_archives();
    for archive in &mut archives {
        if archive.binary == extra {
            archive.size = 321;
            archive.sha256 = "a".repeat(64);
        }
    }
    let index = build_index(&catalog, "v0.1.0", "0.1.0", &archives).unwrap();
    assert_eq!(index["extensions"][0]["binary"], "pi-rust-ext");
    assert_eq!(index["extensions"][1]["binary"], extra);
    assert_eq!(index["extensions"][1]["platforms"], json!(TARGETS));
    for target in TARGETS {
        let entry = &index["binaries"][extra][target];
        assert_eq!(entry["size"], 321);
        assert_eq!(entry["sha256"], "a".repeat(64));
        assert!(
            entry["url"]
                .as_str()
                .unwrap()
                .ends_with(&archives::archive_name(extra, target))
        );
        assert_eq!(index["binaries"]["pi-rust-ext"][target]["size"], 10);
    }
    archives.pop();
    assert!(build_index(&catalog, "v0.1.0", "0.1.0", &archives).is_err());
}

#[test]
fn external_extensions_use_their_pin() {
    let entry = |extra: Value| {
        let mut base = json!({
            "name": "outside", "displayName": "Outside", "description": "d", "external": true,
            "binary": "pi-ext-outside", "author": { "name": "Acme", "handle": "acme" }
        });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let mut catalog = sample_catalog();
        catalog["extensions"].as_array_mut().unwrap().push(base);
        catalog
    };
    let externals = [sample_external("outside", "pi-ext-outside")];
    let archives = archives_with(&externals);
    let build = |catalog: &Value, archives: &[Archive]| {
        crate::catalog::build_index(catalog, &externals, "v0.1.0", "0.1.0", archives)
    };
    let cli = json!([{ "name": "outside", "description": "d", "args": ["run"] }]);
    let index = build(&entry(json!({ "cli": cli })), &archives).unwrap();
    assert_eq!(
        index["extensions"][1],
        json!({
            "name": "outside", "displayName": "Outside", "description": "d", "version": "2.3.4",
            "binary": "pi-ext-outside", "args": [], "tags": [], "cli": cli,
            "platforms": ["x86_64-unknown-linux-musl"],
            "source": {
                "repository": "https://github.com/acme/outside",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "author": { "name": "Acme", "handle": "acme" },
            "sourceUrl":
                "https://github.com/acme/outside/tree/0123456789abcdef0123456789abcdef01234567",
        })
    );
    let binary = index["binaries"]["pi-ext-outside"].as_object().unwrap();
    assert_eq!(binary.len(), 1);
    assert!(index["extensions"][0].get("source").is_none());

    for (extra, expected) in [
        (json!({ "version": "1.0.0" }), "unknown field \"version\""),
        (json!({ "external": false }), "external must be true"),
        (
            json!({ "binary": "pi-rust-ext-x" }),
            "invalid external binary",
        ),
        (json!({ "binary": "../x" }), "invalid external binary"),
        (json!({ "binary": "other" }), "does not list it"),
        (json!({ "name": "elsewhere" }), "does not list it"),
    ] {
        let error = build(&entry(extra), &archives).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let error = build(&sample_catalog(), &archives).unwrap_err();
    assert!(error.contains("not in marketplace.json"), "{error}");
    let error = build(&entry(json!({})), &sample_archives()).unwrap_err();
    assert!(
        error.contains("missing archive for pi-ext-outside"),
        "{error}"
    );
}

#[test]
fn external_extensions_cannot_share_a_binary() {
    let externals = ["a", "b"].map(|name| sample_external(name, "shared"));
    let entries = ["a", "b"].map(|name| {
        json!({ "name": name, "displayName": name, "description": "d", "external": true, "binary": "shared", "author": { "name": "Acme" } })
    });
    let catalog = json!({ "schemaVersion": 1, "extensions": entries });
    let archives = archives_with(&externals[..1]);
    let error = crate::catalog::build_index(&catalog, &externals, "v0.1.0", "0.1.0", &archives)
        .unwrap_err();
    assert!(
        error.contains("another extension uses the binary"),
        "{error}"
    );
}

#[test]
fn defaults_min_pi_version_and_renders_trailing_newline() {
    let catalog = json!({ "schemaVersion": 1, "extensions": [] });
    let index = build_index(&catalog, "v0.1.0", "0.1.0", &sample_archives()).unwrap();
    assert_eq!(index["minPiVersion"], "0.7.7");
    let text = render(&index);
    assert!(text.ends_with("}\n"));
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), index);
}

#[test]
fn rejects_tag_that_does_not_match_version() {
    let archives = sample_archives();
    assert!(build_index(&sample_catalog(), "v0.2.0", "0.1.0", &archives).is_err());
    assert!(build_index(&sample_catalog(), "0.1.0", "0.1.0", &archives).is_err());
    assert!(build_index(&sample_catalog(), "v0.1.0/../x", "0.1.0/../x", &archives).is_err());
}

#[test]
fn rejects_invalid_catalogs() {
    let cases = [
        (
            json!({ "schemaVersion": 2, "extensions": [] }),
            "schemaVersion",
        ),
        (json!({ "schemaVersion": 1 }), "extensions must be an array"),
        (
            json!({ "schemaVersion": 1, "extensions": [], "extra": 1 }),
            "unknown field",
        ),
        (
            json!({ "schemaVersion": 1, "minPiVersion": "latest", "extensions": [] }),
            "minPiVersion",
        ),
        (
            json!({ "schemaVersion": 1, "protocolVersion": 0, "extensions": [] }),
            "protocolVersion",
        ),
    ];
    for (catalog, expected) in cases {
        let error = build_error(&catalog);
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn rejects_invalid_extensions() {
    let entry = |extra: Value| {
        let mut base = json!({ "name": "todo", "displayName": "Todo", "description": "d" });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({ "schemaVersion": 1, "extensions": [base] })
    };
    let cases = [
        (
            entry(json!({ "name": "../todo" })),
            "invalid extension name",
        ),
        (entry(json!({ "name": "Todo" })), "invalid extension name"),
        (entry(json!({ "binary": "other" })), "unknown binary"),
        (
            entry(json!({ "platforms": [] })),
            "unknown field \"platforms\"",
        ),
        (
            entry(json!({ "displayName": "" })),
            "displayName is required",
        ),
        (entry(json!({ "args": ["other"] })), "args must start"),
        (entry(json!({ "tags": [1] })), "tags must be an array"),
        (entry(json!({ "version": "1.0" })), "invalid version"),
    ];
    for (catalog, expected) in cases {
        let error = build_error(&catalog);
        assert!(error.contains(expected), "{error}");
    }
    let todo = json!({ "name": "todo", "displayName": "Todo", "description": "d" });
    let duplicate = json!({ "schemaVersion": 1, "extensions": [todo.clone(), todo] });
    assert!(build_error(&duplicate).contains("duplicate extension"));
}

#[test]
fn shell_commands_are_checked_and_kept() {
    let catalog = |cli: Value| {
        let mut catalog = sample_catalog();
        catalog["extensions"][0]["cli"] = cli;
        catalog
    };
    let commands = json!([
        { "name": "todos", "usage": "[list]", "description": "Show the todos", "args": ["todo", "show"] },
        { "flags": ["--todo"], "description": "Add a todo", "args": ["todo"] },
    ]);
    let index = build_index(
        &catalog(commands.clone()),
        "v0.1.0",
        "0.1.0",
        &sample_archives(),
    )
    .unwrap();
    assert_eq!(index["extensions"][0]["cli"], commands);
    for (command, expected) in [
        (json!({}), "needs a name or flags"),
        (json!({ "name": "Todos" }), "invalid command name"),
        (json!({ "flags": ["-t"] }), "invalid flag"),
        (json!({ "name": "todos" }), "description is required"),
        (
            json!({ "name": "todos", "description": "d", "args": ["other"] }),
            "args must start",
        ),
        (json!({ "name": "todos", "command": "sh" }), "unknown field"),
    ] {
        let error = build_error(&catalog(json!([command])));
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn validates_names_and_versions() {
    assert!(is_extension_name("todo"));
    assert!(is_extension_name("git-status2"));
    for bad in ["", "-a", "a-", "a/b", "a.b", "A", ".."] {
        assert!(!is_extension_name(bad), "{bad}");
    }
    assert!(is_version("0.1.0"));
    assert!(is_version("1.2.3-rc.1"));
    assert!(is_version("10.0.0-0.alpha-1.01a"));
    for bad in [
        "1.2",
        "1.2.3+build",
        "1.2.x",
        "1.2.3-",
        "1.2.3-a..b",
        "01.2.3",
        "1.02.3",
        "1.2.3-rc.01",
        "v1.2.3",
    ] {
        assert!(!is_version(bad), "{bad}");
    }
}
