//! What a gallery template reads: `gallery.json` and the gallery's list.
//!
//! The index describes a whole backup. A gallery shows only what its owner
//! chose, and must not give away anything else: not the names of pictures
//! that were left out, not how many there are, not the folders they sit
//! in. So a gallery never reads the index. The publisher makes a list of
//! its own from it ([`build_gallery`]) that holds the chosen pictures and
//! nothing more, and a small `gallery.json` ([`Gallery`]) that says what
//! the template needs to know: the title, the owner's choices for the
//! template's settings, whether originals may be downloaded, and where
//! everything is, as addresses relative to the gallery.
//!
//! The list comes in parts of [`ITEMS_PER_PART`] items, so a gallery of
//! tens of thousands of pictures can show its first screen after fetching
//! one small file. The first part also lists the collections, so a
//! template can lay out every heading and count at once.
//!
//! As in the index, nothing here carries a position or a camera's serial
//! number, and a file's modified time is never given as when it was
//! taken. Neither carries the original's path either: only its name.
//!
//! The contract for template designers is `docs/gallery-templates.md`;
//! the JSON Schemas are in `schema/`, checked by tests against the code.

use crate::{Index, IndexDateSource, ItemType, Rendition};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The contract a gallery's data is written for: the template interface.
pub const GALLERY_CONTRACT: &str = "template@1";

/// How many items each part of the list holds. Small enough that the first
/// part is quick to fetch on a phone, large enough that a big gallery is
/// tens of parts, not thousands.
pub const ITEMS_PER_PART: usize = 500;

/// `gallery.json`: what a template is told about the gallery it shows.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gallery {
    /// Always `template@1` for this version of the contract.
    #[schemars(extend("const" = "template@1"))]
    pub contract: String,
    /// The gallery's title, as its owner wrote it.
    pub title: String,
    /// Every setting the template's manifest declares, with the owner's
    /// choice or the default: text and choices as text, switches as true
    /// or false.
    pub settings: BTreeMap<String, SettingValue>,
    /// Whether visitors may download the original of each picture. When
    /// false, `paths.original` is not given and originals cannot be
    /// fetched.
    pub download_originals: bool,
    /// Where everything is, relative to `gallery.json`.
    pub paths: GalleryPaths,
    /// How many parts the list has. Always at least 1.
    pub parts: u32,
    /// How many items the gallery shows, across every part.
    pub items: u32,
    /// When it was published, UTC, such as `2026-11-29T10:00:00Z`.
    pub published: String,
}

/// A setting's value, as `gallery.json` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum SettingValue {
    /// A text setting, or the choice made from a list.
    Text(String),
    /// A switch.
    Switch(bool),
}

/// Where a template fetches each thing from. Each is relative to
/// `gallery.json`, never a full web address, so everything comes from the
/// gallery's own address. `{part}` is replaced by a part's number, `{id}`
/// by an item's id, and `{name}` by its file name, percent-encoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GalleryPaths {
    /// Each part of the list, such as `list/{part}.json`.
    pub list: String,
    /// The small picture for a grid, 400 px on its long edge.
    pub thumb: String,
    /// The picture for looking at, 2048 px on its long edge.
    pub display: String,
    /// A still from a video, 2048 px on its long edge.
    pub poster: String,
    /// A video that plays in a browser: MP4, H.264 and AAC.
    pub video: String,
    /// The original file, only when originals may be downloaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}

impl GalleryPaths {
    /// Keevoro's own layout for a gallery's files.
    pub fn standard(download_originals: bool) -> GalleryPaths {
        GalleryPaths {
            list: "list/{part}.json".into(),
            thumb: "previews/thumb/{id}.webp".into(),
            display: "previews/display/{id}.webp".into(),
            poster: "previews/poster/{id}.webp".into(),
            video: "previews/video/{id}.mp4".into(),
            original: download_originals.then(|| "originals/{id}/{name}".into()),
        }
    }
}

/// One part of the gallery's list, `list/0.json` and on.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GalleryPart {
    /// Always `template@1` for this version of the contract.
    #[schemars(extend("const" = "template@1"))]
    pub contract: String,
    /// This part's number, from 0.
    pub part: u32,
    /// Every collection, in the order to show them. Only in part 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collections: Option<Vec<GalleryCollection>>,
    /// The items in this part, in the order to show them, each collection
    /// in one run. A run can carry on into the next part.
    pub items: Vec<GalleryItem>,
}

/// A collection, as a gallery shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GalleryCollection {
    /// Stable while the collection's folder is, such as
    /// `holidays-spain-2009`. Items name their collection by it.
    pub id: String,
    /// Its own name, such as `Spain 2009`.
    pub title: String,
    /// The names of the collections it sits inside, outermost first, such
    /// as `["Holidays"]`. Empty for one at the top.
    pub within: Vec<String>,
    /// How many photos and videos the gallery shows from it.
    pub photos: u32,
    pub videos: u32,
    /// First and last day of what is shown, `YYYY-MM-DD`, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The item to show for it, such as on a contents list.
    pub cover: String,
    /// The part its first item is in.
    pub part: u32,
}

/// A photo or a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GalleryKind {
    Photo,
    Video,
}

/// Where a date came from. A modified time is never one: a gallery is not
/// told a date at all then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GalleryDateSource {
    /// Recorded by the camera.
    Exif,
    /// Recorded in the video.
    Video,
    /// Read from the file's name: likely right.
    Filename,
    /// Read from a folder's name: often only a year or a month.
    Folder,
}

/// One item in the list.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GalleryItem {
    /// 16 hexadecimal characters. Put in place of `{id}` in `paths`. The
    /// same item can be in two collections, with the same id.
    pub id: String,
    /// The `id` of its collection.
    pub collection: String,
    pub kind: GalleryKind,
    /// The file's name, such as `IMG_0048.jpg`, for alt text, a caption
    /// and a download. Never the folders it sits in.
    pub name: String,
    /// Its size in pixels, upright, when known. Previews keep its shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// When it was taken, local time with no time zone, as precisely as is
    /// known: `2009`, `2009-07`, `2009-07-14` or `2009-07-14T21:03:11`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_source: Option<GalleryDateSource>,
    /// Seconds, for a video whose length is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// A tiny blurred stand-in to show while the picture loads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blurhash: Option<String>,
    /// The previews that exist for it. A photo has `thumb` and usually
    /// `display`; a video has `poster`, and `video` when it can be played.
    pub previews: Vec<Rendition>,
}

/// A collection the owner chose to show, and which of its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The album's id in the index.
    pub album: String,
    /// The items chosen from it, or `None` for all of them. Items not in
    /// the album are ignored.
    pub items: Option<Vec<String>>,
}

/// What the publisher knows of the gallery beyond what was chosen.
#[derive(Debug, Clone)]
pub struct GalleryInput {
    pub title: String,
    pub settings: BTreeMap<String, SettingValue>,
    pub download_originals: bool,
    pub paths: GalleryPaths,
    pub published_unix: i64,
}

/// Whether an item can be shown in a grid at all: a photo needs its small
/// picture, a video its still. One that has neither yet is left out, and
/// the publisher can say so.
fn can_be_shown(kind: GalleryKind, previews: &[Rendition]) -> bool {
    match kind {
        GalleryKind::Photo => previews.contains(&Rendition::Thumb),
        GalleryKind::Video => previews.contains(&Rendition::Poster),
    }
}

/// Whether an item of the index can be shown in a gallery now: a photo or
/// a video whose small picture or still has reached the backup. Music and
/// other files never are.
pub fn shows_in_a_gallery(item: &crate::Item) -> bool {
    match item.kind {
        ItemType::Photo => can_be_shown(GalleryKind::Photo, &item.renditions),
        ItemType::Video => can_be_shown(GalleryKind::Video, &item.renditions),
        ItemType::Other | ItemType::Music => false,
    }
}

/// Makes `gallery.json` and the parts of the list from the index, holding
/// only the chosen collections and items, in the order chosen. A
/// collection left with nothing to show is left out, and nothing in the
/// result names or counts anything that was not chosen.
pub fn build_gallery(index: &Index, chosen: &[Chosen], input: GalleryInput) -> (Gallery, Vec<GalleryPart>) {
    let by_id: BTreeMap<&str, &crate::Album> = index.albums.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut seen = BTreeSet::new();
    let mut collections = Vec::new();
    let mut items: Vec<GalleryItem> = Vec::new();
    for choice in chosen {
        let Some(album) = by_id.get(choice.album.as_str()) else {
            continue;
        };
        if !seen.insert(album.id.as_str()) {
            continue;
        }
        let wanted: Option<BTreeSet<&str>> = choice
            .items
            .as_ref()
            .map(|ids| ids.iter().map(String::as_str).collect());
        let mut members = Vec::new();
        let mut in_this = BTreeSet::new();
        for id in &album.items {
            if wanted.as_ref().is_some_and(|w| !w.contains(id.as_str())) || !in_this.insert(id.as_str()) {
                continue;
            }
            let Some(item) = index.items.get(id) else {
                continue;
            };
            let kind = match item.kind {
                ItemType::Photo => GalleryKind::Photo,
                ItemType::Video => GalleryKind::Video,
                ItemType::Other | ItemType::Music => continue,
            };
            if !can_be_shown(kind, &item.renditions) {
                continue;
            }
            let date_source = match item.date_source {
                Some(IndexDateSource::Exif) => Some(GalleryDateSource::Exif),
                Some(IndexDateSource::Video) => Some(GalleryDateSource::Video),
                Some(IndexDateSource::Filename) => Some(GalleryDateSource::Filename),
                Some(IndexDateSource::Folder) => Some(GalleryDateSource::Folder),
                Some(IndexDateSource::Mtime) | None => None,
            };
            members.push(GalleryItem {
                id: id.clone(),
                collection: album.id.clone(),
                kind,
                name: item.path.rsplit('/').next().unwrap_or_default().to_string(),
                w: item.w,
                h: item.h,
                taken: date_source.and(item.taken.clone()),
                date_source,
                duration: item.duration.filter(|_| kind == GalleryKind::Video),
                blurhash: item.blurhash.clone(),
                previews: item.renditions.clone(),
            });
        }
        let Some(first) = members.first() else {
            continue;
        };
        let days: Vec<&str> = members
            .iter()
            .filter_map(|m| m.taken.as_deref())
            .filter(|t| t.len() >= 10)
            .map(|t| &t[..10])
            .collect();
        let cover = album
            .cover
            .as_deref()
            .filter(|c| members.iter().any(|m| m.id == *c))
            .unwrap_or(&first.id)
            .to_string();
        collections.push(GalleryCollection {
            id: album.id.clone(),
            title: album.title.clone(),
            within: within(index, album),
            photos: count(&members, GalleryKind::Photo),
            videos: count(&members, GalleryKind::Video),
            from: days.iter().min().map(|d| (*d).to_string()),
            to: days.iter().max().map(|d| (*d).to_string()),
            cover,
            part: u32::try_from(items.len() / ITEMS_PER_PART).unwrap_or(u32::MAX),
        });
        items.extend(members);
    }
    let total = items.len();
    let mut parts: Vec<GalleryPart> = Vec::new();
    let mut rest = items.into_iter().peekable();
    loop {
        let chunk: Vec<GalleryItem> = rest.by_ref().take(ITEMS_PER_PART).collect();
        parts.push(GalleryPart {
            contract: GALLERY_CONTRACT.into(),
            part: u32::try_from(parts.len()).unwrap_or(u32::MAX),
            collections: None,
            items: chunk,
        });
        if rest.peek().is_none() {
            break;
        }
    }
    if let Some(first) = parts.first_mut() {
        first.collections = Some(collections);
    }
    let mut paths = input.paths;
    if !input.download_originals {
        paths.original = None;
    }
    let gallery = Gallery {
        contract: GALLERY_CONTRACT.into(),
        title: input.title,
        settings: input.settings,
        download_originals: input.download_originals && paths.original.is_some(),
        paths,
        parts: u32::try_from(parts.len()).unwrap_or(u32::MAX),
        items: u32::try_from(total).unwrap_or(u32::MAX),
        published: crate::utc_timestamp(input.published_unix),
    };
    (gallery, parts)
}

fn count(members: &[GalleryItem], kind: GalleryKind) -> u32 {
    u32::try_from(members.iter().filter(|m| m.kind == kind).count()).unwrap_or(u32::MAX)
}

/// The titles of the albums an album sits inside, outermost first.
fn within(index: &Index, album: &crate::Album) -> Vec<String> {
    let mut out = Vec::new();
    let mut parent = album.parent.as_deref();
    while let Some(p) = parent.and_then(|id| index.albums.iter().find(|a| a.id == id)) {
        out.push(p.title.clone());
        parent = p.parent.as_deref();
        if out.len() > 64 {
            break;
        }
    }
    out.reverse();
    out
}

/// The JSON Schema for `gallery.json`, pretty-printed.
pub fn gallery_schema_json() -> String {
    pretty(schemars::schema_for!(Gallery))
}

/// The JSON Schema for each part of the gallery's list, pretty-printed.
pub fn gallery_list_schema_json() -> String {
    pretty(schemars::schema_for!(GalleryPart))
}

fn pretty(schema: schemars::Schema) -> String {
    let mut text = serde_json::to_string_pretty(&schema).unwrap_or_default();
    text.push('\n');
    text
}
