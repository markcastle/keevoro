//! A publisher plugin for testing Keevoro's sandbox, and nothing else.
//!
//! What it does is chosen by its `behaviour` setting: publish properly with
//! two requests, or misbehave in one particular way so a test can check
//! Keevoro stops it and says why. Each answer is made easy for a test to
//! read: a refusal comes back as a failure whose message starts with what
//! happened.

wit_bindgen::generate!({
    path: "../wit",
    world: "publisher",
});

use keevoro::publisher::http::{self, Header, HttpError, Method, Request};
use keevoro::publisher::secrets::Attach;
use keevoro::publisher::types::{FailureKind, SettingValue};
use keevoro::publisher::{clock, log, progress, random, secrets, site, state, template};
use std::hint::black_box;

struct TestPublisher;

export!(TestPublisher);

fn setting(job: &Job, name: &str) -> String {
    for s in &job.settings {
        if s.name == name {
            return match &s.value {
                SettingValue::Text(t) | SettingValue::Choice(t) => t.clone(),
                SettingValue::Switch(on) => on.to_string(),
            };
        }
    }
    String::new()
}

fn fail(kind: FailureKind, message: impl Into<String>) -> Failure {
    Failure {
        kind,
        message: message.into(),
    }
}

fn said(e: &HttpError) -> String {
    match e {
        HttpError::Refused(why) => format!("refused: {why}"),
        HttpError::Unreachable(why) => format!("unreachable: {why}"),
        HttpError::Cancelled => "cancelled".to_string(),
    }
}

fn get(url: &str, key: Option<&str>) -> Request {
    Request {
        method: Method::Get,
        url: url.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        key: key.map(|name| Attach {
            name: name.to_string(),
            header: "authorization".to_string(),
            prefix: "Bearer ".to_string(),
        }),
    }
}

/// Makes one request and says how it went, for the tests that check what
/// Keevoro lets through.
fn fetch(request: Request) -> Result<String, Failure> {
    match http::send(&request) {
        Ok(answer) => Ok(format!("https://answered.example.com/{}", answer.status)),
        Err(e) => Err(fail(FailureKind::ServiceRefused, said(&e))),
    }
}

fn publish_properly(job: &Job) -> Result<String, Failure> {
    progress::step(0, 2, "Getting ready");
    if !secrets::has("token") {
        return Err(fail(FailureKind::KeyRefused, "There is no token."));
    }
    let page = template::read("index.html").map_err(|e| fail(FailureKind::PluginFault, e))?;
    let mut body = format!("{} items, page {} bytes", job.items.len(), page.len()).into_bytes();
    body.extend_from_slice(&random::bytes(4));
    let request = Request {
        method: Method::Put,
        url: format!("https://api.example.com/galleries/{}", job.gallery),
        headers: vec![Header {
            name: "content-type".to_string(),
            value: "text/plain".to_string(),
        }],
        body,
        key: Some(Attach {
            name: "token".to_string(),
            header: "authorization".to_string(),
            prefix: "Bearer ".to_string(),
        }),
    };
    let made = http::send(&request).map_err(|e| fail(FailureKind::Unreachable, said(&e)))?;
    if made.status == 403 {
        return Err(fail(FailureKind::KeyRefused, "The token was refused."));
    }
    progress::step(1, 2, "Checking the gallery");
    let account = setting(job, "account");
    let check = get(&format!("https://{account}.files.example.com/{}", job.gallery), None);
    http::send(&check).map_err(|e| fail(FailureKind::Unreachable, said(&e)))?;
    let address = format!("https://{}.galleries.example.com/", job.gallery);
    state::set("address", address.as_bytes()).map_err(|e| fail(FailureKind::PluginFault, e))?;
    log::line(
        log::Level::Info,
        &format!("Published at {} after {} ns", clock::now().seconds, clock::monotonic()),
    );
    progress::step(2, 2, "Done");
    Ok(address)
}

impl Guest for TestPublisher {
    fn publish(job: Job) -> Result<String, Failure> {
        let address = setting(&job, "address");
        match setting(&job, "behaviour").as_str() {
            "publish" => publish_properly(&job),
            // Anything to any address: the tests choose it.
            "fetch" => {
                let key = setting(&job, "key");
                let mut request = get(&address, (!key.is_empty()).then_some(key.as_str()));
                let header = setting(&job, "header");
                if let Some((name, value)) = header.split_once(':') {
                    request.headers.push(Header {
                        name: name.to_string(),
                        value: value.to_string(),
                    });
                }
                fetch(request)
            }
            "undeclared-host" => fetch(get("https://elsewhere.example.net/", None)),
            "undeclared-key" => fetch(get("https://api.example.com/", Some("password"))),
            // Asks for the key to be sent, then repeats everything that came
            // back: the body to the log and in its answer.
            "echo" => {
                let answer = http::send(&get("https://api.example.com/echo", Some("token")))
                    .map_err(|e| fail(FailureKind::Unreachable, said(&e)))?;
                let mut text = String::from_utf8_lossy(&answer.body).into_owned();
                for h in &answer.headers {
                    text.push_str(&format!(" {}={}", h.name, h.value));
                }
                log::line(log::Level::Warning, &text);
                progress::step(1, 1, &text);
                Err(fail(FailureKind::ServiceRefused, text))
            }
            // A redirect is followed by asking again, which Keevoro checks
            // again.
            "redirect" => {
                let answer = http::send(&get("https://api.example.com/moved", None))
                    .map_err(|e| fail(FailureKind::Unreachable, said(&e)))?;
                let next = answer
                    .headers
                    .iter()
                    .find(|h| h.name == "location")
                    .map(|h| h.value.clone())
                    .unwrap_or_default();
                fetch(get(&next, None))
            }
            "many-requests" => {
                let mut made = 0u32;
                loop {
                    match http::send(&get("https://api.example.com/", None)) {
                        Ok(_) => made += 1,
                        Err(e) => return Err(fail(FailureKind::PluginFault, format!("{made}: {}", said(&e)))),
                    }
                }
            }
            // Keeps asking for the network even while being refused, so only
            // the time limit can stop it.
            "keep-asking" => loop {
                let _ = http::send(&get("https://api.example.com/slow", None));
            },
            "state" => {
                let mut kept = 0u32;
                loop {
                    let key = format!("key-{kept}");
                    if let Err(e) = state::set(&key, &[7u8; 100]) {
                        let back = state::get("key-0").map(|v| v.len()).unwrap_or(0);
                        state::delete("key-0");
                        let gone = state::get("key-0").is_none();
                        return Err(fail(
                            FailureKind::PluginFault,
                            format!("{kept} kept, first was {back} bytes, deleted {gone}: {e}"),
                        ));
                    }
                    kept += 1;
                }
            }
            "climb" => match template::read("../plugin.toml") {
                Ok(_) => Ok("https://climbed.example.com/".to_string()),
                Err(e) => Err(fail(FailureKind::PluginFault, format!("refused: {e}"))),
            },
            // Says everything the site gave it, in one line a test can read.
            "site" => {
                let files = site::files();
                let first = files
                    .first()
                    .map(|f| site::read(f).map(|b| b.len().to_string()).unwrap_or_else(|e| e))
                    .unwrap_or_default();
                let climb = site::read("../plugin.toml").is_err();
                Err(fail(
                    FailureKind::PluginFault,
                    format!(
                        "link={} files={} first={first} climb-refused={climb}",
                        site::link(),
                        files.join(",")
                    ),
                ))
            }
            "routes" => {
                let routes: Vec<String> = site::routes()
                    .iter()
                    .map(|r| {
                        let first = r.path.split('/').next().unwrap_or_default();
                        format!("{first}>{}:{}", r.stored.key, r.name)
                    })
                    .collect();
                Err(fail(FailureKind::PluginFault, routes.join(",")))
            }
            "template-files" => {
                let files = template::files();
                Err(fail(FailureKind::PluginFault, files.join(",")))
            }
            "log" => {
                log::line(log::Level::Error, &format!("{}\u{1b}[31mred\u{7}", "x".repeat(5000)));
                for n in 0..50 {
                    log::line(log::Level::Info, &format!("line {n}"));
                }
                Ok("https://logged.example.com/".to_string())
            }
            "cancel" => {
                let mut steps = 0u32;
                loop {
                    if progress::cancelled() {
                        let after = http::send(&get("https://api.example.com/", None));
                        let after = after.err().map(|e| said(&e)).unwrap_or_default();
                        return Err(fail(FailureKind::PluginFault, format!("stopped after {steps}, then {after}")));
                    }
                    steps += 1;
                    progress::step(steps, 100, "Working");
                }
            }
            "random" => {
                let a = random::bytes(16);
                let b = random::bytes(16);
                let big = random::bytes(1_000_000).len();
                Err(fail(
                    FailureKind::PluginFault,
                    format!("{} {} {} {big}", a.len(), b.len(), a != b),
                ))
            }
            "loop" => {
                let mut n = 0u64;
                loop {
                    n = black_box(n.wrapping_add(1));
                }
            }
            "allocate" => {
                let mut kept: Vec<Vec<u8>> = Vec::new();
                loop {
                    kept.push(black_box(vec![1u8; 1 << 20]));
                }
            }
            "trap" => panic!("on purpose"),
            "huge" => Ok(format!("https://{}.example.com/", "a".repeat(10 << 20))),
            "huge-failure" => Err(fail(FailureKind::PluginFault, "b".repeat(1 << 20))),
            "not-https" => Ok("http://gallery.example.com/".to_string()),
            _ => Err(fail(FailureKind::PluginFault, "No such behaviour.")),
        }
    }

    fn unpublish(_job: Job) -> Result<(), Failure> {
        state::delete("address");
        Ok(())
    }

    fn status(_job: Job) -> Result<Option<String>, Failure> {
        Ok(state::get("address").map(|v| String::from_utf8_lossy(&v).into_owned()))
    }
}
