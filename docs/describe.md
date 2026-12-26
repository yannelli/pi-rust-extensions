# Describe

Created 2026-12-26. Last updated 2026-12-26.

`pi-rust-ext <name> --describe` (and `pi-rust-ext-extra <name> --describe`) prints one JSON document and exits 0 without reading stdin. Hosts such as the Paseo plugin use it to draw settings forms and command menus. Binaries before this feature ignore the flag, print nothing, and exit 0, so an empty stdout means "no description".

The SDK prints it from `Extension::run()`, so an extension needs no flag handling. Extensions whose `main` reads its own flags (`--launch`, `--runner`, `--detach`, `--user`) check those first, and `--describe` reaches `run()` like any other argument. A `main` that does slow work before `run()`, such as a network probe, skips it when `pi_ext_sdk::describe::requested()` is true; `--describe` must answer in well under a second and must not write files.

## Document

| Field | Content |
| --- | --- |
| `describeVersion` | `1`. A field changes meaning only with a new version; hosts ignore fields they do not know. |
| `name` | The extension name, as in `marketplace.json` |
| `sdkVersion`, `protocolVersion` | The SDK crate version and the native protocol version |
| `commands` | `{ name, description, completions, usage? }` for each slash command, in registration order |
| `tools` | `{ name, label, description }` |
| `flags` | The CLI flags, as in `initialize` |
| `shortcuts` | `{ shortcut, description }` |
| `settings` | Settings documents, see below |

Commands and tools registered later through `Host::register_*` are not in the document.

## Settings

Each entry describes one JSON document the extension reads:

| Field | Content |
| --- | --- |
| `id` | Unique within the extension, such as `settings` or `file` |
| `title`, `description` | Labels for the host |
| `location` | `{ "kind": "file", "path": "ext/<name>.json" }`: `<agentDir>/<path>`, and `<cwd>/.pi/<path>` for the project scope. `{ "kind": "setting", "key": "<key>" }`: that key of `<agentDir>/settings.json`, and of `<cwd>/.pi/settings.json` for the project scope. |
| `scopes` | `["global"]` or `["global", "project"]`. The project copy applies only in a project pi trusts. |
| `schema` | An object schema in the subset below |
| `reload` | A slash command that applies a change to a running session, such as `/deferred reload`. Without it, a change applies to new sessions and after `/reload`. |

A host writes the whole document. It keeps keys the schema does not name, so a newer extension's keys survive an older host.

Hosts write only `.json` files under `ext/`, and only plain `settings.json` keys that pi does not own (`packages`, `extensions`, `skills`, `prompts`, `themes`, `defaultProvider`, `defaultModel`, `defaultThinkingLevel`, `enabledModels`, `fastMode`, `trustedProjects`). `describe::check` rejects other locations. Leave out files that hold credentials the extension writes for itself, or the extension's own state.

### Schema subset

`pi_ext_sdk::schema::Schema` builds schemas, and `schema::check` rejects anything outside this subset:

- `type`: `object`, `array`, `string`, `boolean`, `integer`, `number`, or `null`.
- `title`, `description`, `default` (the value the extension uses when the key is absent), `examples`, `deprecated`, `readOnly`.
- `enum` and `const`. `x-enumDescriptions` holds one short explanation per `enum` value.
- `minimum`, `maximum`, `minLength`, `maxLength`, `pattern` (ECMAScript), `minItems`, `maxItems`, `uniqueItems`.
- `properties`, `required`, `additionalProperties` (`false`, or a schema for the values of a map), `items`, `anyOf`.
- `x-suggest`: where a host finds values for a string. One of `model` (`provider/id`), `tool`, `skill`, `mcpServer`, `subagent`, `extension`, `path`, `command`, `thinking`.
- `x-multiline`: long text. `x-secret`: a value the host hides, such as an API key.

`schema::validate(schema, value)` returns each problem with a JSON pointer. Hosts validate with the same rules before they save.

## Command usage

`Description::usage(command, Usage)` describes what follows the command name:

| Field | Content |
| --- | --- |
| `subcommands` | `{ name, description, ...usage }`: a word after the command, each with its own usage |
| `args` | Positional arguments: `{ name, description, type, required, choices, suggest, default }`. `type` is `string` (one word), `integer`, `number`, or `text` (the rest of the line, last only). `choices` are `{ value, description }`. |
| `options` | `{ name: "--flag", description, value?, group? }`. `value` is an argument after the flag. Options of one `group` exclude each other. |
| `panel` | It opens a panel in pi's TUI and prints text without a UI |
| `agent` | It starts an agent turn |
| `changes` | It writes files or settings; a host asks before it runs it from a menu |

A usage with both `subcommands` and `args` takes either a subcommand or the arguments, such as `/plan start` or `/plan <prompt>`. `Usage::check` rejects a `text` argument before the last, a required argument after an optional one, and duplicate subcommands.

## Writing one

Build it in `src/describe.rs`, a test-only module, as `pub fn description() -> Description`. The release binary embeds its JSON from `describe.json` next to `Cargo.toml`, so it carries no builder code, no schema allocations, and no relocations for them:

```rust,ignore
// src/lib.rs
#[cfg(test)]
mod describe;

Extension::new("plan-mode")
    .command("plan", "Enter or manage Plan mode", run)
    .description(include_str!("../describe.json"))

// src/describe.rs
pub fn description() -> Description {
    Description::new().usage("plan", usage()).settings(settings())
}
```

A test in `describe_tests.rs` keeps the file in step with the builders:

```rust,ignore
#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
```

After changing a description, run `PI_EXT_DESCRIBE_UPDATE=1 cargo test -p pi-ext-<name> --lib describe_json_is_current` and commit `describe.json`. Only `--describe` parses the embedded JSON. The document leaves out the usage of a command that a config did not register.

Describe only what the parser reads, with the defaults it applies. Test it against the real parser: `pi_ext_sdk::describe::check(&extension())`, then feed `schema::sample(&schema)` to the parser and assert it parses without warnings, and assert that values the parser rejects fail `schema::validate`. `extensions/plan-mode/src/describe_tests.rs` and `extensions/deferred/src/describe_tests.rs` do this.
