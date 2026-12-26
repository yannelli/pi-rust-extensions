use std::process::ExitCode;

pub type Extension = (&'static str, fn() -> ExitCode);

/// Every extension's `describe.json`, minified by `build.rs` as `name\0json\0` records. Only
/// `--describe` reads it.
static DESCRIPTIONS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/describe.bin"));

/// The description of `name` from [`DESCRIPTIONS`].
fn description(name: &str) -> Option<&'static str> {
    let text = std::str::from_utf8(DESCRIPTIONS).ok()?;
    let mut parts = text.split('\0');
    while let (Some(id), Some(json)) = (parts.next(), parts.next()) {
        if id == name {
            return Some(json);
        }
    }
    None
}

pub fn run(extensions: &[Extension]) -> ExitCode {
    let name = std::env::args().nth(1).unwrap_or_default();
    match extensions.iter().find(|(id, _)| *id == name) {
        Some((_, run)) => {
            if pi_ext_sdk::describe::requested()
                && let Some(json) = description(&name)
            {
                pi_ext_sdk::describe::provide(json);
            }
            run()
        }
        None => {
            let names: Vec<&str> = extensions.iter().map(|(id, _)| *id).collect();
            eprintln!(
                "usage: {} <extension>\nextensions: {}",
                env!("CARGO_BIN_NAME"),
                names.join(", ")
            );
            ExitCode::from(2)
        }
    }
}

#[test]
fn dispatch_matches_marketplace() {
    let catalog: pi_ext_e2e::Value = include_str!("../../../marketplace.json").parse().unwrap();
    let mut expected: Vec<&str> = catalog["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["binary"].as_str().unwrap_or("pi-rust-ext") == env!("CARGO_BIN_NAME"))
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    let mut actual: Vec<&str> = super::EXTENSIONS.iter().map(|(id, _)| *id).collect();
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn every_extension_has_its_description() {
    for (name, _) in super::EXTENSIONS {
        let json = description(name).unwrap_or_else(|| panic!("no description of {name}"));
        let path = format!(
            "{}/../../extensions/{name}/describe.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let committed: pi_ext_e2e::Value = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(
            json.parse::<pi_ext_e2e::Value>().unwrap(),
            committed,
            "{name}"
        );
    }
}
