//! The sandbox end to end, with the test plugin in `test-plugin/` and
//! fakes for everything the app would give it.
//!
//! Each test sets the plugin's `behaviour` setting and checks Keevoro's
//! answer: what was sent, what was refused and which limit stopped it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use keevoro_plugin_host::*;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The made-up key the person "typed in". It must never reach the plugin.
const SECRET: &str = "made-up-token-4f1c9a";

const WASM: &[u8] = include_bytes!("test-plugin.wasm");

fn manifest(interface: &str, kind: &str) -> String {
    format!(
        r#"
id = "com.example.test-publisher"
name = "Test gallery"
purpose = "Publishes a made-up gallery for testing."
version = "1.0.0"
interface = "{interface}"
kind = "{kind}"
{entry}
author = "Example Ltd"
licence = "MIT"

[needs]
hosts = ["api.example.com", "{{account}}.files.example.com"]
keys = [{{ name = "token", label = "Example API token" }}]

[settings]
behaviour = {{ label = "What to do", kind = "text", default = "publish" }}
account = {{ label = "Account", kind = "text", default = "family" }}
address = {{ label = "Address", kind = "text" }}
key = {{ label = "Key", kind = "text" }}
header = {{ label = "Header", kind = "text" }}
"#,
        entry = if kind == "pack" { "" } else { "entry = \"plugin.wasm\"" }
    )
}

/// A pack may need nothing, so its manifest has no `[needs]`.
fn pack_manifest() -> String {
    let full = manifest("publisher@1", "pack");
    let start = full.find("[needs]").unwrap();
    let end = full.find("[settings]").unwrap();
    format!("{}{}", &full[..start], &full[end..])
}

/// A packed plugin folder holding this code.
fn folder_with(code: &[u8], interface: &str, kind: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let text = if kind == "pack" {
        pack_manifest()
    } else {
        manifest(interface, kind)
    };
    std::fs::write(dir.path().join("plugin.toml"), text).unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), code).unwrap();
    keevoro_plugin::pack(dir.path()).unwrap();
    dir
}

/// Small limits, so the tests that overrun do so quickly.
fn test_limits() -> Limits {
    Limits {
        memory_bytes: 32 << 20,
        fuel: 200_000_000,
        call_time: Duration::from_secs(20),
        ..Limits::default()
    }
}

fn load(limits: Limits) -> (tempfile::TempDir, Plugin) {
    let dir = folder_with(WASM, "publisher@1", "component");
    let plugin = Sandbox::new(limits).unwrap().load(dir.path()).unwrap();
    (dir, plugin)
}

type Answer = Box<dyn Fn(&OutgoingRequest) -> Result<IncomingResponse, NetworkError> + Send + Sync>;

struct FakeNetwork {
    asked: Mutex<Vec<(OutgoingRequest, Duration, usize)>>,
    answer: Answer,
}

impl Network for FakeNetwork {
    fn send(
        &self,
        request: OutgoingRequest,
        timeout: Duration,
        most_bytes: usize,
    ) -> Result<IncomingResponse, NetworkError> {
        let answer = (self.answer)(&request);
        self.asked.lock().unwrap().push((request, timeout, most_bytes));
        answer
    }
}

struct FakeSecrets(BTreeMap<String, String>, Mutex<Vec<String>>);

impl Secrets for FakeSecrets {
    fn get(&self, name: &str) -> Option<Zeroizing<String>> {
        self.1.lock().unwrap().push(name.to_string());
        self.0.get(name).map(|v| Zeroizing::new(v.clone()))
    }
}

#[derive(Default)]
struct FakeState(Mutex<BTreeMap<String, Vec<u8>>>);

impl State for FakeState {
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, all: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        *self.0.lock().unwrap() = all.clone();
        Ok(())
    }
}

#[derive(Default)]
struct FakeLog(Mutex<Vec<(Level, String)>>);

impl Log for FakeLog {
    fn line(&self, level: Level, text: &str) {
        self.0.lock().unwrap().push((level, text.to_string()));
    }
}

#[derive(Default)]
struct FakeProgress {
    steps: Mutex<Vec<(u32, u32, String)>>,
    stop_after: Option<usize>,
}

impl Progress for FakeProgress {
    fn step(&self, done: u32, total: u32, words: &str) {
        self.steps.lock().unwrap().push((done, total, words.to_string()));
    }
    fn cancelled(&self) -> bool {
        self.stop_after.is_some_and(|n| self.steps.lock().unwrap().len() >= n)
    }
}

struct FakeTemplate(BTreeMap<String, Vec<u8>>, Mutex<Vec<String>>);

impl Template for FakeTemplate {
    fn files(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn read(&self, path: &str, _most_bytes: usize) -> Result<Vec<u8>, String> {
        self.1.lock().unwrap().push(path.to_string());
        self.0.get(path).cloned().ok_or_else(|| "not there".to_string())
    }
}

struct FakeSite;

impl Site for FakeSite {
    fn link(&self) -> String {
        "Q7cWm2Lx9pTzR4vNa8bKe3".into()
    }
    fn files(&self) -> Vec<String> {
        vec!["gallery.json".into(), "list/0.json".into()]
    }
    fn read(&self, path: &str, _most_bytes: usize) -> Result<Vec<u8>, String> {
        match path {
            "gallery.json" => Ok(b"{\"contract\":\"template@1\"}".to_vec()),
            "list/0.json" => Ok(b"{}".to_vec()),
            _ => Err("not there".into()),
        }
    }
    fn routes(&self) -> Vec<Route> {
        let stored = |key: &str| Stored {
            key: key.into(),
            size: 48_210,
            content_type: "image/webp".into(),
        };
        vec![
            Route {
                path: "previews/thumb/9f2c4be1a07d33e8.webp".into(),
                stored: stored("renditions/thumb/9f2c4be1a07d33e8.webp"),
                original: false,
                name: String::new(),
            },
            Route {
                path: "originals/9f2c4be1a07d33e8/IMG_0048.jpg".into(),
                stored: stored("originals/Holidays/IMG_0048.jpg"),
                original: true,
                name: "IMG_0048.jpg".into(),
            },
        ]
    }
}

/// The fakes, kept so a test can look at what each was asked.
struct World {
    network: Arc<FakeNetwork>,
    secrets: Arc<FakeSecrets>,
    state: Arc<FakeState>,
    log: Arc<FakeLog>,
    progress: Arc<FakeProgress>,
    template: Arc<FakeTemplate>,
}

impl World {
    fn new() -> World {
        World::answering(|_| {
            Ok(IncomingResponse {
                status: 200,
                ..IncomingResponse::default()
            })
        })
    }

    fn answering(
        answer: impl Fn(&OutgoingRequest) -> Result<IncomingResponse, NetworkError> + Send + Sync + 'static,
    ) -> World {
        World {
            network: Arc::new(FakeNetwork {
                asked: Mutex::default(),
                answer: Box::new(answer),
            }),
            secrets: Arc::new(FakeSecrets(
                [("token".to_string(), SECRET.to_string())].into(),
                Mutex::default(),
            )),
            state: Arc::default(),
            log: Arc::default(),
            progress: Arc::default(),
            template: Arc::new(FakeTemplate(
                [
                    ("index.html".to_string(), b"<!doctype html>".to_vec()),
                    ("css/site.css".to_string(), b"body{}".to_vec()),
                ]
                .into(),
                Mutex::default(),
            )),
        }
    }

    fn services(&self) -> Services {
        Services {
            network: self.network.clone(),
            secrets: self.secrets.clone(),
            state: self.state.clone(),
            log: self.log.clone(),
            progress: self.progress.clone(),
            template: self.template.clone(),
            site: Arc::new(FakeSite),
        }
    }

    fn asked(&self) -> Vec<OutgoingRequest> {
        self.network.asked.lock().unwrap().iter().map(|a| a.0.clone()).collect()
    }

    /// Everything the plugin or a person could read afterwards.
    fn everything_said(&self) -> String {
        let mut all = String::new();
        for (_, line) in self.log.0.lock().unwrap().iter() {
            all.push_str(line);
        }
        for (_, _, words) in self.progress.steps.lock().unwrap().iter() {
            all.push_str(words);
        }
        all
    }
}

fn picture(n: u32) -> Item {
    Item {
        preview: Stored {
            key: format!("previews/IMG_{n:04}.webp"),
            size: 48_210,
            content_type: "image/webp".into(),
        },
        original: Some(Stored {
            key: format!("originals/IMG_{n:04}.jpg"),
            size: 3_120_000,
            content_type: "image/jpeg".into(),
        }),
    }
}

fn job(behaviour: &str) -> Job {
    Job {
        gallery: "family-photos".into(),
        title: "Family photos".into(),
        settings: [("behaviour".to_string(), SettingValue::Text(behaviour.into()))].into(),
        shape: Shape::Guarded,
        audience: Audience::AnyoneWithLink,
        originals: false,
        backup: "family-backup".into(),
        items: vec![picture(48), picture(49)],
    }
}

fn with(behaviour: &str, settings: &[(&str, &str)]) -> Job {
    let mut job = job(behaviour);
    for (name, value) in settings {
        job.settings
            .insert(name.to_string(), SettingValue::Text(value.to_string()));
    }
    job
}

/// The plugin's own failure message, or a panic saying what came instead.
fn failure(result: Result<String, Error>) -> String {
    match result {
        Err(Error::Failed { message, .. }) => message.to_string(),
        other => panic!("expected the plugin to report a failure, got {other:?}"),
    }
}

fn limit(result: Result<String, Error>) -> Limit {
    match result {
        Err(Error::Limit { limit, .. }) => limit,
        other => panic!("expected a limit, got {other:?}"),
    }
}

#[test]
fn the_checked_in_test_plugin_is_the_one_its_source_makes() {
    // The same recipe as `cargo xtask test-plugin` (crates/xtask/src/
    // test_plugin.rs); keep the two in step.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hasher = blake3::Hasher::new();
    for path in [
        "test-plugin/Cargo.toml",
        "test-plugin/Cargo.lock",
        "test-plugin/src/lib.rs",
        "wit/publisher.wit",
    ] {
        let text: Vec<u8> = std::fs::read(root.join(path))
            .unwrap()
            .into_iter()
            .filter(|b| *b != b'\r')
            .collect();
        hasher.update(format!("{path}\n{}\n", text.len()).as_bytes());
        hasher.update(&text);
    }
    let record = std::fs::read_to_string(root.join("tests/test-plugin.toml")).unwrap();
    let field = |name: &str| {
        record
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{name} = \"")))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap()
            .to_string()
    };
    let rebuild = "The test plugin's source has changed since it was built. Run `cargo xtask test-plugin` and commit what it makes.";
    assert_eq!(field("source"), hasher.finalize().to_hex().to_string(), "{rebuild}");
    assert_eq!(field("wasm"), blake3::hash(WASM).to_hex().to_string(), "{rebuild}");
    assert!(WASM.len() < 100_000, "the test plugin should stay small");
}

#[test]
fn a_plugin_reads_what_was_made_for_its_site_and_originals_only_when_allowed() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let said = |behaviour: &str, originals: bool| {
        let mut job = job(behaviour);
        job.originals = originals;
        match plugin.publish(&job, &world.services()) {
            Err(Error::Failed { message, .. }) => message.to_string(),
            other => panic!("{other:?}"),
        }
    };
    let site = said("site", true);
    assert_eq!(
        site,
        "\"link=Q7cWm2Lx9pTzR4vNa8bKe3 files=gallery.json,list/0.json first=25 climb-refused=true\""
    );
    let with = said("routes", true);
    assert_eq!(
        with,
        "\"previews>renditions/thumb/9f2c4be1a07d33e8.webp:,originals>originals/Holidays/IMG_0048.jpg:IMG_0048.jpg\""
    );
    // Without downloads allowed the original's route is never handed over,
    // whatever the app put in the site.
    let without = said("routes", false);
    assert!(without.contains("renditions/thumb/"), "{without}");
    assert!(!without.contains("originals/"), "{without}");
}

/// A plugin built for publisher@1.0, before `site` was added, still loads
/// and publishes: 1.1 only added to what Keevoro gives.
#[test]
fn a_plugin_built_for_version_1_0_still_runs() {
    let old = include_bytes!("test-plugin-1.0.wasm");
    let dir = folder_with(old, "publisher@1", "component");
    let plugin = Sandbox::new(test_limits()).unwrap().load(dir.path()).unwrap();
    let world = World::new();
    let address = plugin.publish(&job("publish"), &world.services()).unwrap();
    assert_eq!(address, "https://family-photos.galleries.example.com/");
}

/// The Plain template that comes with Keevoro, opened as a pack and handed
/// to a publisher as its template: what the gallery will do for real.
#[test]
fn a_publisher_reads_a_real_template_pack() {
    let (_dir, plugin) = load(test_limits());
    let plain = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/templates/plain");
    let pack = Arc::new(keevoro_plugin::Pack::open(&plain).unwrap());
    let world = World::new();
    let mut services = world.services();
    services.template = pack.clone();
    plugin.publish(&job("publish"), &services).unwrap();
    // The test plugin reads index.html and nothing else when it publishes.
    let page = String::from_utf8(pack.read("index.html").unwrap()).unwrap();
    assert!(page.starts_with("<!doctype html>"), "{page}");
}

#[test]
fn a_plugin_publishes_with_two_requests_and_keevoro_attaches_the_key() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let address = plugin.publish(&job("publish"), &world.services()).unwrap();
    assert_eq!(address, "https://family-photos.galleries.example.com/");

    let asked = world.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].method, "PUT");
    assert_eq!(asked[0].url, "https://api.example.com/galleries/family-photos");
    assert_eq!(
        asked[0].headers,
        [
            ("content-type".to_string(), "text/plain".to_string()),
            ("authorization".to_string(), format!("Bearer {SECRET}")),
        ]
    );
    assert!(String::from_utf8_lossy(&asked[0].body).starts_with("2 items, page 15 bytes"));
    // The second host is the manifest's pattern, filled from a setting.
    assert_eq!(asked[1].url, "https://family.files.example.com/family-photos");
    assert!(asked[1].headers.is_empty());
    // Each request was given its time and size limits.
    let (_, timeout, most) = world.network.asked.lock().unwrap()[0].clone();
    assert!(timeout <= Duration::from_secs(20));
    assert_eq!(most, Limits::default().response_bytes);

    let steps = world.progress.steps.lock().unwrap().clone();
    assert_eq!(steps.first().unwrap().0, 0);
    assert_eq!(steps.last().unwrap(), &(2, 2, "Done".to_string()));
    let log = world.log.0.lock().unwrap().clone();
    assert_eq!(log.len(), 1);
    assert!(log[0].1.starts_with("Published at "), "{log:?}");
    assert_eq!(world.template.1.lock().unwrap().clone(), ["index.html"]);

    // What it kept is there for the next call, and only through state.
    assert_eq!(
        plugin.status(&job("publish"), &world.services()).unwrap().as_deref(),
        Some("https://family-photos.galleries.example.com/")
    );
    plugin.unpublish(&job("publish"), &world.services()).unwrap();
    assert_eq!(plugin.status(&job("publish"), &world.services()).unwrap(), None);
    assert!(!world.everything_said().contains(SECRET));
}

#[test]
fn a_host_the_manifest_does_not_list_is_never_reached() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let said = failure(plugin.publish(&job("undeclared-host"), &world.services()));
    assert!(
        said.contains("refused: ") && said.contains("isn't one of the hosts"),
        "{said}"
    );
    assert!(world.asked().is_empty());
}

#[test]
fn a_key_the_manifest_does_not_name_is_never_fetched_or_sent() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let said = failure(plugin.publish(&job("undeclared-key"), &world.services()));
    assert!(said.contains("didn't say it needs a key called"), "{said}");
    assert!(world.asked().is_empty());
    assert!(world.secrets.1.lock().unwrap().is_empty(), "the keychain wasn't asked");
}

#[test]
fn a_key_not_given_yet_is_refused_and_the_plugin_can_tell() {
    let (_dir, plugin) = load(test_limits());
    let mut world = World::new();
    world.secrets = Arc::new(FakeSecrets(BTreeMap::new(), Mutex::default()));
    match plugin.publish(&job("publish"), &world.services()) {
        Err(Error::Failed { kind, message, .. }) => {
            assert_eq!(kind, FailureKind::KeyRefused);
            assert!(message.to_string().contains("There is no token."));
        }
        other => panic!("{other:?}"),
    }
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://api.example.com/"), ("key", "token")]),
        &world.services(),
    ));
    assert!(said.contains("hasn't been given to Keevoro yet"), "{said}");
    assert!(world.asked().is_empty());
}

#[test]
fn every_address_but_a_listed_https_host_is_refused() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    for (address, why) in [
        ("http://api.example.com/", "secure"),
        ("https://192.0.2.1/", "IP numbers"),
        ("https://[2001:db8::1]/", "IP numbers"),
        ("https://user@api.example.com/", "user name"),
        ("https://api.example.com:8443/", "port"),
        ("https://api.example.com.evil.example.net/", "isn't one of the hosts"),
        ("https://other.files.example.com/", "isn't one of the hosts"),
    ] {
        let said = failure(plugin.publish(&with("fetch", &[("address", address)]), &world.services()));
        assert!(said.contains(why), "{address}: {said}");
    }
    assert!(world.asked().is_empty());
    // The pattern is filled from the setting, and only that name passes.
    plugin
        .publish(
            &with("fetch", &[("address", "https://family.files.example.com/x")]),
            &world.services(),
        )
        .unwrap();
    // An empty setting gives no host at all.
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://.files.example.com/"), ("account", "")]),
        &world.services(),
    ));
    assert!(said.contains("refused"), "{said}");
    assert_eq!(world.asked().len(), 1);
}

#[test]
fn headers_that_could_smuggle_a_second_request_or_overrule_keevoro_are_refused() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    for (header, why) in [
        ("x-note:a\r\nhost: elsewhere.example.net", "control characters"),
        ("host:elsewhere.example.net", "Keevoro sets it"),
        ("content-length:1", "Keevoro sets it"),
        ("proxy-authorization:x", "Keevoro sets it"),
        ("bad name:x", "isn't a header name"),
    ] {
        let said = failure(plugin.publish(
            &with("fetch", &[("address", "https://api.example.com/"), ("header", header)]),
            &world.services(),
        ));
        assert!(said.contains(why), "{header}: {said}");
    }
    // The key's header cannot be set by the plugin as well.
    let said = failure(plugin.publish(
        &with(
            "fetch",
            &[
                ("address", "https://api.example.com/"),
                ("header", "authorization:Bearer mine"),
                ("key", "token"),
            ],
        ),
        &world.services(),
    ));
    assert!(said.contains("already has"), "{said}");
    assert!(world.asked().is_empty());
}

#[test]
fn a_request_or_an_answer_too_big_is_refused() {
    let limits = Limits {
        request_bytes: 1000,
        response_bytes: 1000,
        ..test_limits()
    };
    let (_dir, plugin) = load(limits);
    let world = World::new();
    let big = format!("x-big:{}", "a".repeat(2000));
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://api.example.com/"), ("header", &big)]),
        &world.services(),
    ));
    assert!(said.contains("bigger than"), "{said}");
    assert!(world.asked().is_empty());

    let world = World::answering(|_| {
        Ok(IncomingResponse {
            status: 200,
            headers: Vec::new(),
            body: vec![0; 2000],
        })
    });
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://api.example.com/")]),
        &world.services(),
    ));
    assert!(said.contains("answer was bigger"), "{said}");
    let world = World::answering(|_| Err(NetworkError::TooBig));
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://api.example.com/")]),
        &world.services(),
    ));
    assert!(said.contains("answer was bigger"), "{said}");
}

#[test]
fn nothing_the_plugin_can_read_back_holds_the_key() {
    let (_dir, plugin) = load(test_limits());
    // A service that repeats the request's headers back, as some do.
    let world = World::answering(|request| {
        let echoed: String = request.headers.iter().map(|(n, v)| format!("{n}: {v}\n")).collect();
        Ok(IncomingResponse {
            status: 200,
            headers: vec![("X-Echo".to_string(), echoed.clone())],
            body: echoed.into_bytes(),
        })
    });
    let said = failure(plugin.publish(&job("echo"), &world.services()));
    assert!(!said.contains(SECRET), "{said}");
    assert!(said.contains("[hidden]"), "{said}");
    assert!(!world.everything_said().contains(SECRET));
    assert!(world.everything_said().contains("[hidden]"));
    // It did go out, after leaving the sandbox.
    assert!(world.asked()[0].headers.iter().any(|(_, v)| v.contains(SECRET)));

    // Nor an error from the network that happens to quote it.
    let world = World::answering(|_| {
        Err(NetworkError::Unreachable(format!(
            "refused Bearer {SECRET} at the door"
        )))
    });
    let said = failure(plugin.publish(
        &with("fetch", &[("address", "https://api.example.com/"), ("key", "token")]),
        &world.services(),
    ));
    assert!(
        said.contains("unreachable") && said.contains("[hidden]") && !said.contains(SECRET),
        "{said}"
    );
}

#[test]
fn a_redirect_is_handed_back_and_the_next_address_is_checked_again() {
    let (_dir, plugin) = load(test_limits());
    let to = |location: &'static str| {
        World::answering(move |request| {
            Ok(if request.url.ends_with("/moved") {
                IncomingResponse {
                    status: 302,
                    headers: vec![("location".to_string(), location.to_string())],
                    body: Vec::new(),
                }
            } else {
                IncomingResponse {
                    status: 200,
                    ..IncomingResponse::default()
                }
            })
        })
    };
    let world = to("https://elsewhere.example.net/");
    let said = failure(plugin.publish(&job("redirect"), &world.services()));
    assert!(said.contains("isn't one of the hosts"), "{said}");
    assert_eq!(world.asked().len(), 1, "only the first request was made");

    let world = to("https://api.example.com/new-place");
    let answered = plugin.publish(&job("redirect"), &world.services()).unwrap();
    assert_eq!(answered, "https://answered.example.com/200");
    assert_eq!(world.asked()[1].url, "https://api.example.com/new-place");
}

#[test]
fn a_job_may_make_only_so_many_requests() {
    let (_dir, plugin) = load(Limits {
        requests: 5,
        ..test_limits()
    });
    let world = World::new();
    let said = failure(plugin.publish(&job("many-requests"), &world.services()));
    assert!(
        said.starts_with("\"5: refused: This plugin has made 5 requests"),
        "{said}"
    );
    assert_eq!(world.asked().len(), 5);
    // The count is per call: the next call starts again.
    let said = failure(plugin.publish(&job("many-requests"), &world.services()));
    assert!(said.starts_with("\"5: "), "{said}");
}

#[test]
fn an_endless_loop_is_stopped_by_its_work_limit() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    assert_eq!(limit(plugin.publish(&job("loop"), &world.services())), Limit::Work);
}

#[test]
fn an_endless_loop_is_stopped_by_the_clock_when_work_allows_more() {
    let (_dir, plugin) = load(Limits {
        fuel: u64::MAX,
        call_time: Duration::from_millis(300),
        ..test_limits()
    });
    let world = World::new();
    let started = Instant::now();
    assert!(matches!(
        limit(plugin.publish(&job("loop"), &world.services())),
        Limit::Time { .. }
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn time_spent_waiting_on_keevoro_counts_towards_the_limit() {
    let (_dir, plugin) = load(Limits {
        fuel: u64::MAX,
        call_time: Duration::from_millis(400),
        ..test_limits()
    });
    // A slow service: the plugin spends nearly all its time in Keevoro.
    let world = World::answering(|_| {
        std::thread::sleep(Duration::from_millis(50));
        Err(NetworkError::TimedOut)
    });
    let started = Instant::now();
    assert!(matches!(
        limit(plugin.publish(&job("keep-asking"), &world.services())),
        Limit::Time { .. }
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
    // No request was given more time than the call had left.
    for (_, timeout, _) in world.network.asked.lock().unwrap().iter() {
        assert!(*timeout <= Duration::from_millis(400));
    }
}

#[test]
fn memory_without_end_is_stopped_by_its_limit() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    assert_eq!(
        limit(plugin.publish(&job("allocate"), &world.services())),
        Limit::Memory { most_bytes: 32 << 20 }
    );
}

#[test]
fn a_crash_is_reported_and_the_next_call_starts_clean() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let e = plugin.publish(&job("trap"), &world.services()).unwrap_err();
    assert!(matches!(e, Error::Crashed { .. }), "{e:?}");
    assert_eq!(
        e.to_string(),
        "\"Test gallery\" went wrong and was stopped. It has been closed, and nothing else was affected."
    );
    // A new instance for every call: nothing broken carries over.
    plugin.publish(&job("publish"), &world.services()).unwrap();
}

#[test]
fn answers_keevoro_cannot_use_are_named_not_passed_on() {
    // Room for the plugin to make its 10 MB address.
    let (_dir, plugin) = load(Limits {
        memory_bytes: 128 << 20,
        ..test_limits()
    });
    let world = World::new();
    match plugin.publish(&job("huge"), &world.services()) {
        Err(Error::Nonsense { what, .. }) => assert!(what.contains("too long")),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        plugin.publish(&job("not-https"), &world.services()),
        Err(Error::Nonsense { .. })
    ));
    // A failure message of any length is cut short before it is shown.
    let said = failure(plugin.publish(&job("huge-failure"), &world.services()));
    assert!(said.len() < 600, "{}", said.len());
    assert!(said.ends_with("...\""));
}

#[test]
fn a_template_is_read_only_inside_itself() {
    let (_dir, plugin) = load(test_limits());
    let world = World::new();
    let said = failure(plugin.publish(&job("climb"), &world.services()));
    assert!(
        said.contains("refused: ") && said.contains("isn't a path inside the template"),
        "{said}"
    );
    assert!(world.template.1.lock().unwrap().is_empty(), "nothing was read");
    let said = failure(plugin.publish(&job("template-files"), &world.services()));
    assert_eq!(said, "\"css/site.css,index.html\"");
}

#[test]
fn a_template_file_too_big_is_refused() {
    let (_dir, plugin) = load(Limits {
        template_file_bytes: 4,
        ..test_limits()
    });
    let world = World::new();
    match plugin.publish(&job("publish"), &world.services()) {
        Err(Error::Failed { message, .. }) => assert!(message.to_string().contains("bigger than"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_plugins_own_storage_is_capped_in_keys_and_size() {
    let (_dir, plugin) = load(Limits {
        state_keys: 3,
        ..test_limits()
    });
    let world = World::new();
    let said = failure(plugin.publish(&job("state"), &world.services()));
    assert!(
        said.starts_with("\"3 kept, first was 100 bytes, deleted true: "),
        "{said}"
    );
    assert!(said.contains("already holds 3 things"), "{said}");
    assert_eq!(world.state.0.lock().unwrap().len(), 2, "key-0 was deleted");

    let (_dir, plugin) = load(Limits {
        state_bytes: 250,
        ..test_limits()
    });
    let world = World::new();
    let said = failure(plugin.publish(&job("state"), &world.services()));
    assert!(said.starts_with("\"2 kept"), "{said}");
    assert!(said.contains("most it may hold"), "{said}");
}

#[test]
fn log_lines_are_cleaned_cut_short_and_counted() {
    let (_dir, plugin) = load(Limits {
        log_lines: 10,
        ..test_limits()
    });
    let world = World::new();
    plugin.publish(&job("log"), &world.services()).unwrap();
    let log = world.log.0.lock().unwrap().clone();
    assert_eq!(log.len(), 11);
    let (level, first) = &log[0];
    assert_eq!(*level, Level::Error);
    assert_eq!(first.chars().count(), 503);
    assert!(!first.chars().any(char::is_control));
    assert_eq!(
        log[10].1,
        "The plugin wrote more lines than Keevoro keeps, so the rest were left out."
    );
}

#[test]
fn a_plugin_hears_when_the_person_stops_it_and_can_send_nothing_more() {
    let (_dir, plugin) = load(test_limits());
    let mut world = World::new();
    world.progress = Arc::new(FakeProgress {
        steps: Mutex::default(),
        stop_after: Some(3),
    });
    let said = failure(plugin.publish(&job("cancel"), &world.services()));
    assert_eq!(said, "\"stopped after 3, then cancelled\"");
    assert!(world.asked().is_empty());
}

#[test]
fn random_bytes_are_random_and_given_a_little_at_a_time() {
    let (_dir, plugin) = load(test_limits());
    let said = failure(plugin.publish(&job("random"), &World::new().services()));
    assert_eq!(said, "\"16 16 true 4096\"");
}

#[test]
fn only_a_component_for_an_interface_keevoro_runs_is_loaded() {
    let sandbox = Sandbox::new(test_limits()).unwrap();
    let pack = folder_with(WASM, "publisher@1", "pack");
    let e = sandbox.load(pack.path()).unwrap_err();
    assert!(matches!(e, Error::NotAComponent { .. }), "{e:?}");
    assert!(e.to_string().contains("a pack of data"), "{e}");

    let native = folder_with(WASM, "publisher@1", "native");
    assert!(matches!(sandbox.load(native.path()), Err(Error::NotAComponent { .. })));

    let other = folder_with(WASM, "destination@1", "component");
    let e = sandbox.load(other.path()).unwrap_err();
    assert_eq!(
        e.to_string(),
        "\"Test gallery\" was made for \"destination@1\", which this version of Keevoro doesn't run. It runs publisher@1. An update to Keevoro or to the plugin may fix this."
    );
    let later = folder_with(WASM, "publisher@2", "component");
    assert!(matches!(
        sandbox.load(later.path()),
        Err(Error::UnsupportedInterface { .. })
    ));
}

#[test]
fn a_package_that_fails_its_check_is_never_compiled() {
    let sandbox = Sandbox::new(test_limits()).unwrap();
    let dir = folder_with(WASM, "publisher@1", "component");
    let mut changed = WASM.to_vec();
    changed[100] ^= 1;
    std::fs::write(dir.path().join("plugin.wasm"), changed).unwrap();
    let e = sandbox.load(dir.path()).unwrap_err();
    assert!(
        matches!(e, Error::Package(keevoro_plugin::Error::ChangedFile(_))),
        "{e:?}"
    );

    let unpacked = tempfile::tempdir().unwrap();
    std::fs::write(
        unpacked.path().join("plugin.toml"),
        manifest("publisher@1", "component"),
    )
    .unwrap();
    std::fs::write(unpacked.path().join("plugin.wasm"), WASM).unwrap();
    assert!(matches!(
        sandbox.load(unpacked.path()),
        Err(Error::Package(keevoro_plugin::Error::NotPacked))
    ));
}

/// The smallest WebAssembly files that are not a publisher.
const CORE_MODULE: &str = "(module)";
const EMPTY_COMPONENT: &str = "(component)";
/// Asks for a WASI file system, which Keevoro never gives.
const ASKS_FOR_FILES: &str = r#"
(component
  (import "wasi:filesystem/preopens@0.2.0" (instance
    (export "get-directories" (func))
  ))
)
"#;

#[test]
fn code_that_isnt_a_publisher_or_asks_for_more_is_refused_before_it_runs() {
    let sandbox = Sandbox::new(test_limits()).unwrap();
    let said = |code: &[u8]| {
        let dir = folder_with(code, "publisher@1", "component");
        match sandbox.load(dir.path()) {
            Err(e @ Error::CannotStart { .. }) => e.to_string(),
            other => panic!("{other:?}"),
        }
    };
    assert!(said(b"not wasm at all").contains("isn't a WebAssembly component"));
    let wat = |text: &str| wat::parse_str(text).unwrap();
    assert!(said(&wat(CORE_MODULE)).contains("isn't a WebAssembly component"));
    let files = said(&wat(ASKS_FOR_FILES));
    assert!(
        files.contains("asks for something Keevoro doesn't give plugins"),
        "{files}"
    );
    assert!(files.contains("wasi:filesystem"), "{files}");
    let empty = said(&wat(EMPTY_COMPONENT));
    assert!(empty.contains("doesn't do what a publisher@1 plugin must"), "{empty}");
}

#[test]
fn code_too_big_or_built_from_too_many_parts_is_refused() {
    let small = Sandbox::new(Limits {
        component_bytes: 1000,
        ..test_limits()
    })
    .unwrap();
    let dir = folder_with(WASM, "publisher@1", "component");
    let e = small.load(dir.path()).unwrap_err();
    assert!(e.to_string().contains("bigger than"), "{e}");

    let (_dir, plugin) = load(Limits {
        instances: 1,
        ..test_limits()
    });
    assert_eq!(
        limit(plugin.publish(&job("publish"), &World::new().services())),
        Limit::Parts
    );
}

struct BrokenState;

impl State for BrokenState {
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Err("Keevoro couldn't read this plugin's storage.".into())
    }
    fn save(&self, _all: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        Err("Keevoro couldn't save this plugin's storage.".into())
    }
}

struct UnsavableState;

impl State for UnsavableState {
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Ok(BTreeMap::new())
    }
    fn save(&self, _all: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        Err("Keevoro couldn't save this plugin's storage.".into())
    }
}

#[test]
fn storage_that_cannot_be_read_or_saved_is_said_so_to_the_plugin() {
    let (_dir, plugin) = load(test_limits());
    let mut services = World::new().services();
    services.state = Arc::new(BrokenState);
    let said = failure(plugin.publish(&job("state"), &services));
    assert_eq!(
        said,
        "\"0 kept, first was 0 bytes, deleted true: Keevoro couldn't read this plugin's storage.\""
    );
    services.state = Arc::new(UnsavableState);
    let said = failure(plugin.publish(&job("state"), &services));
    // What could not be saved is not kept either.
    assert_eq!(
        said,
        "\"0 kept, first was 0 bytes, deleted true: Keevoro couldn't save this plugin's storage.\""
    );
}
