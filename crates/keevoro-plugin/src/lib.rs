//! What a Keevoro plugin is on disk, and whether it may be loaded.
//!
//! Nothing here runs a plugin. This crate answers the questions Keevoro
//! must answer before it would: is the manifest true to its rules, are the
//! files exactly the ones the author packed, who signed them, has the
//! Keevoro team reviewed this very build, and, putting all that together
//! with the person's own switches, may it load, only after asking, or not
//! at all. The design, and why it is shaped this way, is in
//! `docs/plugins.md`.
//!
//! - [`Manifest`] reads `plugin.toml`, strictly.
//! - [`FileList`] and [`check_package`] list and check every file.
//! - [`SecretKey`] and [`PublicKey`] make an author's signature.
//! - [`verify_catalogue`] checks the Keevoro-signed catalogue.
//! - [`decide`] is the one rule for what may happen, and the marks shown.
//! - [`Needs::beyond`] says what an update asks for that was not agreed.
//! - [`Pack`] opens a pack, a plugin of data alone, and reads its files.
//! - [`check_template`] checks a gallery template against the rules it
//!   is served under, [`CONTENT_SECURITY_POLICY`] and [`GALLERY_HEADERS`].
//!
//! It depends on no other Keevoro crate, so the tools a plugin author uses
//! never pull in the engine.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod catalogue;
mod error;
mod keys;
mod manifest;
mod pack;
mod package;
mod template;
mod trust;

pub use catalogue::{verify_catalogue, Catalogue, Listing, Roots, Withdrawal, CATALOGUE_LIMIT};
pub use error::{shown, shown_at_most, Error, Shown, LONGEST_SENTENCE};
pub use keys::{PublicKey, SecretKey};
pub use manifest::{
    is_invisible, Host, Interface, KeyNeed, Manifest, Needs, PluginKind, Setting, SettingKind, MANIFEST_LIMIT,
};
pub use pack::{FileType, Pack, MOST_PACK_FILES, PACK_FILE_LIMIT, PACK_INTERFACES, PACK_LIMIT};
pub use package::{
    check_package, pack, package_hash, sign, FileEntry, FileList, Package, PackageHash, Packed, FILE_LIST_FILE,
    FILE_LIST_LIMIT, MANIFEST_FILE, MOST_FILES, SIGNATURE_FILE,
};
pub use template::{
    check_template, Finding, Level, TemplateCheck, CONTENT_SECURITY_POLICY, ENTRY_PAGE, GALLERY_HEADERS,
    GIVEN_SETTINGS, PREVIEW_PICTURES, TEMPLATE_INTERFACE,
};
pub use trust::{decide, Ask, Decision, Facts, Installed, Mark, NeedsChange, Occasion, Refusal, Sandbox, Verdict};
