//! `gallery.publish`: publishing a backup's gallery, as a job, so the
//! window shows each step the publisher takes and can stop it.
//!
//! Everything is checked before the job starts (`Keevoro::prepare_gallery`),
//! so a refusal is said at once. The job then readies the built-in
//! Cloudflare gallery in the sandbox and runs it. Each step it takes is
//! said as a [`GalleryEvent`]; asking the job to stop is seen by the
//! publisher between steps ("Stopped, as you asked. Nothing more was
//! changed."). However it ends, the choices are kept, so publishing again
//! is one press; the address and the time are kept only when it worked.
//!
//! A publish runs in the program that started it and is never shared with
//! other programs (`Jobs::status` for `across` leaves it out), and only one
//! runs at a time on a backup.

use super::{seconds_now, spawn, GalleryEvent, JobHandle, JobKind, Listener, Said};
use crate::backups::Named;
use crate::error::{Error, Result};
use crate::keevoro::Keevoro;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The publisher's progress, said as the job's.
struct Steps {
    jobs: Arc<super::Jobs>,
    job: Arc<super::Job>,
    gallery: String,
}

impl Steps {
    fn say(&self, done: u32, total: u32, words: &str) {
        self.job.note_line(words);
        self.jobs.heard(
            &self.job,
            Said::Gallery(GalleryEvent {
                gallery: self.gallery.clone(),
                step: words.to_string(),
                done,
                total,
                ..GalleryEvent::default()
            }),
            true,
        );
    }
}

impl keevoro_plugin_host::Progress for Steps {
    fn step(&self, done: u32, total: u32, words: &str) {
        // The publisher counts its own steps; one more comes first here,
        // readying it.
        self.say(done.saturating_add(1), total.saturating_add(1), words);
    }

    fn cancelled(&self) -> bool {
        self.job.stop.load(Ordering::SeqCst)
    }
}

impl Keevoro {
    /// `gallery.publish`: publishes this backup's gallery, or updates it,
    /// with the choices asked for and the rest as they were. Answers at
    /// once; the steps and how it ended are heard as `gallery` events.
    pub fn publish_gallery(
        &self,
        named: &Named,
        request: crate::galleries::PublishGalleryRequest,
        listener: Option<Listener>,
    ) -> Result<JobHandle> {
        let running = self
            .jobs
            .running()
            .into_iter()
            .any(|job| job.kind() == JobKind::Publish && job.on_backup(&named.id));
        if running {
            return Err(Error::busy(
                "Keevoro is already publishing this backup's gallery. Let that finish first.",
            ));
        }
        let prepared = self.prepare_gallery(named, request)?;
        let job = self.jobs.begin(JobKind::Publish, Some(named), listener)?;
        let handle = job.handle.clone();
        let gallery = prepared.record.gallery.clone();
        let steps = Arc::new(Steps {
            jobs: self.jobs.clone(),
            job: job.clone(),
            gallery: gallery.clone(),
        });
        let world = self.gallery_world(&named.id, steps.clone());
        let data = self.data.clone();
        let links = crate::gallery::GalleryLinks::new(&self.data);
        let backup = named.clone();
        self.log().say(&format!("Publishing the gallery of \"{}\"", named.name));
        steps.say(0, 7, "Getting the Cloudflare gallery ready");
        spawn(&self.context(), &job, move |ctx, job, ending| {
            let mut record = prepared.record;
            let outcome = crate::plugins::cloudflare_gallery(&data, Some(&ctx.log))
                .map_err(crate::gallery::NotPublished::from)
                .and_then(|plugin| {
                    crate::gallery::publish_or_why(&plugin, prepared.template.clone(), &prepared.gallery, &world)
                });
            let stopped = job.stopped();
            let shown = prepared.gallery.site.shown();
            let last = match outcome {
                Ok(address) => {
                    record.address = Some(address.clone());
                    record.published_at = Some(seconds_now());
                    record.taken_down_at = None;
                    record.shown = shown;
                    ctx.log.say(&format!(
                        "Published the gallery of \"{}\", showing {shown} pictures and videos",
                        backup.name
                    ));
                    GalleryEvent {
                        gallery,
                        step: "Published".into(),
                        done: 7,
                        total: 7,
                        finished: true,
                        address: Some(address),
                        shown: Some(shown),
                        ..GalleryEvent::default()
                    }
                }
                Err(crate::gallery::NotPublished { error: e, about }) => {
                    ctx.log.say(&format!(
                        "Didn't publish the gallery of \"{}\": {}",
                        backup.name, e.message
                    ));
                    GalleryEvent {
                        gallery,
                        step: if stopped { "Stopped" } else { "Not published" }.into(),
                        done: 0,
                        total: 7,
                        finished: true,
                        stopped,
                        problem: Some(e.message.clone()),
                        problem_kind: serde_json::to_value(e.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string)),
                        problem_about: about.map(str::to_string),
                        ..GalleryEvent::default()
                    }
                }
            };
            // The choices are kept however it went.
            if let Err(e) = links.keep(&backup.id, &record) {
                ctx.log.say(&format!(
                    "Couldn't keep what the gallery was published with: {}",
                    e.message
                ));
            }
            let last = Said::Gallery(last);
            ctx.jobs.heard(job, last.clone(), true);
            ending.with(Some(last));
        })?;
        Ok(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Jobs, Work};
    use super::*;

    #[test]
    fn a_publish_is_never_written_where_other_programs_read() {
        let jobs = Arc::new(Jobs::default());
        let named = Named {
            id: "first".into(),
            name: "Family photos".into(),
            home: std::path::PathBuf::from("unused"),
        };
        let job = jobs.begin(JobKind::Publish, Some(&named), None).unwrap();
        assert!(!job.needs_the_backup(), "it takes no lock");
        assert!(jobs.status(Some("first")).len() == 1, "this program sees it");
        assert!(Work::status(&*jobs, "first", "token", 1).running.is_empty());
        jobs.end(
            &job,
            Some(Said::Gallery(GalleryEvent {
                gallery: "family-photos".into(),
                finished: true,
                ..GalleryEvent::default()
            })),
        );
        assert!(Work::status(&*jobs, "first", "token", 1).ended.is_empty());
    }
}
