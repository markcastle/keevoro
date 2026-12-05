//! Hearing that a drive arrived or left, and which disk a folder is on.
//!
//! The first screen offers the drives plugged in by name. It looks again by
//! itself every couple of seconds while it is showing (that check is cheap
//! and needs nothing from here), and on Windows the system's own notice
//! makes it look at once: Windows tells every top-level window when a
//! volume arrives or is removed (`WM_DEVICECHANGE` with
//! `DBT_DEVICEARRIVAL` or `DBT_DEVICEREMOVECOMPLETE`, for a
//! `DBT_DEVTYP_VOLUME`), including a memory card pushed into a reader that
//! was already plugged in. A message-only window is not told of such
//! broadcasts, so the window here is an ordinary top-level one that is
//! never shown, on a thread of its own with its own message loop.
//!
//! On macOS and Linux the notices need a run loop (Disk Arbitration) or a
//! device library (udev) that would bring far more of this crate's sort of
//! code for no gain over the check every couple of seconds, which reads one
//! small list the system keeps in memory. So there [`on_change`] answers
//! false and the check alone does the work.
//!
//! [`volume_of`] names the volume a folder is on, so a backup folder whose
//! drive was unplugged, leaving an empty folder behind on the computer's
//! own disk, is not taken for the backup's drive. On macOS and Linux the
//! standard library says this without calling the system directly (the
//! folder's device number), so it is not here; on Windows it is the
//! volume's own name, `\\?\Volume{...}\`, which stays the same whatever
//! letter the drive is given.

use std::path::Path;

/// What is told that a drive arrived or left.
pub type Notice = Box<dyn Fn() + Send + Sync>;

/// Asks to be told, by `notice`, each time a drive arrives or leaves. True
/// when this computer will tell; false when it will not (macOS and Linux),
/// and the caller should look again from time to time instead. Asking a
/// second time keeps the first `notice`.
pub fn on_change(notice: Notice) -> bool {
    imp::on_change(notice)
}

/// The name of the volume `folder` is on, on Windows; `None` elsewhere, and
/// when the system cannot say (a folder that is not there).
pub fn volume_of(folder: &Path) -> Option<String> {
    imp::volume_of(folder)
}

/// What the disk `folder` is on says of itself: the kind of filesystem,
/// what is written into it to tell it from any other (on Windows the
/// serial number from when it was formatted, on a Mac the volume's UUID),
/// and its size, such as "exFAT 1A2B3C4D 63864569856". Unlike the volume's
/// name, which this computer gives, this is on the disk, so it is the same
/// in any reader and under any letter or name, and two cards in turn in
/// one reader differ. `None` on Linux (read in `keevoro_engine::reach`),
/// for a folder that is not there or across a network, and for a disk
/// that says nothing of itself.
pub fn disk_of(folder: &Path) -> Option<String> {
    imp::disk_of(folder)
}

/// Something mounted on a Mac, as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mounted {
    /// Where it is mounted: `/Volumes/photos`.
    pub at: std::path::PathBuf,
    /// Where the system says it comes from: a device (`/dev/disk3s1`), or
    /// for a share its server and name (`//you@nas.example.net/photos`).
    pub from: String,
    /// The kind of filesystem: `apfs`, `smbfs`.
    pub filesystem: String,
    /// Whether it is a disk in or plugged into this computer, rather than
    /// a share on another.
    pub local: bool,
}

/// Everything mounted now, on a Mac; nothing elsewhere. Asked without
/// waiting: the system answers from what it already knows of each, so a
/// share whose server is switched off does not hold this up.
pub fn mounted_now() -> Vec<Mounted> {
    imp::mounted_now()
}

/// What `folder` is mounted under, on a Mac; `None` elsewhere and for a
/// folder that is not there.
pub fn mounted_at(folder: &Path) -> Option<Mounted> {
    imp::mounted_at(folder)
}

#[cfg(windows)]
mod imp {
    use super::Notice;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::OnceLock;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage,
        DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_VOLUME, DEV_BROADCAST_HDR, MSG, WINDOW_EX_STYLE,
        WM_DEVICECHANGE, WNDCLASSW, WS_OVERLAPPED,
    };

    /// Who to tell. Set once; the window's procedure has nowhere else to
    /// find it.
    static NOTICE: OnceLock<Notice> = OnceLock::new();

    pub fn on_change(notice: Notice) -> bool {
        if NOTICE.set(notice).is_err() {
            // Already listening.
            return true;
        }
        std::thread::Builder::new()
            .name("keevoro drives".into())
            .spawn(listen)
            .is_ok()
    }

    /// Makes the hidden window and hands it every message until the
    /// program ends.
    fn listen() {
        // SAFETY: GetModuleHandleW(None) gives this program's own module,
        // which needs no freeing.
        let Ok(module) = (unsafe { GetModuleHandleW(PCWSTR::null()) }) else {
            return;
        };
        let class = w!("KeevoroDriveNotices");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        // SAFETY: the class lives for the whole call, and its name is a
        // static wide string.
        if unsafe { RegisterClassW(&window_class) } == 0 {
            return;
        }
        // SAFETY: a plain window of the class just registered, never shown,
        // with no parent, menu or creation data.
        let made = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                w!("Keevoro"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module.into()),
                None,
            )
        };
        if made.is_err() {
            return;
        }
        let mut message = MSG::default();
        // SAFETY: the message is a live struct on this thread, which owns
        // the window, so its messages come here. GetMessageW answers 0 when
        // the program ends and -1 on a problem; both stop the loop.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: the message was just filled in by GetMessageW.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// The hidden window's procedure: a volume arrived or was removed is
    /// told; everything else is left to Windows.
    unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_DEVICECHANGE {
            let event = u32::try_from(wparam.0).unwrap_or(0);
            if event == DBT_DEVICEARRIVAL || event == DBT_DEVICEREMOVECOMPLETE {
                let header = lparam.0 as *const DEV_BROADCAST_HDR;
                // SAFETY: for these two events Windows passes a pointer to
                // a broadcast header that is valid for this call; it is
                // checked for null and only its type is read.
                let volume = !header.is_null() && unsafe { (*header).dbch_devicetype } == DBT_DEVTYP_VOLUME;
                if volume {
                    if let Some(notice) = NOTICE.get() {
                        notice();
                    }
                }
            }
            return LRESULT(1);
        }
        // SAFETY: passing on the very message Windows gave this window.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    pub fn volume_of(folder: &Path) -> Option<String> {
        // Windows will name the volume a path would be on even when nothing
        // is there. A folder that is not there is on no disk.
        if !folder.exists() {
            return None;
        }
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut root = [0u16; 1024];
        // SAFETY: the path ends in a nul, and the buffer's length is given.
        unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root) }.ok()?;
        let mut name = [0u16; 64];
        // SAFETY: the mount point came back nul-terminated from Windows,
        // and the buffer is longer than any volume name (49 characters).
        unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut name) }.ok()?;
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..len]))
    }

    pub fn disk_of(folder: &Path) -> Option<String> {
        if !folder.exists() {
            return None;
        }
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut root = [0u16; 1024];
        // SAFETY: the path ends in a nul, and the buffer's length is given.
        unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root) }.ok()?;
        let mut serial = 0u32;
        let mut filesystem = [0u16; 64];
        // SAFETY: the mount point came back nul-terminated from Windows;
        // the serial number is written to a u32 that outlives the call,
        // and the filesystem's name to a buffer whose length is given.
        unsafe {
            GetVolumeInformationW(
                PCWSTR(root.as_ptr()),
                None,
                Some(&mut serial),
                None,
                None,
                Some(&mut filesystem),
            )
        }
        .ok()?;
        // No serial number says nothing of which disk this is.
        if serial == 0 {
            return None;
        }
        let mut bytes = 0u64;
        // SAFETY: as above, and the size is written to a u64 that outlives
        // the call.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut bytes), None) }.ok()?;
        let len = filesystem.iter().position(|&c| c == 0).unwrap_or(filesystem.len());
        Some(format!(
            "{} {serial:08X} {bytes}",
            String::from_utf16_lossy(&filesystem[..len])
        ))
    }

    pub fn mounted_now() -> Vec<super::Mounted> {
        Vec::new()
    }

    pub fn mounted_at(_folder: &Path) -> Option<super::Mounted> {
        None
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Notice;
    use std::path::Path;

    pub fn on_change(_notice: Notice) -> bool {
        false
    }

    pub fn volume_of(_folder: &Path) -> Option<String> {
        None
    }

    /// On Linux the system's own files say it, with no call into the
    /// system, so it is read in `keevoro_engine::reach`.
    #[cfg(not(target_os = "macos"))]
    pub fn disk_of(_folder: &Path) -> Option<String> {
        None
    }

    #[cfg(not(target_os = "macos"))]
    pub fn mounted_now() -> Vec<super::Mounted> {
        Vec::new()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn mounted_at(_folder: &Path) -> Option<super::Mounted> {
        None
    }

    /// The text in one of the fixed-length fields the system fills in, up
    /// to its nul.
    #[cfg(target_os = "macos")]
    fn text(field: &[libc::c_char]) -> Vec<u8> {
        field.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect()
    }

    /// What the system says of one mounted filesystem, in our own words.
    #[cfg(target_os = "macos")]
    fn mounted(fs: &libc::statfs) -> super::Mounted {
        use std::os::unix::ffi::OsStringExt;
        super::Mounted {
            at: std::ffi::OsString::from_vec(text(&fs.f_mntonname)).into(),
            from: String::from_utf8_lossy(&text(&fs.f_mntfromname)).into_owned(),
            filesystem: String::from_utf8_lossy(&text(&fs.f_fstypename)).into_owned(),
            local: fs.f_flags & (libc::MNT_LOCAL as u32) != 0,
        }
    }

    /// What the system says of the filesystem `folder` is on.
    #[cfg(target_os = "macos")]
    fn statfs_of(folder: &Path) -> Option<libc::statfs> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
        let mut fs = std::mem::MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: the path ends in a nul, and `statfs` writes the whole of
        // the struct it is given when it answers 0.
        if unsafe { libc::statfs(path.as_ptr(), fs.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: `statfs` answered 0, so it filled the struct in.
        Some(unsafe { fs.assume_init() })
    }

    #[cfg(target_os = "macos")]
    pub fn mounted_at(folder: &Path) -> Option<super::Mounted> {
        statfs_of(folder).map(|fs| mounted(&fs))
    }

    #[cfg(target_os = "macos")]
    pub fn mounted_now() -> Vec<super::Mounted> {
        // SAFETY: with no buffer, `getfsstat` only counts what is mounted.
        let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
        let Ok(count) = usize::try_from(count) else {
            return Vec::new();
        };
        // Room for a few more, in case something is mounted meanwhile.
        let mut list: Vec<libc::statfs> = Vec::with_capacity(count + 8);
        let Ok(bytes) = libc::c_int::try_from(list.capacity() * std::mem::size_of::<libc::statfs>()) else {
            return Vec::new();
        };
        // SAFETY: the buffer has room for `bytes` bytes, as it is told, and
        // `getfsstat` writes whole structs into it and says how many.
        let filled = unsafe { libc::getfsstat(list.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
        let Ok(filled) = usize::try_from(filled) else {
            return Vec::new();
        };
        // SAFETY: `getfsstat` filled in that many, and never more than
        // there was room for.
        unsafe { list.set_len(filled.min(list.capacity())) };
        list.iter().map(mounted).collect()
    }

    /// The volume `folder` is on: the kind of filesystem, the volume's
    /// UUID and its size. The UUID is kept in the filesystem itself (or,
    /// for a card formatted FAT or exFAT, made by macOS from the serial
    /// number written when it was formatted), so it is the same in any
    /// reader and under any name.
    #[cfg(target_os = "macos")]
    pub fn disk_of(folder: &Path) -> Option<String> {
        /// What `getattrlist` writes for a volume's UUID alone: how long
        /// the answer is, then the sixteen bytes.
        #[repr(C)]
        struct Answer {
            length: u32,
            uuid: [u8; 16],
        }

        let mounted = statfs_of(folder)?;
        // A share on another computer is known by its name, not asked.
        if mounted.f_flags & (libc::MNT_LOCAL as u32) == 0 {
            return None;
        }
        // SAFETY: a struct of plain numbers, for which all zeros is "ask
        // for nothing".
        let mut wanted: libc::attrlist = unsafe { std::mem::zeroed() };
        wanted.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        wanted.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
        let mut answer = Answer {
            length: 0,
            uuid: [0; 16],
        };
        // SAFETY: the mount point came back nul-terminated from `statfs`;
        // `wanted` and `answer` outlive the call, and the size given is
        // the size of `answer`, which is laid out as the system writes it.
        let asked = unsafe {
            libc::getattrlist(
                mounted.f_mntonname.as_ptr(),
                std::ptr::from_mut(&mut wanted).cast(),
                std::ptr::from_mut(&mut answer).cast(),
                std::mem::size_of::<Answer>(),
                0,
            )
        };
        // No UUID says nothing of which disk this is.
        if asked != 0 || (answer.length as usize) < std::mem::size_of::<Answer>() || answer.uuid == [0; 16] {
            return None;
        }
        let filesystem = String::from_utf8_lossy(&text(&mounted.f_fstypename)).into_owned();
        let bytes = u64::from(mounted.f_bsize).saturating_mul(mounted.f_blocks);
        Some(format!("{filesystem} {} {bytes}", super::uuid_text(&answer.uuid)))
    }
}

/// A UUID's sixteen bytes as they are written: `1A2B3C4D-5E6F-...`.
#[cfg(any(target_os = "macos", test))]
fn uuid_text(uuid: &[u8; 16]) -> String {
    let hex: Vec<String> = uuid.iter().map(|byte| format!("{byte:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        hex[..4].concat(),
        hex[4..6].concat(),
        hex[6..8].concat(),
        hex[8..10].concat(),
        hex[10..].concat()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_to_hear_of_drives_says_whether_this_computer_will_tell() {
        assert_eq!(on_change(Box::new(|| {})), cfg!(windows));
    }

    #[test]
    fn a_folders_volume_is_named_where_the_system_says_it() {
        let dir = std::env::temp_dir();
        let named = volume_of(&dir);
        if cfg!(windows) {
            assert!(named.is_some_and(|n| n.starts_with(r"\\?\Volume{")));
        } else {
            assert_eq!(named, None, "the standard library says it there");
        }
    }

    #[test]
    fn a_disk_says_what_it_is_where_the_system_reads_it() {
        let dir = std::env::temp_dir();
        let said = disk_of(&dir);
        if cfg!(any(windows, target_os = "macos")) {
            // The kind of filesystem, what tells it apart and its size.
            let said = said.unwrap_or_default();
            let parts: Vec<&str> = said.split(' ').collect();
            assert_eq!(parts.len(), 3, "{said}");
            // A serial number on Windows, a UUID on a Mac.
            let told_apart = if cfg!(windows) {
                parts[1].len() == 8 && u32::from_str_radix(parts[1], 16).is_ok()
            } else {
                parts[1].len() == 36
            };
            assert!(told_apart, "{said}");
            assert!(parts[2].parse::<u64>().is_ok_and(|bytes| bytes > 0), "{said}");
            // The same for a folder on it, and nothing for one not there.
            assert_eq!(disk_of(&dir.join(".")), Some(said));
        } else {
            assert_eq!(said, None);
        }
        assert_eq!(disk_of(&dir.join("not there at all")), None);
    }

    #[test]
    fn what_is_mounted_is_listed_on_a_mac_and_nowhere_else() {
        let dir = std::env::temp_dir();
        let mounted = mounted_now();
        if cfg!(target_os = "macos") {
            // The disk the computer starts from is always among them.
            let root = mounted.iter().find(|m| m.at == Path::new("/"));
            assert!(root.is_some_and(|m| m.local && !m.filesystem.is_empty()), "{mounted:?}");
            let at = mounted_at(&dir);
            assert!(at.is_some_and(|m| m.local && mounted.contains(&m)), "{mounted:?}");
        } else {
            assert!(mounted.is_empty());
            assert_eq!(mounted_at(&dir), None);
        }
        assert_eq!(mounted_at(&dir.join("not there at all")), None);
    }

    #[test]
    fn a_uuid_is_written_as_the_system_writes_it() {
        let uuid = [
            0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x47, 0x08, 0x91, 0xa2, 0xb3, 0xc4, 0xd5, 0xe6, 0xf7, 0x08,
        ];
        assert_eq!(uuid_text(&uuid), "1A2B3C4D-5E6F-4708-91A2-B3C4D5E6F708");
    }
}
