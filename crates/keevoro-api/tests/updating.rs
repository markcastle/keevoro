//! Nothing a person has set, and nothing Keevoro has recorded, may be lost
//! by an update.
//!
//! `fixtures/0.37.1` holds a settings file, two backups' catalogs and the
//! remembered speeds exactly as Keevoro 0.37.1 wrote them (the version the
//! first outside tester used). This opens them with the Keevoro of today
//! and checks everything a person would notice is as they left it. When a
//! stored form changes, add what the old form held to the fixture (or a
//! fixture of its own for the version before the change) and a line here
//! that it is still there: see "When what Keevoro keeps changes" in
//! `docs/developing.md`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use keevoro_api::{call, Folders, Keevoro, Op, SecretStore};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
struct KeysInMemory(Mutex<BTreeMap<String, String>>);

impl SecretStore for KeysInMemory {
    fn get(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

/// The places the fixture names, made real in a temporary folder.
struct Places {
    card: PathBuf,
    beach: PathBuf,
    usb: PathBuf,
    folders: Folders,
}

impl Places {
    /// A fixture file with its places filled in: `{CARD}` as the path is,
    /// `{json:CARD}` as it is written inside JSON.
    fn fill(&self, text: &str) -> String {
        let mut text = text.to_string();
        let data = self.folders.data.clone();
        for (name, path) in [
            ("CARD", &self.card),
            ("BEACH", &self.beach),
            ("USB", &self.usb),
            ("DATA", &data),
        ] {
            let plain = path.display().to_string();
            let json = serde_json::to_string(&plain).unwrap();
            text = joined_as_here(&text, &format!("{{json:{name}}}"), true);
            text = joined_as_here(&text, &format!("{{{name}}}"), false);
            text = text.replace(&format!("{{json:{name}}}"), &json[1..json.len() - 1]);
            text = text.replace(&format!("{{{name}}}"), &plain);
        }
        text
    }
}

/// The fixture joins names onto a place with a forward slash
/// (`{CARD}/DCIM/a.jpg`). Windows takes that in an ordinary path but not in
/// the long form a real path has there (`\\?\C:\...`), so on Windows what
/// follows a place, up to the closing quote, is spelled with its own
/// separator. Elsewhere the text is left as it is.
fn joined_as_here(text: &str, place: &str, in_json: bool) -> String {
    if !cfg!(windows) {
        return text.to_string();
    }
    let separator = if in_json { "\\\\" } else { "\\" };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(place) {
        let after = at + place.len();
        out.push_str(&rest[..after]);
        let tail = &rest[after..];
        let end = tail.find(['\'', '"', '\n']).unwrap_or(tail.len());
        out.push_str(&tail[..end].replace('/', separator));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn fixture(name: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/0.37.1")
        .join(name);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// Keevoro's folders as 0.37.1 left them, opened by the Keevoro of today.
fn as_0_37_1_left_it(dir: &Path) -> (Keevoro, Places) {
    as_0_37_1_left_it_with(dir, "")
}

/// As [`as_0_37_1_left_it`], with more rows in the "Family photos"
/// catalog, written in 0.37.1's own form before today's Keevoro opens it.
fn as_0_37_1_left_it_with(dir: &Path, more_for_family_photos: &str) -> (Keevoro, Places) {
    // 0.37.1 kept each source under its real path, as Keevoro does now, so
    // the places are spelled that way here too: a temporary folder can be
    // reached by another spelling (`/var/...` for `/private/var/...` on a
    // Mac, a short `RUNNER~1` name on Windows), and a source kept under
    // that one would be taken by the next look for a different place.
    //
    // Keevoro's own folders stay spelled as given: the fixture joins names
    // onto them with a forward slash, which the long form a real path takes
    // on Windows (`\\?\C:\...`) does not allow.
    let real = std::fs::canonicalize(dir).unwrap();
    let places = Places {
        card: real.join("Card"),
        beach: real.join("Beach"),
        usb: real.join("USB"),
        folders: Folders::under(&dir.join("home")),
    };
    std::fs::create_dir_all(&places.folders.config).unwrap();
    std::fs::write(
        places.folders.config.join("settings.json"),
        places.fill(&fixture("settings.json")),
    )
    .unwrap();
    for (id, sql) in [("backup-1", "family photos.sql"), ("backup-2", "holiday videos.sql")] {
        let catalog = places
            .folders
            .data
            .join("backups")
            .join(id)
            .join(keevoro_catalog::CATALOG_PATH);
        std::fs::create_dir_all(catalog.parent().unwrap()).unwrap();
        rusqlite::Connection::open(&catalog)
            .unwrap()
            .execute_batch(&places.fill(&fixture(sql)))
            .unwrap();
        if id == "backup-1" && !more_for_family_photos.is_empty() {
            rusqlite::Connection::open(&catalog)
                .unwrap()
                .execute_batch(&places.fill(more_for_family_photos))
                .unwrap();
        }
    }
    std::fs::write(
        places.folders.data.join("measured rates.json"),
        places.fill(&fixture("measured rates.json")),
    )
    .unwrap();
    let keevoro = Keevoro::open(&places.folders)
        .with_secrets(KeysInMemory::default())
        .with_environment(|_| None);
    (keevoro, places)
}

fn ask(keevoro: &Keevoro, op: Op, backup: Option<&str>, request: Value) -> Value {
    call(keevoro, op, backup, request).unwrap_or_else(|e| panic!("{op:?}: {e:?}"))
}

/// The names of a list of things, in order.
fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect()
}

#[test]
fn everything_a_person_set_and_keevoro_recorded_in_0_37_1_is_there_after_updating() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let family = Some("Family photos");

    // The backups, and the one that was open.
    let backups = ask(&keevoro, Op::BackupsList, None, Value::Null);
    assert_eq!(names(&backups), ["Family photos", "Holiday videos"]);
    assert_eq!(backups[1]["open"], true, "{backups}");

    // Keevoro's own settings: the computer's codecs switched off, what an
    // AI agent may do, and the kinds of file changed.
    let settings = ask(&keevoro, Op::KeevoroSettings, None, Value::Null);
    assert_eq!(settings["ownCodecs"]["on"], false, "{settings}");
    let agents = ask(&keevoro, Op::AgentsAccess, None, Value::Null);
    assert_eq!(agents["lookIn"], json!([places.card.display().to_string()]));
    assert_eq!(agents["backUpTo"], json!([places.usb.display().to_string()]));
    assert_eq!(agents["mayChange"], true);
    let kinds = ask(&keevoro, Op::FileKindsList, None, Value::Null);
    let kind = |ending: &str| {
        kinds
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["ending"] == ending)
            .cloned()
    };
    assert_eq!(kind("xyz").unwrap()["kind"], "video", "an ending a person added");
    assert_eq!(
        kind("png").unwrap()["on"],
        false,
        "a built-in kind a person switched off"
    );

    // The sources, with their names, what was found, the folder left out
    // and the files only online.
    let sources = ask(&keevoro, Op::SourcesList, family, Value::Null);
    assert_eq!(names(&sources), ["Mum's card", "Beach"]);
    assert_eq!(
        (sources[0]["items"].as_u64(), sources[1]["items"].as_u64()),
        (Some(6), Some(3))
    );
    let left_out = sources[0]["leftOut"][0].as_str().unwrap_or_default();
    assert!(
        // Keevoro shows a place without the `\\?\` Windows puts before a real path.
        left_out.starts_with(places.card.display().to_string().trim_start_matches(r"\\?\"))
            && left_out.ends_with("Old"),
        "{sources}"
    );
    assert_eq!(sources[0]["onlineOnly"], 3);
    // 0.37.1 only counted them, so their size is not known (catalog step
    // 13 keeps it from the next look) and they are said as before.
    assert_eq!(sources[0].get("onlineOnlyBytes"), None, "{sources}");
    // Catalog step 14: every source before was a folder, and still is.
    assert!(
        sources.as_array().unwrap().iter().all(|s| s.get("bucket").is_none()),
        "{sources}"
    );
    let said = sources[0]["onlineOnlySaid"].as_str().unwrap();
    assert!(
        said.starts_with("3 files here are in ") && said.ends_with("first, then look again."),
        "{said}"
    );

    // What the backup and each source are for: photos only for the backup,
    // videos only for the Beach source, which 0.39.0 lost.
    let wants = ask(&keevoro, Op::BackupWants, family, Value::Null);
    assert_eq!(wants["wants"], json!(["photos"]), "{wants}");
    let beach = ask(&keevoro, Op::SourcesWants, family, json!({ "source": 2 }));
    assert_eq!(
        (beach["own"].as_bool(), &beach["wants"]),
        (Some(true), &json!(["videos"])),
        "{beach}"
    );
    let card = ask(&keevoro, Op::SourcesWants, family, json!({ "source": 1 }));
    assert_eq!(card["own"], false, "the card still follows its backup: {card}");
    let wants = ask(&keevoro, Op::BackupWants, Some("Holiday videos"), Value::Null);
    assert_eq!(wants["wants"], json!(["videos"]), "{wants}");

    // The endings left out of a source, and why each kind is not offered.
    let types = ask(&keevoro, Op::SourcesFileTypes, family, json!({ "source": 1 }));
    let ending = |e: &str| {
        types
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["ending"] == e)
            .cloned()
            .unwrap()
    };
    assert_eq!(ending("png")["included"], false);
    assert_eq!(ending("mp4")["leftOutBy"], "backup");

    // So what is offered is what was offered: three photos (one in the
    // folder left out, the screenshot's ending left out and the card's
    // video passed over), two beach videos, one photo not kept.
    let found = ask(&keevoro, Op::FoundSummary, family, Value::Null);
    assert_eq!(
        (found["photos"].as_u64(), found["videos"].as_u64()),
        (Some(3), Some(2)),
        "{found}"
    );
    assert_eq!(found["waiting"], 4, "four kept, none yet at both places: {found}");
    // Nobody could stop the check for duplicates on its own then, so a
    // catalog from 0.37.1 never reads as stopped, and it carries on.
    assert_eq!(found.get("checkStopped"), None, "{found}");

    // Where it goes, and what had reached each place.
    let destinations = ask(&keevoro, Op::DestinationsList, family, Value::Null);
    assert_eq!(
        names(&destinations),
        [
            format!("the folder {}", places.usb.display()).as_str(),
            "the Cloudflare R2 bucket family-photos"
        ]
    );
    assert_eq!(
        (destinations[0]["there"].as_u64(), destinations[1]["there"].as_u64()),
        (Some(2), Some(0))
    );

    // A backup from before the choice of arranging existed is arranged by
    // date, as it always was, and is not asked; nor is the other, which
    // has a source too.
    for backup in [family, Some("Holiday videos")] {
        let arrange = ask(&keevoro, Op::BackupArrange, backup, Value::Null);
        assert_eq!(
            (arrange["arrange"].as_str(), arrange["asked"].as_bool()),
            (Some("byDate"), Some(true)),
            "{arrange}"
        );
    }

    for source in [1, 2] {
        let arranged = ask(&keevoro, Op::SourcesArrange, family, json!({ "source": source }));
        assert_eq!(
            (arranged["own"].as_bool(), arranged["arrange"].as_str()),
            (Some(false), Some("byDate"))
        );
    }

    // Whether previews are made, each backup's own choice.
    assert_eq!(ask(&keevoro, Op::BackupPreviews, family, Value::Null), true);
    assert_eq!(
        ask(&keevoro, Op::BackupPreviews, Some("Holiday videos"), Value::Null),
        false
    );

    // The history, in full where it was kept in full, and what the last
    // backup said.
    let history = ask(&keevoro, Op::BackupHistory, family, Value::Null);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["detail"]["destinations"][0]["originals"]["sent"], 2);
    assert_eq!(history[0]["detail"]["version"], "0.37.1");
    assert_eq!(history[1]["stopped"], true);
    let last = ask(&keevoro, Op::BackupLastSummary, family, Value::Null);
    assert_eq!(last["summary"][0], "Safely backed up 2 files (8.8 MB).");

    // The speeds earlier backups measured, for the next estimate.
    let rates: keevoro_core::estimate::Remembered =
        serde_json::from_slice(&std::fs::read(places.folders.data.join("measured rates.json")).unwrap()).unwrap();
    assert_eq!(rates.preview_bytes_per_original, Some(41_000.0));
    assert_eq!(rates.rates.len(), 3);

    // Asked again, after Keevoro of today has written to all of it, it is
    // all still there.
    ask(
        &keevoro,
        Op::BackupsRename,
        None,
        json!({ "backup": "Holiday videos", "to": "Holiday films" }),
    );
    let again = ask(&keevoro, Op::BackupsList, None, Value::Null);
    assert_eq!(names(&again), ["Family photos", "Holiday films"]);
    assert_eq!(
        ask(&keevoro, Op::KeevoroSettings, None, Value::Null)["ownCodecs"]["on"],
        false
    );
    assert_eq!(ask(&keevoro, Op::AgentsAccess, None, Value::Null)["mayChange"], true);
    assert_eq!(
        ask(&keevoro, Op::BackupWants, family, Value::Null)["wants"],
        json!(["photos"])
    );

    // A folder destination 0.37.1 saved has no disk remembered, and goes on
    // as before; once it is reached, the disk it is on is remembered, so the
    // empty folder an unplugged drive can leave behind is never taken for it.
    let home = places.folders.data.join("backups").join("backup-1");
    let volume = || {
        let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
        keevoro_engine::connect::destinations(&catalog).unwrap()[0]
            .volume
            .clone()
    };
    assert_eq!(volume(), None);

    // The places 0.37.1 agreed are exactly as they were: catalog step 11
    // only adds a way to look them up without regard to case.
    let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let placed: Vec<String> = catalog.collected().unwrap().into_iter().map(|c| c.path).collect();
    assert_eq!(
        placed,
        [
            "originals/DCIM/IMG_20240601_100000.jpg",
            "originals/DCIM/IMG_20240601_100500.jpg"
        ]
    );
    assert!(catalog.place_taken("originals/dcim/img_20240601_100000.JPG").unwrap());
    drop(catalog);

    // Choosing to keep the folders now moves nothing already backed up and
    // loses nothing sent: the same places, both still at the folder.
    let changed = ask(&keevoro, Op::BackupArrange, family, json!({ "arrange": "folders" }));
    assert_eq!(
        changed["said"],
        "From now on, new files are kept in your folders. The 2 files already backed up stay where they are."
    );
    let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let after: Vec<String> = catalog.collected().unwrap().into_iter().map(|c| c.path).collect();
    assert_eq!(after, placed);
    drop(catalog);
    let destinations = ask(&keevoro, Op::DestinationsList, family, Value::Null);
    assert_eq!(destinations[0]["there"].as_u64(), Some(2), "{destinations}");
    ask(&keevoro, Op::BackupArrange, family, json!({ "arrange": "byDate" }));
    std::fs::create_dir_all(&places.usb).unwrap();
    ask(&keevoro, Op::DestinationsRoom, family, Value::Null);
    assert!(volume().is_some(), "known by its disk once reached");

    // A backup 0.37.1 kept can be removed, saying where it went and what it
    // looked through, and put back with everything in its record in place.
    let removal = ask(&keevoro, Op::BackupsForget, None, json!({ "backup": "Family photos" }));
    assert_eq!(removal["removed"], true);
    assert_eq!(removal["destinations"].as_array().map(Vec::len), Some(2), "{removal}");
    assert_eq!(removal["keysFor"], json!(["the Cloudflare R2 bucket family-photos"]));
    assert_eq!(
        names(&ask(&keevoro, Op::BackupsList, None, Value::Null)),
        ["Holiday films"]
    );
    ask(&keevoro, Op::BackupsPutBack, None, json!({ "backup": "Family photos" }));
    assert_eq!(
        names(&ask(&keevoro, Op::SourcesList, family, Value::Null)),
        ["Mum's card", "Beach"]
    );
    assert_eq!(
        ask(&keevoro, Op::BackupHistory, family, Value::Null)
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        ask(&keevoro, Op::BackupWants, family, Value::Null)["wants"],
        json!(["photos"])
    );
}

/// 0.42 remembers the drive a source was looked through on, so that
/// another card at the same place never replaces it. A source 0.37.1
/// looked through has none: it is looked through as before, and its drive
/// is remembered from then on. One that is not plugged in is passed over,
/// and nothing found on it is forgotten.
#[test]
fn a_source_0_37_1_looked_through_is_looked_through_as_before_and_its_drive_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let family = Some("Family photos");
    let home = places.folders.data.join("backups").join("backup-1");
    let mark = || {
        keevoro_catalog::Catalog::open_in_library(&home)
            .unwrap()
            .source_mark(&places.card)
            .unwrap()
    };
    assert_eq!(mark(), None, "0.37.1 remembered no drive");
    let card_items = || {
        let sources = ask(&keevoro, Op::SourcesList, family, Value::Null);
        sources
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "Mum's card")
            .unwrap()["items"]
            .clone()
    };
    let before = card_items();
    assert!(before.as_u64().unwrap() > 0);

    // Not plugged in: said, and nothing forgotten.
    let refused = call(&keevoro, Op::SourcesLookAgain, family, json!({ "source": 1 })).unwrap_err();
    assert!(
        refused.message.contains("so it was not looked through"),
        "{}",
        refused.message
    );
    assert_eq!(card_items(), before);

    // Plugged in: looked through as ever, and its drive remembered.
    std::fs::create_dir_all(places.card.join("DCIM")).unwrap();
    let job = ask(&keevoro, Op::SourcesLookAgain, family, json!({ "source": 1 }));
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();
    let card = std::fs::canonicalize(&places.card).unwrap();
    let remembered = keevoro_catalog::Catalog::open_in_library(&home)
        .unwrap()
        .source_mark(&card)
        .unwrap()
        .expect("remembered once looked through");
    assert_eq!(remembered.volume, keevoro_engine::reach::volume_of(&card));
    // Under the name 0.37.1 kept, not its folder's, and where it was in
    // the list.
    assert_eq!(
        names(&ask(&keevoro, Op::SourcesList, family, Value::Null)),
        ["Mum's card", "Beach"]
    );
}

/// From 0.71 a source's mark also holds what its disk says of itself
/// (`disk`) and where on the disk the source is (`under`), so a card given
/// another letter is followed. A mark an earlier Keevoro wrote has
/// neither: it reads as it did, the source is looked through as before,
/// and from then on its mark says its disk wherever this computer reads
/// one.
#[test]
fn a_mark_written_before_disks_said_what_they_are_reads_as_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let card = places.card.clone();
    let family = Some("Family photos");
    let home = places.folders.data.join("backups").join("backup-1");
    std::fs::create_dir_all(card.join("DCIM")).unwrap();
    let catalog = || keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    // Exactly as 0.42 to 0.70 wrote it.
    let volume = keevoro_engine::reach::volume_of(&card);
    let written = json!({ "volume": volume, "drive": "KINGSTON (E:)" });
    catalog()
        .set_setting(&format!("mark:{}", card.display()), &written.to_string())
        .unwrap();
    let read = catalog().source_mark(&card).unwrap().expect("read as before");
    assert_eq!(
        (read.volume, read.drive.as_deref(), read.disk, read.under),
        (volume.clone(), Some("KINGSTON (E:)"), None, None)
    );

    let job = ask(&keevoro, Op::SourcesLookAgain, family, json!({ "source": 1 }));
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();
    let sources = ask(&keevoro, Op::SourcesList, family, Value::Null);
    assert_eq!(names(&sources), ["Mum's card", "Beach"]);
    assert_eq!(sources[0]["id"], 1, "{sources}");
    let now = catalog().source_mark(&card).unwrap().expect("still remembered");
    assert_eq!(now.volume, volume);
    assert_eq!(now.disk, keevoro_engine::reach::disk_of(&card));
}

/// Backing up by itself (0.42) keeps its schedule and its record in each
/// backup's catalog, never in `settings.json`. A backup 0.37.1 kept has
/// neither: it has no schedule, nothing runs by itself, and the settings
/// file gains nothing.
#[test]
fn a_backup_0_37_1_kept_has_no_schedule_and_nothing_runs_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    for backup in ["Family photos", "Holiday videos"] {
        let shown = ask(&keevoro, Op::ScheduleShow, Some(backup), Value::Null);
        assert_eq!(
            shown,
            json!({ "paused": false, "skipping": false, "last": [] }),
            "{backup}"
        );
    }
    assert!(keevoro.run_schedules_due().is_empty());
    // Nothing ran by itself while the person was away.
    let away = ask(&keevoro, Op::ScheduleAway, None, json!({ "days": 3650 }));
    assert_eq!(
        (away["backups"].clone(), away["waiting"].clone()),
        (json!([]), json!([]))
    );
    // Setting one leaves the settings file exactly as it was.
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    ask(
        &keevoro,
        Op::ScheduleSet,
        Some("Family photos"),
        json!({ "every": "day", "at": "02:30" }),
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
    let shown = ask(&keevoro, Op::ScheduleShow, Some("Family photos"), Value::Null);
    assert_eq!(shown["every"], "Every day at 02:30");
}

/// How the app's window behaves (0.45: keeping running by the clock when
/// it is closed, minimising to the icon, notices, and having said so) is
/// kept in a file of its own, `window.json`, never in `settings.json`. A
/// Keevoro 0.37.1 left has no such file: every choice is as it comes,
/// which keeps Keevoro running only where the computer shows icons by the
/// clock, and choosing leaves the settings file exactly as it was.
#[test]
fn keevoro_0_37_1_left_has_no_window_choices_and_making_them_leaves_the_settings_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let window = keevoro.window_settings();
    assert_eq!(window, keevoro_api::window::WindowSettings::default());
    assert!(window.keep_running_or(true) && !window.keep_running_or(false));
    assert!(window.notifies() && !window.explained_close && !window.minimise_to_tray);
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    keevoro
        .change_window_settings(|w| {
            w.keep_running = Some(true);
            w.explained_close = true;
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
    assert!(keevoro.window_settings().explained_close);
    // And the backups are all still there, as 0.37.1 left them.
    let listed = ask(&keevoro, Op::BackupsList, None, Value::Null);
    assert_eq!(names(&listed), ["Family photos", "Holiday videos"]);
}

/// Where the window was (0.56) is kept in a file of its own,
/// `window place.json`. A Keevoro 0.37.1 left has none: nothing is
/// remembered, so the window opens as it did the first time, and
/// remembering it leaves the settings file exactly as it was.
#[test]
fn keevoro_0_37_1_left_remembers_no_window_place_and_keeping_one_leaves_the_settings_file_alone() {
    use keevoro_api::window_place::{opening, Rect, Screen, WindowPlace};
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    assert_eq!(keevoro.window_place(), None);
    let screen = Screen {
        work_area: Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        },
        scale: 1.0,
        primary: true,
    };
    let first = opening(keevoro.window_place(), 1280.0, 860.0, &[screen]).unwrap();
    assert_eq!(
        (first.rect.width, first.rect.height, first.maximised),
        (1280, 860, false)
    );
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let kept = WindowPlace {
        rect: Rect {
            x: 40,
            y: 30,
            width: 1400,
            height: 900,
        },
        maximised: true,
    };
    keevoro.keep_window_place(&kept).unwrap();
    assert_eq!(keevoro.window_place(), Some(kept));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

/// Putting a backup right (0.43) writes down when each copy was proved by
/// reading it back in full (catalog step 15, `proved_at`). A backup 0.37.1
/// kept has none: nothing counts as proved, every record still counts as
/// there as it did, and the plan of putting it right reads it as it is.
#[test]
fn a_backup_0_37_1_kept_has_nothing_proved_and_its_records_count_as_they_did() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let home = places.folders.data.join("backups").join("backup-1");
    let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let target = format!("folder:{}", places.usb.display());
    let records = catalog.sent_to(&target).unwrap();
    assert_eq!(records.len(), 2, "{records:?}");
    assert!(records.iter().all(|r| r.seen == keevoro_catalog::Seen::There));
    assert!(
        catalog.proved_since(&target, 0).unwrap().is_empty(),
        "nothing was proved this way"
    );
    for r in &records {
        assert!(catalog.is_uploaded(&target, &r.key).unwrap());
    }
    // Proving one changes nothing else about it.
    catalog
        .set_proved(&target, &[records[0].key.clone()], 1_795_000_000)
        .unwrap();
    assert_eq!(catalog.proved_since(&target, 1).unwrap().len(), 1);
    assert_eq!(catalog.sent_to(&target).unwrap(), records);
    // The plan reads it, and asks nothing of the destination.
    let plan = ask(&keevoro, Op::BackupPutRightPlan, Some("Family photos"), Value::Null);
    assert_eq!(plan["known"], 0, "{plan}");
}

/// What a backup could not send is remembered for each destination from
/// 0.43 (the catalog setting `not_sent:<target>`), so the next backup can
/// say "These 12 files could not be backed up again". A backup 0.37.1 kept
/// has none: nothing is said as failing again, and backing up works as
/// before.
#[test]
fn a_backup_0_37_1_kept_remembers_nothing_as_failing_last_time() {
    let dir = tempfile::tempdir().unwrap();
    let (_keevoro, places) = as_0_37_1_left_it(dir.path());
    let home = places.folders.data.join("backups").join("backup-1");
    let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let target = format!("folder:{}", places.usb.display());
    assert_eq!(catalog.setting(&format!("not_sent:{target}")).unwrap(), None);
    assert_eq!(catalog.setting(&format!("putting_right:{target}")).unwrap(), None);
}

/// Reports of a problem or an idea sent to Keevoro's maker (0.46) are kept
/// in a file of their own, `reports.json`, never in `settings.json`. A
/// Keevoro 0.37.1 left has none: the list is empty, there is nothing to ask
/// after, and sending one leaves the settings file exactly as it was.
#[test]
fn keevoro_0_37_1_left_has_no_reports_and_sending_one_leaves_the_settings_file_alone() {
    use std::io::{BufRead, BufReader, Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    // A stand-in for the reports service, which takes one report.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        let answer = r#"{"ok":true,"reference":"K-1","token":"abc123"}"#;
        write!(
            stream,
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    });
    let keevoro = keevoro.with_environment(move |name| (name == "KEEVORO_REPORTS_URL").then(|| address.clone()));

    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    assert_eq!(listed["reports"], json!([]));
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let prepared = ask(
        &keevoro,
        Op::ReportsPrepare,
        None,
        json!({ "kind": "idea", "message": "Thank you" }),
    );
    let sent = ask(&keevoro, Op::ReportsSend, None, json!({ "prepared": prepared["body"] }));
    assert_eq!(sent["reference"], "K-1");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    assert_eq!(listed["reports"][0]["reference"], "K-1");
    // And the backups are all still there, as 0.37.1 left them.
    let backups = ask(&keevoro, Op::BackupsList, None, Value::Null);
    assert_eq!(names(&backups), ["Family photos", "Holiday videos"]);
}

/// A reporting code (0.57) is kept in the keychain, never in a file, and
/// each report sent with one may note whether it was recognised, as a new
/// optional field in `reports.json`. A list 0.46 wrote, without it, reads
/// as it did, none of it marked recognised, and a report sent with a code
/// afterwards leaves every report before it exactly as it was written.
#[test]
fn reports_kept_before_reporting_codes_read_as_before_and_a_report_with_a_code_leaves_them_alone() {
    use std::io::{BufRead, BufReader, Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let config = &places.folders.config;
    // Two reports, as 0.46 wrote them.
    let older = json!({
        "v": 1,
        "reports": [
            { "reference": "K-1040", "token": "0123456789abcdef0123456789abcdef01234567", "kind": "problem",
              "firstLine": "It stopped half way", "sentAt": 1_794_000_000, "status": "in_progress" },
            { "reference": "K-1041", "token": "89abcdef0123456789abcdef0123456789abcdef", "kind": "idea",
              "firstLine": "A calmer map", "sentAt": 1_794_100_000, "status": "shipped",
              "note": "Thank you. The map is quieter now.", "shippedIn": "0.47.0",
              "updatedAt": "2026-11-20T10:00:00Z" }
        ]
    });
    std::fs::write(
        config.join("reports.json"),
        serde_json::to_string_pretty(&older).unwrap(),
    )
    .unwrap();
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    assert_eq!(
        listed["reports"],
        json!([
            { "reference": "K-1041", "kind": "idea", "firstLine": "A calmer map", "sentAt": 1_794_100_000,
              "status": "shipped", "statusSaid": "Done in version 0.47.0",
              "note": "Thank you. The map is quieter now.", "shippedIn": "0.47.0", "keptSaid": ONLY_FIRST_LINE },
            { "reference": "K-1040", "kind": "problem", "firstLine": "It stopped half way", "sentAt": 1_794_000_000,
              "status": "in_progress", "statusSaid": "Being worked on", "keptSaid": ONLY_FIRST_LINE }
        ]),
        "read as before, with nothing marked recognised"
    );
    assert!(!config.join("reports that could not be read.json").exists());

    // A stand-in for the reports service, which recognises the code.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        let answer = r#"{"ok":true,"reference":"K-1042","token":"abc123","recognised":true}"#;
        write!(
            stream,
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    });
    let keevoro = keevoro.with_environment(move |name| (name == "KEEVORO_REPORTS_URL").then(|| address.clone()));
    let settings = config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    ask(&keevoro, Op::ReportsCode, None, json!({ "code": "TESTER-1234" }));
    let prepared = ask(
        &keevoro,
        Op::ReportsPrepare,
        None,
        json!({ "kind": "idea", "message": "Thank you" }),
    );
    let sent = ask(&keevoro, Op::ReportsSend, None, json!({ "prepared": prepared["body"] }));
    assert_eq!(sent["codeSaid"], "Your reporting code was recognised.");

    let kept: Value = serde_json::from_str(&std::fs::read_to_string(config.join("reports.json")).unwrap()).unwrap();
    let reports = kept["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(
        &reports[..2],
        older["reports"].as_array().unwrap().as_slice(),
        "nothing else changed"
    );
    assert_eq!(reports[2]["reference"], "K-1042");
    assert_eq!(reports[2]["recognised"], true);
    assert!(
        !kept.to_string().contains("TESTER-1234"),
        "the code is never in the file"
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

const ONLY_FIRST_LINE: &str = "Only the first line was kept for reports sent before this version.";

/// A stand-in for the reports service, which takes one report and gives
/// `answer`. Its address.
fn one_report_service(answer: &'static str) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        write!(
            stream,
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    });
    address
}

/// From 0.59 each report keeps the person's words in full, the version and
/// screen it was sent from, and only whether the log and a way to reach
/// them went, as new optional fields in `reports.json`, so it can be opened
/// and read again. Reports a 0.58 kept have only their first line: they
/// read as before, open with that line and a sentence saying only it was
/// kept, and a new report sent afterwards leaves them exactly as written.
#[test]
fn reports_kept_before_whole_messages_open_with_their_first_line_and_a_new_one_leaves_them_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let config = &places.folders.config;
    // Two reports, as 0.58 wrote them.
    let older = json!({
        "v": 1,
        "reports": [
            { "reference": "K-1040", "token": "0123456789abcdef0123456789abcdef01234567", "kind": "problem",
              "firstLine": "It stopped half way", "sentAt": 1_794_000_000, "status": "in_progress" },
            { "reference": "K-1041", "token": "89abcdef0123456789abcdef0123456789abcdef", "kind": "idea",
              "firstLine": "A calmer map", "sentAt": 1_794_100_000, "status": "new", "recognised": true }
        ]
    });
    std::fs::write(
        config.join("reports.json"),
        serde_json::to_string_pretty(&older).unwrap(),
    )
    .unwrap();
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    for (one, line) in listed["reports"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["A calmer map", "It stopped half way"])
    {
        assert_eq!(one["firstLine"], line);
        assert_eq!(one["keptSaid"], ONLY_FIRST_LINE);
        for none in ["message", "appVersion", "screen", "withLog", "withContact"] {
            assert_eq!(one.get(none), None, "{none}");
        }
    }
    assert_eq!(listed["reports"][0]["recognised"], true);
    assert!(!config.join("reports that could not be read.json").exists());

    let address = one_report_service(r#"{"ok":true,"reference":"K-1042","token":"abc123"}"#);
    let keevoro = keevoro.with_environment(move |name| (name == "KEEVORO_REPORTS_URL").then(|| address.clone()));
    let settings = config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let prepared = ask(
        &keevoro,
        Op::ReportsPrepare,
        None,
        json!({ "kind": "idea", "message": "Bigger previews\nOn the first screen.", "contact": "you@example.com" }),
    );
    let sent = ask(&keevoro, Op::ReportsSend, None, json!({ "prepared": prepared["body"] }));
    assert_eq!(
        sent["emailSaid"],
        "Keevoro does not send an email to confirm. This report is listed under Your reports below, and Keevoro's maker may write to you about it."
    );
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    let newest = &listed["reports"][0];
    assert_eq!(newest["message"], "Bigger previews\nOn the first screen.");
    assert_eq!(newest["withContact"], true);
    assert_eq!(newest.get("keptSaid"), None);

    let kept: Value = serde_json::from_str(&std::fs::read_to_string(config.join("reports.json")).unwrap()).unwrap();
    let reports = kept["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(
        &reports[..2],
        older["reports"].as_array().unwrap().as_slice(),
        "nothing else changed"
    );
    assert!(!kept.to_string().contains("you@example.com"), "never the contact");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

/// A stand-in for the reports service, which gives these answers in turn,
/// one to each request, and hands back the bytes of each request's body.
fn reports_service_answering(answers: &'static [&'static str]) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tell, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            tell.send(body).unwrap();
            write!(
                stream,
                "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (address, heard)
}

/// From 0.59 a picture may go with a report. `reports.json` keeps only
/// whether one went, as a new optional field, never the picture. Reports
/// kept before it read as before, none said to have gone with a picture,
/// and a report sent with one afterwards leaves them exactly as written.
#[test]
fn reports_kept_before_pictures_read_as_before_and_one_sent_with_a_picture_keeps_only_that_it_went() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let config = &places.folders.config;
    // Two reports, as the version before pictures wrote them.
    let older = json!({
        "v": 1,
        "reports": [
            { "reference": "K-1040", "token": "0123456789abcdef0123456789abcdef01234567", "kind": "problem",
              "firstLine": "It stopped half way", "sentAt": 1_794_000_000, "status": "in_progress" },
            { "reference": "K-1041", "token": "89abcdef0123456789abcdef0123456789abcdef", "kind": "idea",
              "firstLine": "A calmer map", "message": "A calmer map\nWith softer colours.", "appVersion": "0.59.0",
              "screen": "Where the space goes", "withLog": true, "withContact": true, "sentAt": 1_794_100_000,
              "status": "new" }
        ]
    });
    std::fs::write(
        config.join("reports.json"),
        serde_json::to_string_pretty(&older).unwrap(),
    )
    .unwrap();
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    assert_eq!(listed["reports"][0]["message"], "A calmer map\nWith softer colours.");
    assert_eq!(listed["reports"][0]["withLog"], true);
    for one in listed["reports"].as_array().unwrap() {
        assert_eq!(one.get("withPicture"), None, "none said to have gone with a picture");
    }
    assert!(!config.join("reports that could not be read.json").exists());

    let (address, heard) =
        reports_service_answering(&[r#"{"ok":true,"reference":"K-1042","token":"abc123"}"#, r#"{"ok":true}"#]);
    let keevoro = keevoro.with_environment(move |name| (name == "KEEVORO_REPORTS_URL").then(|| address.clone()));
    let settings = config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let prepared = ask(
        &keevoro,
        Op::ReportsPrepare,
        None,
        json!({ "kind": "problem", "message": "The map went blank" }),
    );
    // A tiny made-up PNG, as its first bytes and a mark, in Base64.
    let picture = "iVBORw0KGgoAAAANSUhEUm1hZGUtdXAgcGljdHVyZQ==";
    let sent = ask(
        &keevoro,
        Op::ReportsSend,
        None,
        json!({ "prepared": prepared["body"], "picture": picture }),
    );
    assert_eq!(sent["withPicture"], true);
    assert_eq!(heard.recv().unwrap(), prepared["body"].as_str().unwrap().as_bytes());
    assert!(heard.recv().unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
    let listed = ask(&keevoro, Op::ReportsList, None, Value::Null);
    assert_eq!(listed["reports"][0]["withPicture"], true);

    let text = std::fs::read_to_string(config.join("reports.json")).unwrap();
    let kept: Value = serde_json::from_str(&text).unwrap();
    let reports = kept["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(
        &reports[..2],
        older["reports"].as_array().unwrap().as_slice(),
        "nothing else changed"
    );
    assert_eq!(reports[2]["withPicture"], true);
    assert!(
        !text.contains(picture) && !text.contains("made-up picture"),
        "never the picture"
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

/// Looking again quickly (0.49) keeps when each file last changed, in a
/// new column of the catalog. What 0.37.1 found has none, so each of
/// those files is read as ever by the next look, which fills it in.
#[test]
fn files_0_37_1_found_have_no_time_kept_and_the_next_look_keeps_one() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let home = places.folders.data.join("backups").join("backup-1");
    let found = || {
        let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
        let root = catalog
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.root.ends_with("Card"))
            .unwrap()
            .root;
        catalog.found_at(&root).unwrap()
    };
    let before = found();
    assert!(!before.is_empty());
    assert!(before.iter().all(|i| i.modified.is_none()), "0.37.1 kept none");

    std::fs::create_dir_all(places.card.join("DCIM")).unwrap();
    std::fs::write(
        places.card.join("DCIM/IMG_0048.jpg"),
        b"\xFF\xD8\xFF\xE0 a made-up photo",
    )
    .unwrap();
    let job = ask(
        &keevoro,
        Op::SourcesLookAgain,
        Some("Family photos"),
        json!({ "source": 1 }),
    );
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();
    let after = found();
    assert_eq!(after.len(), 1, "{after:?}");
    // The look replaced the source, never added a second one beside it.
    let cards = keevoro_catalog::Catalog::open_in_library(&home)
        .unwrap()
        .sources()
        .unwrap()
        .into_iter()
        .filter(|s| s.root.ends_with("Card"))
        .count();
    assert_eq!(cards, 1);
    assert!(after[0].modified.is_some());
}

/// The built-in list grew (0.52), by many endings 0.37.1 did not know. Two
/// a person had added themselves before (.psd as other files, .tga as
/// videos, switched off) stay theirs, exactly as they set them, listed
/// once. The rest are simply there, all switched on but the few endings
/// that are often something else.
#[test]
fn kinds_a_person_added_before_keevoro_knew_them_stay_theirs_and_the_new_ones_are_simply_there() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let kinds = ask(&keevoro, Op::FileKindsList, None, Value::Null);
    let all = kinds.as_array().unwrap();
    let kind = |ending: &str| {
        let found: Vec<&Value> = all.iter().filter(|k| k["ending"] == ending).collect();
        assert_eq!(found.len(), 1, "{ending} listed once: {kinds}");
        found[0].clone()
    };
    let psd = kind("psd");
    assert_eq!(
        (&psd["kind"], &psd["on"], &psd["builtIn"]),
        (&json!("other"), &json!(true), &json!(false))
    );
    let tga = kind("tga");
    assert_eq!(
        (&tga["kind"], &tga["on"], &tga["builtIn"]),
        (&json!("video"), &json!(false), &json!(false))
    );
    assert_eq!(kind("xyz")["builtIn"], false);
    assert_eq!(kind("png")["on"], false);
    let exr = kind("exr");
    assert_eq!(
        (&exr["kind"], &exr["on"], &exr["usual"]),
        (&json!("photo"), &json!(true), &json!(false))
    );
    let dat = kind("dat");
    assert_eq!((&dat["on"], &dat["unsure"]), (&json!(false), &json!(true)));
    // Reading the list changed nothing in the settings file.
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    ask(&keevoro, Op::FileKindsList, None, Value::Null);
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

/// Files of a kind 0.37.1 did not know are found at the next look, as the
/// photos they are, with nothing to do; what was found and backed up
/// before stays as it was, so nothing already there is sent again.
#[test]
fn files_of_a_kind_keevoro_has_come_to_know_are_found_at_the_next_look_and_nothing_backed_up_moves() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let home = places.folders.data.join("backups").join("backup-1");
    let backed_up = || {
        let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
        [
            "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
            "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
        ]
        .map(|hash| catalog.collected_path(hash).unwrap())
    };
    let before = backed_up();
    assert!(before.iter().all(Option::is_some));

    std::fs::create_dir_all(places.card.join("DCIM")).unwrap();
    std::fs::write(
        places.card.join("DCIM/IMG_0048.jpg"),
        b"\xFF\xD8\xFF\xE0 a made-up photo",
    )
    .unwrap();
    // A film scan, which Keevoro 0.37.1 passed by, and two endings that
    // are a person's own choice: .tga switched off, .psd as other files.
    std::fs::write(places.card.join("DCIM/IMG_0049.exr"), b"v/1\x01 a made-up film scan").unwrap();
    std::fs::write(places.card.join("DCIM/IMG_0050.tga"), [0u8, 0, 2, 0, 0, 0, 0, 0]).unwrap();
    std::fs::write(places.card.join("DCIM/IMG_0051.psd"), b"8BPS a made-up picture").unwrap();
    let job = ask(
        &keevoro,
        Op::SourcesLookAgain,
        Some("Family photos"),
        json!({ "source": 1 }),
    );
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();

    let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let root = catalog
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.root.ends_with("Card"))
        .unwrap()
        .root;
    let mut found: Vec<(String, keevoro_core::MediaKind)> = catalog
        .found_at(&root)
        .unwrap()
        .into_iter()
        .map(|i| (i.path.file_name().unwrap().to_string_lossy().to_string(), i.kind))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            ("IMG_0048.jpg".to_string(), keevoro_core::MediaKind::Photo),
            ("IMG_0049.exr".to_string(), keevoro_core::MediaKind::Photo),
            ("IMG_0051.psd".to_string(), keevoro_core::MediaKind::Other),
        ]
    );
    assert_eq!(backed_up(), before, "what was backed up stays where it is");
}

/// Music became a kind of its own after 0.37.1. A backup 0.37.1 kept is
/// for no music: nothing is stored about it, as having no word for it
/// means none, and a look through its sources passes music over as it
/// always did. `.flac`, which the person had added as other files, stays
/// theirs, exactly as they set it, found as an other file. Once music is
/// asked for, the next look finds the rest as music, and what was backed
/// up before stays where it is.
#[test]
fn a_backup_0_37_1_kept_is_for_no_music_and_music_a_person_added_as_other_files_stays_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let settings = places.folders.config.join("settings.json");
    let settings_before = std::fs::read_to_string(&settings).unwrap();
    for backup in ["Family photos", "Holiday videos"] {
        let wants = ask(&keevoro, Op::BackupWants, Some(backup), Value::Null);
        let words = wants["wants"].as_array().unwrap();
        assert!(!words.contains(&json!("music")), "{backup}: {wants}");
        assert!(!wants["said"].as_str().unwrap().contains("music"), "{wants}");
    }
    let kinds = ask(&keevoro, Op::FileKindsList, None, Value::Null);
    let flac: Vec<&Value> = kinds
        .as_array()
        .unwrap()
        .iter()
        .filter(|k| k["ending"] == "flac")
        .collect();
    assert_eq!(flac.len(), 1, "listed once: {kinds}");
    assert_eq!(
        (&flac[0]["kind"], &flac[0]["builtIn"]),
        (&json!("other"), &json!(false)),
        "theirs, as they set it"
    );
    let mp3 = kinds.as_array().unwrap().iter().find(|k| k["ending"] == "mp3").unwrap();
    assert_eq!((&mp3["kind"], &mp3["builtIn"]), (&json!("music"), &json!(true)));

    let home = places.folders.data.join("backups").join("backup-1");
    let backed_up = || {
        let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
        [
            "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
            "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
        ]
        .map(|hash| catalog.collected_path(hash).unwrap())
    };
    let before = backed_up();
    assert!(before.iter().all(Option::is_some));
    let album = places.card.join("Music").join("The Made-Up Band").join("Pretend Songs");
    std::fs::create_dir_all(&album).unwrap();
    std::fs::write(album.join("Track 01.mp3"), b"ID3 a made-up song").unwrap();
    std::fs::write(album.join("Track 02.flac"), b"fLaC a made-up song").unwrap();
    let look_again = || {
        let job = ask(
            &keevoro,
            Op::SourcesLookAgain,
            Some("Family photos"),
            json!({ "source": 1 }),
        );
        keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
        keevoro.wait_for_jobs();
    };
    let found = || {
        let catalog = keevoro_catalog::Catalog::open_in_library(&home).unwrap();
        let root = catalog
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.root.ends_with("Card"))
            .unwrap()
            .root;
        let mut found: Vec<(String, keevoro_core::MediaKind)> = catalog
            .found_at(&root)
            .unwrap()
            .into_iter()
            .filter(|i| i.path.starts_with(&album))
            .map(|i| (i.path.file_name().unwrap().to_string_lossy().to_string(), i.kind))
            .collect();
        found.sort();
        found
    };
    look_again();
    assert_eq!(
        found(),
        [("Track 02.flac".to_string(), keevoro_core::MediaKind::Other)],
        "music passed over, as a backup for no music always did"
    );

    let set = ask(
        &keevoro,
        Op::BackupWants,
        Some("Family photos"),
        json!({ "wants": ["photos", "music"] }),
    );
    assert_eq!(set["looksAgain"], true, "{set}");
    look_again();
    assert_eq!(
        found(),
        [
            ("Track 01.mp3".to_string(), keevoro_core::MediaKind::Music),
            ("Track 02.flac".to_string(), keevoro_core::MediaKind::Other),
        ],
        "theirs stays an other file, found once"
    );
    assert_eq!(backed_up(), before, "what was backed up stays where it is");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), settings_before);
}

/// Backing up a source when it is plugged in (0.49) is a choice kept in
/// each backup's catalog, `arrival:<root>`. No source 0.37.1 kept has it,
/// so none is backed up when plugged in until the person asks.
#[test]
fn no_source_0_37_1_kept_is_backed_up_when_plugged_in_until_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    for source in [1, 2] {
        let shown = ask(
            &keevoro,
            Op::SourcesOnArrival,
            Some("Family photos"),
            json!({ "source": source }),
        );
        assert_eq!(shown, json!({ "source": source, "on": false }));
    }
    assert!(keevoro.notice_arrivals().is_empty());
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let on = ask(
        &keevoro,
        Op::SourcesOnArrival,
        Some("Family photos"),
        json!({ "source": 1, "on": true }),
    );
    assert_eq!(on["on"], true);
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        before,
        "nothing in the settings file"
    );
}

/// How a backup by itself waits for a good moment (0.49) is kept in a file
/// of its own, `background.json`, never in `settings.json`. Keevoro 0.37.1
/// left none: it waits on battery and on a metered connection, at any
/// hour, as before, and choosing leaves the settings file exactly as it was.
#[test]
fn keevoro_0_37_1_left_waits_on_battery_at_any_hour_and_choosing_leaves_the_settings_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let shown = ask(&keevoro, Op::BackgroundSettings, None, json!({}));
    assert_eq!(
        (shown["waitOnBattery"].clone(), shown["waitOnMetered"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(shown.get("between"), None);
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read_to_string(&settings).unwrap();
    let changed = ask(
        &keevoro,
        Op::BackgroundSettings,
        None,
        json!({ "between": { "from": "22:00", "to": "07:00" } }),
    );
    assert_eq!(changed["betweenSaid"], "between 22:00 and 07:00");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
}

/// Keevoro's notes at each destination (0.50) are new: a backup 0.37.1 kept
/// has none anywhere. Its next backup writes them with nothing asked of the
/// person, and they say everything its catalog knows of that place, so the
/// backup could be opened on a new computer from then on.
#[test]
fn a_backup_0_37_1_kept_gets_its_notes_at_its_next_backup_and_can_then_be_opened_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let family = Some("Family photos");
    std::fs::create_dir_all(&places.usb).unwrap();
    let notes = places.usb.join(keevoro_engine::notes::NOTES);
    assert!(!notes.exists());
    let home = places.folders.data.join("backups").join("backup-1");
    let target = format!("folder:{}", places.usb.display());
    let known = keevoro_catalog::Catalog::open_in_library(&home)
        .unwrap()
        .sent_to(&target)
        .unwrap()
        .len();

    // Its sources are not plugged in, and it backs up all the same.
    let job = ask(&keevoro, Op::BackupRun, family, Value::Null);
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();
    assert!(notes.is_file(), "written with nothing asked");
    let written = keevoro_engine::notes::decode(&std::fs::read(&notes).unwrap()).unwrap();
    assert_eq!(written.about.name, "Family photos");
    assert_eq!(written.noted.files.len(), known, "every file it knows of there");
    let sources: Vec<&str> = written.noted.sources.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(sources, ["Mum's card", "Beach"]);
    assert_eq!(
        written.noted.sources[0].was_at,
        places.card.display().to_string(),
        "where it was, as history"
    );

    // And another Keevoro, with nothing of its own, finds it there.
    let other = Keevoro::open(&Folders::under(&dir.path().join("new computer")))
        .with_secrets(KeysInMemory::default())
        .with_environment(|_| None);
    let place = json!({ "kind": "folder", "place": places.usb.display().to_string() });
    let found = ask(&other, Op::BackupsFindAt, None, place);
    assert_eq!(found["found"], "notes", "{found}");
    assert_eq!(found["name"], "Family photos");
}

#[test]
fn tiny_images_0_37_1_set_aside_are_kept_after_updating_and_every_keep_or_skip_a_person_made_stays() {
    // Three tiny pictures and an icon on the card, as 0.37.1 recorded them:
    // the icon and one tiny picture nobody chose about, one tiny picture
    // the person kept after all, and one they kept and then left out.
    const MORE: &str = "
        INSERT INTO items (source_id, path, kind, mime, bytes, blake3, date, date_source, album, folder_date, width, height, junk, hashed, quick) VALUES (1, '{CARD}/DCIM/IMG_0048.jpg', 'photo', 'image/jpeg', 21000, '4848484848484848484848484848484848484848484848484848484848484848', '2024-06-01T10:20:00', 'exif', '[\"DCIM\"]', NULL, 240, 180, 'tiny_image', 1, NULL);
        INSERT INTO items (source_id, path, kind, mime, bytes, blake3, date, date_source, album, folder_date, width, height, junk, hashed, quick) VALUES (1, '{CARD}/DCIM/IMG_0049.jpg', 'photo', 'image/jpeg', 22000, '4949494949494949494949494949494949494949494949494949494949494949', '2024-06-01T10:21:00', 'exif', '[\"DCIM\"]', NULL, 240, 180, 'tiny_image', 1, NULL);
        INSERT INTO items (source_id, path, kind, mime, bytes, blake3, date, date_source, album, folder_date, width, height, junk, hashed, quick) VALUES (1, '{CARD}/DCIM/IMG_0050.jpg', 'photo', 'image/jpeg', 23000, '5050505050505050505050505050505050505050505050505050505050505050', '2024-06-01T10:22:00', 'exif', '[\"DCIM\"]', NULL, 240, 180, 'tiny_image', 1, NULL);
        INSERT INTO items (source_id, path, kind, mime, bytes, blake3, date, date_source, album, folder_date, width, height, junk, hashed, quick) VALUES (1, '{CARD}/DCIM/favicon.jpg', 'photo', 'image/jpeg', 1000, '5151515151515151515151515151515151515151515151515151515151515151', NULL, NULL, '[\"DCIM\"]', NULL, 32, 32, 'app_icons', 1, NULL);
        INSERT INTO choices (blake3, keep) VALUES ('5050505050505050505050505050505050505050505050505050505050505050', 1);
        INSERT INTO choices (blake3, keep) VALUES ('4949494949494949494949494949494949494949494949494949494949494949', 0);
    ";
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it_with(dir.path(), MORE);
    let family = Some("Family photos");
    let home = places.folders.data.join("backups").join("backup-1");
    let catalog = || keevoro_catalog::Catalog::open_in_library(&home).unwrap();
    let hash = |two: &str| two.repeat(32);
    let choices = || {
        let c = catalog();
        ["c3", "48", "49", "50", "51"].map(|h| c.choice(&hash(h)).unwrap())
    };
    let before = [Some(false), None, Some(false), Some(true), None];
    let set_aside = |keevoro: &Keevoro| {
        let list = ask(keevoro, Op::SetAsideList, family, Value::Null);
        let mut names: Vec<String> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    };

    // The backup gets the new choice as nobody having made it: tiny
    // images are not left out.
    assert_eq!(ask(&keevoro, Op::BackupTinyImages, family, Value::Null), false);
    assert_eq!(
        catalog().setting("leave_out_tiny_images").unwrap(),
        None,
        "nothing is written"
    );

    // So the tiny picture nobody chose about is kept, the one kept after
    // all is still kept, and the one left out is still left out. The icon
    // keeps its own rule, and nothing else a person set has moved.
    assert_eq!(set_aside(&keevoro), ["favicon.jpg"]);
    let found = ask(&keevoro, Op::FoundSummary, family, Value::Null);
    assert_eq!(
        (
            found["photos"].as_u64(),
            found["setAside"].as_u64(),
            found["waiting"].as_u64()
        ),
        (Some(6), Some(1), Some(6)),
        "three more photos, two of them kept: {found}"
    );
    assert_eq!(choices(), before, "no keep or skip is written or lost");
    let wants = ask(&keevoro, Op::BackupWants, family, Value::Null);
    assert_eq!(wants["wants"], json!(["photos"]), "{wants}");

    // Leaving tiny images out sets aside the two not kept by hand; asking
    // again brings them back. A person's own choice is never touched.
    assert_eq!(
        ask(&keevoro, Op::BackupTinyImages, family, json!({ "leftOut": true })),
        true
    );
    assert_eq!(set_aside(&keevoro), ["IMG_0048.jpg", "IMG_0049.jpg", "favicon.jpg"]);
    let found = ask(&keevoro, Op::FoundSummary, family, Value::Null);
    assert_eq!(
        (found["setAside"].as_u64(), found["waiting"].as_u64()),
        (Some(3), Some(5)),
        "{found}"
    );
    assert_eq!(choices(), before);
    assert_eq!(
        ask(&keevoro, Op::BackupTinyImages, family, json!({ "leftOut": false })),
        false
    );
    assert_eq!(set_aside(&keevoro), ["favicon.jpg"]);
    assert_eq!(choices(), before);
}

#[test]
fn keevoro_0_37_1_left_has_no_gallery_and_looking_for_one_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read(&settings).unwrap();
    let catalog = places
        .folders
        .data
        .join("backups/backup-1")
        .join(keevoro_catalog::CATALOG_PATH);
    // Opened once as any look at the backup opens it, which brings it up
    // to date; asking about a gallery then writes nothing to it.
    ask(&keevoro, Op::FoundSummary, Some("Family photos"), Value::Null);
    let catalog_before = std::fs::read(&catalog).unwrap();

    let look = ask(&keevoro, Op::GalleryLook, Some("Family photos"), json!({}));
    assert!(look.get("published").is_none(), "no gallery: {look}");
    // It went to R2 as well as a folder in 0.37.1, so a gallery can show it,
    // from that bucket, with nothing asked again.
    assert_eq!(look["suits"], true, "{look}");
    assert_eq!(look["destination"], "the Cloudflare R2 bucket family-photos");
    assert_eq!(look["tokenSaved"], false);
    let status = ask(&keevoro, Op::GalleryStatus, Some("Family photos"), json!({}));
    assert_eq!(status["live"], false);
    let plugins = ask(&keevoro, Op::PluginsList, None, json!({}));
    assert_eq!(plugins.as_array().unwrap().len(), 2);

    // Nothing of the person's was written to by asking.
    assert_eq!(std::fs::read(&settings).unwrap(), before);
    assert_eq!(std::fs::read(&catalog).unwrap(), catalog_before);
    assert!(!places.folders.data.join("galleries.json").exists());
    // The rest is as 0.37.1 left it.
    assert_eq!(
        names(&ask(&keevoro, Op::BackupsList, None, Value::Null)),
        ["Family photos", "Holiday videos"]
    );
}

#[test]
fn galleries_kept_before_records_and_records_kept_now_read_back_and_leave_the_rest_alone() {
    use keevoro_api::gallery::links::{ChosenCollection, KeptWho, Published};
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let family = Some("Family photos");
    // The list of galleries as it was first written, with links alone.
    let kept = places.folders.data.join("galleries.json");
    std::fs::write(
        &kept,
        r#"{"format": 1, "links": {"family-photos": "Q7cWm2Lx9pTzR4vNa8bKe3"}}"#,
    )
    .unwrap();
    let look = ask(&keevoro, Op::GalleryLook, family, json!({}));
    assert!(look.get("published").is_none(), "{look}");
    let links = keevoro_api::gallery::GalleryLinks::new(&places.folders.data);
    assert_eq!(links.link_for("family-photos").unwrap(), "Q7cWm2Lx9pTzR4vNa8bKe3");

    // What this version keeps when a gallery is published, read back.
    let record = Published {
        gallery: "family-photos".into(),
        title: "Family photos".into(),
        template: "com.keevoro.template.plain".into(),
        template_settings: [("accent".to_string(), json!("Green"))].into(),
        chosen: vec![ChosenCollection {
            collection: "holidays-cornwall".into(),
            pictures: Some(vec!["9f2c4be1a07d3300".into()]),
        }],
        who: KeptWho::Password {
            scrambled: "pbkdf2-sha256$30000$bWFkZS11cC1zYWx0LTE2Yg$c2NyYW1ibGVkLWZvcm0tb2YtYS1wYXNzd29yZA".into(),
        },
        originals: false,
        account: "0123456789abcdef0123456789abcdef".into(),
        bucket: "family-photos-backup".into(),
        workers_name: None,
        address: Some("https://keevoro-family-photos.family-example.workers.dev/Q7cWm2Lx9pTzR4vNa8bKe3/".into()),
        published_at: Some(1_795_946_400),
        taken_down_at: None,
        shown: 1,
    };
    links.keep("backup-1", &record).unwrap();
    assert_eq!(
        links.link_for("family-photos").unwrap(),
        "Q7cWm2Lx9pTzR4vNa8bKe3",
        "the link stays"
    );
    let look = ask(&keevoro, Op::GalleryLook, family, json!({}));
    let published = &look["published"];
    assert_eq!(published["live"], true, "{look}");
    assert_eq!(published["who"], "password");
    assert_eq!(published["chosen"][0]["pictures"][0], "9f2c4be1a07d3300");
    assert_eq!(
        published["said"],
        "1 collection, 1 picture, visible to anyone with the link and the password."
    );
    assert!(
        !look.to_string().contains("pbkdf2"),
        "the scrambled form is never given out"
    );
    // The other backup has none.
    let other = ask(&keevoro, Op::GalleryLook, Some("Holiday videos"), json!({}));
    assert!(other.get("published").is_none());

    // A backup with a gallery backs up as before, and on another computer,
    // opened from its notes, it simply has no gallery: galleries stay with
    // the computer that published them.
    std::fs::create_dir_all(&places.usb).unwrap();
    let job = ask(&keevoro, Op::BackupRun, family, Value::Null);
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());
    keevoro.wait_for_jobs();
    let notes = std::fs::read(places.usb.join(keevoro_engine::notes::NOTES)).unwrap();
    let written = keevoro_engine::notes::decode(&notes).unwrap();
    assert_eq!(written.about.name, "Family photos");
    let other = Keevoro::open(&Folders::under(&dir.path().join("new computer")))
        .with_secrets(KeysInMemory::default())
        .with_environment(|_| None);
    let place = json!({ "kind": "folder", "place": places.usb.display().to_string() });
    let opened = ask(&other, Op::BackupsOpenFrom, None, place);
    let look = ask(&other, Op::GalleryLook, opened["name"].as_str(), json!({}));
    assert!(look.get("published").is_none(), "{look}");
    assert_eq!(
        ask(&other, Op::GalleryStatus, opened["name"].as_str(), json!({}))["live"],
        false
    );
}

/// A cloud source's map (0.70) is remembered in Keevoro's cache as any map
/// is, with its objects in a file of its own beside it, never in a catalog
/// or `settings.json`. A Keevoro 0.37.1 left has no such map: a cloud
/// source added after updating says it has not been listed and what
/// listing it would cost, asking writes nothing of the person's, and a
/// folder's map remembered as before still opens beside it.
#[test]
fn keevoro_0_37_1_left_has_no_cloud_maps_and_asking_for_one_writes_nothing_of_the_persons() {
    let dir = tempfile::tempdir().unwrap();
    let (keevoro, places) = as_0_37_1_left_it(dir.path());
    let settings = places.folders.config.join("settings.json");
    let before = std::fs::read(&settings).unwrap();
    let catalog_file = places
        .folders
        .data
        .join("backups/backup-1")
        .join(keevoro_catalog::CATALOG_PATH);
    ask(&keevoro, Op::FoundSummary, Some("Family photos"), Value::Null);
    let place = keevoro_core::bucket::BucketPlace::new("s3", "eu-west-2", "family-photos", "Photos").unwrap();
    keevoro_catalog::Catalog::open_in_library(&places.folders.data.join("backups/backup-1"))
        .unwrap()
        .add_bucket_source("Photos", &place.root(), &serde_json::to_string(&place).unwrap(), 1)
        .unwrap();
    let catalog_before = std::fs::read(&catalog_file).unwrap();
    std::fs::create_dir_all(places.card.join("DCIM")).unwrap();
    std::fs::write(places.card.join("DCIM").join("IMG_0048.jpg"), b"jpeg").unwrap();
    let job = ask(
        &keevoro,
        Op::PlacesSurvey,
        Some("Family photos"),
        json!({ "place": places.card.display().to_string() }),
    );
    keevoro.wait(serde_json::from_value(job["id"].clone()).unwrap());

    let sources = ask(&keevoro, Op::SourcesList, Some("Family photos"), Value::Null);
    let cloud = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["root"] == place.root())
        .unwrap();
    assert_eq!(
        cloud["listingCost"],
        "Listing it takes one request to Amazon S3 for each 1,000 files in it, and Amazon S3 may charge for them."
    );
    let e = call(
        &keevoro,
        Op::PlacesMap,
        Some("Family photos"),
        json!({ "place": place.root() }),
    )
    .unwrap_err();
    assert_eq!(e.kind, keevoro_api::Kind::NotFound, "never listed: {e}");
    let e = call(
        &keevoro,
        Op::PlacesSurvey,
        Some("Family photos"),
        json!({ "place": place.root() }),
    )
    .unwrap_err();
    assert_eq!(
        e.kind,
        keevoro_api::Kind::Refused,
        "not listed until the cost is agreed"
    );
    // The folder's map, remembered as maps always have been, still opens.
    let card = ask(
        &keevoro,
        Op::PlacesMap,
        Some("Family photos"),
        json!({ "place": places.card.display().to_string() }),
    );
    assert!(card["top"]["bytes"].as_u64().unwrap() > 0);

    assert_eq!(std::fs::read(&settings).unwrap(), before);
    assert_eq!(std::fs::read(&catalog_file).unwrap(), catalog_before);
    assert_eq!(ask(&keevoro, Op::PlacesForgetMaps, None, json!({}))["forgotten"], 1);
    keevoro.wait_for_jobs();
}
