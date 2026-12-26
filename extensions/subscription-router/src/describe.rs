//! `--describe`: `ext/subscription-router.json` and the usage of `/router`, `/codex-status`, and
//! `/codex-switch`. The account files under `ext/subscription-router/` hold credentials and the
//! router's own state, so they are not described.

use pi_ext_sdk::prelude::*;

use crate::config::{AccountStrategy, DEFAULT_RESET_MIN_WAIT_MINUTES, ResetUse, THINKING_LEVELS};
use crate::family::Family;

pub const FILE: &str = "ext/subscription-router.json";

/// A chain or fallback entry. `example` must be an anthropic or openai-codex model, as the
/// sample also sets `account`.
fn entry(example: &str) -> Schema {
    Schema::object()
        .prop(
            "model",
            Schema::string()
                .pattern("^(?!router/)[^/]+/.+$")
                .title("Model")
                .describe("A provider/id model that is not a router model.")
                .suggest("model")
                .examples([json!(example)]),
        )
        .prop(
            "account",
            Schema::integer()
                .min(1)
                .max(99)
                .title("Account")
                .describe("Runs an anthropic or openai-codex model on this account."),
        )
        .prop(
            "thinking",
            Schema::choice(&THINKING_LEVELS)
                .title("Thinking")
                .describe("Thinking level for this model.")
                .suggest("thinking"),
        )
        .required(&["model"])
}

fn profile() -> Schema {
    Schema::object()
        .prop(
            "name",
            Schema::string()
                .title("Name")
                .describe("Display name; Router <id> without it.")
                .examples([json!("Opus first")]),
        )
        .prop(
            "strategy",
            Schema::choice_described(&[
                ("ordered", "The first chain model with quota"),
                ("balanced", "The chain model with the most quota left"),
            ])
            .title("Strategy")
            .default("ordered"),
        )
        .prop(
            "chain",
            Schema::array(entry("anthropic/claude-opus-5-5"))
                .min_items(1)
                .unique()
                .title("Chain")
                .describe("Models to pick from, each listed once."),
        )
        .prop(
            "exhaustionPolicy",
            Schema::choice_described(&[
                ("wait", "Wait for a reset within maxWaitMinutes"),
                ("fail", "Fail at once"),
            ])
            .title("When all are full")
            .default("wait"),
        )
        // The parser needs a number above 0; the subset has no exclusive minimum.
        .prop(
            "maxWaitMinutes",
            Schema::number()
                .min(0)
                .title("Max wait minutes")
                .describe("Longest wait for a reset, above 0; without it the route does not wait.")
                .examples([json!(30)]),
        )
        .required(&["chain"])
}

fn policy(family: Family, fallback_example: &str) -> Schema {
    let strategies: Vec<(&str, &str)> = AccountStrategy::ALL
        .iter()
        .map(|s| s.as_str())
        .zip([
            "Always the chosen account",
            "Stay on an account until it is full",
            "Like fill, full at switchAt percent",
            "The account with the most quota left",
        ])
        .collect();
    let resets: Vec<(&str, &str)> = ResetUse::ALL
        .iter()
        .map(|r| r.as_str())
        .zip([
            "Never spend a reset",
            "When the account in use is full",
            "When every account is full",
        ])
        .collect();
    Schema::object()
        .title(family.label())
        .describe("How the router picks the accounts of this provider.")
        .prop(
            "strategy",
            Schema::choice_described(&strategies)
                .title("Strategy")
                .default(AccountStrategy::default().as_str()),
        )
        .prop(
            "account",
            Schema::integer()
                .min(1)
                .max(99)
                .title("Manual account")
                .describe("The account of manual; 1 is pi's own login.")
                .default(1),
        )
        // The parser needs a percent above 0; the subset has no exclusive minimum.
        .prop(
            "switchAt",
            Schema::number()
                .min(0)
                .max(100)
                .title("Switch at percent")
                .describe("Percent used, above 0, at which threshold treats an account as full.")
                .default(90),
        )
        .prop(
            "fallback",
            Schema::array(entry(fallback_example))
                .title("Fallback models")
                .describe("Models of other providers for when every account is full, in order.")
                .default(json!([])),
        )
        .prop(
            "returnWhenAvailable",
            Schema::boolean()
                .title("Return when available")
                .describe("Switch back from a fallback when an account has room.")
                .default(true),
        )
        .prop(
            "useResets",
            Schema::choice_described(&resets)
                .title("Use usage resets")
                .describe("When to spend a banked Codex usage reset.")
                .default(ResetUse::default().as_str()),
        )
        .prop(
            "resetMinWaitMinutes",
            Schema::number()
                .min(0)
                .title("Reset min wait")
                .describe("A full window that frees up sooner is waited out instead of reset.")
                .default(DEFAULT_RESET_MIN_WAIT_MINUTES),
        )
}

fn indicator() -> Schema {
    Schema::object()
        .title("Footer indicator")
        .describe("What the subscription-router footer status shows.")
        .prop("show", Schema::boolean().title("Show").default(true))
        .prop(
            "percent",
            Schema::choice(&["left", "used"])
                .title("Percent")
                .default("left"),
        )
        .prop(
            "window",
            Schema::choice_described(&[
                ("auto", "Weekly percent, reset of the fuller window"),
                ("5h", "The five-hour window"),
                ("7d", "The weekly window"),
            ])
            .title("Window")
            .default("auto"),
        )
        .prop(
            "reset",
            Schema::boolean().title("Reset countdown").default(true),
        )
        .prop(
            "accounts",
            Schema::choice_described(&[
                ("current", "Only the account in use"),
                ("all", "Every account of the provider"),
            ])
            .title("Accounts")
            .default("current"),
        )
        .prop(
            "strategy",
            Schema::boolean()
                .title("Show policy")
                .describe("Add the account policy, or pinned after /router use.")
                .default(false),
        )
}

pub fn schema() -> Schema {
    Schema::object()
        // The parser rejects a document without profiles unless another key is set; the subset
        // cannot say "one of these keys", so the description carries it.
        .prop(
            "profiles",
            Schema::map(profile())
                .title("Router profiles")
                .describe("Profile id (lowercase letters, digits, . _ -) to the profile of router/<id>; required unless another key is set.")
                .examples([json!({
                    "opus": { "chain": [{ "model": "anthropic/claude-opus-5-5" }] }
                })]),
        )
        .prop(
            "autoSwitchOn429",
            Schema::boolean()
                .title("Failover on limits")
                .describe("Account failover on limit errors for models outside router/*.")
                .default(true),
        )
        .prop(
            "accounts",
            Schema::object()
                .title("Account policies")
                .describe("The account policy of each subscription provider.")
                .prop(
                    Family::Anthropic.base(),
                    policy(Family::Anthropic, "openai-codex/gpt-5.5"),
                )
                .prop(
                    Family::Codex.base(),
                    policy(Family::Codex, "anthropic/claude-opus-5-5"),
                )
                .closed(),
        )
        .prop("indicator", indicator())
}

pub fn settings() -> Settings {
    Settings::file("config", FILE, schema())
        .title("Router config")
        .describe("Read when pi starts; an invalid file is ignored whole. PI_ROUTER_CONFIG replaces the path.")
}

fn provider() -> Arg {
    Arg::choice_described(
        "provider",
        &[
            ("claude", "Anthropic accounts"),
            ("codex", "OpenAI Codex accounts"),
        ],
    )
}

pub fn router_usage() -> Usage {
    Usage::new()
        .panel()
        .sub(
            "status",
            "Cached usage, profile picks, and recent decisions",
            Usage::new(),
        )
        .sub("refresh", "Read usage and model lists now", Usage::new())
        .sub(
            "reset",
            "Clear confirmed blocks and failed account models",
            Usage::new(),
        )
        .sub("manage", "Open the router menu", Usage::new().panel())
        .sub(
            "accounts",
            "List, log in, remove, or switch accounts",
            Usage::new().panel(),
        )
        .sub(
            "profiles",
            "Create, edit, or delete router profiles",
            Usage::new().panel(),
        )
        .sub(
            "add",
            "Add a Codex or Anthropic account",
            Usage::new().panel(),
        )
        .sub(
            "use",
            "Choose the account of this session",
            Usage::new().panel().arg(provider().optional()).arg(
                Arg::string("account")
                    .describe("An account number, or auto for the policy")
                    .optional(),
            ),
        )
        .sub(
            "policy",
            "Edit a provider's account policy",
            Usage::new().panel().arg(provider().optional()),
        )
        .sub(
            "resets",
            "List or spend banked Codex usage resets",
            Usage::new()
                .changes()
                .arg(
                    Arg::integer("account")
                        .describe("Spend one reset on this Codex account")
                        .optional(),
                )
                .opt(Opt::flag("--json", "Answer with the list as JSON"))
                .opt(Opt::flag("--yes", "Spend the reset without a dialog")),
        )
        .sub(
            "indicator",
            "Choose what the footer shows",
            Usage::new().panel(),
        )
        .sub(
            "login",
            "Add an account without dialogs",
            Usage::new()
                .sub(
                    "start",
                    "Start a login and answer its URL as JSON",
                    Usage::new().changes().arg(provider()),
                )
                .sub(
                    "finish",
                    "Finish a login with the pasted code",
                    Usage::new()
                        .changes()
                        .arg(Arg::string("id").describe("The id login start answered"))
                        .arg(Arg::text("pasted").describe("The code or redirect URL")),
                ),
        )
        .sub(
            "remove",
            "Remove an account without a dialog",
            Usage::new()
                .changes()
                .arg(Arg::string("provider").describe("An added account, such as anthropic-2"))
                .opt(Opt::flag("--yes", "Confirm the removal")),
        )
}

pub fn codex_status_usage() -> Usage {
    Usage::new()
}

/// A dialog that picks the Codex account.
pub fn codex_switch_usage() -> Usage {
    Usage::new().panel()
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    Description::new()
        .usage("router", router_usage())
        .usage("codex-status", codex_status_usage())
        .usage("codex-switch", codex_switch_usage())
        .settings(settings())
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
