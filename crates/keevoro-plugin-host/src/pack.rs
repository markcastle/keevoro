//! A template pack, as the sandbox's [`Template`].
//!
//! `keevoro-plugin` opens and checks a pack and knows nothing of the
//! sandbox; the sandbox asks only for a [`Template`]. This one small
//! adapter joins them here, where both are known, so neither crate needs
//! the other's insides and nothing depends in a circle.

use crate::services::Template;
use keevoro_plugin::Pack;

impl Template for Pack {
    fn files(&self) -> Vec<String> {
        Pack::files(self).iter().map(|e| e.path.clone()).collect()
    }

    fn read(&self, path: &str, most_bytes: usize) -> Result<Vec<u8>, String> {
        let Some(entry) = Pack::files(self).iter().find(|e| e.path == path) else {
            return Err(format!(
                "The template has no file called {}.",
                keevoro_plugin::shown(path)
            ));
        };
        // Said before reading, so a big file is never read only to be refused.
        if entry.size > most_bytes as u64 {
            return Err(format!(
                "{} is bigger than a plugin may read at once.",
                keevoro_plugin::shown(path)
            ));
        }
        Pack::read(self, path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn pack(dir: &Path) -> PathBuf {
        let root = dir.join("calm");
        std::fs::create_dir_all(root.join("css")).unwrap();
        std::fs::write(
            root.join("plugin.toml"),
            "id = \"com.example.template.calm\"\nname = \"Calm\"\npurpose = \"A made-up look.\"\n\
             version = \"1.0.0\"\ninterface = \"template@1\"\nkind = \"pack\"\nauthor = \"Example Ltd\"\nlicence = \"MIT\"\n",
        )
        .unwrap();
        std::fs::write(root.join("index.html"), "<!doctype html>").unwrap();
        std::fs::write(root.join("css/site.css"), "body{}").unwrap();
        keevoro_plugin::pack(&root).unwrap();
        root
    }

    #[test]
    fn a_pack_gives_its_listed_files_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = pack(dir.path());
        let pack = Pack::open(&root).unwrap();
        let template: &dyn Template = &pack;
        assert_eq!(template.files(), ["css/site.css", "index.html"]);
        assert_eq!(template.read("css/site.css", 100).unwrap(), b"body{}");
        assert!(template
            .read("plugin.toml", 100)
            .unwrap_err()
            .contains("no file called"));
        assert!(template.read("../calm/index.html", 100).is_err());
        let said = template.read("index.html", 4).unwrap_err();
        assert!(said.contains("bigger than a plugin may read"), "{said}");
        std::fs::write(root.join("index.html"), "<!doctype HTML").unwrap();
        let said = template.read("index.html", 100).unwrap_err();
        assert!(said.contains("has changed since the plugin was packed"), "{said}");
    }
}
