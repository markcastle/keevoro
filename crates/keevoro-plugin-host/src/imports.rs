//! The host functions: everything a plugin can ask Keevoro to do, each
//! checked against its manifest and the limits before anything happens.
//!
//! One [`Call`] holds what one call of a plugin may use. It is made fresh
//! for every call and thrown away with the instance afterwards, so nothing
//! a plugin did in one call (a request count, a key fetched) leaks into
//! the next.

use crate::address;
use crate::bindings::keevoro::publisher::{clock, http, log, progress, random, secrets, site, state, template, types};
use crate::limits::{megabytes, Limit, Limiter, Limits};
use crate::services::{IncomingResponse, Level, NetworkError, OutgoingRequest, Services};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};
use zeroize::Zeroizing;

/// A limit reached inside a host function or the time check, carried out
/// through Wasmtime as the trap's cause so it can be named afterwards.
#[derive(Debug)]
pub(crate) struct Stopped(pub(crate) Limit);

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "stopped: it {}", self.0)
    }
}

impl std::error::Error for Stopped {}

/// The most random bytes given at once.
const MOST_RANDOM: u32 = 4096;
/// The most headers on one request, and the longest name.
const MOST_HEADERS: usize = 64;
const LONGEST_HEADER_NAME: usize = 64;
/// The longest text before a key, such as `Bearer `.
const LONGEST_PREFIX: usize = 32;
/// The longest key in the plugin's own storage.
const LONGEST_STATE_KEY: usize = 128;
/// The longest template path.
const LONGEST_PATH: usize = 1024;
/// The longest piece of text from the network passed back in an error.
const LONGEST_REASON: usize = 300;
/// What a key's value is replaced with wherever it might be read back.
const HIDDEN: &str = "[hidden]";

/// Headers a plugin may not set: they are the HTTP client's to decide, or
/// would let one request pretend to be another.
const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "expect",
];

/// What one call of a plugin may use.
pub(crate) struct Call {
    pub(crate) limiter: Limiter,
    limits: Limits,
    services: Services,
    hosts: Vec<String>,
    keys: Vec<String>,
    /// Whether the job allows originals to be handed over, so routes to
    /// them are passed on only then.
    originals: bool,
    started: Instant,
    deadline: Instant,
    requests: u32,
    log_lines: u32,
    state: Option<Result<BTreeMap<String, Vec<u8>>, String>>,
    /// The value of every key attached in this call, to scrub from
    /// anything the plugin or a person could read.
    seen: Vec<Zeroizing<String>>,
}

impl Call {
    pub(crate) fn new(
        limits: &Limits,
        services: Services,
        hosts: Vec<String>,
        keys: Vec<String>,
        originals: bool,
    ) -> Call {
        let started = Instant::now();
        Call {
            limiter: Limiter::new(limits),
            limits: limits.clone(),
            services,
            hosts,
            keys,
            originals,
            started,
            deadline: started + limits.call_time,
            requests: 0,
            log_lines: 0,
            state: None,
            seen: Vec::new(),
        }
    }

    pub(crate) fn deadline(&self) -> Instant {
        self.deadline
    }

    /// Stops the plugin if its time is up. Checked on every host function,
    /// so time spent waiting on Keevoro counts too.
    fn in_time(&self) -> wasmtime::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(wasmtime::Error::new(Stopped(Limit::Time {
                most: self.limits.call_time,
            })));
        }
        Ok(())
    }

    /// Replaces every key value seen in this call.
    pub(crate) fn scrub(&self, text: &str) -> String {
        let mut out = text.to_string();
        for key in &self.seen {
            if !key.is_empty() {
                out = out.replace(key.as_str(), HIDDEN);
            }
        }
        out
    }

    fn scrub_bytes(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut out = bytes;
        for key in &self.seen {
            out = replace_bytes(&out, key.as_bytes(), HIDDEN.as_bytes());
        }
        out
    }

    /// Text from a plugin made fit for a log or a screen: control and
    /// invisible characters removed, keys scrubbed, cut short.
    fn clean(&self, text: &str) -> String {
        let scrubbed = self.scrub(text);
        let mut out = String::new();
        for (count, c) in scrubbed
            .chars()
            .filter(|c| !c.is_control() && !keevoro_plugin::is_invisible(*c))
            .enumerate()
        {
            if count == self.limits.log_chars {
                out.push_str("...");
                break;
            }
            out.push(c);
        }
        out
    }

    fn refused(why: impl Into<String>) -> wasmtime::Result<Result<http::Response, http::HttpError>> {
        Ok(Err(http::HttpError::Refused(why.into())))
    }

    fn state(&mut self) -> &mut Result<BTreeMap<String, Vec<u8>>, String> {
        let services = &self.services;
        self.state.get_or_insert_with(|| services.state.load())
    }
}

/// Replaces every `from` in `bytes` with `to`.
fn replace_bytes(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    if from.is_empty() || bytes.len() < from.len() {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn token(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= LONGEST_HEADER_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn header_allowed(name: &str) -> Result<(), String> {
    if !token(name) {
        return Err(format!("{} isn't a header name.", keevoro_plugin::shown(name)));
    }
    if FORBIDDEN_HEADERS.contains(&name) || name.starts_with("proxy-") {
        return Err(format!(
            "A plugin can't set the {} header; Keevoro sets it.",
            keevoro_plugin::shown(name)
        ));
    }
    Ok(())
}

fn method(m: http::Method) -> &'static str {
    match m {
        http::Method::Get => "GET",
        http::Method::Head => "HEAD",
        http::Method::Post => "POST",
        http::Method::Put => "PUT",
        http::Method::Patch => "PATCH",
        http::Method::Delete => "DELETE",
    }
}

/// A template path that names a file inside the template, written one way
/// only.
fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= LONGEST_PATH
        && !path.starts_with('/')
        && !path.chars().any(|c| c.is_control() || c == '\\' || c == ':')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn cut(text: &str, most: usize) -> String {
    let mut out: String = text.chars().take(most).collect();
    if out.len() < text.len() {
        out.push_str("...");
    }
    out
}

impl types::Host for Call {}

impl http::Host for Call {
    fn send(&mut self, request: http::Request) -> wasmtime::Result<Result<http::Response, http::HttpError>> {
        self.in_time()?;
        if self.services.progress.cancelled() {
            return Ok(Err(http::HttpError::Cancelled));
        }
        if self.requests >= self.limits.requests {
            return Self::refused(format!(
                "This plugin has made {} requests, the most Keevoro makes for one job.",
                self.limits.requests
            ));
        }
        let (url, _host) = match address::check(&request.url, &self.hosts) {
            Ok(checked) => checked,
            Err(why) => return Self::refused(why),
        };
        if request.headers.len() > MOST_HEADERS {
            return Self::refused(format!("A request may have at most {MOST_HEADERS} headers."));
        }
        let mut headers = Vec::with_capacity(request.headers.len() + 1);
        let mut size = request.body.len() + url.len();
        for h in request.headers {
            let name = h.name.to_ascii_lowercase();
            if let Err(why) = header_allowed(&name) {
                return Self::refused(why);
            }
            if h.value.chars().any(|c| c.is_control() && c != '\t') {
                return Self::refused(format!(
                    "The {} header has control characters in it.",
                    keevoro_plugin::shown(&name)
                ));
            }
            size += name.len() + h.value.len();
            headers.push((name, h.value));
        }
        if let Some(attach) = request.key {
            if !self.keys.contains(&attach.name) {
                return Self::refused(format!(
                    "This plugin didn't say it needs a key called {}, so Keevoro won't attach one.",
                    keevoro_plugin::shown(&attach.name)
                ));
            }
            let name = attach.header.to_ascii_lowercase();
            if let Err(why) = header_allowed(&name) {
                return Self::refused(why);
            }
            if headers.iter().any(|(n, _)| *n == name) {
                return Self::refused(format!(
                    "The request already has a {} header, so the key can't go there too.",
                    keevoro_plugin::shown(&name)
                ));
            }
            if attach.prefix.len() > LONGEST_PREFIX || attach.prefix.chars().any(|c| !(' '..='~').contains(&c)) {
                return Self::refused("The text before a key must be short, plain letters, such as \"Bearer \".");
            }
            let Some(value) = self.services.secrets.get(&attach.name) else {
                return Self::refused(format!(
                    "The key {} hasn't been given to Keevoro yet.",
                    keevoro_plugin::shown(&attach.name)
                ));
            };
            if value.is_empty() || value.chars().any(|c| c.is_control()) {
                return Self::refused(format!(
                    "The key {} can't be sent: it is empty or has line breaks in it.",
                    keevoro_plugin::shown(&attach.name)
                ));
            }
            size += name.len() + attach.prefix.len() + value.len();
            headers.push((name, format!("{}{}", attach.prefix, value.as_str())));
            if !self.seen.iter().any(|k| k.as_str() == value.as_str()) {
                self.seen.push(value);
            }
        }
        if size > self.limits.request_bytes {
            return Self::refused(format!(
                "That request is bigger than the {} Keevoro sends at once.",
                megabytes(self.limits.request_bytes as u64)
            ));
        }
        let left = self.deadline.saturating_duration_since(Instant::now());
        let timeout = left.min(self.limits.request_time);
        if timeout.is_zero() {
            self.in_time()?;
        }
        self.requests += 1;
        let outgoing = OutgoingRequest {
            method: method(request.method),
            url,
            headers,
            body: request.body,
        };
        let answer = self
            .services
            .network
            .send(outgoing, timeout, self.limits.response_bytes);
        // Waiting counts: a call whose time ran out while Keevoro waited
        // for the network ends here.
        self.in_time()?;
        Ok(match answer {
            Ok(response) => self.answer(response),
            Err(NetworkError::Unreachable(why)) => {
                Err(http::HttpError::Unreachable(cut(&self.clean(&why), LONGEST_REASON)))
            }
            Err(NetworkError::TimedOut) => Err(http::HttpError::Unreachable(format!(
                "The service didn't answer within {} seconds.",
                timeout.as_secs()
            ))),
            Err(NetworkError::TooBig) => Err(http::HttpError::Refused(format!(
                "The answer was bigger than the {} Keevoro reads.",
                megabytes(self.limits.response_bytes as u64)
            ))),
        })
    }
}

impl Call {
    fn answer(&self, response: IncomingResponse) -> Result<http::Response, http::HttpError> {
        let size = response.body.len() + response.headers.iter().map(|(n, v)| n.len() + v.len()).sum::<usize>();
        if size > self.limits.response_bytes {
            return Err(http::HttpError::Refused(format!(
                "The answer was bigger than the {} Keevoro reads.",
                megabytes(self.limits.response_bytes as u64)
            )));
        }
        Ok(http::Response {
            status: response.status,
            headers: response
                .headers
                .into_iter()
                .map(|(name, value)| http::Header {
                    name: name.to_ascii_lowercase(),
                    value: self.scrub(&value),
                })
                .collect(),
            body: self.scrub_bytes(response.body),
        })
    }
}

impl secrets::Host for Call {
    fn has(&mut self, name: String) -> wasmtime::Result<bool> {
        self.in_time()?;
        Ok(self.keys.contains(&name) && self.services.secrets.get(&name).is_some_and(|v| !v.is_empty()))
    }
}

impl state::Host for Call {
    fn get(&mut self, key: String) -> wasmtime::Result<Option<Vec<u8>>> {
        self.in_time()?;
        Ok(self.state().as_ref().ok().and_then(|all| all.get(&key).cloned()))
    }

    fn set(&mut self, key: String, value: Vec<u8>) -> wasmtime::Result<Result<(), String>> {
        self.in_time()?;
        if key.is_empty() || key.len() > LONGEST_STATE_KEY {
            return Ok(Err(format!(
                "A key for the plugin's storage must be 1 to {LONGEST_STATE_KEY} bytes long."
            )));
        }
        let (most_keys, most_bytes) = (self.limits.state_keys, self.limits.state_bytes);
        let keeper = self.services.state.clone();
        let all = match self.state() {
            Ok(all) => all,
            Err(why) => return Ok(Err(why.clone())),
        };
        if !all.contains_key(&key) && all.len() >= most_keys {
            return Ok(Err(format!(
                "The plugin's storage already holds {most_keys} things, the most it may."
            )));
        }
        let size: usize = all
            .iter()
            .filter(|(k, _)| **k != key)
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>()
            + key.len()
            + value.len();
        if size > most_bytes {
            return Ok(Err(format!(
                "That would put more than {} in the plugin's storage, the most it may hold.",
                megabytes(most_bytes as u64)
            )));
        }
        let before = all.insert(key.clone(), value);
        let saved = keeper.save(all);
        if let Err(why) = saved {
            match before {
                Some(old) => all.insert(key, old),
                None => all.remove(&key),
            };
            return Ok(Err(why));
        }
        Ok(Ok(()))
    }

    fn delete(&mut self, key: String) -> wasmtime::Result<()> {
        self.in_time()?;
        let keeper = self.services.state.clone();
        if let Ok(all) = self.state() {
            if all.remove(&key).is_some() {
                // Nothing to tell the plugin if this fails: the key is gone
                // for this call and the next load shows what was kept.
                let _ = keeper.save(all);
            }
        }
        Ok(())
    }
}

impl log::Host for Call {
    fn line(&mut self, level: log::Level, text: String) -> wasmtime::Result<()> {
        self.in_time()?;
        self.log_lines = self.log_lines.saturating_add(1);
        if self.log_lines > self.limits.log_lines {
            if self.log_lines == self.limits.log_lines + 1 {
                self.services.log.line(
                    Level::Warning,
                    "The plugin wrote more lines than Keevoro keeps, so the rest were left out.",
                );
            }
            return Ok(());
        }
        let level = match level {
            log::Level::Info => Level::Info,
            log::Level::Warning => Level::Warning,
            log::Level::Error => Level::Error,
        };
        self.services.log.line(level, &self.clean(&text));
        Ok(())
    }
}

impl progress::Host for Call {
    fn step(&mut self, done: u32, total: u32, words: String) -> wasmtime::Result<()> {
        self.in_time()?;
        self.services.progress.step(done.min(total), total, &self.clean(&words));
        Ok(())
    }

    fn cancelled(&mut self) -> wasmtime::Result<bool> {
        self.in_time()?;
        Ok(self.services.progress.cancelled())
    }
}

impl template::Host for Call {
    fn files(&mut self) -> wasmtime::Result<Vec<String>> {
        self.in_time()?;
        Ok(self.services.template.files())
    }

    fn read(&mut self, path: String) -> wasmtime::Result<Result<Vec<u8>, String>> {
        self.in_time()?;
        if !plain_path(&path) {
            return Ok(Err(format!(
                "{} isn't a path inside the template.",
                keevoro_plugin::shown(&path)
            )));
        }
        if !self.services.template.files().contains(&path) {
            return Ok(Err(format!(
                "The template has no file called {}.",
                keevoro_plugin::shown(&path)
            )));
        }
        let most = self.limits.template_file_bytes;
        Ok(match self.services.template.read(&path, most) {
            Ok(bytes) if bytes.len() > most => Err(format!(
                "{} is bigger than the {} a plugin may read at once.",
                keevoro_plugin::shown(&path),
                megabytes(most as u64)
            )),
            Ok(bytes) => Ok(bytes),
            Err(why) => Err(cut(&why, LONGEST_REASON)),
        })
    }
}

impl site::Host for Call {
    fn link(&mut self) -> wasmtime::Result<String> {
        self.in_time()?;
        Ok(self.services.site.link())
    }

    fn files(&mut self) -> wasmtime::Result<Vec<String>> {
        self.in_time()?;
        Ok(self.services.site.files())
    }

    fn read(&mut self, path: String) -> wasmtime::Result<Result<Vec<u8>, String>> {
        self.in_time()?;
        if !plain_path(&path) || !self.services.site.files().contains(&path) {
            return Ok(Err(format!(
                "This job has no file called {}.",
                keevoro_plugin::shown(&path)
            )));
        }
        let most = self.limits.template_file_bytes;
        Ok(match self.services.site.read(&path, most) {
            Ok(bytes) if bytes.len() > most => Err(format!(
                "{} is bigger than the {} a plugin may read at once.",
                keevoro_plugin::shown(&path),
                megabytes(most as u64)
            )),
            Ok(bytes) => Ok(bytes),
            Err(why) => Err(cut(&why, LONGEST_REASON)),
        })
    }

    fn routes(&mut self) -> wasmtime::Result<Vec<site::Route>> {
        self.in_time()?;
        let originals = self.originals;
        Ok(self
            .services
            .site
            .routes()
            .into_iter()
            // Originals carry where and when a picture was taken, so they
            // are passed on only when the person allowed downloads, however
            // the app filled the site in.
            .filter(|r| originals || !r.original)
            .map(|r| site::Route {
                path: r.path,
                stored: types::Stored {
                    key: r.stored.key,
                    size: r.stored.size,
                    content_type: r.stored.content_type,
                },
                original: r.original,
                name: r.name,
            })
            .collect())
    }
}

impl clock::Host for Call {
    fn now(&mut self) -> wasmtime::Result<clock::Datetime> {
        self.in_time()?;
        let since = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        Ok(clock::Datetime {
            seconds: since.as_secs(),
            nanoseconds: since.subsec_nanos(),
        })
    }

    fn monotonic(&mut self) -> wasmtime::Result<u64> {
        self.in_time()?;
        Ok(u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX))
    }
}

impl random::Host for Call {
    fn bytes(&mut self, len: u32) -> wasmtime::Result<Vec<u8>> {
        self.in_time()?;
        let mut out = vec![0u8; len.min(MOST_RANDOM) as usize];
        getrandom::fill(&mut out)
            .map_err(|e| wasmtime::Error::msg(format!("this computer gave no random numbers: {e}")))?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_replaced_wherever_they_appear() {
        assert_eq!(replace_bytes(b"a-KEY-b-KEY", b"KEY", b"[h]"), b"a-[h]-b-[h]");
        assert_eq!(replace_bytes(b"KE", b"KEY", b"[h]"), b"KE");
        assert_eq!(replace_bytes(b"abc", b"", b"[h]"), b"abc");
    }

    #[test]
    fn only_plain_paths_inside_a_template_are_read() {
        for good in ["index.html", "css/site.css", "a/b/c.js"] {
            assert!(plain_path(good), "{good}");
        }
        for bad in [
            "",
            "../plugin.toml",
            "a/../../b",
            "./a",
            "/etc/hosts",
            "a//b",
            "a\\b",
            "C:/x",
            "a\nb",
            "a/",
        ] {
            assert!(!plain_path(bad), "{bad}");
        }
    }

    #[test]
    fn headers_keevoro_owns_are_refused() {
        for name in [
            "host",
            "content-length",
            "transfer-encoding",
            "proxy-authorization",
            "connection",
        ] {
            assert!(header_allowed(name).is_err(), "{name}");
        }
        assert!(header_allowed("bad name").is_err());
        assert!(header_allowed("x\r\ny").is_err());
        assert!(header_allowed("authorization").is_ok());
        assert!(header_allowed("content-type").is_ok());
    }
}
