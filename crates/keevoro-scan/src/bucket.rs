//! What a bucket source holds, worked out from its listing alone.
//!
//! Looking through a bucket downloads nothing: one paged listing gives each
//! object's name, size, when it was written, its tag and its storage class,
//! and that is all this needs. What a file is comes from its ending, as in
//! a survey; its date from its name or folders when they say, else when it
//! was written; its folders from its key, kept exactly as they are. Its
//! fingerprint is the quick one [`keevoro_core::bucket::quick_fingerprint`]
//! gives, unless Keevoro labelled the object with its whole fingerprint
//! when it backed it up, and the object is read in full when it is backed
//! up, as a folder source's file is. Pure: the engine lists, this decides.
//!
//! The same listing also gives the map of where the space goes in it
//! ([`map_of_listing`]): each `/` in a key makes a folder, as any bucket
//! browser shows it, so the map and the look inside behave as on a disk.

use crate::map::{Builder, CountedIn, FileSeen, Limits, Listing, Map};
use crate::{FoundItem, ScanReport, SkippedFolder};
use keevoro_core::bucket::{needs_restoring, quick_fingerprint, BucketPlace};
use keevoro_core::{
    best_date, date_from_filename, folder_hints, made_by_keevoro, DateGuess, DateSource, FolderHints, Kinds, MediaKind,
    PartialDate, SkipRules,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// One object, as its listing gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub bytes: u64,
    pub modified: Option<i64>,
    pub etag: Option<String>,
    pub class: Option<String>,
    /// The whole fingerprint Keevoro labelled it with when it backed it
    /// up, when it was asked for and is there.
    pub label: Option<String>,
}

/// What a look through `place` finds in `listed`, as a search's report: the
/// files Keevoro looks for, the folders it passes by (one of its own
/// backups, a hidden or system folder, one left out), and objects in
/// archive storage, which cannot be read until restored, as the files not
/// here, with their sizes.
pub fn found_in_listing(place: &BucketPlace, listed: &[Listed], kinds: &Kinds, skip: &SkipRules) -> ScanReport {
    let root = place.root();
    let start = place.listing_prefix();
    let mut report = ScanReport {
        root: PathBuf::from(&root),
        ..ScanReport::default()
    };
    let keevoros = keevoro_folders(&start, listed);

    let mut skipped: BTreeMap<String, keevoro_core::SkipReason> = BTreeMap::new();
    let mut items = Vec::new();
    'objects: for object in listed {
        let Some(rest) = object.key.strip_prefix(&start).filter(|r| !r.is_empty()) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        let (name, folders) = parts.split_last().unwrap_or((&"", &[]));
        // Keevoro's own backups, folders left out, and folders no search
        // looks in, each said once, by the folder.
        for (folder, reason) in &keevoros {
            if folder.is_empty() || rest.starts_with(&format!("{folder}/")) {
                skipped.entry(folder.clone()).or_insert(*reason);
                continue 'objects;
            }
        }
        for depth in 0..folders.len() {
            let folder = folders[..=depth].join("/");
            let reason = skip
                .skip_folder(folders[depth])
                .or_else(|| skip.own_place(&PathBuf::from(join(&root, &folder))));
            if let Some(reason) = reason {
                skipped.entry(folder).or_insert(reason);
                continue 'objects;
            }
        }
        if skip.skip_file(name).is_some() {
            continue;
        }
        let ending = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        let Some(kind) = kinds.looked_for(&ending) else {
            report.other_files += 1;
            continue;
        };
        let path = PathBuf::from(format!("{root}/{rest}"));
        if needs_restoring(object.class.as_deref()) {
            report.online_only.push(path);
            report.online_only_bytes.push(object.bytes);
            continue;
        }
        let modified = object
            .modified
            .and_then(PartialDate::from_unix_seconds)
            .map(|date| DateGuess {
                date,
                source: DateSource::Modified,
            });
        let named = date_from_filename(name).map(|date| DateGuess {
            date,
            source: DateSource::Filename,
        });
        let folder = match kind {
            // Music and other files keep their folders, starting with the source's.
            MediaKind::Other | MediaKind::Music => FolderHints {
                album: std::iter::once(place.name())
                    .chain(folders.iter().map(|f| (*f).to_string()))
                    .collect(),
                date: None,
                kept: false,
            },
            _ => folder_hints(folders),
        };
        let date = match kind {
            MediaKind::Other | MediaKind::Music => modified,
            _ => best_date(&[named, modified].into_iter().flatten().collect::<Vec<_>>()),
        };
        let (blake3, hashed) = match &object.label {
            Some(label) => (label.clone(), true),
            None => (
                quick_fingerprint(
                    &root,
                    &object.key,
                    object.bytes,
                    object.etag.as_deref(),
                    object.modified,
                ),
                false,
            ),
        };
        items.push(FoundItem {
            path,
            kind,
            mime: mime_of(kind, &ending),
            bytes: object.bytes,
            blake3: Some(blake3),
            hashed,
            date,
            folder,
            width: None,
            height: None,
            junk: None,
            modified: None,
        });
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    report.items = items;
    report.skipped = skipped
        .into_iter()
        .map(|(folder, reason)| SkippedFolder {
            path: PathBuf::from(join(&root, &folder)),
            reason,
        })
        .collect();
    report
}

/// Where the space goes in a bucket source, from its listing alone, as the
/// map a survey makes of a disk ([`crate::map`]): each prefix ending in `/`
/// is a folder, and the place itself (the whole bucket, or the folder in it
/// chosen when the source was added) is the top. Everything is counted,
/// photos or not. Folders Keevoro never looks through (its own backups,
/// hidden and system folders) are marked as a survey marks them, and objects
/// in archive storage, which cannot be read until restored, are counted as
/// a disk's files only online are. A key ending in `/` (a folder some
/// programs make by itself) is a folder, and empty parts of a key (`a//b`)
/// are passed over. Pure: the engine lists, this maps.
pub fn map_of_listing(place: &BucketPlace, listed: &[Listed], kinds: &Kinds, skip: &SkipRules, limits: Limits) -> Map {
    /// One folder: its subfolders by name, and its own objects.
    #[derive(Default)]
    struct Folder<'a> {
        folders: BTreeMap<&'a str, usize>,
        files: Vec<(&'a str, &'a Listed)>,
    }
    let root = place.root();
    let start = place.listing_prefix();
    let mut tree: Vec<Folder> = vec![Folder::default()];
    for object in listed {
        let Some((folders, name)) = folders_and_name(&start, &object.key) else {
            continue;
        };
        let mut at = 0;
        for part in folders {
            let next = tree.len();
            at = *tree[at].folders.entry(part).or_insert(next);
            if at == next {
                tree.push(Folder::default());
            }
        }
        if let Some(name) = name {
            tree[at].files.push((name, object));
        }
    }
    let keevoros: HashMap<String, keevoro_core::SkipReason> = keevoro_folders(&start, listed).into_iter().collect();
    let mut map = Builder::new(Path::new(&root), limits);
    // Parents before their subfolders, each folder's subfolders together,
    // as a survey fills the map.
    let mut queue = VecDeque::from([(0usize, CountedIn::Own(0), false, String::new())]);
    while let Some((at, mut into, mut passed_by, rel)) = queue.pop_front() {
        if !passed_by {
            let reason = skip
                .own_place(Path::new(&join(&root, &rel)))
                .or_else(|| keevoros.get(&rel).copied());
            if let Some(reason) = reason {
                into = match into {
                    CountedIn::Own(node) => {
                        map.passed_by(node, reason);
                        into
                    }
                    CountedIn::Above { node, .. } => CountedIn::Above { node, passed_by: true },
                };
                passed_by = true;
            }
        }
        let folder = &tree[at];
        let mut listing = Listing::default();
        for (name, object) in &folder.files {
            let on_list = name.rsplit_once('.').and_then(|(_, ending)| kinds.listed(ending));
            listing.file(
                &FileSeen {
                    name,
                    bytes: object.bytes,
                    listed: on_list.map(|(kind, _)| kind),
                    looked_for: on_list.is_some_and(|(_, on)| on),
                    online_only: needs_restoring(object.class.as_deref()),
                    system: skip.skip_file(name).is_some(),
                },
                &limits,
            );
        }
        let names: Vec<(&str, Option<keevoro_core::SkipReason>)> = folder
            .folders
            .keys()
            .map(|name| (*name, if passed_by { None } else { skip.skip_folder(name) }))
            .collect();
        let first = map.subfolders(into, &names);
        map.record(into, listing);
        let above_passed_by = matches!(into, CountedIn::Above { passed_by: true, .. });
        for (i, ((name, reason), child)) in names.iter().zip(folder.folders.values()).enumerate() {
            let child_passed_by = passed_by || reason.is_some();
            let child_into = match first {
                Some(first) => CountedIn::Own(first + u32::try_from(i).unwrap_or(0)),
                None => CountedIn::Above {
                    node: into.node(),
                    passed_by: child_passed_by || above_passed_by,
                },
            };
            queue.push_back((*child, child_into, child_passed_by, join(&rel, name)));
        }
    }
    map.finish()
}

/// Where an object is inside a place listed from `start` (its listing
/// prefix): the folders its key passes through, and its name, or no name
/// for a key ending in `/` (a folder some programs make by itself). Empty
/// parts of a key (`a//b`) and `.` are passed over. `None` for a key
/// outside the place, or the place itself.
pub fn folders_and_name<'a>(start: &str, key: &'a str) -> Option<(Vec<&'a str>, Option<&'a str>)> {
    let rest = key.strip_prefix(start)?;
    let mut parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if rest.ends_with('/') {
        return (!parts.is_empty()).then_some((parts, None));
    }
    let name = parts.pop()?;
    Some((parts, Some(name)))
}

/// The folders in a listing that Keevoro made (one of its backups, an old
/// library), each by where it is inside the place and why: known by their
/// note beside an `index` folder, as on a disk.
fn keevoro_folders(start: &str, listed: &[Listed]) -> Vec<(String, keevoro_core::SkipReason)> {
    let mut files_in: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut folders_in: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for object in listed {
        let Some(rest) = object.key.strip_prefix(start) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        for depth in 0..parts.len() {
            let folder = parts[..depth].join("/");
            if depth + 1 == parts.len() {
                files_in.entry(folder).or_default().insert(parts[depth].to_string());
            } else {
                folders_in.entry(folder).or_default().insert(parts[depth].to_string());
            }
        }
    }
    let none = BTreeSet::new();
    files_in
        .iter()
        .filter_map(|(folder, files)| {
            let folders = folders_in.get(folder).unwrap_or(&none);
            // `.keevoro/catalog.sqlite` is a file two folders down.
            let record = folders.contains(".keevoro")
                && files_in
                    .get(&join(folder, ".keevoro"))
                    .is_some_and(|f| f.contains("catalog.sqlite"));
            let reason = made_by_keevoro(
                &|name| {
                    if name == keevoro_core::RECORD {
                        record
                    } else {
                        files.contains(name)
                    }
                },
                &|name| folders.contains(name),
            )?;
            Some((folder.clone(), reason))
        })
        .collect()
}

fn join(base: &str, rest: &str) -> String {
    match (base.is_empty(), rest.is_empty()) {
        (_, true) => base.to_string(),
        (true, false) => rest.to_string(),
        (false, false) => format!("{base}/{rest}"),
    }
}

/// What kind of file it is, for where it is sent, from its ending: the
/// object is not opened to find out.
fn mime_of(kind: MediaKind, ending: &str) -> String {
    let known = match ending {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "heic" | "heif" => "image/heic",
        "webp" => "image/webp",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "3gp" => "video/3gpp",
        _ => "",
    };
    match (known, kind) {
        ("", MediaKind::Photo) => "image/octet-stream".to_string(),
        ("", MediaKind::Video) => "video/octet-stream".to_string(),
        ("", MediaKind::Other) => "application/octet-stream".to_string(),
        ("", MediaKind::Music) => "audio/octet-stream".to_string(),
        (known, _) => known.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use keevoro_core::SkipReason;

    fn listed(key: &str, bytes: u64) -> Listed {
        Listed {
            key: key.into(),
            bytes,
            modified: Some(1_560_000_000),
            etag: Some(format!("\"{bytes}\"")),
            class: None,
            label: None,
        }
    }

    fn place(prefix: &str) -> BucketPlace {
        BucketPlace::new("s3", "eu-west-2", "family", prefix).unwrap()
    }

    #[test]
    fn photos_and_videos_are_known_by_their_endings_and_keep_their_folders() {
        let objects = [
            listed("Photos/Spain 2019/IMG_20190704_101500.jpg", 3_000_000),
            listed("Photos/Spain 2019/clip.mov", 90_000_000),
            listed("Photos/notes.txt", 10),
            listed("Photos/.thumbnails/a.jpg", 5),
            listed("Elsewhere/b.jpg", 5),
        ];
        let r = found_in_listing(&place("Photos"), &objects, &Kinds::default(), &SkipRules::default());
        assert_eq!(r.root, PathBuf::from("s3://family/Photos"));
        let paths: Vec<String> = r.items.iter().map(|i| i.path.display().to_string()).collect();
        assert_eq!(
            paths,
            [
                "s3://family/Photos/Spain 2019/IMG_20190704_101500.jpg",
                "s3://family/Photos/Spain 2019/clip.mov"
            ]
        );
        let photo = &r.items[0];
        assert_eq!(
            (photo.kind, photo.bytes, photo.mime.as_str()),
            (MediaKind::Photo, 3_000_000, "image/jpeg")
        );
        assert_eq!(r.items[1].kind, MediaKind::Video);
        // The date its name gives beats when it was put in the bucket.
        let date = photo.date.unwrap();
        assert_eq!(
            (date.source, date.date.to_string().as_str()),
            (DateSource::Filename, "2019-07-04T10:15:00")
        );
        assert_eq!(r.items[1].date.unwrap().source, DateSource::Modified);
        assert_eq!(photo.folder.album, ["Spain 2019"]);
        assert!(!photo.hashed, "a quick fingerprint until it is read");
        assert_eq!(r.other_files, 1, "the notes are not looked for");
        assert_eq!(r.skipped.len(), 1);
        assert_eq!(r.skipped[0].path, PathBuf::from("s3://family/Photos/.thumbnails"));
        assert_eq!(r.skipped[0].reason, SkipReason::HiddenFolder);
    }

    #[test]
    fn a_keevoro_backup_in_the_bucket_is_passed_by_unless_its_originals_are_chosen() {
        let objects = [
            listed("Old backup/What is in this backup.txt", 10),
            listed("Old backup/index/gallery.json", 10),
            listed("Old backup/originals/2019/a.jpg", 10),
            listed("Phone/b.jpg", 10),
        ];
        let r = found_in_listing(&place(""), &objects, &Kinds::default(), &SkipRules::default());
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.skipped[0].reason, SkipReason::KeevoroBackup);
        assert_eq!(r.skipped[0].path, PathBuf::from("s3://family/Old backup"));
        // Choosing its originals on purpose backs them up.
        let r = found_in_listing(
            &place("Old backup/originals"),
            &objects,
            &Kinds::default(),
            &SkipRules::default(),
        );
        assert_eq!(r.items.len(), 1);
        assert!(r.skipped.is_empty());
    }

    #[test]
    fn objects_in_archive_storage_are_counted_with_their_size_and_never_read() {
        let mut archived = listed("a.jpg", 7_000);
        archived.class = Some("DEEP_ARCHIVE".into());
        let mut instant = listed("b.jpg", 9);
        instant.class = Some("GLACIER_IR".into());
        let r = found_in_listing(
            &place(""),
            &[archived, instant],
            &Kinds::default(),
            &SkipRules::default(),
        );
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.online_only, [PathBuf::from("s3://family/a.jpg")]);
        assert_eq!(r.online_only_bytes, [7_000]);
    }

    #[test]
    fn a_label_keevoro_wrote_is_the_fingerprint_and_every_other_object_has_its_own_quick_one() {
        let mut labelled = listed("originals/a.jpg", 10);
        labelled.label = Some("ab".repeat(32));
        let twin = listed("originals/b.jpg", 10);
        let mut same_tag = listed("originals/c.jpg", 10);
        same_tag.etag = twin.etag.clone();
        let r = found_in_listing(
            &place(""),
            &[labelled, twin, same_tag],
            &Kinds::default(),
            &SkipRules::default(),
        );
        assert!(r.items[0].hashed);
        assert_eq!(r.items[0].blake3.as_deref(), Some("ab".repeat(32).as_str()));
        assert_ne!(
            r.items[1].blake3, r.items[2].blake3,
            "the same size and tag do not make two objects alike"
        );
    }

    #[test]
    fn other_files_keep_the_source_folder_and_theirs() {
        let mut kinds = keevoro_core::FileKinds::default();
        kinds.add("pdf", MediaKind::Other).unwrap();
        let r = found_in_listing(
            &place("Docs"),
            &[listed("Docs/Tax/2019.pdf", 5)],
            &kinds.lookup(),
            &SkipRules::default(),
        );
        assert_eq!(r.items[0].kind, MediaKind::Other);
        assert_eq!(r.items[0].folder.album, ["Docs", "Tax"]);
    }

    /// Every folder of a map by where it is inside the place, with its
    /// totals, everything beneath it counted in.
    fn folders_of(map: &Map) -> BTreeMap<String, crate::map::Totals> {
        let totals = map.totals();
        (0..map.nodes.len())
            .map(|i| {
                let at = u32::try_from(i).unwrap();
                let path = map.path_of(at).display().to_string().replace('\\', "/");
                (path, totals[i])
            })
            .collect()
    }

    #[test]
    fn a_listing_maps_with_each_prefix_a_folder_and_sizes_summed_up_the_tree() {
        let objects = [
            listed("Photos/2019/Spain/IMG_0048.jpg", 3_000),
            listed("Photos/2019/Spain/IMG_0049.jpg", 2_000),
            listed("Photos/2019/clip.mov", 40_000),
            listed("Photos/2020/notes.txt", 100),
            listed("Photos/2020/", 0),
            listed("Photos/Empty/", 0),
            listed("Photos/top.zip", 9_000),
            listed("Elsewhere/b.jpg", 5),
        ];
        let map = map_of_listing(
            &place("Photos"),
            &objects,
            &Kinds::default(),
            &SkipRules::default(),
            Limits::default(),
        );
        assert_eq!(
            map.root,
            PathBuf::from("s3://family/Photos"),
            "the folder chosen is the top"
        );
        let folders = folders_of(&map);
        let names: Vec<&str> = folders.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "s3://family/Photos",
                "s3://family/Photos/2019",
                "s3://family/Photos/2019/Spain",
                "s3://family/Photos/2020",
                "s3://family/Photos/Empty",
            ],
            "nothing outside the folder chosen"
        );
        let top = folders["s3://family/Photos"];
        assert_eq!(top.bytes(), 3_000 + 2_000 + 40_000 + 100 + 9_000);
        assert_eq!(top.kinds[crate::map::Kind::Photo.index()].files, 2);
        assert_eq!(top.kinds[crate::map::Kind::Video.index()].files, 1);
        assert_eq!(top.kinds[crate::map::Kind::Other.index()].files, 2, "photos or not");
        assert_eq!(folders["s3://family/Photos/2019"].bytes(), 45_000);
        assert_eq!(folders["s3://family/Photos/2019/Spain"].bytes(), 5_000);
        assert_eq!(folders["s3://family/Photos/Empty"].bytes(), 0);
        assert!(!top.not_sized, "every object comes with its size");
        // Found again by the path the screens hand back.
        let spain = map.find(Path::new("s3://family/Photos/2019/Spain")).unwrap();
        assert_eq!(&*map.nodes[spain as usize].name, "Spain");
        // The whole bucket, when no folder was chosen.
        let whole = map_of_listing(
            &place(""),
            &objects,
            &Kinds::default(),
            &SkipRules::default(),
            Limits::default(),
        );
        assert_eq!(whole.totals()[0].bytes(), 54_105);
    }

    #[test]
    fn keys_with_odd_characters_are_folders_and_files_by_their_own_names() {
        let objects = [
            listed("Mum's card/Größe & #1 (copy)/IMG 0048+1%.jpg", 10),
            listed("Mum's card/a?b=c/IMG_0049.JPG", 20),
            listed("Mum's card//IMG_0050.jpg", 30),
            listed("./IMG_0051.jpg", 40),
        ];
        let map = map_of_listing(
            &place(""),
            &objects,
            &Kinds::default(),
            &SkipRules::default(),
            Limits::default(),
        );
        let folders = folders_of(&map);
        assert_eq!(folders["s3://family/Mum's card/Größe & #1 (copy)"].bytes(), 10);
        assert_eq!(folders["s3://family/Mum's card/a?b=c"].bytes(), 20);
        assert_eq!(
            folders["s3://family/Mum's card"].bytes(),
            60,
            "an empty part is passed over"
        );
        assert_eq!(folders["s3://family"].bytes(), 100);
        assert_eq!(folders["s3://family"].kinds[crate::map::Kind::Photo.index()].files, 4);
        let odd = map.find(Path::new("s3://family/Mum's card/Größe & #1 (copy)")).unwrap();
        assert!(map.named_in(odd).is_empty(), "small files are only summed");
    }

    #[test]
    fn a_map_of_a_listing_marks_what_keevoro_never_looks_through_and_what_is_archived() {
        let mut archived = listed("Phone/old.jpg", 7_000);
        archived.class = Some("DEEP_ARCHIVE".into());
        let objects = [
            listed("Old backup/What is in this backup.txt", 10),
            listed("Old backup/index/gallery.json", 10),
            listed("Old backup/originals/2019/a.jpg", 1_000),
            listed("Phone/.thumbnails/a.jpg", 5),
            listed("Phone/b.jpg", 10),
            archived,
        ];
        let map = map_of_listing(
            &place(""),
            &objects,
            &Kinds::default(),
            &SkipRules::default(),
            Limits::default(),
        );
        let old = map.find(Path::new("s3://family/Old backup")).unwrap();
        assert_eq!(map.nodes[old as usize].skipped, Some(SkipReason::KeevoroBackup));
        let originals = map.find(Path::new("s3://family/Old backup/originals")).unwrap();
        assert!(map.nodes[originals as usize].passed_by(), "and everything inside it");
        let thumbs = map.find(Path::new("s3://family/Phone/.thumbnails")).unwrap();
        assert_eq!(map.nodes[thumbs as usize].skipped, Some(SkipReason::HiddenFolder));
        let totals = map.totals();
        let phone = map.find(Path::new("s3://family/Phone")).unwrap();
        assert_eq!(totals[phone as usize].online_only_bytes, 7_000);
        assert_eq!(totals[0].bytes(), 8_035, "sized, though never looked through");
        // The suggestions count only what a search would look through.
        let hints = crate::survey::suggest(&map.root, &map.tallies());
        assert!(hints.iter().all(|h| !h.folder.starts_with("s3://family/Old backup")));
    }

    #[test]
    fn past_the_folder_bound_the_sizes_stay_exact() {
        let objects: Vec<Listed> = (0..30)
            .map(|n| listed(&format!("Year {n}/Month {n}/IMG_{n}.jpg"), 100))
            .collect();
        let limits = Limits {
            folders: 5,
            ..Limits::default()
        };
        let map = map_of_listing(&place(""), &objects, &Kinds::default(), &SkipRules::default(), limits);
        assert!(map.nodes.len() <= 5);
        let totals = map.totals();
        assert_eq!(totals[0].bytes(), 3_000);
        assert_eq!(totals[0].kinds[crate::map::Kind::Photo.index()].files, 30);
    }
}
