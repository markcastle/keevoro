//! Keevoro's sandbox for plugins.
//!
//! A component plugin is WebAssembly code that Keevoro runs inside itself
//! with Wasmtime. It starts with nothing: no files, no network, no keys,
//! no clock. Everything it can do is one of the host functions in
//! `wit/publisher.wit`, and each of those is Keevoro doing a thing for it,
//! checked against what its manifest declared. The design is in
//! `docs/plugins.md`; the details are in `docs/developing.md`, under
//! "Plugins".
//!
//! - [`Sandbox`] loads a checked plugin, with one set of [`Limits`].
//! - [`Plugin::publish`], [`Plugin::unpublish`] and [`Plugin::status`]
//!   call it with a [`Job`].
//! - [`Services`] is what the app gives each call: the network, the
//!   keychain, a little storage, the log, progress and a template, each a
//!   trait, so this crate itself opens no connection and reads no key.
//!   A [`keevoro_plugin::Pack`] is a [`Template`], so a checked template
//!   pack can be handed to a publisher as it is. A [`Site`] is what
//!   Keevoro made for the job from the backup's index: a gallery's own
//!   files and the addresses it may answer from the backup (added in
//!   `publisher@1.1`; a plugin built for 1.0 runs unchanged).
//!
//! Nothing here is used by the app yet.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod address;
mod error;
mod imports;
mod job;
mod limits;
mod pack;
mod sandbox;
mod services;

/// The code Wasmtime generates from `wit/publisher.wit`.
mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "publisher",
        imports: { default: trappable },
    });
}

pub use error::{Error, FailureKind};
pub use job::{Audience, Item, Job, SettingValue, Shape, Stored};
pub use limits::{Limit, Limits};
pub use sandbox::{Plugin, Sandbox, SUPPORTED_INTERFACES};
pub use services::{
    IncomingResponse, Level, Log, Network, NetworkError, NoSite, OutgoingRequest, Progress, Route, Secrets, Services,
    Site, State, Template,
};
