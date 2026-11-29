//! What the app gives the sandbox, so the sandbox itself opens no
//! connection, reads no keychain and writes no file.
//!
//! Each is a small trait. The app implements them with its real HTTP
//! client, keychain, storage and log; tests implement them with fakes that
//! record what was asked. The sandbox checks everything a plugin asks for
//! before any of these is called, so an implementation only has to do the
//! thing, not judge it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

/// An HTTPS request the sandbox has checked and wants made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingRequest {
    /// Such as `GET`.
    pub method: &'static str,
    /// Always `https://`, to a host the manifest lists, with no user name,
    /// port or fragment.
    pub url: String,
    /// In the order the plugin gave them, then the key's header if one was
    /// attached. Names are in lowercase.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IncomingResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Why a request did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkError {
    /// No connection, a broken one, or a certificate that did not check.
    /// The words are passed on to the plugin, with any key scrubbed out.
    Unreachable(String),
    /// It took longer than it was given.
    TimedOut,
    /// The answer was bigger than it was allowed to be.
    TooBig,
}

/// Makes HTTPS requests for a plugin.
///
/// An implementation must:
/// - never follow a redirect: hand the 3xx answer back as it is, so the
///   plugin asks again and the sandbox checks the new address;
/// - give up after `timeout`;
/// - stop reading an answer bigger than `most_bytes` and say
///   [`NetworkError::TooBig`];
/// - go through the same proxy as the rest of Keevoro
///   (`keevoro_core::proxy`).
pub trait Network: Send + Sync {
    fn send(
        &self,
        request: OutgoingRequest,
        timeout: Duration,
        most_bytes: usize,
    ) -> Result<IncomingResponse, NetworkError>;
}

/// The keys a person typed into Keevoro for a plugin.
pub trait Secrets: Send + Sync {
    /// The key of this name, if the person has given it. Only names the
    /// manifest declares are ever asked for.
    fn get(&self, name: &str) -> Option<Zeroizing<String>>;
}

/// A plugin's own small storage, for one plugin and one backup. The
/// sandbox keeps it under its limits; this only has to keep it.
pub trait State: Send + Sync {
    /// Everything kept, or a sentence saying why it could not be read.
    fn load(&self) -> Result<BTreeMap<String, Vec<u8>>, String>;
    /// Replaces everything kept with this.
    fn save(&self, all: &BTreeMap<String, Vec<u8>>) -> Result<(), String>;
}

/// How much a log line matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// Where a plugin's log lines go. Each has been cut short, had control
/// characters removed and any key scrubbed out.
pub trait Log: Send + Sync {
    fn line(&self, level: Level, text: &str);
}

/// Telling the person how far along a plugin is, and asking whether they
/// have stopped it.
pub trait Progress: Send + Sync {
    /// Step `done` of `total`, in the plugin's words, made safe to show.
    fn step(&self, done: u32, total: u32, words: &str);
    /// True once the person has asked to stop.
    fn cancelled(&self) -> bool;
}

/// The files of the template chosen for a job, read-only.
///
/// Only paths that [`files`](Template::files) lists are ever asked for,
/// and only after the sandbox has checked their shape.
pub trait Template: Send + Sync {
    /// Every file's path, with `/` between folders.
    fn files(&self) -> Vec<String>;
    /// One file's bytes. If it holds more than `most_bytes`, say so with
    /// an error rather than reading it all.
    fn read(&self, path: &str, most_bytes: usize) -> Result<Vec<u8>, String>;
}

/// Everything the app gives one call of a plugin.
#[derive(Clone)]
pub struct Services {
    pub network: Arc<dyn Network>,
    pub secrets: Arc<dyn Secrets>,
    pub state: Arc<dyn State>,
    pub log: Arc<dyn Log>,
    pub progress: Arc<dyn Progress>,
    pub template: Arc<dyn Template>,
}
