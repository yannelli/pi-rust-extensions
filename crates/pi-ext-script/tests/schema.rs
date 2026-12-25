use pi_ext_script::schema::{check_schema, extract_json, validate};
use serde_json::json;

fn errs(schema: serde_json::Value, value: serde_json::Value) -> Vec<String> {
    validate(&schema, &value)
}

#[test]
fn types_and_nested_paths() {
    let schema = json!({
        "type": "object",
        "required": ["items"],
        "properties": {"items": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"}}}}}
    });
    assert!(errs(schema.clone(), json!({"items": [{"name": "a"}]})).is_empty());
    assert_eq!(
        errs(schema.clone(), json!({"items": [{"name": 5}]})),
        vec!["/items/0/name: expected string"]
    );
    assert_eq!(errs(schema, json!([])), vec!["/: expected object"]);
    assert_eq!(
        errs(json!({"type": ["string", "null"]}), json!(1)),
        vec!["/: expected string or null"]
    );
    assert!(errs(json!({"type": "integer"}), json!(3.0)).is_empty());
    assert_eq!(
        errs(json!({"type": "integer"}), json!(3.5)),
        vec!["/: expected integer"]
    );
    assert!(errs(json!({"type": "number"}), json!(3)).is_empty());
    assert!(errs(json!({"type": "boolean"}), json!(false)).is_empty());
    assert!(errs(json!({"type": "null"}), json!(null)).is_empty());
    assert_eq!(errs(json!(false), json!(1)), vec!["/: not allowed"]);
    assert!(errs(json!(true), json!(1)).is_empty());
    assert!(
        errs(
            json!({"description": "ignored", "format": "email", "title": "t", "default": 1}),
            json!("x")
        )
        .is_empty()
    );
    assert_eq!(
        errs(
            json!({"properties": {"a/b": {"type": "string"}}}),
            json!({"a/b": 1})
        ),
        vec!["/a~1b: expected string"]
    );
}

#[test]
fn enum_const_and_numbers() {
    assert!(errs(json!({"enum": ["a", 1, null]}), json!(1.0)).is_empty());
    assert_eq!(
        errs(json!({"enum": ["a", "b"]}), json!("c")),
        vec![r#"/: expected one of "a", "b""#]
    );
    assert_eq!(
        errs(json!({"const": {"k": 1}}), json!({"k": 2})),
        vec![r#"/: expected {"k":1}"#]
    );
    assert!(errs(json!({"const": {"k": 1}}), json!({"k": 1})).is_empty());
    let n = json!({"minimum": 1, "maximum": 10, "multipleOf": 0.5});
    assert!(errs(n.clone(), json!(2.5)).is_empty());
    assert_eq!(errs(n.clone(), json!(0)), vec!["/: expected >= 1"]);
    assert_eq!(errs(n.clone(), json!(11)), vec!["/: expected <= 10"]);
    assert_eq!(errs(n, json!(2.3)), vec!["/: expected a multiple of 0.5"]);
    let ex = json!({"exclusiveMinimum": 0, "exclusiveMaximum": 1});
    assert_eq!(errs(ex.clone(), json!(0)), vec!["/: expected > 0"]);
    assert_eq!(errs(ex, json!(1)), vec!["/: expected < 1"]);
    assert!(errs(json!({"multipleOf": 0.1}), json!(0.3)).is_empty());
}

#[test]
fn strings() {
    let s = json!({"minLength": 2, "maxLength": 3, "pattern": "^[a-zé]+$"});
    assert!(
        errs(s.clone(), json!("éé")).is_empty(),
        "lengths count characters"
    );
    assert_eq!(
        errs(s.clone(), json!("a")),
        vec!["/: expected at least 2 characters"]
    );
    assert_eq!(
        errs(s.clone(), json!("abcd")),
        vec!["/: expected at most 3 characters"]
    );
    assert_eq!(
        errs(s, json!("A1")),
        vec![r#"/: does not match pattern "^[a-zé]+$""#]
    );
    assert_eq!(
        errs(json!({"pattern": "("}), json!("x")),
        vec!["/: schema pattern is invalid: missing ')'"]
    );
}

#[test]
fn arrays() {
    let a = json!({"minItems": 1, "maxItems": 3, "uniqueItems": true, "items": {"type": "number"}});
    assert!(errs(a.clone(), json!([1, 2])).is_empty());
    assert_eq!(
        errs(a.clone(), json!([])),
        vec!["/: expected at least 1 items"]
    );
    assert_eq!(
        errs(a.clone(), json!([1, 2, 3, 4])),
        vec!["/: expected at most 3 items"]
    );
    assert_eq!(
        errs(a.clone(), json!([1, 2, 1.0])),
        vec!["/: items 0 and 2 are equal"]
    );
    assert_eq!(errs(a, json!([1, "x"])), vec!["/1: expected number"]);
    let tuple = json!({"prefixItems": [{"type": "string"}, {"type": "number"}], "items": {"type": "boolean"}});
    assert!(errs(tuple.clone(), json!(["a", 1, true, false])).is_empty());
    assert_eq!(
        errs(tuple, json!([1, 1, "no"])),
        vec!["/0: expected string", "/2: expected boolean"]
    );
}

#[test]
fn objects() {
    let o = json!({
        "type": "object",
        "required": ["id", "name"],
        "properties": {"id": {"type": "integer"}, "name": {"type": "string"}},
        "patternProperties": {"^x-": {"type": "string"}},
        "additionalProperties": false,
        "minProperties": 2,
        "maxProperties": 3
    });
    assert!(errs(o.clone(), json!({"id": 1, "name": "n", "x-tag": "t"})).is_empty());
    assert_eq!(
        errs(o.clone(), json!({"id": 1})),
        vec![
            r#"/: expected at least 2 properties"#,
            r#"/: missing required property "name""#
        ]
    );
    assert_eq!(
        errs(o.clone(), json!({"id": 1, "name": "n", "extra": 1})),
        vec![r#"/: unexpected property "extra""#]
    );
    assert_eq!(
        errs(o.clone(), json!({"id": 1, "name": "n", "x-a": 1})),
        vec!["/x-a: expected string"]
    );
    assert_eq!(
        errs(o, json!({"id": 1, "name": "n", "x-a": "1", "x-b": "2"})),
        vec!["/: expected at most 3 properties"]
    );
    let extra_schema = json!({"properties": {"a": {}}, "additionalProperties": {"type": "number"}});
    assert_eq!(
        errs(extra_schema, json!({"a": "x", "b": "y"})),
        vec!["/b: expected number"]
    );
}

#[test]
fn combinators_and_conditionals() {
    let any = json!({"anyOf": [{"type": "string"}, {"type": "number", "minimum": 5}]});
    assert!(errs(any.clone(), json!("s")).is_empty());
    assert!(errs(any.clone(), json!(7)).is_empty());
    assert_eq!(
        errs(any, json!(1)),
        vec!["/: does not match any schema in anyOf", "/: expected >= 5"]
    );
    let one = json!({"oneOf": [{"type": "number"}, {"type": "integer"}]});
    assert!(errs(one.clone(), json!(1.5)).is_empty());
    assert_eq!(
        errs(one, json!(2)),
        vec!["/: matches 2 schemas in oneOf, expected exactly one"]
    );
    let all = json!({"allOf": [{"minLength": 2}, {"maxLength": 3}]});
    assert_eq!(
        errs(all, json!("abcd")),
        vec!["/: expected at most 3 characters"]
    );
    assert_eq!(
        errs(json!({"not": {"type": "null"}}), json!(null)),
        vec!["/: must not match the schema in not"]
    );
    let cond = json!({
        "if": {"properties": {"kind": {"const": "a"}}},
        "then": {"required": ["alpha"]},
        "else": {"required": ["beta"]}
    });
    assert!(errs(cond.clone(), json!({"kind": "a", "alpha": 1})).is_empty());
    assert_eq!(
        errs(cond.clone(), json!({"kind": "a"})),
        vec![r#"/: missing required property "alpha""#]
    );
    assert_eq!(
        errs(cond, json!({"kind": "b"})),
        vec![r#"/: missing required property "beta""#]
    );
}

#[test]
fn refs_and_cycles() {
    let tree = json!({
        "$defs": {"node": {"type": "object", "properties": {"value": {"type": "number"}, "children": {"type": "array", "items": {"$ref": "#/$defs/node"}}}}},
        "$ref": "#/$defs/node"
    });
    assert!(
        errs(
            tree.clone(),
            json!({"value": 1, "children": [{"value": 2, "children": []}]})
        )
        .is_empty()
    );
    assert_eq!(
        errs(tree, json!({"value": 1, "children": [{"value": "x"}]})),
        vec!["/children/0/value: expected number"]
    );
    let legacy = json!({"definitions": {"s": {"type": "string"}}, "properties": {"a": {"$ref": "#/definitions/s"}}});
    assert_eq!(errs(legacy, json!({"a": 1})), vec!["/a: expected string"]);
    let pointer = json!({"properties": {"a": {"type": "string"}, "b": {"$ref": "#/properties/a"}}});
    assert_eq!(errs(pointer, json!({"b": 2})), vec!["/b: expected string"]);
    let self_loop = json!({"$defs": {"a": {"$ref": "#/$defs/b"}, "b": {"$ref": "#/$defs/a"}}, "$ref": "#/$defs/a"});
    assert!(
        errs(self_loop, json!(1)).is_empty(),
        "a pure $ref cycle validates nothing and terminates"
    );
    let root = json!({"type": "object", "properties": {"next": {"$ref": "#"}}});
    assert_eq!(
        errs(root, json!({"next": {"next": 3}})),
        vec!["/next/next: expected object"]
    );
    assert_eq!(
        errs(json!({"$ref": "#/nope"}), json!(1)),
        vec![r##"/: cannot resolve $ref "#/nope""##]
    );
}

#[test]
fn schema_self_check() {
    assert!(check_schema(&json!({"type": "object", "properties": {"a": {"type": ["string", "null"]}}, "$defs": {"x": true}})).is_empty());
    assert_eq!(
        check_schema(&json!({"properties": {"a": {"type": "strng"}}})),
        vec![r#"/properties/a/type: unknown type "strng""#]
    );
    assert_eq!(
        check_schema(&json!({"$ref": "#/$defs/missing"})),
        vec![r##"/$ref: cannot resolve $ref "#/$defs/missing""##]
    );
    assert_eq!(
        check_schema(&json!({"pattern": "[a-"})),
        vec!["/pattern: invalid pattern: missing ']'"]
    );
    assert_eq!(
        check_schema(&json!({"patternProperties": {"(": {}}})),
        vec!["/patternProperties/(: invalid pattern: missing ')'"]
    );
    assert_eq!(
        check_schema(&json!({"items": 5})),
        vec!["/items: schema must be an object or boolean"]
    );
    assert_eq!(
        check_schema(&json!({"required": "a"})),
        vec!["/required: required must be an array of strings"]
    );
    assert_eq!(
        check_schema(&json!({"minLength": -1})),
        vec!["/minLength: minLength must be a non-negative integer"]
    );
    assert_eq!(
        check_schema(&json!({"anyOf": []})),
        vec!["/anyOf: anyOf must be a non-empty array"]
    );
    assert_eq!(
        check_schema(&json!({"allOf": [{"type": 3}]})),
        vec!["/allOf/0/type: type must be a string or array of strings"]
    );
    assert!(
        check_schema(&json!({"x-custom": {"type": "bogus"}})).is_empty(),
        "unknown keywords are ignored"
    );
}

#[test]
fn extract_json_from_answers() {
    assert_eq!(
        extract_json("Sure!\n```json\n{\"ok\": true}\n```"),
        Some(json!({"ok": true}))
    );
    assert_eq!(
        extract_json("```json\nnot json\n```\n```json\n[1]\n```"),
        Some(json!([1]))
    );
    assert_eq!(
        extract_json("  {\"a\": [1, 2]}  "),
        Some(json!({"a": [1, 2]}))
    );
    assert_eq!(extract_json("42"), Some(json!(42)));
    assert_eq!(
        extract_json("Result: {\"msg\": \"a } b\", \"n\": {\"m\": 1}} trailing"),
        Some(json!({"msg": "a } b", "n": {"m": 1}}))
    );
    assert_eq!(
        extract_json("first [not, json] then [\"real\"]"),
        Some(json!(["real"]))
    );
    assert_eq!(extract_json("unbalanced { [ "), None);
    assert_eq!(extract_json(""), None);
}
