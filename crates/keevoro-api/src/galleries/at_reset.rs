//! Galleries and starting again: `gallery.live`, and what `keevoro.reset`
//! does with a gallery that is still up.
//!
//! A gallery is taken down with three things on this computer: its record
//! in `galleries.json`, what the publisher kept in `plugin-state`, and the
//! Cloudflare API token in the keychain. A reset means "as on first
//! install", so it removes all three, and afterwards Keevoro could never
//! take that gallery down for the person. So while any gallery is recorded
//! as up, a reset is refused until it is told what to do with it: take it
//! down first ([`OnReset::TakeDown`]), or leave it up ([`OnReset::LeaveUp`]),
//! when the person is told how to remove it themselves in Cloudflare.
//!
//! Whether a gallery is up is read from what Keevoro kept, never asked of
//! Cloudflare, so the question is quick and works offline. A gallery taken
//! down in Cloudflare's dashboard still counts as up here; taking it down
//! again is harmless, since a Worker already gone counts as taken down.

use crate::error::{Error, Result};
use crate::keevoro::Keevoro;
use serde::{Deserialize, Serialize};

/// What a reset does with galleries still up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OnReset {
    /// Take each one down first, then reset. If one can't be taken down,
    /// nothing is reset.
    TakeDown,
    /// Reset and leave them up, still visible to anyone with the link.
    LeaveUp,
}

/// One gallery Keevoro last left up: `gallery.live`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveGallery {
    /// The backup it shows, by the name the person gave it.
    pub backup: String,
    /// The gallery's own name.
    pub gallery: String,
    /// Where it is.
    pub address: String,
    /// The Cloudflare Worker that is the gallery: what to delete to take it
    /// down by hand.
    pub worker: String,
    /// "Your gallery for Family photos is still up at …"
    pub said: String,
    /// What leaving it up means, and how to take it down by hand.
    pub by_hand: String,
}

/// The Worker the Cloudflare gallery makes for a gallery, named as the
/// plugin names it.
pub fn worker_name(gallery: &str) -> String {
    let mut name = format!("keevoro-{gallery}");
    name.truncate(63);
    name.trim_end_matches('-').to_string()
}

/// "After a reset, Keevoro will no longer be able to take it down for you."
pub fn after_a_reset(galleries: usize) -> String {
    format!(
        "After a reset, Keevoro will no longer be able to take {} down for you.",
        if galleries == 1 { "it" } else { "them" }
    )
}

fn live(backup: &str, gallery: &str, address: &str) -> LiveGallery {
    let worker = worker_name(gallery);
    LiveGallery {
        backup: backup.to_string(),
        gallery: gallery.to_string(),
        address: address.to_string(),
        said: format!("Your gallery for {backup} is still up at {address}"),
        by_hand: format!(
            "If you leave it up, anyone with the link can still see it. To take it down yourself later, delete the \
             Worker named {worker} in Cloudflare's dashboard, under Workers & Pages."
        ),
        worker,
    }
}

impl Keevoro {
    /// `gallery.live`: every gallery Keevoro last left up, for every
    /// backup, from what it keeps. Asks Cloudflare nothing. In the order of
    /// the backups, then any whose backup has since been removed, named by
    /// the gallery's title.
    pub fn live_galleries(&self) -> Result<Vec<LiveGallery>> {
        let mut kept = self.gallery_links().all_published()?;
        let mut found = Vec::new();
        for named in self.backups().all() {
            if let Some(record) = kept.remove(&named.id) {
                if let Some(address) = &record.address {
                    found.push(live(&named.name, &record.gallery, address));
                }
            }
        }
        for record in kept.values() {
            if let Some(address) = &record.address {
                found.push(live(&record.title, &record.gallery, address));
            }
        }
        Ok(found)
    }

    /// Before a reset: refuses while a gallery is up and nothing was said
    /// about it, or takes each one down when asked to. Gives back the
    /// galleries taken down and those left up.
    pub(crate) fn galleries_before_reset(&self, asked: Option<OnReset>) -> Result<(Vec<String>, Vec<LiveGallery>)> {
        // A list that can't be read can't be used to take anything down
        // either, so it never stands in the way of starting again.
        let up = self.live_galleries().unwrap_or_default();
        if up.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        match asked {
            None => {
                let mut said: Vec<String> = up.iter().map(|g| format!("{}.", g.said)).collect();
                said.push(after_a_reset(up.len()));
                said.push(format!(
                    "Say whether to take {it} down first, or to reset and leave {it} up.",
                    it = if up.len() == 1 { "it" } else { "them" }
                ));
                Err(Error::refused(said.join(" ")))
            }
            Some(OnReset::LeaveUp) => {
                for gallery in &up {
                    self.log().say(&format!(
                        "Reset with the gallery of \"{}\" left up, as asked",
                        gallery.backup
                    ));
                }
                Ok((Vec::new(), up))
            }
            Some(OnReset::TakeDown) => {
                let records = self.gallery_links().all_published()?;
                let names: std::collections::BTreeMap<String, String> =
                    self.backups().all().into_iter().map(|n| (n.id, n.name)).collect();
                let mut taken_down = Vec::new();
                for (id, record) in records.into_iter().filter(|(_, r)| r.address.is_some()) {
                    let name = names.get(&id).cloned().unwrap_or_else(|| record.title.clone());
                    if let Err(e) = self.take_down_kept(&id, &name, record) {
                        self.log()
                            .say(&format!("Couldn't take down the gallery of \"{name}\": {}", e.message));
                        // Out of reach is said plainly; anything else, such
                        // as a refused token, in Cloudflare's own words.
                        let why = match e.kind {
                            crate::Kind::Unreachable => {
                                "Cloudflare couldn't be reached. Check this computer is online, then try again.".into()
                            }
                            _ => e.message,
                        };
                        return Err(Error {
                            kind: e.kind,
                            message: format!(
                                "Keevoro couldn't take down your gallery for {name}, so nothing was reset. {why}"
                            ),
                        });
                    }
                    taken_down.push(name);
                }
                Ok((taken_down, Vec::new()))
            }
        }
    }

    /// What a reset removes of galleries once each is dealt with: every
    /// record and link, what the publisher kept, and the Cloudflare API
    /// token, never read. The built-in plugins stay, as on first install.
    pub(crate) fn forget_galleries(&self) {
        self.gallery_links().forget_all();
        let _ = std::fs::remove_dir_all(self.data.join(crate::gallery::STATE_FOLDER));
        let _ = crate::gallery::forget_plugin_key(self.secrets(), crate::plugins::CLOUDFLARE_GALLERY, super::TOKEN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::galleries::tests::{backed_up_to_r2, last_word};
    use crate::galleries::{PublishGalleryRequest, SaveGalleryKeyRequest};
    use crate::gallery::links::ChosenCollection;
    use crate::gallery::tests::TOKEN as MADE_UP_TOKEN;
    use crate::jobs::one_at_a_time_for_tests as one_at_a_time;
    use crate::{call, Kind, Op};
    use serde_json::json;
    use std::path::Path;

    /// "Card photos" backed up to R2, with its gallery published.
    fn published(dir: &Path) -> (Keevoro, Arc<FakeCloudflare>, String) {
        let (keevoro, named, cloud) = backed_up_to_r2(dir);
        keevoro
            .save_gallery_key(&SaveGalleryKeyRequest {
                token: Some(MADE_UP_TOKEN.into()),
                forget: None,
            })
            .unwrap();
        let look = keevoro.gallery_look(&named).unwrap();
        let job = keevoro
            .publish_gallery(
                &named,
                PublishGalleryRequest {
                    chosen: Some(vec![ChosenCollection {
                        collection: look.collections[0].id.clone(),
                        pictures: None,
                    }]),
                    ..PublishGalleryRequest::default()
                },
                None,
            )
            .unwrap();
        let address = last_word(&keevoro, job.id).address.unwrap();
        (keevoro, cloud, address)
    }

    use crate::gallery::tests::FakeCloudflare;
    use std::sync::Arc;

    /// Nothing of a gallery is left on this computer.
    fn nothing_of_galleries_left(keevoro: &Keevoro, dir: &Path) {
        let data = dir.join("data");
        assert!(!data.join("galleries.json").exists(), "the records and links are gone");
        assert!(!data.join("plugin-state").exists(), "and what the publisher kept");
        assert!(!keevoro.token_saved(), "and the token");
        assert!(keevoro.live_galleries().unwrap().is_empty());
        // The built-in plugins are as on first install, and still work.
        let plugins = keevoro.plugins();
        assert_eq!(plugins.len(), 2);
        assert!(plugins.iter().all(|p| p.problem.is_none()), "{plugins:?}");
        assert!(!plugins.iter().flat_map(|p| &p.keys).any(|k| k.saved));
    }

    #[test]
    fn a_gallery_up_is_known_from_what_is_kept_and_stops_a_reset_that_says_nothing_of_it() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, cloud, address) = published(dir.path());
        let asked_before = cloud.cloud().asked.len();

        let up = keevoro.live_galleries().unwrap();
        assert_eq!(
            up,
            [LiveGallery {
                backup: "Card photos".into(),
                gallery: "card-photos".into(),
                address: address.clone(),
                worker: "keevoro-card-photos".into(),
                said: format!("Your gallery for Card photos is still up at {address}"),
                by_hand: "If you leave it up, anyone with the link can still see it. To take it down yourself \
                          later, delete the Worker named keevoro-card-photos in Cloudflare's dashboard, under \
                          Workers & Pages."
                    .into(),
            }]
        );
        let answered = call(&keevoro, Op::GalleryLive, None, json!({})).unwrap();
        assert_eq!(answered[0]["byHand"], json!(up[0].by_hand));
        assert_eq!(answered[0]["worker"], "keevoro-card-photos");
        assert_eq!(cloud.cloud().asked.len(), asked_before, "Cloudflare was not asked");

        let e = keevoro.reset().unwrap_err();
        assert_eq!(e.kind, Kind::Refused);
        assert_eq!(
            e.message,
            format!(
                "Your gallery for Card photos is still up at {address}. After a reset, Keevoro will no longer be \
                 able to take it down for you. Say whether to take it down first, or to reset and leave it up."
            )
        );
        let e = call(&keevoro, Op::KeevoroReset, None, json!({})).unwrap_err();
        assert_eq!(e.kind, Kind::Refused, "through the API too");
        assert_eq!(keevoro.backups().all().len(), 1, "nothing was reset");
        assert!(cloud.cloud().workers.contains_key("keevoro-card-photos"));

        // Once it is down, a reset is as it always was, and takes what was
        // kept about galleries with it.
        let named = keevoro.backups().all().remove(0);
        keevoro.take_down_gallery(&named).unwrap();
        assert!(keevoro.live_galleries().unwrap().is_empty());
        assert!(dir.path().join("data").join("galleries.json").exists());
        let done = keevoro.reset().unwrap();
        assert_eq!(done.removed, ["Card photos"]);
        assert_eq!(
            serde_json::to_value(&done).unwrap(),
            json!({ "removed": ["Card photos"], "leftAlone": [] }),
            "said as it always was"
        );
        nothing_of_galleries_left(&keevoro, dir.path());
    }

    #[test]
    fn taking_down_first_resets_only_once_every_gallery_is_down() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, cloud, _address) = published(dir.path());

        // Cloudflare out of reach: nothing is reset, and it says why.
        cloud.cloud().down = true;
        let e = call(&keevoro, Op::KeevoroReset, None, json!({ "galleries": "takeDown" })).unwrap_err();
        assert_eq!(e.kind, Kind::Unreachable, "{e}");
        assert_eq!(
            e.message,
            "Keevoro couldn't take down your gallery for Card photos, so nothing was reset. Cloudflare couldn't be \
             reached. Check this computer is online, then try again."
        );
        assert_eq!(keevoro.backups().all().len(), 1);
        assert_eq!(
            keevoro.live_galleries().unwrap().len(),
            1,
            "still up, as far as Keevoro knows"
        );
        assert!(keevoro.token_saved());

        // A token Cloudflare refuses is said in Cloudflare's words.
        cloud.cloud().down = false;
        let body = json!({ "success": false, "errors": [{ "code": 10000, "message": "Authentication error" }] });
        cloud.cloud().forced = Some(("/workers/scripts/".into(), 403, body));
        let e = keevoro.reset_with(Some(OnReset::TakeDown)).unwrap_err();
        assert_eq!(e.kind, Kind::Refused, "{e}");
        assert!(e.message.contains("so nothing was reset."), "{e}");
        assert!(e.message.contains("token"), "{e}");
        assert_eq!(keevoro.backups().all().len(), 1);
        cloud.cloud().forced = None;

        // Back online, tried again.
        cloud.cloud().down = false;
        let done = keevoro.reset_with(Some(OnReset::TakeDown)).unwrap();
        assert_eq!(done.removed, ["Card photos"]);
        assert_eq!(done.galleries_taken_down, ["Card photos"]);
        assert!(done.galleries_left_up.is_empty());
        assert!(cloud.cloud().workers.is_empty(), "the gallery is down");
        assert_eq!(
            serde_json::to_value(&done).unwrap()["galleriesTakenDown"],
            json!(["Card photos"])
        );
        assert!(keevoro
            .log_tail(20)
            .contains("Took down the gallery of \"Card photos\""));
        nothing_of_galleries_left(&keevoro, dir.path());
        // The token went without ever being read out.
        assert!(!keevoro.log_tail(200).contains(MADE_UP_TOKEN));
    }

    #[test]
    fn leaving_a_gallery_up_resets_says_how_to_take_it_down_by_hand_and_forgets_it() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let (keevoro, cloud, address) = published(dir.path());
        let asked_before = cloud.cloud().asked.len();
        let done = call(&keevoro, Op::KeevoroReset, None, json!({ "galleries": "leaveUp" })).unwrap();
        assert_eq!(done["removed"], json!(["Card photos"]));
        assert_eq!(done["galleriesLeftUp"][0]["address"], json!(address));
        assert_eq!(done["galleriesLeftUp"][0]["worker"], "keevoro-card-photos");
        assert!(done.get("galleriesTakenDown").is_none(), "{done}");
        assert_eq!(cloud.cloud().asked.len(), asked_before, "Cloudflare was not asked");
        assert!(cloud.cloud().workers.contains_key("keevoro-card-photos"), "still up");
        assert!(keevoro
            .log_tail(20)
            .contains("Reset with the gallery of \"Card photos\" left up, as asked"));
        nothing_of_galleries_left(&keevoro, dir.path());
    }

    #[test]
    fn with_no_gallery_up_saying_what_to_do_with_one_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let keevoro = crate::keevoro::tests::keevoro(dir.path());
        keevoro.start_backup("Holiday videos").unwrap();
        assert!(keevoro.live_galleries().unwrap().is_empty());
        let done = keevoro.reset_with(Some(OnReset::TakeDown)).unwrap();
        assert_eq!(done.removed, ["Holiday videos"]);
        assert!(done.galleries_taken_down.is_empty() && done.galleries_left_up.is_empty());
        let e = call(&keevoro, Op::KeevoroReset, None, json!({ "galleries": "sometimes" })).unwrap_err();
        assert_eq!(e.kind, Kind::NotUnderstood);
    }

    #[test]
    fn a_gallery_whose_backup_was_removed_is_named_by_its_title_and_a_damaged_list_never_stops_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        let keevoro = crate::keevoro::tests::keevoro(dir.path());
        let links = crate::gallery::GalleryLinks::new(&dir.path().join("data"));
        links
            .keep("backup-gone", &crate::gallery::links::tests::record())
            .unwrap();
        let up = keevoro.live_galleries().unwrap();
        assert_eq!(up.len(), 1);
        assert!(
            up[0]
                .said
                .starts_with("Your gallery for Family photos is still up at https://keevoro-family-photos."),
            "{up:?}"
        );
        assert_eq!(up[0].worker, "keevoro-family-photos");

        std::fs::write(dir.path().join("data").join("galleries.json"), "{ half a fi").unwrap();
        assert!(keevoro.live_galleries().is_err(), "said when asked");
        keevoro.reset().unwrap();
        assert!(!dir.path().join("data").join("galleries.json").exists());
    }

    #[test]
    fn a_workers_name_is_the_plugins_and_the_words_count_the_galleries() {
        assert_eq!(worker_name("family-photos"), "keevoro-family-photos");
        assert_eq!(worker_name(&"a".repeat(70)).len(), 63);
        assert_eq!(
            worker_name(&format!("{}-b", "a".repeat(54))),
            format!("keevoro-{}", "a".repeat(54)),
            "never ending in a hyphen"
        );
        assert!(after_a_reset(1).ends_with("take it down for you."));
        assert!(after_a_reset(2).ends_with("take them down for you."));
    }
}
