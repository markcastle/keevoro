//! `keevoro plugin`: tools for people who write plugins.
//!
//! These work on a plugin's folder on this computer and nothing else. They
//! are not operations on a backup, so they are not in the API's register:
//! the app has no button for them and an AI agent is never offered them,
//! as with `keevoro mcp`, which is also a command of the program rather
//! than an operation. They never open Keevoro's own folders.
//!
//! - `keygen FILE` makes a signing key, in a new file only you can read;
//! - `pack DIR` writes the list of every file with its size and hash;
//! - `sign DIR --key FILE` signs that list and the manifest;
//! - `check DIR` says whether it all holds, and who signed it, and for a
//!   gallery template, whether it keeps the rules it is served under.
//!
//! Everything they check is done by `keevoro-plugin`, the same code that
//! Keevoro will use before it loads a plugin.

use crate::{Code, Failure, Io};
use clap::{Arg, ArgMatches, Command};
use keevoro_plugin::{Error, Finding, Manifest, Needs, PluginKind, TemplateCheck};
use serde_json::{json, Value};
use std::path::PathBuf;

/// The word that starts these commands.
pub const PLUGIN: &str = "plugin";

/// The commands, for clap.
pub fn command() -> Command {
    let folder = || {
        Arg::new("folder")
            .required(true)
            .value_name("FOLDER")
            .value_parser(clap::value_parser!(PathBuf))
            .help("The plugin's folder, holding its plugin.toml")
    };
    Command::new(PLUGIN)
        .about(
            "Tools for people who write Keevoro plugins: make a signing key, pack a plugin, sign it and check it. \
             They work on a plugin's folder and touch no backup.",
        )
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("keygen")
                .about("Makes a new key for signing your plugins, in a new file that only you can read")
                .arg(
                    Arg::new("file")
                        .required(true)
                        .value_name("FILE")
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("Where to keep the key. A file already there is never replaced"),
                ),
        )
        .subcommand(
            Command::new("pack")
                .about("Lists every file in a plugin's folder, with its size and hash, in files.toml")
                .arg(folder()),
        )
        .subcommand(
            Command::new("sign")
                .about("Signs a packed plugin with your key, in signature.toml")
                .arg(folder())
                .arg(
                    Arg::new("key")
                        .long("key")
                        .required(true)
                        .value_name("FILE")
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("Your key, as `keevoro plugin keygen` made it"),
                ),
        )
        .subcommand(
            Command::new("check")
                .about(
                    "Says whether a plugin's manifest is valid, whether its files match their list, and who signed it. \
                     For a gallery template, it also checks what the gallery's content security policy would block",
                )
                .arg(folder()),
        )
}

/// Runs one of the commands, given what clap made of `keevoro plugin ...`.
pub fn run(matches: &ArgMatches, io: &mut Io<'_>) -> Result<Code, Failure> {
    let (word, m) = matches
        .subcommand()
        .ok_or_else(|| Failure::not_understood("Say which: keygen, pack, sign or check."))?;
    let json = m.get_flag("json");
    let path = |name: &str| m.get_one::<PathBuf>(name).cloned().unwrap_or_default();
    let (answer, code) = match word {
        "keygen" => (keygen(&path("file"), json)?, Code::Worked),
        "pack" => (pack(&path("folder"), json)?, Code::Worked),
        "sign" => (sign(&path("folder"), &path("key"), json)?, Code::Worked),
        "check" => check(&path("folder"), json)?,
        _ => return Err(Failure::not_understood("Say which: keygen, pack, sign or check.")),
    };
    match answer {
        Said::Json(value) => writeln!(io.out, "{value}")?,
        Said::Words(lines) => {
            for line in lines {
                writeln!(io.out, "{line}")?;
            }
        }
    }
    Ok(code)
}

/// An answer: exactly one JSON object with `--json`, plain lines without.
enum Said {
    Json(Value),
    Words(Vec<String>),
}

/// A problem from `keevoro-plugin`, with the exit code a script can act on.
fn failure(e: Error, before: &str) -> Failure {
    let code = match e {
        Error::NotAPlugin(_) => Code::NotFound,
        Error::Io { .. } => Code::SomeFiles,
        _ => Code::Refused,
    };
    Failure::new(code, format!("{before}{e}"))
}

fn shown_path(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn keygen(file: &std::path::Path, json: bool) -> Result<Said, Failure> {
    let key = keevoro_plugin::SecretKey::generate().map_err(|e| failure(e, ""))?;
    key.write_new(file).map_err(|e| failure(e, ""))?;
    let public = key.public();
    if json {
        return Ok(Said::Json(json!({
            "file": shown_path(file),
            "fingerprint": public.fingerprint(),
            "publicKey": public.to_string(),
        })));
    }
    Ok(Said::Words(vec![
        format!("Made a new signing key in {}.", shown_path(file)),
        format!("Its fingerprint is {}.", public.fingerprint()),
        format!("Its public key, for anyone who checks your plugins: {public}"),
        "Keep the file private and safe: anyone who has it can sign plugins as you, and without it you can't sign an update."
            .to_string(),
    ]))
}

fn pack(folder: &std::path::Path, json: bool) -> Result<Said, Failure> {
    let packed = keevoro_plugin::pack(folder).map_err(|e| failure(e, ""))?;
    let m = &packed.manifest;
    if json {
        return Ok(Said::Json(json!({
            "id": m.id,
            "version": m.version.to_string(),
            "files": packed.files.entries().len(),
            "bytes": packed.files.total_size(),
            "signatureNowStale": packed.signature_now_stale,
        })));
    }
    let mut said = vec![format!(
        "Packed {} {}: {}, {}, listed in files.toml.",
        m.name,
        m.version,
        count(packed.files.entries().len(), "file", "files"),
        count(
            usize::try_from(packed.files.total_size()).unwrap_or(usize::MAX),
            "byte",
            "bytes"
        ),
    )];
    if packed.signature_now_stale {
        said.push("Its old signature no longer matches, so sign it again.".to_string());
    }
    said.push(format!(
        "Sign it next with `keevoro plugin sign {} --key FILE`.",
        shown_path(folder)
    ));
    Ok(Said::Words(said))
}

fn sign(folder: &std::path::Path, key: &std::path::Path, json: bool) -> Result<Said, Failure> {
    let key = keevoro_plugin::SecretKey::read(key).map_err(|e| failure(e, ""))?;
    let package = keevoro_plugin::sign(folder, &key).map_err(|e| failure(e, ""))?;
    let print = key.public().fingerprint();
    if json {
        return Ok(Said::Json(json!({
            "id": package.manifest.id,
            "version": package.manifest.version.to_string(),
            "package": package.hash.to_string(),
            "signedBy": { "fingerprint": print, "publicKey": key.public().to_string() },
        })));
    }
    Ok(Said::Words(vec![format!(
        "Signed {} {} with the key {print}, in signature.toml.",
        package.manifest.name, package.manifest.version
    )]))
}

fn check(folder: &std::path::Path, json: bool) -> Result<(Said, Code), Failure> {
    let package = keevoro_plugin::check_package(folder).map_err(|e| failure(e, "This plugin doesn't check: "))?;
    // A pack is opened as Keevoro would open it, and a template is checked
    // against the rules it will be served under.
    let template = if package.manifest.kind == PluginKind::Pack {
        let pack = keevoro_plugin::Pack::open(folder).map_err(|e| failure(e, "This pack doesn't check: "))?;
        if package.manifest.interface.to_string() == keevoro_plugin::TEMPLATE_INTERFACE {
            Some(keevoro_plugin::check_template(&pack).map_err(|e| failure(e, "This template doesn't check: "))?)
        } else {
            None
        }
    } else {
        None
    };
    let m = &package.manifest;
    let files = package.files.entries().len();
    let passes = template.as_ref().is_none_or(TemplateCheck::passes);
    let code = if passes { Code::Worked } else { Code::Refused };
    if json {
        let found = |all: &mut dyn Iterator<Item = &Finding>| {
            all.map(|f| json!({ "path": f.path, "line": f.line, "words": f.words }))
                .collect::<Vec<_>>()
        };
        let mut answer = json!({
            "id": m.id,
            "name": m.name,
            "version": m.version.to_string(),
            "kind": kind_word(m.kind),
            "interface": m.interface.to_string(),
            "author": m.author,
            "files": files,
            "bytes": package.files.total_size(),
            "package": package.hash.to_string(),
            "signedBy": package.signed_by.map(|k| json!({ "fingerprint": k.fingerprint(), "publicKey": k.to_string() })),
            "needs": {
                "hosts": m.needs.hosts.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "keys": m.needs.keys.iter().map(|k| json!({ "name": k.name, "label": k.label })).collect::<Vec<_>>(),
                "fileContents": m.needs.file_contents,
            },
        });
        if let Some(t) = &template {
            answer["template"] = json!({
                "passes": t.passes(),
                "refused": found(&mut t.refused()),
                "warnings": found(&mut t.warnings()),
            });
        }
        return Ok((Said::Json(answer), code));
    }
    let mut said = vec![
        describe(m),
        "The manifest is valid.".to_string(),
        match files {
            0 => "It has no files but its manifest, and that matches its list.".to_string(),
            1 => "Its 1 file matches its list.".to_string(),
            n => format!("All {n} files match their list."),
        },
    ];
    said.extend(needs_words(&m.needs));
    if let Some(t) = &template {
        said.extend(template_words(t));
    }
    said.push(match package.signed_by {
        Some(key) => format!("Signed by its author, with the key {}.", key.fingerprint()),
        None => "Not signed yet. `keevoro plugin sign` signs it.".to_string(),
    });
    said.push(format!("Its package hash, for Keevoro's catalogue: {}", package.hash));
    if !passes {
        // What must be put right goes where problems go, after the rest.
        let mut lines = said;
        lines.push(String::new());
        return Err(Failure::new(Code::Refused, lines.join("\n")));
    }
    Ok((Said::Words(said), code))
}

/// What the template checks found, for people.
fn template_words(t: &TemplateCheck) -> Vec<String> {
    let refused: Vec<&Finding> = t.refused().collect();
    let warnings: Vec<&Finding> = t.warnings().collect();
    let mut said = Vec::new();
    if refused.is_empty() && warnings.is_empty() {
        said.push(format!(
            "It is a gallery template, and it keeps every rule for {}: nothing in it would be blocked or would reach outside the gallery.",
            keevoro_plugin::TEMPLATE_INTERFACE
        ));
        return said;
    }
    if refused.is_empty() {
        said.push(format!(
            "It is a gallery template, and it keeps the rules for {}. {} worth a look:",
            keevoro_plugin::TEMPLATE_INTERFACE,
            count(warnings.len(), "thing is", "things are")
        ));
    } else {
        said.push(format!(
            "It is a gallery template, but it can't be used until {} put right:",
            count(refused.len(), "thing is", "things are")
        ));
        said.extend(refused.iter().map(|f| format!("  {f}")));
        if !warnings.is_empty() {
            said.push(format!(
                "And {} worth a look:",
                count(warnings.len(), "thing is", "things are")
            ));
        }
    }
    said.extend(warnings.iter().map(|f| format!("  {f}")));
    said.push(
        "These checks help you keep to the rules. What keeps visitors safe is the content security policy every gallery is served with."
            .to_string(),
    );
    said
}

fn kind_word(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Pack => "pack",
        PluginKind::Component => "component",
        PluginKind::Native => "native",
    }
}

/// `Example Storage 1.2.0 (com.example.storage), a component for
/// destination@1, by Example Ltd.`
fn describe(m: &Manifest) -> String {
    let kind = match m.kind {
        PluginKind::Pack => "a pack",
        PluginKind::Component => "a component",
        PluginKind::Native => "a native plugin, not sandboxed,",
    };
    format!(
        "{} {} ({}), {kind} for {}, by {}.",
        m.name, m.version, m.id, m.interface, m.author
    )
}

fn needs_words(needs: &Needs) -> Vec<String> {
    if needs.hosts.is_empty() && needs.keys.is_empty() && !needs.file_contents {
        return vec!["It needs nothing from Keevoro: no network, no keys and no files.".to_string()];
    }
    let mut said = Vec::new();
    if !needs.hosts.is_empty() {
        let hosts: Vec<String> = needs.hosts.iter().map(ToString::to_string).collect();
        said.push(format!("It may reach {}.", in_a_list(&hosts)));
    }
    if !needs.keys.is_empty() {
        let labels: Vec<String> = needs.keys.iter().map(|k| k.label.clone()).collect();
        said.push(format!("It asks you for {}.", in_a_list(&labels)));
    }
    if needs.file_contents {
        said.push("It reads the files you back up.".to_string());
    }
    said
}

/// `a`, `a and b`, `a, b and c`.
fn in_a_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    struct Ran {
        code: Code,
        out: String,
        err: String,
    }

    /// Runs `keevoro ARGS` in the test program. Opening Keevoro fails the
    /// test: these commands must never touch its folders.
    fn keevoro(args: &[&str]) -> Ran {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut input = std::io::Cursor::new(Vec::new());
        let mut io = Io {
            out: &mut out,
            err: &mut err,
            input: &mut input,
            env: &|_| None,
            watched: false,
            keyboard: false,
            ask_hidden: &|_| None,
        };
        let opener = |_: &Io<'_>| -> Result<keevoro_api::Keevoro, Failure> {
            panic!("a plugin command opened Keevoro's folders")
        };
        let mut all = vec!["keevoro".into()];
        all.extend(args.iter().map(std::ffi::OsString::from));
        let code = crate::run(all, &mut io, &opener);
        Ran {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    fn text(path: &Path) -> String {
        path.display().to_string()
    }

    const MANIFEST: &str = r#"id = "com.example.storage"
name = "Example Storage"
purpose = "Backs up to a folder in your Example Storage account."
version = "1.2.0"
interface = "destination@1"
kind = "component"
entry = "plugin.wasm"
author = "Example Ltd"
licence = "MIT"

[needs]
hosts = ["api.example.com"]
keys = [{ name = "token", label = "Example access token" }]
"#;

    fn plugin(dir: &Path) -> PathBuf {
        let root = dir.join("example-storage");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("plugin.toml"), MANIFEST).unwrap();
        std::fs::write(root.join("plugin.wasm"), b"\0asm made up").unwrap();
        std::fs::write(root.join("README.md"), "A made-up plugin.\n").unwrap();
        root
    }

    #[test]
    fn a_plugin_is_made_packed_signed_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let key = dir.path().join("author.key");

        let made = keevoro(&["plugin", "keygen", &text(&key)]);
        assert_eq!(made.code, Code::Worked, "{}", made.err);
        assert!(made.out.contains("Made a new signing key"), "{}", made.out);
        assert!(made.out.contains("Its fingerprint is "), "{}", made.out);
        assert!(made.out.contains("Keep the file private"), "{}", made.out);
        let secret = std::fs::read_to_string(&key).unwrap();
        let secret = secret
            .lines()
            .find(|l| l.starts_with("secret"))
            .unwrap()
            .split('"')
            .nth(1)
            .unwrap()
            .to_string();
        assert!(
            !made.out.contains(&secret) && !made.err.contains(&secret),
            "the secret is never shown"
        );

        let unsigned = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(unsigned.code, Code::Refused, "not packed yet");
        assert!(unsigned.err.contains("hasn't been packed"), "{}", unsigned.err);

        let packed = keevoro(&["plugin", "pack", &text(&root)]);
        assert_eq!(packed.code, Code::Worked, "{}", packed.err);
        assert!(
            packed.out.contains("Packed Example Storage 1.2.0: 2 files"),
            "{}",
            packed.out
        );
        assert!(packed.out.contains("keevoro plugin sign"), "{}", packed.out);
        assert!(root.join("files.toml").exists());

        let checked = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(checked.code, Code::Worked, "{}", checked.err);
        for said in [
            "Example Storage 1.2.0 (com.example.storage), a component for destination@1, by Example Ltd.",
            "The manifest is valid.",
            "All 2 files match their list.",
            "It may reach api.example.com.",
            "It asks you for Example access token.",
            "Not signed yet.",
        ] {
            assert!(checked.out.contains(said), "{said}\n{}", checked.out);
        }

        let signed = keevoro(&["plugin", "sign", &text(&root), "--key", &text(&key)]);
        assert_eq!(signed.code, Code::Worked, "{}", signed.err);
        assert!(signed.out.contains("Signed Example Storage 1.2.0"), "{}", signed.out);
        let print = keevoro_plugin::SecretKey::read(&key).unwrap().public().fingerprint();
        assert!(signed.out.contains(&print), "{}", signed.out);
        assert!(!signed.out.contains(&secret));

        let checked = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(checked.code, Code::Worked, "{}", checked.err);
        assert!(
            checked
                .out
                .contains(&format!("Signed by its author, with the key {print}.")),
            "{}",
            checked.out
        );
        assert!(
            checked.out.contains("Its package hash, for Keevoro's catalogue:"),
            "{}",
            checked.out
        );
    }

    #[test]
    fn check_says_what_is_wrong_and_fails() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        assert_eq!(keevoro(&["plugin", "pack", &text(&root)]).code, Code::Worked);
        std::fs::write(root.join("plugin.wasm"), b"\0asm changed").unwrap();
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Refused);
        assert_eq!(
            ran.err.trim(),
            "This plugin doesn't check: \"plugin.wasm\" has changed since the plugin was packed."
        );
        assert!(ran.out.is_empty());

        std::fs::write(
            root.join("plugin.toml"),
            MANIFEST.replace("destination@1", "destination"),
        )
        .unwrap();
        let ran = keevoro(&["plugin", "pack", &text(&root)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(ran.err.contains("In plugin.toml, `interface` must name"), "{}", ran.err);

        let ran = keevoro(&["plugin", "check", &text(&dir.path().join("nowhere"))]);
        assert_eq!(ran.code, Code::NotFound);
        assert!(ran.err.contains("isn't a plugin's folder"), "{}", ran.err);
    }

    #[test]
    fn a_key_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("author.key");
        std::fs::write(&key, "something precious").unwrap();
        let ran = keevoro(&["plugin", "keygen", &text(&key)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(ran.err.contains("won't replace it"), "{}", ran.err);
        assert_eq!(std::fs::read_to_string(&key).unwrap(), "something precious");
    }

    #[test]
    fn signing_with_no_key_or_an_unpacked_plugin_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let ran = keevoro(&[
            "plugin",
            "sign",
            &text(&root),
            "--key",
            &text(&dir.path().join("none.key")),
        ]);
        assert_eq!(ran.code, Code::SomeFiles, "{}", ran.err);
        assert!(ran.err.contains("Couldn't read the key in"), "{}", ran.err);
        let key = dir.path().join("author.key");
        keevoro(&["plugin", "keygen", &text(&key)]);
        let ran = keevoro(&["plugin", "sign", &text(&root), "--key", &text(&key)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(ran.err.contains("hasn't been packed"), "{}", ran.err);
        let ran = keevoro(&["plugin", "sign", &text(&root)]);
        assert_eq!(ran.code, Code::NotUnderstood, "--key is needed");
    }

    #[test]
    fn packing_again_says_the_old_signature_no_longer_matches() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let key = dir.path().join("author.key");
        keevoro(&["plugin", "keygen", &text(&key)]);
        keevoro(&["plugin", "pack", &text(&root)]);
        keevoro(&["plugin", "sign", &text(&root), "--key", &text(&key)]);
        std::fs::write(root.join("README.md"), "Changed.\n").unwrap();
        let ran = keevoro(&["plugin", "pack", &text(&root)]);
        assert!(ran.out.contains("Its old signature no longer matches"), "{}", ran.out);
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(ran.err.contains("signature doesn't match"), "{}", ran.err);
    }

    #[test]
    fn with_json_each_answer_is_one_object() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let key = dir.path().join("author.key");
        let made: Value = serde_json::from_str(&keevoro(&["plugin", "keygen", &text(&key), "--json"]).out).unwrap();
        assert_eq!(made["fingerprint"].as_str().unwrap().len(), 19);
        assert_eq!(made["publicKey"].as_str().unwrap().len(), 64);
        let packed: Value = serde_json::from_str(&keevoro(&["--json", "plugin", "pack", &text(&root)]).out).unwrap();
        assert_eq!(packed["files"], 2);
        let signed: Value =
            serde_json::from_str(&keevoro(&["plugin", "sign", &text(&root), "--key", &text(&key), "--json"]).out)
                .unwrap();
        assert_eq!(signed["signedBy"]["fingerprint"], made["fingerprint"]);
        let checked: Value = serde_json::from_str(&keevoro(&["plugin", "check", &text(&root), "--json"]).out).unwrap();
        assert_eq!(checked["id"], "com.example.storage");
        assert_eq!(checked["kind"], "component");
        assert_eq!(checked["interface"], "destination@1");
        assert_eq!(checked["files"], 2);
        assert_eq!(checked["signedBy"]["publicKey"], made["publicKey"]);
        assert_eq!(checked["needs"]["hosts"], json!(["api.example.com"]));
        assert_eq!(
            checked["needs"]["keys"],
            json!([{ "name": "token", "label": "Example access token" }])
        );
        assert_eq!(checked["needs"]["fileContents"], false);
        assert_eq!(checked["package"].as_str().unwrap().len(), 64);
    }

    /// The Plain template that comes with Keevoro, copied so a test can
    /// change it without touching the repository.
    fn plain(dir: &Path) -> PathBuf {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/templates/plain");
        let root = dir.join("plain");
        std::fs::create_dir_all(&root).unwrap();
        for entry in std::fs::read_dir(&from).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
        }
        root
    }

    #[test]
    fn a_template_is_checked_against_the_rules_it_is_served_under() {
        let dir = tempfile::tempdir().unwrap();
        let root = plain(dir.path());
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Worked, "{}", ran.err);
        assert!(
            ran.out
                .contains("Plain 1.0.0 (com.keevoro.template.plain), a pack for template@1, by Keevoro."),
            "{}",
            ran.out
        );
        assert!(
            ran.out
                .contains("It is a gallery template, and it keeps every rule for template@1"),
            "{}",
            ran.out
        );
        assert!(ran.out.contains("It needs nothing from Keevoro"), "{}", ran.out);

        // A habit worth a look is said, and the check still passes.
        let script = root.join("plain.js");
        let good = std::fs::read_to_string(&script).unwrap();
        std::fs::write(&script, format!("{good}\nlocalStorage.setItem('seen', '1')\n")).unwrap();
        keevoro(&["plugin", "pack", &text(&root)]);
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Worked, "{}", ran.err);
        assert!(
            ran.out
                .contains("it keeps the rules for template@1. 1 thing is worth a look:"),
            "{}",
            ran.out
        );
        assert!(ran.out.contains("  plain.js, line "), "{}", ran.out);
        assert!(
            ran.out
                .contains("What keeps visitors safe is the content security policy"),
            "{}",
            ran.out
        );

        // Something the policy would block stops it, with every problem said.
        let page = root.join("index.html");
        let html = std::fs::read_to_string(&page).unwrap();
        let broken = html.replace(
            "</body>",
            "<script src=\"https://cdn.example.com/x.js\"></script>\n<p onclick=\"go()\">Hi</p>\n</body>",
        );
        std::fs::write(&page, broken).unwrap();
        keevoro(&["plugin", "pack", &text(&root)]);
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(
            ran.err.contains("but it can't be used until 2 things are put right:"),
            "{}",
            ran.err
        );
        assert!(
            ran.err.contains("<script> loads \"https://cdn.example.com/x.js\""),
            "{}",
            ran.err
        );
        assert!(ran.err.contains("onclick= runs script"), "{}", ran.err);
        assert!(ran.err.contains("And 1 thing is worth a look:"), "{}", ran.err);

        let checked: Value = serde_json::from_str(&keevoro(&["plugin", "check", &text(&root), "--json"]).out).unwrap();
        assert_eq!(checked["kind"], "pack");
        assert_eq!(checked["template"]["passes"], false);
        assert_eq!(checked["template"]["refused"].as_array().unwrap().len(), 2);
        assert_eq!(checked["template"]["refused"][0]["path"], "index.html");
        assert!(checked["template"]["refused"][0]["line"].as_u64().is_some());
        assert_eq!(checked["template"]["warnings"].as_array().unwrap().len(), 1);
        assert_eq!(
            keevoro(&["plugin", "check", &text(&root), "--json"]).code,
            Code::Refused
        );
    }

    #[test]
    fn a_pack_holding_what_a_template_may_not_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = plain(dir.path());
        std::fs::write(root.join("setup.exe"), b"MZ").unwrap();
        keevoro(&["plugin", "pack", &text(&root)]);
        let ran = keevoro(&["plugin", "check", &text(&root)]);
        assert_eq!(ran.code, Code::Refused);
        assert!(
            ran.err
                .starts_with("This pack doesn't check: \"setup.exe\" can't be part of a template"),
            "{}",
            ran.err
        );
    }

    #[test]
    fn the_plugin_commands_are_offered_and_take_no_backup() {
        let help = keevoro(&["--help"]);
        assert!(help.out.contains("plugin"), "{}", help.out);
        let help = keevoro(&["plugin", "--help"]);
        assert_eq!(help.code, Code::Worked);
        for word in ["keygen", "pack", "sign", "check"] {
            assert!(help.out.contains(word), "{}", help.out);
        }
        let dir = tempfile::tempdir().unwrap();
        for args in [
            &["plugin", "check", "x", "-b", "Family photos"][..],
            &["-b", "Family photos", "plugin", "check", "x"][..],
        ] {
            let ran = keevoro(args);
            assert_eq!(ran.code, Code::NotUnderstood, "{args:?}");
            assert!(ran.err.contains("takes no -b"), "{}", ran.err);
        }
        assert_eq!(keevoro(&["plugin"]).code, Code::Worked, "bare `plugin` shows its help");
        let _ = dir;
    }

    #[test]
    fn the_plugin_commands_are_not_operations_for_the_app_or_agents() {
        // The developer's commands (`keevoro plugin ...`) are not; listing
        // the plugins Keevoro has (`plugins.list`) is, for all three doors.
        for entry in keevoro_api::entries() {
            assert!(!entry.name.starts_with("plugin."), "{} is in the register", entry.name);
            for word in ["keygen", "pack", "sign", "check"] {
                assert!(
                    !(entry.name.starts_with("plugins.") && entry.name.contains(word)),
                    "{} is in the register",
                    entry.name
                );
            }
        }
    }
}
