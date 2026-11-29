//! Keevoro's Cloudflare gallery publisher: `cargo xtask gallery-plugin`.
//!
//! The plugin's source, the Worker it uploads and the built component all
//! live in `plugins/publishers/cloudflare-gallery`, which is also the
//! plugin's package: its source ships with it. This command builds the
//! component again (as `cargo xtask test-plugin` does for the sandbox's
//! test plugin), records in `built.toml` a hash of the source it was built
//! from and of the file it made, and packs the folder so `files.toml`
//! lists every file. A test here makes the same hashes and checks the
//! package, so nothing in the folder can change without the plugin being
//! built and packed again.
//!
//! It needs `rustup target add wasm32-unknown-unknown` and `cargo install
//! wasm-tools`, like the test plugin.

use crate::test_plugin::build_component;
use anyhow::{Context, Result};
use std::path::Path;

/// The plugin's folder.
pub const FOLDER: &str = "plugins/publishers/cloudflare-gallery";

/// What the plugin is built from, relative to the repository. Every file
/// in the folder but these, the built plugin and Keevoro's own lists is
/// refused by the test, so a new source file is not forgotten here.
pub const SOURCES: &[&str] = &[
    "plugins/publishers/cloudflare-gallery/Cargo.toml",
    "plugins/publishers/cloudflare-gallery/Cargo.lock",
    "plugins/publishers/cloudflare-gallery/plugin.toml",
    "plugins/publishers/cloudflare-gallery/src/api.rs",
    "plugins/publishers/cloudflare-gallery/src/files.rs",
    "plugins/publishers/cloudflare-gallery/src/headers.rs",
    "plugins/publishers/cloudflare-gallery/src/lib.rs",
    "plugins/publishers/cloudflare-gallery/worker/gallery.js",
    "plugins/publishers/cloudflare-gallery/worker/signin.js",
    "crates/keevoro-plugin-host/wit/publisher.wit",
];

/// Files in the folder that are not source: the built plugin, its record,
/// a note for people, and the lists Keevoro writes.
#[cfg(test)]
const NOT_SOURCE: &[&str] = &["plugin.wasm", "built.toml", "README.md", "files.toml", "signature.toml"];

pub const WASM: &str = "plugins/publishers/cloudflare-gallery/plugin.wasm";
pub const RECORD: &str = "plugins/publishers/cloudflare-gallery/built.toml";

/// A hash of the plugin's source, with line endings read as `\n`.
pub fn source_hash(root: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    for path in SOURCES {
        let bytes = std::fs::read(root.join(path)).with_context(|| format!("Couldn't read {path}"))?;
        let text: Vec<u8> = bytes.into_iter().filter(|b| *b != b'\r').collect();
        hasher.update(format!("{path}\n{}\n", text.len()).as_bytes());
        hasher.update(&text);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn record(source: &str, wasm: &str, tools: &str) -> String {
    format!(
        "# Made by `cargo xtask gallery-plugin`. The plugin's source and the file\n\
         # built from it; a test fails if either no longer matches.\n\
         source = \"{source}\"\n\
         wasm = \"{wasm}\"\n\
         built-with = \"{tools}\"\n"
    )
}

/// Builds the plugin, records it and packs its folder.
pub fn build(root: &Path) -> Result<()> {
    let target_dir = root.join("target").join("gallery-plugin");
    let manifest = root.join(FOLDER).join("Cargo.toml");
    let out = root.join(WASM);
    let tools = build_component(root, &manifest, "keevoro_cloudflare_gallery.wasm", &target_dir, &out)?;
    let wasm = blake3::hash(&std::fs::read(&out).context("Couldn't read the built plugin")?);
    std::fs::write(root.join(RECORD), record(&source_hash(root)?, &wasm.to_hex(), &tools))
        .context("Couldn't write the record")?;
    keevoro_plugin::pack(&root.join(FOLDER)).context("Couldn't pack the plugin")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn the_checked_in_gallery_plugin_is_the_one_its_source_makes() {
        let root = repository();
        let record = std::fs::read_to_string(root.join(RECORD)).unwrap();
        let field = |name: &str| {
            record
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{name} = \"")))
                .and_then(|l| l.strip_suffix('"'))
                .unwrap()
                .to_string()
        };
        let rebuild = "The gallery plugin's source has changed since it was built. Run `cargo xtask gallery-plugin` and commit what it makes.";
        assert_eq!(field("source"), source_hash(&root).unwrap(), "{rebuild}");
        let wasm = std::fs::read(root.join(WASM)).unwrap();
        assert_eq!(field("wasm"), blake3::hash(&wasm).to_hex().to_string(), "{rebuild}");
        // Packed, with exactly the files that are there now.
        let package = keevoro_plugin::check_package(&root.join(FOLDER)).expect(rebuild);
        assert_eq!(package.manifest.id, "com.keevoro.publisher.cloudflare-gallery");
        assert_eq!(package.manifest.needs.hosts.len(), 1);
    }

    #[test]
    fn every_file_in_the_plugin_is_either_source_or_made() {
        let root = repository();
        let package = keevoro_plugin::check_package(&root.join(FOLDER)).unwrap();
        for entry in package.files.entries() {
            let full = format!("{FOLDER}/{}", entry.path);
            assert!(
                SOURCES.contains(&full.as_str()) || NOT_SOURCE.contains(&entry.path.as_str()),
                "{} is in the gallery plugin's folder but not in SOURCES in crates/xtask/src/gallery_plugin.rs",
                entry.path
            );
        }
    }
}
