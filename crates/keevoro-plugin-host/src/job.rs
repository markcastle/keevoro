//! A job for a publisher: what the person chose, as Keevoro tells it to the
//! plugin.
//!
//! The types mirror `wit/publisher.wit` but are Keevoro's own, so the app
//! never handles generated code. Two rules are kept here rather than left
//! to the plugin's good manners: originals are handed over only when the
//! person allowed downloads, and settings are exactly the manifest's, each
//! with the person's value or its default.

use std::collections::BTreeMap;

/// A setting's value, as the person chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Text(String),
    Choice(String),
    Switch(bool),
}

/// How a gallery stands in front of the backup. See "The gallery" in
/// `docs/plugins.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// A small service in front of a backup that stays private. Suggested.
    Guarded,
    /// A second, public place holding copies of the chosen previews.
    PublicCopy,
    /// The backup itself made public.
    PublicBackup,
}

/// Who may see a gallery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    AnyoneWithLink,
    /// The scrambled form of a shared password, never the password itself.
    SharedPassword {
        scrambled: String,
    },
    /// Email addresses of the people who may see it.
    NamedPeople(Vec<String>),
}

/// One file in the backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// Its key in the bucket.
    pub key: String,
    pub size: u64,
    /// Such as `image/jpeg`.
    pub content_type: String,
}

/// One chosen picture or video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub preview: Stored,
    /// Given to the plugin only when [`Job::originals`] is true.
    pub original: Option<Stored>,
}

/// One job for a publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// A stable name for this gallery: lowercase letters, digits and
    /// hyphens.
    pub gallery: String,
    /// What the person called it.
    pub title: String,
    /// The person's values, by setting name. A setting left out gets its
    /// default; a name the manifest does not have is not passed on.
    pub settings: BTreeMap<String, SettingValue>,
    pub shape: Shape,
    pub audience: Audience,
    /// Visitors may download originals.
    pub originals: bool,
    /// Where the backup is, such as the bucket's name.
    pub backup: String,
    pub items: Vec<Item>,
}

/// The settings the plugin is given: every one in the manifest, in its
/// order, with the person's value when it is of the right kind, else the
/// default.
pub(crate) fn settings_for(manifest: &keevoro_plugin::Manifest, job: &Job) -> Vec<(String, SettingValue)> {
    use keevoro_plugin::SettingKind;
    manifest
        .settings
        .iter()
        .map(|s| {
            let given = job.settings.get(&s.name);
            let value = match (&s.kind, given) {
                (SettingKind::Text { .. }, Some(SettingValue::Text(t))) => SettingValue::Text(t.clone()),
                (SettingKind::Text { default }, _) => SettingValue::Text(default.clone().unwrap_or_default()),
                (SettingKind::Choice { choices, .. }, Some(SettingValue::Choice(c))) if choices.contains(c) => {
                    SettingValue::Choice(c.clone())
                }
                (SettingKind::Choice { choices, default }, _) => {
                    SettingValue::Choice(default.clone().or_else(|| choices.first().cloned()).unwrap_or_default())
                }
                (SettingKind::Switch { .. }, Some(SettingValue::Switch(on))) => SettingValue::Switch(*on),
                (SettingKind::Switch { default }, _) => SettingValue::Switch(*default),
            };
            (s.name.clone(), value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_gets_the_manifests_settings_with_values_or_defaults() {
        let manifest = keevoro_plugin::Manifest::parse(
            br#"
id = "com.example.gallery"
name = "Example gallery"
purpose = "Publishes a gallery."
version = "1.0.0"
interface = "publisher@1"
kind = "component"
entry = "plugin.wasm"
author = "Example Ltd"
licence = "MIT"

[settings]
account = { label = "Account", kind = "text" }
columns = { label = "Columns", kind = "choice", choices = ["Two", "Three"], default = "Three" }
dark = { label = "Dark", kind = "switch", default = false }
title = { label = "Title", kind = "text", default = "Our photos" }
"#,
        )
        .unwrap();
        let job = Job {
            gallery: "family-photos".into(),
            title: "Family photos".into(),
            settings: [
                ("account".to_string(), SettingValue::Text("family".into())),
                // Not one of the choices, so the default is used.
                ("columns".to_string(), SettingValue::Choice("Nine".into())),
                // The wrong kind, so the default is used.
                ("dark".to_string(), SettingValue::Text("yes".into())),
                // Not in the manifest, so not passed on.
                ("extra".to_string(), SettingValue::Switch(true)),
            ]
            .into(),
            shape: Shape::Guarded,
            audience: Audience::AnyoneWithLink,
            originals: false,
            backup: "family-backup".into(),
            items: Vec::new(),
        };
        assert_eq!(
            settings_for(&manifest, &job),
            [
                ("account".to_string(), SettingValue::Text("family".into())),
                ("columns".to_string(), SettingValue::Choice("Three".into())),
                ("dark".to_string(), SettingValue::Switch(false)),
                ("title".to_string(), SettingValue::Text("Our photos".into())),
            ]
        );
    }
}
