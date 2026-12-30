//! Who made an extension and where to read about it. pi shows this in the marketplace.

use serde_json::{Map, Value, json};

use crate::catalog::{
    REPOSITORY, as_object, optional_string, reject_unknown_keys, required_string,
};
use crate::origins::add_origins;

const AUTHOR_KEYS: [&str; 2] = ["name", "handle"];
const MAX_NAME_CHARS: usize = 64;
const MAX_URL_CHARS: usize = 200;
/// Repository URL prefixes and the path from a repository to one of its commits.
const COMMIT_PATHS: [(&str, &str); 2] = [
    ("https://github.com/", "tree"),
    ("https://gitlab.com/", "-/tree"),
];

/// Adds `author`, `website`, `sourceUrl`, and the origins to `extension`. `author` wrote this code, so
/// for a port it is the porter. An extension of this repository without an author gets
/// `default_author`. An external one must name its author.
pub fn add_about(
    extension: &mut Value,
    entry: &Map<String, Value>,
    default_author: Option<&Value>,
    tag: &str,
) -> Result<(), String> {
    let name = extension["name"].as_str().unwrap_or_default();
    let context = format!("extension {name:?}");
    let source_url = source_url(extension, name, tag);
    let is_external = extension.get("source").is_some();

    let author = match entry.get("author") {
        Some(author) => Some(checked_author(author, &context)?),
        None if is_external => return Err(format!("{context}: author is required")),
        None => default_author.cloned(),
    };
    let website = optional_string(entry, "website", &context)?;
    if let Some(website) = website.filter(|website| !is_https_url(website)) {
        return Err(format!("{context}: invalid website {website:?}"));
    }

    extension["sourceUrl"] = json!(source_url);
    if let Some(author) = author {
        extension["author"] = author;
    }
    if let Some(website) = website {
        extension["website"] = json!(website);
    }
    add_origins(extension, entry, &context)
}

/// `{ "name": ..., "handle": ... }`. The optional handle is a GitHub login without `@`.
pub fn checked_author(author: &Value, context: &str) -> Result<Value, String> {
    let context = format!("{context}: author");
    let fields = as_object(author, &context)?;
    reject_unknown_keys(fields, &AUTHOR_KEYS, &context)?;
    let name = required_string(fields, "name", &context)?;
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(format!("{context}: invalid name {name:?}"));
    }
    let handle = optional_string(fields, "handle", &context)?;
    if let Some(handle) = handle.filter(|handle| !is_github_login(handle)) {
        return Err(format!("{context}: invalid handle {handle:?}"));
    }
    Ok(author.clone())
}

/// The code of the released version: the pinned commit, or the directory at the release tag. On a
/// host without a known commit path it is the repository, since a guessed path would not open.
fn source_url(extension: &Value, name: &str, tag: &str) -> String {
    let source = |key: &str| extension.pointer(&format!("/source/{key}"))?.as_str();
    let commit_path = |repository: &str| {
        COMMIT_PATHS
            .iter()
            .find(|(prefix, _)| repository.starts_with(prefix))
            .map(|(_, path)| *path)
    };
    match (source("repository"), source("commit")) {
        (Some(repository), Some(commit)) => match commit_path(repository) {
            Some(path) => format!("{repository}/{path}/{commit}"),
            None => repository.to_string(),
        },
        (Some(repository), None) => repository.to_string(),
        _ => format!("https://github.com/{REPOSITORY}/tree/{tag}/extensions/{name}"),
    }
}

fn is_github_login(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !login.starts_with('-')
        && !login.ends_with('-')
        && !login.contains("--")
}

pub fn is_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    url.len() <= MAX_URL_CHARS
        && url
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>' | b'\\'))
        && !authority.contains('@')
        && is_domain_name(host)
        && (port.is_empty()
            || port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok())
}

/// Two or more labels of letters, digits, and `-`. The last label starts with a letter, because
/// a URL parser reads a host that ends in a number as an IPv4 address.
fn is_domain_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|label| label.starts_with(|c: char| c.is_ascii_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(extension: Value, entry: Value) -> Result<Value, String> {
        let default = json!({ "name": "Ryan Yannelli", "handle": "yannelli" });
        let mut extension = extension;
        add_about(
            &mut extension,
            entry.as_object().unwrap(),
            Some(&default),
            "v1.0.0",
        )?;
        Ok(extension)
    }

    const PIN: &str = "216c992ee8031e29e27ef39426dd85a81acfa23e";

    fn external(repository: &str) -> Value {
        json!({ "name": "outside", "source": { "repository": repository, "commit": PIN } })
    }

    #[test]
    fn extensions_here_get_the_default_author_and_their_directory() {
        let url = "https://github.com/yannelli/pi-rust-extensions/tree/v1.0.0/extensions/todo";
        assert_eq!(
            about(json!({ "name": "todo" }), json!({})).unwrap(),
            json!({
                "name": "todo", "sourceUrl": url,
                "author": { "name": "Ryan Yannelli", "handle": "yannelli" },
            })
        );
        let author = json!({ "name": "Ada", "handle": "a-b" });
        let website = "https://ada.dev:8443/todo?a=1";
        let entry = json!({ "author": author, "website": website });
        let todo = about(json!({ "name": "todo" }), entry).unwrap();
        assert_eq!(todo["author"], author);
        assert_eq!(todo["website"], website);
    }

    #[test]
    fn external_extensions_name_their_author_and_link_the_pin() {
        let repository = "https://github.com/acme/outside";
        let error = about(external(repository), json!({})).unwrap_err();
        assert_eq!(error, "extension \"outside\": author is required");
        let entry = json!({ "author": { "name": "Acme", "handle": "acme" } });
        for (repository, expected) in [
            (repository, format!("{repository}/tree/{PIN}")),
            (
                "https://gitlab.com/acme/outside",
                format!("https://gitlab.com/acme/outside/-/tree/{PIN}"),
            ),
            (
                "https://git.acme.dev/outside",
                "https://git.acme.dev/outside".to_string(),
            ),
        ] {
            let outside = about(external(repository), entry.clone()).unwrap();
            assert_eq!(outside["sourceUrl"], expected);
        }
    }

    #[test]
    fn rejects_values_that_pi_should_not_show() {
        for (entry, expected) in [
            (json!({ "author": "Ada" }), "expected a JSON object"),
            (json!({ "author": { "handle": "ada" } }), "name is required"),
            (
                json!({ "author": { "name": "A\u{1b}[31m" } }),
                "invalid name",
            ),
            (
                json!({ "author": { "name": "Ada", "email": "a@b.c" } }),
                "unknown field \"email\"",
            ),
            (
                json!({ "author": { "name": "Ada", "handle": "@ada" } }),
                "invalid handle",
            ),
            (json!({ "website": "http://ada.dev" }), "invalid website"),
            (
                json!({ "author": { "name": "Ada", "handle": "a--b" } }),
                "invalid handle",
            ),
            (json!({ "website": "https://ada" }), "invalid website"),
            (json!({ "website": "https://:1.2" }), "invalid website"),
            (
                json!({ "website": "https://ada.dev:abc/" }),
                "invalid website",
            ),
            (
                json!({ "website": "https://ada.dev:99999" }),
                "invalid website",
            ),
            (json!({ "website": "https://ada.999/" }), "invalid website"),
            (
                json!({ "website": "https://github.com@evil.dev/" }),
                "invalid website",
            ),
            (
                json!({ "website": "https://ada.dev/\u{7}x" }),
                "invalid website",
            ),
        ] {
            let error = about(json!({ "name": "todo" }), entry).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
