//! What Keevoro keeps about galleries: each gallery's link, so it never
//! changes, and what each backup's gallery was published with.
//!
//! Both are in one small file, `galleries.json` in Keevoro's data folder,
//! beside the publisher's own storage (`plugin-state`), never in a
//! backup's catalog and never in the notes a backup leaves at its
//! destination. A gallery is something this computer published, with a
//! key in this computer's keychain, so it stays with this computer.
//!
//! - **The link.** A gallery's address ends in a long random part
//!   ([`super::password::new_link`]) that is what keeps strangers out when
//!   anyone with the link may look. It is made the first time a gallery is
//!   published and kept, by gallery name, so publishing again gives the
//!   same address and everyone the link was shared with can still use it.
//!   It is kept here and only here.
//! - **The record** ([`Published`]), by backup id: what was chosen, the
//!   template and its settings, who may look (with a password, only its
//!   scrambled form), whether originals may be downloaded, the account and
//!   bucket it shows, and, while it is up, its address and when it was
//!   published. Taking it down clears the address and keeps the rest, so
//!   publishing again is one press.
//!
//! Format 1 (step 4, never released) held the links alone and reads as
//! having no records. A file from a newer Keevoro is read for what this
//! one understands and never written over.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FORMAT: u32 = 2;
const FILE: &str = "galleries.json";

#[derive(Serialize, Deserialize, Default)]
struct Kept {
    format: u32,
    /// Link by gallery name.
    #[serde(default)]
    links: BTreeMap<String, String>,
    /// What each backup's gallery was published with, by backup id.
    #[serde(default)]
    published: BTreeMap<String, Published>,
}

/// One collection chosen for a gallery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChosenCollection {
    /// The collection's id, as look_at_gallery gives it.
    pub collection: String,
    /// Only these pictures from it, by id. Left out, every one it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Vec<String>>,
}

/// Who may see a gallery, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeptWho {
    /// Anyone with the link.
    Link,
    /// A shared password, kept only as [`super::password::scramble`] made it.
    Password { scrambled: String },
}

/// What one backup's gallery was published with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    /// Its name: lowercase letters, digits and hyphens, made from the
    /// backup's name the first time, then never changed.
    pub gallery: String,
    pub title: String,
    /// The template's id.
    pub template: String,
    /// The owner's choices for the template's settings.
    #[serde(default)]
    pub template_settings: BTreeMap<String, serde_json::Value>,
    pub chosen: Vec<ChosenCollection>,
    pub who: KeptWho,
    pub originals: bool,
    /// The Cloudflare account and the bucket it shows, so it can be found
    /// and taken down even once the backup goes somewhere else.
    pub account: String,
    pub bucket: String,
    /// The workers.dev name the person gave, if they gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workers_name: Option<String>,
    /// While it is up: its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// When it was last published, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<i64>,
    /// When it was last taken down, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_down_at: Option<i64>,
    /// How many pictures and videos it showed when last published.
    #[serde(default)]
    pub shown: usize,
}

/// The kept links and records, in one small file.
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

    fn save(&self, kept: &mut Kept) -> crate::Result<()> {
        if kept.format > FORMAT {
            return Err(failed(
                "Keevoro's list of galleries was written by a newer version of Keevoro, so this one won't change \
                 it. Update Keevoro to publish from here."
                    .into(),
            ));
        }
        kept.format = FORMAT;
        let text = serde_json::to_string_pretty(&kept).map_err(|e| failed(e.to_string()))?;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| failed(format!("Keevoro couldn't keep its list of galleries ({e}).")))?;
        }
        // Written beside it, then moved into place, so a crash part-way
        // never leaves half a file.
        let fresh = self.path.with_extension("json.new");
        std::fs::write(&fresh, text)
            .map_err(|e| failed(format!("Keevoro couldn't keep its list of galleries ({e}).")))?;
        std::fs::rename(&fresh, &self.path)
            .map_err(|e| failed(format!("Keevoro couldn't keep its list of galleries ({e}).")))
    }

    /// The gallery's link: the one it has, or a new one, kept from now on.
    pub fn link_for(&self, gallery: &str) -> crate::Result<String> {
        let mut kept = self.load()?;
        if let Some(link) = kept.links.get(gallery) {
            return Ok(link.clone());
        }
        let link = super::password::new_link()?;
        kept.links.insert(gallery.to_string(), link.clone());
        self.save(&mut kept)?;
        Ok(link)
    }

    /// The gallery a backup has, if it ever published one.
    pub fn published(&self, backup: &str) -> crate::Result<Option<Published>> {
        Ok(self.load()?.published.get(backup).cloned())
    }

    /// Every gallery name kept by a backup other than this one.
    pub fn names_but(&self, backup: &str) -> crate::Result<Vec<String>> {
        Ok(self
            .load()?
            .published
            .iter()
            .filter(|(id, _)| id.as_str() != backup)
            .map(|(_, p)| p.gallery.clone())
            .collect())
    }

    /// Every backup's gallery record, by backup id.
    pub fn all_published(&self) -> crate::Result<BTreeMap<String, Published>> {
        Ok(self.load()?.published)
    }

    /// Forgets every link and record, as on first install: for a reset,
    /// once each gallery is down or the person chose to leave it up.
    pub(crate) fn forget_all(&self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("json.new"));
    }

    /// Keeps what a backup's gallery was published with.
    pub fn keep(&self, backup: &str, published: &Published) -> crate::Result<()> {
        let mut kept = self.load()?;
        kept.published.insert(backup.to_string(), published.clone());
        self.save(&mut kept)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn record() -> Published {
        Published {
            gallery: "family-photos".into(),
            title: "Family photos".into(),
            template: crate::plugins::PLAIN.into(),
            template_settings: [("accent".to_string(), serde_json::json!("Green"))].into(),
            chosen: vec![ChosenCollection {
                collection: "holidays-spain-2009".into(),
                pictures: None,
            }],
            who: KeptWho::Password {
                scrambled: "pbkdf2-sha256$30000$c2FsdA$aGFzaA".into(),
            },
            originals: false,
            account: "0123456789abcdef0123456789abcdef".into(),
            bucket: "family-photos-backup".into(),
            workers_name: None,
            address: Some("https://keevoro-family-photos.family-example.workers.dev/Q7cWm2Lx9pTzR4vNa8bKe3/".into()),
            published_at: Some(1_795_946_400),
            taken_down_at: None,
            shown: 11,
        }
    }

    #[test]
    fn a_record_and_the_links_are_kept_together_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let kept = GalleryLinks::new(dir.path());
        assert_eq!(kept.published("first").unwrap(), None);
        let link = kept.link_for("family-photos").unwrap();
        kept.keep("first", &record()).unwrap();
        assert_eq!(kept.published("first").unwrap(), Some(record()));
        assert_eq!(
            kept.link_for("family-photos").unwrap(),
            link,
            "keeping a record keeps the link"
        );
        assert_eq!(kept.names_but("second").unwrap(), ["family-photos"]);
        assert!(kept.names_but("first").unwrap().is_empty());
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("\"format\": 2"), "{text}");
    }

    #[test]
    fn a_file_from_a_newer_keevoro_is_read_but_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let newer = r#"{"format": 9, "links": {"family-photos": "Q7cWm2Lx9pTzR4vNa8bKe3"}, "somethingNew": 1}"#;
        std::fs::write(dir.path().join(FILE), newer).unwrap();
        let kept = GalleryLinks::new(dir.path());
        assert_eq!(kept.link_for("family-photos").unwrap(), "Q7cWm2Lx9pTzR4vNa8bKe3");
        let e = kept.keep("first", &record()).unwrap_err();
        assert!(e.message.contains("newer version of Keevoro"), "{e}");
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap(), newer);
    }
}
