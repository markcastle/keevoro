//! The real services a publisher plugin is given: the network, the
//! keychain and a little storage on disk.
//!
//! - [`HttpsNetwork`] makes each request with the same HTTP client the
//!   reports use (`ureq`), through the proxy `keevoro_core::proxy` chooses,
//!   trusting what the operating system trusts. It never follows a
//!   redirect, gives up after the time it is given and stops reading an
//!   answer that is too big, as `keevoro_plugin_host::Network` demands.
//! - [`KeychainSecrets`] reads a plugin's keys from the system keychain.
//!   Keys are written there only by [`save_plugin_key`], from Keevoro's own
//!   form, and are never returned to anything but the sandbox, which adds
//!   them to a request after it leaves the plugin.
//! - [`FileState`] keeps a plugin's own small storage for one backup in a
//!   file beside Keevoro's other data, never in the plugin's folder, so
//!   removing and reinstalling a plugin loses nothing.

use crate::SecretStore;
use keevoro_plugin_host::{
    IncomingResponse, Level, Log, Network, NetworkError, OutgoingRequest, Progress, Secrets, State,
};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zeroize::Zeroizing;

/// HTTPS for plugins, through this computer's proxy.
#[derive(Debug, Clone, Copy, Default)]
pub struct HttpsNetwork;

impl HttpsNetwork {
    fn agent(url: &str, timeout: Duration) -> ureq::Agent {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let proxy = keevoro_core::proxy::for_address(url).and_then(|p| ureq::Proxy::new(p.url()).ok());
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(proxy)
            .tls_config(tls)
            .user_agent(concat!("Keevoro/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    }
}

fn unreachable(error: &ureq::Error) -> NetworkError {
    match error {
        ureq::Error::Timeout(_) => NetworkError::TimedOut,
        ureq::Error::BodyExceedsLimit(_) => NetworkError::TooBig,
        other => NetworkError::Unreachable(format!("{other}")),
    }
}

impl Network for HttpsNetwork {
    fn send(
        &self,
        request: OutgoingRequest,
        timeout: Duration,
        most_bytes: usize,
    ) -> Result<IncomingResponse, NetworkError> {
        let agent = HttpsNetwork::agent(&request.url, timeout);
        let mut builder = ureq::http::Request::builder()
            .method(request.method)
            .uri(request.url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let built = builder
            .body(request.body)
            .map_err(|e| NetworkError::Unreachable(format!("the request couldn't be made ({e})")))?;
        let mut response = agent.run(built).map_err(|e| unreachable(&e))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(n, v)| {
                (
                    n.as_str().to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let limit = u64::try_from(most_bytes).unwrap_or(u64::MAX);
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::TimedOut => NetworkError::TimedOut,
                _ => NetworkError::Unreachable(format!("the answer was cut off ({e})")),
            })?;
        if body.len() > most_bytes {
            return Err(NetworkError::TooBig);
        }
        Ok(IncomingResponse { status, headers, body })
    }
}

/// The keychain entry a plugin's key is kept under.
fn entry(plugin: &str, key: &str) -> String {
    format!("plugin:{plugin}:{key}")
}

/// Keeps a key the person typed into Keevoro's own form for a plugin. It
/// can be replaced or forgotten, never read back by anything but the
/// sandbox.
pub fn save_plugin_key(store: &dyn SecretStore, plugin: &str, key: &str, value: &str) -> crate::Result<()> {
    store.set(&entry(plugin, key), value.trim()).map_err(|e| crate::Error {
        kind: crate::Kind::Failed,
        message: e.to_string(),
    })
}

/// Forgets a plugin's key.
pub fn forget_plugin_key(store: &dyn SecretStore, plugin: &str, key: &str) -> crate::Result<()> {
    store.delete(&entry(plugin, key)).map_err(|e| crate::Error {
        kind: crate::Kind::Failed,
        message: e.to_string(),
    })
}

/// Whether the person has given this key, without reading it out.
pub fn has_plugin_key(store: &dyn SecretStore, plugin: &str, key: &str) -> bool {
    store
        .get(&entry(plugin, key))
        .ok()
        .flatten()
        .is_some_and(|v| !v.is_empty())
}

/// A plugin's keys, from the keychain.
pub struct KeychainSecrets<S> {
    store: S,
    plugin: String,
}

impl<S: SecretStore> KeychainSecrets<S> {
    pub fn new(store: S, plugin: &str) -> Self {
        KeychainSecrets {
            store,
            plugin: plugin.to_string(),
        }
    }
}

impl<S: SecretStore + Send + Sync> Secrets for KeychainSecrets<S> {
    fn get(&self, name: &str) -> Option<Zeroizing<String>> {
        self.store
            .get(&entry(&self.plugin, name))
            .ok()
            .flatten()
            .filter(|v| !v.is_empty())
            .map(Zeroizing::new)
    }
}

/// The version of a plugin's state file.
const STATE_FORMAT: u32 = 1;

/// A plugin's own small storage for one backup, in one JSON file.
#[derive(Debug, Clone)]
pub struct FileState {
    path: PathBuf,
}

/// The folder in Keevoro's data folder that holds every plugin's own
/// storage, one folder for each plugin.
pub const STATE_FOLDER: &str = "plugin-state";

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    format: u32,
    /// Each value as base64, since a plugin may keep any bytes.
    kept: BTreeMap<String, String>,
}

impl FileState {
    /// `<data>/plugin-state/<plugin id>/<backup>.json`. The plugin id and
    /// the backup's name are made safe for a file name first.
    pub fn new(data: &Path, plugin: &str, backup: &str) -> FileState {
        let safe = |text: &str| -> String {
            text.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        FileState {
            path: data
                .join(STATE_FOLDER)
                .join(safe(plugin))
                .join(format!("{}.json", safe(backup))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl State for FileState {
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(format!("Keevoro couldn't read what the plugin kept ({e}).")),
        };
        let kept: Kept = serde_json::from_str(&text)
            .map_err(|_| "What the plugin kept couldn't be read: the file is damaged.".to_string())?;
        if kept.format > STATE_FORMAT {
            return Err("What the plugin kept was written by a newer Keevoro.".into());
        }
        kept.kept
            .into_iter()
            .map(|(k, v)| {
                crate::gallery::password::from_base64(&v)
                    .map(|bytes| (k, bytes))
                    .ok_or_else(|| "What the plugin kept couldn't be read: the file is damaged.".to_string())
            })
            .collect()
    }

    fn save(&self, all: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        let kept = Kept {
            format: STATE_FORMAT,
            kept: all
                .iter()
                .map(|(k, v)| (k.clone(), crate::gallery::password::to_base64(v)))
                .collect(),
        };
        let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
        let folder = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder).map_err(|e| format!("Keevoro couldn't keep what the plugin asked ({e})."))?;
        // Written beside it, then moved into place, so a crash part-way
        // never leaves half a file.
        let fresh = self.path.with_extension("json.new");
        std::fs::write(&fresh, text).map_err(|e| format!("Keevoro couldn't keep what the plugin asked ({e})."))?;
        std::fs::rename(&fresh, &self.path).map_err(|e| format!("Keevoro couldn't keep what the plugin asked ({e})."))
    }
}

/// Says nothing and is never stopped: for calls nobody is watching.
#[derive(Debug, Clone, Copy, Default)]
pub struct Quietly;

impl Log for Quietly {
    fn line(&self, _level: Level, _text: &str) {}
}

impl Progress for Quietly {
    fn step(&self, _done: u32, _total: u32, _words: &str) {}
    fn cancelled(&self) -> bool {
        false
    }
}
