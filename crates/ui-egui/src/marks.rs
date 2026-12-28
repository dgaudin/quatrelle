// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A local account's marks written on the writing lane: a message marked read in a local account
//! or a data file wrote its mark and its folder's count on the window's thread, 25 ms at each
//! Down held. The session queues them; once a frame, the work writing them goes to the lane
//! (one at a time), or is done here when no lane takes it. The folders' kept search indexes are
//! taken back on the search lane the same way, the mail the cache gets is read for the fraud
//! watch on the watching lane, the folders' lists looked through for a task's message on the
//! finding lane, and a message saved on its own has its copy built on the writing lane.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::{Lane, MailApp, Work};

impl MailApp {
    /// From now on (after the commands asked for at start, which want their answers at once),
    /// local accounts' marks are written on the writing lane, where there is one.
    pub fn defer_local_marks(&mut self) {
        let on = self.services.has_background();
        self.session.defer_local_marks(on);
    }

    /// The marks waiting go to the writing lane, or are written here when no lane takes them.
    pub(crate) fn send_mark_work(&mut self) {
        let Some(work) = self.session.take_mark_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Writing, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// From now on, the folders' kept search indexes are taken back on the search lane, where
    /// there is one (each was a call of the window's of a tenth of a second at the first search).
    pub fn defer_index_reading(&mut self) {
        let on = self.services.has_background();
        self.session.defer_index_reading(on);
    }

    /// From now on, the mail the cache gets is read for the fraud watch on the watching lane,
    /// where there is one (parsing a stranger's message isn't done on the window's thread).
    pub fn defer_fraud_reading(&mut self) {
        let on = self.services.has_background();
        self.session.defer_fraud_reading(on);
    }

    /// The fraud watch's reading waiting goes to the watching lane, or is done here when no lane
    /// takes it (what it read is weighed at the next frame).
    pub(crate) fn send_fraud_work(&mut self) {
        let Some(work) = self.session.take_fraud_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Watching, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// The look for a task's message waiting goes to the finding lane, or is done here when no
    /// lane takes it (what it found opens at the next frame).
    pub(crate) fn send_link_work(&mut self) {
        let Some(work) = self.session.take_link_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Finding, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// The open conversation's messages in other folders are looked for on the finding lane, or
    /// here, a page of a folder's list a frame, when no lane takes it (shown at a next frame).
    pub(crate) fn send_elsewhere_work(&mut self) {
        let Some(work) = self.session.take_elsewhere_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Finding, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// From now on, a message saved on its own has its copy built on the writing lane, where
    /// there is one (a message with tens of megabytes attached took the window a frame and more).
    pub fn defer_draft_building(&mut self) {
        let on = self.services.has_background();
        self.session.defer_draft_building(on);
    }

    /// The drafts' copies waiting go to the writing lane, or are built here when no lane takes
    /// them (filed at the next frame).
    pub(crate) fn send_draft_work(&mut self) {
        let Some(work) = self.session.take_draft_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Writing, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// From now on, a mail merge's messages are made on a lane of their own, where there is one:
    /// hundreds of them, with their files, take seconds. Those of a merge cut short as Quatrelle
    /// stopped are cleared away first: none of them went.
    pub fn defer_merges(&mut self) {
        self.session.drop_unfinished_merges();
        let on = self.services.has_background();
        self.session.defer_merges(on);
    }

    /// The mail merges' work waiting goes to its lane, or is done here when no lane takes it.
    pub(crate) fn send_merge_work(&mut self) {
        let Some(work) = self.session.take_merge_work() else { return };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Merging, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }

    /// The files attached are read for search on a lane of their own while nobody is at the window,
    /// and never here.
    pub(crate) fn send_files_work(&mut self) {
        let Some(work) = self.session.take_files_work(self.ui.quiet) else { return };
        let cancelled = work.cancelled();
        let run = Box::new(move || work.run());
        if self.services.background(Lane::Inside, Work { run, cancelled, first: false }).is_err() {
            self.session.no_files_lane();
        }
    }

    /// What the files' lane found joins the search in the next frame, drawn at once; and while the
    /// lane is expected back, the window looks again soon. What was read before someone came back
    /// waited for the pointer to move, or for fifteen seconds.
    pub(crate) fn files_answered(&mut self, ctx: &egui::Context) {
        if self.session.search_pending && self.session.compacting_in_place().is_none() {
            ctx.request_repaint();
        } else if self.session.files_awaited() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// The rows drawn whose files may be what answers the search: looked at a few a frame.
    pub(crate) fn find_excerpts(&mut self, ctx: &egui::Context) {
        let wanted = std::mem::take(&mut self.ui.want_excerpts);
        if !wanted.is_empty() && self.session.compacting_in_place().is_none() {
            self.session.find_excerpts(&wanted);
            // Drawn in the next frame, which asks for the rest.
            ctx.request_repaint();
        }
    }

    /// The search's work waiting goes to the search lane, or is done here when no lane takes it.
    /// With none, the texts an earlier version indexed otherwise are read again there; never here.
    pub(crate) fn send_index_work(&mut self) {
        let Some(work) = self.session.take_index_work() else {
            if let Some(work) = self.session.take_reread_work() {
                let run = Box::new(move || work.run());
                let _ = self.services.background(Lane::Searching, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false });
            }
            return;
        };
        let run = Box::new(move || work.run());
        if let Err(work) = self.services.background(Lane::Searching, Work { run, cancelled: Arc::new(AtomicBool::new(false)), first: false }) {
            (work.run)();
        }
    }
}
