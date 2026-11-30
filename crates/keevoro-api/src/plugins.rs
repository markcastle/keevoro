//! The plugins that come with Keevoro, and `plugins.list`.
//!
//! Two plugins are built in: the Plain gallery template (a pack) and the
//! Cloudflare gallery publisher (a component). They are trusted because
//! they arrive inside Keevoro itself, in the signed installer or the
//! signed `keevoro` program, not through the catalogue, so they carry the
//! mark "Built in" rather than one of the three marks of `docs/plugins.md`.
//!
//! **Where they are.** Their files are compiled into every Keevoro program
//! (the app, and the `keevoro` command, which also serves the agent tools),
//! straight from `plugins/` in the repository, so the three front doors
//! always carry exactly the same plugins and none of them depends on a
//! folder beside it: the command line is one file downloaded on its own,
//! and has no installer to put one there. The first time one is needed it
//! is written out to Keevoro's data folder, under
//! `built-in plugins/<id>/<version>-<hash>/`, a new folder for each build,
//! and then opened like any plugin: `check_package` through `Pack::open`
//! or `Sandbox::load`, so a copy damaged on this computer (a file changed
//! or removed) is caught. A damaged copy is written out again from the
//! program once, and said in the log; one that is still wrong after that
//! (a disk that cannot be written to) is said plainly to whoever asked.

use crate::error::{Error, Result};
use keevoro_plugin::{Manifest, Pack, PluginKind};
use keevoro_plugin_host::{Limits, Plugin, Sandbox};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The Plain template's id.
pub const PLAIN: &str = "com.keevoro.template.plain";
/// The Cloudflare gallery publisher's id.
pub const CLOUDFLARE_GALLERY: &str = "com.keevoro.publisher.cloudflare-gallery";

/// What a person sees beside a built-in plugin.
pub const BUILT_IN: &str = "Built in";

/// The folder in Keevoro's data folder that built-in plugins are written to.
pub const FOLDER: &str = "built-in plugins";

/// One built-in plugin: its files, as they are in the repository.
pub(crate) struct Embedded {
    pub id: &'static str,
    pub files: &'static [(&'static str, &'static [u8])],
}

macro_rules! files {
    ($dir:literal: $($file:literal),* $(,)?) => {
        &[$(($file, include_bytes!(concat!("../../../plugins/", $dir, "/", $file)) as &[u8])),*]
    };
}

/// Every file of Plain's package. A test checks this is exactly what its
/// `files.toml` lists, with `plugin.toml` and `files.toml` themselves.
const PLAIN_FILES: &[(&str, &[u8])] = files!("templates/plain":
    "plugin.toml", "files.toml", "LICENSE.md", "README.md", "icon.svg", "index.html", "plain.css", "plain.js",
    "preview.png",
);

/// Every file of the Cloudflare gallery's package, its source included.
const CLOUDFLARE_FILES: &[(&str, &[u8])] = files!("publishers/cloudflare-gallery":
    "plugin.toml", "files.toml", "Cargo.lock", "Cargo.toml", "README.md", "built.toml", "plugin.wasm",
    "src/api.rs", "src/files.rs", "src/headers.rs", "src/lib.rs", "worker/gallery.js", "worker/signin.js",
);

pub(crate) const ALL: &[Embedded] = &[
    Embedded {
        id: CLOUDFLARE_GALLERY,
        files: CLOUDFLARE_FILES,
    },
    Embedded {
        id: PLAIN,
        files: PLAIN_FILES,
    },
];

impl Embedded {
    fn named(id: &str) -> Option<&'static Embedded> {
        ALL.iter().find(|e| e.id == id)
    }

    fn file(&self, path: &str) -> &'static [u8] {
        self.files
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| *bytes)
            .unwrap_or_default()
    }

    /// Its manifest, read from the program itself, so it can be listed
    /// even when the copy on disk is damaged.
    pub(crate) fn manifest(&self) -> Result<Manifest> {
        Manifest::parse(self.file("plugin.toml"))
            .map_err(|e| Error::failed(format!("Keevoro's own copy of a built-in plugin can't be read ({e}).")))
    }

    /// The folder this build's copy is written to: a new one for each
    /// build, named by its version and a hash of every file, so two
    /// versions of Keevoro on one computer never share one.
    pub(crate) fn place(&self, data: &Path) -> Result<PathBuf> {
        let mut hasher = blake3::Hasher::new();
        for (path, bytes) in self.files {
            hasher.update(format!("{path}\n{}\n", bytes.len()).as_bytes());
            hasher.update(bytes);
        }
        let hash = hasher.finalize().to_hex();
        let version = self.manifest()?.version;
        Ok(data
            .join(FOLDER)
            .join(self.id)
            .join(format!("{version}-{}", &hash.as_str()[..12])))
    }

    /// Writes the files out to a fresh folder beside `dir`, then moves it
    /// into place, so another Keevoro program never finds half a copy.
    fn write_out(&self, dir: &Path) -> std::io::Result<()> {
        let fresh = dir.with_extension(format!("new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&fresh);
        for (path, bytes) in self.files {
            let file = fresh.join(path);
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::write(&file, bytes)?;
        }
        match std::fs::rename(&fresh, dir) {
            Ok(()) => Ok(()),
            // Another program put it there first.
            Err(_) if dir.is_dir() => {
                let _ = std::fs::remove_dir_all(&fresh);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The folder to open it from, written out if it is not there yet.
    fn ready(&self, data: &Path) -> Result<PathBuf> {
        let dir = self.place(data)?;
        if !dir.is_dir() {
            self.write_out(&dir).map_err(|e| self.cannot_write(&e))?;
        }
        Ok(dir)
    }

    fn cannot_write(&self, e: &std::io::Error) -> Error {
        let name = self.manifest().map(|m| m.name).unwrap_or_default();
        Error::failed(format!(
            "Keevoro couldn't put its built-in {name} plugin in its folder on this computer ({e})."
        ))
    }

    /// Opens it with `open`, and if this computer's copy is damaged,
    /// writes it out again once and tries again.
    fn open_with<T>(
        &self,
        data: &Path,
        log: Option<&crate::log::Log>,
        open: impl Fn(&Path) -> std::result::Result<T, String>,
    ) -> Result<T> {
        let dir = self.ready(data)?;
        match open(&dir) {
            Ok(opened) => Ok(opened),
            Err(first) => {
                let name = self.manifest().map(|m| m.name).unwrap_or_default();
                if let Some(log) = log {
                    log.say(&format!(
                        "Keevoro's built-in {name} plugin was damaged on this computer ({first}); putting it back \
                         from Keevoro itself"
                    ));
                }
                let _ = std::fs::remove_dir_all(&dir);
                self.write_out(&dir).map_err(|e| self.cannot_write(&e))?;
                open(&dir).map_err(|again| {
                    Error::failed(format!(
                        "Keevoro's built-in {name} plugin is damaged on this computer and couldn't be put right: \
                         {again} Reinstalling Keevoro puts it back."
                    ))
                })
            }
        }
    }
}

/// The built-in template pack with this id, checked.
pub fn template(data: &Path, log: Option<&crate::log::Log>, id: &str) -> Result<Arc<Pack>> {
    let embedded = Embedded::named(id)
        .filter(|e| e.manifest().is_ok_and(|m| m.kind == PluginKind::Pack))
        .ok_or_else(|| Error::not_found("Keevoro has no gallery template with that id."))?;
    embedded
        .open_with(data, log, |dir| Pack::open(dir).map_err(|e| e.to_string()))
        .map(Arc::new)
}

/// The built-in Cloudflare gallery publisher, checked and ready to run in
/// the sandbox.
pub fn cloudflare_gallery(data: &Path, log: Option<&crate::log::Log>) -> Result<Plugin> {
    let embedded = Embedded::named(CLOUDFLARE_GALLERY)
        .ok_or_else(|| Error::failed("Keevoro's Cloudflare gallery is missing from this build.".into()))?;
    let sandbox = Sandbox::new(Limits::default())
        .map_err(|e| Error::failed(format!("Keevoro couldn't start its sandbox for plugins ({e}).")))?;
    embedded.open_with(data, log, |dir| sandbox.load(dir).map_err(|e| e.to_string()))
}

/// The ids of the built-in template packs.
pub fn template_ids() -> Vec<&'static str> {
    ALL.iter()
        .filter(|e| e.manifest().is_ok_and(|m| m.kind == PluginKind::Pack))
        .map(|e| e.id)
        .collect()
}

/// One key a plugin asks for: its name and label, and whether the person
/// has given it. Never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyView {
    pub name: String,
    pub label: String,
    pub saved: bool,
}

/// `plugins.list`: one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub version: String,
    /// `pack`, `component` or `native`.
    pub kind: &'static str,
    /// The Keevoro interface it was made for, such as `publisher@1`.
    pub interface: String,
    pub author: String,
    /// "Built in" for the plugins that come with Keevoro.
    pub mark: &'static str,
    /// False only for a native plugin, which nothing limits. A pack runs no
    /// code at all.
    pub sandboxed: bool,
    /// The only hosts it may ask Keevoro to reach for it.
    pub hosts: Vec<String>,
    /// The keys it asks for.
    pub keys: Vec<KeyView>,
    /// Why it can't be used on this computer now, in a sentence, if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

fn kind_word(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Pack => "pack",
        PluginKind::Component => "component",
        PluginKind::Native => "native",
    }
}

/// `plugins.list`: the built-in plugins, each checked on disk (writing it
/// out first if need be) so a damaged one says so.
pub fn list(data: &Path, secrets: &dyn crate::SecretStore, log: Option<&crate::log::Log>) -> Vec<PluginView> {
    ALL.iter()
        .filter_map(|e| {
            let m = e.manifest().ok()?;
            // The package is checked, not started: listing never runs code.
            let problem = e
                .open_with(data, log, |dir| {
                    keevoro_plugin::check_package(dir).map(drop).map_err(|e| e.to_string())
                })
                .err()
                .map(|e| e.message);
            Some(PluginView {
                id: m.id.clone(),
                name: m.name.clone(),
                purpose: m.purpose.clone(),
                version: m.version.to_string(),
                kind: kind_word(m.kind),
                interface: m.interface.to_string(),
                author: m.author.clone(),
                mark: BUILT_IN,
                sandboxed: m.kind != PluginKind::Native,
                hosts: m.needs.hosts.iter().map(ToString::to_string).collect(),
                keys: m
                    .needs
                    .keys
                    .iter()
                    .map(|k| KeyView {
                        name: k.name.clone(),
                        label: k.label.clone(),
                        saved: crate::gallery::has_plugin_key(secrets, &m.id, &k.name),
                    })
                    .collect(),
                problem,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use keevoro_engine::connect::testing::MemorySecrets;

    fn repository() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn plain_is_mit_and_carries_its_licence_so_anyone_may_build_on_it() {
        let plain = Embedded::named(PLAIN).unwrap();
        assert_eq!(plain.manifest().unwrap().licence, "MIT");
        let licence = String::from_utf8(plain.file("LICENSE.md").to_vec()).unwrap();
        assert!(licence.starts_with("# MIT License"), "{licence}");
        // The publisher keeps Keevoro's own licence.
        let publisher = Embedded::named(CLOUDFLARE_GALLERY).unwrap();
        assert_eq!(publisher.manifest().unwrap().licence, "FSL-1.1-MIT");
    }

    #[test]
    fn each_built_in_carries_exactly_the_files_its_package_lists() {
        for embedded in ALL {
            let manifest = embedded.manifest().unwrap();
            let folder = match manifest.kind {
                PluginKind::Pack => "plugins/templates/plain",
                _ => "plugins/publishers/cloudflare-gallery",
            };
            let listed = keevoro_plugin::FileList::parse(embedded.file("files.toml")).unwrap();
            let mut wanted: Vec<String> = listed.entries().iter().map(|e| e.path.clone()).collect();
            wanted.extend(["plugin.toml".to_string(), "files.toml".to_string()]);
            wanted.sort();
            let mut carried: Vec<String> = embedded.files.iter().map(|(p, _)| p.to_string()).collect();
            carried.sort();
            assert_eq!(carried, wanted, "{}", embedded.id);
            assert!(
                !repository().join(folder).join("signature.toml").exists(),
                "a signature would need carrying too"
            );
        }
    }

    #[test]
    fn built_ins_are_written_out_once_and_opened_as_any_plugin_is() {
        let dir = tempfile::tempdir().unwrap();
        let plain = template(dir.path(), None, PLAIN).unwrap();
        assert_eq!(plain.package().manifest.name, "Plain");
        let place = Embedded::named(PLAIN).unwrap().place(dir.path()).unwrap();
        assert!(place.starts_with(dir.path().join(FOLDER).join(PLAIN)));
        assert!(place.join("preview.png").is_file());
        // The second time it is opened where it is.
        let written = std::fs::metadata(place.join("plain.js")).unwrap().modified().unwrap();
        template(dir.path(), None, PLAIN).unwrap();
        assert_eq!(
            std::fs::metadata(place.join("plain.js")).unwrap().modified().unwrap(),
            written
        );
        let gallery = cloudflare_gallery(dir.path(), None).unwrap();
        assert_eq!(gallery.manifest().id, CLOUDFLARE_GALLERY);
        assert!(
            template(dir.path(), None, CLOUDFLARE_GALLERY).is_err(),
            "not a template"
        );
        assert_eq!(template_ids(), vec![PLAIN]);
    }

    #[test]
    fn a_damaged_copy_is_caught_and_put_back_from_keevoro_itself() {
        let dir = tempfile::tempdir().unwrap();
        let log = crate::log::Log::open(&dir.path().join("logs"));
        template(dir.path(), Some(&log), PLAIN).unwrap();
        let place = Embedded::named(PLAIN).unwrap().place(dir.path()).unwrap();
        std::fs::write(place.join("plain.js"), "alert('changed')").unwrap();
        std::fs::write(place.join("extra.html"), "<p>added</p>").unwrap();
        let plain = template(dir.path(), Some(&log), PLAIN).unwrap();
        assert_eq!(
            plain.read("plain.js").unwrap(),
            std::fs::read(repository().join("plugins/templates/plain/plain.js")).unwrap()
        );
        assert!(!place.join("extra.html").exists());
        assert!(log.tail(5).contains("was damaged on this computer"), "{}", log.tail(5));

        // When putting it back cannot help, it says so plainly.
        let e = Embedded::named(PLAIN)
            .unwrap()
            .open_with(dir.path(), None, |_| {
                Err::<(), _>("plain.js has changed since the plugin was packed.".into())
            })
            .unwrap_err();
        assert!(
            e.message
                .starts_with("Keevoro's built-in Plain plugin is damaged on this computer"),
            "{e}"
        );
        assert!(e.message.contains("Reinstalling Keevoro"), "{e}");
    }

    #[test]
    fn the_list_says_what_each_may_reach_and_asks_for_but_never_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = MemorySecrets::default();
        let listed = list(dir.path(), &secrets, None);
        assert_eq!(listed.len(), 2);
        let gallery = &listed[0];
        assert_eq!(gallery.id, CLOUDFLARE_GALLERY);
        assert_eq!(
            (gallery.kind, gallery.mark, gallery.sandboxed),
            ("component", BUILT_IN, true)
        );
        assert_eq!(gallery.hosts, ["api.cloudflare.com"]);
        assert_eq!(
            gallery.keys,
            [KeyView {
                name: "token".into(),
                label: "Cloudflare API token".into(),
                saved: false
            }]
        );
        assert_eq!(gallery.problem, None);
        let plain = &listed[1];
        assert_eq!((plain.kind, plain.interface.as_str()), ("pack", "template@1"));
        assert!(plain.hosts.is_empty() && plain.keys.is_empty());

        crate::gallery::save_plugin_key(&secrets, CLOUDFLARE_GALLERY, "token", "made-up-token-7c1d").unwrap();
        let listed = list(dir.path(), &secrets, None);
        assert!(listed[0].keys[0].saved);
        let json = serde_json::to_string(&listed).unwrap();
        assert!(!json.contains("made-up-token-7c1d"), "a key is never listed");
    }
}
