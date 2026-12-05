//! How a destination folder is reached: is it a disk in this computer, or
//! somewhere across a network?
//!
//! It matters for speed. Writing to a disk, one file at a time is best:
//! several at once only make the disk hop about. Writing across a network,
//! most of the time for a small file goes on waiting for the far end to
//! answer, so several at once is several times quicker. A folder gives no
//! sign of which it is from its name alone: `Z:\Backups` may be a disk in
//! the machine or storage in another country.

use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
mod linux;

/// How many files to send at once to a folder across a network. Fewer than
/// to cloud storage: a file share copes less well with many writers.
pub const AT_ONCE_ACROSS_A_NETWORK: usize = 4;

/// Which disk (volume) a folder is on, as a name to remember and compare,
/// or `None` when the system cannot say. A drive unplugged from under a
/// folder that was its mount point can leave an empty folder behind on the
/// computer's own disk, at the same path: this is how the two are told
/// apart.
///
/// On macOS and Linux it is the folder's device number, which the standard
/// library gives without calling the system directly. On Windows it is the
/// volume's own name (`\\?\Volume{...}\`), which stays the same whatever
/// letter the drive is given (`keevoro_frame::drives::volume_of`). A
/// device number can change when the same drive is plugged in again, so
/// it is only ever used together with what is in the folder: see
/// [`crate::confirm`].
pub fn volume_of(folder: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(folder).ok().map(|m| format!("device {}", m.dev()))
    }
    #[cfg(windows)]
    {
        keevoro_frame::drives::volume_of(folder)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = folder;
        None
    }
}

/// Disks pretended for a test: a folder, and what a disk mounted there
/// would say of itself. No computer this is tested on lets a test plug a
/// card into another reader, so a test says where one "is" instead.
static PRETENDED: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(Vec::new());

/// For tests only: from now on the folder `at` reads as the root of a
/// disk that says `disk` of itself, while that folder is there.
#[doc(hidden)]
pub fn pretend_disk(at: &Path, disk: &str) {
    let mut pretended = PRETENDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    pretended.retain(|(place, _)| place != at);
    pretended.push((at.to_path_buf(), disk.to_string()));
}

/// The pretended disks whose folders are there now.
fn pretended() -> Vec<(PathBuf, String)> {
    let pretended = PRETENDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    pretended.iter().filter(|(place, _)| place.is_dir()).cloned().collect()
}

/// What the disk a folder is on says of itself, as a name to remember and
/// compare: the kind of filesystem, what is written into it to tell it
/// from any other (the serial number from when it was formatted on
/// Windows, the volume's UUID on a Mac, the filesystem's UUID on Linux),
/// and its size. It is on the disk, not given by this computer, so it is
/// the same under any letter or name and in any reader. A share mounted
/// on a Mac or on Linux has no such thing to read, and is known by its
/// server and its name instead (`keevoro_core::recognise::share_said`).
/// `None` when the system cannot say: a folder that is not there, a share
/// named in the path itself (`\\server\share`, as Windows keeps one, which
/// is its name already), and a disk that says nothing of itself.
pub fn disk_of(folder: &Path) -> Option<String> {
    if let Some((_, disk)) = pretended()
        .into_iter()
        .filter(|(place, _)| folder.starts_with(place))
        .max_by_key(|(place, _)| place.as_os_str().len())
    {
        return folder.exists().then_some(disk);
    }
    if is_across_a_network(folder) {
        return None;
    }
    read_disk_of(folder)
}

/// What a Mac says of something mounted there: a disk's own words, or
/// what a share is known by.
#[cfg(not(target_os = "linux"))]
fn said_of(mounted: &keevoro_frame::drives::Mounted) -> Option<String> {
    if mounted.local {
        keevoro_frame::drives::disk_of(&mounted.at)
    } else {
        keevoro_core::recognise::share_said(&mounted.filesystem, &mounted.from)
    }
}

/// What this computer reads of the disk `folder` is on: from the system's
/// own files on Linux, by asking the system on Windows and a Mac. A share
/// mounted on a Mac or on Linux is known by its server and its name.
fn read_disk_of(folder: &Path) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        linux::disk_of(folder)
    }
    #[cfg(not(target_os = "linux"))]
    {
        keevoro_frame::drives::disk_of(folder).or_else(|| {
            keevoro_frame::drives::mounted_at(folder)
                .filter(|mounted| !mounted.local)
                .and_then(|mounted| said_of(&mounted))
        })
    }
}

/// The disks and shares this computer has now that say what they are, and
/// where each is mounted in its real form.
fn read_disks_now() -> Vec<(PathBuf, String)> {
    #[cfg(target_os = "linux")]
    {
        linux::disks_now()
    }
    // A Mac's own list, which has the shares in it and waits on no server.
    #[cfg(target_os = "macos")]
    {
        keevoro_frame::drives::mounted_now()
            .into_iter()
            .filter_map(|mounted| Some((mounted.at.clone(), said_of(&mounted)?)))
            .collect()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let disks = sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing());
        disks
            .list()
            .iter()
            .filter_map(|disk| {
                let at = std::fs::canonicalize(disk.mount_point()).ok()?;
                let said = keevoro_frame::drives::disk_of(&at)?;
                Some((at, said))
            })
            .collect()
    }
}

/// The disks in this computer now that say what they are, and the shares
/// mounted on it: where each is mounted, in its real form (as a source's
/// place is kept), and what it says of itself or is known by. From the
/// system's own list, with nothing asked of any server, so it never waits
/// on one that is switched off. On Windows a share is not among them: a
/// source on one is kept by the share's own name whatever letter it is
/// mapped to, so there is nowhere to follow it.
pub fn disks_now() -> Vec<(PathBuf, String)> {
    let mut now = read_disks_now();
    now.extend(pretended());
    now
}

/// Where on its disk `place` is, given what that disk says of itself
/// (`said`, from [`disk_of`]) and the disks here now: nothing for the whole
/// disk, else its path under the disk's root, such as "Photos/Dad".
///
/// `None` when the disk is not mounted anywhere above `place`. That
/// happens: a Mac keeps the home folders on one volume and shows them
/// under another's root, and a folder of a disk can be mounted on its own.
/// Then the source is still known by its disk, but where on the disk it is
/// cannot be said, so it is never followed anywhere.
pub fn on_which(place: &Path, said: &str, disks: &[(PathBuf, String)]) -> Option<String> {
    let (root, _) = disks
        .iter()
        .filter(|(root, disk)| disk == said && place.starts_with(root))
        .max_by_key(|(root, _)| root.as_os_str().len())?;
    Some(place.strip_prefix(root).ok()?.to_string_lossy().into_owned())
}

/// Is a source there to be read: the one rule for "plugged in", used by a
/// search, looking again, a backup and the check for duplicates alike. A
/// source whose root is not a folder now (a card in a drawer, a drive
/// unplugged, a share out of reach) is not, and nothing found on it is
/// forgotten or tried file by file.
pub fn is_there(root: &Path) -> bool {
    root.is_dir()
}

/// Is this folder across a network?
///
/// On Windows the system is asked what the path really is. A mapped drive
/// letter such as `Z:` comes back as the share it stands for
/// (`\\server\share`), which is how a network drive is told from a disk
/// without any special permissions. Elsewhere this cannot yet tell, and
/// says no, which only means files go one at a time as before.
pub fn is_across_a_network(folder: &Path) -> bool {
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    names_a_share(&real.to_string_lossy()) || names_a_share(&folder.to_string_lossy())
}

/// Does this path, as written, name a network share? `\\server\share\...`
/// does, and so does the long form Windows uses for the same thing,
/// `\\?\UNC\server\share\...`. An ordinary long path, `\\?\C:\...`, does not.
fn names_a_share(path: &str) -> bool {
    let path = path.replace('/', "\\");
    match path.strip_prefix(r"\\?\") {
        Some(long) => long.to_ascii_uppercase().starts_with(r"UNC\"),
        None => path.starts_with(r"\\") && path.len() > 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_and_one_inside_it_are_on_the_same_disk() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("Backup");
        std::fs::create_dir_all(&inside).unwrap();
        assert_eq!(volume_of(dir.path()), volume_of(&inside));
        assert_eq!(volume_of(&dir.path().join("not there")), None);
        if cfg!(any(unix, windows)) {
            assert!(volume_of(dir.path()).is_some());
        }
    }

    #[test]
    fn a_pretended_disk_says_what_it_is_while_its_folder_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("reader");
        let inside = card.join("Photos").join("Dad");
        std::fs::create_dir_all(&inside).unwrap();
        pretend_disk(&card, "exFAT 1A2B3C4D 63864569856");
        assert_eq!(disk_of(&inside).as_deref(), Some("exFAT 1A2B3C4D 63864569856"));
        assert_eq!(disk_of(&card.join("not there")), None);

        // It is among the disks here now, and a folder on it is known by
        // where it is on the disk.
        let disks = disks_now();
        let said = "exFAT 1A2B3C4D 63864569856";
        assert_eq!(
            on_which(&inside, said, &disks),
            Some(Path::new("Photos").join("Dad").to_string_lossy().into_owned())
        );
        assert_eq!(on_which(&card, said, &disks).as_deref(), Some(""), "the whole disk");
        // A disk that is not mounted above the folder: where on it the
        // folder is cannot be said.
        assert_eq!(on_which(&inside, "APFS 5E6F7A8B 1", &disks), None);

        // Another card in the same reader says something else.
        pretend_disk(&card, "exFAT 5E6F7A8B 63864569856");
        assert_eq!(disk_of(&card).as_deref(), Some("exFAT 5E6F7A8B 63864569856"));

        // Pulled out: it says nothing, and is not among the disks.
        std::fs::remove_dir_all(&card).unwrap();
        assert_eq!(disk_of(&card), None);
        assert!(disks_now().iter().all(|(root, _)| root != &card));
    }

    #[test]
    fn a_folder_across_a_network_is_not_asked_what_disk_it_is_on() {
        assert_eq!(disk_of(Path::new(r"\\nas.example.net\photos\Dad")), None);
    }

    #[test]
    fn a_share_is_told_from_a_disk_by_what_the_path_really_is() {
        // What Windows says a mapped network drive really is.
        assert!(names_a_share(r"\\?\UNC\nas.example.net\backup\Keevoro"));
        assert!(names_a_share(r"\\nas\photos"));
        assert!(names_a_share("//nas/photos"));
        // Disks, however they are written.
        assert!(!names_a_share(r"\\?\C:\Users\You\Pictures"));
        assert!(!names_a_share(r"D:\Backups"));
        assert!(!names_a_share("/Volumes/Backup"));
        assert!(!names_a_share(r"\\"));
    }

    #[test]
    fn a_folder_on_this_computer_is_not_across_a_network() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_across_a_network(dir.path()));
        // A folder that is not there yet is judged by its name.
        assert!(!is_across_a_network(&dir.path().join("not made yet")));
    }
}
