//! `places.survey`: finding which folders in a drive or folder hold photos
//! and videos, by reading folder listings only. No file is opened. The
//! answer is a list of suggestions for the person to choose from, and the
//! whole map of what the place holds is remembered in Keevoro's cache
//! (`keevoro_engine::surveys`), so a look inside a folder, and where the
//! space goes, open at once.

use super::{spawn, Context, HintView, JobHandle, JobKind, Listener, Said, SurveyEvent, SurveyView};
use crate::backups::Named;
use crate::error::Result;
use keevoro_catalog::Catalog;
use keevoro_engine::friendly_path;
use std::path::Path;
use std::time::Instant;

pub(super) fn start(
    ctx: &Context,
    place: &Path,
    backup: Option<&Named>,
    kinds: keevoro_core::Kinds,
    skip: keevoro_core::SkipRules,
    listener: Option<Listener>,
) -> Result<JobHandle> {
    // What is a source already, as it is shown, to say so beside each
    // suggestion.
    let sources: Vec<String> = backup
        .and_then(|backup| Catalog::open_in_library(&backup.home).and_then(|c| c.sources()).ok())
        .map(|list| list.iter().map(|s| friendly_path(&s.root)).collect())
        .unwrap_or_default();
    let job = ctx.jobs.begin(JobKind::Survey, backup, listener)?;
    let handle = job.handle.clone();
    let path = place.display().to_string();
    ctx.log.say(&format!("Finding where the photos are in {path}"));
    job.note_line(&format!("Finding where the photos are in {path}"));
    // The same full form a source is remembered in, so that a folder which
    // is a source already is recognised however the place was typed (a
    // short Windows name, a mapped drive letter).
    let root = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    spawn(ctx, &job, move |ctx, job, ending| {
        let started = Instant::now();
        let stop = job.stop_switch();
        let found = {
            let _busy = keevoro_core::doing::doing(keevoro_core::doing::Work::Surveying);
            keevoro_scan::survey::survey(
                &root,
                &skip,
                &kinds,
                &keevoro_scan::ByAttributes,
                keevoro_scan::map::Limits::default(),
                Some(&stop),
                &mut |p| {
                    ctx.jobs.heard(
                        job,
                        Said::Survey(SurveyEvent {
                            folders: p.folders_seen,
                            files: p.files_seen,
                            photos: p.photos,
                            videos: p.videos,
                            others: p.others,
                            music: p.music,
                            sizing: p.sizing,
                            top: p.top.iter().map(super::TopView::from).collect(),
                        }),
                        true,
                    );
                },
            )
        };
        let seconds = started.elapsed().as_secs_f32();
        let suggested_in = found.suggested_in.as_secs_f32();
        ctx.log.say(&format!(
            "Looked at {} files in {} folders in {seconds:.1} seconds without opening any: {} folders suggested \
             after {suggested_in:.1} seconds{}",
            found.files_seen,
            found.folders_seen,
            found.hints.len(),
            if found.stopped {
                " (stopped early)"
            } else if !found.sized_all {
                " (stopped before everything was measured for the map)"
            } else {
                ""
            }
        ));
        let remembered = keevoro_engine::surveys::Remembered {
            surveyed_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0)),
            complete: !found.stopped,
            sized_all: found.sized_all,
            map: found.map,
        };
        if let Err(e) = keevoro_engine::surveys::save(&ctx.cache, &remembered) {
            ctx.log.say(&format!(
                "Couldn't remember what the survey found ({e}); it will be found again when needed"
            ));
        }
        // The map is freed here: it is in the cache now, and read back from
        // there when it is looked at.
        drop(remembered);
        let view = SurveyView {
            hints: found
                .hints
                .into_iter()
                .map(|h| {
                    let folder = friendly_path(&h.folder);
                    HintView {
                        already_a_source: sources.contains(&folder),
                        folder,
                        photos: h.photos,
                        videos: h.videos,
                        others: h.others,
                        music: h.music,
                        bytes: h.bytes,
                        likely_photos: h.likely == keevoro_scan::survey::Likely::Photos,
                        online_only: h.online_only,
                        online_only_said: keevoro_engine::summary::online_only(h.online_only, None, &h.folder),
                    }
                })
                .collect(),
            folders: found.folders_seen,
            files: found.files_seen,
            unreadable: found.unreadable,
            seconds,
            stopped: found.stopped,
            left_out: super::own::left_out(&found.left_out, &[]),
            online_only: found.online_only,
            online_only_said: keevoro_engine::summary::online_only(found.online_only, None, &root),
            failed: None,
        };
        if let Some(said) = &view.online_only_said {
            ctx.log.say(&format!("In {}: {said}", root.display()));
        }
        for left in &view.left_out {
            ctx.log.say(&left.said);
        }
        let last = Said::Surveyed(view);
        ctx.jobs.heard(job, last.clone(), true);
        ending.with(Some(last));
    })?;
    Ok(handle)
}

/// What a listing of a cloud source starts from: where it is, and the
/// storage opened with its keys, which can only list and read.
pub(crate) struct CloudToList {
    pub name: String,
    pub place: keevoro_core::bucket::BucketPlace,
    pub store: keevoro_storage::ReadOnly,
}

/// Lists a cloud source (a bucket, or a folder in one, added as a source)
/// for the map of where the space goes and the look inside it, downloading
/// nothing: one request for each 1,000 objects, the person having agreed.
/// The map is remembered as a survey's is, with every object's name, size
/// and date beside it, so opening either again costs nothing. A listing
/// that is stopped, or fails part-way, keeps nothing and says so; a map
/// remembered before stays as it was.
pub(super) fn start_cloud(
    ctx: &Context,
    to_list: CloudToList,
    backup: Option<&Named>,
    kinds: keevoro_core::Kinds,
    skip: keevoro_core::SkipRules,
    listener: Option<Listener>,
) -> Result<JobHandle> {
    let job = ctx.jobs.begin(JobKind::Survey, backup, listener)?;
    let handle = job.handle.clone();
    let CloudToList { name, place, store } = to_list;
    ctx.log.say(&format!("Listing {} for its map", place.describe()));
    job.note_line(&format!("Listing {name}"));
    spawn(ctx, &job, move |ctx, job, ending| {
        let started = Instant::now();
        let start = place.listing_prefix();
        let mut seen = SurveyEvent {
            folders: 0,
            files: 0,
            photos: 0,
            videos: 0,
            others: 0,
            music: 0,
            sizing: false,
            top: Vec::new(),
        };
        let mut folders: std::collections::HashSet<String> = std::collections::HashSet::new();
        let listed = keevoro_engine::bucket::list_for_map(&store, &place, &|| job.stopped(), &mut |so_far| {
            for object in &so_far[seen.files..] {
                let Some((path, name)) = keevoro_scan::bucket::folders_and_name(&start, &object.key) else {
                    continue;
                };
                for depth in 1..=path.len() {
                    folders.insert(path[..depth].join("/"));
                }
                let Some(name) = name else { continue };
                let on_list = name.rsplit_once('.').and_then(|(_, ending)| kinds.listed(ending));
                match on_list {
                    Some((keevoro_core::MediaKind::Photo, true)) => seen.photos += 1,
                    Some((keevoro_core::MediaKind::Video, true)) => seen.videos += 1,
                    Some((keevoro_core::MediaKind::Other, true)) => seen.others += 1,
                    Some((keevoro_core::MediaKind::Music, true)) => seen.music += 1,
                    _ => {}
                }
            }
            seen.files = so_far.len();
            seen.folders = folders.len();
            ctx.jobs.heard(job, Said::Survey(seen.clone()), true);
        });
        let seconds = started.elapsed().as_secs_f32();
        let view = match listed {
            Ok(Some(listed)) => {
                let map = keevoro_scan::bucket::map_of_listing(
                    &place,
                    &listed,
                    &kinds,
                    &skip,
                    keevoro_scan::map::Limits::default(),
                );
                let mut by_folder = keevoro_engine::surveys::ByFolder::new();
                for object in &listed {
                    if let Some((path, Some(name))) = keevoro_scan::bucket::folders_and_name(&start, &object.key) {
                        by_folder
                            .entry(path.join("/"))
                            .or_default()
                            .push(keevoro_engine::surveys::Object(
                                name.to_string(),
                                object.bytes,
                                object.modified.unwrap_or(0),
                                keevoro_core::bucket::needs_restoring(object.class.as_deref()),
                            ));
                    }
                }
                let hints = keevoro_scan::survey::suggest(&map.root, &map.tallies());
                let folders_seen = map.nodes.len();
                let remembered = keevoro_engine::surveys::Remembered {
                    surveyed_at: super::seconds_now(),
                    complete: true,
                    sized_all: true,
                    map,
                };
                let root = remembered.map.root.clone();
                let saved = keevoro_engine::surveys::save_objects(&ctx.cache, &root, &by_folder)
                    .and_then(|()| keevoro_engine::surveys::save(&ctx.cache, &remembered));
                if let Err(e) = saved {
                    ctx.log.say(&format!(
                        "Couldn't remember the list of {} ({e}); it is listed again when needed",
                        place.describe()
                    ));
                }
                ctx.log.say(&format!(
                    "Listed {} in {} in {seconds:.1} seconds, downloading nothing",
                    keevoro_engine::summary::count(listed.len(), "file"),
                    place.describe()
                ));
                SurveyView {
                    hints: hints
                        .into_iter()
                        .map(|h| HintView {
                            folder: cloud_said(&h.folder),
                            already_a_source: false,
                            photos: h.photos,
                            videos: h.videos,
                            others: h.others,
                            music: h.music,
                            bytes: h.bytes,
                            likely_photos: h.likely == keevoro_scan::survey::Likely::Photos,
                            online_only: h.online_only,
                            online_only_said: None,
                        })
                        .collect(),
                    folders: folders_seen,
                    files: listed.len(),
                    unreadable: 0,
                    seconds,
                    stopped: false,
                    left_out: Vec::new(),
                    online_only: 0,
                    online_only_said: None,
                    failed: None,
                }
            }
            Ok(None) => {
                ctx.log.say(&format!(
                    "Stopped listing {} after {}; nothing from it was kept",
                    place.describe(),
                    keevoro_engine::summary::count(seen.files, "file")
                ));
                SurveyView {
                    stopped: true,
                    files: seen.files,
                    seconds,
                    ..SurveyView::nothing()
                }
            }
            Err(e) => {
                let said = format!("{e:#} Nothing from this listing was kept.");
                ctx.log.say(&said);
                SurveyView {
                    files: seen.files,
                    seconds,
                    failed: Some(said),
                    ..SurveyView::nothing()
                }
            }
        };
        let last = Said::Surveyed(view);
        ctx.jobs.heard(job, last.clone(), true);
        ending.with(Some(last));
    })?;
    Ok(handle)
}

/// A place in cloud storage as it is written: with `/` between its
/// folders, on every computer.
pub(crate) fn cloud_said(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::jobs::tests::one_at_a_time;
    use crate::jobs::{JobId, JobKind, Which};
    use crate::keevoro::tests::keevoro;
    use crate::{call, call_for_agent, Keevoro, Kind, Op, Said};
    use keevoro_storage::{
        ByteSource, Capabilities, ConnectionReport, Downloaded, ListPage, ObjectInfo, ObjectKey, ObjectStore,
        PutOptions, PutReceipt, ReadOnly, StorageError,
    };
    use serde_json::{json, Value};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// The storage a cloud source is listed from in tests, in place of the
    /// real one its keys would open.
    pub(crate) static STORE: Mutex<Option<ReadOnly>> = Mutex::new(None);

    /// A made-up bucket: a few objects a page, every call written down,
    /// every write refused, and a page that can fail or be slow.
    struct Bucket {
        objects: Vec<ObjectInfo>,
        per_page: usize,
        fails_at: Mutex<Option<usize>>,
        slow: AtomicBool,
        calls: Mutex<Vec<&'static str>>,
        pages: AtomicUsize,
        capabilities: Capabilities,
    }

    impl Bucket {
        fn holding(objects: &[(&str, u64)], per_page: usize) -> Arc<Self> {
            Arc::new(Self {
                objects: objects
                    .iter()
                    .map(|(key, bytes)| ObjectInfo {
                        key: ObjectKey::new((*key).to_string()).unwrap(),
                        bytes: *bytes,
                        metadata: std::collections::BTreeMap::new(),
                        modified: Some(1_560_000_000),
                        etag: None,
                        class: None,
                    })
                    .collect(),
                per_page,
                fails_at: Mutex::new(None),
                slow: AtomicBool::new(false),
                calls: Mutex::new(Vec::new()),
                pages: AtomicUsize::new(0),
                capabilities: Capabilities {
                    multipart: None,
                    conditional_create: false,
                    server_checksums: false,
                    custom_metadata: false,
                    whole_files_preferred: false,
                    counts_its_own_bytes: false,
                },
            })
        }

        fn called(&self, what: &'static str) {
            self.calls.lock().unwrap().push(what);
        }
    }

    #[async_trait::async_trait]
    impl ObjectStore for Bucket {
        fn capabilities(&self) -> &Capabilities {
            &self.capabilities
        }
        async fn check_connection(&self) -> Result<ConnectionReport, StorageError> {
            self.called("check");
            Err(StorageError::AccessDenied("only ever read".into()))
        }
        async fn head(&self, _: &ObjectKey) -> Result<Option<ObjectInfo>, StorageError> {
            self.called("head");
            Ok(None)
        }
        async fn get(&self, _: &ObjectKey) -> Result<Vec<u8>, StorageError> {
            self.called("get");
            Err(StorageError::AccessDenied("never downloaded".into()))
        }
        async fn put(&self, _: &ObjectKey, _: ByteSource, _: &PutOptions) -> Result<PutReceipt, StorageError> {
            self.called("put");
            Err(StorageError::AccessDenied("only ever read".into()))
        }
        async fn list_page(&self, prefix: &str, next: Option<String>) -> Result<ListPage, StorageError> {
            self.called("list");
            self.pages.fetch_add(1, Ordering::SeqCst);
            if self.slow.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            let page: usize = next.as_deref().map_or(0, |n| n.parse().unwrap());
            if *self.fails_at.lock().unwrap() == Some(page) {
                return Err(StorageError::Network("connection reset".into()));
            }
            let matching: Vec<&ObjectInfo> = self
                .objects
                .iter()
                .filter(|o| o.key.as_str().starts_with(prefix))
                .collect();
            let objects = matching
                .iter()
                .skip(page * self.per_page)
                .take(self.per_page)
                .map(|o| (*o).clone())
                .collect();
            Ok(ListPage {
                objects,
                next: ((page + 1) * self.per_page < matching.len()).then(|| (page + 1).to_string()),
            })
        }
        async fn delete(&self, _: &ObjectKey) -> Result<(), StorageError> {
            self.called("delete");
            Err(StorageError::AccessDenied("only ever read".into()))
        }
        async fn download_to(&self, _: &ObjectKey, _: &Path) -> Result<Downloaded, StorageError> {
            self.called("download");
            Err(StorageError::AccessDenied("never downloaded".into()))
        }
    }

    /// A backup, "Family photos", with the folder Photos of the made-up
    /// Amazon S3 bucket family-photos as a source, listed from `bucket`.
    fn family_photos(keevoro: &Keevoro, bucket: &Arc<Bucket>) -> String {
        let named = keevoro.start_backup("Family photos").unwrap();
        let catalog = keevoro_catalog::Catalog::open_in_library(&named.home).unwrap();
        let place = keevoro_core::bucket::BucketPlace::new("s3", "eu-west-2", "family-photos", "Photos").unwrap();
        catalog
            .add_bucket_source("Photos", &place.root(), &serde_json::to_string(&place).unwrap(), 1)
            .unwrap();
        *STORE.lock().unwrap() = Some(ReadOnly::new(bucket.clone()));
        place.root()
    }

    fn listed(keevoro: &Keevoro, root: &str) -> crate::jobs::SurveyView {
        let job = call(
            keevoro,
            Op::PlacesSurvey,
            Some("Family photos"),
            json!({ "place": root, "costAgreed": true }),
        )
        .unwrap();
        let id: JobId = serde_json::from_value(job["id"].clone()).unwrap();
        match keevoro.wait(id) {
            Some(Said::Surveyed(view)) => view,
            other => panic!("{other:?}"),
        }
    }

    const OBJECTS: [(&str, u64); 8] = [
        ("Photos/2019/Cornwall/IMG_0048.jpg", 3_000),
        ("Photos/2019/Cornwall/IMG_0049.jpg", 2_000),
        ("Photos/2019/Cornwall/clip.mp4", 40_000),
        ("Photos/2019/Größe & #1/IMG_0050.jpg", 1_000),
        ("Photos/2020/old phone.zip", 90_000),
        ("Photos/2020/IMG_0051.JPG", 4_000),
        ("Photos/notes.txt", 100),
        ("Elsewhere/IMG_0052.jpg", 5),
    ];

    #[test]
    fn a_cloud_source_is_listed_once_agreed_then_mapped_and_looked_inside_without_listing_again() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let k = keevoro(dir.path());
        let bucket = Bucket::holding(&OBJECTS, 3);
        let root = family_photos(&k, &bucket);
        let map = |ask: Value| call(&k, Op::PlacesMap, Some("Family photos"), ask);

        // Not listed yet: said, and nothing asked of the bucket.
        assert_eq!(map(json!({ "place": root })).unwrap_err().kind, Kind::NotFound);
        let sources = call(&k, Op::SourcesList, Some("Family photos"), Value::Null).unwrap();
        assert_eq!(
            sources[0]["listingCost"],
            "Listing it takes one request to Amazon S3 for each 1,000 files in it, and Amazon S3 may charge for them."
        );
        // Listing it costs requests, so it is refused until agreed.
        let e = call(&k, Op::PlacesSurvey, Some("Family photos"), json!({ "place": root })).unwrap_err();
        assert_eq!(e.kind, Kind::Refused);
        assert_eq!(
            e.message,
            "Listing it takes one request to Amazon S3 for each 1,000 files in it, and Amazon S3 may charge for them. \
             Agree to it, then ask again."
        );
        assert!(
            bucket.calls.lock().unwrap().is_empty(),
            "nothing asked before it is agreed"
        );

        let view = listed(&k, &root);
        assert_eq!((view.files, view.stopped, view.failed.clone()), (7, false, None));
        assert_eq!(bucket.pages.load(Ordering::SeqCst), 3, "seven objects, three a page");

        let whole = map(json!({ "place": root, "smallest": 1 })).unwrap();
        assert_eq!(
            whole["top"]["bytes"],
            3_000 + 2_000 + 40_000 + 1_000 + 90_000 + 4_000 + 100
        );
        assert_eq!(whole["top"]["photos"], 4);
        assert_eq!(whole["top"]["videos"], 1);
        assert_eq!(whole["trail"][0]["name"], "Photos", "the folder chosen is the top");
        assert!(whole.get("refresh").is_none(), "never mapped again by itself");
        assert_eq!(
            whole["listingCost"],
            "Listing it takes about 1 request to Amazon S3 for 7 files, one for each 1,000, and Amazon S3 may charge \
             for them."
        );
        let year = whole["top"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "2019")
            .unwrap();
        assert_eq!(year["bytes"], 46_000, "sizes summed up the tree");
        assert_eq!(year["path"], format!("{root}/2019"));
        // Into a folder, with the trail back.
        let inside = map(json!({ "place": root, "folder": format!("{root}/2019/Cornwall"), "depth": 1 })).unwrap();
        let trail: Vec<&str> = inside["trail"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(trail, ["Photos", "2019", "Cornwall"]);
        let outside = map(json!({ "place": format!("{root}/2019"), "folder": root })).unwrap_err();
        assert_eq!(outside.kind, Kind::NotUnderstood);

        // Looked inside, from the same listing.
        let folders = call(&k, Op::PlacesFolders, Some("Family photos"), json!({ "place": root })).unwrap();
        assert_eq!(
            (folders["photos"].as_u64(), folders["videos"].as_u64()),
            (Some(4), Some(1))
        );
        let relative: Vec<&str> = folders["folders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["relative"].as_str().unwrap())
            .collect();
        assert_eq!(relative, ["2019 › Cornwall", "2019 › Größe & #1", "2020"]);
        let files = call(
            &k,
            Op::PlacesFiles,
            Some("Family photos"),
            json!({ "place": format!("{root}/2019/Cornwall"), "sort": "name" }),
        )
        .unwrap();
        let names: Vec<&str> = files["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["clip.mp4", "IMG_0048.jpg", "IMG_0049.jpg"]);
        let clip = &files["files"][0];
        assert_eq!(clip["path"], format!("{root}/2019/Cornwall/clip.mp4"));
        assert_eq!(
            (clip["bytes"].as_u64(), clip["modified"].as_i64()),
            (Some(40_000), Some(1_560_000_000))
        );
        assert_eq!(clip["isVideo"], true);
        assert!(clip.get("seconds").is_none(), "a video in the cloud is never opened");
        let odd = call(
            &k,
            Op::PlacesFiles,
            Some("Family photos"),
            json!({ "place": format!("{root}/2019/Größe & #1") }),
        )
        .unwrap();
        assert_eq!(odd["files"][0]["name"], "IMG_0050.jpg");
        // Nothing beyond the three pages was ever asked: no read, no write.
        assert_eq!(*bucket.calls.lock().unwrap(), ["list", "list", "list"]);
        // A folder in the cloud is never shown in the file manager.
        let shown = k.folder_to_show(Path::new(&format!("{root}/2019")), None).unwrap_err();
        assert_eq!(shown.kind, Kind::Refused);
        *STORE.lock().unwrap() = None;
        k.wait_for_jobs();
    }

    #[test]
    fn a_cloud_listing_that_fails_part_way_or_is_stopped_keeps_nothing_and_the_last_map_stays() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let k = keevoro(dir.path());
        let bucket = Bucket::holding(&OBJECTS, 2);
        let root = family_photos(&k, &bucket);
        let bytes = |k: &Keevoro| {
            call(k, Op::PlacesMap, Some("Family photos"), json!({ "place": root }))
                .map(|m| m["top"]["bytes"].clone())
                .map_err(|e| e.kind)
        };

        // The first listing fails on its third page: nothing is kept.
        *bucket.fails_at.lock().unwrap() = Some(2);
        let failed = listed(&k, &root);
        assert_eq!(
            failed.failed.as_deref(),
            Some(
                "Keevoro couldn't reach the folder Photos in the Amazon S3 bucket family-photos. Check the internet \
                 connection and try again. Nothing from this listing was kept."
            )
        );
        assert_eq!(
            bytes(&k),
            Err(Kind::NotFound),
            "no part of it shown as if it were all of it"
        );

        // Listed in full, then listed again and failing: the full map stays.
        *bucket.fails_at.lock().unwrap() = None;
        assert!(listed(&k, &root).failed.is_none());
        let whole = bytes(&k).unwrap();
        *bucket.fails_at.lock().unwrap() = Some(1);
        assert!(listed(&k, &root).failed.is_some());
        assert_eq!(bytes(&k).unwrap(), whole);

        // Stopped part-way: nothing kept either, and nothing more asked.
        *bucket.fails_at.lock().unwrap() = None;
        bucket.slow.store(true, Ordering::SeqCst);
        k.forget_maps();
        let heard = Arc::new(AtomicBool::new(false));
        let hearing = heard.clone();
        let named = k.backups().named_or_open(Some("Family photos")).unwrap();
        let job = k
            .survey_agreed(
                Path::new(&root),
                Some(&named),
                true,
                Some(Arc::new(move |_| hearing.store(true, Ordering::SeqCst))),
            )
            .unwrap();
        while !heard.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let before = bucket.pages.load(Ordering::SeqCst);
        k.stop(Which::Kinds(&[JobKind::Survey]));
        let Some(Said::Surveyed(stopped)) = k.wait(job.id) else {
            panic!("no answer")
        };
        assert!(stopped.stopped && stopped.failed.is_none());
        assert!(
            bucket.pages.load(Ordering::SeqCst) <= before + 1,
            "no more pages once stopped"
        );
        assert_eq!(bytes(&k), Err(Kind::NotFound));
        assert!(
            bucket.calls.lock().unwrap().iter().all(|c| *c == "list"),
            "only ever listed"
        );
        *STORE.lock().unwrap() = None;
        k.wait_for_jobs();
    }

    #[test]
    fn an_agent_may_not_list_a_cloud_source_and_the_command_line_is_told_how_to_go_ahead() {
        let _turn = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let k = keevoro(dir.path());
        let bucket = Bucket::holding(&OBJECTS, 3);
        let root = family_photos(&k, &bucket);
        let agent = keevoro(dir.path()).as_front_end(crate::FrontEnd::Agent);
        for ask in [json!({ "place": root, "costAgreed": true }), json!({ "place": root })] {
            let e = call_for_agent(&agent, Op::PlacesSurvey, None, ask).unwrap_err();
            assert_eq!(e.kind, Kind::Refused, "{e}");
        }
        let e = call_for_agent(&agent, Op::PlacesMap, None, json!({ "place": root })).unwrap_err();
        assert_eq!(e.kind, Kind::Refused);
        let cli = keevoro(dir.path()).as_front_end(crate::FrontEnd::CommandLine);
        let e = call(&cli, Op::PlacesSurvey, Some("Family photos"), json!({ "place": root })).unwrap_err();
        assert!(e.message.ends_with("Add --yes to go ahead."), "{e}");
        assert!(bucket.calls.lock().unwrap().is_empty());
        *STORE.lock().unwrap() = None;
    }
}
