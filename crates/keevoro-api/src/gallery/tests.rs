//! Publishing a gallery end to end: the real Cloudflare gallery plugin, in
//! the real sandbox, with the real Plain template, against a made-up
//! Cloudflare that answers as its documentation says and remembers what
//! was made. Nothing here reaches the internet.
//!
//! One test also writes what the plugin uploaded to
//! `scripts/worker-sample/`, where `npm run worker:test` runs that very
//! Worker, with those very files, in Cloudflare's own runtime.

use super::*;
use keevoro_core::{DateGuess, DateSource, MediaKind, PartialDate};
use keevoro_index::{build_index, rendition_path, AlbumInput, ItemInput, Rendition};
use keevoro_plugin_host::{IncomingResponse, Level, NetworkError, OutgoingRequest, Route, Sandbox, Site};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

/// The made-up token the person "typed in". It must never reach the plugin.
pub(crate) const TOKEN: &str = "made-up-cloudflare-token-5d2e";
/// A made-up account ID: 32 hexadecimal characters, like a real one.
pub(crate) const ACCOUNT: &str = "0123456789abcdef0123456789abcdef";
pub(crate) const BUCKET: &str = "family-photos-backup";
const LINK: &str = "Q7cWm2Lx9pTzR4vNa8bKe3";
const PASSWORD: &str = "blue kettle garden";
const WORKER: &str = "keevoro-family-photos";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// ---- A made-up backup ----

fn item(id: &str, path: &str, kind: MediaKind, taken: &str, renditions: &[Rendition]) -> ItemInput {
    ItemInput {
        id: id.into(),
        kind,
        path: path.into(),
        date: PartialDate::parse(taken).map(|date| DateGuess {
            date,
            source: if kind == MediaKind::Video {
                DateSource::Video
            } else {
                DateSource::Exif
            },
        }),
        width: Some(4032),
        height: Some(3024),
        bytes: 2_483_312,
        mime: if kind == MediaKind::Video {
            "video/quicktime".into()
        } else {
            "image/jpeg".into()
        },
        blurhash: None,
        duration: (kind == MediaKind::Video).then_some(37.4),
        renditions: renditions.to_vec(),
    }
}

const PHOTO: &[Rendition] = &[Rendition::Thumb, Rendition::Display];

/// Spain 2009 (six photos and two videos), Mum's card (four photos) and
/// Private (two photos). A gallery shows Spain, and three of Mum's card.
fn backup() -> Index {
    let mut items = Vec::new();
    let mut spain = Vec::new();
    for n in 0..6u32 {
        let id = format!("9f2c4be1a07d33{n:02x}");
        items.push(item(
            &id,
            &format!("originals/Holidays/Spain 2009/IMG_{:04}.jpg", 48 + n),
            MediaKind::Photo,
            &format!("2009-07-{:02}T10:0{n}:00", 12 + n),
            PHOTO,
        ));
        spain.push(id);
    }
    items.push(item(
        "41aa09cd7e5b2f10",
        "originals/Holidays/Spain 2009/MVI_0050.MOV",
        MediaKind::Video,
        "2009-07-19T21:10:02",
        &[Rendition::Poster, Rendition::Video],
    ));
    spain.push("41aa09cd7e5b2f10".into());
    items.push(item(
        "41aa09cd7e5b2f11",
        "originals/Holidays/Spain 2009/MVI_0051.MOV",
        MediaKind::Video,
        "2009-07-19T21:30:00",
        &[Rendition::Poster],
    ));
    spain.push("41aa09cd7e5b2f11".into());
    let mut card = Vec::new();
    for n in 0..4u32 {
        let id = format!("b7d1e40c5a9f62{n:02x}");
        items.push(item(
            &id,
            &format!("originals/Mum's card/IMG_{:04}.jpg", 60 + n),
            MediaKind::Photo,
            "2004",
            PHOTO,
        ));
        card.push(id);
    }
    let mut private = Vec::new();
    for n in 0..2u32 {
        let id = format!("c3e5f70a1b2d44{n:02x}");
        items.push(item(
            &id,
            &format!("originals/Private/IMG_{:04}.jpg", 70 + n),
            MediaKind::Photo,
            "2012-05-03",
            PHOTO,
        ));
        private.push(id);
    }
    build_index(
        "../",
        1_794_749_400,
        &[
            AlbumInput {
                path: vec!["Holidays".into(), "Spain 2009".into()],
                items: spain,
            },
            AlbumInput {
                path: vec!["Mum's card".into()],
                items: card,
            },
            AlbumInput {
                path: vec!["Private".into()],
                items: private,
            },
        ],
        items,
    )
}

fn plain() -> Arc<Pack> {
    Arc::new(Pack::open(&repository().join("plugins/templates/plain")).unwrap())
}

fn plugin() -> Plugin {
    Sandbox::new(keevoro_plugin_host::Limits::default())
        .unwrap()
        .load(&repository().join("plugins/publishers/cloudflare-gallery"))
        .unwrap()
}

fn choices(who: Who, originals: bool) -> GalleryChoices {
    let index = backup();
    let spain = index
        .albums
        .iter()
        .find(|a| a.title == "Spain 2009")
        .unwrap()
        .id
        .clone();
    let card = index.albums.iter().find(|a| a.title == "Mum's card").unwrap();
    GalleryChoices {
        gallery: "family-photos".into(),
        title: "Family photos".into(),
        template_settings: [("accent".to_string(), keevoro_index::SettingValue::Text("Green".into()))].into(),
        publisher_settings: [
            ("account".to_string(), SettingValue::Text(ACCOUNT.into())),
            ("name".to_string(), SettingValue::Text("family-example".into())),
        ]
        .into(),
        shape: Shape::Guarded,
        who,
        originals,
        bucket: BUCKET.into(),
        chosen: vec![
            Chosen {
                album: spain,
                items: None,
            },
            Chosen {
                album: card.id.clone(),
                items: Some(card.items[..3].to_vec()),
            },
        ],
        published_unix: 1_795_946_400,
    }
}

fn gallery(who: Who, originals: bool) -> Gallery {
    Gallery::prepare(&backup(), &plain(), &choices(who, originals), LINK).unwrap()
}

fn scrambled() -> String {
    password::scramble_with(PASSWORD, b"made-up-salt-16b", password::ROUNDS)
}

// ---- A made-up Cloudflare ----

/// One Worker as Cloudflare would hold it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Deployed {
    pub(crate) metadata: Value,
    pub(crate) modules: BTreeMap<String, Vec<u8>>,
    /// Address to content type and bytes.
    pub(crate) assets: BTreeMap<String, (String, Vec<u8>)>,
    pub(crate) on: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Cloud {
    pub(crate) subdomain: Option<String>,
    pub(crate) buckets: BTreeSet<String>,
    /// Uploaded files, by hash.
    pub(crate) files: BTreeMap<String, (String, Vec<u8>)>,
    /// The manifest of the upload under way: address to hash.
    pub(crate) manifest: BTreeMap<String, String>,
    pub(crate) waiting: BTreeSet<String>,
    pub(crate) workers: BTreeMap<String, Deployed>,
    /// Requests, as method and path.
    pub(crate) asked: Vec<(String, String)>,
    /// Every request in full, to look for the token.
    pub(crate) requests: Vec<OutgoingRequest>,
    /// Every answer for paths containing this is the one given.
    pub(crate) forced: Option<(String, u16, Value)>,
    pub(crate) down: bool,
}

pub(crate) struct FakeCloudflare(Mutex<Cloud>);

fn answer(status: u16, body: Value) -> Result<IncomingResponse, NetworkError> {
    Ok(IncomingResponse {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: serde_json::to_vec(&body).unwrap(),
    })
}

fn ok(result: Value) -> Result<IncomingResponse, NetworkError> {
    answer(
        200,
        json!({ "success": true, "errors": [], "messages": [], "result": result }),
    )
}

fn error(status: u16, code: u64, message: &str) -> Result<IncomingResponse, NetworkError> {
    answer(
        status,
        json!({ "success": false, "errors": [{ "code": code, "message": message }], "messages": [], "result": null }),
    )
}

fn header<'a>(request: &'a OutgoingRequest, name: &str) -> Option<&'a str> {
    request.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// The parts of a `multipart/form-data` body: name, content type, bytes.
fn parts(request: &OutgoingRequest) -> Vec<(String, String, Vec<u8>)> {
    let kind = header(request, "content-type").unwrap();
    let boundary = format!("--{}", kind.split("boundary=").nth(1).unwrap());
    let body = &request.body;
    let mut out = Vec::new();
    let find = |from: usize, what: &[u8]| {
        body[from..]
            .windows(what.len())
            .position(|w| w == what)
            .map(|p| p + from)
    };
    let mut at = find(0, boundary.as_bytes()).unwrap();
    loop {
        let start = at + boundary.len();
        if body[start..].starts_with(b"--") {
            break;
        }
        let head_end = find(start, b"\r\n\r\n").unwrap();
        let head = String::from_utf8(body[start + 2..head_end].to_vec()).unwrap();
        let next = find(head_end, format!("\r\n{boundary}").as_bytes()).unwrap();
        let name = head
            .split("name=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_string();
        let kind = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Type: "))
            .unwrap_or_default()
            .to_string();
        out.push((name, kind, body[head_end + 4..next].to_vec()));
        at = next + 2;
    }
    out
}

/// Cloudflare's name for a file, as wrangler makes it.
fn wrangler_hash(path: &str, bytes: &[u8]) -> String {
    let ending = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let text = format!("{}{ending}", password::to_base64(bytes));
    blake3::hash(text.as_bytes()).to_hex()[..32].to_string()
}

impl FakeCloudflare {
    pub(crate) fn new() -> Arc<FakeCloudflare> {
        let cloud = Cloud {
            buckets: [BUCKET.to_string()].into(),
            ..Cloud::default()
        };
        Arc::new(FakeCloudflare(Mutex::new(cloud)))
    }

    pub(crate) fn cloud(&self) -> std::sync::MutexGuard<'_, Cloud> {
        self.0.lock().unwrap()
    }

    fn answer(&self, request: &OutgoingRequest) -> Result<IncomingResponse, NetworkError> {
        let mut c = self.cloud();
        let url = url::Url::parse(&request.url).unwrap();
        assert_eq!(url.host_str(), Some("api.cloudflare.com"));
        let path = url.path().strip_prefix("/client/v4").unwrap().to_string();
        c.asked.push((request.method.to_string(), path.clone()));
        c.requests.push(request.clone());
        if c.down {
            return Err(NetworkError::Unreachable("no connection".into()));
        }
        if let Some((part, status, body)) = c.forced.clone() {
            if path.contains(&part) {
                return answer(status, body);
            }
        }
        let account = format!("/accounts/{ACCOUNT}");
        let Some(rest) = path.strip_prefix(&account) else {
            return error(
                404,
                7003,
                "Could not route to /accounts, perhaps your object identifier is invalid?",
            );
        };
        let auth = header(request, "authorization").unwrap_or_default();
        if rest == "/workers/assets/upload" {
            assert_eq!(url.query(), Some("base64=true"));
            if auth != "Bearer upload-jwt" {
                return error(401, 10000, "Authentication error");
            }
            for (hash, kind, coded) in parts(request) {
                let bytes = password::from_base64(std::str::from_utf8(&coded).unwrap()).unwrap();
                let address = c
                    .manifest
                    .iter()
                    .find(|(_, h)| **h == hash)
                    .map(|(p, _)| p.clone())
                    .unwrap();
                assert_eq!(
                    wrangler_hash(&address, &bytes),
                    hash,
                    "{address} is named as wrangler names it"
                );
                c.waiting.remove(&hash);
                c.files.insert(hash, (kind, bytes));
            }
            return if c.waiting.is_empty() {
                answer(
                    201,
                    json!({ "success": true, "errors": [], "result": { "jwt": "completion-jwt" } }),
                )
            } else {
                ok(json!({}))
            };
        }
        if auth != format!("Bearer {TOKEN}") {
            return error(403, 10000, "Authentication error");
        }
        let method = request.method;
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let worker = rest
            .strip_prefix("/workers/scripts/")
            .map(|r| r.split('/').next().unwrap().to_string());
        match (method, rest) {
            ("GET", "/workers/subdomain") => match &c.subdomain {
                Some(s) => ok(json!({ "subdomain": s })),
                None => error(404, 10007, "workers.api.error.not_found"),
            },
            ("PUT", "/workers/subdomain") => {
                let name = body["subdomain"].as_str().unwrap().to_string();
                c.subdomain = Some(name.clone());
                ok(json!({ "subdomain": name }))
            }
            ("GET", r) if r.starts_with("/r2/buckets/") => {
                let name = r.trim_start_matches("/r2/buckets/");
                if c.buckets.contains(name) {
                    ok(json!({ "name": name }))
                } else {
                    error(404, 10006, "The specified bucket does not exist.")
                }
            }
            ("POST", r) if r.ends_with("/assets-upload-session") => {
                let mut wanted = BTreeMap::new();
                for (address, entry) in body["manifest"].as_object().unwrap() {
                    wanted.insert(address.clone(), entry["hash"].as_str().unwrap().to_string());
                }
                let missing: BTreeSet<String> =
                    wanted.values().filter(|h| !c.files.contains_key(*h)).cloned().collect();
                c.manifest = wanted;
                c.waiting = missing.clone();
                if missing.is_empty() {
                    return ok(json!({ "jwt": "completion-jwt", "buckets": [] }));
                }
                let all: Vec<String> = missing.into_iter().collect();
                let buckets: Vec<Vec<String>> = all.chunks(4).map(|c| c.to_vec()).collect();
                ok(json!({ "jwt": "upload-jwt", "buckets": buckets }))
            }
            ("GET", r) if r.ends_with("/subdomain") => match c.workers.get(worker.as_deref().unwrap()) {
                Some(w) => ok(json!({ "enabled": w.on, "previews_enabled": false })),
                None => error(404, 10007, "This Worker does not exist on your account."),
            },
            ("POST", r) if r.ends_with("/subdomain") => match c.workers.get_mut(worker.as_deref().unwrap()) {
                Some(w) => {
                    w.on = body["enabled"].as_bool().unwrap();
                    ok(json!({ "enabled": w.on, "previews_enabled": false }))
                }
                None => error(404, 10007, "This Worker does not exist on your account."),
            },
            ("PUT", r) if r.starts_with("/workers/scripts/") => {
                let mut deployed = Deployed::default();
                for (name, kind, bytes) in parts(request) {
                    if name == "metadata" {
                        assert_eq!(kind, "application/json");
                        deployed.metadata = serde_json::from_slice(&bytes).unwrap();
                    } else {
                        assert_eq!(kind, "application/javascript+module");
                        deployed.modules.insert(name, bytes);
                    }
                }
                if deployed.metadata["assets"]["jwt"] != "completion-jwt" {
                    return error(400, 10021, "The assets upload is not complete.");
                }
                for (address, hash) in &c.manifest {
                    deployed.assets.insert(address.clone(), c.files[hash].clone());
                }
                let name = worker.unwrap();
                deployed.on = c.workers.get(&name).is_some_and(|w| w.on);
                c.workers.insert(name, deployed);
                ok(json!({ "id": "made-up" }))
            }
            ("DELETE", r) if r.starts_with("/workers/scripts/") => {
                if c.workers.remove(worker.as_deref().unwrap()).is_some() {
                    ok(json!(null))
                } else {
                    error(404, 10007, "This Worker does not exist on your account.")
                }
            }
            _ => error(404, 7000, "No route for that URI"),
        }
    }
}

impl Network for FakeCloudflare {
    fn send(&self, request: OutgoingRequest, _: Duration, _: usize) -> Result<IncomingResponse, NetworkError> {
        self.answer(&request)
    }
}

struct OneKey(Option<&'static str>);

impl Secrets for OneKey {
    fn get(&self, name: &str) -> Option<Zeroizing<String>> {
        (name == "token")
            .then_some(self.0)
            .flatten()
            .map(|t| Zeroizing::new(t.to_string()))
    }
}

#[derive(Default)]
struct Kept(Mutex<BTreeMap<String, Vec<u8>>>);

impl State for Kept {
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, all: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        *self.0.lock().unwrap() = all.clone();
        Ok(())
    }
}

#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Log for Heard {
    fn line(&self, _: Level, text: &str) {
        self.0.lock().unwrap().push(text.into());
    }
}

impl Progress for Heard {
    fn step(&self, done: u32, total: u32, words: &str) {
        self.0.lock().unwrap().push(format!("{done}/{total} {words}"));
    }
    fn cancelled(&self) -> bool {
        false
    }
}

struct Setup {
    cloud: Arc<FakeCloudflare>,
    state: Arc<Kept>,
    heard: Arc<Heard>,
    world: World,
}

fn setup() -> Setup {
    let cloud = FakeCloudflare::new();
    let state = Arc::new(Kept::default());
    // The same random key every run, so what is written for the Worker
    // test does not change from one run to the next.
    state.0.lock().unwrap().insert(
        "cookie-key".into(),
        b"c2FtZS1rZXktZm9yLWV2ZXJ5LXRlc3QtcnVuLTMyYg".to_vec(),
    );
    let heard = Arc::new(Heard::default());
    let world = World {
        network: cloud.clone(),
        secrets: Arc::new(OneKey(Some(TOKEN))),
        state: state.clone(),
        log: heard.clone(),
        progress: heard.clone(),
    };
    Setup {
        cloud,
        state,
        heard,
        world,
    }
}

fn routes_in(deployed: &Deployed) -> BTreeMap<String, Value> {
    let mut all = BTreeMap::new();
    for (address, (_, bytes)) in &deployed.assets {
        if address.starts_with("/_keevoro/routes/") {
            let file: BTreeMap<String, Value> = serde_json::from_slice(bytes).unwrap();
            all.extend(file);
        }
    }
    all
}

// ---- What is made for the site ----

#[test]
fn a_gallery_lists_and_routes_only_what_was_chosen() {
    let g = gallery(Who::AnyoneWithLink, false);
    let site = &g.site;
    assert_eq!(site.shown(), 11, "eight from Spain and three from Mum's card");
    assert_eq!(site.files(), ["gallery.json", "list/0.json"]);
    let list = String::from_utf8(site.file("list/0.json").unwrap().to_vec()).unwrap();
    assert!(
        !list.contains("Private") && !list.contains("IMG_0063") && !list.contains("IMG_0070"),
        "{list}"
    );
    let gallery: Value = serde_json::from_slice(site.file("gallery.json").unwrap()).unwrap();
    assert_eq!(gallery["downloadOriginals"], false);
    assert_eq!(
        gallery["settings"],
        json!({ "accent": "Green", "columns": "Standard", "names": false })
    );
    let routes = site.all_routes();
    assert!(routes.iter().all(|r| !r.original), "no originals without downloads");
    assert!(routes.iter().any(|r| r.path == "previews/thumb/9f2c4be1a07d3300.webp"
        && r.stored.key == "renditions/thumb/9f2c4be1a07d3300.webp"
        && r.stored.content_type == "image/webp"));
    assert!(routes.iter().any(|r| r.path == "previews/video/41aa09cd7e5b2f10.mp4"
        && r.stored.key == "renditions/video/41aa09cd7e5b2f10.mp4"
        && r.stored.content_type == "video/mp4"));
    // Nothing for a picture that was not chosen.
    assert!(!routes
        .iter()
        .any(|r| r.path.contains("b7d1e40c5a9f6203") || r.path.contains("c3e5f70a1b2d44")));
    // Every preview each chosen item has, and nothing it does not.
    assert_eq!(routes.len(), 6 * 2 + 2 + 1 + 3 * 2);
    assert_eq!(g.job.items.len(), 11);
    assert!(g.job.items.iter().all(|i| i.original.is_none()));
}

#[test]
fn originals_get_routes_only_when_downloads_are_allowed() {
    let g = gallery(Who::AnyoneWithLink, true);
    let originals: Vec<&Route> = g.site.all_routes().iter().filter(|r| r.original).collect();
    assert_eq!(originals.len(), 11);
    let first = originals
        .iter()
        .find(|r| r.path == "originals/9f2c4be1a07d3300/IMG_0048.jpg")
        .unwrap();
    assert_eq!(first.stored.key, "originals/Holidays/Spain 2009/IMG_0048.jpg");
    assert_eq!(first.stored.content_type, "image/jpeg");
    assert_eq!(first.name, "IMG_0048.jpg");
    let gallery: Value = serde_json::from_slice(g.site.file("gallery.json").unwrap()).unwrap();
    assert_eq!(gallery["paths"]["original"], "originals/{id}/{name}");
}

#[test]
fn a_gallery_needs_a_plain_name_and_a_long_link() {
    let mut c = choices(Who::AnyoneWithLink, false);
    c.gallery = "Family Photos!".into();
    let e = Gallery::prepare(&backup(), &plain(), &c, LINK).unwrap_err();
    assert!(e.message.contains("lowercase letters"), "{}", e.message);
    let e = Gallery::prepare(&backup(), &plain(), &choices(Who::AnyoneWithLink, false), "short").unwrap_err();
    assert!(e.message.contains("22 letters"), "{}", e.message);
}

// ---- Publishing ----

#[test]
fn publishing_puts_one_worker_in_front_of_the_private_bucket() {
    let s = setup();
    let g = gallery(Who::AnyoneWithLink, false);
    let address = publish(&plugin(), plain(), &g, &s.world).unwrap();
    assert_eq!(address, format!("https://{WORKER}.family-example.workers.dev/{LINK}/"));

    let c = s.cloud.cloud();
    let asked: Vec<String> = c
        .asked
        .iter()
        .map(|(m, p)| format!("{m} {}", p.replace(&format!("/accounts/{ACCOUNT}"), "")))
        .collect();
    assert_eq!(
        asked,
        [
            "GET /workers/subdomain".to_string(),
            "PUT /workers/subdomain".into(),
            format!("GET /r2/buckets/{BUCKET}"),
            format!("GET /workers/scripts/{WORKER}/subdomain"),
            format!("POST /workers/scripts/{WORKER}/assets-upload-session"),
            "POST /workers/assets/upload".into(),
            "POST /workers/assets/upload".into(),
            "POST /workers/assets/upload".into(),
            format!("PUT /workers/scripts/{WORKER}"),
            format!("POST /workers/scripts/{WORKER}/subdomain"),
        ]
    );
    // Nothing reads or writes a file in the backup's bucket.
    assert!(!c.asked.iter().any(|(_, p)| p.contains("/objects")));
    // The token went in Keevoro's header and nowhere else, and never with
    // the uploads, which carry Cloudflare's own upload token.
    for r in &c.requests {
        let auth = header(r, "authorization").unwrap();
        let everything = format!("{} {:?} {}", r.url, r.headers, String::from_utf8_lossy(&r.body));
        if r.url.contains("/assets/upload") {
            assert_eq!(auth, "Bearer upload-jwt");
            assert!(!everything.contains(TOKEN));
        } else {
            assert_eq!(auth, format!("Bearer {TOKEN}"));
            assert_eq!(everything.matches(TOKEN).count(), 1);
        }
    }

    let w = &c.workers[WORKER];
    assert!(w.on, "its workers.dev address is switched on");
    let m = &w.metadata;
    assert_eq!(m["main_module"], "gallery.js");
    assert_eq!(m["observability"]["enabled"], false);
    assert_eq!(m["logpush"], false);
    let bindings = m["bindings"].as_array().unwrap();
    assert!(bindings.contains(&json!({ "type": "assets", "name": "ASSETS" })));
    assert!(bindings.contains(&json!({ "type": "r2_bucket", "name": "BACKUP", "bucket_name": BUCKET })));
    let settings = bindings.iter().find(|b| b["name"] == "GALLERY").unwrap();
    let settings: Value = serde_json::from_str(settings["text"].as_str().unwrap()).unwrap();
    assert_eq!(settings, json!({ "link": LINK, "shards": 1, "password": false }));
    assert!(!bindings.iter().any(|b| b["type"] == "secret_text"));
    let config = &m["assets"]["config"];
    assert_eq!(
        config["run_worker_first"],
        json!([
            format!("/{LINK}/previews/*"),
            format!("/{LINK}/originals/*"),
            "/_keevoro/*"
        ])
    );
    assert_eq!(config["html_handling"], "auto-trailing-slash");
    assert_eq!(config["not_found_handling"], "none");
    let rules = config["_headers"].as_str().unwrap();
    for (name, value) in keevoro_plugin::GALLERY_HEADERS {
        assert!(
            rules.contains(&format!("  {name}: {value}\n")),
            "{name} is on every asset"
        );
    }
    assert_eq!(
        w.modules.keys().collect::<Vec<_>>(),
        ["gallery.js", "headers.js", "signin.js"]
    );

    // The template's files and the gallery's list, under the link; the
    // routes, out of reach; nothing in the backup's bucket.
    let template = plain();
    for f in template.files() {
        let (_, bytes) = &w.assets[&format!("/{LINK}/{}", f.path)];
        assert_eq!(*bytes, template.read(&f.path).unwrap());
    }
    assert_eq!(w.assets[&format!("/{LINK}/index.html")].0, "text/html; charset=utf-8");
    assert_eq!(
        w.assets[&format!("/{LINK}/gallery.json")].1,
        g.site.file("gallery.json").unwrap()
    );
    assert_eq!(
        w.assets[&format!("/{LINK}/list/0.json")].1,
        g.site.file("list/0.json").unwrap()
    );
    assert!(w.assets.contains_key("/_keevoro/routes/0.json"));
    assert_eq!(w.assets.len(), template.files().len() + 3);
    let routes = routes_in(w);
    assert_eq!(routes.len(), g.site.all_routes().len());
    assert_eq!(
        routes["previews/display/9f2c4be1a07d3300.webp"],
        json!(["renditions/display/9f2c4be1a07d3300.webp", "image/webp", 0, ""])
    );

    let said = s.heard.0.lock().unwrap().join("\n");
    assert!(said.contains("0/6 Checking your Cloudflare account"), "{said}");
    assert!(said.contains("6/6 Published"), "{said}");
    drop(c);
    assert_eq!(status(&plugin(), plain(), &g, &s.world).unwrap(), Some(address));
}

#[test]
fn publishing_again_keeps_the_address_and_sends_only_what_changed() {
    let s = setup();
    let g = gallery(Who::AnyoneWithLink, false);
    s.cloud.cloud().subdomain = Some("family-example".into());
    let first = publish(&plugin(), plain(), &g, &s.world).unwrap();
    let uploads = |c: &Cloud| c.asked.iter().filter(|(_, p)| p.ends_with("/assets/upload")).count();
    let before = uploads(&s.cloud.cloud());
    // Nothing changed: nothing is uploaded again.
    assert_eq!(publish(&plugin(), plain(), &g, &s.world).unwrap(), first);
    assert_eq!(uploads(&s.cloud.cloud()), before);
    // One more picture: only the files that changed go up.
    let mut more = choices(Who::AnyoneWithLink, false);
    more.chosen[1].items = None;
    let bigger = Gallery::prepare(&backup(), &plain(), &more, LINK).unwrap();
    assert_eq!(publish(&plugin(), plain(), &bigger, &s.world).unwrap(), first);
    assert_eq!(uploads(&s.cloud.cloud()), before + 1);
    let c = s.cloud.cloud();
    assert!(routes_in(&c.workers[WORKER]).contains_key("previews/thumb/b7d1e40c5a9f6203.webp"));
    assert!(
        !c.asked
            .iter()
            .any(|(m, p)| m == "PUT" && p.ends_with("/workers/subdomain")),
        "an existing name is kept"
    );
}

#[test]
fn a_password_gallery_asks_the_worker_first_and_holds_only_the_scrambled_form() {
    let s = setup();
    let g = gallery(Who::Password { scrambled: scrambled() }, true);
    publish(&plugin(), plain(), &g, &s.world).unwrap();
    let secret_of = |c: &Cloud, name: &str| {
        c.workers[WORKER].metadata["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == name && b["type"] == "secret_text")
            .map(|b| b["text"].as_str().unwrap().to_string())
    };
    let c = s.cloud.cloud();
    assert_eq!(c.workers[WORKER].metadata["assets"]["config"]["run_worker_first"], true);
    assert_eq!(secret_of(&c, "PASSWORD"), Some(scrambled()));
    let key = secret_of(&c, "COOKIE_KEY");
    assert!(key.as_ref().unwrap().len() >= 40);
    for r in &c.requests {
        assert!(
            !String::from_utf8_lossy(&r.body).contains(PASSWORD),
            "the password itself is sent nowhere"
        );
    }
    let routes = routes_in(&c.workers[WORKER]);
    assert_eq!(
        routes["originals/9f2c4be1a07d3300/IMG_0048.jpg"],
        json!([
            "originals/Holidays/Spain 2009/IMG_0048.jpg",
            "image/jpeg",
            2_483_312,
            "IMG_0048.jpg"
        ])
    );
    // The cookie key is kept, so publishing again signs nobody out.
    drop(c);
    publish(&plugin(), plain(), &g, &s.world).unwrap();
    assert_eq!(secret_of(&s.cloud.cloud(), "COOKIE_KEY"), key);
}

#[test]
fn taking_down_removes_only_the_worker_it_made() {
    let s = setup();
    let g = gallery(Who::AnyoneWithLink, false);
    publish(&plugin(), plain(), &g, &s.world).unwrap();
    s.cloud
        .cloud()
        .workers
        .insert("photo-frame".into(), Deployed::default());
    s.cloud.cloud().asked.clear();
    unpublish(&plugin(), plain(), &g, &s.world).unwrap();
    let c = s.cloud.cloud();
    assert_eq!(
        c.asked,
        [(
            "DELETE".to_string(),
            format!("/accounts/{ACCOUNT}/workers/scripts/{WORKER}")
        )]
    );
    assert!(!c.workers.contains_key(WORKER));
    assert!(
        c.workers.contains_key("photo-frame"),
        "someone else's Worker is left alone"
    );
    assert!(c.buckets.contains(BUCKET), "the backup is never touched");
    drop(c);
    assert_eq!(status(&plugin(), plain(), &g, &s.world).unwrap(), None);
    assert!(s.state.0.lock().unwrap().get("cookie-key").is_none());
    // Taking down what is already down is fine.
    unpublish(&plugin(), plain(), &g, &s.world).unwrap();
}

#[test]
fn a_worker_keevoro_did_not_make_is_never_replaced() {
    let s = setup();
    s.cloud.cloud().workers.insert(WORKER.into(), Deployed::default());
    let e = publish(&plugin(), plain(), &gallery(Who::AnyoneWithLink, false), &s.world).unwrap_err();
    assert_eq!(e.kind, crate::Kind::Refused);
    assert!(e.message.contains("already has a Worker called"), "{}", e.message);
    assert!(!s
        .cloud
        .cloud()
        .asked
        .iter()
        .any(|(m, p)| m == "DELETE" || (m == "PUT" && p.contains("/scripts/"))));
}

type Breaks = Box<dyn Fn(&mut Cloud)>;

fn forced(part: &str, status: u16, code: u64, message: &str) -> Breaks {
    let part = part.to_string();
    let body = json!({ "success": false, "errors": [{ "code": code, "message": message }] });
    Box::new(move |c: &mut Cloud| c.forced = Some((part.clone(), status, body.clone())))
}

#[test]
fn what_cloudflare_says_becomes_a_plain_sentence() {
    let cases: Vec<(Breaks, crate::Kind, &str)> =
        vec![
        (
            forced("/workers/subdomain", 403, 10000, "Authentication error"),
            crate::Kind::Refused,
            "Cloudflare refused your API token when Keevoro tried to look up your workers.dev name. Check the token \
             is right, was made for this account, and has the \"Account: Workers Scripts: Edit\" permission.",
        ),
        (
            forced("/r2/buckets", 403, 10000, "Authentication error"),
            crate::Kind::Refused,
            "\"Account: Workers R2 Storage: Read\" permission",
        ),
        (
            Box::new(|c: &mut Cloud| c.buckets.clear()),
            crate::Kind::Refused,
            "Cloudflare has no bucket called \"family-photos-backup\" in this account.",
        ),
        (
            forced("/accounts", 404, 7003, "Could not route"),
            crate::Kind::Refused,
            "Cloudflare doesn't recognise that account ID.",
        ),
        (
            forced("/assets-upload-session", 400, 10215, "Asset count exceeds the limit for your plan"),
            crate::Kind::Refused,
            "goes beyond what your plan allows",
        ),
        (
            forced("/workers/subdomain", 429, 971, "Please wait"),
            crate::Kind::Refused,
            "asked Keevoro to slow down",
        ),
        (
            forced("/workers/subdomain", 503, 10013, "Service unavailable"),
            crate::Kind::Unreachable,
            "Cloudflare had a problem of its own",
        ),
        (
            Box::new(|c: &mut Cloud| c.down = true),
            crate::Kind::Unreachable,
            "Cloudflare couldn't be reached",
        ),
    ];
    for (make, kind, words) in cases {
        let s = setup();
        make(&mut s.cloud.cloud());
        let e = publish(&plugin(), plain(), &gallery(Who::AnyoneWithLink, false), &s.world).unwrap_err();
        assert_eq!(e.kind, kind, "{}", e.message);
        assert!(e.message.contains(words), "{}", e.message);
        assert!(!e.message.contains(TOKEN));
        assert!(!e.message.contains('\u{2014}'));
    }
}

#[test]
fn a_missing_token_or_a_wrong_account_is_said_before_anything_is_sent() {
    let mut s = setup();
    s.world.secrets = Arc::new(OneKey(None));
    let e = publish(&plugin(), plain(), &gallery(Who::AnyoneWithLink, false), &s.world).unwrap_err();
    assert!(
        e.message.contains("doesn't have your Cloudflare API token yet"),
        "{}",
        e.message
    );
    let s2 = setup();
    let mut c = choices(Who::AnyoneWithLink, false);
    c.publisher_settings
        .insert("account".into(), SettingValue::Text("my account".into()));
    let g = Gallery::prepare(&backup(), &plain(), &c, LINK).unwrap();
    let e = publish(&plugin(), plain(), &g, &s2.world).unwrap_err();
    assert!(e.message.contains("isn't a Cloudflare account ID"), "{}", e.message);
    assert!(s.cloud.cloud().asked.is_empty() && s2.cloud.cloud().asked.is_empty());
}

#[test]
fn shapes_and_audiences_not_built_yet_are_refused_plainly() {
    for (shape, who, words) in [
        (
            Shape::PublicCopy,
            Who::AnyoneWithLink,
            "public bucket of your chosen previews isn't something",
        ),
        (
            Shape::PublicBackup,
            Who::AnyoneWithLink,
            "Making the backup's own bucket public isn't something",
        ),
        (
            Shape::Guarded,
            Who::NamedPeople(vec!["someone@example.com".into()]),
            "only named people in",
        ),
    ] {
        let s = setup();
        let mut c = choices(who, false);
        c.shape = shape;
        let g = Gallery::prepare(&backup(), &plain(), &c, LINK).unwrap();
        let e = publish(&plugin(), plain(), &g, &s.world).unwrap_err();
        assert!(e.message.contains(words), "{}", e.message);
        assert!(e.message.contains("coming"), "{}", e.message);
        assert!(s.cloud.cloud().asked.is_empty(), "nothing is made");
    }
}

#[test]
fn the_plugins_copy_of_the_gallery_headers_is_keevoros_own() {
    let source =
        std::fs::read_to_string(repository().join("plugins/publishers/cloudflare-gallery/src/headers.rs")).unwrap();
    let start = source.find("pub const GALLERY_HEADERS").unwrap();
    let end = start + source[start..].find("];").unwrap();
    let quoted: Vec<String> = source[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    let own: Vec<String> = keevoro_plugin::GALLERY_HEADERS
        .iter()
        .flat_map(|(n, v)| [n.to_string(), v.to_string()])
        .collect();
    assert_eq!(
        quoted, own,
        "plugins/publishers/cloudflare-gallery/src/headers.rs must match GALLERY_HEADERS in crates/keevoro-plugin"
    );
}

// ---- What the Worker test runs ----

/// What the plugin uploaded, written where `npm run worker:test` reads it.
/// Template files and the Worker's own modules are named by where they
/// are in the repository, not copied; everything else is written out.
fn sample(deployed: &Deployed, gallery: &Gallery, password: Option<&str>) -> BTreeMap<String, Vec<u8>> {
    let repo = repository();
    let template = plain();
    let mut out = BTreeMap::new();
    let mut assets = serde_json::Map::new();
    for (address, (kind, bytes)) in &deployed.assets {
        let in_template = address
            .strip_prefix(&format!("/{LINK}/"))
            .filter(|p| template.files().iter().any(|f| f.path == *p) && gallery.site.file(p).is_none());
        let entry = match in_template {
            Some(p) => {
                assert_eq!(*bytes, template.read(p).unwrap());
                json!({ "type": kind, "from": format!("plugins/templates/plain/{p}") })
            }
            None => {
                let file = format!("assets{address}");
                out.insert(file.clone(), bytes.clone());
                json!({ "type": kind, "file": file })
            }
        };
        assets.insert(address.clone(), entry);
    }
    let mut modules = serde_json::Map::new();
    for (name, bytes) in &deployed.modules {
        let source = repo.join("plugins/publishers/cloudflare-gallery/worker").join(name);
        if std::fs::read(&source).ok().as_ref() == Some(bytes) {
            modules.insert(
                name.clone(),
                json!({ "from": format!("plugins/publishers/cloudflare-gallery/worker/{name}") }),
            );
        } else {
            let file = format!("modules/{name}");
            out.insert(file.clone(), bytes.clone());
            modules.insert(name.clone(), json!({ "file": file }));
        }
    }
    // Pictures in the backup that were not chosen, for the Worker test to
    // put in its bucket and then fail to fetch.
    let index = backup();
    let shown: BTreeSet<String> = gallery.site.all_routes().iter().map(|r| r.stored.key.clone()).collect();
    let mut strangers = Vec::new();
    for (id, item) in &index.items {
        for kind in &item.renditions {
            let key = rendition_path(*kind, id);
            if !shown.contains(&key) {
                let ending = if *kind == Rendition::Video { "mp4" } else { "webp" };
                let folder = format!("{kind:?}").to_ascii_lowercase();
                strangers.push(json!({ "path": format!("previews/{folder}/{id}.{ending}"), "key": key }));
            }
        }
        if !shown.contains(&item.path) {
            let name = item.path.rsplit('/').next().unwrap();
            strangers.push(json!({ "path": format!("originals/{id}/{name}"), "key": item.path }));
        }
    }
    let about = json!({
        "about": "Made by the gallery tests in crates/keevoro-api from what the Cloudflare gallery plugin uploaded. Run them with KEEVORO_WRITE_WORKER_SAMPLE=1 to write it again.",
        "link": LINK,
        "bucket": BUCKET,
        "password": password,
        "metadata": deployed.metadata,
        "modules": modules,
        "assets": assets,
        "strangers": strangers,
    });
    let mut text = serde_json::to_string_pretty(&about).unwrap();
    text.push('\n');
    out.insert("deployed.json".into(), text.into_bytes());
    out
}

fn deploy(who: Who, originals: bool) -> (Deployed, Gallery) {
    let s = setup();
    let g = gallery(who, originals);
    publish(&plugin(), plain(), &g, &s.world).unwrap();
    let deployed = s.cloud.cloud().workers[WORKER].clone();
    (deployed, g)
}

#[test]
fn the_worker_test_runs_exactly_what_the_plugin_uploads() {
    let write = std::env::var_os("KEEVORO_WRITE_WORKER_SAMPLE").is_some();
    let root = repository().join("scripts/worker-sample");
    let samples = [
        ("link", deploy(Who::AnyoneWithLink, false), None),
        (
            "password",
            deploy(Who::Password { scrambled: scrambled() }, true),
            Some(PASSWORD),
        ),
    ];
    for (name, (deployed, g), password) in samples {
        let folder = root.join(name);
        let files = sample(&deployed, &g, password);
        if write {
            let _ = std::fs::remove_dir_all(&folder);
            for (path, bytes) in &files {
                let file = folder.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, bytes).unwrap();
            }
        }
        for (path, bytes) in &files {
            let there = std::fs::read(folder.join(path)).unwrap_or_default();
            assert!(
                there == *bytes,
                "scripts/worker-sample/{name}/{path} is out of date. Run `KEEVORO_WRITE_WORKER_SAMPLE=1 cargo test -p \
                 keevoro-api gallery` and commit it."
            );
        }
    }
}

// ---- The real services ----

#[test]
fn a_plugins_storage_is_kept_in_a_file_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let state = FileState::new(dir.path(), "com.keevoro.publisher.cloudflare-gallery", "Family photos");
    assert!(state
        .path()
        .ends_with("plugin-state/com.keevoro.publisher.cloudflare-gallery/Family_photos.json"));
    assert!(state.load().unwrap().is_empty());
    let all: BTreeMap<String, Vec<u8>> = [
        ("worker".to_string(), b"keevoro-family-photos".to_vec()),
        ("raw".into(), vec![0, 255, 7]),
    ]
    .into();
    state.save(&all).unwrap();
    assert_eq!(state.load().unwrap(), all);
    std::fs::write(state.path(), "{ not json").unwrap();
    assert!(state.load().unwrap_err().contains("damaged"));
}

#[test]
fn a_gallerys_link_is_made_once_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let links = GalleryLinks::new(dir.path());
    let first = links.link_for("family-photos").unwrap();
    assert_eq!(first.len(), 22);
    assert_eq!(links.link_for("family-photos").unwrap(), first);
    assert_ne!(links.link_for("holiday-videos").unwrap(), first);
    assert_eq!(GalleryLinks::new(dir.path()).link_for("family-photos").unwrap(), first);
}

struct Memory(Mutex<BTreeMap<String, String>>);

impl crate::SecretStore for Memory {
    fn get(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

#[test]
fn a_plugins_key_is_kept_in_the_keychain_under_its_own_name() {
    let store = Memory(Mutex::default());
    let id = "com.keevoro.publisher.cloudflare-gallery";
    assert!(!has_plugin_key(&store, id, "token"));
    save_plugin_key(&store, id, "token", &format!(" {TOKEN}\n")).unwrap();
    assert!(has_plugin_key(&store, id, "token"));
    assert_eq!(
        store.0.lock().unwrap().keys().cloned().collect::<Vec<_>>(),
        ["plugin:com.keevoro.publisher.cloudflare-gallery:token"]
    );
    let secrets = KeychainSecrets::new(store, id);
    assert_eq!(secrets.get("token").map(|t| t.to_string()), Some(TOKEN.to_string()));
    assert!(secrets.get("password").is_none());
}

/// A tiny server on this computer that answers each connection with the
/// next answer given (an empty one means "say nothing"), and says what it
/// was asked.
///
/// It behaves as a careful server does, because Windows is strict about
/// it: closing a connection that still has unread bytes waiting makes
/// Windows send a reset in place of an orderly close, and the client then
/// sees "connection forcibly closed" before it has read the answer. So it
/// reads the whole request (the headers, then exactly as many bytes of
/// body as `content-length` says), writes the whole answer, closes its own
/// side for writing, and reads whatever else comes until the client has
/// closed too, before letting go.
fn serve(answers: Vec<Vec<u8>>) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    let (heard, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut asked = Vec::new();
            let mut chunk = [0u8; 4096];
            // The headers first.
            let end = loop {
                if let Some(at) = asked.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(at + 4);
                }
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break None,
                    Ok(n) => asked.extend_from_slice(&chunk[..n]),
                }
            };
            // Then the whole body the headers promise.
            if let Some(end) = end {
                let length = String::from_utf8_lossy(&asked[..end])
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.trim()
                            .eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while asked.len() < end + length {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => asked.extend_from_slice(&chunk[..n]),
                    }
                }
            }
            let _ = heard.send(String::from_utf8_lossy(&asked).into_owned());
            if answer.is_empty() {
                std::thread::sleep(Duration::from_secs(3));
            } else {
                let _ = stream.write_all(&answer);
                let _ = stream.flush();
            }
            // An orderly close: say nothing more, then wait for the client
            // to finish and close its side, reading anything it still sends.
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            while matches!(stream.read(&mut chunk), Ok(n) if n > 0) {}
        }
    });
    (address, hear)
}

fn request(url: &str) -> OutgoingRequest {
    OutgoingRequest {
        method: "POST",
        url: url.into(),
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("x-made-up".into(), "yes".into()),
        ],
        body: b"{\"a\":1}".to_vec(),
    }
}

#[test]
fn the_real_network_never_follows_a_redirect_and_keeps_to_its_limits() {
    // Each answer says how long it is and that the connection then closes,
    // so the client never waits for more or tries to use it again.
    let moved = b"HTTP/1.1 302 Found\r\nLocation: https://elsewhere.example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        .to_vec();
    let big = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: 2000\r\nConnection: close\r\n\r\n{}",
        "x".repeat(2000)
    )
    .into_bytes();
    let fine = b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\nX-Answer: here\r\nConnection: close\r\n\r\nok".to_vec();
    let (address, hear) = serve(vec![moved, big, fine, Vec::new()]);
    let net = HttpsNetwork;
    let wait = Duration::from_secs(5);
    let first = net.send(request(&address), wait, 1000).unwrap();
    assert_eq!(first.status, 302, "the redirect comes back as it is");
    assert!(first
        .headers
        .iter()
        .any(|(n, v)| n == "location" && v == "https://elsewhere.example.com/"));
    let asked = hear.recv().unwrap();
    assert!(asked.starts_with("POST / HTTP/1.1"), "{asked}");
    assert!(asked.contains("x-made-up: yes"), "{asked}");
    assert_eq!(net.send(request(&address), wait, 1000), Err(NetworkError::TooBig));
    let fine = net.send(request(&address), wait, 1000).unwrap();
    assert_eq!((fine.status, fine.body.as_slice()), (201, &b"ok"[..]));
    assert!(fine.headers.contains(&("x-answer".into(), "here".into())));
    assert_eq!(
        net.send(request(&address), Duration::from_millis(300), 1000),
        Err(NetworkError::TimedOut)
    );
    let closed = "http://127.0.0.1:9/";
    assert!(matches!(
        net.send(request(closed), wait, 1000),
        Err(NetworkError::Unreachable(_))
    ));
}
