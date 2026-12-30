//! Writes the release `index.json` from `marketplace.json`, the tag, and a directory of archives.

mod about;
mod archives;
mod catalog;
mod extension;
mod external;
mod origins;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::process::ExitCode;

use external::External;

const USAGE: &str =
    "usage: marketplace-index <marketplace.json> <external.json> <tag> <archive-dir> <index.json>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [catalog, externals, tag, dir, out] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (catalog, externals) = (Path::new(catalog), Path::new(externals));
    match run(catalog, externals, tag, Path::new(dir), Path::new(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("marketplace-index: {error}");
            ExitCode::FAILURE
        }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
}

fn run(catalog: &Path, externals: &Path, tag: &str, dir: &Path, out: &Path) -> Result<(), String> {
    let catalog: serde_json::Value = read_json(catalog)?;
    let externals: Vec<External> = read_json(externals)?;
    let archives = archives::collect(dir, &externals)?;
    let version = env!("CARGO_PKG_VERSION");
    let index = catalog::build_index(&catalog, &externals, tag, version, &archives)?;
    std::fs::write(out, catalog::render(&index))
        .map_err(|e| format!("write {}: {e}", out.display()))
}
