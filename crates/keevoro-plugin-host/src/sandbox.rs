//! Loading a component plugin and calling it, inside its limits.
//!
//! Loading checks the package first ([`keevoro_plugin::check_package`]),
//! then reads the code and checks it is exactly the file that was packed,
//! then compiles it and checks, before anything runs, that it asks for
//! nothing beyond Keevoro's own host functions and offers what its
//! interface promises.
//!
//! Every call gets a new instance in a new store, with its own limits, and
//! the instance is thrown away when the call ends, whether it succeeded,
//! failed or was stopped. Nothing carries from one call to the next except
//! what the plugin kept through `state`.

use crate::bindings::keevoro::publisher::types as wit;
use crate::bindings::{Publisher, PublisherPre};
use crate::error::{Error, FailureKind};
use crate::imports::{Call, Stopped};
use crate::job::{settings_for, Audience, Job, SettingValue, Shape, Stored};
use crate::limits::{megabytes, Limit, Limits};
use crate::services::Services;
use keevoro_plugin::{shown, Manifest, PackageHash, PluginKind, Shown};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, UpdateDeadline};

/// The interfaces this sandbox runs, as a manifest names them.
pub const SUPPORTED_INTERFACES: &[(&str, u32)] = &[("publisher", 1)];

/// The longest address a publisher may give back.
const LONGEST_ADDRESS: usize = 2048;

/// How often the clock that stops overrunning calls ticks.
const TICK: Duration = Duration::from_millis(10);

/// The sandbox: one compiler and one set of limits, shared by every plugin
/// it loads.
#[derive(Clone)]
pub struct Sandbox {
    engine: Engine,
    limits: Limits,
}

/// A plugin that passed every check and is ready to be called.
pub struct Plugin {
    manifest: Manifest,
    hash: PackageHash,
    name: Shown,
    pre: PublisherPre<Call>,
    engine: Engine,
    limits: Limits,
}

impl std::fmt::Debug for Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugin")
            .field("id", &self.manifest.id)
            .field("version", &self.manifest.version)
            .field("package", &self.hash)
            .finish()
    }
}

impl Sandbox {
    /// Sets up the sandbox with these limits.
    pub fn new(limits: Limits) -> Result<Sandbox, Error> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.consume_fuel(true);
        config.epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|e| Error::Sandbox(e.to_string()))?;
        Ok(Sandbox { engine, limits })
    }

    /// The limits every plugin from this sandbox runs within.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Checks and loads the plugin in this folder. Nothing of the plugin
    /// runs yet.
    pub fn load(&self, dir: &Path) -> Result<Plugin, Error> {
        let package = keevoro_plugin::check_package(dir)?;
        let manifest = package.manifest;
        let name = shown(&manifest.name);
        let kind = match manifest.kind {
            PluginKind::Component => None,
            PluginKind::Pack => Some("a pack of data, which Keevoro reads rather than runs"),
            PluginKind::Native => Some("a separate program, which Keevoro starts outside the sandbox"),
        };
        if let Some(kind) = kind {
            return Err(Error::NotAComponent { name, kind });
        }
        let supported = SUPPORTED_INTERFACES
            .iter()
            .any(|(n, major)| manifest.interface.name == *n && manifest.interface.major == *major);
        if !supported {
            return Err(Error::UnsupportedInterface {
                name,
                interface: shown(&manifest.interface.to_string()).to_string(),
                supported: SUPPORTED_INTERFACES
                    .iter()
                    .map(|(n, m)| format!("{n}@{m}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            });
        }
        let cannot = |why: String| Error::CannotStart {
            name: name.clone(),
            why,
        };
        let entry = manifest
            .entry
            .clone()
            .ok_or_else(|| cannot("its plugin.toml names no file to start".into()))?;
        let listed = package
            .files
            .entries()
            .iter()
            .find(|e| e.path == entry)
            .ok_or_else(|| cannot("the file it names to start isn't one of its files".into()))?;
        if listed.size > self.limits.component_bytes {
            return Err(cannot(format!(
                "its code is bigger than the {} Keevoro loads",
                megabytes(self.limits.component_bytes)
            )));
        }
        let path: PathBuf = entry.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        let bytes = read_at_most(&path, self.limits.component_bytes).map_err(|e| {
            Error::Package(keevoro_plugin::Error::Io {
                doing: "read",
                path: shown(&entry),
                why: e.to_string(),
            })
        })?;
        // Read once and checked again here, so what runs is exactly what
        // was checked, even if the file changed after the package check.
        if blake3::hash(&bytes) != listed.hash {
            return Err(Error::Package(keevoro_plugin::Error::ChangedFile(shown(&entry))));
        }
        let component = Component::new(&self.engine, &bytes)
            .map_err(|_| cannot("its code isn't a WebAssembly component Keevoro can read".into()))?;
        let mut linker: Linker<Call> = Linker::new(&self.engine);
        Publisher::add_to_linker::<Call, HasSelf<Call>>(&mut linker, |call| call)
            .map_err(|e| Error::Sandbox(e.to_string()))?;
        let pre = linker.instantiate_pre(&component).map_err(|e| {
            cannot(format!(
                "it asks for something Keevoro doesn't give plugins ({})",
                shown(&first_line(&e))
            ))
        })?;
        let pre = PublisherPre::new(pre).map_err(|e| {
            cannot(format!(
                "it doesn't do what a {} plugin must ({})",
                manifest.interface,
                shown(&first_line(&e))
            ))
        })?;
        Ok(Plugin {
            hash: package.hash,
            name,
            pre,
            engine: self.engine.clone(),
            limits: self.limits.clone(),
            manifest,
        })
    }
}

fn first_line(e: &wasmtime::Error) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

fn read_at_most(path: &Path, most: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(most.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(std::io::Error::other("it is bigger than Keevoro loads"));
    }
    Ok(bytes)
}

impl Plugin {
    /// What the plugin says it is and needs.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The hash that stands for the whole package, as signed and listed.
    pub fn package_hash(&self) -> PackageHash {
        self.hash
    }

    /// Publishes, or updates what was published, and returns its address.
    pub fn publish(&self, job: &Job, services: &Services) -> Result<String, Error> {
        self.run(
            job,
            services,
            |p, store, job| p.call_publish(store, job),
            |answer, call| match answer {
                Ok(address) => self.address(&address),
                Err(failure) => Err(self.failure(failure, call)),
            },
        )
    }

    /// Takes down what was published. The backup is never touched.
    pub fn unpublish(&self, job: &Job, services: &Services) -> Result<(), Error> {
        self.run(
            job,
            services,
            |p, store, job| p.call_unpublish(store, job),
            |answer, call| answer.map_err(|failure| self.failure(failure, call)),
        )
    }

    /// Where the published gallery is now, or `None` when there is none.
    pub fn status(&self, job: &Job, services: &Services) -> Result<Option<String>, Error> {
        self.run(
            job,
            services,
            |p, store, job| p.call_status(store, job),
            |answer, call| match answer {
                Ok(Some(address)) => self.address(&address).map(Some),
                Ok(None) => Ok(None),
                Err(failure) => Err(self.failure(failure, call)),
            },
        )
    }

    fn run<R, T>(
        &self,
        job: &Job,
        services: &Services,
        call: impl FnOnce(&Publisher, &mut Store<Call>, &wit::Job) -> wasmtime::Result<R>,
        finish: impl FnOnce(R, &Call) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let settings = settings_for(&self.manifest, job);
        let hosts = crate::address::allowed_hosts(&self.manifest.needs.hosts, &settings);
        let keys = self.manifest.needs.keys.iter().map(|k| k.name.clone()).collect();
        let state = Call::new(&self.limits, services.clone(), hosts, keys, job.originals);
        let deadline = state.deadline();
        let most = self.limits.call_time;
        let mut store = Store::new(&self.engine, state);
        store.limiter(|call| &mut call.limiter);
        store
            .set_fuel(self.limits.fuel)
            .map_err(|e| Error::Sandbox(e.to_string()))?;
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(move |_| {
            if Instant::now() >= deadline {
                Err(wasmtime::Error::new(Stopped(Limit::Time { most })))
            } else {
                Ok(UpdateDeadline::Continue(1))
            }
        });
        let _ticker = Ticker::start(&self.engine);
        let wit_job = to_wit(job, settings);
        let bindings = self
            .pre
            .instantiate(&mut store)
            .map_err(|e| self.stopped(&store, e, true))?;
        match call(&bindings, &mut store, &wit_job) {
            Ok(answer) => finish(answer, store.data()),
            Err(e) => Err(self.stopped(&store, e, false)),
        }
    }

    /// Names what stopped a call that ended in a trap.
    fn stopped(&self, store: &Store<Call>, e: wasmtime::Error, starting: bool) -> Error {
        let name = self.name.clone();
        let limit = if let Some(Stopped(limit)) = e.downcast_ref::<Stopped>() {
            Some(limit.clone())
        } else {
            match e.downcast_ref::<wasmtime::Trap>() {
                Some(wasmtime::Trap::OutOfFuel) => Some(Limit::Work),
                Some(wasmtime::Trap::Interrupt) => Some(Limit::Time {
                    most: self.limits.call_time,
                }),
                _ => store.data().limiter.hit.clone(),
            }
        };
        match limit {
            Some(limit) => Error::Limit { name, limit },
            // Wasmtime refuses to make an instance with more parts than the
            // limiter allows, before any of the plugin runs.
            None if starting && first_line(&e).contains("limit") => Error::Limit {
                name,
                limit: Limit::Parts,
            },
            None => Error::Crashed { name },
        }
    }

    fn failure(&self, failure: wit::Failure, call: &Call) -> Error {
        Error::Failed {
            name: self.name.clone(),
            kind: match failure.kind {
                wit::FailureKind::KeyRefused => FailureKind::KeyRefused,
                wit::FailureKind::ServiceRefused => FailureKind::ServiceRefused,
                wit::FailureKind::Unreachable => FailureKind::Unreachable,
                wit::FailureKind::PluginFault => FailureKind::PluginFault,
            },
            // A sentence, not a name: long enough to say what to do.
            message: keevoro_plugin::shown_at_most(&call.scrub(&failure.message), keevoro_plugin::LONGEST_SENTENCE),
        }
    }

    /// An address a plugin gave back, if it is a secure web address.
    fn address(&self, address: &str) -> Result<String, Error> {
        let nonsense = || Error::Nonsense {
            name: self.name.clone(),
            what: "an address that isn't a secure web address",
        };
        if address.len() > LONGEST_ADDRESS {
            return Err(Error::Nonsense {
                name: self.name.clone(),
                what: "an address far too long to be real",
            });
        }
        let url = url::Url::parse(address).map_err(|_| nonsense())?;
        let ok = url.scheme() == "https"
            && matches!(url.host(), Some(url::Host::Domain(_)))
            && url.username().is_empty()
            && url.password().is_none();
        if !ok {
            return Err(nonsense());
        }
        Ok(url.to_string())
    }
}

/// Moves Wasmtime's clock on while a call runs, so a call that never
/// returns to Keevoro still reaches its deadline. Stops when dropped.
struct Ticker {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    fn start(engine: &Engine) -> Ticker {
        let (stop, stopped) = mpsc::channel::<()>();
        let engine = engine.clone();
        let thread = std::thread::Builder::new()
            .name("keevoro-plugin-clock".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(TICK) {
                    engine.increment_epoch();
                }
            })
            .ok();
        Ticker {
            stop: Some(stop),
            thread,
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn to_wit(job: &Job, settings: Vec<(String, SettingValue)>) -> wit::Job {
    let stored = |s: &Stored| wit::Stored {
        key: s.key.clone(),
        size: s.size,
        content_type: s.content_type.clone(),
    };
    wit::Job {
        gallery: job.gallery.clone(),
        title: job.title.clone(),
        settings: settings
            .into_iter()
            .map(|(name, value)| wit::Setting {
                name,
                value: match value {
                    SettingValue::Text(t) => wit::SettingValue::Text(t),
                    SettingValue::Choice(c) => wit::SettingValue::Choice(c),
                    SettingValue::Switch(on) => wit::SettingValue::Switch(on),
                },
            })
            .collect(),
        shape: match job.shape {
            Shape::Guarded => wit::Shape::Guarded,
            Shape::PublicCopy => wit::Shape::PublicCopy,
            Shape::PublicBackup => wit::Shape::PublicBackup,
        },
        audience: match &job.audience {
            Audience::AnyoneWithLink => wit::Audience::AnyoneWithLink,
            Audience::SharedPassword { scrambled } => wit::Audience::SharedPassword(scrambled.clone()),
            Audience::NamedPeople(people) => wit::Audience::NamedPeople(people.clone()),
        },
        originals: job.originals,
        backup: job.backup.clone(),
        items: job
            .items
            .iter()
            .map(|item| wit::Item {
                preview: stored(&item.preview),
                // Originals carry where and when a picture was taken, so
                // they are handed over only when the person allowed it.
                original: if job.originals {
                    item.original.as_ref().map(stored)
                } else {
                    None
                },
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Item;

    fn job(originals: bool) -> Job {
        let stored = |key: &str| Stored {
            key: key.into(),
            size: 48_210,
            content_type: "image/jpeg".into(),
        };
        Job {
            gallery: "family-photos".into(),
            title: "Family photos".into(),
            settings: Default::default(),
            shape: Shape::PublicCopy,
            audience: Audience::NamedPeople(vec!["someone@example.com".into()]),
            originals,
            backup: "family-backup".into(),
            items: vec![Item {
                preview: stored("previews/IMG_0048.webp"),
                original: Some(stored("originals/IMG_0048.jpg")),
            }],
        }
    }

    #[test]
    fn a_plugin_can_be_shared_between_threads() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Sandbox>();
        shareable::<Plugin>();
    }

    #[test]
    fn originals_are_handed_over_only_when_downloads_are_allowed() {
        let shut = to_wit(&job(false), Vec::new());
        assert!(shut.items[0].original.is_none());
        assert_eq!(shut.items[0].preview.key, "previews/IMG_0048.webp");
        let open = to_wit(&job(true), Vec::new());
        assert_eq!(
            open.items[0].original.as_ref().map(|o| o.key.as_str()),
            Some("originals/IMG_0048.jpg")
        );
        assert!(matches!(open.shape, wit::Shape::PublicCopy));
        assert!(matches!(open.audience, wit::Audience::NamedPeople(ref p) if p.len() == 1));
    }
}
