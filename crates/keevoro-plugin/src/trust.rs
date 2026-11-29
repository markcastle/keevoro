//! The one rule for what a plugin may do, and the marks a person sees.
//!
//! Everything has been checked before this point: the files match, the
//! signature is good or absent, the catalogue is Keevoro's. [`decide`]
//! only weighs those facts against the person's own switches, so it is
//! pure and every case can be tested from a table. The rules are the ones
//! in `docs/plugins.md`:
//!
//! - A withdrawn plugin never loads.
//! - Once a person has trusted an author key for a plugin id, every later
//!   version must be signed by that same key.
//! - A version lower than the one installed is refused unless the person
//!   asked to roll back.
//! - An unsigned plugin loads only in developer mode.
//! - A native plugin loads only when the person allowed plugins that are
//!   not sandboxed, and only when it is reviewed, unless developer mode is
//!   on (so a developer can run their own).
//! - An update that needs more than the version installed asks again.
//!
//! Installing always shows the consent screen, whatever this says; the
//! questions here are the extra warnings on top of it.

use crate::keys::PublicKey;
use crate::manifest::{Host, KeyNeed, Needs, PluginKind};

/// Which of the three marks a plugin carries. See `docs/plugins.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Signed by its author and listed in Keevoro's signed catalogue.
    Reviewed,
    /// Signed, but nobody at Keevoro has looked at it.
    SignedByAuthor,
    /// No signature.
    Unsigned,
}

/// Whether anything limits what the plugin can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    Sandboxed,
    NotSandboxed,
}

/// When Keevoro is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Occasion {
    /// Putting a plugin on this computer for the first time.
    Install,
    /// Putting a new version in place of the one installed.
    Update { installed: Installed },
    /// Starting one already installed and agreed to. Checked every time,
    /// since a plugin can be withdrawn and a switch turned off.
    Load,
}

/// What is installed now, for an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub version: semver::Version,
    pub needs: Needs,
}

/// Everything [`decide`] weighs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub kind: PluginKind,
    pub version: semver::Version,
    pub needs: Needs,
    /// Who signed it, from a signature that was checked.
    pub signed_by: Option<PublicKey>,
    /// This exact build is in a verified catalogue (see
    /// `Catalogue::reviewed`).
    pub reviewed: bool,
    /// The catalogue withdraws this version.
    pub withdrawn: bool,
    pub developer_mode: bool,
    /// The person's "Allow plugins that are not sandboxed" setting.
    pub allow_not_sandboxed: bool,
    /// The key the person first trusted for this plugin's id, if any.
    pub trusted_key: Option<PublicKey>,
    /// The person has already agreed, once, to run this author's plugins
    /// that are not reviewed.
    pub author_agreed: bool,
    /// The person asked for a version lower than the one installed.
    pub older_asked_for: bool,
    pub occasion: Occasion,
}

/// What may happen, and the marks to show beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub mark: Mark,
    pub sandbox: Sandbox,
    pub verdict: Verdict,
}

/// May it load?
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    MayLoad,
    /// Only once the person has agreed to each of these.
    AskFirst(Vec<Ask>),
    Refused(Refusal),
}

/// Something the person must agree to first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Signed by its author, but not reviewed by Keevoro. Asked once per
    /// author.
    NotReviewed,
    /// Not signed at all; only possible in developer mode.
    Unsigned,
    /// Nothing limits what it can do. Asked at every install and update.
    NotSandboxed,
    /// The update needs more than the version installed.
    WiderNeeds(NeedsChange),
}

/// Why a plugin may not load, said plainly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("Keevoro's team has withdrawn this plugin, so it is switched off.")]
    Withdrawn,
    #[error("This version is signed by a different key from the one you first trusted for this plugin, so it may not be from the same author.")]
    DifferentKey,
    #[error("This is an older version than the one installed. Choose to roll back if that is what you want.")]
    Older,
    #[error("This plugin isn't signed. Unsigned plugins run only with developer mode on.")]
    Unsigned,
    #[error("This plugin isn't sandboxed, and plugins that aren't sandboxed are switched off. You can allow them in Settings.")]
    NotSandboxedOff,
    #[error("This plugin isn't sandboxed and hasn't been reviewed by Keevoro's team, so it can't be run.")]
    NativeNotReviewed,
}

/// What an update needs that the version installed did not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeedsChange {
    pub hosts: Vec<Host>,
    pub keys: Vec<KeyNeed>,
    pub file_contents: bool,
}

impl Needs {
    /// What these needs ask for beyond `installed`. Needing less is never
    /// asked about; a key whose label changed is the same key.
    pub fn beyond(&self, installed: &Needs) -> NeedsChange {
        NeedsChange {
            hosts: self
                .hosts
                .iter()
                .filter(|h| !installed.hosts.contains(h))
                .cloned()
                .collect(),
            keys: self
                .keys
                .iter()
                .filter(|k| !installed.keys.iter().any(|i| i.name == k.name))
                .cloned()
                .collect(),
            file_contents: self.file_contents && !installed.file_contents,
        }
    }
}

impl NeedsChange {
    pub fn is_empty(&self) -> bool {
        self.hosts.is_empty() && self.keys.is_empty() && !self.file_contents
    }

    /// The change as sentences for a screen, one for each kind of need.
    pub fn sentences(&self) -> Vec<String> {
        let mut said = Vec::new();
        if !self.hosts.is_empty() {
            let hosts: Vec<String> = self.hosts.iter().map(ToString::to_string).collect();
            said.push(format!("It will also reach {}.", in_a_list(&hosts)));
        }
        if !self.keys.is_empty() {
            let labels: Vec<String> = self.keys.iter().map(|k| k.label.clone()).collect();
            said.push(format!("It will also ask you for {}.", in_a_list(&labels)));
        }
        if self.file_contents {
            said.push("It will also read the files you back up.".to_string());
        }
        said
    }
}

/// `a`, `a and b`, `a, b and c`.
fn in_a_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Weighs the facts. See the module's notes for the rules.
pub fn decide(facts: &Facts) -> Decision {
    let mark = match (facts.signed_by, facts.reviewed) {
        (Some(_), true) => Mark::Reviewed,
        (Some(_), false) => Mark::SignedByAuthor,
        (None, _) => Mark::Unsigned,
    };
    let native = facts.kind == PluginKind::Native;
    let sandbox = if native {
        Sandbox::NotSandboxed
    } else {
        Sandbox::Sandboxed
    };
    let decision = |verdict| Decision { mark, sandbox, verdict };
    let refused = |why| decision(Verdict::Refused(why));

    if facts.withdrawn {
        return refused(Refusal::Withdrawn);
    }
    if let Some(trusted) = facts.trusted_key {
        if facts.signed_by != Some(trusted) {
            return refused(Refusal::DifferentKey);
        }
    }
    if let Occasion::Update { installed } = &facts.occasion {
        if facts.version < installed.version && !facts.older_asked_for {
            return refused(Refusal::Older);
        }
    }
    if mark == Mark::Unsigned && !facts.developer_mode {
        return refused(Refusal::Unsigned);
    }
    if native && !facts.allow_not_sandboxed {
        return refused(Refusal::NotSandboxedOff);
    }
    if native && mark != Mark::Reviewed && !facts.developer_mode {
        return refused(Refusal::NativeNotReviewed);
    }

    let mut asks = Vec::new();
    if facts.occasion != Occasion::Load {
        match mark {
            Mark::Unsigned => asks.push(Ask::Unsigned),
            Mark::SignedByAuthor if !facts.author_agreed => asks.push(Ask::NotReviewed),
            _ => {}
        }
        if native {
            asks.push(Ask::NotSandboxed);
        }
        if let Occasion::Update { installed } = &facts.occasion {
            let change = facts.needs.beyond(&installed.needs);
            if !change.is_empty() {
                asks.push(Ask::WiderNeeds(change));
            }
        }
    }
    if asks.is_empty() {
        decision(Verdict::MayLoad)
    } else {
        decision(Verdict::AskFirst(asks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::SecretKey;
    use Ask as A;
    use Refusal as R;

    fn v(s: &str) -> semver::Version {
        semver::Version::parse(s).unwrap()
    }

    fn host(name: &str) -> Host {
        Host::Exact(name.into())
    }

    fn key(name: &str, label: &str) -> KeyNeed {
        KeyNeed {
            name: name.into(),
            label: label.into(),
        }
    }

    fn needs(hosts: &[&str], keys: &[&str], file_contents: bool) -> Needs {
        Needs {
            hosts: hosts.iter().map(|h| host(h)).collect(),
            keys: keys.iter().map(|k| key(k, &format!("Example {k}"))).collect(),
            file_contents,
        }
    }

    struct Keys {
        author: PublicKey,
        other: PublicKey,
    }

    fn keys() -> Keys {
        Keys {
            author: SecretKey::generate().unwrap().public(),
            other: SecretKey::generate().unwrap().public(),
        }
    }

    /// A reviewed component, signed by `author`, being installed.
    fn base(k: &Keys) -> Facts {
        Facts {
            kind: PluginKind::Component,
            version: v("1.2.0"),
            needs: needs(&["api.example.com"], &["token"], true),
            signed_by: Some(k.author),
            reviewed: true,
            withdrawn: false,
            developer_mode: false,
            allow_not_sandboxed: false,
            trusted_key: None,
            author_agreed: false,
            older_asked_for: false,
            occasion: Occasion::Install,
        }
    }

    fn update_from(version: &str, needs: Needs) -> Occasion {
        Occasion::Update {
            installed: Installed {
                version: v(version),
                needs,
            },
        }
    }

    /// One row: what is different from the base, and what must follow.
    struct Row {
        says: &'static str,
        change: fn(&mut Facts, &Keys),
        mark: Mark,
        sandbox: Sandbox,
        verdict: fn(&Keys) -> Verdict,
    }

    fn may(_: &Keys) -> Verdict {
        Verdict::MayLoad
    }

    #[test]
    fn every_rule_from_a_table() {
        use Mark::*;
        use Sandbox::*;
        let rows: Vec<Row> = vec![
            Row {
                says: "a reviewed component loads",
                change: |_, _| {},
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "a reviewed pack loads",
                change: |f, _| {
                    f.kind = PluginKind::Pack;
                    f.needs = Needs::default()
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "signed but not reviewed asks once per author",
                change: |f, _| f.reviewed = false,
                mark: SignedByAuthor,
                sandbox: Sandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::NotReviewed]),
            },
            Row {
                says: "an author already agreed to is not asked about again",
                change: |f, _| {
                    f.reviewed = false;
                    f.author_agreed = true
                },
                mark: SignedByAuthor,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "reviewed is only reviewed when signed",
                change: |f, _| {
                    f.signed_by = None;
                    f.developer_mode = true
                },
                mark: Unsigned,
                sandbox: Sandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::Unsigned]),
            },
            Row {
                says: "unsigned is refused without developer mode",
                change: |f, _| {
                    f.signed_by = None;
                    f.reviewed = false
                },
                mark: Unsigned,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Unsigned),
            },
            Row {
                says: "unsigned in developer mode asks first",
                change: |f, _| {
                    f.signed_by = None;
                    f.reviewed = false;
                    f.developer_mode = true
                },
                mark: Unsigned,
                sandbox: Sandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::Unsigned]),
            },
            Row {
                says: "withdrawn is refused even when reviewed",
                change: |f, _| f.withdrawn = true,
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Withdrawn),
            },
            Row {
                says: "withdrawn is refused even in developer mode, with everything allowed",
                change: |f, _| {
                    f.withdrawn = true;
                    f.developer_mode = true;
                    f.allow_not_sandboxed = true;
                    f.kind = PluginKind::Native
                },
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::Withdrawn),
            },
            Row {
                says: "withdrawn is refused when loading one already installed",
                change: |f, _| {
                    f.withdrawn = true;
                    f.occasion = Occasion::Load
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Withdrawn),
            },
            Row {
                says: "native is refused while plugins that are not sandboxed are off",
                change: |f, _| f.kind = PluginKind::Native,
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::NotSandboxedOff),
            },
            Row {
                says: "native, reviewed and allowed, asks first",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true
                },
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::NotSandboxed]),
            },
            Row {
                says: "native not reviewed is refused even when allowed and the author agreed",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.reviewed = false;
                    f.author_agreed = true
                },
                mark: SignedByAuthor,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::NativeNotReviewed),
            },
            Row {
                says: "native not reviewed runs in developer mode, after asking",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.reviewed = false;
                    f.developer_mode = true
                },
                mark: SignedByAuthor,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::NotReviewed, A::NotSandboxed]),
            },
            Row {
                says: "a developer's own unsigned native plugin, in developer mode",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.reviewed = false;
                    f.signed_by = None;
                    f.developer_mode = true
                },
                mark: Unsigned,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::Unsigned, A::NotSandboxed]),
            },
            Row {
                says: "developer mode does not lift the switch for native plugins",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.reviewed = false;
                    f.developer_mode = true
                },
                mark: SignedByAuthor,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::NotSandboxedOff),
            },
            Row {
                says: "native already installed loads without asking",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.occasion = Occasion::Load
                },
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: may,
            },
            Row {
                says: "native already installed stops when the switch is turned off",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.occasion = Occasion::Load
                },
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::NotSandboxedOff),
            },
            Row {
                says: "native already installed stops when no longer reviewed",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.reviewed = false;
                    f.occasion = Occasion::Load
                },
                mark: SignedByAuthor,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::NativeNotReviewed),
            },
            Row {
                says: "native updates always ask again, even needing nothing more",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::NotSandboxed]),
            },
            Row {
                says: "an update signed by the key first trusted, needing the same, loads",
                change: |f, k| {
                    f.trusted_key = Some(k.author);
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "an update signed by another key is refused",
                change: |f, k| {
                    f.trusted_key = Some(k.other);
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "an update signed by another key is refused in developer mode too",
                change: |f, k| {
                    f.trusted_key = Some(k.other);
                    f.developer_mode = true;
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "an unsigned update to a signed plugin is refused, even in developer mode",
                change: |f, k| {
                    f.trusted_key = Some(k.author);
                    f.signed_by = None;
                    f.reviewed = false;
                    f.developer_mode = true;
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: Unsigned,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "installing again under another key than the one first trusted is refused",
                change: |f, k| f.trusted_key = Some(k.other),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "loading under another key than the one first trusted is refused",
                change: |f, k| {
                    f.trusted_key = Some(k.other);
                    f.occasion = Occasion::Load
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "an older version is refused",
                change: |f, _| f.occasion = update_from("1.3.0", f.needs.clone()),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Older),
            },
            Row {
                says: "a pre-release of the installed version is older",
                change: |f, _| {
                    f.version = v("1.3.0-beta.1");
                    f.occasion = update_from("1.3.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Older),
            },
            Row {
                says: "an older version asked for is a roll back",
                change: |f, _| {
                    f.older_asked_for = true;
                    f.occasion = update_from("1.3.0", f.needs.clone())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "the same version again is not older",
                change: |f, _| f.occasion = update_from("1.2.0", f.needs.clone()),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "an update reaching another host asks again",
                change: |f, _| f.occasion = update_from("1.1.0", needs(&[], &["token"], true)),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| {
                    Verdict::AskFirst(vec![A::WiderNeeds(NeedsChange {
                        hosts: vec![host("api.example.com")],
                        ..Default::default()
                    })])
                },
            },
            Row {
                says: "an update asking for another key asks again",
                change: |f, _| f.occasion = update_from("1.1.0", needs(&["api.example.com"], &[], true)),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| {
                    Verdict::AskFirst(vec![A::WiderNeeds(NeedsChange {
                        keys: vec![key("token", "Example token")],
                        ..Default::default()
                    })])
                },
            },
            Row {
                says: "an update that now reads the files backed up asks again",
                change: |f, _| f.occasion = update_from("1.1.0", needs(&["api.example.com"], &["token"], false)),
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| {
                    Verdict::AskFirst(vec![A::WiderNeeds(NeedsChange {
                        file_contents: true,
                        ..Default::default()
                    })])
                },
            },
            Row {
                says: "an update needing less is not asked about",
                change: |f, _| {
                    f.occasion = update_from(
                        "1.1.0",
                        needs(&["api.example.com", "upload.example.com"], &["token", "secret"], true),
                    )
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "a roll back that needs more still asks",
                change: |f, _| {
                    f.older_asked_for = true;
                    f.occasion = update_from("1.3.0", needs(&["api.example.com"], &["token"], false))
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| {
                    Verdict::AskFirst(vec![A::WiderNeeds(NeedsChange {
                        file_contents: true,
                        ..Default::default()
                    })])
                },
            },
            Row {
                says: "an update no longer reviewed, by an author not agreed to, asks",
                change: |f, k| {
                    f.reviewed = false;
                    f.trusted_key = Some(k.author);
                    f.occasion = update_from("1.1.0", f.needs.clone())
                },
                mark: SignedByAuthor,
                sandbox: Sandboxed,
                verdict: |_| Verdict::AskFirst(vec![A::NotReviewed]),
            },
            Row {
                says: "loading a plugin that is not reviewed does not ask again",
                change: |f, _| {
                    f.reviewed = false;
                    f.occasion = Occasion::Load
                },
                mark: SignedByAuthor,
                sandbox: Sandboxed,
                verdict: may,
            },
            Row {
                says: "loading an unsigned plugin stops once developer mode is off",
                change: |f, _| {
                    f.signed_by = None;
                    f.reviewed = false;
                    f.occasion = Occasion::Load
                },
                mark: Unsigned,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::Unsigned),
            },
            Row {
                says: "the withdrawal comes before every other reason",
                change: |f, k| {
                    f.withdrawn = true;
                    f.trusted_key = Some(k.other);
                    f.signed_by = None;
                    f.kind = PluginKind::Native;
                    f.occasion = update_from("9.0.0", Needs::default())
                },
                mark: Unsigned,
                sandbox: NotSandboxed,
                verdict: |_| Verdict::Refused(R::Withdrawn),
            },
            Row {
                says: "a different key comes before an older version",
                change: |f, k| {
                    f.trusted_key = Some(k.other);
                    f.occasion = update_from("9.0.0", Needs::default())
                },
                mark: Reviewed,
                sandbox: Sandboxed,
                verdict: |_| Verdict::Refused(R::DifferentKey),
            },
            Row {
                says: "every question is asked together, in a fixed order",
                change: |f, _| {
                    f.kind = PluginKind::Native;
                    f.allow_not_sandboxed = true;
                    f.reviewed = false;
                    f.developer_mode = true;
                    f.occasion = update_from("1.1.0", needs(&[], &["token"], true))
                },
                mark: SignedByAuthor,
                sandbox: NotSandboxed,
                verdict: |_| {
                    Verdict::AskFirst(vec![
                        A::NotReviewed,
                        A::NotSandboxed,
                        A::WiderNeeds(NeedsChange {
                            hosts: vec![host("api.example.com")],
                            ..Default::default()
                        }),
                    ])
                },
            },
        ];
        let k = keys();
        let mut failures = Vec::new();
        for row in &rows {
            let mut facts = base(&k);
            (row.change)(&mut facts, &k);
            let got = decide(&facts);
            let want = Decision {
                mark: row.mark,
                sandbox: row.sandbox,
                verdict: (row.verdict)(&k),
            };
            if got != want {
                failures.push(format!("{}:\n  got  {got:?}\n  want {want:?}", row.says));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn every_refusal_is_a_plain_sentence() {
        for r in [
            R::Withdrawn,
            R::DifferentKey,
            R::Older,
            R::Unsigned,
            R::NotSandboxedOff,
            R::NativeNotReviewed,
        ] {
            let said = r.to_string();
            assert!(said.ends_with('.') && !said.contains('\u{2014}'), "{said}");
        }
    }

    #[test]
    fn what_an_update_asks_for_beyond_the_installed_version() {
        let installed = needs(&["api.example.com"], &["token"], false);
        assert!(installed.beyond(&installed).is_empty());
        assert!(Needs::default().beyond(&installed).is_empty());

        let pattern = Host::Pattern {
            setting: "account".into(),
            suffix: "storage.example.com".into(),
        };
        let wider = Needs {
            hosts: vec![host("api.example.com"), host("upload.example.com"), pattern.clone()],
            keys: vec![key("token", "A new label"), key("secret", "Example secret")],
            file_contents: true,
        };
        let change = wider.beyond(&installed);
        assert_eq!(
            change,
            NeedsChange {
                hosts: vec![host("upload.example.com"), pattern],
                keys: vec![key("secret", "Example secret")],
                file_contents: true,
            }
        );
        assert!(!change.is_empty());
        assert_eq!(
            change.sentences(),
            [
                "It will also reach upload.example.com and {account}.storage.example.com.",
                "It will also ask you for Example secret.",
                "It will also read the files you back up.",
            ]
        );
        let one = needs(
            &["api.example.com", "a.example.com", "b.example.com", "c.example.com"],
            &[],
            false,
        );
        assert_eq!(
            one.beyond(&installed).sentences(),
            ["It will also reach a.example.com, b.example.com and c.example.com."]
        );
        let keys_only = needs(&[], &["token", "a", "b"], false);
        assert_eq!(
            keys_only.beyond(&installed).sentences(),
            ["It will also ask you for Example a and Example b."]
        );
    }
}
