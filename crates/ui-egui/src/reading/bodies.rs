// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The open message's body got ready on the reading lane: read from the cache and parsed there
//! (a big message took 45 ms, a frame the window couldn't draw), shown when it's back (from
//! upstream a75755e). Meanwhile the reading pane shows the message's subject where its header
//! goes, and a quiet spinner.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use quatrelle_engine::model::Summary;
use quatrelle_engine::{BodyWork, PreparedBody, PreviewsRead, RuleRead, TracksRead};

use super::*;
use crate::{Lane, MailApp, Work};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the window and the reading lane share.
#[derive(Default)]
pub(crate) struct Bodies {
    /// The latest work for the lane, numbered: work handed over before it ran finds the newest
    /// here (or nothing), so a body the pane moved on from is never read.
    next: Arc<Mutex<Option<(u64, BodyWork)>>>,
    /// What the lane made of it, for the window to show (the latest, by number: two threads of
    /// the lane can be at work at once, and the one that started first can end last; from
    /// upstream eb56351).
    done: Arc<Mutex<Option<(u64, PreparedBody)>>>,
    /// The number of the last work handed over.
    handed: AtomicU64,
    /// What the previews lane read, for the window to take in.
    previews: Arc<Mutex<Option<PreviewsRead>>>,
    /// What it read for the rules, one batch at a time.
    rules: Arc<Mutex<Option<RuleRead>>>,
    /// What became of a message sent, looked for in the mail received (one stopped may still end
    /// after the next one).
    tracks: Arc<Mutex<Vec<TracksRead>>>,
}

#[cfg(test)]
impl Bodies {
    /// Work handed over that no thread has taken yet.
    pub(crate) fn waiting_to_run(&self) -> bool {
        lock(&self.next).is_some()
    }
}

impl MailApp {
    /// From now on (after the commands asked for at start and the files handed over, which want
    /// their answers at once), the open message's body is got ready on the reading lane, where
    /// there is one.
    pub fn defer_bodies(&mut self) {
        let on = self.services.has_background();
        self.session.defer_bodies(on);
    }

    /// A body the lane got ready is shown (its source given to the pictures, which needn't read
    /// it again).
    pub(crate) fn take_body(&mut self) {
        let done = lock(&self.ui.bodies.done).take();
        if let Some((_, p)) = done {
            if let Some(raw) = p.raw().filter(|_| self.session.body_waiting(p.key())) {
                self.ui.pictures.give_source(p.key(), raw.clone());
            }
            self.session.finish_body(p);
        }
    }

    /// The sources of rows shown without a preview or a kind go to their lane (a few at a time,
    /// the window drawn between): parsing a stranger's message isn't done on the window's thread.
    /// Done here when no lane takes it.
    pub(crate) fn send_preview_work(&mut self, ctx: &egui::Context, keys: &[quatrelle_engine::model::MessageKey]) {
        let Some(work) = self.session.take_preview_work(keys) else { return };
        let (done, ctx2) = (self.ui.bodies.previews.clone(), ctx.clone());
        let run = Box::new(move || {
            let read = work.run();
            *lock(&done) = Some(read);
            ctx2.request_repaint();
        });
        if let Err(work) = self.services.background(Lane::Previews, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
            self.take_previews();
            ctx.request_repaint();
        }
    }

    /// What the previews lane read is kept.
    pub(crate) fn take_previews(&mut self) {
        let read = lock(&self.ui.bodies.previews).take();
        if let Some(read) = read {
            self.session.finish_previews(read);
        }
    }

    /// The messages whose rules wait for their source are read on the previews' lane, and the
    /// rules run once they are: in a minimized window too.
    pub(crate) fn read_for_rules(&mut self, ctx: &egui::Context) {
        let read = lock(&self.ui.bodies.rules).take();
        if let Some(read) = read {
            self.session.finish_rules_read(read);
            ctx.request_repaint();
        }
        let Some(work) = self.session.take_rules_work() else { return };
        let (done, ctx2) = (self.ui.bodies.rules.clone(), ctx.clone());
        let run = Box::new(move || {
            let read = work.run();
            *lock(&done) = Some(read);
            ctx2.request_repaint();
        });
        if let Err(work) = self.services.background(Lane::Previews, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// The answers to a message sent, and its receipts, are looked for on a lane of their own while
    /// it's shown, one message at a time; here when no lane takes it.
    pub(crate) fn track_sent(&mut self, ctx: &egui::Context) {
        let read = std::mem::take(&mut *lock(&self.ui.bodies.tracks));
        for read in read {
            self.session.finish_tracking(read);
            ctx.request_repaint();
        }
        let Some(work) = self.session.take_track_work() else {
            // Mail came since: looked at again when it's due.
            if let Some(secs) = self.session.tracking_due_in() {
                ctx.request_repaint_after(std::time::Duration::from_secs(secs.max(1)));
            }
            return;
        };
        let (done, ctx2, cancelled) = (self.ui.bodies.tracks.clone(), ctx.clone(), work.stop());
        let run = Box::new(move || {
            let read = work.run();
            lock(&done).push(read);
            ctx2.request_repaint();
        });
        if let Err(work) = self.services.background(Lane::Tracking, Work { run, cancelled, first: false }) {
            (work.run)();
        }
    }

    /// The body the open message waits for goes to the reading lane (once a frame, the latest
    /// only), or is got ready here when no lane takes it.
    pub(crate) fn send_body_work(&mut self, ctx: &egui::Context) {
        let Some(work) = self.session.take_body_work() else { return };
        // Work handed over before that hasn't run yet takes this one instead.
        let n = self.ui.bodies.handed.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if lock(&self.ui.bodies.next).replace((n, work)).is_some() {
            return;
        }
        let (next, done, ctx) = (self.ui.bodies.next.clone(), self.ui.bodies.done.clone(), ctx.clone());
        let run = Box::new(move || {
            let work = lock(&next).take();
            if let Some((n, work)) = work {
                let prepared = work.run();
                // One handed over later and done first stays: this one was moved on from (it
                // went over it, and the pane never showed the body it waited for).
                let mut done = lock(&done);
                if done.as_ref().is_none_or(|(m, _)| *m < n) {
                    *done = Some((n, prepared));
                }
                drop(done);
                ctx.request_repaint();
            }
        });
        if let Err(work) = self.services.background(Lane::Reading, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
            self.take_body();
        }
    }
}

/// The reading pane while the open message is got ready on the reading lane (a frame or a few):
/// its subject, where the header puts it, and a quiet spinner.
pub(super) fn getting_ready(t: &Tokens, ui: &mut Ui, summary: Option<&Summary>) {
    if let Some(m) = summary {
        let subject = if m.subject.is_empty() { tl!("(no subject)") } else { m.subject.as_str() };
        crate::bidi::label(ui, subject, theme::bold(21.0), t.text);
        ui.add_space(10.0);
    }
    ui.add(egui::Spinner::new().size(14.0).color(t.faint));
}
