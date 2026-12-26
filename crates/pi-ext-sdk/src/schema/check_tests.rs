use serde_json::json;

use crate::schema::{Schema, check, sample, validate};

fn config() -> Schema {
    Schema::object()
        .prop(
            "thinking",
            Schema::choice_described(&[("inherit", "the session's level"), ("high", "high")])
                .default("inherit"),
        )
        .prop(
            "auto",
            Schema::any_of([Schema::integer().min(0).max(100), Schema::constant(false)])
                .default(10),
        )
        .prop(
            "tools",
            Schema::array(Schema::string().suggest("tool").examples([json!("read")])).unique(),
        )
        .prop(
            "rules",
            Schema::map(Schema::choice(&["on", "off"])).examples([json!({ "mcp__*": "off" })]),
        )
        .prop(
            "model",
            Schema::string()
                .suggest("model")
                .examples([json!("anthropic/claude")]),
        )
}

#[test]
fn a_built_schema_passes_the_check() {
    check(&config().into_value()).unwrap();
}

#[test]
fn check_names_unsupported_keywords_and_bad_defaults() {
    let bad =
        json!({ "type": "object", "properties": { "a": { "type": "string", "format": "uri" } } });
    assert_eq!(check(&bad).unwrap_err(), "/a: unsupported keyword format");
    let bad = Schema::integer().max(5).default(9).into_value();
    assert!(check(&bad).unwrap_err().contains("default 9 is invalid"));
    let bad = json!({ "type": "string", "enum": ["a", "b"], "x-enumDescriptions": ["a"] });
    assert!(
        check(&bad)
            .unwrap_err()
            .contains("one entry per enum value")
    );
    let bad = Schema::string().suggest("colour").into_value();
    assert!(check(&bad).unwrap_err().contains("unknown x-suggest"));
}

#[test]
fn validate_reports_each_problem_with_its_path() {
    let schema = config().closed().into_value();
    let value = json!({
        "thinking": "low",
        "auto": 200,
        "tools": ["read", "read", 3],
        "rules": { "web": "maybe" },
        "extra": true
    });
    let problems = validate(&schema, &value);
    assert_eq!(
        problems,
        [
            "/thinking: must be one of \"inherit\", \"high\"",
            "/auto: matches none of the allowed shapes",
            "/tools: \"read\" appears twice",
            "/tools/2: expected string",
            "/rules/web: must be one of \"on\", \"off\"",
            "/extra: unknown key",
        ]
    );
    assert!(validate(&schema, &json!({ "auto": false, "tools": [] })).is_empty());
}

#[test]
fn integers_accept_whole_floats_and_reject_fractions() {
    let schema = Schema::integer().into_value();
    assert!(validate(&schema, &json!(3.0)).is_empty());
    assert_eq!(validate(&schema, &json!(3.5)), ["/: expected integer"]);
}

#[test]
fn sample_sets_every_property_from_defaults_and_examples() {
    let value = sample(&config().into_value()).unwrap();
    assert_eq!(
        value,
        json!({
            "thinking": "inherit",
            "auto": 10,
            "tools": ["read"],
            "rules": { "mcp__*": "off" },
            "model": "anthropic/claude"
        })
    );
    assert!(validate(&config().into_value(), &value).is_empty());
}

#[test]
fn sample_needs_a_hint_for_free_strings() {
    let schema = Schema::object().prop("name", Schema::string()).into_value();
    assert_eq!(
        sample(&schema).unwrap_err(),
        "/name: a string needs a default, examples, or enum to sample"
    );
}
