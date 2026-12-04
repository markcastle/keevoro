//! Is the drive at a source's place the one that was looked through there
//! before?
//!
//! A source is remembered by its place, such as `E:\`. Another card pushed
//! into the same reader is given the same place, so a place alone cannot
//! say that it holds the same source. What the computer calls the drive
//! (its volume: on Windows the `\\?\Volume{...}\` name, which stays the same
//! whatever letter it is given; on a Mac or Linux the device number) is
//! remembered each time a source is looked through, as a [`Mark`].
//!
//! The volume is not enough on its own either way. A device number can
//! change when the very same card is plugged in again, and a volume can be
//! unknown (a network share). So when it differs, Keevoro looks for a few
//! of the files found there before: if any is there at the same size, it is
//! the same source with a new number. [`recognise`] decides; it is pure, and
//! the looking is done by whoever calls it.
//!
//! Better than either is what the disk says of itself: the serial number
//! written into its filesystem when it was formatted, with the kind of
//! filesystem and its size (a [`Mark`]'s `disk`). That travels with the
//! disk, whatever letter, reader or computer it is in, and no file on it
//! need still be there. Where the computer gives it, it decides alone
//! ([`recognise_by_disk`]): the same disk is the source, another is not,
//! and a source whose disk is found at another place is followed there
//! ([`found_at`]). Files are only looked for where no disk is known.

use serde::{Deserialize, Serialize};

/// How many of the files found on a source before are looked for, when its
/// drive has a different volume now. Few enough to cost nothing on a card;
/// spread through the list so a folder deleted since does not decide it.
pub const FILES_LOOKED_FOR: usize = 24;

/// What a source's drive was last seen as.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    /// The volume, as `keevoro_engine::reach::volume_of` gives it, when the
    /// computer said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// What the drive was called, such as "KINGSTON (E:)", when the source
    /// is a whole drive, to name it once it is no longer plugged in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<String>,
    /// For a source set aside because another drive took its place: the
    /// place it was looked through at, where it is looked for again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was_at: Option<String>,
    /// What the disk says of itself, as `keevoro_engine::reach::disk_of`
    /// gives it, such as "exFAT 1A2B3C4D 63864569856": the same whatever
    /// letter or reader the disk is in. A source looked through before
    /// this was remembered has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<String>,
    /// Where the source is on its disk: empty for a whole drive, else the
    /// folder, such as "Photos/Dad". It is what is looked for on the disk
    /// when the disk is found at another place. `None` when that cannot be
    /// said, and then the source is never followed anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
}

/// Whether the drive at a source's place now is the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recognised {
    /// The same drive, or nothing remembered to tell otherwise: looked
    /// through as ever.
    Same,
    /// The same source, on a drive the computer numbers differently now
    /// (some of its files are there). Looked through, and the new volume
    /// remembered.
    Renumbered,
    /// Another drive. Not looked through as this source without the
    /// person's say, so what was found on it is not replaced.
    Different,
}

/// Decides whether the drive at a source's place is the source.
///
/// - `remembered`: the volume remembered at the last look, if any. A source
///   looked through before volumes were remembered has none, and is looked
///   through as before.
/// - `now`: the volume there now, if the computer says.
/// - `looked_for` and `found`: how many of the files found there before were
///   looked for, and how many were there at the same size. Only asked when
///   the volumes differ.
pub fn recognise(
    remembered: Option<&str>,
    now: Option<&str>,
    files_there: impl FnOnce() -> (usize, usize),
) -> Recognised {
    let (Some(remembered), Some(now)) = (remembered, now) else {
        return Recognised::Same;
    };
    if remembered == now {
        return Recognised::Same;
    }
    match files_there() {
        // Nothing was found there before, so nothing found would be lost.
        (0, _) => Recognised::Renumbered,
        (_, found) if found > 0 => Recognised::Renumbered,
        _ => Recognised::Different,
    }
}

/// Decides by what the disks say of themselves, when both the one
/// remembered and the one there now do: the same is the source, and
/// another is not, whatever files are on it. `None` when either is
/// unknown, which leaves it to [`recognise`].
pub fn recognise_by_disk(remembered: Option<&str>, now: Option<&str>) -> Option<Recognised> {
    let (remembered, now) = (remembered?, now?);
    Some(if remembered == now {
        Recognised::Same
    } else {
        Recognised::Different
    })
}

/// Where the disk remembered as `disk` is now, among the `mounted` places
/// and what each says of itself. `None` when it is nowhere, and when it
/// seems to be at more than one place (a disk and its exact copy), which
/// is never guessed between.
pub fn found_at<'a, P>(disk: &str, mounted: &'a [(P, String)]) -> Option<&'a P> {
    let mut places = mounted.iter().filter(|(_, d)| d == disk).map(|(place, _)| place);
    let first = places.next()?;
    places.next().is_none().then_some(first)
}

/// What a share on another computer is known by, from the kind of
/// filesystem it is mounted as and where the computer says it comes from:
/// the server and the share, such as "share //nas.example.net/photos".
/// That is the name it is mounted by, so it is the same wherever on this
/// computer it is mounted, and it stands where a disk's own words would in
/// a [`Mark`]'s `disk`: a share has no serial number to read.
///
/// The name a person signs in with is left out, since the same share
/// reached as someone else is the same share, and capitals are not told
/// apart in the name of a server or of a Windows share. `None` for
/// anything that is not a share Keevoro knows how to name.
pub fn share_said(filesystem: &str, from: &str) -> Option<String> {
    // Without whoever signed in: "user@", or "DOMAIN;user@", before the
    // server's name.
    let without_user = |server: &str| server.rsplit('@').next().unwrap_or(server).to_string();
    let named = match filesystem.to_ascii_lowercase().as_str() {
        // Windows shares: //server/share, and anything under it.
        "smbfs" | "cifs" | "smb3" => {
            let rest = from.replace('\\', "/");
            let rest = rest.strip_prefix("//")?.trim_end_matches('/');
            let (server, share) = rest.split_once('/')?;
            let server = without_user(server);
            if server.is_empty() || share.is_empty() {
                return None;
            }
            format!("//{server}/{share}").to_lowercase()
        }
        // NFS, and a folder reached over SSH: server:/folder.
        "nfs" | "nfs4" | "fuse.sshfs" => {
            let (server, folder) = from.split_once(':')?;
            let server = without_user(server);
            if server.is_empty() || folder.is_empty() {
                return None;
            }
            format!("{}:{folder}", server.to_lowercase())
        }
        _ => return None,
    };
    Some(format!("share {named}"))
}

/// Which of `of` files to look for, at most [`FILES_LOOKED_FOR`], spread
/// evenly through them, by their place in the list.
pub fn files_to_look_for(of: usize) -> Vec<usize> {
    let n = of.min(FILES_LOOKED_FOR);
    (0..n).map(|i| i * of / n.max(1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_disks_say_of_themselves_decides_when_both_are_known() {
        let card = "exFAT 1A2B3C4D 63864569856";
        assert_eq!(recognise_by_disk(Some(card), Some(card)), Some(Recognised::Same));
        // Another disk is another disk, whatever is on it.
        assert_eq!(
            recognise_by_disk(Some(card), Some("exFAT 5E6F7A8B 63864569856")),
            Some(Recognised::Different)
        );
        // Unknown either way: left to the volume and the files.
        assert_eq!(recognise_by_disk(None, Some(card)), None);
        assert_eq!(recognise_by_disk(Some(card), None), None);
    }

    #[test]
    fn a_disk_is_found_at_the_one_place_it_is_and_never_guessed_between_two() {
        let mounted = [
            ("C:", "NTFS 0A0B0C0D 512000000000".to_string()),
            ("J:", "exFAT 1A2B3C4D 63864569856".to_string()),
        ];
        assert_eq!(found_at("exFAT 1A2B3C4D 63864569856", &mounted), Some(&"J:"));
        assert_eq!(found_at("exFAT 5E6F7A8B 63864569856", &mounted), None);
        // A disk and its exact copy, both plugged in.
        let copies = [
            ("I:", "exFAT 1A2B3C4D 1".to_string()),
            ("J:", "exFAT 1A2B3C4D 1".to_string()),
        ];
        assert_eq!(found_at("exFAT 1A2B3C4D 1", &copies), None);
    }

    #[test]
    fn a_share_is_known_by_its_server_and_its_name_whoever_signed_in() {
        let photos = Some("share //nas.example.net/photos".to_string());
        // As Linux and a Mac each write the same share.
        assert_eq!(share_said("cifs", "//nas.example.net/photos"), photos);
        assert_eq!(share_said("smbfs", "//you@nas.example.net/photos"), photos);
        assert_eq!(share_said("smbfs", "//HOME;You@NAS.example.net/Photos/"), photos);
        assert_eq!(share_said("smb3", r"\\nas.example.net\photos"), photos);
        // A folder of the share mounted on its own is not the whole share.
        assert_eq!(
            share_said("cifs", "//nas.example.net/photos/Dad").as_deref(),
            Some("share //nas.example.net/photos/dad")
        );
        // Another share, and another server.
        assert_ne!(share_said("cifs", "//nas.example.net/videos"), photos);
        assert_ne!(share_said("cifs", "//attic.example.net/photos"), photos);
        // NFS and SSH keep the capitals of the folder, which matter there.
        assert_eq!(
            share_said("nfs4", "NAS.example.net:/export/Photos").as_deref(),
            Some("share nas.example.net:/export/Photos")
        );
        assert_eq!(
            share_said("fuse.sshfs", "you@nas.example.net:/home/you/Photos").as_deref(),
            Some("share nas.example.net:/home/you/Photos")
        );
        // Not a share, or not one that says where it comes from.
        for (filesystem, from) in [
            ("ext4", "/dev/sdb1"),
            ("apfs", "/dev/disk3s1"),
            ("cifs", "//nas.example.net"),
            ("cifs", "//you@/photos"),
            ("cifs", "nas.example.net/photos"),
            ("nfs", "nas.example.net"),
            ("nfs", ":/export"),
            ("webdav", "https://nas.example.net/photos"),
        ] {
            assert_eq!(share_said(filesystem, from), None, "{filesystem} {from}");
        }
    }

    #[test]
    fn a_mark_from_before_disks_were_remembered_reads_as_it_was() {
        let mark: Mark = serde_json::from_str(r#"{"volume":"device 5","drive":"KINGSTON (E:)"}"#).unwrap();
        assert_eq!((mark.disk, mark.under), (None, None));
    }

    #[test]
    fn a_source_with_no_volume_remembered_is_looked_through_as_before() {
        let never = || -> (usize, usize) { panic!("nothing is looked for") };
        assert_eq!(recognise(None, Some("device 5"), never), Recognised::Same);
        assert_eq!(recognise(Some("device 5"), None, never), Recognised::Same);
        assert_eq!(recognise(Some("device 5"), Some("device 5"), never), Recognised::Same);
    }

    #[test]
    fn a_card_given_a_new_number_is_known_by_its_files() {
        assert_eq!(recognise(Some("a"), Some("b"), || (24, 1)), Recognised::Renumbered);
        assert_eq!(recognise(Some("a"), Some("b"), || (3, 3)), Recognised::Renumbered);
        // Nothing found there before: nothing to lose by looking.
        assert_eq!(recognise(Some("a"), Some("b"), || (0, 0)), Recognised::Renumbered);
    }

    #[test]
    fn another_card_in_the_same_place_is_not_taken_for_the_source() {
        assert_eq!(recognise(Some("a"), Some("b"), || (24, 0)), Recognised::Different);
        assert_eq!(recognise(Some("a"), Some("b"), || (1, 0)), Recognised::Different);
    }

    #[test]
    fn the_files_looked_for_are_few_and_spread_through_the_list() {
        assert!(files_to_look_for(0).is_empty());
        assert_eq!(files_to_look_for(3), vec![0, 1, 2]);
        let many = files_to_look_for(10_000);
        assert_eq!(many.len(), FILES_LOOKED_FOR);
        assert_eq!(many[0], 0);
        assert!(many[FILES_LOOKED_FOR - 1] > 9_000);
        assert!(many.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_mark_with_nothing_in_it_is_written_as_nothing() {
        assert_eq!(serde_json::to_string(&Mark::default()).unwrap(), "{}");
        let read: Mark = serde_json::from_str(r#"{"volume":"device 9","later":"kept out"}"#).unwrap();
        assert_eq!(read.volume.as_deref(), Some("device 9"));
    }
}
