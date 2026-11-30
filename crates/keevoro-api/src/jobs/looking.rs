//! `sources.look` and `sources.look_again`: looking through a drive or a
//! folder quickly, and adding it to a backup as a source.
//!
//! A quick search reads only a little of each large file. What it only
//! sampled is read in full afterwards, in the background, by the check
//! for duplicates, which this starts again when it ends.

use super::{spawn, Context, DifferentDrive, Every, Job, JobHandle, JobKind, Listener, Said, ScanEvent};
use crate::agents::AgentAccess;
use crate::backups::Named;
use crate::error::{Error, Result};
use keevoro_catalog::Catalog;
use keevoro_core::recognise::{Mark, Recognised};
use keevoro_core::Kinds;
use keevoro_engine::friendly_path;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// How the person answered the question asked when the drive at a source's
/// place is not the one looked through there before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OtherDrive {
    /// Look through it as the source anyway, replacing what was found on
    /// it with what is there now.
    LookAnyway,
    /// Keep the source as it was, set aside for when its drive is plugged
    /// in again, and add the drive there now as a new source.
    AddAsNew,
}

/// One thing a search does, in turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    /// Looks through a place: a source, or a new one.
    Look(PathBuf),
    /// Sets the source with this id aside, keeping everything found on it,
    /// then looks through its place as a new source.
    SetAsideAndLook { id: i64, place: PathBuf },
    /// Brings a source that was set aside back to its place, setting aside
    /// whatever source is there meanwhile, then looks through it.
    BringBack { id: i64, place: PathBuf },
    /// Follows the source with this id to the place its own disk is at
    /// now (another letter, another reader), then looks through it there.
    Follow { id: i64, place: PathBuf },
}

/// What a search will do, and what it passes over and why.
#[derive(Debug, Default)]
pub(super) struct ToLook {
    pub(super) steps: Vec<Step>,
    /// Sentences: sources not there, so not looked through.
    pub(super) passed_over: Vec<String>,
    /// Sources whose place holds another drive now.
    pub(super) different: Vec<DifferentDrive>,
}

impl ToLook {
    pub(super) fn one(place: PathBuf) -> Self {
        Self {
            steps: vec![Step::Look(place)],
            ..Self::default()
        }
    }

    /// The place the first step looks through, if any.
    fn first_place(&self) -> Option<&Path> {
        self.steps.first().map(|step| match step {
            Step::Look(place)
            | Step::SetAsideAndLook { place, .. }
            | Step::BringBack { place, .. }
            | Step::Follow { place, .. } => place.as_path(),
        })
    }
}

/// The place a step looks through.
pub(super) fn place_of(step: &Step) -> &Path {
    match step {
        Step::Look(place)
        | Step::SetAsideAndLook { place, .. }
        | Step::BringBack { place, .. }
        | Step::Follow { place, .. } => place,
    }
}

/// Where a source set aside is kept in the catalog: a place inside the
/// backup's own folder that is never made, so it is never looked through
/// and never mistaken for a real one.
fn set_aside_place(home: &Path, id: i64) -> PathBuf {
    home.join(".keevoro").join("set aside").join(id.to_string())
}

/// What a source is called when it is not there: the drive's name as the
/// computer gave it at the last look, for a whole drive, else its own.
pub(super) fn called(source: &keevoro_catalog::Source, mark: Option<&Mark>) -> (String, bool) {
    match mark.and_then(|m| m.drive.clone()) {
        Some(drive) => (drive, true),
        None if source.root.parent().is_none() => (source.name.clone(), true),
        None => (friendly_path(&source.root), false),
    }
}

/// Whether the drive at `place` now is `source`, which was last looked
/// through at its own root: by what its disk says of itself, where that is
/// known; else by its volume, and when that differs, by a few of the files
/// found on it.
fn recognised_at(catalog: &Catalog, source: &keevoro_catalog::Source, mark: Option<&Mark>, place: &Path) -> Recognised {
    // What the disks say of themselves decides alone, when both are known:
    // no file still there makes another disk this one.
    let disk = keevoro_engine::reach::disk_of(place);
    if let Some(by_disk) =
        keevoro_core::recognise::recognise_by_disk(mark.and_then(|m| m.disk.as_deref()), disk.as_deref())
    {
        return by_disk;
    }
    let now = keevoro_engine::reach::volume_of(place);
    keevoro_core::recognise::recognise(mark.and_then(|m| m.volume.as_deref()), now.as_deref(), || {
        let files = catalog.some_files_of(source.id).unwrap_or_default();
        let there = files
            .iter()
            .filter(|(path, bytes)| {
                let at = path
                    .strip_prefix(&source.root)
                    .map_or_else(|_| path.clone(), |rest| place.join(rest));
                std::fs::metadata(at).is_ok_and(|m| m.is_file() && m.len() == *bytes)
            })
            .count();
        (files.len(), there)
    })
}

/// Where `source` is now, when its own disk is in this computer at
/// another place than the one it was looked through at: the same disk
/// under another letter or in another reader, with the source's folder on
/// it. `None` when its disk was never remembered, is not here, seems to be
/// here twice, or is where another source of this backup already is.
fn found_elsewhere(
    source: &keevoro_catalog::Source,
    mark: Option<&Mark>,
    sources: &[keevoro_catalog::Source],
) -> Option<PathBuf> {
    let mark = mark?;
    let disks = keevoro_engine::reach::disks_now();
    let at = keevoro_core::recognise::found_at(mark.disk.as_deref()?, &disks)?;
    // Where on the disk it was; unknown, it is not looked for.
    let under = mark.under.as_deref()?;
    let place = if under.is_empty() { at.clone() } else { at.join(under) };
    let place = std::fs::canonicalize(&place).ok()?;
    (place.is_dir() && place != source.root && !sources.iter().any(|s| s.root == place)).then_some(place)
}

/// The question about a source whose place holds another drive.
fn different(source: &keevoro_catalog::Source) -> DifferentDrive {
    let place = friendly_path(&source.root);
    DifferentDrive {
        source: source.id,
        name: source.name.clone(),
        asked: crate::words::different_drive_asked(&source.name),
        said: crate::words::different_drive_said(&source.name, &place),
        place,
    }
}

/// What `sources.look_again` does: the one source asked for, or every
/// one, in the order they were added. Passed over, so that what was found
/// on each is kept:
///
/// - a source the person left out (or one inside a folder left out), for
///   when it is put back;
/// - a source that is not there (a card in a drawer), said;
/// - a source whose place holds a different drive now, asked about, unless
///   `answer` says what to do with the one source asked for.
///
/// A source set aside before is brought back once its own drive is at its
/// place again.
pub(super) fn sources_to_look_again(backup: &Named, source: Option<i64>, answer: Option<OtherDrive>) -> Result<ToLook> {
    let (mut to_look, left_out) = what_to_look_again(backup, source, answer)?;
    if to_look.steps.is_empty() && to_look.different.is_empty() {
        return match (source, left_out, to_look.passed_over.len()) {
            (_, Some(folder), 0) => Err(Error::refused(left_out_said(&folder))),
            (Some(_), _, 1) => Err(Error::unreachable(to_look.passed_over.remove(0))),
            (None, _, n) if n > 0 => Err(Error::unreachable(crate::words::NONE_PLUGGED_IN.to_string())),
            (Some(_), _, _) => Err(Error::not_found("That source isn't part of this backup.")),
            (None, _, _) => Err(Error::refused(
                "This backup has no sources to look through again. Add one first.",
            )),
        };
    }
    Ok(to_look)
}

/// [`sources_to_look_again`] with nothing refused: for a backup that runs
/// by itself, which says each source it passes over even when it passes
/// over all of them. Also gives a folder left out that holds a source.
pub(super) fn what_to_look_again(
    backup: &Named,
    source: Option<i64>,
    answer: Option<OtherDrive>,
) -> Result<(ToLook, Option<String>)> {
    let catalog = Catalog::open_in_library(&backup.home)?;
    let sources = catalog.sources()?;
    let choices = catalog.choices()?;
    let asked: Vec<&keevoro_catalog::Source> = sources.iter().filter(|s| source.is_none_or(|id| s.id == id)).collect();
    let left_out = asked
        .iter()
        .find_map(|s| choices.left_out_folder(&s.root).map(friendly_path));
    let mut to_look = ToLook::default();
    let mut coming_back: Vec<PathBuf> = Vec::new();
    for s in asked.iter().filter(|s| choices.left_out_folder(&s.root).is_none()) {
        if keevoro_core::bucket::is_bucket_path(&s.root) {
            to_look.steps.push(Step::Look(s.root.clone()));
            continue;
        }
        // One opened from its notes is looked for nowhere until the person
        // says where it is on this computer.
        if catalog.elsewhere(&s.root)?.is_some() {
            to_look.passed_over.push(crate::words::not_connected_yet(&s.name));
            continue;
        }
        let mark = catalog.source_mark(&s.root)?;
        if let Some(was_at) = mark.as_ref().and_then(|m| m.was_at.clone()).map(PathBuf::from) {
            if was_at.is_dir() && recognised_at(&catalog, s, mark.as_ref(), &was_at) != Recognised::Different {
                coming_back.push(was_at.clone());
                to_look.steps.push(Step::BringBack {
                    id: s.id,
                    place: was_at,
                });
            } else if let Some(place) = found_elsewhere(s, mark.as_ref(), &sources) {
                // Its own disk is back, at another place than it left.
                to_look.steps.push(Step::BringBack { id: s.id, place });
            } else {
                let (name, drive) = called(s, mark.as_ref());
                to_look.passed_over.push(crate::words::not_plugged_in(&name, drive));
            }
            continue;
        }
        if !keevoro_engine::reach::is_there(&s.root) {
            // Not at its place: followed to where its own disk is now, if
            // that is in this computer.
            if let Some(place) = found_elsewhere(s, mark.as_ref(), &sources) {
                to_look.steps.push(Step::Follow { id: s.id, place });
                continue;
            }
            let (name, drive) = called(s, mark.as_ref());
            to_look.passed_over.push(crate::words::not_plugged_in(&name, drive));
            continue;
        }
        match (
            recognised_at(&catalog, s, mark.as_ref(), &s.root),
            answer.filter(|_| source.is_some()),
        ) {
            (Recognised::Different, Some(OtherDrive::AddAsNew)) => to_look.steps.push(Step::SetAsideAndLook {
                id: s.id,
                place: s.root.clone(),
            }),
            // Another drive is at its place. Its own, found elsewhere, is
            // followed there without asking; else the person is asked.
            (Recognised::Different, None) => match found_elsewhere(s, mark.as_ref(), &sources) {
                Some(place) => to_look.steps.push(Step::Follow { id: s.id, place }),
                None => to_look.different.push(different(s)),
            },
            _ => to_look.steps.push(Step::Look(s.root.clone())),
        }
    }
    // A source whose place its own drive comes back to is set aside by
    // that step, so it is not asked about.
    to_look
        .different
        .retain(|d| !coming_back.iter().any(|p| friendly_path(p) == d.place));
    Ok((to_look, left_out))
}

/// What `sources.look` of `place` does: looks through it, unless it is a
/// source already and the drive there is not the one looked through there
/// before, which is asked about rather than replaced.
pub(super) fn place_to_look(backup: &Named, place: &Path) -> Result<ToLook> {
    let real = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    let catalog = Catalog::open_in_library(&backup.home)?;
    let sources = catalog.sources()?;
    let Some(source) = sources.iter().find(|s| s.root == real).cloned() else {
        // Not a source's place, but it may be where a source's own disk is
        // now: then it is that source, followed here, not a new one.
        for s in sources
            .iter()
            .filter(|s| !keevoro_core::bucket::is_bucket_path(&s.root))
        {
            let mark = catalog.source_mark(&s.root)?;
            if mark.as_ref().is_some_and(|m| m.was_at.is_some()) {
                continue;
            }
            let gone = !keevoro_engine::reach::is_there(&s.root)
                || recognised_at(&catalog, s, mark.as_ref(), &s.root) == Recognised::Different;
            if gone && found_elsewhere(s, mark.as_ref(), &sources).as_deref() == Some(real.as_path()) {
                return Ok(ToLook {
                    steps: vec![Step::Follow { id: s.id, place: real }],
                    ..ToLook::default()
                });
            }
        }
        return Ok(ToLook::one(place.to_path_buf()));
    };
    let mark = catalog.source_mark(&source.root)?;
    Ok(match recognised_at(&catalog, &source, mark.as_ref(), &source.root) {
        Recognised::Different => ToLook {
            different: vec![different(&source)],
            ..ToLook::default()
        },
        _ => ToLook::one(place.to_path_buf()),
    })
}

/// Sets the source with this id aside, keeping all of it, remembering the
/// place it was at so it can be brought back.
fn set_aside(catalog: &mut Catalog, home: &Path, id: i64, place: &Path) -> Result<()> {
    let mut mark = catalog.source_mark(place)?.unwrap_or_default();
    mark.was_at = Some(place.to_string_lossy().into_owned());
    let away = set_aside_place(home, id);
    catalog.move_source(id, &away)?;
    catalog.set_source_mark(&away, &mark)?;
    Ok(())
}

/// Does what a step must before its place is looked through, and says it
/// in the log. Gives what to say on the screen, if anything.
pub(super) fn get_ready(ctx: &Context, home: &Path, step: &Step) -> Result<Option<String>> {
    let mut catalog = Catalog::open_in_library(home)?;
    match step {
        Step::Look(_) => Ok(None),
        Step::SetAsideAndLook { id, place } => {
            set_aside(&mut catalog, home, *id, place)?;
            ctx.log.say(&format!(
                "Set the source at {} aside, as a different drive is there now, keeping everything found on it; looking through the drive there as a new source",
                friendly_path(place)
            ));
            Ok(None)
        }
        Step::Follow { id, place } => {
            let Some(source) = catalog.sources()?.into_iter().find(|s| s.id == *id) else {
                return Ok(None);
            };
            catalog.move_source(*id, place)?;
            let said = crate::words::found_elsewhere(&source.name, &friendly_path(&source.root), &friendly_path(place));
            ctx.log.say(&said);
            Ok(Some(said))
        }
        Step::BringBack { id, place } => {
            let sources = catalog.sources()?;
            let name = sources
                .iter()
                .find(|s| s.id == *id)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let mut said = None;
            if let Some(other) = sources.iter().find(|s| s.root == *place && s.id != *id) {
                set_aside(&mut catalog, home, other.id, place)?;
                said = Some(crate::words::set_aside_for(&other.name, &name, &friendly_path(place)));
            }
            let away = set_aside_place(home, *id);
            let mut mark = catalog.source_mark(&away)?.unwrap_or_default();
            catalog.move_source(*id, place)?;
            mark.was_at = None;
            catalog.set_source_mark(place, &mark)?;
            ctx.log.say(&format!(
                "{name} is plugged in at {} again, so it is looked through there",
                friendly_path(place)
            ));
            if let Some(said) = &said {
                ctx.log.say(said);
            }
            Ok(said)
        }
    }
}

/// Why a place is not looked through: the person left it out.
pub(super) fn left_out_said(folder: &str) -> String {
    format!("You left {folder} out of this backup, so it isn't looked through. Put it back first to include it.")
}

/// Refuses to look through a place the person left out of `backup`, or
/// one inside such a folder, rather than finding nothing there.
pub(super) fn not_left_out(backup: &Named, place: &Path) -> Result<()> {
    let real = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    let folders = Catalog::open_in_library(&backup.home)?.left_out_folders()?;
    match folders.iter().find(|f| keevoro_core::places::within(&real, f)) {
        Some(folder) => Err(Error::refused(left_out_said(&friendly_path(folder)))),
        None => Ok(()),
    }
}

/// What a search is to look for, and how: the `kinds` of file the
/// settings named as it started, the folders to pass by, and, for a search
/// an AI agent asked for, what that agent may look in, which the check for
/// duplicates that follows is kept to.
pub(super) struct HowToLook {
    pub(super) kinds: Kinds,
    pub(super) skip: keevoro_core::SkipRules,
    pub(super) for_agent: Option<AgentAccess>,
}

/// What looking through a backup's sources again, before it sends, did.
pub(super) struct LookedFirst {
    /// The names of the sources looked through.
    pub(super) looked_again: Vec<String>,
    /// Sentences: the sources passed over, and why.
    pub(super) passed_over: Vec<String>,
    /// Sources whose place holds another drive now, not looked through.
    pub(super) different: Vec<DifferentDrive>,
    /// True when the person stopped it part-way. Nothing from the source in
    /// hand was kept.
    pub(super) stopped: bool,
}

/// Looks through `backup`'s sources again (only `only`, when given), as a
/// backup does before it sends anything, whether the person started it or
/// it runs by itself. Each is looked through quickly, reading only what is
/// new or changed, except every so often (`may_look_quickly`). A source
/// that is not there, or that holds another drive now, is passed over and
/// said, and everything found on it before is kept.
pub(super) fn look_again_first(
    ctx: &Context,
    job: &Arc<Job>,
    backup: &Named,
    only: Option<i64>,
    how: &HowToLook,
) -> LookedFirst {
    let home = &backup.home;
    let to_look = what_to_look_again(backup, only, None)
        .map(|(to_look, _)| to_look)
        .unwrap_or_else(|e| ToLook {
            passed_over: vec![e.message],
            ..ToLook::default()
        });
    let mut looked = LookedFirst {
        looked_again: Vec::new(),
        passed_over: to_look.passed_over,
        different: to_look.different,
        stopped: false,
    };
    for step in &to_look.steps {
        if job.stopped() {
            looked.stopped = true;
            break;
        }
        match get_ready(ctx, home, step) {
            Ok(said) => looked.passed_over.extend(said),
            Err(e) => {
                looked.passed_over.push(e.message);
                continue;
            }
        }
        let place = place_of(step);
        let line = crate::words::looking_for_anything_new(&name_at(home, place));
        job.note_line(&line);
        ctx.jobs.heard(job, Said::Send(super::SendEvent::progress(&line)), true);
        let quickly = may_look_quickly(home, place, ctx.clock.now().as_second());
        let said = look_through(ctx, job, home, place, &how.kinds, &how.skip, quickly);
        let real = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
        keevoro_engine::surveys::mark_out_of_date(&ctx.cache, &real);
        let stopped = said.stopped || job.stopped();
        if !stopped {
            if let Some(problem) = &said.problem {
                looked
                    .passed_over
                    .push(format!("{} couldn't be looked through: {problem}", said.name));
            } else {
                looked.passed_over.extend(said.unplugged.clone());
                looked.looked_again.push(said.name.clone());
            }
        }
        // Always its last word, so a screen showing the search in hand
        // never waits on one that has ended.
        ctx.jobs.heard(job, Said::Scan(said), true);
        if stopped {
            looked.stopped = true;
            break;
        }
    }
    looked
}

/// Every file found on the backup's sources now, by where it is.
pub(super) fn found_paths(home: &Path) -> HashSet<PathBuf> {
    Catalog::open_in_library(home)
        .and_then(|c| c.load_reports_as_found())
        .map(|reports| reports.into_iter().flat_map(|r| r.items).map(|i| i.path).collect())
        .unwrap_or_default()
}

/// What is found on each source now that was not among `before`, said
/// one sentence for each source with something new
/// (`keevoro_core::words::found_new`); nothing when nothing is new.
pub(super) fn found_new_said(home: &Path, before: &HashSet<PathBuf>) -> Vec<String> {
    let Ok(catalog) = Catalog::open_in_library(home) else {
        return Vec::new();
    };
    let (Ok(reports), Ok(sources)) = (catalog.load_reports(), catalog.sources()) else {
        return Vec::new();
    };
    reports
        .iter()
        .filter_map(|report| {
            let mut new = keevoro_core::words::Tally::default();
            for item in report.items.iter().filter(|i| !before.contains(&i.path)) {
                match item.kind {
                    keevoro_core::MediaKind::Photo => new.photos += 1,
                    keevoro_core::MediaKind::Video => new.videos += 1,
                    keevoro_core::MediaKind::Music => new.music += 1,
                    keevoro_core::MediaKind::Other => new.others += 1,
                }
            }
            let name = sources
                .iter()
                .find(|s| s.root == report.root)
                .map_or_else(|| name_of(&report.root), |s| s.name.clone());
            keevoro_core::words::found_new(&name, new)
        })
        .collect()
}

/// Starts looking through what `to_look` says, one place after another.
pub(super) fn start(
    ctx: &Context,
    backup: &Named,
    to_look: ToLook,
    kind: JobKind,
    how: HowToLook,
    listener: Option<Listener>,
) -> Result<JobHandle> {
    let HowToLook { kinds, skip, for_agent } = how;
    let job = ctx.jobs.begin(kind, Some(backup), listener)?;
    let handle = job.handle.clone();
    // Said at once, so anyone who asks straight away hears it.
    if let Some(first) = to_look.first_place() {
        job.note_line(&format!("Looking through {}", name_at(&backup.home, first)));
    }
    for said in to_look
        .passed_over
        .iter()
        .chain(to_look.different.iter().map(|d| &d.said))
    {
        ctx.log.say(said);
    }
    let backup = backup.clone();
    spawn(ctx, &job, move |ctx, job, ending| {
        let ToLook {
            steps,
            mut passed_over,
            different,
        } = to_look;
        let mut last = None;
        for (n, step) in steps.iter().enumerate() {
            let said = match get_ready(ctx, &backup.home, step) {
                Ok(said) => {
                    passed_over.extend(said);
                    let (Step::Look(place)
                    | Step::SetAsideAndLook { place, .. }
                    | Step::BringBack { place, .. }
                    | Step::Follow { place, .. }) = step;
                    let said = look_through(ctx, job, &backup.home, place, &kinds, &skip, false);
                    // A remembered map of anywhere this search covers may
                    // now be out of date, so it is surveyed again the next
                    // time it opens.
                    let real = std::fs::canonicalize(place).unwrap_or_else(|_| place.clone());
                    keevoro_engine::surveys::mark_out_of_date(&ctx.cache, &real);
                    said
                }
                Err(e) => ScanEvent {
                    finished: true,
                    problem: Some(e.message),
                    ..ScanEvent::default()
                },
            };
            // A search that was stopped stops the rest too.
            let more = n + 1 < steps.len() && !said.stopped && !job.stopped();
            if !more {
                last = Some(said);
                break;
            }
            ctx.jobs.heard(job, Said::Scan(said), true);
        }
        // What was passed over is said with the last word, so whoever hears
        // only that hears it too.
        let mut last = last.unwrap_or_else(|| ScanEvent {
            name: backup.name.clone(),
            finished: true,
            ..ScanEvent::default()
        });
        last.passed_over = passed_over;
        last.different_drive = different;
        // Another search may start the moment this one is heard to end.
        ctx.jobs.release(job);
        let last = Some(Said::Scan(last));
        if let Some(said) = &last {
            ctx.jobs.heard(job, said.clone(), true);
        }
        super::duplicates::start(ctx, &backup, for_agent, super::duplicates::Why::AfterWork);
        ending.with(last);
    })?;
    Ok(handle)
}

/// A source's friendly name: its folder's name, or the drive.
fn name_of(source: &Path) -> String {
    source
        .file_name()
        .map_or_else(|| source.display().to_string(), |n| n.to_string_lossy().to_string())
}

/// What the place `place` is called in the backup whose home is `home`:
/// the name of the source there, which may be one the person gave it, or
/// for a place not yet a source, its folder's name ([`name_of`]).
fn name_at(home: &Path, place: &Path) -> String {
    let root = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    Catalog::open_in_library(home)
        .and_then(|c| c.sources())
        .ok()
        .and_then(|sources| sources.into_iter().find(|s| s.root == root || s.root == place))
        .map_or_else(|| name_of(place), |s| s.name)
}

/// The catalog setting holding when every file on the source at `root` was
/// last read, in seconds since 1970: a look that was not quick, and was
/// neither stopped nor cut short.
pub(super) fn full_look_key(root: &Path) -> String {
    format!("full_look:{}", root.display())
}

/// Whether a backup by itself may look through the source at `place`
/// quickly now (see `keevoro_core::unattended::look_quickly`).
pub(super) fn may_look_quickly(home: &Path, place: &Path, now: i64) -> bool {
    let root = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    let last = Catalog::open_in_library(home)
        .ok()
        .and_then(|c| c.setting(&full_look_key(&root)).ok().flatten())
        .and_then(|text| text.trim().parse().ok());
    keevoro_core::unattended::look_quickly(last, now)
}

/// Looks through one place, saying how it goes, and gives the last event.
/// `quickly`, a file whose size and modified time are what the last look
/// found is taken as it was found, without being opened.
pub(super) fn look_through(
    ctx: &Context,
    job: &Arc<Job>,
    home: &Path,
    source: &Path,
    kinds: &Kinds,
    skip: &keevoro_core::SkipRules,
    quickly: bool,
) -> ScanEvent {
    if keevoro_core::bucket::is_bucket_path(source) {
        return look_through_bucket(ctx, job, home, source, kinds, skip);
    }
    let name = name_at(home, source);
    // What to call it if it is unplugged part-way: the drive's own name
    // when the place is a whole drive. From the system's quick list, so it
    // costs next to nothing and never waits on a network share.
    let drive = crate::places::drive_name(source);
    let started = Instant::now();
    let log = &ctx.log;
    log.say(&format!("Looking through {}", friendly_path(source)));
    job.note_line(&format!("Looking through {name}"));
    let mut every = Every::after(ctx.jobs.progress_every());
    let mut latest = (0, 0, 0, 0, 0);
    let mut announced: Option<PathBuf> = None;
    let event = |p: &keevoro_scan::ScanProgress, saving: bool| ScanEvent {
        name: name.clone(),
        photos: p.photos,
        videos: p.videos,
        others: p.others,
        music: p.music,
        files: p.files_seen,
        folder: friendly_path(&p.folder),
        reading: p.reading.as_ref().map(|(path, bytes)| (friendly_path(path), *bytes)),
        saving,
        ..ScanEvent::default()
    };
    let mut last_progress = keevoro_scan::ScanProgress::default();
    // What an earlier look through this place found, to say which files
    // are no longer offered if Keevoro's own folders are left out now.
    let root = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    let found_before: Vec<PathBuf> = Catalog::open_in_library(home)
        .and_then(|c| c.load_reports())
        .map(|reports| {
            reports
                .into_iter()
                .filter(|r| r.root == root)
                .flat_map(|r| r.items.into_iter().map(|i| i.path))
                .collect()
        })
        .unwrap_or_default();
    let known = quickly
        .then(|| Catalog::open_in_library(home).and_then(|c| c.found_at(&root)).ok())
        .flatten()
        .map(|items| Arc::new(keevoro_scan::Known::from_items(items)))
        .filter(|known| !known.is_empty());
    let looked_quickly = known.is_some();
    let result = Catalog::open_in_library(home)
        .map_err(anyhow::Error::from)
        .and_then(|mut catalog| {
            let last_progress = std::cell::RefCell::new(&mut last_progress);
            keevoro_engine::scan_into_with(
                &mut catalog,
                source,
                Some(&name),
                &keevoro_scan::ScanOptions {
                    quick: true,
                    stop: Some(job.stop_switch()),
                    kinds: kinds.clone(),
                    skip: skip.clone(),
                    known: known.clone(),
                    ..Default::default()
                },
                &mut |p| {
                    latest = (p.photos, p.videos, p.files_seen, p.others, p.music);
                    **last_progress.borrow_mut() = p.clone();
                    // A large file starting is always said at once: it may
                    // be the last thing to change for minutes.
                    let big = p.reading.as_ref().map(|(path, _)| path.clone());
                    let news = big.is_some() && big != announced;
                    if news {
                        if let Some((path, bytes)) = &p.reading {
                            log.say(&format!(
                                "Reading a large file ({}): {}",
                                keevoro_engine::summary::bytes(*bytes),
                                friendly_path(path)
                            ));
                        }
                        announced = big;
                    }
                    let tell = every.due_or(news);
                    ctx.jobs.heard(job, Said::Scan(event(p, false)), tell);
                },
                &mut || {
                    let p = last_progress.borrow();
                    log.say(&format!(
                        "Finished looking after {} files; saving what was found",
                        p.files_seen
                    ));
                    job.note_line(&format!("Saving what was found in {name}"));
                    ctx.jobs.heard(job, Said::Scan(event(&p, true)), true);
                },
            )
        });
    let was_stopped = result.as_ref().is_ok_and(|report| report.stopped);
    let unplugged = result
        .as_ref()
        .is_ok_and(|report| report.gone)
        .then(|| crate::words::unplugged_while_looking(drive.as_deref().unwrap_or(&name), drive.is_some()));
    if let Some(said) = &unplugged {
        log.say(&format!(
            "{} went part-way through looking, after {} files: {said}",
            friendly_path(source),
            latest.2
        ));
    }
    match &result {
        Ok(report) if report.stopped => log.say(&format!(
            "Stopped looking through {} after {} seconds and {} files. Nothing from it was kept.",
            friendly_path(source),
            started.elapsed().as_secs(),
            latest.2
        )),
        Ok(report) => {
            // What its drive is, so another drive at the same place is
            // never taken for it. Not after a look cut short by the drive
            // going, which may have left another in its place.
            if !report.gone {
                // Every file read: a quick look may be trusted for a while.
                if !looked_quickly {
                    let read = Catalog::open_in_library(home).and_then(|c| {
                        c.set_setting(&full_look_key(&report.root), &ctx.clock.now().as_second().to_string())
                    });
                    if let Err(e) = read {
                        log.say(&format!(
                            "Couldn't note that every file in {} was read: {e}",
                            friendly_path(source)
                        ));
                    }
                }
                // And what its disk says of itself, with where on the
                // disk the source is, so it is known under another letter.
                let disk = keevoro_engine::reach::disk_of(&report.root);
                let under = disk.as_deref().and_then(|said| {
                    keevoro_engine::reach::on_which(&report.root, said, &keevoro_engine::reach::disks_now())
                });
                let mark = Mark {
                    volume: keevoro_engine::reach::volume_of(&report.root),
                    drive: drive.clone(),
                    was_at: None,
                    disk,
                    under,
                };
                let kept = Catalog::open_in_library(home).and_then(|c| c.set_source_mark(&report.root, &mark));
                if let Err(e) = kept {
                    log.say(&format!(
                        "Couldn't remember which drive {} is on: {e}",
                        friendly_path(source)
                    ));
                }
            }
            let of = |kind| report.items.iter().filter(|i| i.kind == kind).count();
            let carried = of(keevoro_core::MediaKind::Other);
            let music = of(keevoro_core::MediaKind::Music);
            // Said as ever, unless music or other files were found too.
            let (found, rest) = if carried == 0 && music == 0 {
                (format!("{} photos and videos", report.items.len()), "other files")
            } else {
                let tally = keevoro_core::words::Tally {
                    photos: of(keevoro_core::MediaKind::Photo),
                    videos: of(keevoro_core::MediaKind::Video),
                    music,
                    others: carried,
                };
                (tally.said(), "files Keevoro does not look for")
            };
            log.say(&format!(
                "Looked through {} in {} seconds: {found}, {} {rest}, {} folders skipped, {} unreadable",
                friendly_path(source),
                started.elapsed().as_secs(),
                report.other_files,
                report.skipped.len(),
                report.unreadable.len()
            ));
            if let Some(said) = online_only_said(report) {
                log.say(&format!("In {}: {said}", friendly_path(source)));
            }
            if looked_quickly {
                log.say(&format!(
                    "Looked through {} quickly: {} files were the same size and had the same modified time as at the last look, so were not opened again",
                    friendly_path(source),
                    report.unchanged
                ));
            }
            for left in &left_out_of(report, &found_before) {
                log.say(&left.said);
            }
            for unreadable in report.unreadable.iter().take(200) {
                log.say(&format!(
                    "Could not read {}: {}",
                    friendly_path(&unreadable.path),
                    unreadable.error
                ));
            }
        }
        Err(e) => log.say(&format!("Looking through {} failed: {e:#}", source.display())),
    }
    ScanEvent {
        name,
        photos: latest.0,
        videos: latest.1,
        others: latest.3,
        music: latest.4,
        files: latest.2,
        folder: String::new(),
        reading: None,
        saving: false,
        stopped: was_stopped,
        finished: true,
        // What could not be read is said on the screen, not only in the log.
        unreadable: result.as_ref().map_or(0, |r| r.unreadable.len()),
        unreadable_names: result.as_ref().map_or_else(
            |_| Vec::new(),
            |r| r.unreadable.iter().take(5).map(|u| friendly_path(&u.path)).collect(),
        ),
        left_out: result
            .as_ref()
            .map_or_else(|_| Vec::new(), |r| left_out_of(r, &found_before)),
        // What could not be looked at without downloading it is said on
        // the screen too, so no photo is left out silently.
        online_only: result.as_ref().map_or(0, |r| r.online_only.len()),
        online_only_said: result.as_ref().ok().and_then(online_only_said),
        problem: result.err().map(|e| format!("{e:#}")),
        unplugged,
        ..ScanEvent::default()
    }
}

/// Looks through a bucket source by listing it, downloading nothing, and
/// gives the last event as a search of a folder would.
fn look_through_bucket(
    ctx: &Context,
    job: &Arc<Job>,
    home: &Path,
    source: &Path,
    kinds: &Kinds,
    skip: &keevoro_core::SkipRules,
) -> ScanEvent {
    let started = Instant::now();
    let mut name = name_of(source);
    let mut latest = keevoro_scan::ScanProgress::default();
    let result = (|| -> anyhow::Result<keevoro_scan::ScanReport> {
        let mut catalog = Catalog::open_in_library(home)?;
        let found = catalog.sources()?.into_iter().find(|s| s.root == source);
        let Some((place, kept_name)) =
            found.and_then(|s| Some((keevoro_engine::bucket::place_of(s.bucket.as_deref())?, s.name)))
        else {
            anyhow::bail!("That source isn't part of this backup.");
        };
        name = kept_name;
        ctx.log.say(&format!("Looking through {}", place.describe()));
        job.note_line(&format!("Looking through {name}"));
        let world = keevoro_engine::connect::World {
            secrets: &*ctx.secrets,
            environment: &*ctx.environment,
        };
        let (keys, from) = keevoro_engine::bucket::keys_for(&place, &world)?;
        if from == keevoro_engine::connect::KeysFrom::Environment {
            ctx.log.say(&format!(
                "Using the storage keys set in {} and {} for {}, as none are saved in this computer's keychain for it.",
                keevoro_engine::send::ACCESS_KEY_VAR,
                keevoro_engine::send::SECRET_KEY_VAR,
                place.describe()
            ));
        }
        let store = keevoro_engine::bucket::open(&place, &keys)?;
        let mut every = Every::after(ctx.jobs.progress_every());
        keevoro_engine::bucket::look_through(
            &mut catalog,
            &name,
            &place,
            &store,
            kinds,
            skip,
            &|| job.stopped(),
            &mut |p| {
                latest = p.clone();
                let event = ScanEvent {
                    name: name.clone(),
                    photos: p.photos,
                    videos: p.videos,
                    others: p.others,
                    music: p.music,
                    files: p.files_seen,
                    folder: place.describe(),
                    ..ScanEvent::default()
                };
                ctx.jobs.heard(job, Said::Scan(event), every.due());
            },
        )
    })();
    match &result {
        Ok(report) if report.stopped => ctx.log.say(&format!("Stopped looking through {name}. Nothing from it was kept.")),
        Ok(report) => ctx.log.say(&format!(
            "Looked through {name} in {} seconds by its listing, downloading nothing: {} files Keevoro looks for, {} others",
            started.elapsed().as_secs(),
            report.items.len(),
            report.other_files
        )),
        Err(e) => ctx.log.say(&format!("Looking through {name} failed: {e:#}")),
    }
    ScanEvent {
        name,
        photos: latest.photos,
        videos: latest.videos,
        others: latest.others,
        music: latest.music,
        files: latest.files_seen,
        stopped: result.as_ref().is_ok_and(|r| r.stopped),
        finished: true,
        left_out: result.as_ref().map_or_else(|_| Vec::new(), |r| left_out_of(r, &[])),
        online_only: result.as_ref().map_or(0, |r| r.online_only.len()),
        online_only_said: result.as_ref().ok().and_then(online_only_said),
        problem: result.err().map(|e| format!("{e:#}")),
        ..ScanEvent::default()
    }
}

/// What a look through said of the files it found only in online storage.
fn online_only_said(report: &keevoro_scan::ScanReport) -> Option<String> {
    let bytes =
        (report.online_only_bytes.len() == report.online_only.len()).then(|| report.online_only_bytes.iter().sum());
    keevoro_engine::summary::online_only(report.online_only.len(), bytes, &report.root)
}

/// The folders Keevoro made that a look through left out, said.
fn left_out_of(report: &keevoro_scan::ScanReport, found_before: &[PathBuf]) -> Vec<super::own::LeftOut> {
    let skipped: Vec<(PathBuf, keevoro_core::SkipReason)> =
        report.skipped.iter().map(|s| (s.path.clone(), s.reason)).collect();
    super::own::left_out(&skipped, found_before)
}
