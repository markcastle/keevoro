//! The Keevoro-signed catalogue: which builds the team has reviewed, and
//! which have been withdrawn.
//!
//! Two files, both TOML, both signed:
//!
//! - **The working keys** (`keys.toml`): the keys that may sign a
//!   catalogue, how many of them must, and when they stop counting. It is
//!   signed by root keys kept offline. The caller says which root keys to
//!   trust and how many must have signed ([`Roots`]); nothing is built in
//!   here.
//! - **The catalogue** (`catalogue.toml`): each reviewed plugin by id,
//!   version, kind, package hash and author key, and each withdrawn one.
//!   It is signed by working keys.
//!
//! Both carry a list of signatures, and each says how many are needed, so
//! asking for a second approver later is a new `keys.toml` with two keys
//! and `needs = 2`, not new code. A leaked working key is replaced by
//! signing a new `keys.toml`, with no new Keevoro.
//!
//! What is signed is never the file's text, which could be written many
//! ways, but a fixed rendering of what was read from it, with a line of
//! its own to say which kind of file it is, so a signature on one kind can
//! never be passed off as the other.

use crate::error::Error;
use crate::keys::{PublicKey, Signature};
use crate::manifest::PluginKind;
use crate::package::{field, read_limited_bytes, Package, PackageHash};
use std::collections::HashSet;

/// The most the working keys file may hold.
const KEYS_LIMIT: usize = 64 * 1024;
/// The most a catalogue may hold.
pub const CATALOGUE_LIMIT: usize = 8 * 1024 * 1024;
/// The most keys, or signatures, in one file.
const MOST_KEYS: usize = 16;
/// The most plugins a catalogue may list, reviewed and withdrawn together.
const MOST_LISTED: usize = 50_000;

/// The root keys a caller trusts, and how many must have signed the
/// working keys. Keevoro's own are passed in by the app; tests make their
/// own.
#[derive(Debug, Clone)]
pub struct Roots {
    pub keys: Vec<PublicKey>,
    pub needs: usize,
}

/// A catalogue whose signatures have been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogue {
    /// When it was made. A caller keeps the newest it has seen and refuses
    /// an older one, so a withdrawal cannot be undone by replaying an old
    /// catalogue.
    pub issued: jiff::Timestamp,
    pub reviewed: Vec<Listing>,
    pub withdrawn: Vec<Withdrawal>,
}

/// One reviewed build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub id: String,
    pub version: semver::Version,
    pub kind: PluginKind,
    pub package: PackageHash,
    /// The author key that must have signed it.
    pub author: PublicKey,
}

/// A plugin turned off everywhere: one version, or every version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub id: String,
    pub version: Option<semver::Version>,
    /// Why, in words a person is shown.
    pub reason: String,
}

impl Catalogue {
    /// True when this exact build, signed by the author key the team
    /// reviewed, is listed. Any difference (another build of the same
    /// version, another signer) is simply not reviewed.
    pub fn reviewed(&self, package: &Package) -> bool {
        let m = &package.manifest;
        self.reviewed.iter().any(|l| {
            l.id == m.id
                && l.version == m.version
                && l.kind == m.kind
                && l.package == package.hash
                && Some(l.author) == package.signed_by
        })
    }

    /// Why a version of a plugin has been withdrawn, when it has.
    pub fn withdrawn(&self, id: &str, version: &semver::Version) -> Option<&Withdrawal> {
        self.withdrawn
            .iter()
            .find(|w| w.id == id && w.version.as_ref().is_none_or(|v| v == version))
    }
}

/// The working keys, read and checked against the roots.
struct WorkingKeys {
    keys: Vec<PublicKey>,
    needs: usize,
    expires: jiff::Timestamp,
}

/// Checks a catalogue and the working keys that signed it, at `now`.
pub fn verify_catalogue(
    catalogue: &[u8],
    working_keys: &[u8],
    roots: &Roots,
    now: jiff::Timestamp,
) -> Result<Catalogue, Error> {
    if roots.needs == 0 || roots.needs > roots.keys.len() {
        return Err(Error::Catalogue(
            "Keevoro was given no sound way to check a catalogue: it needs at least one root key, and no more signatures than it has keys.".into(),
        ));
    }
    let working = read_working_keys(working_keys, roots)?;
    if now >= working.expires {
        return Err(Error::Catalogue(format!(
            "The keys that signed this catalogue stopped counting on {}. Keevoro needs a newer catalogue.",
            working.expires.strftime("%-d %B %Y")
        )));
    }
    let (catalogue, signed, signatures) = parse_catalogue(catalogue)?;
    if count_signers(&signed, &signatures, &working.keys) < working.needs {
        return Err(Error::Catalogue(
            "The catalogue isn't signed by enough of Keevoro's keys, so it may not be Keevoro's. Nothing in it is trusted.".into(),
        ));
    }
    Ok(catalogue)
}

/// How many different keys from `trusted` made a good signature.
fn count_signers(signed: &[u8], signatures: &[(PublicKey, Signature)], trusted: &[PublicKey]) -> usize {
    let mut signers: HashSet<PublicKey> = HashSet::new();
    for (key, signature) in signatures {
        if trusted.contains(key) && key.verify(signed, signature) {
            signers.insert(*key);
        }
    }
    signers.len()
}

fn bad(what: &str, why: &str) -> Error {
    Error::Catalogue(format!("{what} isn't one Keevoro can read: {why}."))
}

fn read_working_keys(bytes: &[u8], roots: &Roots) -> Result<WorkingKeys, Error> {
    const WHAT: &str = "The list of catalogue keys";
    let table = toml_table(bytes, KEYS_LIMIT, WHAT)?;
    only(&table, &["format", "expires", "needs", "keys", "signature"], WHAT)?;
    format_one(&table, WHAT)?;
    let expires = timestamp(&table, "expires", WHAT)?;
    let keys = match table.get("keys") {
        Some(toml::Value::Array(keys)) if !keys.is_empty() && keys.len() <= MOST_KEYS => keys
            .iter()
            .map(|k| {
                k.as_str()
                    .ok_or_else(|| bad(WHAT, "its keys must be text"))
                    .and_then(PublicKey::from_hex)
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(bad(WHAT, "it needs a list of between 1 and 16 keys")),
    };
    if keys.iter().collect::<HashSet<_>>().len() != keys.len() {
        return Err(bad(WHAT, "it lists a key twice"));
    }
    let needs = table
        .get("needs")
        .and_then(toml::Value::as_integer)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=keys.len()).contains(n))
        .ok_or_else(|| bad(WHAT, "its needs must be at least 1 and no more than the keys it lists"))?;
    let signatures = signatures(&table, WHAT)?;
    let signed = working_keys_bytes(&keys, needs, &expires);
    if count_signers(&signed, &signatures, &roots.keys) < roots.needs {
        return Err(Error::Catalogue(
            "The catalogue's keys aren't signed by enough of Keevoro's root keys, so the catalogue may not be Keevoro's. Nothing in it is trusted.".into(),
        ));
    }
    Ok(WorkingKeys { keys, needs, expires })
}

/// What a root key signs: the line `keevoro-catalogue-keys-v1`, then the
/// expiry, how many must sign, and each key in order, each written by
/// [`field`].
fn working_keys_bytes(keys: &[PublicKey], needs: usize, expires: &jiff::Timestamp) -> Vec<u8> {
    let mut bytes = b"keevoro-catalogue-keys-v1\n".to_vec();
    field(&mut bytes, "expires", expires.to_string().as_bytes());
    field(&mut bytes, "needs", needs.to_string().as_bytes());
    let mut keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
    keys.sort();
    for key in keys {
        field(&mut bytes, "key", key.as_bytes());
    }
    bytes
}

/// Signatures as a file lists them: which key, and what it signed.
type Signatures = Vec<(PublicKey, Signature)>;

/// A catalogue as read, the bytes its signatures must be over, and the
/// signatures it carries.
type Unchecked = (Catalogue, Vec<u8>, Signatures);

fn parse_catalogue(bytes: &[u8]) -> Result<Unchecked, Error> {
    const WHAT: &str = "The catalogue";
    let table = toml_table(bytes, CATALOGUE_LIMIT, WHAT)?;
    only(&table, &["format", "issued", "plugin", "withdrawn", "signature"], WHAT)?;
    format_one(&table, WHAT)?;
    let issued = timestamp(&table, "issued", WHAT)?;
    let plugins = tables(&table, "plugin", WHAT)?;
    let withdrawals = tables(&table, "withdrawn", WHAT)?;
    if plugins.len() + withdrawals.len() > MOST_LISTED {
        return Err(Error::TooBig {
            what: WHAT.into(),
            limit: format!("{MOST_LISTED} plugins"),
        });
    }
    let mut reviewed = Vec::with_capacity(plugins.len());
    for plugin in plugins {
        only(plugin, &["id", "version", "kind", "package", "author"], WHAT)?;
        let text = |name: &str| {
            plugin
                .get(name)
                .and_then(toml::Value::as_str)
                .ok_or_else(|| bad(WHAT, &format!("a plugin has no {name}")))
        };
        let kind = match text("kind")? {
            "pack" => PluginKind::Pack,
            "component" => PluginKind::Component,
            "native" => PluginKind::Native,
            _ => return Err(bad(WHAT, "a plugin's kind must be pack, component or native")),
        };
        reviewed.push(Listing {
            id: id(text("id")?)?,
            version: version(text("version")?)?,
            kind,
            package: PackageHash::from_hex(text("package")?)
                .ok_or_else(|| bad(WHAT, "a package hash must be 64 hexadecimal digits"))?,
            author: PublicKey::from_hex(text("author")?)?,
        });
    }
    let mut withdrawn = Vec::with_capacity(withdrawals.len());
    for w in withdrawals {
        only(w, &["id", "version", "reason"], WHAT)?;
        let text = |name: &str| {
            w.get(name)
                .map(|v| {
                    v.as_str()
                        .ok_or_else(|| bad(WHAT, &format!("a withdrawal's {name} must be text")))
                })
                .transpose()
        };
        let reason = text("reason")?.ok_or_else(|| bad(WHAT, "a withdrawal has no reason"))?;
        if reason.trim().is_empty() || reason.chars().count() > 300 || reason.chars().any(char::is_control) {
            return Err(bad(
                WHAT,
                "a withdrawal's reason must be one line of at most 300 characters",
            ));
        }
        withdrawn.push(Withdrawal {
            id: id(text("id")?.ok_or_else(|| bad(WHAT, "a withdrawal has no id"))?)?,
            version: text("version")?.map(version).transpose()?,
            reason: reason.to_string(),
        });
    }
    reviewed.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
    if reviewed
        .windows(2)
        .any(|p| p[0].id == p[1].id && p[0].version == p[1].version)
    {
        return Err(bad(WHAT, "it lists one version of a plugin twice"));
    }
    withdrawn.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
    if withdrawn
        .windows(2)
        .any(|p| p[0].id == p[1].id && p[0].version == p[1].version)
    {
        return Err(bad(WHAT, "it withdraws one version of a plugin twice"));
    }
    let catalogue = Catalogue {
        issued,
        reviewed,
        withdrawn,
    };
    let signatures = signatures(&table, WHAT)?;
    let signed = catalogue_bytes(&catalogue);
    Ok((catalogue, signed, signatures))
}

/// What a working key signs: the line `keevoro-catalogue-v1`, then when it
/// was made, each reviewed build and each withdrawal in order, each value
/// written by [`field`].
fn catalogue_bytes(catalogue: &Catalogue) -> Vec<u8> {
    let mut bytes = b"keevoro-catalogue-v1\n".to_vec();
    field(&mut bytes, "issued", catalogue.issued.to_string().as_bytes());
    for l in &catalogue.reviewed {
        field(&mut bytes, "id", l.id.as_bytes());
        field(&mut bytes, "version", l.version.to_string().as_bytes());
        field(&mut bytes, "kind", kind_word(l.kind).as_bytes());
        field(&mut bytes, "package", l.package.to_string().as_bytes());
        field(&mut bytes, "author", l.author.to_string().as_bytes());
    }
    for w in &catalogue.withdrawn {
        field(&mut bytes, "withdrawn", w.id.as_bytes());
        let version = w.version.as_ref().map(ToString::to_string).unwrap_or_default();
        field(&mut bytes, "version", version.as_bytes());
        field(&mut bytes, "reason", w.reason.as_bytes());
    }
    bytes
}

fn kind_word(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Pack => "pack",
        PluginKind::Component => "component",
        PluginKind::Native => "native",
    }
}

fn toml_table(bytes: &[u8], limit: usize, what: &str) -> Result<toml::Table, Error> {
    let bytes = read_limited_bytes(bytes, limit, what)?;
    let text = std::str::from_utf8(bytes).map_err(|_| bad(what, "it isn't plain text (UTF-8)"))?;
    toml::from_str(text).map_err(|_| bad(what, "it isn't valid TOML"))
}

fn only(table: &toml::Table, known: &[&str], what: &str) -> Result<(), Error> {
    match table.keys().find(|k| !known.contains(&k.as_str())) {
        Some(unknown) => Err(bad(
            what,
            &format!("it has {}, which Keevoro doesn't know", crate::shown(unknown)),
        )),
        None => Ok(()),
    }
}

fn format_one(table: &toml::Table, what: &str) -> Result<(), Error> {
    match table.get("format").and_then(toml::Value::as_integer) {
        Some(1) => Ok(()),
        _ => Err(bad(what, "it isn't format 1, the only one this Keevoro knows")),
    }
}

fn timestamp(table: &toml::Table, name: &str, what: &str) -> Result<jiff::Timestamp, Error> {
    table
        .get(name)
        .and_then(toml::Value::as_str)
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .ok_or_else(|| bad(what, &format!("its {name} must be a time such as 2027-03-01T00:00:00Z")))
}

fn tables<'t>(table: &'t toml::Table, name: &str, what: &str) -> Result<Vec<&'t toml::Table>, Error> {
    match table.get(name) {
        None => Ok(Vec::new()),
        Some(toml::Value::Array(items)) => items
            .iter()
            .map(|i| {
                i.as_table()
                    .ok_or_else(|| bad(what, &format!("each {name} must be a [[{name}]] table")))
            })
            .collect(),
        Some(_) => Err(bad(what, &format!("each {name} must be a [[{name}]] table"))),
    }
}

fn signatures(table: &toml::Table, what: &str) -> Result<Signatures, Error> {
    let found = tables(table, "signature", what)?;
    if found.len() > MOST_KEYS {
        return Err(bad(what, "it has more than 16 signatures"));
    }
    found
        .into_iter()
        .map(|s| {
            only(s, &["key", "signature"], what)?;
            let key = s
                .get("key")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| bad(what, "a signature has no key"))?;
            let signature = s
                .get("signature")
                .and_then(toml::Value::as_str)
                .and_then(Signature::from_hex)
                .ok_or_else(|| bad(what, "a signature isn't 128 hexadecimal digits"))?;
            Ok((PublicKey::from_hex(key)?, signature))
        })
        .collect()
}

fn id(text: &str) -> Result<String, Error> {
    if text.is_empty()
        || text.len() > 100
        || !text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-'))
    {
        return Err(bad("The catalogue", "a plugin's id must be like com.example.storage"));
    }
    Ok(text.to_string())
}

fn version(text: &str) -> Result<semver::Version, Error> {
    semver::Version::parse(text).map_err(|_| bad("The catalogue", "a version must be like 1.2.0"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::keys::SecretKey;

    /// A root key, a working key, and the roots that trust the first.
    pub(crate) struct Team {
        pub root: SecretKey,
        pub working: SecretKey,
        pub roots: Roots,
    }

    pub(crate) fn team() -> Team {
        let root = SecretKey::generate().unwrap();
        let roots = Roots {
            keys: vec![root.public()],
            needs: 1,
        };
        Team {
            root,
            working: SecretKey::generate().unwrap(),
            roots,
        }
    }

    fn signature_blocks(signed: &[u8], by: &[&SecretKey]) -> String {
        by.iter()
            .map(|k| {
                format!(
                    "\n[[signature]]\nkey = \"{}\"\nsignature = \"{}\"\n",
                    k.public(),
                    k.sign(signed).to_hex()
                )
            })
            .collect()
    }

    /// A keys.toml for these working keys, signed by `by`.
    pub(crate) fn keys_file(keys: &[&SecretKey], needs: usize, expires: &str, by: &[&SecretKey]) -> String {
        let public: Vec<PublicKey> = keys.iter().map(|k| k.public()).collect();
        let listed: Vec<String> = public.iter().map(|k| format!("\"{k}\"")).collect();
        let signed = working_keys_bytes(&public, needs, &expires.parse().unwrap());
        format!(
            "format = 1\nexpires = \"{expires}\"\nneeds = {needs}\nkeys = [{}]\n{}",
            listed.join(", "),
            signature_blocks(&signed, by)
        )
    }

    /// A catalogue made from `body` (everything but its signatures),
    /// signed by `by`.
    pub(crate) fn catalogue_file(body: &str, by: &[&SecretKey]) -> String {
        let (catalogue, _, _) = parse_catalogue(body.as_bytes()).unwrap();
        format!("{body}{}", signature_blocks(&catalogue_bytes(&catalogue), by))
    }

    pub(crate) fn now() -> jiff::Timestamp {
        "2026-11-29T12:00:00Z".parse().unwrap()
    }

    fn body(author: &PublicKey) -> String {
        format!(
            "format = 1\nissued = \"2026-11-29T09:00:00Z\"\n\n\
             [[plugin]]\nid = \"com.example.storage\"\nversion = \"1.2.0\"\nkind = \"component\"\npackage = \"{}\"\nauthor = \"{author}\"\n\n\
             [[withdrawn]]\nid = \"com.example.bad\"\nreason = \"It sent pictures somewhere it did not say.\"\n\n\
             [[withdrawn]]\nid = \"com.example.storage\"\nversion = \"1.0.0\"\nreason = \"It could lose a file.\"\n",
            "ab".repeat(32)
        )
    }

    fn verify(catalogue: &str, keys: &str, roots: &Roots, now: jiff::Timestamp) -> Result<Catalogue, Error> {
        verify_catalogue(catalogue.as_bytes(), keys.as_bytes(), roots, now)
    }

    #[test]
    fn a_catalogue_signed_by_a_current_working_key_is_trusted() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let catalogue = catalogue_file(&body(&author), &[&t.working]);
        let read = verify(&catalogue, &keys, &t.roots, now()).unwrap();
        assert_eq!(read.issued, "2026-11-29T09:00:00Z".parse::<jiff::Timestamp>().unwrap());
        assert_eq!(read.reviewed.len(), 1);
        assert_eq!(read.reviewed[0].author, author);
        let v = |s: &str| semver::Version::parse(s).unwrap();
        assert!(
            read.withdrawn("com.example.bad", &v("9.9.9")).is_some(),
            "every version"
        );
        assert!(read.withdrawn("com.example.storage", &v("1.0.0")).is_some());
        assert!(read.withdrawn("com.example.storage", &v("1.2.0")).is_none());
        assert_eq!(
            read.withdrawn("com.example.storage", &v("1.0.0")).unwrap().reason,
            "It could lose a file."
        );
    }

    #[test]
    fn a_catalogue_changed_after_signing_is_refused() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let catalogue = catalogue_file(&body(&author), &[&t.working]);
        for (old, new) in [
            ("version = \"1.2.0\"", "version = \"1.2.1\""),
            ("kind = \"component\"", "kind = \"native\""),
            (
                &format!("package = \"{}\"", "ab".repeat(32)),
                &format!("package = \"{}\"", "cd".repeat(32)),
            ),
            (
                "[[withdrawn]]\nid = \"com.example.bad\"",
                "[[withdrawn]]\nid = \"com.example.other\"",
            ),
            ("issued = \"2026-11-29T09:00:00Z\"", "issued = \"2026-11-30T09:00:00Z\""),
            ("reason = \"It could lose a file.\"", "reason = \"It is fine.\""),
        ] {
            let changed = catalogue.replace(old, new);
            assert_ne!(changed, catalogue, "{old}");
            let e = verify(&changed, &keys, &t.roots, now()).unwrap_err();
            assert!(e.to_string().contains("isn't signed by enough"), "{old}: {e}");
        }
        // A withdrawal taken out, to bring a plugin back.
        let start = catalogue.find("[[withdrawn]]\nid = \"com.example.bad\"").unwrap();
        let end = catalogue[start + 1..].find("[[withdrawn]]").unwrap() + start + 1;
        let without = format!("{}{}", &catalogue[..start], &catalogue[end..]);
        assert!(verify(&without, &keys, &t.roots, now()).is_err());
        // Written another way, with the same meaning, it still checks.
        let respaced = catalogue.replace("version = \"1.2.0\"", "version   =   \"1.2.0\"   # reviewed");
        verify(&respaced, &keys, &t.roots, now()).unwrap();
    }

    #[test]
    fn a_catalogue_signed_by_any_other_key_is_refused() {
        let t = team();
        let author = SecretKey::generate().unwrap();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let stranger = SecretKey::generate().unwrap();
        for by in [&stranger, &t.root, &author] {
            let catalogue = catalogue_file(&body(&author.public()), &[by]);
            assert!(verify(&catalogue, &keys, &t.roots, now()).is_err());
        }
        let unsigned = body(&author.public());
        assert!(verify(&unsigned, &keys, &t.roots, now()).is_err());
    }

    #[test]
    fn working_keys_not_signed_by_a_root_are_refused() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let catalogue = catalogue_file(&body(&author), &[&t.working]);
        let stranger = SecretKey::generate().unwrap();
        for by in [&[&stranger][..], &[&t.working][..], &[][..]] {
            let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", by);
            let e = verify(&catalogue, &keys, &t.roots, now()).unwrap_err();
            assert!(e.to_string().contains("root keys"), "{e}");
        }
        // A key slipped into a signed list.
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let added = keys.replace(
            &format!("keys = [\"{}\"]", t.working.public()),
            &format!("keys = [\"{}\", \"{}\"]", t.working.public(), stranger.public()),
        );
        assert!(verify(&catalogue, &added, &t.roots, now()).is_err());
        // An expiry pushed back.
        let later = keys.replace("2027-03-01", "2099-03-01");
        assert!(verify(&catalogue, &later, &t.roots, now()).is_err());
    }

    #[test]
    fn working_keys_stop_counting_when_they_expire() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let catalogue = catalogue_file(&body(&author), &[&t.working]);
        let at = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
        verify(&catalogue, &keys, &t.roots, at("2027-02-28T23:59:59Z")).unwrap();
        for late in ["2027-03-01T00:00:00Z", "2030-01-01T00:00:00Z"] {
            let e = verify(&catalogue, &keys, &t.roots, at(late)).unwrap_err();
            assert!(e.to_string().contains("stopped counting on 1 March 2027"), "{e}");
        }
    }

    #[test]
    fn a_second_approver_is_a_change_of_data() {
        let t = team();
        let second = SecretKey::generate().unwrap();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working, &second], 2, "2027-03-01T00:00:00Z", &[&t.root]);
        let one = catalogue_file(&body(&author), &[&t.working]);
        let e = verify(&one, &keys, &t.roots, now()).unwrap_err();
        assert!(e.to_string().contains("enough"), "{e}");
        // The same key twice is still one approver.
        let same_twice = catalogue_file(&body(&author), &[&t.working, &t.working]);
        assert!(verify(&same_twice, &keys, &t.roots, now()).is_err());
        let both = catalogue_file(&body(&author), &[&t.working, &second]);
        verify(&both, &keys, &t.roots, now()).unwrap();

        // Two root keys, both needed.
        let other_root = SecretKey::generate().unwrap();
        let roots = Roots {
            keys: vec![t.root.public(), other_root.public()],
            needs: 2,
        };
        let one_root = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        assert!(verify(&one, &one_root, &roots, now()).is_err());
        let two_roots = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root, &other_root]);
        verify(&one, &two_roots, &roots, now()).unwrap();
    }

    #[test]
    fn roots_that_trust_nothing_soundly_are_refused() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let catalogue = catalogue_file(&body(&author), &[&t.working]);
        for roots in [
            Roots { keys: vec![], needs: 0 },
            Roots {
                keys: vec![t.root.public()],
                needs: 0,
            },
            Roots {
                keys: vec![t.root.public()],
                needs: 2,
            },
        ] {
            assert!(verify(&catalogue, &keys, &roots, now()).is_err());
        }
        // A working key list that needs nobody, or more than it has.
        for needs in [0, 2] {
            let keys = keys_file(&[&t.working], needs, "2027-03-01T00:00:00Z", &[&t.root]);
            assert!(verify(&catalogue, &keys, &t.roots, now()).is_err(), "{needs}");
        }
    }

    #[test]
    fn a_catalogue_signature_is_not_a_keys_signature() {
        // The same key used as root and working key: what it signs for one
        // file must not check as the other.
        let both = SecretKey::generate().unwrap();
        let roots = Roots {
            keys: vec![both.public()],
            needs: 1,
        };
        let author = SecretKey::generate().unwrap().public();
        let catalogue = catalogue_file(&body(&author), &[&both]);
        let keys = keys_file(&[&both], 1, "2027-03-01T00:00:00Z", &[&both]);
        verify(&catalogue, &keys, &roots, now()).unwrap();
        let catalogue_sig = catalogue.split("[[signature]]").nth(1).unwrap();
        let keys_body = keys.split("[[signature]]").next().unwrap();
        let mixed = format!("{keys_body}[[signature]]{catalogue_sig}");
        assert!(verify(&catalogue, &mixed, &roots, now()).is_err());
    }

    #[test]
    fn odd_catalogues_are_refused_without_a_panic() {
        let t = team();
        let author = SecretKey::generate().unwrap().public();
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let good = body(&author);
        for bad in [
            String::new(),
            "\u{0}".into(),
            "format = 2\nissued = \"2026-11-29T09:00:00Z\"".into(),
            "format = 1".into(),
            "format = 1\nissued = \"yesterday\"".into(),
            good.replace("format = 1", "format = 1\nextra = 1"),
            good.replace("kind = \"component\"", "kind = \"plugin\""),
            good.replace("kind = \"component\"", "kind = \"component\"\nnote = \"x\""),
            good.replace("version = \"1.2.0\"", "version = \"one\""),
            good.replace("id = \"com.example.storage\"\nversion = \"1.2.0\"", "id = \"Com.Example\"\nversion = \"1.2.0\""),
            good.replace(&"ab".repeat(32), "ab"),
            good.replace(&author.to_string(), "00"),
            good.replace("reason = \"It could lose a file.\"", "reason = \"\""),
            good.replace("reason = \"It could lose a file.\"", "reason = 3"),
            format!("{good}\n[[plugin]]\nid = \"com.example.storage\"\nversion = \"1.2.0\"\nkind = \"pack\"\npackage = \"{}\"\nauthor = \"{author}\"\n", "ef".repeat(32)),
            format!("{good}\n[[signature]]\nkey = \"00\"\nsignature = \"00\"\n"),
            format!("{good}\nsignature = 1\n"),
            "x".repeat(CATALOGUE_LIMIT + 1),
        ] {
            assert!(verify(&bad, &keys, &t.roots, now()).is_err(), "{}", &bad[..bad.len().min(80)]);
        }
        for bad_keys in [
            "",
            "format = 1",
            "format = 1\nexpires = \"2027-03-01T00:00:00Z\"\nneeds = 1\nkeys = []",
        ] {
            assert!(verify(&good, bad_keys, &t.roots, now()).is_err());
        }
    }

    #[test]
    fn only_the_exact_reviewed_build_by_its_author_is_reviewed() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::package::tests::plugin(dir.path());
        crate::package::pack(&root).unwrap();
        let author = SecretKey::generate().unwrap();
        let package = crate::package::sign(&root, &author).unwrap();
        let t = team();
        let listing = |hash: &PackageHash, key: &PublicKey, kind: &str| {
            format!(
                "format = 1\nissued = \"2026-11-29T09:00:00Z\"\n[[plugin]]\nid = \"com.example.storage\"\nversion = \"1.2.0\"\nkind = \"{kind}\"\npackage = \"{hash}\"\nauthor = \"{key}\"\n"
            )
        };
        let keys = keys_file(&[&t.working], 1, "2027-03-01T00:00:00Z", &[&t.root]);
        let read = |body: String| verify(&catalogue_file(&body, &[&t.working]), &keys, &t.roots, now()).unwrap();

        assert!(read(listing(&package.hash, &author.public(), "component")).reviewed(&package));
        let other_hash = PackageHash([7; 32]);
        assert!(!read(listing(&other_hash, &author.public(), "component")).reviewed(&package));
        let other_author = SecretKey::generate().unwrap().public();
        assert!(!read(listing(&package.hash, &other_author, "component")).reviewed(&package));
        assert!(!read(listing(&package.hash, &author.public(), "native")).reviewed(&package));
        let unsigned = Package {
            signed_by: None,
            ..package.clone()
        };
        assert!(!read(listing(&package.hash, &author.public(), "component")).reviewed(&unsigned));
    }
}
