//! A plugin on disk: its folder, the list that pins down every file, and
//! the author's signature over both.
//!
//! A plugin is a folder holding `plugin.toml`, its other files, and two
//! files Keevoro writes: `files.toml`, every other file with its size and
//! BLAKE3 hash, and `signature.toml`, the author's signature. Checking a
//! plugin refuses anything that is not exactly what was packed: a file
//! missing, added or changed, a name that climbs out of the folder or
//! that another computer would read differently, and links of any kind.
//!
//! Only a folder for now. A single-file form would need an archive format
//! the workspace does not have yet, and the folder is what a developer
//! works in.
//!
//! What is signed is the package hash ([`PackageHash`]), which covers
//! `plugin.toml` byte for byte and every entry of the list. The Keevoro
//! catalogue lists the same hash, so "this exact build was reviewed" and
//! "this exact build is what the author signed" are about the same bytes.

use crate::error::{shown, Error};
use crate::keys::{PublicKey, SecretKey, Signature};
use crate::manifest::{Manifest, MANIFEST_LIMIT};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The manifest's name in a plugin's folder.
pub const MANIFEST_FILE: &str = "plugin.toml";
/// The list of files, written by `keevoro plugin pack`.
pub const FILE_LIST_FILE: &str = "files.toml";
/// The author's signature, written by `keevoro plugin sign`.
pub const SIGNATURE_FILE: &str = "signature.toml";

/// The most `files.toml` may hold.
pub const FILE_LIST_LIMIT: usize = 4 * 1024 * 1024;
/// The most files a plugin may have.
pub const MOST_FILES: usize = 10_000;
/// How deep folders inside a plugin may go.
const DEEPEST: usize = 32;
/// The most `signature.toml` may hold.
const SIGNATURE_LIMIT: usize = 4 * 1024;

/// One file in a plugin, as its list describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Its name inside the plugin, with `/` between folders.
    pub path: String,
    pub size: u64,
    pub hash: blake3::Hash,
}

/// Every file in a plugin, in a fixed order, so the same folder always
/// gives the same list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileList {
    entries: Vec<FileEntry>,
}

/// The one hash that stands for a whole plugin: its manifest and every
/// file. What an author signs and what the catalogue lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PackageHash(pub(crate) [u8; 32]);

impl std::fmt::Display for PackageHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::keys::hex(&self.0))
    }
}

impl PackageHash {
    /// A hash written as 64 hexadecimal digits, as the catalogue keeps it.
    pub fn from_hex(text: &str) -> Option<PackageHash> {
        crate::keys::unhex(text).map(PackageHash)
    }
}

/// A plugin whose files are exactly what was packed.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub files: FileList,
    pub hash: PackageHash,
    /// Who signed it, or nobody. A signature that does not match is never
    /// here: it stops the check.
    pub signed_by: Option<PublicKey>,
}

/// What packing wrote.
#[derive(Debug, Clone)]
pub struct Packed {
    pub manifest: Manifest,
    pub files: FileList,
    /// True when a signature was already there. Packing changes what is
    /// signed, so it no longer matches until the plugin is signed again.
    pub signature_now_stale: bool,
}

impl FileList {
    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }

    /// The total size of every file listed.
    pub fn total_size(&self) -> u64 {
        self.entries.iter().map(|e| e.size).sum()
    }

    /// Lists every file in a plugin's folder, hashing each, except the
    /// manifest, the list and the signature themselves.
    pub fn of_folder(dir: &Path) -> Result<FileList, Error> {
        let mut entries = Vec::new();
        for (path, size, real) in walk(dir)? {
            entries.push(FileEntry {
                path,
                size,
                hash: hash_file(&real)?,
            });
        }
        FileList::from_entries(entries)
    }

    /// Reads `files.toml`.
    pub fn parse(bytes: &[u8]) -> Result<FileList, Error> {
        if bytes.len() > FILE_LIST_LIMIT {
            return Err(Error::TooBig {
                what: FILE_LIST_FILE.into(),
                limit: "4 MB".into(),
            });
        }
        let bad = |why: &str| Error::FileList(why.to_string());
        let text = std::str::from_utf8(bytes).map_err(|_| bad("it isn't plain text (UTF-8)."))?;
        let table: toml::Table = toml::from_str(text).map_err(|_| bad("it isn't valid TOML."))?;
        if let Some(unknown) = table.keys().find(|k| !matches!(k.as_str(), "format" | "file")) {
            return Err(bad(&format!("it has {}, which Keevoro doesn't know.", shown(unknown))));
        }
        if table.get("format").and_then(toml::Value::as_integer) != Some(1) {
            return Err(bad("it isn't format 1, the only one this Keevoro knows."));
        }
        let files = match table.get("file") {
            None => &[][..],
            Some(toml::Value::Array(files)) => files,
            Some(_) => return Err(bad("its files aren't a list of [[file]] entries.")),
        };
        if files.len() > MOST_FILES {
            return Err(too_many_files());
        }
        let mut entries = Vec::with_capacity(files.len());
        for file in files {
            let toml::Value::Table(file) = file else {
                return Err(bad("its files aren't a list of [[file]] entries."));
            };
            if file.len() != 3 {
                return Err(bad(
                    "each [[file]] must have a path, a size and a blake3 hash, and nothing else.",
                ));
            }
            let path = file
                .get("path")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| bad("a [[file]] has no path."))?;
            let size = file
                .get("size")
                .and_then(toml::Value::as_integer)
                .and_then(|s| u64::try_from(s).ok())
                .ok_or_else(|| bad(&format!("{} has no size, or one below nothing.", shown(path))))?;
            let hash = file
                .get("blake3")
                .and_then(toml::Value::as_str)
                .and_then(crate::keys::unhex::<32>)
                .ok_or_else(|| bad(&format!("{} has no blake3 hash Keevoro can read.", shown(path))))?;
            entries.push(FileEntry {
                path: path.to_string(),
                size,
                hash: blake3::Hash::from_bytes(hash),
            });
        }
        FileList::from_entries(entries)
    }

    /// Checks every name and puts the list in its fixed order.
    fn from_entries(mut entries: Vec<FileEntry>) -> Result<FileList, Error> {
        if entries.len() > MOST_FILES {
            return Err(too_many_files());
        }
        for entry in &entries {
            safe_path(&entry.path).map_err(|why| Error::UnsafePath {
                path: shown(&entry.path),
                why,
            })?;
            if is_reserved(&entry.path) {
                return Err(Error::FileList(format!(
                    "it lists {}, which is one of the files Keevoro writes itself.",
                    shown(&entry.path)
                )));
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let mut seen: HashMap<String, &str> = HashMap::new();
        for entry in &entries {
            // Two entries for one file, or for two files that a computer
            // that ignores capitals would make one.
            if let Some(other) = seen.insert(entry.path.to_lowercase(), &entry.path) {
                if other == entry.path {
                    return Err(Error::FileList(format!("it lists {} twice.", shown(&entry.path))));
                }
                return Err(Error::CaseClash(shown(other), shown(&entry.path)));
            }
        }
        Ok(FileList { entries })
    }

    /// The list as `files.toml` keeps it.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# Every file in this plugin, with its size in bytes and its BLAKE3 hash.\n\
             # Made by `keevoro plugin pack`. Keevoro refuses the plugin if any file\n\
             # is missing, added or changed.\n\
             format = 1\n",
        );
        for e in &self.entries {
            out.push_str(&format!(
                "\n[[file]]\npath = {}\nsize = {}\nblake3 = \"{}\"\n",
                toml::Value::String(e.path.clone()),
                e.size,
                e.hash.to_hex()
            ));
        }
        out
    }
}

fn too_many_files() -> Error {
    Error::TooBig {
        what: "The list of files".into(),
        limit: format!("{MOST_FILES} files"),
    }
}

/// A name and its value in signed bytes: `name:length:value` and a line
/// break. Giving the length means no value can be mistaken for the next.
pub(crate) fn field(out: &mut Vec<u8>, name: &str, value: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(b':');
    out.extend_from_slice(value.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(value);
    out.push(b'\n');
}

/// The package hash: BLAKE3 of the line `keevoro-plugin-package-v1`, then
/// `plugin.toml` as it is on disk, then each file's path, size and hash in
/// the list's order, each written as `name:length:value` and a line break.
pub fn package_hash(manifest: &[u8], files: &FileList) -> PackageHash {
    let mut bytes = b"keevoro-plugin-package-v1\n".to_vec();
    field(&mut bytes, "manifest", manifest);
    for e in &files.entries {
        field(&mut bytes, "path", e.path.as_bytes());
        field(&mut bytes, "size", e.size.to_string().as_bytes());
        field(&mut bytes, "blake3", e.hash.to_hex().as_bytes());
    }
    PackageHash(*blake3::hash(&bytes).as_bytes())
}

/// What an author's signature is made over: the line
/// `keevoro-plugin-signature-v1` and the package hash's 32 bytes.
fn signed_bytes(hash: &PackageHash) -> Vec<u8> {
    let mut bytes = b"keevoro-plugin-signature-v1\n".to_vec();
    bytes.extend_from_slice(&hash.0);
    bytes
}

/// Writes `files.toml` for a plugin's folder, after checking its manifest.
pub fn pack(dir: &Path) -> Result<Packed, Error> {
    let manifest = read_manifest(dir)?.0;
    let files = FileList::of_folder(dir)?;
    entry_is_there(&manifest, &files)?;
    let list = dir.join(FILE_LIST_FILE);
    std::fs::write(&list, files.to_toml()).map_err(|e| Error::io("write", &list, &e))?;
    Ok(Packed {
        manifest,
        files,
        signature_now_stale: dir.join(SIGNATURE_FILE).exists(),
    })
}

/// Signs a packed plugin as its author, writing `signature.toml`. The
/// plugin is checked first, so only what was packed is ever signed.
pub fn sign(dir: &Path, key: &SecretKey) -> Result<Package, Error> {
    let (manifest, files, hash) = check_contents(dir)?;
    let signature = key.sign(&signed_bytes(&hash));
    let text = format!(
        "# Who signed this plugin, made by `keevoro plugin sign`. The key's\n\
         # fingerprint is {}.\n\
         format = 1\n\
         key = \"{}\"\n\
         signature = \"{}\"\n",
        key.public().fingerprint(),
        key.public(),
        signature.to_hex()
    );
    let path = dir.join(SIGNATURE_FILE);
    std::fs::write(&path, text).map_err(|e| Error::io("write", &path, &e))?;
    Ok(Package {
        manifest,
        files,
        hash,
        signed_by: Some(key.public()),
    })
}

/// Checks a plugin's folder: its manifest, that its files are exactly the
/// ones listed, and its signature if it has one.
pub fn check_package(dir: &Path) -> Result<Package, Error> {
    let (manifest, files, hash) = check_contents(dir)?;
    let signed_by = read_signature(dir, &hash)?;
    Ok(Package {
        manifest,
        files,
        hash,
        signed_by,
    })
}

fn check_contents(dir: &Path) -> Result<(Manifest, FileList, PackageHash), Error> {
    let (manifest, manifest_bytes) = read_manifest(dir)?;
    let list_path = dir.join(FILE_LIST_FILE);
    if !list_path.exists() {
        return Err(Error::NotPacked);
    }
    let listed = FileList::parse(&read_limited(&list_path, FILE_LIST_LIMIT, FILE_LIST_FILE)?)?;
    let found: BTreeMap<String, (u64, PathBuf)> = walk(dir)?
        .into_iter()
        .map(|(path, size, real)| (path, (size, real)))
        .collect();
    for e in &listed.entries {
        if !found.contains_key(&e.path) {
            return Err(Error::MissingFile(shown(&e.path)));
        }
    }
    let names: HashSet<&str> = listed.entries.iter().map(|e| e.path.as_str()).collect();
    if let Some(extra) = found.keys().find(|p| !names.contains(p.as_str())) {
        return Err(Error::ExtraFile(shown(extra)));
    }
    for e in &listed.entries {
        let Some((size, real)) = found.get(&e.path) else {
            return Err(Error::MissingFile(shown(&e.path)));
        };
        if *size != e.size || hash_file(real)? != e.hash {
            return Err(Error::ChangedFile(shown(&e.path)));
        }
    }
    entry_is_there(&manifest, &listed)?;
    let hash = package_hash(&manifest_bytes, &listed);
    Ok((manifest, listed, hash))
}

fn read_manifest(dir: &Path) -> Result<(Manifest, Vec<u8>), Error> {
    let path = dir.join(MANIFEST_FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::NotAPlugin(shown(&dir.display().to_string())))
        }
        Err(e) => return Err(Error::io("read", &path, &e)),
        Ok(meta) if !meta.is_file() => {
            return Err(Error::UnsafePath {
                path: shown(MANIFEST_FILE),
                why: "it isn't an ordinary file",
            })
        }
        Ok(_) => {}
    }
    let bytes = read_limited(&path, MANIFEST_LIMIT, MANIFEST_FILE)?;
    Ok((Manifest::parse(&bytes)?, bytes))
}

fn entry_is_there(manifest: &Manifest, files: &FileList) -> Result<(), Error> {
    match &manifest.entry {
        Some(entry) if !files.entries.iter().any(|e| &e.path == entry) => Err(Error::manifest(
            "entry",
            format!("names {}, which isn't one of the plugin's files.", shown(entry)),
        )),
        _ => Ok(()),
    }
}

fn read_signature(dir: &Path, hash: &PackageHash) -> Result<Option<PublicKey>, Error> {
    let path = dir.join(SIGNATURE_FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io("read", &path, &e)),
        Ok(meta) if !meta.is_file() => {
            return Err(Error::UnsafePath {
                path: shown(SIGNATURE_FILE),
                why: "it isn't an ordinary file",
            })
        }
        Ok(_) => {}
    }
    let bytes = read_limited(&path, SIGNATURE_LIMIT, SIGNATURE_FILE)?;
    let unreadable = || Error::Signature("signature.toml isn't a signature Keevoro can read.".into());
    let text = std::str::from_utf8(&bytes).map_err(|_| unreadable())?;
    let table: toml::Table = toml::from_str(text).map_err(|_| unreadable())?;
    if table.len() != 3 || table.get("format").and_then(toml::Value::as_integer) != Some(1) {
        return Err(unreadable());
    }
    let key = table.get("key").and_then(toml::Value::as_str).ok_or_else(unreadable)?;
    let key = PublicKey::from_hex(key)?;
    let signature = table
        .get("signature")
        .and_then(toml::Value::as_str)
        .and_then(Signature::from_hex)
        .ok_or_else(unreadable)?;
    if !key.verify(&signed_bytes(hash), &signature) {
        return Err(Error::Signature(
            "The author's signature doesn't match this plugin. It may have been changed after it was signed, or signed before it was last packed.".into(),
        ));
    }
    Ok(Some(key))
}

/// Reads a whole file, refusing one bigger than `limit` without reading
/// more of it than that.
pub(crate) fn read_limited(path: &Path, limit: usize, what: &str) -> Result<Vec<u8>, Error> {
    let file = std::fs::File::open(path).map_err(|e| Error::io("read", path, &e))?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::io("read", path, &e))?;
    read_limited_bytes(&bytes, limit, what)?;
    Ok(bytes)
}

/// The same limit for bytes already in hand, as a catalogue fetched by
/// the caller is.
pub(crate) fn read_limited_bytes<'b>(bytes: &'b [u8], limit: usize, what: &str) -> Result<&'b [u8], Error> {
    if bytes.len() > limit {
        return Err(Error::TooBig {
            what: what.to_string(),
            limit: if limit >= 1024 * 1024 {
                format!("{} MB", limit / (1024 * 1024))
            } else {
                format!("{} KB", limit / 1024)
            },
        });
    }
    Ok(bytes)
}

fn hash_file(path: &Path) -> Result<blake3::Hash, Error> {
    let mut file = std::fs::File::open(path).map_err(|e| Error::io("read", path, &e))?;
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| Error::io("read", path, &e))?;
    Ok(hasher.finalize())
}

/// The three files Keevoro itself reads or writes at the top of a
/// plugin's folder, which are never in the list.
fn is_reserved(path: &str) -> bool {
    matches!(path, MANIFEST_FILE | FILE_LIST_FILE | SIGNATURE_FILE)
}

/// Every ordinary file under `dir` (but the reserved three), as its name
/// in the plugin, its size and where it really is. Links are refused,
/// never followed: one could point anywhere on the computer.
fn walk(dir: &Path) -> Result<Vec<(String, u64, PathBuf)>, Error> {
    let mut found = Vec::new();
    let mut folders: Vec<(PathBuf, String, usize)> = vec![(dir.to_path_buf(), String::new(), 0)];
    while let Some((folder, prefix, depth)) = folders.pop() {
        if depth > DEEPEST {
            return Err(Error::TooBig {
                what: "How deep the plugin's folders go".into(),
                limit: format!("{DEEPEST} folders"),
            });
        }
        let listing = std::fs::read_dir(&folder).map_err(|e| Error::io("read", &folder, &e))?;
        for item in listing {
            let item = item.map_err(|e| Error::io("read", &folder, &e))?;
            let name = item.file_name();
            let Some(name) = name.to_str() else {
                return Err(Error::UnsafePath {
                    path: shown(&format!("{prefix}{}", name.to_string_lossy())),
                    why: "its name isn't plain text (UTF-8)",
                });
            };
            let path = format!("{prefix}{name}");
            if depth == 0 && is_reserved(&path) {
                continue;
            }
            safe_path(&path).map_err(|why| Error::UnsafePath {
                path: shown(&path),
                why,
            })?;
            let meta = std::fs::symlink_metadata(item.path()).map_err(|e| Error::io("read", &item.path(), &e))?;
            let kind = meta.file_type();
            if kind.is_symlink() {
                return Err(Error::UnsafePath {
                    path: shown(&path),
                    why: "it is a link, which could lead anywhere on the computer",
                });
            } else if kind.is_dir() {
                folders.push((item.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() {
                found.push((path, meta.len(), item.path()));
                if found.len() > MOST_FILES {
                    return Err(too_many_files());
                }
            } else {
                return Err(Error::UnsafePath {
                    path: shown(&path),
                    why: "it isn't an ordinary file or folder",
                });
            }
        }
    }
    Ok(found)
}

/// Names Windows keeps for devices, which no file can have there.
const WINDOWS_DEVICES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Why a name inside a plugin is not safe, or nothing when it is. A safe
/// name stays inside the plugin's folder and means the same file on
/// Windows, macOS and Linux.
pub(crate) fn safe_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() {
        return Err("its name is empty");
    }
    if path.len() > 1000 {
        return Err("its name is too long");
    }
    if path.starts_with('/') || path.contains(':') {
        return Err("it starts from the top of a drive, not from the plugin's folder");
    }
    if path.contains('\\') {
        return Err("it holds a backslash, which Windows reads as a folder. Use / between folders");
    }
    let odd =
        |c: char| c.is_control() || crate::manifest::is_invisible(c) || matches!(c, '<' | '>' | '"' | '|' | '?' | '*');
    if path.chars().any(odd) {
        return Err("its name holds a character that some computers can't use in a file name");
    }
    for part in path.split('/') {
        match part {
            "" => return Err("it has an empty folder name"),
            "." | ".." => return Err("it climbs out of the plugin's folder"),
            _ => {}
        }
        if part.ends_with('.') || part.ends_with(' ') || part.starts_with(' ') {
            return Err("a part of its name starts or ends with a space or ends with a dot, which Windows drops");
        }
        if part.len() > 255 {
            return Err("a part of its name is too long");
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
        if WINDOWS_DEVICES.contains(&stem.as_str()) {
            return Err("its name is one Windows keeps for a device");
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const MANIFEST: &str = r#"id = "com.example.storage"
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
"#;

    /// A plugin's folder with a manifest and three files, not yet packed.
    pub(crate) fn plugin(dir: &Path) -> PathBuf {
        let root = dir.join("example-storage");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(root.join("plugin.wasm"), b"\0asm made up").unwrap();
        std::fs::write(root.join("README.md"), "A made-up plugin.\n").unwrap();
        std::fs::write(root.join("docs/IMG_0048.jpg"), [0xffu8, 0xd8, 0xff]).unwrap();
        root
    }

    fn packed(dir: &Path) -> PathBuf {
        let root = plugin(dir);
        pack(&root).unwrap();
        root
    }

    #[test]
    fn packing_lists_every_file_in_a_fixed_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let packed = pack(&root).unwrap();
        let names: Vec<&str> = packed.files.entries().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["README.md", "docs/IMG_0048.jpg", "plugin.wasm"]);
        assert_eq!(packed.files.total_size(), 18 + 3 + 12);
        assert!(!packed.signature_now_stale);
        let written = std::fs::read_to_string(root.join(FILE_LIST_FILE)).unwrap();
        assert!(written.contains("path = \"docs/IMG_0048.jpg\""), "{written}");
        assert!(written.contains(blake3::hash(b"\0asm made up").to_hex().as_str()));
        // The same folder always gives the same list, byte for byte.
        pack(&root).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(FILE_LIST_FILE)).unwrap(), written);
        assert_eq!(FileList::parse(written.as_bytes()).unwrap(), packed.files);
    }

    #[test]
    fn a_packed_plugin_checks_and_is_unsigned_until_signed() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let package = check_package(&root).unwrap();
        assert_eq!(package.manifest.id, "com.example.storage");
        assert_eq!(package.signed_by, None);
        let key = SecretKey::generate().unwrap();
        let signed = sign(&root, &key).unwrap();
        assert_eq!(signed.hash, package.hash);
        let again = check_package(&root).unwrap();
        assert_eq!(again.signed_by, Some(key.public()));
        assert_eq!(again.hash, package.hash);
        assert_eq!(PackageHash::from_hex(&again.hash.to_string()), Some(again.hash));
    }

    #[test]
    fn the_package_hash_covers_the_manifest_and_every_entry() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let files = check_package(&root).unwrap().files;
        let base = package_hash(MANIFEST.as_bytes(), &files);
        assert_ne!(package_hash(format!("{MANIFEST} ").as_bytes(), &files), base);
        for change in 0..3 {
            let mut other = files.clone();
            let e = &mut other.entries[1];
            match change {
                0 => e.size += 1,
                1 => e.hash = blake3::hash(b"other"),
                _ => e.path = "docs/IMG_0049.jpg".into(),
            }
            assert_ne!(package_hash(MANIFEST.as_bytes(), &other), base, "{change}");
        }
        // A value can never run into the next: lengths are written.
        let mut a = Vec::new();
        field(&mut a, "path", b"ab");
        field(&mut a, "size", b"1");
        let mut b = Vec::new();
        field(&mut b, "path", b"ab\nsize:1:1");
        assert_ne!(a, b);
    }

    #[test]
    fn a_file_missing_added_or_changed_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());

        std::fs::remove_file(root.join("README.md")).unwrap();
        assert_eq!(
            check_package(&root).unwrap_err(),
            Error::MissingFile(shown("README.md"))
        );
        std::fs::write(root.join("README.md"), "A made-up plugin.\n").unwrap();
        check_package(&root).unwrap();

        std::fs::write(root.join("docs/IMG_0049.jpg"), b"extra").unwrap();
        assert_eq!(
            check_package(&root).unwrap_err(),
            Error::ExtraFile(shown("docs/IMG_0049.jpg"))
        );
        std::fs::remove_file(root.join("docs/IMG_0049.jpg")).unwrap();

        // The same size, different bytes.
        std::fs::write(root.join("plugin.wasm"), b"\0asm made uP").unwrap();
        assert_eq!(
            check_package(&root).unwrap_err(),
            Error::ChangedFile(shown("plugin.wasm"))
        );
        // A different size.
        std::fs::write(root.join("plugin.wasm"), b"\0asm made up, and more").unwrap();
        assert_eq!(
            check_package(&root).unwrap_err(),
            Error::ChangedFile(shown("plugin.wasm"))
        );
        std::fs::write(root.join("plugin.wasm"), b"\0asm made up").unwrap();

        // An empty folder is not a file, so it changes nothing.
        std::fs::create_dir(root.join("empty")).unwrap();
        check_package(&root).unwrap();
    }

    #[test]
    fn a_list_changed_by_hand_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let list = root.join(FILE_LIST_FILE);
        let written = std::fs::read_to_string(&list).unwrap();

        // An entry taken out leaves its file extra.
        let without = written
            .split("\n[[file]]")
            .filter(|b| !b.contains("README.md"))
            .collect::<Vec<_>>()
            .join("\n[[file]]");
        std::fs::write(&list, &without).unwrap();
        assert_eq!(check_package(&root).unwrap_err(), Error::ExtraFile(shown("README.md")));

        // An entry with a hash written for other bytes.
        let real = blake3::hash(b"\0asm made up").to_hex().to_string();
        let other = written.replace(&real, blake3::hash(b"x").to_hex().as_str());
        std::fs::write(&list, &other).unwrap();
        assert_eq!(
            check_package(&root).unwrap_err(),
            Error::ChangedFile(shown("plugin.wasm"))
        );

        // An entry for a file that is not there.
        let more = format!(
            "{written}\n[[file]]\npath = \"gone.txt\"\nsize = 1\nblake3 = \"{}\"\n",
            blake3::hash(b"x").to_hex()
        );
        std::fs::write(&list, &more).unwrap();
        assert_eq!(check_package(&root).unwrap_err(), Error::MissingFile(shown("gone.txt")));

        // No list at all.
        std::fs::remove_file(&list).unwrap();
        assert_eq!(check_package(&root).unwrap_err(), Error::NotPacked);
    }

    #[test]
    fn a_list_naming_a_place_outside_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        std::fs::write(dir.path().join("outside.txt"), b"x").unwrap();
        let entry = |path: &str| {
            format!(
                "format = 1\n[[file]]\npath = {}\nsize = 1\nblake3 = \"{}\"\n",
                toml::Value::String(path.into()),
                blake3::hash(b"x").to_hex()
            )
        };
        for (path, why) in [
            ("../outside.txt", "climbs out"),
            ("docs/../../outside.txt", "climbs out"),
            ("./README.md", "climbs out"),
            ("/etc/passwd", "top of a drive"),
            ("C:/Windows/win.ini", "top of a drive"),
            ("docs\\IMG_0048.jpg", "backslash"),
            ("docs//IMG_0048.jpg", "empty folder name"),
            ("docs/", "empty folder name"),
            ("", "empty"),
            ("a\u{0}b", "character"),
            ("a\u{202e}gpj.exe", "character"),
            ("what?.txt", "character"),
            ("docs./a", "dot"),
            ("con.txt", "device"),
            ("Docs/NUL", "device"),
        ] {
            std::fs::write(root.join(FILE_LIST_FILE), entry(path)).unwrap();
            match check_package(&root).unwrap_err() {
                Error::UnsafePath { why: said, .. } => assert!(said.contains(why), "{path:?}: {said}"),
                other => panic!("{path:?}: {other:?}"),
            }
        }
        // Keevoro's own files are never in the list.
        std::fs::write(root.join(FILE_LIST_FILE), entry("plugin.toml")).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::FileList(_)));
    }

    #[test]
    fn names_that_differ_only_in_capitals_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let hash = blake3::hash(b"x").to_hex();
        let list = format!(
            "format = 1\n[[file]]\npath = \"docs/IMG_0048.jpg\"\nsize = 1\nblake3 = \"{hash}\"\n\
             [[file]]\npath = \"docs/img_0048.JPG\"\nsize = 1\nblake3 = \"{hash}\"\n"
        );
        std::fs::write(root.join(FILE_LIST_FILE), list).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::CaseClash(..)));
        let twice = format!(
            "format = 1\n[[file]]\npath = \"a\"\nsize = 1\nblake3 = \"{hash}\"\n\
             [[file]]\npath = \"a\"\nsize = 1\nblake3 = \"{hash}\"\n"
        );
        let e = FileList::parse(twice.as_bytes()).unwrap_err();
        assert!(e.to_string().contains("twice"), "{e}");
        // And when packing, where the computer allows two such files.
        std::fs::write(root.join("docs/img_0048.JPG"), b"x").unwrap();
        let both = std::fs::read_dir(root.join("docs")).unwrap().count() == 2;
        if both {
            assert!(matches!(pack(&root).unwrap_err(), Error::CaseClash(..)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_refused_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        std::fs::write(dir.path().join("secret.txt"), b"x").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("docs/link.txt")).unwrap();
        for result in [check_package(&root).map(|_| ()), pack(&root).map(|_| ())] {
            match result.unwrap_err() {
                Error::UnsafePath { why, .. } => assert!(why.contains("link"), "{why}"),
                other => panic!("{other:?}"),
            }
        }
        std::fs::remove_file(root.join("docs/link.txt")).unwrap();
        // A link to a folder, too.
        std::os::unix::fs::symlink(dir.path(), root.join("up")).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::UnsafePath { .. }));
        std::fs::remove_file(root.join("up")).unwrap();
        // And a manifest that is a link.
        std::fs::rename(root.join(MANIFEST_FILE), dir.path().join("elsewhere.toml")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("elsewhere.toml"), root.join(MANIFEST_FILE)).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::UnsafePath { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let odd = std::ffi::OsStr::from_bytes(b"IMG_\xff.jpg");
        if std::fs::write(root.join(odd), b"x").is_ok() {
            match check_package(&root).unwrap_err() {
                Error::UnsafePath { why, .. } => assert!(why.contains("UTF-8"), "{why}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_signature_that_does_not_match_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = packed(dir.path());
        let key = SecretKey::generate().unwrap();
        sign(&root, &key).unwrap();

        // A file changed and listed again, without signing again.
        std::fs::write(root.join("plugin.wasm"), b"\0asm other").unwrap();
        let repacked = pack(&root).unwrap();
        assert!(repacked.signature_now_stale);
        let e = check_package(&root).unwrap_err();
        assert!(e.to_string().contains("signature doesn't match"), "{e}");

        // The manifest changed, even by one line break.
        let root = packed(&dir.path().join("two"));
        sign(&root, &key).unwrap();
        let signature = std::fs::read_to_string(root.join(SIGNATURE_FILE)).unwrap();
        std::fs::write(root.join(MANIFEST_FILE), format!("{MANIFEST}\n")).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::Signature(_)));
        std::fs::write(root.join(MANIFEST_FILE), MANIFEST).unwrap();
        check_package(&root).unwrap();

        // Someone else's key put in its place.
        let other = SecretKey::generate().unwrap().public();
        let swapped = signature.replace(&key.public().to_string(), &other.to_string());
        std::fs::write(root.join(SIGNATURE_FILE), swapped).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::Signature(_)));

        // A signature bent by one digit.
        let line = signature.lines().find(|l| l.starts_with("signature")).unwrap();
        let last = line.len() - 2;
        let digit = if &line[last..last + 1] == "0" { "1" } else { "0" };
        let bent = format!("{}{digit}\"", &line[..last]);
        std::fs::write(root.join(SIGNATURE_FILE), signature.replace(line, &bent)).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::Signature(_)));

        for bad in [
            "",
            "format = 1\n",
            "\u{0}",
            "format = 2\nkey = \"\"\nsignature = \"\"\n",
        ] {
            std::fs::write(root.join(SIGNATURE_FILE), bad).unwrap();
            assert!(
                matches!(check_package(&root).unwrap_err(), Error::Signature(_)),
                "{bad:?}"
            );
        }
        std::fs::write(root.join(SIGNATURE_FILE), "x".repeat(10_000)).unwrap();
        assert!(matches!(check_package(&root).unwrap_err(), Error::TooBig { .. }));
    }

    #[test]
    fn signing_needs_a_packed_plugin_that_checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let key = SecretKey::generate().unwrap();
        assert_eq!(sign(&root, &key).unwrap_err(), Error::NotPacked);
        pack(&root).unwrap();
        std::fs::write(root.join("extra.txt"), b"x").unwrap();
        assert!(matches!(sign(&root, &key).unwrap_err(), Error::ExtraFile(_)));
        assert!(!root.join(SIGNATURE_FILE).exists());
    }

    #[test]
    fn a_folder_that_is_not_a_plugin_is_said_plainly() {
        let dir = tempfile::tempdir().unwrap();
        let e = check_package(dir.path()).unwrap_err();
        assert!(e.to_string().contains("isn't a plugin's folder"), "{e}");
        let e = pack(dir.path()).unwrap_err();
        assert!(e.to_string().contains("isn't a plugin's folder"), "{e}");
        let e = check_package(&dir.path().join("nowhere")).unwrap_err();
        assert!(e.to_string().contains("isn't a plugin's folder"), "{e}");
    }

    #[test]
    fn the_entry_must_be_one_of_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        std::fs::remove_file(root.join("plugin.wasm")).unwrap();
        match pack(&root).unwrap_err() {
            Error::Manifest { field, .. } => assert_eq!(field, "entry"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_huge_or_odd_list_is_refused_without_a_panic() {
        let huge = "#".repeat(FILE_LIST_LIMIT + 1);
        assert!(matches!(
            FileList::parse(huge.as_bytes()).unwrap_err(),
            Error::TooBig { .. }
        ));
        let hash = blake3::hash(b"x").to_hex();
        let mut many = String::from("format = 1\n");
        for n in 0..=MOST_FILES {
            many.push_str(&format!("[[file]]\npath = \"f{n}\"\nsize = 1\nblake3 = \"{hash}\"\n"));
        }
        assert!(matches!(
            FileList::parse(many.as_bytes()).unwrap_err(),
            Error::TooBig { .. }
        ));
        for bad in [
            "",
            "format = 2",
            "format = 1\nfile = 3",
            "format = 1\nfile = [1]",
            "format = 1\nextra = 1",
            "format = 1\n[[file]]\npath = \"a\"\nsize = -1\nblake3 = \"00\"",
            "format = 1\n[[file]]\npath = \"a\"\nsize = 1\nblake3 = \"00\"",
            "format = 1\n[[file]]\npath = \"a\"\nsize = 1",
            "format = 1\n[[file]]\npath = 1\nsize = 1\nblake3 = \"00\"",
            "format = 1\n[[file]]\npath = \"a\"\nsize = 1\nblake3 = \"00\"\nmode = 7",
        ] {
            assert!(FileList::parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(FileList::parse(b"\xff").is_err());
        // An empty list is a list, for a pack whose only file is its manifest.
        assert!(FileList::parse(b"format = 1\n").unwrap().entries().is_empty());
    }

    #[test]
    fn a_huge_manifest_on_disk_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        std::fs::write(root.join(MANIFEST_FILE), "#".repeat(MANIFEST_LIMIT + 1)).unwrap();
        assert!(matches!(pack(&root).unwrap_err(), Error::TooBig { .. }));
    }

    #[test]
    fn folders_too_deep_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = plugin(dir.path());
        let mut deep = root.clone();
        for _ in 0..=DEEPEST {
            deep = deep.join("d");
        }
        if std::fs::create_dir_all(&deep).is_ok() {
            assert!(matches!(pack(&root).unwrap_err(), Error::TooBig { .. }));
        }
    }

    #[test]
    fn safe_names_stay_safe() {
        for good in [
            "plugin.wasm",
            "docs/IMG_0048.jpg",
            "a/b/c/d.txt",
            ".hidden",
            "Holiday videos/IMG_0048.jpg",
            "caf\u{e9}.txt",
        ] {
            assert_eq!(safe_path(good), Ok(()), "{good}");
        }
    }
}
