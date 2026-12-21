// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The window, frame by frame: closing it, asked about first when something would be lost, and
//! held when a draft kept as it closes comes back unsaved.

use crate::*;

impl MailApp {
    /// Closing with messages being written, online-only accounts' unsent mail or changes held in
    /// memory, or an update waiting: ask first. Decided in [`MailApp::logic`], which eframe runs
    /// with the window minimized too, and closes the window after unless it cancels (craft-libs'
    /// quit crate found this: a close from the taskbar lost the messages being written).
    pub(super) fn decide_close(&mut self, ctx: &egui::Context) {
        self.forget_cancelled_close();
        // Closed while Compact Now had a data file to itself: done now, it closes (as any close,
        // with its questions).
        if self.ui.close_after_compact && self.session.compacting_in_place().is_none() {
            self.ui.close_after_compact = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // Closing with online-only accounts' unsent mail or changes held in memory: ask first.
        if self.ui.close_now {
            self.ui.close_now = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) && self.session.compacting_in_place().is_some() {
            // Compact Now has the data file to itself, and redb's compaction can't be stopped part
            // way without the whole file gone through at the next start (72 s for a 45 GB one): the
            // window closes once it's done, which its veil says.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ui.close_after_compact = true;
        } else if ctx.input(|i| i.viewport().close_requested()) && self.keeps_running() {
            // The window goes, Quatrelle stays: its icon in the notification area brings it back.
            // Nothing is lost, so nothing is asked.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.ui.put_away = true;
        } else if ctx.input(|i| i.viewport().close_requested()) && self.draft_back_at_close() {
            // A draft kept as Quatrelle closes came back unsaved (its encryption failed, the disk
            // refused it): it's open again, and the window stays for it.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            // Messages being written: kept as drafts if wanted, as Outlook asks; never lost.
            let written = self.session.all_composes().filter(|c| self.session.written(c) && !c.sending).count();
            let (unsent, changes) = self.session.lost_on_close();
            // Messages still on their way: not in the Outbox yet, so closing now would lose them.
            let sending = self.session.still_sending();
            let asked = if self.ui.closing_anyway {
                false
            } else if written > 0 {
                self.ui.dialog = Some(Dialog::SaveOnClose(written));
                self.ui.dialog_for = None;
                true
            } else if unsent + changes + sending > 0 {
                self.ui.dialog = Some(Dialog::LostOnClose { unsent, changes, sending });
                true
            } else if self.ask_about_update() {
                // An update about to be installed, or still downloading: said first.
                self.ask_update_on_close();
                true
            } else {
                false
            };
            if asked {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ui.close_asked = true;
                // Closed from the taskbar or the Dock while minimized, or from the icon in the
                // notification area while the window is put away there: it comes back to ask.
                if self.ui.put_away || ctx.input(|i| i.viewport().minimized == Some(true)) {
                    self.bring_forward(ctx);
                }
            } else if self.ui.restart_wanted {
                // Restart now, and nothing stopped the close: the new version opens once installed.
                self.services.restart_to_update();
            }
        }
    }

    /// A close confirmed (Save, Don't save, Close anyway) after which a draft came back unsaved
    /// ([`quatrelle_engine::Session::drafts_returned`]): a draft to be encrypted whose encryption
    /// failed as it was kept (a smart card taken out), or one the disk refused. It opened again,
    /// so the close stops, once; the next close asks again.
    fn draft_back_at_close(&mut self) -> bool {
        let back = self.ui.closing_anyway && self.ui.returned_at_close.is_some_and(|n| n != self.session.drafts_returned);
        if back {
            self.ui.closing_anyway = false;
            self.ui.close_asked = false;
            self.ui.returned_at_close = None;
        }
        back
    }
}
