use serde_json::{Value, json};

use super::{FIELDS, parse, split_words};

fn field(key: &str) -> &'static super::Setting {
    FIELDS.iter().find(|f| f.key == key).unwrap()
}

#[test]
fn words_split_like_a_shell() {
    assert_eq!(
        split_words(r#"--model "a b" -e 'x y'  z"#),
        ["--model", "a b", "-e", "x y", "z"]
    );
    assert_eq!(split_words(r#"'' x"#), ["", "x"]);
    assert!(split_words("   ").is_empty());
}

#[test]
fn values_parse_by_kind() {
    assert_eq!(parse(field("idleExitMinutes"), " 15 "), Ok(json!(15)));
    assert!(parse(field("idleExitMinutes"), "soon").is_err());
    assert_eq!(
        parse(field("defaultArgs"), "--model m"),
        Ok(json!(["--model", "m"]))
    );
    assert_eq!(parse(field("piBin"), ""), Ok(Value::Null));
    assert_eq!(parse(field("detachKey"), "ctrl+]"), Ok(json!("ctrl+]")));
    assert!(
        parse(field("detachKey"), "ctrl+c")
            .unwrap_err()
            .contains("Detach key")
    );
    assert!(
        parse(field("launcher"), "auto").is_err(),
        "choices change with enter"
    );
}
