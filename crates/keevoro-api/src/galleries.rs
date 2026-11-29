//! A backup's gallery: `gallery.templates`, `gallery.look`,
//! `gallery.save_key`, `gallery.publish`, `gallery.status` and
//! `gallery.take_down`.
//!
//! A gallery shows pictures from a backup that is already in Cloudflare
//! R2, through the built-in Cloudflare gallery (`crate::plugins`): a
//! Worker in front of the backup's private bucket (the `guarded` shape,
//! the only one built), for anyone with its link or behind a shared
//! password. What it shows is worked out from the index the backup wrote
//! to that bucket (`keevoro_engine::send::at_destination`), keeping only
//! pictures and videos whose previews have arrived there: nothing is
//! uploaded again, since the pictures are in the bucket already.
//!
//! The R2 destination already knows the account and the bucket, so they
//! are never asked for again. The Cloudflare API token is a key of its own,
//! with other permissions than the R2 keys; it is saved with
//! [`crate::gallery::save_plugin_key`] and never read back.
//!
//! Publishing happens only when asked, and never quietly with fewer
//! pictures than were chosen: when some chosen pictures have no previews
//! in the bucket, publishing is refused, saying how many, unless the
//! request says to leave them out (`leaveOutUnready`). A password is
//! scrambled the moment it is read, and only that form is kept
//! (`crate::gallery::links`). Taking a gallery down removes its Worker and
//! never touches the backup, and keeps the choices so publishing again is
//! one press.

use crate::backups::Named;
use crate::error::{Error, Result};
use crate::gallery::{
    has_plugin_key, links::ChosenCollection, links::KeptWho, links::Published, password, Gallery, GalleryChoices,
    GalleryLinks, Who, World,
};
use crate::keevoro::Keevoro;
use crate::plugins::{CLOUDFLARE_GALLERY, PLAIN};
use keevoro_index::{shows_in_a_gallery, Index, ItemType};
use keevoro_plugin::SettingKind;
use keevoro_plugin_host::{SettingValue, Shape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The name of the Cloudflare gallery's key.
pub const TOKEN: &str = "token";

/// What a backup to anything but R2 is told.
pub const NEEDS_R2: &str = "Galleries need a backup to Cloudflare R2 for now.";

/// Cloudflare's own page of what R2 costs, which the cost note points to
/// rather than promising figures.
pub const PRICING: &str = "https://developers.cloudflare.com/r2/pricing/";

/// Cloudflare's free storage, which the cost note compares the backup with.
const FREE_STORAGE: u64 = 10 * 1000 * 1000 * 1000;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

// ---- Where the backup is ----

/// The backup's R2 destination: everything a gallery needs to know of it.
#[derive(Debug, Clone)]
pub(crate) struct InR2 {
    pub account: String,
    pub bucket: String,
    /// The name its records are kept under, once it has been backed up to.
    pub target: Option<String>,
    pub described: String,
}

/// The backup's first R2 destination, or why it has none, in a sentence.
pub(crate) fn in_r2(named: &Named) -> Result<std::result::Result<InR2, String>> {
    let catalog = keevoro_catalog::Catalog::open_in_library(&named.home)?;
    let all = keevoro_engine::connect::destinations(&catalog)?;
    if let Some(r2) = all.iter().find(|d| d.kind == "r2") {
        return Ok(Ok(InR2 {
            account: r2.place.trim().to_ascii_lowercase(),
            bucket: r2.bucket.clone().unwrap_or_default(),
            target: r2.target.clone(),
            described: r2.describe(),
        }));
    }
    Ok(Err(match all.first() {
        None => format!("{NEEDS_R2} This backup has nowhere to go yet."),
        Some(first) => format!("{NEEDS_R2} This backup goes to {}.", first.describe()),
    }))
}

/// What is in the bucket now, and how many photos and videos being kept
/// are not there yet.
fn at_destination(named: &Named, r2: &InR2) -> Result<(Index, usize)> {
    let catalog = keevoro_catalog::Catalog::open_in_library(&named.home)?;
    match &r2.target {
        Some(target) => {
            let at = keevoro_engine::send::at_destination(&catalog, target, now())?;
            Ok((at.index, at.not_sent))
        }
        None => {
            // Never backed up to yet: nothing is there.
            let empty = keevoro_engine::send::at_destination(&catalog, "never-backed-up-to", now())?;
            Ok((empty.index, empty.not_sent))
        }
    }
}

/// The index with only what a gallery can show now: photos and videos
/// whose small picture or still has reached the bucket.
pub(crate) fn ready_only(index: &Index) -> Index {
    let mut ready = index.clone();
    ready.items.retain(|_, item| shows_in_a_gallery(item));
    for album in &mut ready.albums {
        let items = &ready.items;
        album.items.retain(|id| items.contains_key(id));
        if album.cover.as_ref().is_some_and(|c| !items.contains_key(c)) {
            album.cover = album.items.first().cloned();
        }
    }
    ready
}

fn is_picture(kind: ItemType) -> bool {
    matches!(kind, ItemType::Photo | ItemType::Video)
}

// ---- gallery.templates ----

/// One setting a template asks for, as a form draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingView {
    pub name: String,
    pub label: String,
    /// `text`, `choice` or `switch`.
    pub kind: &'static str,
    /// For a choice, what can be chosen, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Text for a text or a choice, true or false for a switch.
    pub default: serde_json::Value,
}

/// `gallery.templates`: one template pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateView {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub version: String,
    pub mark: &'static str,
    pub settings: Vec<SettingView>,
    /// Its preview picture, as a picture is given to the window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<crate::Picture>,
    /// Why it can't be used on this computer now, if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

pub(crate) fn settings_of(manifest: &keevoro_plugin::Manifest) -> Vec<SettingView> {
    manifest
        .settings
        .iter()
        .map(|s| {
            let (kind, choices, default) = match &s.kind {
                SettingKind::Text { default } => (
                    "text",
                    Vec::new(),
                    serde_json::json!(default.clone().unwrap_or_default()),
                ),
                SettingKind::Choice { choices, default } => (
                    "choice",
                    choices.clone(),
                    serde_json::json!(default.clone().or_else(|| choices.first().cloned()).unwrap_or_default()),
                ),
                SettingKind::Switch { default } => ("switch", Vec::new(), serde_json::json!(default)),
            };
            SettingView {
                name: s.name.clone(),
                label: s.label.clone(),
                kind,
                choices,
                default,
            }
        })
        .collect()
}

impl Keevoro {
    /// `plugins.list`: the plugins Keevoro has.
    pub fn plugins(&self) -> Vec<crate::plugins::PluginView> {
        crate::plugins::list(&self.data, self.secrets(), Some(self.log()))
    }

    /// `gallery.templates`: the template packs a gallery can wear.
    pub fn gallery_templates(&self) -> Vec<TemplateView> {
        crate::plugins::template_ids()
            .into_iter()
            .filter_map(|id| {
                let embedded = crate::plugins::ALL.iter().find(|e| e.id == id)?;
                let manifest = embedded.manifest().ok()?;
                let opened = crate::plugins::template(&self.data, Some(self.log()), id);
                let preview = opened.as_ref().ok().and_then(|pack| {
                    pack.read("preview.png").ok().map(|bytes| crate::Picture {
                        format: "png",
                        base64: password::to_base64(&bytes),
                    })
                });
                Some(TemplateView {
                    id: manifest.id.clone(),
                    name: manifest.name.clone(),
                    purpose: manifest.purpose.clone(),
                    version: manifest.version.to_string(),
                    mark: crate::plugins::BUILT_IN,
                    settings: settings_of(&manifest),
                    preview,
                    problem: opened.err().map(|e| e.message),
                })
            })
            .collect()
    }
}

// ---- gallery.look ----

/// One collection a gallery could show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionChoice {
    /// What publishing takes to choose it.
    pub id: String,
    pub title: String,
    /// The collections it is inside, outermost first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub within: Vec<String>,
    /// Photos and videos in the bucket with their previews: what can be shown.
    pub photos: usize,
    pub videos: usize,
    /// Photos and videos in the bucket whose previews are not there.
    pub not_ready: usize,
    /// The ids of the pictures that can be shown, for choosing single ones.
    pub pictures: Vec<String>,
}

/// What publishing would show of a collection, said as the summary says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedView {
    pub gallery: String,
    pub title: String,
    pub template: String,
    pub template_settings: BTreeMap<String, serde_json::Value>,
    pub chosen: Vec<ChosenCollection>,
    /// `link` or `password`. A password itself is never kept or given.
    pub who: &'static str,
    pub originals: bool,
    /// True while Keevoro last knew it to be up.
    pub live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_down_at: Option<i64>,
    pub shown: usize,
    /// "3 collections, 412 pictures, visible to anyone with the link."
    pub said: String,
}

/// `gallery.look`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryLook {
    /// True when the backup goes to Cloudflare R2, so a gallery can show it.
    pub suits: bool,
    /// Why it does not, in a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_suited: Option<String>,
    /// Where the gallery's pictures are: "the Cloudflare R2 bucket ...".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Whether the backup makes previews for a gallery.
    pub previews: bool,
    /// Whether the Cloudflare API token is saved. Never the token.
    pub token_saved: bool,
    pub collections: Vec<CollectionChoice>,
    /// Photos and videos in the bucket whose previews are not there, and
    /// why, in a sentence.
    pub not_ready: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_ready_said: Option<String>,
    /// Photos and videos being kept that have not been backed up there yet.
    pub not_sent: usize,
    /// What the gallery may cost, a sentence each, to say once before the
    /// first publish.
    pub cost: Vec<String>,
    /// Cloudflare's own page of prices.
    pub pricing: &'static str,
    /// The size of the originals in the bucket.
    pub backup_bytes: u64,
    /// The template a new gallery wears, and the templates there are.
    pub template: &'static str,
    /// The gallery this backup has published, if it ever has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<PublishedView>,
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        keevoro_engine::summary::thousands(n),
        if n == 1 { one } else { many }
    )
}

fn who_words(who: &KeptWho) -> &'static str {
    match who {
        KeptWho::Link => "visible to anyone with the link",
        KeptWho::Password { .. } => "visible to anyone with the link and the password",
    }
}

fn published_view(p: &Published) -> PublishedView {
    PublishedView {
        gallery: p.gallery.clone(),
        title: p.title.clone(),
        template: p.template.clone(),
        template_settings: p.template_settings.clone(),
        chosen: p.chosen.clone(),
        who: match p.who {
            KeptWho::Link => "link",
            KeptWho::Password { .. } => "password",
        },
        originals: p.originals,
        live: p.address.is_some(),
        address: p.address.clone(),
        published_at: p.published_at,
        taken_down_at: p.taken_down_at,
        shown: p.shown,
        said: format!(
            "{}, {}, {}.",
            count(p.chosen.len(), "collection", "collections"),
            count(p.shown, "picture", "pictures"),
            who_words(&p.who)
        ),
    }
}

/// What the gallery may cost, said once, in the words of "Decided: warn,
/// then let them choose" in `docs/plugins.md`.
pub fn cost_words(backup_bytes: u64) -> Vec<String> {
    let mut said = vec![
        "Cloudflare does not charge for sending your pictures to visitors.".to_string(),
        "With a Worker in front of your private bucket on Cloudflare's free plan, a gallery cannot run up a bill: if \
         it gets very busy it pauses until the next day."
            .to_string(),
        "The gallery adds nothing to what you store: it shows the previews already in your backup.".to_string(),
        "What Cloudflare may charge for is storage beyond its free 10 GB, and reads beyond its free 10 million a month."
            .to_string(),
    ];
    if backup_bytes > FREE_STORAGE {
        said.push(format!(
            "This backup already uses about {}, so you are already past Cloudflare's free storage.",
            keevoro_engine::summary::bytes(backup_bytes)
        ));
    } else if backup_bytes > 0 {
        said.push(format!(
            "This backup uses about {}, inside Cloudflare's free storage.",
            keevoro_engine::summary::bytes(backup_bytes)
        ));
    }
    said
}

fn not_ready_words(not_ready: usize, previews: bool) -> Option<String> {
    if not_ready == 0 {
        return None;
    }
    let these = count(not_ready, "picture", "pictures");
    Some(if previews {
        format!(
            "{these} in your backup {} no previews in the bucket yet, so a gallery can't show {} yet. Back up again \
             to send them.",
            if not_ready == 1 { "has" } else { "have" },
            if not_ready == 1 { "it" } else { "them" },
        )
    } else {
        format!(
            "This backup doesn't make previews, so {these} can't be shown in a gallery. Switch on Previews for a \
             gallery for this backup, then back up again."
        )
    })
}

impl Keevoro {
    fn gallery_links(&self) -> GalleryLinks {
        GalleryLinks::new(&self.data)
    }

    fn token_saved(&self) -> bool {
        has_plugin_key(self.secrets(), CLOUDFLARE_GALLERY, TOKEN)
    }

    /// `gallery.look`: what a gallery of this backup could show, what is
    /// not ready and why, and the gallery it has, if any.
    pub fn gallery_look(&self, named: &Named) -> Result<GalleryLook> {
        let backup = self.backups().open(Some(&named.id))?;
        let previews = backup.previews()?;
        let published = self.gallery_links().published(&named.id)?.as_ref().map(published_view);
        let mut look = GalleryLook {
            suits: false,
            not_suited: None,
            destination: None,
            previews,
            token_saved: self.token_saved(),
            collections: Vec::new(),
            not_ready: 0,
            not_ready_said: None,
            not_sent: 0,
            cost: Vec::new(),
            pricing: PRICING,
            backup_bytes: 0,
            template: PLAIN,
            published,
        };
        let r2 = match in_r2(named)? {
            Ok(r2) => r2,
            Err(why) => {
                look.not_suited = Some(why);
                return Ok(look);
            }
        };
        let (index, not_sent) = at_destination(named, &r2)?;
        look.suits = true;
        look.destination = Some(r2.described.clone());
        look.not_sent = not_sent;
        look.backup_bytes = index.items.values().map(|i| i.bytes).sum();
        let titles: BTreeMap<&str, (&str, Option<&str>)> = index
            .albums
            .iter()
            .map(|a| (a.id.as_str(), (a.title.as_str(), a.parent.as_deref())))
            .collect();
        let mut not_ready_ids = BTreeSet::new();
        for album in &index.albums {
            let mut choice = CollectionChoice {
                id: album.id.clone(),
                title: album.title.clone(),
                within: Vec::new(),
                photos: 0,
                videos: 0,
                not_ready: 0,
                pictures: Vec::new(),
            };
            let mut parent = album.parent.as_deref();
            while let Some((title, up)) = parent.and_then(|p| titles.get(p)) {
                choice.within.insert(0, (*title).to_string());
                parent = *up;
            }
            for id in &album.items {
                let Some(item) = index.items.get(id).filter(|i| is_picture(i.kind)) else {
                    continue;
                };
                if shows_in_a_gallery(item) {
                    match item.kind {
                        ItemType::Video => choice.videos += 1,
                        _ => choice.photos += 1,
                    }
                    choice.pictures.push(id.clone());
                } else {
                    choice.not_ready += 1;
                    not_ready_ids.insert(id.as_str());
                }
            }
            if choice.photos + choice.videos + choice.not_ready > 0 {
                look.collections.push(choice);
            }
        }
        look.not_ready = not_ready_ids.len();
        look.not_ready_said = not_ready_words(look.not_ready, previews);
        look.cost = cost_words(look.backup_bytes);
        Ok(look)
    }

    /// `gallery.pictures`: the photos and videos of one collection in the
    /// bucket, each by its id and name, for choosing single ones. Those
    /// with no preview there yet are listed too, marked, as they can't be
    /// shown until a backup sends their previews.
    pub fn gallery_pictures(&self, named: &Named, request: &GalleryPicturesRequest) -> Result<GalleryPictures> {
        let r2 = in_r2(named)?.map_err(Error::refused)?;
        let (index, _) = at_destination(named, &r2)?;
        let wanted = request.collection.trim();
        let album = index.albums.iter().find(|a| a.id == wanted).ok_or_else(|| {
            Error::not_found(format!(
                "This backup has no collection \"{}\" in its bucket. look_at_gallery lists those it has.",
                keevoro_plugin::shown(wanted)
            ))
        })?;
        let pictures = album
            .items
            .iter()
            .filter_map(|id| {
                let item = index.items.get(id).filter(|i| is_picture(i.kind))?;
                Some(GalleryPicture {
                    id: id.clone(),
                    name: item.path.rsplit('/').next().unwrap_or(&item.path).to_string(),
                    video: item.kind == ItemType::Video,
                    ready: shows_in_a_gallery(item),
                })
            })
            .collect();
        Ok(GalleryPictures {
            collection: album.id.clone(),
            title: album.title.clone(),
            pictures,
        })
    }
}

/// `gallery.pictures`: which collection's pictures to list.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GalleryPicturesRequest {
    /// The collection's id, as look_at_gallery gives it.
    pub collection: String,
}

/// One photo or video of a collection, for choosing single ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPicture {
    /// What publishing takes in a collection's `pictures` to choose it.
    pub id: String,
    /// Its file name, such as `IMG_0048.jpg`.
    pub name: String,
    pub video: bool,
    /// False while its preview has not reached the bucket, so a gallery
    /// can't show it yet.
    pub ready: bool,
}

/// `gallery.pictures`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPictures {
    pub collection: String,
    pub title: String,
    /// In the order the collection has them.
    pub pictures: Vec<GalleryPicture>,
}

// ---- gallery.save_key ----

/// `gallery.save_key`: keeps the Cloudflare API token, or forgets it.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveGalleryKeyRequest {
    /// The Cloudflare API token, from Cloudflare's dashboard. Kept in this
    /// computer's keychain and never shown again.
    #[serde(default)]
    pub token: Option<String>,
    /// True to forget the token kept on this computer.
    #[serde(default)]
    pub forget: Option<bool>,
}

/// Whether a token is kept now. Never the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryKey {
    pub saved: bool,
}

impl Keevoro {
    /// `gallery.save_key`
    pub fn save_gallery_key(&self, request: &SaveGalleryKeyRequest) -> Result<GalleryKey> {
        if request.forget == Some(true) {
            crate::gallery::forget_plugin_key(self.secrets(), CLOUDFLARE_GALLERY, TOKEN)?;
            self.log().say("Forgot the Cloudflare API token for galleries");
            return Ok(GalleryKey { saved: false });
        }
        let token = request.token.as_deref().map(str::trim).unwrap_or_default();
        if token.is_empty() {
            return Err(Error::refused(
                "Give the Cloudflare API token to keep. It is made in Cloudflare's dashboard, under My Profile, API \
                 Tokens.",
            ));
        }
        let fits = token.len() <= 1000
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | '/'));
        if !fits {
            return Err(Error::refused(
                "That doesn't look like a Cloudflare API token: a token is one long run of letters, numbers and \
                 a few signs, with no spaces.",
            ));
        }
        crate::gallery::save_plugin_key(self.secrets(), CLOUDFLARE_GALLERY, TOKEN, token)?;
        self.log()
            .say("Kept a Cloudflare API token for galleries in this computer's keychain");
        Ok(GalleryKey { saved: true })
    }
}

// ---- gallery.publish: the choices ----

/// `gallery.publish`. Everything left out is as the gallery was last
/// published, so `{}` publishes it again with the same choices.
#[derive(Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublishGalleryRequest {
    /// The collections to show, each with all its pictures or only some,
    /// by the ids look_at_gallery gives.
    #[serde(default)]
    pub chosen: Option<Vec<ChosenCollection>>,
    /// The gallery's title. Left out the first time, the backup's name.
    #[serde(default)]
    pub title: Option<String>,
    /// The template's id. Left out the first time, Plain.
    #[serde(default)]
    pub template: Option<String>,
    /// The template's settings, by name: text, or true and false.
    #[serde(default)]
    pub template_settings: Option<BTreeMap<String, serde_json::Value>>,
    /// `link` for anyone with the link, `password` for anyone with the link
    /// and a shared password.
    #[serde(default)]
    pub who: Option<String>,
    /// The shared password, at least 8 characters, for `who` `password`.
    /// Scrambled at once, and never kept or shown. Left out when publishing
    /// again, the password stays as it was.
    #[serde(default)]
    pub password: Option<String>,
    /// True to let visitors download the originals of the pictures shown.
    /// Off unless asked.
    #[serde(default)]
    pub originals: Option<bool>,
    /// True to publish without the chosen pictures that have no previews in
    /// the bucket yet. Without it, publishing is refused while any have none.
    #[serde(default)]
    pub leave_out_unready: bool,
    /// A workers.dev name for the Cloudflare account, only if it has none yet.
    #[serde(default)]
    pub workers_name: Option<String>,
}

/// A name for a gallery from the backup's: lowercase letters, digits and
/// hyphens, and different from every other backup's gallery.
pub fn gallery_name(backup: &str, taken: &[String]) -> String {
    let mut name = String::new();
    for c in backup.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            name.push(c);
        } else if !name.ends_with('-') && !name.is_empty() {
            name.push('-');
        }
    }
    name.truncate(40);
    let name = name.trim_end_matches('-').to_string();
    let base = if name.is_empty() { "gallery".to_string() } else { name };
    let mut name = base.clone();
    let mut n = 2;
    while taken.contains(&name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// Everything ready for the publish job: checked, with any password
/// scrambled already.
pub(crate) struct ToPublish {
    pub record: Published,
    pub gallery: Gallery,
    pub template: Arc<keevoro_plugin::Pack>,
}

fn to_index_settings(given: &BTreeMap<String, serde_json::Value>) -> BTreeMap<String, keevoro_index::SettingValue> {
    given
        .iter()
        .filter_map(|(name, value)| {
            let value = match value {
                serde_json::Value::String(text) => keevoro_index::SettingValue::Text(text.clone()),
                serde_json::Value::Bool(on) => keevoro_index::SettingValue::Switch(*on),
                _ => return None,
            };
            Some((name.clone(), value))
        })
        .collect()
}

fn publisher_settings(account: &str, workers_name: Option<&str>) -> BTreeMap<String, SettingValue> {
    [
        ("account".to_string(), SettingValue::Text(account.to_string())),
        ("jurisdiction".to_string(), SettingValue::Choice("Anywhere".to_string())),
        (
            "name".to_string(),
            SettingValue::Text(workers_name.unwrap_or_default().to_string()),
        ),
    ]
    .into()
}

impl Keevoro {
    /// Checks a request to publish and makes everything the job needs, so
    /// anything wrong is said at once, before anything is started.
    pub(crate) fn prepare_gallery(&self, named: &Named, request: PublishGalleryRequest) -> Result<ToPublish> {
        let r2 = in_r2(named)?.map_err(Error::refused)?;
        if !self.token_saved() {
            return Err(Error::refused(
                "Keevoro needs your Cloudflare API token first, a key of its own beside the R2 keys. Add it with \
                 the gallery's key, then publish.",
            ));
        }
        let links = self.gallery_links();
        let before = links.published(&named.id)?;
        let chosen = match (request.chosen, &before) {
            (Some(chosen), _) => chosen,
            (None, Some(before)) => before.chosen.clone(),
            (None, None) => Vec::new(),
        };
        if chosen.is_empty() {
            return Err(Error::refused(
                "Choose at least one collection to show. Nothing is shown unless you choose it.",
            ));
        }
        let template_id = request
            .template
            .or_else(|| before.as_ref().map(|b| b.template.clone()))
            .unwrap_or_else(|| PLAIN.to_string());
        let template = crate::plugins::template(&self.data, Some(self.log()), &template_id)?;
        let template_settings = request
            .template_settings
            .or_else(|| before.as_ref().map(|b| b.template_settings.clone()))
            .unwrap_or_default();
        let who = match request.who.as_deref().map(str::trim) {
            Some("link") => KeptWho::Link,
            Some("password") => match request.password.as_deref() {
                Some(typed) => KeptWho::Password {
                    scrambled: password::scramble(typed)?,
                },
                None => match before.as_ref().map(|b| &b.who) {
                    Some(KeptWho::Password { scrambled }) => KeptWho::Password {
                        scrambled: scrambled.clone(),
                    },
                    _ => {
                        return Err(Error::refused(
                            "Give the gallery a password, at least 8 characters long.",
                        ))
                    }
                },
            },
            Some(other) => {
                return Err(Error::not_understood(format!(
                    "who is \"{}\", which isn't link or password",
                    keevoro_plugin::shown(other)
                )))
            }
            None => match (request.password.as_deref(), &before) {
                (Some(typed), _) => KeptWho::Password {
                    scrambled: password::scramble(typed)?,
                },
                (None, Some(before)) => before.who.clone(),
                (None, None) => KeptWho::Link,
            },
        };
        let originals = request
            .originals
            .or_else(|| before.as_ref().map(|b| b.originals))
            .unwrap_or(false);
        let workers_name = request
            .workers_name
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
            .or_else(|| before.as_ref().and_then(|b| b.workers_name.clone()));
        let title = request
            .title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .or_else(|| before.as_ref().map(|b| b.title.clone()))
            .unwrap_or_else(|| named.name.clone());
        let gallery = match &before {
            Some(before) => before.gallery.clone(),
            None => gallery_name(&named.name, &links.names_but(&named.id)?),
        };

        // What is in the bucket, and whether everything chosen can be shown.
        let (index, _) = at_destination(named, &r2)?;
        let albums: BTreeMap<&str, &keevoro_index::Album> = index.albums.iter().map(|a| (a.id.as_str(), a)).collect();
        let mut unready = BTreeSet::new();
        let mut ready = BTreeSet::new();
        for choice in &chosen {
            let Some(album) = albums.get(choice.collection.as_str()) else {
                return Err(Error::not_found(format!(
                    "This backup has no collection \"{}\" in its bucket. look_at_gallery lists those it has.",
                    keevoro_plugin::shown(&choice.collection)
                )));
            };
            for id in &album.items {
                if choice.pictures.as_ref().is_some_and(|p| !p.contains(id)) {
                    continue;
                }
                let Some(item) = index.items.get(id).filter(|i| is_picture(i.kind)) else {
                    continue;
                };
                if shows_in_a_gallery(item) {
                    ready.insert(id.as_str());
                } else {
                    unready.insert(id.as_str());
                }
            }
        }
        let previews = self.backups().open(Some(&named.id))?.previews()?;
        if ready.is_empty() {
            return Err(Error::refused(match unready.len() {
                0 => "There is nothing to show in what you chose: no photos or videos of it are in the bucket yet. \
                      Back up first."
                    .to_string(),
                n => format!(
                    "None of the {} you chose can be shown yet: {}",
                    count(n, "picture", "pictures"),
                    lower_first(&not_ready_words(n, previews).unwrap_or_default())
                ),
            }));
        }
        if !unready.is_empty() && !request.leave_out_unready {
            let n = unready.len();
            return Err(Error::refused(format!(
                "{} of the pictures you chose {} no previews in the bucket, so {} can't be shown. {} Or publish \
                 without {} and the other {} go up.",
                keevoro_engine::summary::thousands(n),
                if n == 1 { "has" } else { "have" },
                if n == 1 { "it" } else { "they" },
                if previews {
                    "Back up again to send them."
                } else {
                    "This backup doesn't make previews: switch on Previews for a gallery, then back up again."
                },
                if n == 1 { "it" } else { "them" },
                count(ready.len(), "picture", "pictures"),
            )));
        }

        let link = links.link_for(&gallery)?;
        let choices = GalleryChoices {
            gallery: gallery.clone(),
            title: title.clone(),
            template_settings: to_index_settings(&template_settings),
            publisher_settings: publisher_settings(&r2.account, workers_name.as_deref()),
            shape: Shape::Guarded,
            who: match &who {
                KeptWho::Link => Who::AnyoneWithLink,
                KeptWho::Password { scrambled } => Who::Password {
                    scrambled: scrambled.clone(),
                },
            },
            originals,
            bucket: r2.bucket.clone(),
            chosen: chosen
                .iter()
                .map(|c| keevoro_index::Chosen {
                    album: c.collection.clone(),
                    items: c.pictures.clone(),
                })
                .collect(),
            published_unix: now(),
        };
        let prepared = Gallery::prepare(&ready_only(&index), &template, &choices, &link)?;
        let record = Published {
            gallery,
            title,
            template: template_id,
            template_settings,
            chosen,
            who,
            originals,
            account: r2.account,
            bucket: r2.bucket,
            workers_name,
            address: before.as_ref().and_then(|b| b.address.clone()),
            published_at: before.as_ref().and_then(|b| b.published_at),
            taken_down_at: before.as_ref().and_then(|b| b.taken_down_at),
            shown: before.as_ref().map_or(0, |b| b.shown),
        };
        Ok(ToPublish {
            record,
            gallery: prepared,
            template,
        })
    }

    /// Keeps what a backup's gallery was published with.
    pub(crate) fn keep_gallery(&self, backup: &str, record: &Published) -> Result<()> {
        self.gallery_links().keep(backup, record)
    }

    /// The world a publisher runs in for this backup: the real keychain and
    /// its storage here, and the network Keevoro was given.
    pub(crate) fn gallery_world(&self, backup: &str, progress: Arc<dyn keevoro_plugin_host::Progress>) -> World {
        World {
            network: self.gallery_network.clone(),
            secrets: Arc::new(crate::gallery::KeychainSecrets::new(
                SharedKeychain(self.secrets_shared()),
                CLOUDFLARE_GALLERY,
            )),
            state: Arc::new(crate::gallery::FileState::new(&self.data, CLOUDFLARE_GALLERY, backup)),
            log: Arc::new(IntoTheLog(self.log_shared())),
            progress,
        }
    }

    /// A gallery made from what was kept, enough for the publisher to find
    /// it again: for asking after it, and for taking it down.
    fn kept_gallery(&self, record: &Published) -> Result<(Gallery, Arc<keevoro_plugin::Pack>)> {
        let template = crate::plugins::template(&self.data, Some(self.log()), &record.template)
            .or_else(|_| crate::plugins::template(&self.data, Some(self.log()), PLAIN))?;
        let link = self.gallery_links().link_for(&record.gallery)?;
        let empty = keevoro_index::build_index("../", 0, &[], Vec::new());
        let choices = GalleryChoices {
            gallery: record.gallery.clone(),
            title: record.title.clone(),
            template_settings: BTreeMap::new(),
            publisher_settings: publisher_settings(&record.account, record.workers_name.as_deref()),
            shape: Shape::Guarded,
            who: Who::AnyoneWithLink,
            originals: false,
            bucket: record.bucket.clone(),
            chosen: Vec::new(),
            published_unix: 0,
        };
        Ok((Gallery::prepare(&empty, &template, &choices, &link)?, template))
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Keevoro's keychain, shared, for a publisher's keys.
struct SharedKeychain(Arc<dyn crate::SecretStore + Send + Sync>);

impl crate::SecretStore for SharedKeychain {
    fn get(&self, name: &str) -> anyhow::Result<Option<String>> {
        self.0.get(name)
    }
    fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        self.0.set(name, value)
    }
    fn delete(&self, name: &str) -> anyhow::Result<()> {
        self.0.delete(name)
    }
}

/// A publisher's log lines, in Keevoro's log. The sandbox has already
/// scrubbed anything that looks like a key from them.
struct IntoTheLog(Arc<crate::log::Log>);

impl keevoro_plugin_host::Log for IntoTheLog {
    fn line(&self, _level: keevoro_plugin_host::Level, text: &str) {
        self.0.say(&format!("Cloudflare gallery: {text}"));
    }
}

// ---- gallery.status and gallery.take_down ----

/// `gallery.status`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryStatus {
    /// True when Cloudflare says the gallery is up.
    pub live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// How it stands, in a sentence.
    pub said: String,
}

/// `gallery.take_down`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenDown {
    /// What was done and what was left alone, a sentence each.
    pub said: Vec<String>,
}

impl Keevoro {
    /// `gallery.status`: asks Cloudflare whether this backup's gallery is
    /// still up. Changes nothing, here or there.
    pub fn gallery_status(&self, named: &Named) -> Result<GalleryStatus> {
        let Some(record) = self.gallery_links().published(&named.id)? else {
            return Ok(GalleryStatus {
                live: false,
                address: None,
                said: "This backup has no gallery. Nothing has been published from it.".into(),
            });
        };
        let (gallery, template) = self.kept_gallery(&record)?;
        let plugin = crate::plugins::cloudflare_gallery(&self.data, Some(self.log()))?;
        let world = self.gallery_world(&named.id, Arc::new(crate::gallery::Quietly));
        let up = crate::gallery::status(&plugin, template, &gallery, &world)?;
        Ok(match up {
            Some(address) => GalleryStatus {
                said: format!("The gallery is up, at {address}"),
                live: true,
                address: Some(address),
            },
            None if record.address.is_some() => GalleryStatus {
                live: false,
                address: None,
                said: "The gallery isn't up any more: it was taken down outside Keevoro, in Cloudflare's dashboard. \
                       Publish it again to put it back."
                    .into(),
            },
            None => GalleryStatus {
                live: false,
                address: None,
                said: "The gallery isn't up. Publish it to put it up again with the same choices.".into(),
            },
        })
    }

    /// `gallery.take_down`: removes the gallery's Worker. The backup, its
    /// bucket and everything in it are never touched, and the choices are
    /// kept so publishing again is one press.
    pub fn take_down_gallery(&self, named: &Named) -> Result<TakenDown> {
        let Some(record) = self.gallery_links().published(&named.id)? else {
            return Err(Error::not_found("This backup has no gallery to take down."));
        };
        self.take_down_kept(&named.id, &named.name, record)?;
        Ok(TakenDown {
            said: vec![
                "The gallery is down: its address no longer shows anything.".into(),
                "Your backup was not touched: every original and preview is still in your bucket.".into(),
                "Your choices are kept, so publishing again puts the same gallery back at the same address.".into(),
            ],
        })
    }

    /// Takes down the gallery kept for the backup with this id, called
    /// `name` in the log, and keeps that it is down.
    pub(crate) fn take_down_kept(&self, backup: &str, name: &str, mut record: Published) -> Result<()> {
        let (gallery, template) = self.kept_gallery(&record)?;
        let plugin = crate::plugins::cloudflare_gallery(&self.data, Some(self.log()))?;
        let world = self.gallery_world(backup, Arc::new(crate::gallery::Quietly));
        crate::gallery::unpublish(&plugin, template, &gallery, &world)?;
        record.address = None;
        record.taken_down_at = Some(now());
        self.keep_gallery(backup, &record)?;
        self.log().say(&format!("Took down the gallery of \"{name}\""));
        Ok(())
    }
}

pub mod at_reset;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::gallery::tests::{FakeCloudflare, ACCOUNT, BUCKET, TOKEN as MADE_UP_TOKEN};
    use crate::jobs::{one_at_a_time_for_tests as one_at_a_time, Said};
    use crate::{call, Kind, Op};
    use serde_json::json;
    use std::path::Path;

    const PASSWORD: &str = "blue kettle garden";

    /// Keevoro with "Card photos" backed up to a folder, which the record
    /// then says is the R2 bucket of a made-up account: what a real backup
    /// to R2 leaves in the catalog, without reaching Cloudflare.
    pub(crate) fn backed_up_to_r2(dir: &Path) -> (Keevoro, Named, Arc<FakeCloudflare>) {
        let cloud = FakeCloudflare::new();
        let keevoro = crate::keevoro::tests::keevoro(dir).with_gallery_network(cloud.clone());
        let (named, _card, _usb) = crate::jobs::card_going_to_usb_for_tests(dir, &keevoro);
        let ran = keevoro.run_backup(&named, None).unwrap();
        keevoro.wait(ran.id);
        let not_suited = keevoro.gallery_look(&named).unwrap();
        assert!(!not_suited.suits);
        assert!(
            not_suited
                .not_suited
                .as_deref()
                .unwrap()
                .starts_with("Galleries need a backup to Cloudflare R2 for now. This backup goes to the folder"),
            "{not_suited:?}"
        );
        let catalog = keevoro_catalog::Catalog::open_in_library(&named.home).unwrap();
        let mut all: Vec<serde_json::Value> =
            serde_json::from_str(&catalog.setting("destinations").unwrap().unwrap()).unwrap();
        all[0]["kind"] = json!("r2");
        all[0]["place"] = json!(ACCOUNT);
        all[0]["bucket"] = json!(BUCKET);
        catalog
            .set_setting("destinations", &serde_json::to_string(&all).unwrap())
            .unwrap();
        (keevoro, named, cloud)
    }

    pub(crate) fn last_word(keevoro: &Keevoro, id: crate::JobId) -> GalleryEvent {
        match keevoro.wait(id) {
            Some(Said::Gallery(e)) => e,
            other => panic!("{other:?}"),
        }
    }

    use crate::jobs::GalleryEvent;

    #[test]
    fn a_backup_in_r2_says_what_a_gallery_could_show_and_what_it_may_cost() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, _cloud) = backed_up_to_r2(dir.path());
        let look = keevoro.gallery_look(&named).unwrap();
        assert!(look.suits, "{look:?}");
        assert_eq!(
            look.destination.as_deref(),
            Some("the Cloudflare R2 bucket family-photos-backup")
        );
        assert!(look.previews && !look.token_saved);
        assert!(!look.collections.is_empty());
        let shown: usize = look.collections.iter().map(|c| c.photos + c.videos).sum();
        assert!(shown >= 3, "{look:?}");
        assert_eq!((look.not_ready, look.not_sent), (0, 0));
        assert!(look.cost[0].starts_with("Cloudflare does not charge"));
        assert!(look.cost.last().unwrap().contains("inside Cloudflare's free storage"));
        assert_eq!(look.published, None);
        // As JSON, for the window and an agent.
        let answered = call(&keevoro, Op::GalleryLook, None, json!({})).unwrap();
        assert_eq!(answered["suits"], true);
        assert_eq!(answered["tokenSaved"], false);
    }

    #[test]
    fn publishing_needs_the_token_shows_what_was_chosen_and_keeps_only_the_scrambled_password() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, cloud) = backed_up_to_r2(dir.path());
        let look = keevoro.gallery_look(&named).unwrap();
        let first = look.collections[0].clone();
        let request = || PublishGalleryRequest {
            chosen: Some(vec![ChosenCollection {
                collection: first.id.clone(),
                pictures: None,
            }]),
            who: Some("password".into()),
            password: Some(PASSWORD.into()),
            ..PublishGalleryRequest::default()
        };
        let e = keevoro.publish_gallery(&named, request(), None).unwrap_err();
        assert_eq!(e.kind, Kind::Refused);
        assert!(e.message.contains("Cloudflare API token"), "{e}");

        let saved = call(&keevoro, Op::GallerySaveKey, None, json!({ "token": MADE_UP_TOKEN })).unwrap();
        assert_eq!(saved, json!({ "saved": true }));
        let e = keevoro
            .publish_gallery(&named, PublishGalleryRequest::default(), None)
            .unwrap_err();
        assert!(e.message.starts_with("Choose at least one collection"), "{e}");

        let job = keevoro.publish_gallery(&named, request(), None).unwrap();
        assert_eq!(job.op, Some("gallery.publish"));
        let last = last_word(&keevoro, job.id);
        assert!(last.finished && last.problem.is_none(), "{last:?}");
        let address = last.address.clone().unwrap();
        assert!(address.starts_with("https://keevoro-card-photos."), "{address}");
        assert!(address.contains(".workers.dev/"), "{address}");
        assert_eq!(last.shown, Some(first.photos + first.videos));
        assert!(cloud.cloud().workers.contains_key("keevoro-card-photos"));

        let look = keevoro.gallery_look(&named).unwrap();
        let published = look.published.unwrap();
        assert!(published.live);
        assert_eq!(published.address.as_deref(), Some(address.as_str()));
        assert_eq!((published.who, published.originals), ("password", false));
        assert!(
            published
                .said
                .ends_with("visible to anyone with the link and the password."),
            "{}",
            published.said
        );

        // Neither the token nor the password is written anywhere.
        let kept = std::fs::read_to_string(dir.path().join("data").join("galleries.json")).unwrap();
        assert!(kept.contains("pbkdf2-sha256$"), "{kept}");
        let log = keevoro.log_tail(200);
        for secret in [MADE_UP_TOKEN, PASSWORD] {
            assert!(!kept.contains(secret));
            assert!(!log.contains(secret));
            assert!(!serde_json::to_string(&look.collections).unwrap().contains(secret));
        }

        // Still up, as Cloudflare says.
        let status = keevoro.gallery_status(&named).unwrap();
        assert!(status.live, "{status:?}");
        assert_eq!(status.address.as_deref(), Some(address.as_str()));

        // Taken down: the Worker goes, the choices stay, and publishing
        // again with nothing said puts it back at the same address.
        let down = keevoro.take_down_gallery(&named).unwrap();
        assert!(down.said[1].starts_with("Your backup was not touched"));
        assert!(cloud.cloud().workers.is_empty());
        let after = keevoro.gallery_look(&named).unwrap().published.unwrap();
        assert!(!after.live && after.taken_down_at.is_some());
        assert_eq!(after.chosen.len(), 1);
        assert!(!keevoro.gallery_status(&named).unwrap().live);
        let again = keevoro
            .publish_gallery(&named, PublishGalleryRequest::default(), None)
            .unwrap();
        assert_eq!(last_word(&keevoro, again.id).address.as_deref(), Some(address.as_str()));
    }

    #[test]
    fn pictures_without_previews_are_refused_saying_how_many_unless_left_out_on_purpose() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, _cloud) = backed_up_to_r2(dir.path());
        keevoro
            .save_gallery_key(&SaveGalleryKeyRequest {
                token: Some(MADE_UP_TOKEN.into()),
                forget: None,
            })
            .unwrap();
        // One small picture never reached the bucket.
        let sqlite = rusqlite::Connection::open(named.home.join(".keevoro").join("catalog.sqlite")).unwrap();
        let gone = sqlite
            .execute(
                "DELETE FROM uploaded WHERE rowid = (SELECT rowid FROM uploaded WHERE key LIKE 'renditions/thumb/%' \
                 LIMIT 1)",
                [],
            )
            .unwrap();
        assert_eq!(gone, 1);
        let look = keevoro.gallery_look(&named).unwrap();
        assert_eq!(look.not_ready, 1);
        assert!(
            look.not_ready_said
                .as_deref()
                .unwrap()
                .starts_with("1 picture in your backup has no previews"),
            "{look:?}"
        );
        let chosen: Vec<ChosenCollection> = look
            .collections
            .iter()
            .map(|c| ChosenCollection {
                collection: c.id.clone(),
                pictures: None,
            })
            .collect();
        let e = keevoro
            .publish_gallery(
                &named,
                PublishGalleryRequest {
                    chosen: Some(chosen.clone()),
                    ..PublishGalleryRequest::default()
                },
                None,
            )
            .unwrap_err();
        assert_eq!(e.kind, Kind::Refused);
        assert!(
            e.message.starts_with("1 of the pictures you chose has no previews"),
            "{e}"
        );
        assert!(e.message.contains("Back up again to send them."), "{e}");
        let job = keevoro
            .publish_gallery(
                &named,
                PublishGalleryRequest {
                    chosen: Some(chosen),
                    leave_out_unready: true,
                    ..PublishGalleryRequest::default()
                },
                None,
            )
            .unwrap();
        let last = last_word(&keevoro, job.id);
        let ready: usize = look.collections.iter().map(|c| c.photos + c.videos).sum();
        assert_eq!(last.shown, Some(ready), "{last:?}");
    }

    #[test]
    fn a_collections_pictures_are_listed_by_id_and_name_marking_those_not_ready() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, _cloud) = backed_up_to_r2(dir.path());
        let look = keevoro.gallery_look(&named).unwrap();
        let first = look.collections[0].clone();
        let listed = call(&keevoro, Op::GalleryPictures, None, json!({ "collection": first.id })).unwrap();
        assert_eq!(listed["collection"], json!(first.id));
        assert_eq!(listed["title"], json!(first.title));
        let pictures = listed["pictures"].as_array().unwrap();
        assert_eq!(pictures.len(), first.photos + first.videos);
        // The same ids gallery.look gives, in the same order, and a name each.
        let ids: Vec<&str> = pictures.iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(ids, first.pictures.iter().map(String::as_str).collect::<Vec<_>>());
        for p in pictures {
            assert!(p["name"].as_str().unwrap().contains('.'), "{p}");
            assert!(!p["name"].as_str().unwrap().contains('/'), "{p}");
            assert_eq!(p["ready"], true);
            assert!(p["video"].is_boolean());
        }

        // A picture whose small picture never reached the bucket is listed,
        // marked as not ready, and is not among those gallery.look offers.
        let sqlite = rusqlite::Connection::open(named.home.join(".keevoro").join("catalog.sqlite")).unwrap();
        sqlite
            .execute(
                "DELETE FROM uploaded WHERE rowid = (SELECT rowid FROM uploaded WHERE key LIKE 'renditions/thumb/%' \
                 LIMIT 1)",
                [],
            )
            .unwrap();
        let look = keevoro.gallery_look(&named).unwrap();
        let without = look.collections.iter().find(|c| c.not_ready == 1).unwrap();
        let listed = keevoro
            .gallery_pictures(
                &named,
                &GalleryPicturesRequest {
                    collection: without.id.clone(),
                },
            )
            .unwrap();
        let unready: Vec<&GalleryPicture> = listed.pictures.iter().filter(|p| !p.ready).collect();
        assert_eq!(unready.len(), 1);
        assert!(!without.pictures.contains(&unready[0].id));

        let e = call(&keevoro, Op::GalleryPictures, None, json!({ "collection": "no-such" })).unwrap_err();
        assert_eq!(e.kind, Kind::NotFound);
        assert!(e.message.contains("look_at_gallery lists"), "{e}");
    }

    #[test]
    fn a_gallery_of_single_pictures_shows_only_those_and_keeps_them_chosen() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, _cloud) = backed_up_to_r2(dir.path());
        keevoro
            .save_gallery_key(&SaveGalleryKeyRequest {
                token: Some(MADE_UP_TOKEN.into()),
                forget: None,
            })
            .unwrap();
        let look = keevoro.gallery_look(&named).unwrap();
        let first = look.collections.iter().find(|c| c.pictures.len() >= 2).unwrap().clone();
        let one = first.pictures[1].clone();
        let job = call(
            &keevoro,
            Op::GalleryPublish,
            None,
            json!({ "chosen": [{ "collection": first.id, "pictures": [one] }] }),
        )
        .unwrap();
        let last = last_word(&keevoro, serde_json::from_value(job["id"].clone()).unwrap());
        assert_eq!(last.shown, Some(1), "{last:?}");
        let published = call(&keevoro, Op::GalleryLook, None, json!({})).unwrap()["published"].clone();
        assert_eq!(
            published["chosen"],
            json!([{ "collection": first.id, "pictures": [one] }]),
            "as the window reads it back"
        );
        assert!(published["said"]
            .as_str()
            .unwrap()
            .starts_with("1 collection, 1 picture,"));
    }

    #[test]
    fn a_token_cloudflare_refuses_is_said_to_be_about_the_token() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, cloud) = backed_up_to_r2(dir.path());
        keevoro
            .save_gallery_key(&SaveGalleryKeyRequest {
                token: Some(MADE_UP_TOKEN.into()),
                forget: None,
            })
            .unwrap();
        let body = json!({ "success": false, "errors": [{ "code": 10000, "message": "Authentication error" }] });
        cloud.cloud().forced = Some(("/workers/subdomain".into(), 403, body));
        let look = keevoro.gallery_look(&named).unwrap();
        let job = keevoro
            .publish_gallery(
                &named,
                PublishGalleryRequest {
                    chosen: Some(vec![ChosenCollection {
                        collection: look.collections[0].id.clone(),
                        pictures: None,
                    }]),
                    ..PublishGalleryRequest::default()
                },
                None,
            )
            .unwrap();
        let last = last_word(&keevoro, job.id);
        assert_eq!(last.problem_kind.as_deref(), Some("refused"), "{last:?}");
        assert_eq!(
            last.problem_about.as_deref(),
            Some("token"),
            "so the screen opens the token's box"
        );
        assert_eq!(
            serde_json::to_value(&last).unwrap()["problemAbout"],
            json!("token"),
            "as the window reads it"
        );
        assert!(last.problem.unwrap().contains("refused your API token"));
    }

    #[test]
    fn what_cloudflare_refuses_ends_the_job_plainly_and_keeps_the_choices() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, named, cloud) = backed_up_to_r2(dir.path());
        keevoro
            .save_gallery_key(&SaveGalleryKeyRequest {
                token: Some(MADE_UP_TOKEN.into()),
                forget: None,
            })
            .unwrap();
        cloud.cloud().down = true;
        let look = keevoro.gallery_look(&named).unwrap();
        let job = keevoro
            .publish_gallery(
                &named,
                PublishGalleryRequest {
                    chosen: Some(vec![ChosenCollection {
                        collection: look.collections[0].id.clone(),
                        pictures: None,
                    }]),
                    ..PublishGalleryRequest::default()
                },
                None,
            )
            .unwrap();
        let last = last_word(&keevoro, job.id);
        assert!(last.finished && last.address.is_none());
        assert_eq!(last.problem_kind.as_deref(), Some("unreachable"), "{last:?}");
        assert_eq!(last.problem_about, None, "nothing for the person to give again");
        assert!(last.problem.unwrap().contains("Cloudflare couldn't be reached"));
        let kept = keevoro.gallery_look(&named).unwrap().published.unwrap();
        assert!(!kept.live);
        assert_eq!(kept.chosen.len(), 1, "the choices are kept for next time");
    }

    #[test]
    fn a_token_is_kept_or_forgotten_and_never_said() {
        let dir = tempfile::tempdir().unwrap();
        let keevoro = crate::keevoro::tests::keevoro(dir.path());
        for wrong in ["", "two words"] {
            let e = call(&keevoro, Op::GallerySaveKey, None, json!({ "token": wrong })).unwrap_err();
            assert_eq!(e.kind, Kind::Refused);
            assert!(!e.message.contains("two words"));
        }
        let e = call(
            &keevoro,
            Op::GallerySaveKey,
            None,
            json!({ "token": MADE_UP_TOKEN, "extra": 1 }),
        )
        .unwrap_err();
        assert!(!e.message.contains(MADE_UP_TOKEN), "{e}");
        call(&keevoro, Op::GallerySaveKey, None, json!({ "token": MADE_UP_TOKEN })).unwrap();
        assert!(keevoro.token_saved());
        let listed = call(&keevoro, Op::PluginsList, None, json!({})).unwrap();
        assert_eq!(listed[0]["keys"][0]["saved"], true);
        assert!(!listed.to_string().contains(MADE_UP_TOKEN));
        call(&keevoro, Op::GallerySaveKey, None, json!({ "forget": true })).unwrap();
        assert!(!keevoro.token_saved());
        assert!(!keevoro.log_tail(50).contains(MADE_UP_TOKEN));
    }

    #[test]
    fn templates_come_with_their_settings_and_preview() {
        let dir = tempfile::tempdir().unwrap();
        let keevoro = crate::keevoro::tests::keevoro(dir.path());
        let templates = keevoro.gallery_templates();
        assert_eq!(templates.len(), 1);
        let plain = &templates[0];
        assert_eq!((plain.id.as_str(), plain.mark), (PLAIN, "Built in"));
        let accent = plain.settings.iter().find(|s| s.name == "accent").unwrap();
        assert_eq!((accent.kind, accent.default.clone()), ("choice", json!("Blue")));
        assert!(accent.choices.contains(&"Green".to_string()));
        let names = plain.settings.iter().find(|s| s.name == "names").unwrap();
        assert_eq!((names.kind, names.default.clone()), ("switch", json!(false)));
        let preview = plain.preview.as_ref().unwrap();
        assert_eq!(preview.format, "png");
        assert!(password::from_base64(&preview.base64).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_gallery_is_named_after_its_backup_and_never_shares_a_name() {
        assert_eq!(gallery_name("Family photos", &[]), "family-photos");
        assert_eq!(gallery_name("Mum's card", &[]), "mum-s-card");
        assert_eq!(gallery_name("  ", &[]), "gallery");
        assert_eq!(
            gallery_name("Family photos", &["family-photos".into()]),
            "family-photos-2"
        );
        assert!(gallery_name(&"a".repeat(80), &[]).len() <= 40);
    }

    #[test]
    fn the_cost_note_says_where_the_backup_stands() {
        let small = cost_words(1_288_490_189);
        assert!(small.last().unwrap().contains("1.2 GB, inside"), "{small:?}");
        let big = cost_words(40_802_189_312);
        assert!(
            big.last().unwrap().contains("already past Cloudflare's free storage"),
            "{big:?}"
        );
        assert_eq!(cost_words(0).len(), 4);
        for line in small.iter().chain(&big) {
            assert!(!line.contains('\u{2014}'));
        }
    }
}
