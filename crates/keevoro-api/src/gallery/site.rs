//! What Keevoro makes for a gallery from the backup's index, before any
//! plugin runs: `gallery.json` and its list, holding the chosen pictures
//! and nothing else, the addresses the site may answer from the backup,
//! and the job a publisher is given.
//!
//! The addresses are the template contract's own (`GalleryPaths::standard`);
//! the files behind them are where the backup keeps them: previews at
//! `renditions/<kind>/<id>.<ending>` and originals at the path the index
//! gives, which is their key in the bucket.

use keevoro_index::{build_gallery, rendition_path, Chosen, GalleryInput, GalleryPaths, Index, Rendition};
use keevoro_plugin::{Manifest, SettingKind};
use keevoro_plugin_host::{Item, Route, Site, Stored};
use std::collections::{BTreeMap, BTreeSet};

/// What a template's preview is served as.
fn rendition_type(kind: Rendition) -> &'static str {
    match kind {
        Rendition::Video => "video/mp4",
        Rendition::Thumb | Rendition::Display | Rendition::Poster => "image/webp",
    }
}

fn path_for(paths: &GalleryPaths, kind: Rendition) -> &str {
    match kind {
        Rendition::Thumb => &paths.thumb,
        Rendition::Display => &paths.display,
        Rendition::Poster => &paths.poster,
        Rendition::Video => &paths.video,
    }
}

/// Every setting a template declares, with the owner's choice when it is
/// one the template allows, else the template's default: what
/// `gallery.json` promises a template.
pub fn template_settings(
    manifest: &Manifest,
    given: &BTreeMap<String, keevoro_index::SettingValue>,
) -> BTreeMap<String, keevoro_index::SettingValue> {
    use keevoro_index::SettingValue as V;
    manifest
        .settings
        .iter()
        .map(|s| {
            let value = match (&s.kind, given.get(&s.name)) {
                (SettingKind::Text { .. }, Some(V::Text(t))) => V::Text(t.clone()),
                (SettingKind::Text { default }, _) => V::Text(default.clone().unwrap_or_default()),
                (SettingKind::Choice { choices, .. }, Some(V::Text(c))) if choices.contains(c) => V::Text(c.clone()),
                (SettingKind::Choice { choices, default }, _) => {
                    V::Text(default.clone().or_else(|| choices.first().cloned()).unwrap_or_default())
                }
                (SettingKind::Switch { .. }, Some(V::Switch(on))) => V::Switch(*on),
                (SettingKind::Switch { default }, _) => V::Switch(*default),
            };
            (s.name.clone(), value)
        })
        .collect()
}

/// A gallery's own files, its routes and its link, as a publisher's
/// [`Site`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GallerySite {
    link: String,
    files: BTreeMap<String, Vec<u8>>,
    routes: Vec<Route>,
    /// One per chosen picture, for the job.
    items: Vec<Item>,
    /// How many items `build_gallery` kept.
    shown: usize,
}

impl GallerySite {
    /// Makes everything from the index. `originals` decides whether any
    /// route to an original exists at all.
    pub fn build(
        index: &Index,
        chosen: &[Chosen],
        input: GalleryInput,
        originals: bool,
        link: &str,
    ) -> Result<GallerySite, String> {
        let mut input = input;
        input.download_originals = originals;
        input.paths = GalleryPaths::standard(originals);
        let paths = input.paths.clone();
        let (gallery, parts) = build_gallery(index, chosen, input);
        let mut files = BTreeMap::new();
        files.insert("gallery.json".to_string(), to_json(&gallery)?);
        for part in &parts {
            files.insert(paths.list.replace("{part}", &part.part.to_string()), to_json(part)?);
        }
        let mut routes = Vec::new();
        let mut items = Vec::new();
        let mut seen = BTreeSet::new();
        for item in parts.iter().flat_map(|p| p.items.iter()) {
            // The same picture can be in two collections: one set of routes.
            if !seen.insert(item.id.as_str()) {
                continue;
            }
            let Some(known) = index.items.get(&item.id) else {
                continue;
            };
            let mut first = None;
            for kind in &item.previews {
                let stored = Stored {
                    key: rendition_path(*kind, &item.id),
                    // Not known to the index; the publisher does not need it.
                    size: 0,
                    content_type: rendition_type(*kind).to_string(),
                };
                first.get_or_insert_with(|| stored.clone());
                routes.push(Route {
                    path: path_for(&paths, *kind).replace("{id}", &item.id),
                    stored,
                    original: false,
                    name: String::new(),
                });
            }
            let original = Stored {
                key: known.path.clone(),
                size: known.bytes,
                content_type: known.mime.clone(),
            };
            if let Some(template) = paths.original.as_deref().filter(|_| originals) {
                routes.push(Route {
                    path: template.replace("{id}", &item.id).replace("{name}", &item.name),
                    stored: original.clone(),
                    original: true,
                    name: item.name.clone(),
                });
            }
            if let Some(preview) = first {
                items.push(Item {
                    preview,
                    original: originals.then_some(original),
                });
            }
        }
        if link.len() < 22 || !link.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("A gallery's link must be at least 22 letters and digits.".into());
        }
        Ok(GallerySite {
            link: link.to_string(),
            files,
            routes,
            shown: items.len(),
            items,
        })
    }

    /// The job's items: one per picture shown.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// How many pictures and videos the gallery shows.
    pub fn shown(&self) -> usize {
        self.shown
    }

    pub fn all_routes(&self) -> &[Route] {
        &self.routes
    }

    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|e| format!("Keevoro couldn't write the gallery's list ({e})."))
}

impl Site for GallerySite {
    fn link(&self) -> String {
        self.link.clone()
    }

    fn files(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    fn read(&self, path: &str, most_bytes: usize) -> Result<Vec<u8>, String> {
        let bytes = self
            .files
            .get(path)
            .ok_or_else(|| format!("This gallery has no file called {}.", keevoro_plugin::shown(path)))?;
        if bytes.len() > most_bytes {
            return Err(format!(
                "{} is bigger than a plugin may read at once.",
                keevoro_plugin::shown(path)
            ));
        }
        Ok(bytes.clone())
    }

    fn routes(&self) -> Vec<Route> {
        self.routes.clone()
    }
}
