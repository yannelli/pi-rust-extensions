//! `--describe`: `ext/web-search.json`, the API keys in `ext/web-search/keys.json`, the
//! upstream `web-search.json`, and `/web-search` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{Api, NAME};
use crate::tools::{URL_CONTEXT, WEB_SEARCH};

/// The values `Choice::parse` accepts.
fn provider_choice() -> Schema {
    let mut choices = vec![
        ("auto", "Native search, else the first API with a key"),
        ("native", "The search of the current or search model"),
    ];
    choices.extend(Api::ALL.iter().map(|api| (api.id(), api.label())));
    Schema::choice_described(&choices)
}

/// `ProviderSettings` of `api`, whose defaults apply; `None` for other ids.
fn provider(api: Option<Api>) -> Schema {
    let base_url = Schema::string()
        .min_length(1)
        .title("Base URL")
        .describe("The API endpoint; a trailing / is ignored.");
    let base_url = match api {
        Some(api) => base_url.default(api.default_base_url()),
        None => base_url.examples([json!("https://search.example.com")]),
    };
    Schema::object()
        .title(api.map_or("Provider", Api::label))
        .prop("baseUrl", base_url)
        .prop(
            "maxResults",
            // The parser reads any u32 and clamps it to 1..=20.
            Schema::integer()
                .min(1)
                .max(20)
                .title("Max results")
                .describe("Results per search.")
                .default(10),
        )
}

pub fn schema() -> Schema {
    let providers = Api::ALL
        .iter()
        .fold(Schema::map(provider(None)), |schema, api| {
            schema.prop(api.id(), provider(Some(*api)))
        });
    Schema::object()
        .prop(
            "defaultProvider",
            provider_choice()
                .title("Default provider")
                .describe("The provider of a tool without its own choice.")
                .default("auto"),
        )
        .prop(
            "tools",
            Schema::map(provider_choice())
                .title("Tool providers")
                .describe("A tool name to its provider; defaultProvider without it.")
                .prop(WEB_SEARCH, provider_choice().title("Web search"))
                .prop(
                    URL_CONTEXT,
                    provider_choice()
                        .title("URL context")
                        .describe("Brave has no page fetch, so url_context is off with it."),
                ),
        )
        .prop(
            "searchModel",
            Schema::string()
                .pattern("^[^/]+/.+$")
                .title("Search model")
                .describe(
                    "The model for native search as provider/id; the current model without it.",
                )
                .suggest("model")
                .examples([json!("openai/gpt-5.1")]),
        )
        .prop(
            "providers",
            providers
                .title("Providers")
                .describe("Base URL and result count of each search API."),
        )
}

/// `keys::stored`: a provider id to its key. A value that is not a string empties the file.
pub fn keys_schema() -> Schema {
    Api::ALL
        .iter()
        .fold(Schema::map(Schema::string()), |schema, api| {
            schema.prop(
                api.id(),
                Schema::string()
                    .secret()
                    .title(&format!("{} API key", api.label()))
                    .describe(&format!(
                        "Used before the {} environment variable.",
                        api.env()
                    ))
                    .examples([json!(format!("your-{}-key", api.id()))]),
            )
        })
}

/// The upstream `web-search.json` is left out: it lives outside `ext/`, where
/// hosts write, and `searchModel` in `ext/web-search.json` overrides it.
pub fn settings() -> [Settings; 2] {
    [
        Settings::file("settings", &format!("ext/{NAME}.json"), schema())
            .title("web-search.json")
            .describe("The project file replaces global keys and applies only in a trusted project. A change applies at the next search.")
            .project(),
        Settings::file("keys", &format!("ext/{NAME}/keys.json"), keys_schema())
            .title("API keys")
            .describe("The extension writes this file with mode 0600. A change applies at the next search."),
    ]
}

pub fn usage() -> Usage {
    Usage::new().panel().changes()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("web-search", usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
