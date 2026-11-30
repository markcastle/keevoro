//! Packs: plugins that are data and nothing else.
//!
//! A pack is a folder of files Keevoro reads, such as a gallery template.
//! Nothing in it runs inside Keevoro, so it is safe by construction, but
//! only if what it holds really is passive. So a pack may hold only the
//! kinds of file its interface allows, each checked by what it starts
//! with as well as by its ending, and only so much of them.
//!
//! [`Pack::open`] checks the package first ([`check_package`]), then those
//! rules. After that [`Pack::read`] hands out a file's bytes by its path in
//! the pack, and checks them against the list again as it reads, so a
//! file changed after the pack was opened is refused rather than used.

use crate::error::{shown, Error};
use crate::manifest::PluginKind;
use crate::package::{check_package, safe_path, FileEntry, Package, MANIFEST_FILE};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The interfaces a pack can be built for, and the only ones Keevoro
/// opens as packs.
pub const PACK_INTERFACES: &[&str] = &[crate::template::TEMPLATE_INTERFACE];

/// The most a pack may hold, all its files together. A gallery template
/// is usually well under 1 MB; 20 MB leaves room for fonts and pictures.
pub const PACK_LIMIT: u64 = 20 * 1024 * 1024;

/// The most files a pack may hold.
pub const MOST_PACK_FILES: usize = 2_000;

/// The biggest one file in a pack may be. The same as the most a sandboxed
/// publisher may read of one template file.
pub const PACK_FILE_LIMIT: u64 = 8 * 1024 * 1024;

/// The kinds of file a `template@1` pack may hold: what a web page is
/// made of, and nothing that runs on the computer that opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileType {
    Html,
    Css,
    JavaScript,
    Json,
    Svg,
    Png,
    Jpeg,
    Webp,
    Avif,
    Gif,
    Icon,
    Woff2,
    Text,
    Markdown,
}

impl FileType {
    /// Every kind, with the endings that mean it, as people are told them.
    pub const ALL: &'static [(FileType, &'static [&'static str])] = &[
        (FileType::Html, &["html"]),
        (FileType::Css, &["css"]),
        (FileType::JavaScript, &["js"]),
        (FileType::Json, &["json"]),
        (FileType::Svg, &["svg"]),
        (FileType::Png, &["png"]),
        (FileType::Jpeg, &["jpg", "jpeg"]),
        (FileType::Webp, &["webp"]),
        (FileType::Avif, &["avif"]),
        (FileType::Gif, &["gif"]),
        (FileType::Icon, &["ico"]),
        (FileType::Woff2, &["woff2"]),
        (FileType::Text, &["txt"]),
        (FileType::Markdown, &["md"]),
    ];

    /// The kind a file's name says it is, if it is one a pack may hold.
    /// Endings are read without regard to capitals.
    pub fn of_name(path: &str) -> Option<FileType> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let (stem, ending) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        let ending = ending.to_ascii_lowercase();
        FileType::ALL
            .iter()
            .find(|(_, endings)| endings.contains(&ending.as_str()))
            .map(|(kind, _)| *kind)
    }

    /// What a web server should say the file is. The publisher serves
    /// every file with this, and tells browsers not to guess otherwise.
    pub fn media_type(self) -> &'static str {
        match self {
            FileType::Html => "text/html; charset=utf-8",
            FileType::Css => "text/css; charset=utf-8",
            FileType::JavaScript => "text/javascript; charset=utf-8",
            FileType::Json => "application/json",
            FileType::Svg => "image/svg+xml",
            FileType::Png => "image/png",
            FileType::Jpeg => "image/jpeg",
            FileType::Webp => "image/webp",
            FileType::Avif => "image/avif",
            FileType::Gif => "image/gif",
            FileType::Icon => "image/x-icon",
            FileType::Woff2 => "font/woff2",
            FileType::Text => "text/plain; charset=utf-8",
            FileType::Markdown => "text/markdown; charset=utf-8",
        }
    }

    /// Text files must be UTF-8; the rest must start as their kind does.
    fn is_text(self) -> bool {
        matches!(
            self,
            FileType::Html
                | FileType::Css
                | FileType::JavaScript
                | FileType::Json
                | FileType::Svg
                | FileType::Text
                | FileType::Markdown
        )
    }

    /// Whether these bytes start the way a file of this kind does. Endings
    /// can lie; the first few bytes of a picture or a font cannot, without
    /// it no longer being one.
    fn looks_right(self, bytes: &[u8]) -> bool {
        match self {
            FileType::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            FileType::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
            FileType::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            FileType::Webp => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
            FileType::Avif => {
                bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis")
            }
            FileType::Icon => bytes.starts_with(&[0, 0, 1, 0]),
            FileType::Woff2 => bytes.starts_with(b"wOF2"),
            _ => std::str::from_utf8(bytes).is_ok(),
        }
    }
}

/// A pack that has been checked and may be read.
#[derive(Debug, Clone)]
pub struct Pack {
    root: PathBuf,
    package: Package,
    types: BTreeMap<String, FileType>,
}

impl Pack {
    /// Checks a pack's folder: the package as every plugin is checked, then
    /// that it is a pack for an interface Keevoro knows, that every file is
    /// a kind that interface allows and starts as that kind does, and that
    /// it is not too big.
    pub fn open(dir: &Path) -> Result<Pack, Error> {
        let package = check_package(dir)?;
        let m = &package.manifest;
        if m.kind != PluginKind::Pack {
            return Err(Error::Pack(format!(
                "{} isn't a pack: its plugin.toml says kind = \"{}\".",
                shown(&m.name),
                match m.kind {
                    PluginKind::Component => "component",
                    _ => "native",
                }
            )));
        }
        let interface = m.interface.to_string();
        if !PACK_INTERFACES.contains(&interface.as_str()) {
            return Err(Error::Pack(format!(
                "Keevoro doesn't know packs for {}. This version knows {}.",
                shown(&interface),
                PACK_INTERFACES.join(", ")
            )));
        }
        let entries = package.files.entries();
        if entries.len() > MOST_PACK_FILES {
            return Err(Error::TooBig {
                what: "The pack".into(),
                limit: format!("{MOST_PACK_FILES} files"),
            });
        }
        if package.files.total_size() > PACK_LIMIT {
            return Err(Error::TooBig {
                what: "The pack".into(),
                limit: "20 MB of files".into(),
            });
        }
        let mut types = BTreeMap::new();
        for e in entries {
            let Some(kind) = FileType::of_name(&e.path) else {
                return Err(Error::Pack(refused_kind(&e.path)));
            };
            if e.size > PACK_FILE_LIMIT {
                return Err(Error::TooBig {
                    what: shown(&e.path).to_string(),
                    limit: "8 MB for one file in a pack".into(),
                });
            }
            types.insert(e.path.clone(), kind);
        }
        let pack = Pack {
            root: dir.to_path_buf(),
            package,
            types,
        };
        for e in pack.package.files.entries() {
            let kind = pack.types[&e.path];
            let bytes = pack.read(&e.path)?;
            if !kind.looks_right(&bytes) {
                return Err(Error::Pack(if kind.is_text() {
                    format!(
                        "{} isn't plain text (UTF-8), so it can't be part of a pack.",
                        shown(&e.path)
                    )
                } else {
                    format!(
                        "{} isn't really a .{} file: it doesn't start as one does.",
                        shown(&e.path),
                        e.path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase()
                    )
                }));
            }
        }
        Ok(pack)
    }

    /// The checked package: its manifest, list of files, hash and signer.
    pub fn package(&self) -> &Package {
        &self.package
    }

    /// Every file, as the list has it, in the list's order.
    pub fn files(&self) -> &[FileEntry] {
        self.package.files.entries()
    }

    /// The kind of a file in the pack, if it is one.
    pub fn file_type(&self, path: &str) -> Option<FileType> {
        self.types.get(path).copied()
    }

    /// One file's bytes, by its path in the pack with `/` between folders.
    /// Only a path the list holds is read, never by a link, and the bytes
    /// must still be exactly the ones listed.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let Some(entry) = self.files().iter().find(|e| e.path == path) else {
            return Err(Error::Pack(format!("The pack has no file called {}.", shown(path))));
        };
        safe_path(path).map_err(|why| Error::UnsafePath { path: shown(path), why })?;
        let mut real = self.root.clone();
        for part in path.split('/') {
            real.push(part);
        }
        let meta = std::fs::symlink_metadata(&real).map_err(|e| Error::io("read", &real, &e))?;
        if !meta.is_file() {
            return Err(Error::UnsafePath {
                path: shown(path),
                why: "it isn't an ordinary file",
            });
        }
        let file = std::fs::File::open(&real).map_err(|e| Error::io("read", &real, &e))?;
        let mut bytes = Vec::new();
        file.take(entry.size + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::io("read", &real, &e))?;
        if bytes.len() as u64 != entry.size || blake3::hash(&bytes) != entry.hash {
            return Err(Error::ChangedFile(shown(path)));
        }
        Ok(bytes)
    }
}

/// Why a file cannot be in a pack, naming it and saying what can.
fn refused_kind(path: &str) -> String {
    let endings: Vec<String> = FileType::ALL
        .iter()
        .flat_map(|(_, endings)| endings.iter().map(|e| format!(".{e}")))
        .collect();
    let toml = path.to_ascii_lowercase().ends_with(".toml");
    format!(
        "{} can't be part of a template: a template holds only {} files{}.",
        shown(path),
        endings.join(", "),
        if toml {
            format!(", and no .toml file but {MANIFEST_FILE} and the two Keevoro writes beside it")
        } else {
            String::new()
        }
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::package::{pack, FILE_LIST_FILE};

    pub(crate) const TEMPLATE_MANIFEST: &str = r#"id = "com.example.template.calm"
name = "Calm"
purpose = "A made-up gallery look for tests."
version = "1.0.0"
interface = "template@1"
kind = "pack"
author = "Example Ltd"
licence = "MIT"

[settings]
accent = { label = "Accent colour", kind = "choice", choices = ["Blue", "Green"], default = "Blue" }
"#;

    /// The smallest real PNG: one transparent pixel.
    pub(crate) const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00,
        0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d,
        0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    pub(crate) const INDEX: &str = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
        <title>Gallery</title>\n<link rel=\"stylesheet\" href=\"calm.css\">\n\
        <script src=\"calm.js\" defer></script>\n</head>\n<body><main id=\"pictures\"></main></body>\n</html>\n";

    /// A small template that passes every check, not yet packed.
    pub(crate) fn template(dir: &Path) -> PathBuf {
        let root = dir.join("calm");
        std::fs::create_dir_all(root.join("fonts")).unwrap();
        std::fs::write(root.join(MANIFEST_FILE), TEMPLATE_MANIFEST).unwrap();
        std::fs::write(root.join("index.html"), INDEX).unwrap();
        std::fs::write(root.join("calm.css"), "body { margin: 0; }\n").unwrap();
        std::fs::write(root.join("calm.js"), "document.title = 'Gallery'\n").unwrap();
        std::fs::write(root.join("preview.png"), PNG).unwrap();
        std::fs::write(root.join("fonts/Calm.woff2"), b"wOF2 made up").unwrap();
        root
    }

    pub(crate) fn packed_template(dir: &Path) -> PathBuf {
        let root = template(dir);
        pack(&root).unwrap();
        root
    }

    fn refused(root: &Path) -> String {
        Pack::open(root).unwrap_err().to_string()
    }

    #[test]
    fn a_template_opens_and_its_files_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed_template(dir.path());
        let pack = Pack::open(&root).unwrap();
        let names: Vec<&str> = pack.files().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            names,
            ["calm.css", "calm.js", "fonts/Calm.woff2", "index.html", "preview.png"]
        );
        assert_eq!(pack.read("index.html").unwrap(), INDEX.as_bytes());
        assert_eq!(pack.read("fonts/Calm.woff2").unwrap(), b"wOF2 made up");
        assert_eq!(pack.file_type("preview.png"), Some(FileType::Png));
        assert_eq!(pack.package().manifest.id, "com.example.template.calm");
    }

    #[test]
    fn only_listed_files_are_read_and_only_as_listed() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed_template(dir.path());
        let pack = Pack::open(&root).unwrap();
        std::fs::write(dir.path().join("outside.txt"), b"x").unwrap();
        for path in [
            "../outside.txt",
            "plugin.toml",
            "files.toml",
            "nothing.css",
            "fonts/../calm.css",
            "",
        ] {
            assert!(pack.read(path).is_err(), "{path:?}");
        }
        // Changed after the pack was opened: refused, not used.
        std::fs::write(root.join("calm.css"), "body { margin: 1px; }\n").unwrap();
        assert_eq!(
            pack.read("calm.css").unwrap_err(),
            Error::ChangedFile(shown("calm.css"))
        );
        std::fs::write(root.join("calm.css"), "body { margin: 0; }\n").unwrap();
        assert!(pack.read("calm.css").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_swapped_for_a_link_after_opening_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed_template(dir.path());
        let pack = Pack::open(&root).unwrap();
        std::fs::write(dir.path().join("secret.css"), "body { margin: 0; }\n").unwrap();
        std::fs::remove_file(root.join("calm.css")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.css"), root.join("calm.css")).unwrap();
        assert!(matches!(pack.read("calm.css").unwrap_err(), Error::UnsafePath { .. }));
    }

    #[test]
    fn a_file_a_template_may_not_hold_is_refused_by_name() {
        for name in [
            "run.exe",
            "plugin.wasm",
            "notes.toml",
            "page.htm",
            "Makefile",
            ".htaccess",
            "font.ttf",
            "a.php",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = template(dir.path());
            std::fs::write(root.join(name), b"x").unwrap();
            pack(&root).unwrap();
            let said = refused(&root);
            assert!(
                said.starts_with(&format!("\"{name}\" can't be part of a template")),
                "{said}"
            );
            assert!(said.contains(".html, .css, .js") && said.ends_with('.'), "{said}");
            assert_eq!(said.contains(".toml file"), name.ends_with(".toml"), "{said}");
        }
    }

    #[test]
    fn every_allowed_ending_is_known_in_any_capitals() {
        for (name, kind) in [
            ("a.HTML", FileType::Html),
            ("b/c.Jpeg", FileType::Jpeg),
            ("x.jpg", FileType::Jpeg),
            ("icon.ico", FileType::Icon),
            ("f.woff2", FileType::Woff2),
            ("README.md", FileType::Markdown),
            ("notes.txt", FileType::Text),
            ("pic.avif", FileType::Avif),
        ] {
            assert_eq!(FileType::of_name(name), Some(kind), "{name}");
        }
        for name in ["noending", ".css", "a.css.exe", "a.svgz", "a.mjs"] {
            assert_eq!(FileType::of_name(name), None, "{name}");
        }
        assert_eq!(FileType::Html.media_type(), "text/html; charset=utf-8");
        assert_eq!(FileType::Woff2.media_type(), "font/woff2");
    }

    #[test]
    fn a_file_that_is_not_what_its_ending_says_is_refused() {
        for (name, bytes) in [
            ("preview.png", &b"MZ\x90\x00 a program"[..]),
            ("photo.jpg", b"GIF89a"),
            ("a.webp", b"RIFF0000WAVE"),
            ("a.avif", b"0000ftypmp42"),
            ("a.gif", b"GIF90a"),
            ("a.ico", b"\x00\x00\x02\x00"),
            ("a.woff2", b"wOFF"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = template(dir.path());
            std::fs::write(root.join(name), bytes).unwrap();
            pack(&root).unwrap();
            let said = refused(&root);
            assert!(said.contains("doesn't start as one does"), "{name}: {said}");
        }
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        std::fs::write(root.join("calm.js"), b"\xff\xfe not text").unwrap();
        pack(&root).unwrap();
        assert!(refused(&root).contains("isn't plain text"));
    }

    #[test]
    fn a_real_picture_of_each_kind_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        for (name, bytes) in [
            ("a.jpg", &[0xffu8, 0xd8, 0xff, 0xe0][..]),
            ("a.gif", b"GIF89a"),
            ("a.webp", b"RIFF\x04\x00\x00\x00WEBPVP8 "),
            ("a.avif", b"\x00\x00\x00\x1cftypavif"),
            ("a.ico", b"\x00\x00\x01\x00"),
            ("a.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            ("a.json", b"{}"),
            ("a.txt", b"hello"),
        ] {
            std::fs::write(root.join(name), bytes).unwrap();
        }
        pack(&root).unwrap();
        Pack::open(&root).unwrap();
    }

    #[test]
    fn a_pack_too_big_or_with_too_many_files_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        std::fs::create_dir(root.join("many")).unwrap();
        for n in 0..MOST_PACK_FILES {
            std::fs::write(root.join(format!("many/{n}.txt")), b"").unwrap();
        }
        pack(&root).unwrap();
        assert!(refused(&root).contains("2000 files"), "{}", refused(&root));

        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        let big = vec![b'a'; usize::try_from(PACK_FILE_LIMIT).unwrap() + 1];
        std::fs::write(root.join("big.txt"), &big).unwrap();
        pack(&root).unwrap();
        assert!(refused(&root).contains("8 MB for one file"), "{}", refused(&root));

        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        let most = vec![b'a'; usize::try_from(PACK_FILE_LIMIT).unwrap()];
        for n in 0..3 {
            std::fs::write(root.join(format!("big{n}.txt")), &most).unwrap();
        }
        pack(&root).unwrap();
        assert!(refused(&root).contains("20 MB"), "{}", refused(&root));
    }

    #[test]
    fn only_a_pack_for_a_known_interface_opens() {
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        let other = TEMPLATE_MANIFEST.replace("template@1", "presets@1");
        std::fs::write(root.join(MANIFEST_FILE), other).unwrap();
        pack(&root).unwrap();
        assert_eq!(
            refused(&root),
            "Keevoro doesn't know packs for \"presets@1\". This version knows template@1."
        );

        let dir = tempfile::tempdir().unwrap();
        let root = crate::package::tests::plugin(dir.path());
        pack(&root).unwrap();
        assert_eq!(
            refused(&root),
            "\"Example Storage\" isn't a pack: its plugin.toml says kind = \"component\"."
        );
        // And the package checks come first.
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        assert_eq!(Pack::open(&root).unwrap_err(), Error::NotPacked);
        assert!(!root.join(FILE_LIST_FILE).exists());
    }
}
