//! Packs `extensions/<name>/describe.json` of every extension in `marketplace.json` into one
//! blob of `name\0json\0` records, minified, for `--describe` (see `src/dispatch.rs`).

use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let catalog_path = root.join("marketplace.json");
    println!("cargo::rerun-if-changed={}", catalog_path.display());
    let catalog: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&catalog_path).expect("marketplace.json"))
            .expect("marketplace.json is JSON");
    let mut blob = Vec::new();
    for entry in catalog["extensions"].as_array().expect("extensions") {
        let name = entry["name"].as_str().expect("name");
        let path = root.join("extensions").join(name).join("describe.json");
        println!("cargo::rerun-if-changed={}", path.display());
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|err| panic!("{} is not JSON: {err}", path.display()));
        blob.extend_from_slice(name.as_bytes());
        blob.push(0);
        blob.extend_from_slice(value.to_string().as_bytes());
        blob.push(0);
    }
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("describe.bin");
    std::fs::write(out, blob).expect("write describe.bin");
}
