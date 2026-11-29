//! Each gallery's link, kept so it never changes.
//!
//! A gallery's address ends in a long random part ([`super::password::new_link`])
//! that is what keeps strangers out when anyone with the link may look.
//! It is made the first time a gallery is published and kept here, in
//! `galleries.json` in Keevoro's data folder, so publishing again gives the
//! same address and everyone the link was shared with can still use it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FORMAT: u32 = 1;
const FILE: &str = "galleries.json";

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Kept {
    format: u32,
    /// Link by gallery name.
    links: BTreeMap<String, String>,
}

/// The kept links, in one small file.
#[derive(Debug, Clone)]
pub struct GalleryLinks {
    path: PathBuf,
}

fn failed(message: String) -> crate::Error {
    crate::Error {
        kind: crate::Kind::Failed,
        message,
    }
}

impl GalleryLinks {
    pub fn new(data: &Path) -> GalleryLinks {
        GalleryLinks { path: data.join(FILE) }
    }

    fn load(&self) -> crate::Result<Kept> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|_| failed("Keevoro couldn't read its list of galleries: the file is damaged.".into())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept {
                format: FORMAT,
                ..Kept::default()
            }),
            Err(e) => Err(failed(format!("Keevoro couldn't read its list of galleries ({e})."))),
        }
    }

    /// The gallery's link: the one it has, or a new one, kept from now on.
    pub fn link_for(&self, gallery: &str) -> crate::Result<String> {
        let mut kept = self.load()?;
        if let Some(link) = kept.links.get(gallery) {
            return Ok(link.clone());
        }
        let link = super::password::new_link()?;
        kept.links.insert(gallery.to_string(), link.clone());
        kept.format = FORMAT;
        let text = serde_json::to_string_pretty(&kept).map_err(|e| failed(e.to_string()))?;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| failed(format!("Keevoro couldn't keep the gallery's link ({e}).")))?;
        }
        let fresh = self.path.with_extension("json.new");
        std::fs::write(&fresh, text).map_err(|e| failed(format!("Keevoro couldn't keep the gallery's link ({e}).")))?;
        std::fs::rename(&fresh, &self.path)
            .map_err(|e| failed(format!("Keevoro couldn't keep the gallery's link ({e}).")))?;
        Ok(link)
    }
}
