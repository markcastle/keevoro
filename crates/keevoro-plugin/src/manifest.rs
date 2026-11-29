//! `plugin.toml`: what a plugin says it is and what it needs.
//!
//! The manifest is read and shown to the person before any of a plugin's
//! code runs, so it is the plugin's promise. Reading it is strict on
//! purpose: a field Keevoro does not know is an error, never ignored,
//! because a misspelt `[needs]` entry that was quietly dropped would let a
//! plugin ask for less on the consent screen than it later uses.

use crate::error::Error;

/// The most `plugin.toml` may hold. A real one is a few hundred bytes.
pub const MANIFEST_LIMIT: usize = 64 * 1024;

/// What a plugin is made of, safest first. See `docs/plugins.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginKind {
    /// Data only: Keevoro reads it, nothing runs.
    Pack,
    /// A WebAssembly component, run inside Keevoro's sandbox.
    Component,
    /// A separate program that Keevoro starts. Nothing limits it.
    Native,
}

/// A plugin's manifest, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Stable for the plugin's whole life, such as `com.example.storage`.
    /// The key first trusted for an id must sign every later version.
    pub id: String,
    /// What a person calls it.
    pub name: String,
    /// One sentence for the consent screen.
    pub purpose: String,
    /// The plugin's own version.
    pub version: semver::Version,
    /// The Keevoro interface it was built for.
    pub interface: Interface,
    pub kind: PluginKind,
    /// The file Keevoro starts: none for a pack.
    pub entry: Option<String>,
    pub author: String,
    pub homepage: Option<String>,
    /// As its author declares it, such as `MIT`.
    pub licence: String,
    /// Everything it may ask Keevoro to do for it.
    pub needs: Needs,
    /// The form Keevoro draws for it, in name order.
    pub settings: Vec<Setting>,
}

/// Which Keevoro interface a plugin was built for, such as `destination@1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Interface {
    pub name: String,
    pub major: u32,
}

/// What a plugin needs Keevoro to do for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// The hosts Keevoro may reach on its behalf, and no others.
    pub hosts: Vec<Host>,
    /// The keys it may ask Keevoro to attach. It never sees their values.
    pub keys: Vec<KeyNeed>,
    /// It is handed the bytes of the files being backed up.
    pub file_contents: bool,
}

/// A host a plugin may ask Keevoro to reach.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Host {
    Exact(String),
    Pattern { setting: String, suffix: String },
}

/// A key a plugin needs, typed by the person into Keevoro's own form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyNeed {
    pub name: String,
    pub label: String,
}

/// One setting, drawn by Keevoro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub label: String,
    pub kind: SettingKind,
}

/// The kinds of setting Keevoro knows how to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    Text {
        default: Option<String>,
    },
    Choice {
        choices: Vec<String>,
        default: Option<String>,
    },
    Switch {
        default: bool,
    },
}

/// The longest a plugin's id may be.
const LONGEST_ID: usize = 100;
/// The longest a name, an author or a label may be, in characters.
const LONGEST_NAME: usize = 80;
/// The longest a purpose may be: one sentence on a consent screen.
const LONGEST_PURPOSE: usize = 160;
/// The longest a web address may be.
const LONGEST_ADDRESS: usize = 2000;
/// How many of each thing a manifest may list. Far more than any plugin
/// needs, and few enough to fit on one consent screen.
const MOST_HOSTS: usize = 32;
const MOST_KEYS: usize = 16;
const MOST_SETTINGS: usize = 32;
const MOST_CHOICES: usize = 32;

const TOP_FIELDS: &[&str] = &[
    "id",
    "name",
    "purpose",
    "version",
    "interface",
    "kind",
    "entry",
    "author",
    "homepage",
    "licence",
    "needs",
    "settings",
];
const NEEDS_FIELDS: &[&str] = &["hosts", "keys", "file_contents"];
const KEY_FIELDS: &[&str] = &["name", "label"];
const SETTING_FIELDS: &[&str] = &["label", "kind", "default", "choices"];

impl Manifest {
    /// Reads `plugin.toml` as it is on disk, and checks every rule. The
    /// first problem found is the one given back, naming its field.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, Error> {
        if bytes.len() > MANIFEST_LIMIT {
            return Err(Error::TooBig {
                what: "plugin.toml".into(),
                limit: "64 KB".into(),
            });
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Error::ManifestSyntax {
            at: String::new(),
            problem: "it isn't plain text (UTF-8)".into(),
        })?;
        let table: toml::Table = toml::from_str(text).map_err(|e| syntax(text, &e))?;
        from_table(&table)
    }
}

/// A TOML error, without the copy of the plugin's text that the TOML
/// crate puts in its own message.
fn syntax(text: &str, e: &toml::de::Error) -> Error {
    let at = match e.span() {
        Some(span) => {
            let line = text.get(..span.start).map_or(0, |before| before.matches('\n').count()) + 1;
            format!(" at line {line}")
        }
        None => String::new(),
    };
    let message = e.message().trim().trim_end_matches('.');
    let problem: String = message
        .chars()
        .take(200)
        .flat_map(|c| -> Box<dyn Iterator<Item = char>> {
            if c.is_control() || is_invisible(c) {
                Box::new(c.escape_unicode())
            } else {
                Box::new(std::iter::once(c))
            }
        })
        .collect();
    Error::ManifestSyntax { at, problem }
}

/// A field's full name, made safe to show however it was spelt.
fn field_name(prefix: &str, key: &str) -> String {
    let mut name: String = key
        .chars()
        .take(60)
        .flat_map(|c| -> Box<dyn Iterator<Item = char>> {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                Box::new(std::iter::once(c))
            } else {
                Box::new(c.escape_unicode())
            }
        })
        .collect();
    if key.chars().count() > 60 {
        name.push_str("...");
    }
    if prefix.is_empty() {
        name
    } else {
        format!("{prefix}.{name}")
    }
}

/// Refuses any field not in `known`, so nothing is quietly left out.
fn only_known(table: &toml::Table, prefix: &str, known: &[&str]) -> Result<(), Error> {
    match table.keys().find(|k| !known.contains(&k.as_str())) {
        Some(unknown) => Err(Error::manifest(
            field_name(prefix, unknown),
            "isn't a field Keevoro knows. Check its spelling: Keevoro refuses what it can't read rather than leave it out.",
        )),
        None => Ok(()),
    }
}

fn string<'t>(table: &'t toml::Table, field: &str, name: &str) -> Result<Option<&'t str>, Error> {
    match table.get(name) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(Error::manifest(field, "must be text, in quotes.")),
    }
}

fn needed<'t>(table: &'t toml::Table, field: &str, name: &str) -> Result<&'t str, Error> {
    string(table, field, name)?.ok_or_else(|| Error::manifest(field, "is missing. Every plugin needs one."))
}

fn sub_table<'t>(table: &'t toml::Table, field: &str) -> Result<Option<&'t toml::Table>, Error> {
    match table.get(field) {
        None => Ok(None),
        Some(toml::Value::Table(t)) => Ok(Some(t)),
        Some(_) => Err(Error::manifest(
            field,
            "must be a table, such as [needs] or { label = \"...\" }.",
        )),
    }
}

fn list<'t>(table: &'t toml::Table, field: &str, name: &str, most: usize) -> Result<&'t [toml::Value], Error> {
    match table.get(name) {
        None => Ok(&[]),
        Some(toml::Value::Array(items)) if items.len() > most => Err(Error::manifest(
            field,
            format!("lists more than {most}, which is more than Keevoro allows."),
        )),
        Some(toml::Value::Array(items)) => Ok(items),
        Some(_) => Err(Error::manifest(field, "must be a list, in square brackets.")),
    }
}

/// Text a person reads on a consent screen: one line, not empty, not too
/// long, nothing hidden in it.
fn plain_text(field: &str, text: &str, longest: usize) -> Result<String, Error> {
    if text.trim().is_empty() {
        return Err(Error::manifest(field, "is empty."));
    }
    if text.chars().any(|c| c.is_control() || is_invisible(c)) {
        return Err(Error::manifest(
            field,
            "holds a line break, a tab or a character that can't be seen. Write it as one plain line.",
        ));
    }
    if text.chars().count() > longest {
        return Err(Error::manifest(
            field,
            format!("is too long: at most {longest} characters."),
        ));
    }
    if text.trim() != text {
        return Err(Error::manifest(field, "starts or ends with a space."));
    }
    Ok(text.to_string())
}

fn from_table(table: &toml::Table) -> Result<Manifest, Error> {
    only_known(table, "", TOP_FIELDS)?;
    let id = plugin_id(needed(table, "id", "id")?)?;
    let name = plain_text("name", needed(table, "name", "name")?, LONGEST_NAME)?;
    let purpose = purpose(needed(table, "purpose", "purpose")?)?;
    let version = needed(table, "version", "version")?;
    let version = semver::Version::parse(version).map_err(|_| {
        Error::manifest(
            "version",
            "must be a version number such as 1.2.0 (major, minor and patch, with nothing in front).",
        )
    })?;
    let interface = interface(needed(table, "interface", "interface")?)?;
    let kind = match needed(table, "kind", "kind")? {
        "pack" => PluginKind::Pack,
        "component" => PluginKind::Component,
        "native" => PluginKind::Native,
        _ => return Err(Error::manifest("kind", "must be pack, component or native.")),
    };
    let author = plain_text("author", needed(table, "author", "author")?, LONGEST_NAME)?;
    let licence = plain_text("licence", needed(table, "licence", "licence")?, LONGEST_NAME)?;
    let homepage = string(table, "homepage", "homepage")?.map(homepage).transpose()?;
    let entry = string(table, "entry", "entry")?;
    let entry = match (kind, entry) {
        (PluginKind::Pack, Some(_)) => {
            return Err(Error::manifest(
                "entry",
                "can't be given for a pack: a pack is data, and nothing in it runs.",
            ))
        }
        (PluginKind::Pack, None) => None,
        (_, None) => {
            return Err(Error::manifest(
                "entry",
                "is missing. A component or native plugin names the file Keevoro starts.",
            ))
        }
        (_, Some(entry)) => {
            crate::package::safe_path(entry)
                .map_err(|why| Error::manifest("entry", format!("isn't a safe name: {why}.")))?;
            if kind == PluginKind::Component && !entry.ends_with(".wasm") {
                return Err(Error::manifest("entry", "must be a .wasm file for a component."));
            }
            Some(entry.to_string())
        }
    };
    let settings = settings(table)?;
    let needs = needs(table, &settings)?;
    if kind == PluginKind::Pack {
        let refuse = |field: &str| {
            Err(Error::manifest(
                field,
                "can't be asked for by a pack: a pack is data, and nothing in it runs.",
            ))
        };
        if !needs.hosts.is_empty() {
            return refuse("needs.hosts");
        }
        if !needs.keys.is_empty() {
            return refuse("needs.keys");
        }
        if needs.file_contents {
            return refuse("needs.file_contents");
        }
    }
    Ok(Manifest {
        id,
        name,
        purpose,
        version,
        interface,
        kind,
        entry,
        author,
        homepage,
        licence,
        needs,
        settings,
    })
}

/// A reverse-domain id such as `com.example.storage`: lowercase ASCII
/// only, so no two ids can look alike.
fn plugin_id(id: &str) -> Result<String, Error> {
    let refuse = || {
        Error::manifest(
            "id",
            "must be a reverse domain name such as com.example.storage: lowercase letters, digits and hyphens, in at least two parts, each starting with a letter.",
        )
    };
    if id.len() > LONGEST_ID {
        return Err(Error::manifest(
            "id",
            format!("is too long: at most {LONGEST_ID} characters."),
        ));
    }
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() < 2 {
        return Err(refuse());
    }
    for part in parts {
        let starts_with_letter = part.starts_with(|c: char| c.is_ascii_lowercase());
        let all_allowed = part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !starts_with_letter || !all_allowed || part.ends_with('-') || part.len() > 63 {
            return Err(refuse());
        }
    }
    Ok(id.to_string())
}

fn purpose(text: &str) -> Result<String, Error> {
    let purpose = plain_text("purpose", text, LONGEST_PURPOSE)?;
    if !purpose.ends_with('.') {
        return Err(Error::manifest(
            "purpose",
            "must be one sentence, ending with a full stop.",
        ));
    }
    Ok(purpose)
}

fn interface(text: &str) -> Result<Interface, Error> {
    let refuse = || {
        Error::manifest(
            "interface",
            "must name a Keevoro interface and its version, such as destination@1.",
        )
    };
    let (name, major) = text.split_once('@').ok_or_else(refuse)?;
    let name_ok = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        && !name.ends_with('-')
        && name.len() <= 40;
    if !name_ok || major.is_empty() || !major.chars().all(|c| c.is_ascii_digit()) {
        return Err(refuse());
    }
    let major: u32 = major.parse().map_err(|_| refuse())?;
    Ok(Interface {
        name: name.to_string(),
        major,
    })
}

fn homepage(text: &str) -> Result<String, Error> {
    let refuse = || Error::manifest("homepage", "must be a web address starting with https://.");
    if text.len() > LONGEST_ADDRESS {
        return Err(Error::manifest(
            "homepage",
            format!("is too long: at most {LONGEST_ADDRESS} characters."),
        ));
    }
    let rest = text.strip_prefix("https://").ok_or_else(refuse)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    if !host_ok
        || text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))
    {
        return Err(refuse());
    }
    Ok(text.to_string())
}

/// A name in code, for a key or a setting: `token`, `account_name`.
fn code_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.len() <= 32
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn needs(table: &toml::Table, settings: &[Setting]) -> Result<Needs, Error> {
    let Some(needs) = sub_table(table, "needs")? else {
        return Ok(Needs::default());
    };
    only_known(needs, "needs", NEEDS_FIELDS)?;
    let mut hosts = Vec::new();
    for item in list(needs, "needs.hosts", "hosts", MOST_HOSTS)? {
        let toml::Value::String(text) = item else {
            return Err(Error::manifest(
                "needs.hosts",
                "must be a list of host names, each in quotes.",
            ));
        };
        let host = host(text, settings)?;
        if hosts.contains(&host) {
            return Err(Error::manifest(
                "needs.hosts",
                format!("lists {} twice.", crate::shown(text)),
            ));
        }
        hosts.push(host);
    }
    let mut keys: Vec<KeyNeed> = Vec::new();
    for item in list(needs, "needs.keys", "keys", MOST_KEYS)? {
        let toml::Value::Table(key) = item else {
            return Err(Error::manifest(
                "needs.keys",
                "must be a list of keys, each such as { name = \"token\", label = \"Access token\" }.",
            ));
        };
        only_known(key, "needs.keys", KEY_FIELDS)?;
        let name = needed(key, "needs.keys.name", "name")?;
        if !code_name(name) {
            return Err(Error::manifest(
                "needs.keys.name",
                "must be a short name in lowercase letters, digits and underscores, such as token.",
            ));
        }
        if keys.iter().any(|k| k.name == name) {
            return Err(Error::manifest(
                "needs.keys.name",
                format!("names the key {name} twice."),
            ));
        }
        let label = plain_text(
            "needs.keys.label",
            needed(key, "needs.keys.label", "label")?,
            LONGEST_NAME,
        )?;
        keys.push(KeyNeed {
            name: name.to_string(),
            label,
        });
    }
    let file_contents = match needs.get("file_contents") {
        None => false,
        Some(toml::Value::Boolean(yes)) => *yes,
        Some(_) => return Err(Error::manifest("needs.file_contents", "must be true or false.")),
    };
    Ok(Needs {
        hosts,
        keys,
        file_contents,
    })
}

/// An exact host name such as `api.example.com`, or the one pattern
/// Keevoro understands, `{setting}.storage.example.com`, whose first part
/// the person fills in with a text setting.
fn host(text: &str, settings: &[Setting]) -> Result<Host, Error> {
    let field = "needs.hosts";
    if let Some(rest) = text.strip_prefix('{') {
        let (setting, suffix) = rest
            .split_once("}.")
            .ok_or_else(|| Error::manifest(field, format!("has {}, which isn't a host pattern Keevoro understands. A pattern is {{setting}} and then a host name, such as {{account}}.storage.example.com.", crate::shown(text))))?;
        if !code_name(setting) {
            return Err(Error::manifest(
                field,
                format!("has {}, whose {{...}} doesn't name a setting.", crate::shown(text)),
            ));
        }
        match settings.iter().find(|s| s.name == setting) {
            Some(Setting {
                kind: SettingKind::Text { .. },
                ..
            }) => {}
            Some(_) => {
                return Err(Error::manifest(
                    field,
                    format!(
                        "fills {} from the setting {setting}, which isn't a text setting.",
                        crate::shown(text)
                    ),
                ))
            }
            None => {
                return Err(Error::manifest(
                    field,
                    format!(
                        "fills {} from {setting}, which isn't one of its settings.",
                        crate::shown(text)
                    ),
                ))
            }
        }
        exact_host(suffix, text)?;
        return Ok(Host::Pattern {
            setting: setting.to_string(),
            suffix: suffix.to_string(),
        });
    }
    exact_host(text, text)?;
    Ok(Host::Exact(text.to_string()))
}

/// Checks a whole host name: lowercase letters, digits and hyphens, at
/// least two parts, and not a number (so never an IP address).
fn exact_host(name: &str, as_written: &str) -> Result<(), Error> {
    let refuse = |why: &str| {
        Err(Error::manifest(
            "needs.hosts",
            format!("has {}, which {why}.", crate::shown(as_written)),
        ))
    };
    if name.contains('*') {
        return refuse("is a wildcard. Name each host exactly");
    }
    if name.contains(':') || name.contains('/') {
        return refuse("isn't a plain host name. Leave out https://, any port and any path");
    }
    if name.len() > 253 {
        return refuse("is too long for a host name");
    }
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() < 2 {
        return refuse("isn't a full host name, such as api.example.com");
    }
    for part in &parts {
        let ok = !part.is_empty()
            && part.len() <= 63
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !part.starts_with('-')
            && !part.ends_with('-');
        if !ok {
            return refuse(
                "isn't a host name. Use lowercase letters, digits and hyphens, with xn-- for other alphabets",
            );
        }
    }
    if parts.last().is_some_and(|tld| tld.chars().all(|c| c.is_ascii_digit())) {
        return refuse("is an IP address. Name the host instead");
    }
    Ok(())
}

fn settings(table: &toml::Table) -> Result<Vec<Setting>, Error> {
    let Some(settings) = sub_table(table, "settings")? else {
        return Ok(Vec::new());
    };
    if settings.len() > MOST_SETTINGS {
        return Err(Error::manifest(
            "settings",
            format!("has more than {MOST_SETTINGS}, which is more than Keevoro allows."),
        ));
    }
    let mut found = Vec::new();
    for (name, value) in settings {
        let field = field_name("settings", name);
        if !code_name(name) {
            return Err(Error::manifest(
                field,
                "must be a short name in lowercase letters, digits and underscores, such as folder.",
            ));
        }
        let toml::Value::Table(setting) = value else {
            return Err(Error::manifest(
                field,
                "must be a table, such as { label = \"Folder\", kind = \"text\" }.",
            ));
        };
        only_known(setting, &field, SETTING_FIELDS)?;
        let label = plain_text(
            &format!("{field}.label"),
            needed(setting, &format!("{field}.label"), "label")?,
            LONGEST_NAME,
        )?;
        let kind_field = format!("{field}.kind");
        let default_field = format!("{field}.default");
        let choices_field = format!("{field}.choices");
        let kind = match needed(setting, &kind_field, "kind")? {
            "text" => {
                no_choices(setting, &choices_field)?;
                let default = string(setting, &default_field, "default")?
                    .map(|d| plain_text(&default_field, d, LONGEST_ADDRESS))
                    .transpose()?;
                SettingKind::Text { default }
            }
            "switch" => {
                no_choices(setting, &choices_field)?;
                let default = match setting.get("default") {
                    None => false,
                    Some(toml::Value::Boolean(yes)) => *yes,
                    Some(_) => return Err(Error::manifest(default_field, "must be true or false for a switch.")),
                };
                SettingKind::Switch { default }
            }
            "choice" => {
                let mut choices: Vec<String> = Vec::new();
                for item in list(setting, &choices_field, "choices", MOST_CHOICES)? {
                    let toml::Value::String(choice) = item else {
                        return Err(Error::manifest(
                            choices_field,
                            "must be a list of choices, each in quotes.",
                        ));
                    };
                    let choice = plain_text(&choices_field, choice, LONGEST_NAME)?;
                    if choices.contains(&choice) {
                        return Err(Error::manifest(
                            choices_field,
                            format!("lists {} twice.", crate::shown(&choice)),
                        ));
                    }
                    choices.push(choice);
                }
                if choices.is_empty() {
                    return Err(Error::manifest(choices_field, "must list at least one choice."));
                }
                let default = string(setting, &default_field, "default")?;
                if let Some(default) = default {
                    if !choices.iter().any(|c| c == default) {
                        return Err(Error::manifest(default_field, "must be one of its choices."));
                    }
                }
                SettingKind::Choice {
                    choices,
                    default: default.map(str::to_string),
                }
            }
            _ => return Err(Error::manifest(kind_field, "must be text, choice or switch.")),
        };
        found.push(Setting {
            name: name.clone(),
            label,
            kind,
        });
    }
    // Always in the same order, whatever order they were written in.
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn no_choices(setting: &toml::Table, field: &str) -> Result<(), Error> {
    if setting.contains_key("choices") {
        return Err(Error::manifest(field, "are only for a setting of kind choice."));
    }
    Ok(())
}

impl std::fmt::Display for Interface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{}", self.name, self.major)
    }
}

impl std::fmt::Display for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Host::Exact(name) => f.write_str(name),
            Host::Pattern { setting, suffix } => write!(f, "{{{setting}}}.{suffix}"),
        }
    }
}

/// Characters that show nothing but change how text reads: zero widths
/// and the marks that reverse text. A name holding one can look like
/// another.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A manifest like the one in `docs/plugins.md`, made up.
    pub(crate) const GOOD: &str = r#"
id = "com.example.storage"
name = "Example Storage"
purpose = "Backs up to a folder in your Example Storage account."
version = "1.2.0"
interface = "destination@1"
kind = "component"
entry = "plugin.wasm"
author = "Example Ltd"
homepage = "https://example.com/keevoro-storage"
licence = "MIT"

[needs]
hosts = ["api.example.com", "{account}.storage.example.com"]
keys = [{ name = "token", label = "Example access token" }]
file_contents = true

[settings]
folder = { label = "Folder in Example Storage", kind = "text", default = "/Keevoro" }
account = { label = "Account name", kind = "text" }
size = { label = "Picture size", kind = "choice", choices = ["Small", "Large"], default = "Large" }
quick = { label = "Send quickly", kind = "switch", default = true }
"#;

    fn parse(text: &str) -> Result<Manifest, Error> {
        Manifest::parse(text.as_bytes())
    }

    /// The good manifest with one line replaced, or a line added when
    /// `old` is empty.
    fn with(old: &str, new: &str) -> String {
        if old.is_empty() {
            return format!("{new}\n{GOOD}");
        }
        assert!(GOOD.contains(old), "{old}");
        GOOD.replacen(old, new, 1)
    }

    /// The field an error names, and the error as a person reads it.
    fn refused(text: &str) -> (String, String) {
        match parse(text) {
            Err(e @ Error::Manifest { .. }) => {
                let said = e.to_string();
                let Error::Manifest { field, .. } = e else {
                    unreachable!()
                };
                (field, said)
            }
            Err(e @ Error::ManifestSyntax { .. }) => ("(syntax)".into(), e.to_string()),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    fn refuses(text: &str, field: &str) -> String {
        let (named, said) = refused(text);
        assert_eq!(named, field, "{said}");
        assert!(said.ends_with('.'), "{said}");
        assert!(!said.contains('\u{2014}'), "{said}");
        said
    }

    #[test]
    fn a_good_manifest_is_read_in_full() {
        let m = parse(GOOD).unwrap();
        assert_eq!(m.id, "com.example.storage");
        assert_eq!(m.name, "Example Storage");
        assert_eq!(m.version, semver::Version::new(1, 2, 0));
        assert_eq!(
            m.interface,
            Interface {
                name: "destination".into(),
                major: 1
            }
        );
        assert_eq!(m.kind, PluginKind::Component);
        assert_eq!(m.entry.as_deref(), Some("plugin.wasm"));
        assert_eq!(m.homepage.as_deref(), Some("https://example.com/keevoro-storage"));
        assert_eq!(
            m.needs.hosts,
            vec![
                Host::Exact("api.example.com".into()),
                Host::Pattern {
                    setting: "account".into(),
                    suffix: "storage.example.com".into()
                }
            ]
        );
        assert_eq!(m.needs.hosts[1].to_string(), "{account}.storage.example.com");
        assert_eq!(
            m.needs.keys,
            vec![KeyNeed {
                name: "token".into(),
                label: "Example access token".into()
            }]
        );
        assert!(m.needs.file_contents);
        let names: Vec<&str> = m.settings.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["account", "folder", "quick", "size"],
            "settings come in a fixed order"
        );
        assert_eq!(
            m.settings[3].kind,
            SettingKind::Choice {
                choices: vec!["Small".into(), "Large".into()],
                default: Some("Large".into())
            }
        );
        assert_eq!(m.settings[2].kind, SettingKind::Switch { default: true });
    }

    #[test]
    fn the_smallest_manifest_needs_nothing() {
        let m = parse(
            r#"
id = "com.example.look"
name = "Example look"
purpose = "A calm look for a gallery."
version = "0.1.0"
interface = "gallery-template@1"
kind = "pack"
author = "Example Ltd"
licence = "MIT OR Apache-2.0"
"#,
        )
        .unwrap();
        assert_eq!(m.kind, PluginKind::Pack);
        assert_eq!(m.needs, Needs::default());
        assert!(m.settings.is_empty() && m.homepage.is_none() && m.entry.is_none());
    }

    #[test]
    fn every_field_that_must_be_there_is_named_when_it_is_not() {
        for field in [
            "id",
            "name",
            "purpose",
            "version",
            "interface",
            "kind",
            "author",
            "licence",
        ] {
            let text: String = GOOD
                .lines()
                .filter(|l| !l.starts_with(&format!("{field} =")))
                .collect::<Vec<_>>()
                .join("\n");
            let said = refuses(&text, field);
            assert!(said.contains("missing"), "{said}");
        }
    }

    #[test]
    fn a_field_keevoro_does_not_know_is_refused_wherever_it_is() {
        refuses(&with("", "colour = \"blue\""), "colour");
        let said = refuses(
            &with("hosts = [", "hostz = [\"api.example.com\"]\nhosts = ["),
            "needs.hostz",
        );
        assert!(said.contains("spelling"), "{said}");
        refuses(
            &with(
                "label = \"Example access token\"",
                "label = \"Example access token\", scope = \"all\"",
            ),
            "needs.keys.scope",
        );
        refuses(
            &with(
                "kind = \"switch\", default = true",
                "kind = \"switch\", default = true, hidden = true",
            ),
            "settings.quick.hidden",
        );
        refuses(&with("[needs]", "[extras]\nthing = 1\n[needs]"), "extras");
    }

    #[test]
    fn a_strange_field_name_is_shown_safely() {
        let (field, said) = refused(&with("", "\"bad\\u202ename\" = 1"));
        assert!(!said.contains('\u{202e}'), "{said}");
        assert!(field.contains("202e"), "{field}");
    }

    #[test]
    fn a_field_of_the_wrong_type_is_named() {
        refuses(&with("name = \"Example Storage\"", "name = 3"), "name");
        refuses(
            &with("file_contents = true", "file_contents = \"yes\""),
            "needs.file_contents",
        );
        refuses(
            &with(
                "hosts = [\"api.example.com\", \"{account}.storage.example.com\"]",
                "hosts = \"api.example.com\"",
            ),
            "needs.hosts",
        );
        let top = GOOD.split("[needs]").next().unwrap();
        refuses(&format!("{top}needs = 1\n"), "needs");
        refuses(&format!("{top}settings = []\n"), "settings");
        refuses(&with("folder = {", "folder = 1\nfolder2 = {"), "settings.folder");
    }

    #[test]
    fn an_id_is_lowercase_reverse_domain_and_plain_ascii() {
        for good in ["com.example.storage", "org.example.raw-decoder", "uk.co.example.x2"] {
            parse(&with("id = \"com.example.storage\"", &format!("id = \"{good}\""))).unwrap();
        }
        for bad in [
            "",
            "storage",
            "Com.Example.Storage",
            "com..example",
            ".com.example",
            "com.example.",
            "com.-example.x",
            "com.example-.x",
            "com.2example.x",
            "com.example.stor age",
            "com/example/storage",
            "com.ex\u{0430}mple.storage", // a Cyrillic "a"
            "com.example.storage\u{200b}",
            "\u{ff43}om.example.storage", // a full-width "c"
        ] {
            refuses(&with("id = \"com.example.storage\"", &format!("id = \"{bad}\"")), "id");
        }
        let long = format!("com.example.{}", "a".repeat(200));
        refuses(&with("id = \"com.example.storage\"", &format!("id = \"{long}\"")), "id");
    }

    #[test]
    fn text_fields_are_short_single_lines_with_nothing_hidden() {
        for (field, line) in [
            ("name", "name = \"Example Storage\""),
            ("author", "author = \"Example Ltd\""),
            ("licence", "licence = \"MIT\""),
        ] {
            let key = line.split(' ').next().unwrap();
            refuses(&with(line, &format!("{key} = \"\"")), field);
            refuses(&with(line, &format!("{key} = \"   \"")), field);
            refuses(&with(line, &format!("{key} = \"Two\\nlines\"")), field);
            refuses(&with(line, &format!("{key} = \"Tab\\there\"")), field);
            refuses(&with(line, &format!("{key} = \"Back\\u202ewards\"")), field);
            refuses(&with(line, &format!("{key} = \"{}\"", "x".repeat(5000))), field);
        }
        // A person's or a company's name may be in any script.
        parse(&with("author = \"Example Ltd\"", "author = \"\u{c9}tude Exemple\"")).unwrap();
    }

    #[test]
    fn the_purpose_is_one_sentence() {
        let line = "purpose = \"Backs up to a folder in your Example Storage account.\"";
        refuses(&with(line, "purpose = \"Backs up\""), "purpose");
        refuses(&with(line, "purpose = \"Backs up.\\nThen more.\""), "purpose");
        refuses(
            &with(line, &format!("purpose = \"{}.\"", "word ".repeat(100))),
            "purpose",
        );
        parse(&with(line, "purpose = \"Shows your pictures as a website.\"")).unwrap();
    }

    #[test]
    fn the_version_is_semver() {
        let line = "version = \"1.2.0\"";
        for bad in ["1.2", "v1.2.0", "one", "1.2.0.0", ""] {
            refuses(&with(line, &format!("version = \"{bad}\"")), "version");
        }
        let m = parse(&with(line, "version = \"2.0.0-beta.1\"")).unwrap();
        assert_eq!(m.version.to_string(), "2.0.0-beta.1");
    }

    #[test]
    fn the_interface_is_a_name_and_a_major_version() {
        let line = "interface = \"destination@1\"";
        for bad in [
            "destination",
            "destination@",
            "@1",
            "destination@one",
            "Destination@1",
            "destination@1.2",
            "dest ination@1",
            "destination@-1",
            "destination@99999999999",
        ] {
            refuses(&with(line, &format!("interface = \"{bad}\"")), "interface");
        }
        let m = parse(&with(line, "interface = \"publisher@2\"")).unwrap();
        assert_eq!(m.interface.to_string(), "publisher@2");
    }

    #[test]
    fn the_kind_is_one_of_three() {
        refuses(&with("kind = \"component\"", "kind = \"script\""), "kind");
        refuses(&with("kind = \"component\"", "kind = \"Component\""), "kind");
        let m = parse(&with("kind = \"component\"", "kind = \"native\"")).unwrap();
        assert_eq!(m.kind, PluginKind::Native);
    }

    #[test]
    fn code_needs_an_entry_and_a_pack_has_none() {
        let no_entry = with("entry = \"plugin.wasm\"\n", "");
        refuses(&no_entry, "entry");
        refuses(&with("entry = \"plugin.wasm\"", "entry = \"plugin.exe\""), "entry");
        for bad in [
            "../plugin.wasm",
            "/plugin.wasm",
            "C:/plugin.wasm",
            "bin\\\\plugin.wasm",
            "./plugin.wasm",
            "",
        ] {
            refuses(&with("entry = \"plugin.wasm\"", &format!("entry = \"{bad}\"")), "entry");
        }
        let native = with("kind = \"component\"", "kind = \"native\"").replace("plugin.wasm", "bin/example-storage");
        assert_eq!(parse(&native).unwrap().entry.as_deref(), Some("bin/example-storage"));
    }

    #[test]
    fn a_pack_declares_no_hosts_no_keys_no_entry_and_reads_no_files() {
        let pack = with("kind = \"component\"", "kind = \"pack\"");
        refuses(&pack, "entry");
        let pack = pack.replace("entry = \"plugin.wasm\"\n", "");
        refuses(&pack, "needs.hosts");
        let pack = pack.replace("hosts = [\"api.example.com\", \"{account}.storage.example.com\"]\n", "");
        refuses(&pack, "needs.keys");
        let pack = pack.replace("keys = [{ name = \"token\", label = \"Example access token\" }]\n", "");
        refuses(&pack, "needs.file_contents");
        let pack = pack.replace("file_contents = true\n", "");
        parse(&pack).unwrap();
    }

    #[test]
    fn the_homepage_is_https() {
        let line = "homepage = \"https://example.com/keevoro-storage\"";
        for bad in [
            "http://example.com",
            "example.com",
            "https://",
            "https:///x",
            "ftp://example.com",
            "https://user@example.com/",
            "https://exa mple.com",
            "javascript:alert(1)",
        ] {
            refuses(&with(line, &format!("homepage = \"{bad}\"")), "homepage");
        }
        refuses(
            &with(
                line,
                &format!("homepage = \"https://example.com/{}\"", "a".repeat(3000)),
            ),
            "homepage",
        );
    }

    #[test]
    fn hosts_are_exact_lowercase_names() {
        let line = "hosts = [\"api.example.com\", \"{account}.storage.example.com\"]";
        for bad in [
            "*.example.com",
            "api.*.com",
            "API.example.com",
            "192.168.1.20",
            "10.0.0.1",
            "[::1]",
            "::1",
            "api.example.com:443",
            "https://api.example.com",
            "api.example.com/path",
            "localhost",
            "api..example.com",
            "-api.example.com",
            "api-.example.com",
            "api.example.com.",
            "\u{0430}pi.example.com",
            "api.example.123",
            "",
        ] {
            refuses(&with(line, &format!("hosts = [\"{bad}\"]")), "needs.hosts");
        }
        let long = format!("{}.example.com", "a".repeat(64));
        refuses(&with(line, &format!("hosts = [\"{long}\"]")), "needs.hosts");
        refuses(
            &with(line, "hosts = [\"api.example.com\", \"api.example.com\"]"),
            "needs.hosts",
        );
        let many: Vec<String> = (0..40).map(|n| format!("\"h{n}.example.com\"")).collect();
        refuses(&with(line, &format!("hosts = [{}]", many.join(", "))), "needs.hosts");
        parse(&with(line, "hosts = [\"xn--bcher-kva.example\"]")).unwrap();
    }

    #[test]
    fn a_host_pattern_fills_its_first_part_from_a_text_setting() {
        let line = "hosts = [\"api.example.com\", \"{account}.storage.example.com\"]";
        // Not a setting.
        refuses(&with(line, "hosts = [\"{nobody}.storage.example.com\"]"), "needs.hosts");
        // A setting, but not text.
        refuses(&with(line, "hosts = [\"{quick}.storage.example.com\"]"), "needs.hosts");
        for bad in [
            "{account}",
            "{account}.com",
            "x{account}.storage.example.com",
            "api.{account}.example.com",
            "{account}{account}.example.com",
            "{acc ount}.example.com",
            "{}.example.com",
            "{account.storage.example.com",
        ] {
            refuses(&with(line, &format!("hosts = [\"{bad}\"]")), "needs.hosts");
        }
    }

    #[test]
    fn keys_are_named_once_with_a_label() {
        let line = "keys = [{ name = \"token\", label = \"Example access token\" }]";
        refuses(&with(line, "keys = [{ name = \"token\" }]"), "needs.keys.label");
        refuses(&with(line, "keys = [{ label = \"Token\" }]"), "needs.keys.name");
        refuses(
            &with(line, "keys = [{ name = \"Token!\", label = \"Token\" }]"),
            "needs.keys.name",
        );
        refuses(
            &with(
                line,
                "keys = [{ name = \"token\", label = \"A\" }, { name = \"token\", label = \"B\" }]",
            ),
            "needs.keys.name",
        );
        refuses(&with(line, "keys = [\"token\"]"), "needs.keys");
        refuses(
            &with(line, "keys = [{ name = \"token\", label = \"\" }]"),
            "needs.keys.label",
        );
    }

    #[test]
    fn settings_are_described_as_data_keevoro_can_draw() {
        let line = "quick = { label = \"Send quickly\", kind = \"switch\", default = true }";
        refuses(
            &with(line, "quick = { label = \"Send quickly\", kind = \"slider\" }"),
            "settings.quick.kind",
        );
        refuses(&with(line, "quick = { kind = \"switch\" }"), "settings.quick.label");
        refuses(
            &with(line, "quick = { label = \"Send quickly\" }"),
            "settings.quick.kind",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"switch\", default = \"yes\" }",
            ),
            "settings.quick.default",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"switch\", choices = [\"a\"] }",
            ),
            "settings.quick.choices",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"text\", default = 3 }",
            ),
            "settings.quick.default",
        );
        refuses(
            &with(line, "quick = { label = \"Send quickly\", kind = \"choice\" }"),
            "settings.quick.choices",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"choice\", choices = [] }",
            ),
            "settings.quick.choices",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"choice\", choices = [\"a\", \"a\"] }",
            ),
            "settings.quick.choices",
        );
        refuses(
            &with(
                line,
                "quick = { label = \"Send quickly\", kind = \"choice\", choices = [\"a\", \"b\"], default = \"c\" }",
            ),
            "settings.quick.default",
        );
        refuses(
            &with(line, "Quick = { label = \"Send quickly\", kind = \"switch\" }"),
            "settings.Quick",
        );
        let m = parse(&with(line, "quick = { label = \"Send quickly\", kind = \"switch\" }")).unwrap();
        let quick = m.settings.iter().find(|s| s.name == "quick").unwrap();
        assert_eq!(quick.kind, SettingKind::Switch { default: false });
    }

    #[test]
    fn a_key_written_twice_is_refused() {
        let (_, said) = refused(&with("", "name = \"Other\""));
        assert!(said.contains("plugin.toml can't be read"), "{said}");
        assert!(said.contains("line"), "{said}");
        refused(&with("[settings]", "[needs]\nhosts = []\n[settings]"));
    }

    #[test]
    fn what_is_not_toml_or_not_text_is_refused_without_a_panic() {
        for bad in [
            &b"\xff\xfe\x00"[..],
            b"id = ",
            b"[[[[",
            b"id = \"a\" id = \"b\"",
            b"\x00",
            b"",
            b"= 1",
        ] {
            assert!(Manifest::parse(bad).is_err(), "{bad:?}");
        }
        let deep = format!("x = {}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert!(parse(&deep).is_err());
        let deep = format!("x = {}1{}", "{ a = ".repeat(5_000), " }".repeat(5_000));
        assert!(parse(&deep).is_err());
    }

    #[test]
    fn a_huge_manifest_is_refused_before_it_is_read() {
        let huge = format!("{GOOD}\n# {}\n", "x".repeat(MANIFEST_LIMIT));
        match parse(&huge) {
            Err(Error::TooBig { what, .. }) => assert_eq!(what, "plugin.toml"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn odd_manifests_never_panic() {
        // A rough fuzz: every manifest made by cutting the good one short,
        // and by swapping each character for an awkward one.
        for end in 0..GOOD.len() {
            if GOOD.is_char_boundary(end) {
                let _ = parse(&GOOD[..end]);
            }
        }
        for (i, _) in GOOD.char_indices().step_by(3) {
            for odd in ['\u{0}', '"', '\'', '[', '{', '\n', '\u{202e}', '\u{ff21}', '='] {
                let mut text = GOOD.to_string();
                text.replace_range(
                    i..i + GOOD[i..].chars().next().map_or(0, char::len_utf8),
                    &odd.to_string(),
                );
                let _ = parse(&text);
            }
        }
    }
}
