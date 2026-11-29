//! The plugin that tests Keevoro's sandbox: `cargo xtask test-plugin`.
//!
//! Its source is in `crates/keevoro-plugin-host/test-plugin`, and the
//! built, stripped component is checked in beside the tests that use it,
//! so CI and anyone running `cargo test` need no WebAssembly tools. This
//! command builds it again and records, in `test-plugin.toml`, a hash of
//! the source it was built from and of the file it made. A test in that
//! crate makes the same hashes and fails if either differs, so the source
//! cannot change without the checked-in plugin being made again.
//!
//! Building needs two things the rest of Keevoro does not:
//! `rustup target add wasm32-unknown-unknown` and `cargo install
//! wasm-tools`. That target has no operating system at all, so the plugin
//! asks for nothing but Keevoro's own host functions (no WASI).

use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

/// The host crate, where the source and the built plugin live.
pub const CRATE: &str = "crates/keevoro-plugin-host";

/// What the plugin is built from, relative to [`CRATE`]. The test in that
/// crate lists the same files; keep the two in step.
pub const SOURCES: &[&str] = &[
    "test-plugin/Cargo.toml",
    "test-plugin/Cargo.lock",
    "test-plugin/src/lib.rs",
    "wit/publisher.wit",
];

/// The built plugin and the record of what made it, relative to [`CRATE`].
pub const WASM: &str = "tests/test-plugin.wasm";
pub const RECORD: &str = "tests/test-plugin.toml";

const TARGET: &str = "wasm32-unknown-unknown";

/// A hash of the plugin's source. Line endings are read as `\n` so a
/// Windows checkout gives the same hash.
pub fn source_hash(root: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    for path in SOURCES {
        let bytes = std::fs::read(root.join(CRATE).join(path)).with_context(|| format!("Couldn't read {path}"))?;
        let text: Vec<u8> = bytes.into_iter().filter(|b| *b != b'\r').collect();
        hasher.update(format!("{path}\n{}\n", text.len()).as_bytes());
        hasher.update(&text);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// The record kept beside the plugin.
pub fn record(source: &str, wasm: &str, tools: &str) -> String {
    format!(
        "# Made by `cargo xtask test-plugin`. The test plugin's source and the\n\
         # file built from it; a test fails if either no longer matches.\n\
         source = \"{source}\"\n\
         wasm = \"{wasm}\"\n\
         built-with = \"{tools}\"\n"
    )
}

pub(crate) fn tool(root: &Path, program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| {
            format!(
                "Couldn't run {program}. Building the test plugin needs `rustup target add {TARGET}` and `cargo install wasm-tools`."
            )
        })?;
    if !out.status.success() {
        bail!(
            "{program} {} failed:\n{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Builds a guest crate for [`TARGET`] in its own target folder, makes the
/// result a component, strips it to `out` and checks it. Answers which
/// tools made it, for the record. The target folder is removed after, as
/// it is only ever needed to make this one file.
pub(crate) fn build_component(
    root: &Path,
    manifest: &Path,
    core_name: &str,
    target_dir: &Path,
    out: &Path,
) -> Result<String> {
    let installed = tool(root, "rustup", &["target", "list", "--installed"])?;
    if !installed.lines().any(|l| l.trim() == TARGET) {
        bail!("Plugins are built for {TARGET}. Add it with `rustup target add {TARGET}`.");
    }
    let wasm_tools = tool(root, "wasm-tools", &["--version"])?;
    let rustc = tool(root, "rustc", &["--version"])?;
    let status = Command::new("cargo")
        .args(["build", "--release", "--target", TARGET, "--manifest-path"])
        .arg(manifest)
        .env("CARGO_TARGET_DIR", target_dir)
        // `cargo xtask` runs inside Cargo, which sets these for the
        // workspace; the plugin is a workspace of its own.
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(root)
        .status()
        .context("Couldn't run cargo")?;
    if !status.success() {
        bail!("The plugin didn't build.");
    }
    let core = target_dir.join(TARGET).join("release").join(core_name);
    let component = target_dir.join("component.wasm");
    let text = |p: &Path| p.to_string_lossy().into_owned();
    tool(
        root,
        "wasm-tools",
        &["component", "new", &text(&core), "-o", &text(&component)],
    )?;
    tool(
        root,
        "wasm-tools",
        &["strip", "--all", &text(&component), "-o", &text(out)],
    )?;
    tool(root, "wasm-tools", &["validate", &text(out)])?;
    let _ = std::fs::remove_dir_all(target_dir);
    Ok(format!("{rustc}, {wasm_tools}"))
}

/// Builds the plugin, makes it a component, strips it and records it.
pub fn build(root: &Path) -> Result<()> {
    let target_dir = root.join("target").join("test-plugin");
    let manifest = root.join(CRATE).join("test-plugin").join("Cargo.toml");
    let out = root.join(CRATE).join(WASM);
    let tools = build_component(root, &manifest, "keevoro_test_publisher.wasm", &target_dir, &out)?;
    let wasm = blake3::hash(&std::fs::read(&out).context("Couldn't read the built plugin")?);
    std::fs::write(
        root.join(CRATE).join(RECORD),
        record(&source_hash(root)?, &wasm.to_hex(), &tools),
    )
    .context("Couldn't write the record")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_hash_ignores_line_endings_and_sees_any_change() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| {
            for path in SOURCES {
                let p = dir.path().join(CRATE).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        write("a\nb\n");
        let unix = source_hash(dir.path()).unwrap();
        write("a\r\nb\r\n");
        assert_eq!(source_hash(dir.path()).unwrap(), unix);
        write("a\nc\n");
        assert_ne!(source_hash(dir.path()).unwrap(), unix);
    }

    #[test]
    fn the_record_says_what_made_it() {
        let r = record("aa", "bb", "rustc 1.0");
        assert!(r.contains("source = \"aa\"\nwasm = \"bb\"\n"), "{r}");
    }
}
