//! Publishing a gallery: what the app gives a publisher plugin, and the
//! calls that run it.
//!
//! Nothing here is offered by the app, the command line or the agent tools
//! yet. It is the Rust the Publish screen (step 5 of `docs/plugins.md`)
//! will call:
//!
//! 1. [`Gallery::prepare`]: from the backup's index, what the person chose
//!    and the template pack, make the gallery's own files and routes
//!    ([`GallerySite`]) and the [`Job`] for the publisher.
//! 2. [`World::real`]: the real network, keychain and storage, or fakes in
//!    tests.
//! 3. [`publish`], [`unpublish`] and [`status`]: run the plugin in the
//!    sandbox with all of that.
//!
//! The person's key for a plugin is saved with [`save_plugin_key`] and is
//! never read back out: only the sandbox gets it, to add to a request
//! after the request has left the plugin.

pub mod links;
pub mod password;
mod services;
mod site;

#[cfg(test)]
pub(crate) mod tests;

pub use links::GalleryLinks;
pub use services::{
    forget_plugin_key, has_plugin_key, save_plugin_key, FileState, HttpsNetwork, KeychainSecrets, Quietly, STATE_FOLDER,
};
pub use site::{template_settings, GallerySite};

use keevoro_index::{Chosen, GalleryInput, GalleryPaths, Index};
use keevoro_plugin::Pack;
use keevoro_plugin_host::{
    Audience, Job, Log, Network, Plugin, Progress, Secrets, Services, SettingValue, Shape, State,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Who may see a gallery, as the person chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    AnyoneWithLink,
    /// The scrambled form from [`password::scramble`], never the password.
    Password {
        scrambled: String,
    },
    /// Email addresses. The Cloudflare publisher refuses this for now.
    NamedPeople(Vec<String>),
}

/// Everything the person chose for one gallery.
#[derive(Debug, Clone)]
pub struct GalleryChoices {
    /// A stable name: lowercase letters, digits and hyphens.
    pub gallery: String,
    pub title: String,
    /// The owner's choices for the template's settings, by name.
    pub template_settings: BTreeMap<String, keevoro_index::SettingValue>,
    /// The person's values for the publisher's settings, by name.
    pub publisher_settings: BTreeMap<String, SettingValue>,
    pub shape: Shape,
    pub who: Who,
    /// Visitors may download originals of the chosen pictures.
    pub originals: bool,
    /// The backup's bucket.
    pub bucket: String,
    /// The collections, and pictures in them, to show.
    pub chosen: Vec<Chosen>,
    /// When the person pressed Publish, in seconds since 1970, UTC.
    pub published_unix: i64,
}

/// One gallery, ready to hand to a publisher.
#[derive(Debug, Clone)]
pub struct Gallery {
    pub job: Job,
    pub site: Arc<GallerySite>,
}

impl Gallery {
    /// Makes the gallery's files, routes and job. `link` is the gallery's
    /// own, from [`GalleryLinks`], so it is the same every time.
    pub fn prepare(index: &Index, template: &Pack, choices: &GalleryChoices, link: &str) -> crate::Result<Gallery> {
        let refused = |message: String| crate::Error {
            kind: crate::Kind::Refused,
            message,
        };
        let good_name = !choices.gallery.is_empty()
            && choices.gallery.len() <= 50
            && choices
                .gallery
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !choices.gallery.starts_with('-')
            && !choices.gallery.ends_with('-');
        if !good_name {
            return Err(refused(
                "A gallery's name can only have lowercase letters, numbers and hyphens.".into(),
            ));
        }
        let input = GalleryInput {
            title: choices.title.clone(),
            settings: template_settings(&template.package().manifest, &choices.template_settings),
            download_originals: choices.originals,
            paths: GalleryPaths::standard(choices.originals),
            published_unix: choices.published_unix,
        };
        let site = GallerySite::build(index, &choices.chosen, input, choices.originals, link).map_err(refused)?;
        let audience = match &choices.who {
            Who::AnyoneWithLink => Audience::AnyoneWithLink,
            Who::Password { scrambled } => Audience::SharedPassword {
                scrambled: scrambled.clone(),
            },
            Who::NamedPeople(people) => Audience::NamedPeople(people.clone()),
        };
        let job = Job {
            gallery: choices.gallery.clone(),
            title: choices.title.clone(),
            settings: choices.publisher_settings.clone(),
            shape: choices.shape,
            audience,
            originals: choices.originals,
            backup: choices.bucket.clone(),
            items: site.items().to_vec(),
        };
        Ok(Gallery {
            job,
            site: Arc::new(site),
        })
    }
}

/// What a publisher is given besides the gallery: the network, its keys,
/// its storage, the log and progress.
#[derive(Clone)]
pub struct World {
    pub network: Arc<dyn Network>,
    pub secrets: Arc<dyn Secrets>,
    pub state: Arc<dyn State>,
    pub log: Arc<dyn Log>,
    pub progress: Arc<dyn Progress>,
}

impl World {
    /// The real world: HTTPS through this computer's proxy, the system
    /// keychain, and the plugin's storage for this backup under `data`.
    pub fn real<S: crate::SecretStore + Send + Sync + 'static>(
        data: &Path,
        plugin: &Plugin,
        backup: &str,
        keychain: S,
        log: Arc<dyn Log>,
        progress: Arc<dyn Progress>,
    ) -> World {
        let id = &plugin.manifest().id;
        World {
            network: Arc::new(HttpsNetwork),
            secrets: Arc::new(KeychainSecrets::new(keychain, id)),
            state: Arc::new(FileState::new(data, id, backup)),
            log,
            progress,
        }
    }

    fn services(&self, template: Arc<Pack>, gallery: &Gallery) -> Services {
        Services {
            network: self.network.clone(),
            secrets: self.secrets.clone(),
            state: self.state.clone(),
            log: self.log.clone(),
            progress: self.progress.clone(),
            template,
            site: gallery.site.clone(),
        }
    }
}

fn failed(e: keevoro_plugin_host::Error) -> crate::Error {
    use keevoro_plugin_host::{Error as E, FailureKind as F};
    let kind = match &e {
        E::Failed {
            kind: F::Unreachable, ..
        } => crate::Kind::Unreachable,
        E::Failed {
            kind: F::KeyRefused | F::ServiceRefused,
            ..
        } => crate::Kind::Refused,
        _ => crate::Kind::Failed,
    };
    crate::Error {
        kind,
        message: e.to_string(),
    }
}

/// What the plugin's failure was about, when it says: `"token"` when the
/// service refused the person's key itself, so a screen can open the place
/// to give another rather than only saying so.
fn about(e: &keevoro_plugin_host::Error) -> Option<&'static str> {
    use keevoro_plugin_host::{Error as E, FailureKind as F};
    matches!(
        e,
        E::Failed {
            kind: F::KeyRefused,
            ..
        }
    )
    .then_some("token")
}

/// Why a publish did not work, and what it was about when that is known.
#[derive(Debug)]
pub struct NotPublished {
    pub error: crate::Error,
    /// `"token"`: the service refused the key the person gave.
    pub about: Option<&'static str>,
}

impl From<crate::Error> for NotPublished {
    fn from(error: crate::Error) -> Self {
        Self { error, about: None }
    }
}

/// Publishes the gallery, or updates it, and gives its address, or why not.
pub fn publish_or_why(
    plugin: &Plugin,
    template: Arc<Pack>,
    gallery: &Gallery,
    world: &World,
) -> std::result::Result<String, NotPublished> {
    plugin
        .publish(&gallery.job, &world.services(template, gallery))
        .map_err(|e| NotPublished {
            about: about(&e),
            error: failed(e),
        })
}

/// Publishes the gallery, or updates it, and gives its address.
pub fn publish(plugin: &Plugin, template: Arc<Pack>, gallery: &Gallery, world: &World) -> crate::Result<String> {
    publish_or_why(plugin, template, gallery, world).map_err(|n| n.error)
}

/// Takes the gallery down. The backup is never touched.
pub fn unpublish(plugin: &Plugin, template: Arc<Pack>, gallery: &Gallery, world: &World) -> crate::Result<()> {
    plugin
        .unpublish(&gallery.job, &world.services(template, gallery))
        .map_err(failed)
}

/// Where the gallery is now, or `None` when it is not published.
pub fn status(plugin: &Plugin, template: Arc<Pack>, gallery: &Gallery, world: &World) -> crate::Result<Option<String>> {
    plugin
        .status(&gallery.job, &world.services(template, gallery))
        .map_err(failed)
}
