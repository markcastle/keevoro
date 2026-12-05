//! What a disk says of itself on Linux, read from the system's own files
//! with no call into the system.
//!
//! `/proc/self/mountinfo` says which device is mounted where and as what
//! kind of filesystem. `/dev/disk/by-uuid` names each device by the UUID
//! written into its filesystem when it was formatted (for a card formatted
//! FAT or exFAT, its serial number, as `1A2B-3C4D`), and
//! `/sys/class/block/<device>/size` gives its size. The UUID is on the
//! disk, so it is the same whatever the disk is called, wherever it is
//! mounted and whichever socket it is in; the device number the computer
//! gives it is none of those.
//!
//! A share on another computer has no UUID to read. It is known by the
//! server and the share it is mounted from, which the same list gives
//! (`keevoro_core::recognise::share_said`), so nothing is asked of its
//! server and nothing waits on one that is switched off.
//!
//! Only the whole of a filesystem says what it is. A filesystem kept in
//! memory, a folder of a disk or of a share mounted somewhere else on its
//! own (a bind mount), and a share opened from the file manager without
//! being mounted (under `/run/user/.../gvfs`) say nothing, and are known
//! as before.

use std::path::{Path, PathBuf};

/// One line of the system's list of what is mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mount {
    /// Where it is mounted.
    pub(super) at: PathBuf,
    /// The device it is on, when it is a whole filesystem on a device.
    pub(super) device: Option<PathBuf>,
    /// The kind of filesystem: `exfat`, `ext4`.
    pub(super) filesystem: String,
    /// What it is known by, when it is the whole of a share on another
    /// computer: `share //nas.example.net/photos`.
    pub(super) share: Option<String>,
}

/// A field of the list as it was before the system wrote a space, a tab,
/// a new line or a backslash in it as `\040` and the like.
fn unescaped(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = bytes.get(i + 1..i + 4).filter(|_| bytes[i] == b'\\');
        match octal
            .and_then(|d| std::str::from_utf8(d).ok())
            .and_then(|d| u8::from_str_radix(d, 8).ok())
        {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What is mounted, from the text of `/proc/self/mountinfo`, in its order:
/// a later line at the same place covers an earlier one. A line that
/// cannot be read is passed over.
pub(super) fn mounts(mountinfo: &str) -> Vec<Mount> {
    mountinfo
        .lines()
        .filter_map(|line| {
            // id, parent, major:minor, root, mount point, options, any
            // number of optional fields, "-", kind, source, more options.
            let (before, after) = line.split_once(" - ")?;
            let mut before = before.split(' ');
            let root = before.nth(3)?;
            let at = before.next()?;
            let mut after = after.split(' ');
            let filesystem = after.next()?;
            let source = after.next()?;
            let source = unescaped(source);
            // Only the whole of a filesystem: on a device, or a share.
            let whole = root == "/";
            Some(Mount {
                at: PathBuf::from(unescaped(at)),
                device: (whole && source.starts_with("/dev/")).then(|| PathBuf::from(&source)),
                share: whole
                    .then(|| keevoro_core::recognise::share_said(filesystem, &source))
                    .flatten(),
                filesystem: filesystem.to_string(),
            })
        })
        .collect()
}

/// What `folder` is mounted under: the deepest place it is inside, and of
/// several mounted at that place, the last, which covers the others.
pub(super) fn mount_of<'a>(folder: &Path, mounts: &'a [Mount]) -> Option<&'a Mount> {
    let mut found: Option<&Mount> = None;
    for mount in mounts.iter().filter(|m| folder.starts_with(&m.at)) {
        if found.is_none_or(|f| mount.at.as_os_str().len() >= f.at.as_os_str().len()) {
            found = Some(mount);
        }
    }
    found
}

/// The UUID `by_uuid` (the folder `/dev/disk/by-uuid`) gives `device`: the
/// name of the link there that leads to it.
pub(super) fn uuid_of(device: &Path, by_uuid: &Path) -> Option<String> {
    let device = std::fs::canonicalize(device).ok()?;
    std::fs::read_dir(by_uuid)
        .ok()?
        .filter_map(Result::ok)
        .find(|entry| std::fs::canonicalize(entry.path()).is_ok_and(|leads_to| leads_to == device))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
}

/// The size of `device` in bytes, from `sys_block` (the folder
/// `/sys/class/block`), which counts it in sectors of 512 bytes whatever
/// the disk's own sectors are.
pub(super) fn bytes_of(device: &Path, sys_block: &Path) -> Option<u64> {
    let device = std::fs::canonicalize(device).ok()?;
    let sectors = std::fs::read_to_string(sys_block.join(device.file_name()?).join("size")).ok()?;
    sectors.trim().parse::<u64>().ok()?.checked_mul(512)
}

/// What a mounted disk says of itself, such as
/// "exfat 1A2B-3C4D 63864569856", or what a share is known by: nothing for
/// a disk without a UUID, and without its size when the system does not
/// give one.
pub(super) fn said(mount: &Mount, by_uuid: &Path, sys_block: &Path) -> Option<String> {
    // A share is known by its name, which the list of what is mounted
    // gives: nothing is asked of its server.
    if let Some(share) = &mount.share {
        return Some(share.clone());
    }
    let device = mount.device.as_deref()?;
    let uuid = uuid_of(device, by_uuid)?;
    Some(match bytes_of(device, sys_block) {
        Some(bytes) => format!("{} {uuid} {bytes}", mount.filesystem),
        None => format!("{} {uuid}", mount.filesystem),
    })
}

const BY_UUID: &str = "/dev/disk/by-uuid";
const SYS_BLOCK: &str = "/sys/class/block";

fn mounted_now() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|text| mounts(&text))
        .unwrap_or_default()
}

/// What the disk `folder` is on says of itself, if it is there and on a
/// disk that does.
pub(super) fn disk_of(folder: &Path) -> Option<String> {
    let folder = std::fs::canonicalize(folder).ok()?;
    said(
        mount_of(&folder, &mounted_now())?,
        Path::new(BY_UUID),
        Path::new(SYS_BLOCK),
    )
}

/// Every disk mounted now that says what it is, and where.
pub(super) fn disks_now() -> Vec<(PathBuf, String)> {
    let mounts = mounted_now();
    mounts
        .iter()
        // One covered by another mounted at the same place is not there.
        .filter(|mount| mount_of(&mount.at, &mounts) == Some(*mount))
        .filter_map(|mount| Some((mount.at.clone(), said(mount, Path::new(BY_UUID), Path::new(SYS_BLOCK))?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the system writes it: a system disk, a card whose name has a
    /// space in it, a share, a filesystem in memory, and one folder of the
    /// card mounted again somewhere else.
    const MOUNTINFO: &str = "\
27 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
24 27 0:6 / /dev rw,relatime - devtmpfs devtmpfs rw,size=8226480k
88 27 8:17 / /media/you/Mum's\\040card rw,nosuid,nodev shared:52 master:3 - exfat /dev/sdb1 rw,uid=1000
91 27 0:55 / /mnt/nas rw,relatime - cifs //nas.example.net/photos rw,vers=3.0
95 27 0:57 / /mnt/attic rw,relatime - nfs4 attic.example.net:/export/Old\\040photos rw,vers=4.2
96 27 0:58 /Dad /mnt/dad rw,relatime - cifs //nas.example.net/photos rw,vers=3.0
93 27 8:17 /DCIM /home/you/camera rw,relatime - exfat /dev/sdb1 rw,uid=1000
this line is not one of them
";

    #[test]
    fn the_list_of_what_is_mounted_is_read_as_the_system_writes_it() {
        let mounts = mounts(MOUNTINFO);
        let read: Vec<(&str, Option<&str>, Option<&str>)> = mounts
            .iter()
            .map(|m| {
                (
                    m.at.to_str().unwrap(),
                    m.device.as_deref().and_then(Path::to_str),
                    m.share.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("/", Some("/dev/nvme0n1p2"), None),
                ("/dev", None, None),
                ("/media/you/Mum's card", Some("/dev/sdb1"), None),
                // A share is known by its server and its name.
                ("/mnt/nas", None, Some("share //nas.example.net/photos")),
                ("/mnt/attic", None, Some("share attic.example.net:/export/Old photos")),
                // One folder of a share says nothing.
                ("/mnt/dad", None, None),
                // Nor does one folder of a disk.
                ("/home/you/camera", None, None),
            ]
        );
        assert_eq!(mounts[2].filesystem, "exfat");
        // A share says what it is known by with nothing read or asked.
        let nowhere = Path::new("/not/there");
        assert_eq!(
            said(&mounts[3], nowhere, nowhere).as_deref(),
            Some("share //nas.example.net/photos")
        );
        assert_eq!(unescaped(r"a\134b\011c\012d"), "a\\b\tc\nd");
        assert_eq!(unescaped(r"ends in a \04"), r"ends in a \04", "not a whole one");
    }

    #[test]
    fn a_folder_is_on_the_deepest_place_it_is_inside_and_the_last_mounted_there() {
        let mut mounts = mounts(MOUNTINFO);
        let at = |folder: &str, mounts: &[Mount]| mount_of(Path::new(folder), mounts).map(|m| m.at.clone());
        assert_eq!(
            at("/media/you/Mum's card/DCIM/100CANON", &mounts),
            Some(PathBuf::from("/media/you/Mum's card"))
        );
        assert_eq!(at("/home/you/Pictures", &mounts), Some(PathBuf::from("/")));
        // Inside one folder of a disk mounted on its own: that, not the
        // disk under it.
        assert_eq!(
            mount_of(Path::new("/home/you/camera/100CANON"), &mounts).and_then(|m| m.device.clone()),
            None
        );
        // Another card mounted over the first covers it.
        mounts.push(Mount {
            at: PathBuf::from("/media/you/Mum's card"),
            device: Some(PathBuf::from("/dev/sdc1")),
            filesystem: "vfat".into(),
            share: None,
        });
        assert_eq!(
            mount_of(Path::new("/media/you/Mum's card"), &mounts).and_then(|m| m.device.clone()),
            Some(PathBuf::from("/dev/sdc1"))
        );
        assert_eq!(mount_of(Path::new("relative"), &mounts), None);
    }

    #[test]
    fn a_disk_says_its_kind_its_uuid_and_its_size() {
        let dir = tempfile::tempdir().unwrap();
        // The system's folders, as it lays them out.
        let dev = dir.path().join("dev");
        let by_uuid = dev.join("disk").join("by-uuid");
        let sys_block = dir.path().join("sys");
        std::fs::create_dir_all(&by_uuid).unwrap();
        for (device, uuid, sectors) in [("sdb1", "1A2B-3C4D", "124735488\n"), ("sdc1", "5E6F-7A8B", "many")] {
            std::fs::write(dev.join(device), "").unwrap();
            std::os::unix::fs::symlink(dev.join(device), by_uuid.join(uuid)).unwrap();
            std::fs::create_dir_all(sys_block.join(device)).unwrap();
            std::fs::write(sys_block.join(device).join("size"), sectors).unwrap();
        }
        std::os::unix::fs::symlink(dev.join("gone"), by_uuid.join("0000-0000")).unwrap();
        std::fs::write(dev.join("sdd1"), "").unwrap();
        let card = |device: Option<&str>| Mount {
            at: PathBuf::from("/media/you/Mum's card"),
            device: device.map(|d| dev.join(d)),
            filesystem: "exfat".into(),
            share: None,
        };
        let said = |mount: &Mount| said(mount, &by_uuid, &sys_block);
        assert_eq!(
            said(&card(Some("sdb1"))).as_deref(),
            Some("exfat 1A2B-3C4D 63864569856")
        );
        // Its size not given: still known by its UUID.
        assert_eq!(said(&card(Some("sdc1"))).as_deref(), Some("exfat 5E6F-7A8B"));
        // No UUID, no device, or a device that is not there: nothing.
        assert_eq!(said(&card(Some("sdd1"))), None);
        assert_eq!(said(&card(None)), None);
        assert_eq!(said(&card(Some("not there"))), None);
    }

    #[test]
    fn this_computer_is_asked_without_falling_over_whatever_it_is() {
        // What it says depends on the computer the test runs on; that it
        // answers, and the same each time, does not.
        let here = std::env::temp_dir();
        assert_eq!(disk_of(&here), disk_of(&here));
        assert_eq!(disk_of(&here.join("not there at all")), None);
        for (at, said) in disks_now() {
            assert_eq!(disk_of(&at), Some(said), "{}", at.display());
        }
    }
}
