//! Keevoro's Cloudflare gallery publisher.
//!
//! It puts a small Worker in front of a backup that is already in R2. The
//! bucket stays private: the Worker is given it directly (a "binding") and
//! hands over only the pictures the person chose, at an address on their
//! own `workers.dev` name with a long random part Keevoro made. The
//! gallery's pages, styles and lists go up as Workers static assets, which
//! Cloudflare serves without running the Worker, and never into the
//! backup's bucket.
//!
//! What it makes in the person's Cloudflare account, call by call, and
//! what each needs from their API token, is in
//! `docs/gallery-cloudflare.md`. Taking a gallery down deletes the one
//! Worker it made and nothing else; the backup is never touched.
//!
//! What it keeps in Keevoro's `state` for this backup: the Worker's name,
//! the `workers.dev` name, the address it gave, and the random key the
//! Worker signs visitors' cookies with.

// The bindings are generated; their long argument lists are the WIT's.
#![allow(clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../../crates/keevoro-plugin-host/wit",
    world: "publisher",
});

mod api;
mod files;
mod headers;

use api::{expect, fail, send, Call, API};
use files::{Asset, Multipart, Route};
use keevoro::publisher::http::Method;
use keevoro::publisher::types::{Audience, FailureKind, SettingValue, Shape};
use keevoro::publisher::{progress, random, secrets, site, state, template};
use serde_json::{json, Value};

/// The Worker itself, kept readable in `worker/` and built in here.
const WORKER: &str = include_str!("../worker/gallery.js");
const SIGN_IN: &str = include_str!("../worker/signin.js");

/// The Workers runtime the Worker is written for.
const COMPATIBILITY_DATE: &str = "2026-06-01";

/// Every Worker this plugin makes is called this, then the gallery's name.
const PREFIX: &str = "keevoro-";

/// Cloudflare's names for the token permissions each call needs.
const WORKERS: &str = "Account: Workers Scripts: Edit";
const R2_READ: &str = "Account: Workers R2 Storage: Read";

/// How big one upload of files may get before it is split. Keevoro sends at
/// most 16 MB at once, and base64 makes files a third bigger.
const MOST_UPLOAD_BYTES: usize = 10 << 20;

/// Steps, for the person to see.
const STEPS: u32 = 6;

struct Gallery;

export!(Gallery);

fn setting(job: &Job, name: &str) -> String {
    job.settings
        .iter()
        .find(|s| s.name == name)
        .map(|s| match &s.value {
            SettingValue::Text(t) | SettingValue::Choice(t) => t.trim().to_string(),
            SettingValue::Switch(on) => on.to_string(),
        })
        .unwrap_or_default()
}

/// The account ID, checked: Cloudflare's are 32 hexadecimal characters.
fn account(job: &Job) -> Result<String, Failure> {
    let id = setting(job, "account").to_ascii_lowercase();
    if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(id)
    } else if id.is_empty() {
        Err(fail(
            FailureKind::ServiceRefused,
            "Keevoro needs your Cloudflare account ID. It is on your account's home page in the Cloudflare dashboard.",
        ))
    } else {
        Err(fail(
            FailureKind::ServiceRefused,
            "That isn't a Cloudflare account ID. It is 32 letters and numbers, shown on your account's home page in the \
             Cloudflare dashboard.",
        ))
    }
}

/// The Worker's name: the gallery's own, which is already lowercase
/// letters, digits and hyphens, kept to one part of a web address.
fn worker_name(job: &Job) -> String {
    let mut name = format!("{PREFIX}{}", job.gallery);
    name.truncate(63);
    name.trim_end_matches('-').to_string()
}

fn kept(name: &str) -> Option<String> {
    state::get(name).and_then(|v| String::from_utf8(v).ok())
}

fn keep(name: &str, value: &str) -> Result<(), Failure> {
    state::set(name, value.as_bytes()).map_err(|why| {
        fail(
            FailureKind::PluginFault,
            format!("Keevoro couldn't keep a note of the gallery: {why}"),
        )
    })
}

fn stopped() -> Result<(), Failure> {
    if progress::cancelled() {
        return Err(fail(
            FailureKind::PluginFault,
            "Stopped, as you asked. Nothing more was changed.",
        ));
    }
    Ok(())
}

fn jurisdiction(job: &Job) -> Option<&'static str> {
    (setting(job, "jurisdiction") == "European Union").then_some("eu")
}

/// What this version does not do yet, said plainly.
fn supported(job: &Job) -> Result<(), Failure> {
    match job.shape {
        Shape::Guarded => {}
        Shape::PublicCopy => {
            return Err(fail(
                FailureKind::PluginFault,
                "A second, public bucket of your chosen previews isn't something this version of the Cloudflare \
                 gallery can make yet; it is coming. A Worker in front of your private bucket works now.",
            ))
        }
        Shape::PublicBackup => {
            return Err(fail(
                FailureKind::PluginFault,
                "Making the backup's own bucket public isn't something this version of the Cloudflare gallery can do \
                 yet; it is coming. A Worker in front of your private bucket works now.",
            ))
        }
    }
    match &job.audience {
        Audience::AnyoneWithLink => Ok(()),
        Audience::SharedPassword(scrambled) if scrambled.starts_with("pbkdf2-sha256$") => Ok(()),
        Audience::SharedPassword(_) => Err(fail(
            FailureKind::PluginFault,
            "The gallery's password wasn't given in a form this version understands. Set the password again.",
        )),
        Audience::NamedPeople(_) => Err(fail(
            FailureKind::PluginFault,
            "Letting only named people in, each proving their email address, isn't something this version of the \
             Cloudflare gallery can do yet; it is coming. A shared password works now.",
        )),
    }
}

/// The account's `workers.dev` name: the one it has, or a new one.
fn subdomain(account: &str, job: &Job) -> Result<String, Failure> {
    let url = format!("{API}/accounts/{account}/workers/subdomain");
    let answer = send(Call::new(
        Method::Get,
        url.clone(),
        "look up your workers.dev name",
        WORKERS,
    ))?;
    if answer.ok() {
        if let Some(name) = answer.result().get("subdomain").and_then(Value::as_str) {
            return Ok(name.to_string());
        }
    }
    // Cloudflare says "not found" when an account has never had one.
    if answer.status != 404 && !answer.codes().contains(&10007) {
        return Err(api::explain(&answer, "look up your workers.dev name", WORKERS));
    }
    let asked = setting(job, "name").to_ascii_lowercase();
    let name = if asked.is_empty() {
        let bytes = random::bytes(8);
        let letters: String = bytes
            .iter()
            .map(|b| char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[usize::from(*b) % 36]))
            .collect();
        format!("gallery-{letters}")
    } else {
        asked
    };
    let fits = !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if !fits {
        return Err(fail(
            FailureKind::ServiceRefused,
            "A workers.dev name can only have lowercase letters, numbers and hyphens, and can't start or end with a \
             hyphen.",
        ));
    }
    let made = expect(
        Call::new(Method::Put, url, "give your account a workers.dev name", WORKERS)
            .json(&json!({ "subdomain": name })),
    )?;
    keep("made-subdomain", &name)?;
    Ok(made
        .result()
        .get("subdomain")
        .and_then(Value::as_str)
        .unwrap_or(&name)
        .to_string())
}

fn check_bucket(account: &str, job: &Job) -> Result<(), Failure> {
    let mut call = Call::new(
        Method::Get,
        format!("{API}/accounts/{account}/r2/buckets/{}", job.backup),
        "find your backup's bucket",
        R2_READ,
    );
    if let Some(place) = jurisdiction(job) {
        call.headers.push(("cf-r2-jurisdiction".into(), place.into()));
    }
    let answer = send(call)?;
    if answer.ok() {
        return Ok(());
    }
    if answer.status == 404 || answer.codes().contains(&10006) {
        return Err(fail(
            FailureKind::ServiceRefused,
            format!(
                "Cloudflare has no bucket called \"{}\" in this account. A gallery shows a backup that is already in \
                 R2, so check the account ID, and where the bucket keeps its data.",
                job.backup
            ),
        ));
    }
    Err(api::explain(&answer, "find your backup's bucket", R2_READ))
}

/// Everything that goes up as static assets, and how many route files.
fn assets(link: &str) -> Result<(usize, Vec<Asset>), Failure> {
    let mut out = Vec::new();
    for path in template::files() {
        let bytes = template::read(&path).map_err(|why| fail(FailureKind::PluginFault, why))?;
        out.push(Asset::new(format!("/{link}/{path}"), bytes));
    }
    for path in site::files() {
        let bytes = site::read(&path).map_err(|why| fail(FailureKind::PluginFault, why))?;
        out.retain(|a| a.path != format!("/{link}/{path}"));
        out.push(Asset::new(format!("/{link}/{path}"), bytes));
    }
    let routes: Vec<Route> = site::routes()
        .into_iter()
        .map(|r| Route {
            path: r.path,
            key: r.stored.key,
            content_type: r.stored.content_type,
            size: r.stored.size,
            name: if r.original { r.name } else { String::new() },
        })
        .collect();
    let (shards, route_files) = files::route_files(&routes);
    out.extend(route_files);
    Ok((shards, out))
}

fn boundary() -> String {
    random::bytes(16).iter().map(|b| format!("{b:02x}")).collect()
}

/// Uploads the static assets Cloudflare does not have yet and gives back
/// the token that attaches them to the Worker.
fn upload(account: &str, name: &str, assets: &[Asset]) -> Result<String, Failure> {
    let mut manifest = serde_json::Map::new();
    for a in assets {
        manifest.insert(a.path.clone(), json!({ "hash": a.hash, "size": a.bytes.len() }));
    }
    let session = expect(
        Call::new(
            Method::Post,
            format!("{API}/accounts/{account}/workers/scripts/{name}/assets-upload-session"),
            "start uploading the gallery's pages",
            WORKERS,
        )
        .json(&json!({ "manifest": manifest })),
    )?;
    let mut token = session
        .result()
        .get("jwt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let buckets: Vec<Vec<String>> = session
        .result()
        .get("buckets")
        .and_then(|b| serde_json::from_value(b.clone()).ok())
        .unwrap_or_default();
    let mut sent = 0;
    for bucket in &buckets {
        let mut parts = Multipart::new(boundary());
        let mut batches = Vec::new();
        for hash in bucket {
            let Some(asset) = assets.iter().find(|a| &a.hash == hash) else {
                continue;
            };
            let coded = files::base64(&asset.bytes);
            if parts.len() > 0 && parts.len() + coded.len() > MOST_UPLOAD_BYTES {
                batches.push(std::mem::replace(&mut parts, Multipart::new(boundary())));
            }
            parts.part(hash, Some(hash), &asset.content_type, coded.as_bytes());
        }
        batches.push(parts);
        for batch in batches {
            stopped()?;
            let (kind, body) = batch.finish();
            let mut call = Call::new(
                Method::Post,
                format!("{API}/accounts/{account}/workers/assets/upload?base64=true"),
                "upload the gallery's pages",
                WORKERS,
            )
            .body(kind, body);
            call.upload_token = Some(token.clone());
            let answer = expect(call)?;
            if let Some(next) = answer.result().get("jwt").and_then(Value::as_str) {
                token = next.to_string();
            }
            sent += 1;
            progress::step(3, STEPS, &format!("Uploading the gallery's pages ({sent} sent)"));
        }
    }
    if token.is_empty() {
        return Err(fail(
            FailureKind::ServiceRefused,
            "Cloudflare took the gallery's pages but gave back nothing to attach them with. Please try again.",
        ));
    }
    Ok(token)
}

/// The cookie key, made once and kept, so republishing does not sign
/// visitors out. A new password does: the Worker mixes it in.
fn cookie_key() -> Result<String, Failure> {
    if let Some(key) = kept("cookie-key") {
        return Ok(key);
    }
    let key = files::base64_url(&random::bytes(32));
    keep("cookie-key", &key)?;
    Ok(key)
}

/// The Worker's settings, as Cloudflare is given them with its code.
fn metadata(job: &Job, link: &str, shards: usize, token: &str) -> Result<Value, Failure> {
    let password = match &job.audience {
        Audience::SharedPassword(scrambled) => Some(scrambled.clone()),
        _ => None,
    };
    let mut bucket = json!({ "type": "r2_bucket", "name": "BACKUP", "bucket_name": job.backup });
    if let Some(place) = jurisdiction(job) {
        bucket["jurisdiction"] = json!(place);
    }
    let gallery = json!({ "link": link, "shards": shards, "password": password.is_some() });
    let mut bindings = vec![
        json!({ "type": "assets", "name": "ASSETS" }),
        bucket,
        json!({ "type": "plain_text", "name": "GALLERY", "text": gallery.to_string() }),
    ];
    // With a password nothing is served before the Worker has checked it.
    // Without one, pages and lists are served as assets, which Cloudflare
    // does not count as Worker requests; only pictures, and anything under
    // `/_keevoro/`, go through the Worker.
    let first = match &password {
        Some(scrambled) => {
            bindings.push(json!({ "type": "secret_text", "name": "PASSWORD", "text": scrambled }));
            bindings.push(json!({ "type": "secret_text", "name": "COOKIE_KEY", "text": cookie_key()? }));
            json!(true)
        }
        None => json!([
            format!("/{link}/previews/*"),
            format!("/{link}/originals/*"),
            "/_keevoro/*",
        ]),
    };
    Ok(json!({
        "main_module": "gallery.js",
        "compatibility_date": COMPATIBILITY_DATE,
        "bindings": bindings,
        "assets": {
            "jwt": token,
            "config": {
                "html_handling": "auto-trailing-slash",
                "not_found_handling": "none",
                "run_worker_first": first,
                "_headers": headers::rules(),
            },
        },
        // No logs of visitors, kept or sent anywhere.
        "observability": { "enabled": false },
        "logpush": false,
        "tags": ["keevoro-gallery"],
    }))
}

fn upload_worker(account: &str, name: &str, metadata: &Value) -> Result<(), Failure> {
    let mut parts = Multipart::new(boundary());
    parts.part(
        "metadata",
        None,
        "application/json",
        serde_json::to_string(metadata).unwrap_or_default().as_bytes(),
    );
    let modules = [
        ("gallery.js", WORKER.to_string()),
        ("signin.js", SIGN_IN.to_string()),
        ("headers.js", headers::module()),
    ];
    for (file, code) in &modules {
        parts.part(file, Some(file), "application/javascript+module", code.as_bytes());
    }
    let (kind, body) = parts.finish();
    expect(
        Call::new(
            Method::Put,
            format!("{API}/accounts/{account}/workers/scripts/{name}"),
            "upload the gallery's Worker",
            WORKERS,
        )
        .body(kind, body),
    )?;
    Ok(())
}

/// Whether a Worker of this name exists, and if so whether it is on.
fn worker_address_on(account: &str, name: &str) -> Result<Option<bool>, Failure> {
    let answer = send(Call::new(
        Method::Get,
        format!("{API}/accounts/{account}/workers/scripts/{name}/subdomain"),
        "check the gallery's Worker",
        WORKERS,
    ))?;
    if answer.status == 404 || answer.codes().contains(&10007) {
        return Ok(None);
    }
    if !answer.ok() {
        return Err(api::explain(&answer, "check the gallery's Worker", WORKERS));
    }
    Ok(Some(
        answer.result().get("enabled").and_then(Value::as_bool) == Some(true),
    ))
}

fn publish(job: &Job) -> Result<String, Failure> {
    supported(job)?;
    let account = account(job)?;
    if !secrets::has("token") {
        return Err(fail(
            FailureKind::KeyRefused,
            "Keevoro doesn't have your Cloudflare API token yet. Add it, then publish again.",
        ));
    }
    let link = site::link();
    if link.len() < 22 || !link.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(fail(
            FailureKind::PluginFault,
            "Keevoro didn't give this gallery a private address to publish at.",
        ));
    }
    let name = worker_name(job);

    progress::step(0, STEPS, "Checking your Cloudflare account");
    let sub = subdomain(&account, job)?;
    keep("subdomain", &sub)?;
    stopped()?;

    progress::step(1, STEPS, "Finding your backup's bucket");
    check_bucket(&account, job)?;
    // A Worker of the same name that this plugin did not make is someone
    // else's, and is never replaced.
    if kept("worker").as_deref() != Some(name.as_str()) && worker_address_on(&account, &name)?.is_some() {
        return Err(fail(
            FailureKind::ServiceRefused,
            format!(
                "Your Cloudflare account already has a Worker called \"{name}\" that Keevoro didn't make, so Keevoro \
                 won't replace it. Give the gallery another name, or remove that Worker in the Cloudflare dashboard."
            ),
        ));
    }
    // Noted before anything is made, so taking it down can always find it.
    keep("worker", &name)?;
    stopped()?;

    progress::step(2, STEPS, "Preparing the gallery's pages");
    let (shards, assets) = assets(&link)?;
    stopped()?;

    progress::step(3, STEPS, "Uploading the gallery's pages");
    let token = upload(&account, &name, &assets)?;
    stopped()?;

    progress::step(4, STEPS, "Putting the gallery's Worker in place");
    upload_worker(&account, &name, &metadata(job, &link, shards, &token)?)?;
    stopped()?;

    progress::step(5, STEPS, "Switching on its address");
    expect(
        Call::new(
            Method::Post,
            format!("{API}/accounts/{account}/workers/scripts/{name}/subdomain"),
            "switch on the gallery's address",
            WORKERS,
        )
        .json(&json!({ "enabled": true, "previews_enabled": false })),
    )?;
    let address = format!("https://{name}.{sub}.workers.dev/{link}/");
    keep("address", &address)?;
    progress::step(STEPS, STEPS, "Published");
    Ok(address)
}

fn unpublish(job: &Job) -> Result<(), Failure> {
    let account = account(job)?;
    let Some(name) = kept("worker") else {
        // Nothing was ever made from here, so there is nothing to take down.
        state::delete("address");
        return Ok(());
    };
    progress::step(0, 1, "Taking the gallery down");
    let answer = send(Call::new(
        Method::Delete,
        format!("{API}/accounts/{account}/workers/scripts/{name}"),
        "take the gallery's Worker down",
        WORKERS,
    ))?;
    // Gone already is as good as taken down.
    if !answer.ok() && answer.status != 404 && !answer.codes().contains(&10007) {
        return Err(api::explain(&answer, "take the gallery's Worker down", WORKERS));
    }
    state::delete("address");
    state::delete("worker");
    // Anyone signed in before has to give the password again if it is
    // ever published again.
    state::delete("cookie-key");
    progress::step(1, 1, "Taken down. Your backup was not touched.");
    Ok(())
}

fn status(job: &Job) -> Result<Option<String>, Failure> {
    let account = account(job)?;
    let (Some(name), Some(address)) = (kept("worker"), kept("address")) else {
        return Ok(None);
    };
    Ok(match worker_address_on(&account, &name)? {
        Some(true) => Some(address),
        _ => None,
    })
}

impl Guest for Gallery {
    fn publish(job: Job) -> Result<String, Failure> {
        publish(&job)
    }

    fn unpublish(job: Job) -> Result<(), Failure> {
        unpublish(&job)
    }

    fn status(job: Job) -> Result<Option<String>, Failure> {
        status(&job)
    }
}
