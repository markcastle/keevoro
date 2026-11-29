//! What can go wrong when loading or running a plugin, in sentences a
//! person can act on.
//!
//! Anything that came from the plugin (its name, its own failure message)
//! is passed through [`keevoro_plugin::shown`] first, so it is quoted,
//! escaped and cut short before it reaches a screen or a log.

use crate::limits::Limit;
use keevoro_plugin::Shown;

/// What kind of failure a plugin reported, so Keevoro can say what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The person's key was refused: wrong, expired or missing a
    /// permission.
    KeyRefused,
    /// The service understood and said no.
    ServiceRefused,
    /// The service could not be reached.
    Unreachable,
    /// The plugin itself went wrong.
    PluginFault,
}

/// Why a plugin could not be loaded, or a call to it did not succeed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The plugin's folder did not pass the package check.
    #[error("{0}")]
    Package(#[from] keevoro_plugin::Error),

    /// A pack or a native plugin was given to the sandbox.
    #[error("{name} isn't a plugin that runs in Keevoro's sandbox: it is {kind}.")]
    NotAComponent { name: Shown, kind: &'static str },

    /// It was made for an interface this Keevoro does not run.
    #[error("{name} was made for {interface}, which this version of Keevoro doesn't run. It runs {supported}. An update to Keevoro or to the plugin may fix this.")]
    UnsupportedInterface {
        name: Shown,
        interface: String,
        supported: String,
    },

    /// Its code could not be read or started: not a component, built for
    /// a different contract, or asking for something Keevoro never gives.
    #[error("{name} can't be started: {why}.")]
    CannotStart { name: Shown, why: String },

    /// A limit stopped it.
    #[error("{name} was stopped because it {limit}. It has been closed, and nothing else was affected.")]
    Limit { name: Shown, limit: Limit },

    /// It crashed.
    #[error("{name} went wrong and was stopped. It has been closed, and nothing else was affected.")]
    Crashed { name: Shown },

    /// It answered with something Keevoro cannot use.
    #[error("{name} gave back {what}, which Keevoro can't use.")]
    Nonsense { name: Shown, what: &'static str },

    /// It finished, and said it could not do the job. The message is the
    /// plugin's own, made safe to show.
    #[error("{name} couldn't finish: {message}")]
    Failed {
        name: Shown,
        kind: FailureKind,
        message: Shown,
    },

    /// Keevoro could not set up the sandbox itself.
    #[error("Keevoro couldn't set up the sandbox for plugins: {0}.")]
    Sandbox(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use keevoro_plugin::shown;
    use std::time::Duration;

    #[test]
    fn every_sentence_is_plain() {
        let name = || shown("Gallery");
        let all = [
            Error::NotAComponent {
                name: name(),
                kind: "a pack",
            },
            Error::UnsupportedInterface {
                name: name(),
                interface: "destination@1".into(),
                supported: "publisher@1".into(),
            },
            Error::CannotStart {
                name: name(),
                why: "it isn't a WebAssembly component".into(),
            },
            Error::Limit {
                name: name(),
                limit: Limit::Time {
                    most: Duration::from_secs(300),
                },
            },
            Error::Limit {
                name: name(),
                limit: Limit::Memory { most_bytes: 1 << 20 },
            },
            Error::Limit {
                name: name(),
                limit: Limit::Work,
            },
            Error::Limit {
                name: name(),
                limit: Limit::Parts,
            },
            Error::Crashed { name: name() },
            Error::Nonsense {
                name: name(),
                what: "an address that isn't a secure web address",
            },
            Error::Failed {
                name: name(),
                kind: FailureKind::KeyRefused,
                message: shown("The token was refused."),
            },
            Error::Sandbox("the computer ran out of memory".into()),
        ];
        for e in all {
            let said = e.to_string();
            assert!(!said.contains('\u{2014}') && !said.contains('\u{2013}'), "{said}");
            assert!(said.ends_with('.') || said.ends_with(".\""), "{said}");
            assert!(said.starts_with("\"Gallery\"") || said.starts_with("Keevoro"), "{said}");
        }
    }
}
