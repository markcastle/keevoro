//! What can go wrong with a plugin, in sentences a person can act on.
//!
//! Every refusal says what was wrong and, where it can, what to do about
//! it. Anything taken from the plugin itself (a file name, a field) is
//! shown through [`shown`], so a hostile plugin cannot put control
//! characters or a screenful of text into Keevoro's words.

use std::fmt;

/// Something about a plugin that Keevoro will not accept, or could not
/// read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// `plugin.toml` is not right. `field` is its name as written there,
    /// such as `needs.hosts`, so the author knows where to look.
    #[error("In plugin.toml, `{field}` {problem}")]
    Manifest { field: String, problem: String },

    /// `plugin.toml` is not TOML at all, or not text.
    #[error("plugin.toml can't be read{at}: {problem}.")]
    ManifestSyntax { at: String, problem: String },

    /// The folder has no `plugin.toml`.
    #[error("There's no plugin.toml in {0}, so it isn't a plugin's folder.")]
    NotAPlugin(Shown),

    /// The folder has no `files.toml` yet.
    #[error("This plugin has no list of its files (files.toml) yet, so it hasn't been packed.")]
    NotPacked,

    /// The list of files (`files.toml`) cannot be read as one.
    #[error("files.toml isn't a list Keevoro can read: {0}")]
    FileList(String),

    /// A file the list names is not there.
    #[error(
        "{0} is in the list of files but isn't in the plugin. It may have been removed after the plugin was packed."
    )]
    MissingFile(Shown),

    /// A file is there that the list does not name.
    #[error("{0} is in the plugin but not in its list of files. It may have been added after the plugin was packed.")]
    ExtraFile(Shown),

    /// A file is not the one the list describes.
    #[error("{0} has changed since the plugin was packed.")]
    ChangedFile(Shown),

    /// A name that could reach outside the plugin's folder, or that would
    /// mean something different on another computer.
    #[error("{path} can't be part of a plugin: {why}.")]
    UnsafePath { path: Shown, why: &'static str },

    /// Two names that one computer or another would treat as the same.
    #[error("{0} and {1} differ only in capital letters, which some computers treat as the same file.")]
    CaseClash(Shown, Shown),

    /// Too much of something: a sign of a mistake, or of a plugin meant to
    /// wear Keevoro out.
    #[error("{what} is too big: Keevoro reads at most {limit}.")]
    TooBig { what: String, limit: String },

    /// A file or folder could not be read or written.
    #[error("Couldn't {doing} {path}: {why}.")]
    Io {
        doing: &'static str,
        path: Shown,
        why: String,
    },

    /// A signature, a key or the file holding them is not right.
    #[error("{0}")]
    Signature(String),

    /// The catalogue, or the keys that signed it, are not to be trusted.
    #[error("{0}")]
    Catalogue(String),

    /// A pack holds something a pack of its kind may not, or is not a
    /// pack at all.
    #[error("{0}")]
    Pack(String),
}

impl Error {
    pub(crate) fn manifest(field: impl Into<String>, problem: impl Into<String>) -> Self {
        Error::Manifest {
            field: field.into(),
            problem: problem.into(),
        }
    }

    pub(crate) fn io(doing: &'static str, path: &std::path::Path, e: &std::io::Error) -> Self {
        Error::Io {
            doing,
            path: shown(&path.display().to_string()),
            why: e.to_string(),
        }
    }
}

/// Text from a plugin, made safe to put in a sentence: control and
/// invisible characters are written as escapes, and it is cut short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown(String);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The longest piece of a plugin's text Keevoro repeats in its words.
const LONGEST_SHOWN: usize = 120;

/// The longest sentence of a plugin's own that Keevoro passes on, such as
/// why it could not finish: long enough to say what to do about it.
pub const LONGEST_SENTENCE: usize = 500;

/// Makes text from a plugin safe to show. See [`Shown`].
pub fn shown(text: &str) -> Shown {
    shown_at_most(text, LONGEST_SHOWN)
}

/// [`shown`], cut at `most` characters instead: for a plugin's sentence,
/// not a name.
pub fn shown_at_most(text: &str, most: usize) -> Shown {
    let mut out = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == most {
            out.push_str("...");
            break;
        }
        if c.is_control() || crate::manifest::is_invisible(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    Shown(format!("\"{out}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_a_plugin_is_quoted_escaped_and_cut_short() {
        assert_eq!(shown("IMG_0048.jpg").to_string(), "\"IMG_0048.jpg\"");
        assert_eq!(shown("a\nb\u{202e}c").to_string(), "\"a\\u{a}b\\u{202e}c\"");
        let long = "x".repeat(500);
        let said = shown(&long).to_string();
        assert!(said.len() < 130, "{said}");
        assert!(said.ends_with("...\""), "{said}");
        let sentence = shown_at_most(&"y".repeat(600), LONGEST_SENTENCE).to_string();
        assert_eq!(sentence.len(), LONGEST_SENTENCE + 5, "{sentence}");
    }

    #[test]
    fn every_sentence_is_plain() {
        let all = [
            Error::manifest("id", "is missing."),
            Error::FileList("it is empty.".into()),
            Error::NotAPlugin(shown("a")),
            Error::NotPacked,
            Error::MissingFile(shown("a")),
            Error::ExtraFile(shown("a")),
            Error::ChangedFile(shown("a")),
            Error::UnsafePath {
                path: shown("a"),
                why: "it climbs out of the plugin's folder",
            },
            Error::CaseClash(shown("a"), shown("A")),
            Error::Pack("A pack can't hold \"run.exe\".".into()),
            Error::TooBig {
                what: "plugin.toml".into(),
                limit: "64 KB".into(),
            },
        ];
        for e in all {
            let said = e.to_string();
            assert!(!said.contains('\u{2014}') && !said.contains('\u{2013}'), "{said}");
            assert!(said.ends_with('.'), "{said}");
        }
    }
}
