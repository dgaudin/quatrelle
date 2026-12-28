// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The window, frame by frame: closing it, asked about first when something would be lost, and
//! held when a draft kept as it closes comes back unsaved.

use quatrelle_engine::model::pim::teams::one_line;

use crate::conversations::writing::looking;
use crate::conversations::writing::voice::{Stage, engine};
use crate::dialogs::VoicesLost;
use crate::*;

/// How many conversations are named in the question, and the longest a name is there.
const ROOMS_NAMED: usize = 3;
const ROOM_NAME: usize = 40;

impl MailApp {
    /// Closing with messages being written, online-only accounts' unsent mail or changes held in
    /// memory, or an update waiting: ask first. Decided in [`MailApp::logic`], which eframe runs
    /// with the window minimized too, and closes the window after unless it cancels (craft-libs'
    /// quit crate found this: a close from the taskbar lost the messages being written).
    pub(super) fn decide_close(&mut self, ctx: &egui::Context) {
        self.forget_cancelled_close();
        self.go_on_once_sent();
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
            // Closed already (its close button, as the last answer came): nothing calls it off.
            if ctx.input(|i| i.viewport().close_requested()) {
                Self::windows_go(ctx);
            }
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
            // Messages kept back for their Send to be undone go now, before anything is asked. (A
            // close nobody is asked about leaves them in Drafts, which the next start says.)
            if !self.ui.closing_anyway && self.session.send_held_now() > 0 {
                self.ui.held_went = true;
            }
            // Messages being written: kept as drafts if wanted, as Outlook asks; never lost.
            let written = self.being_written();
            let asked = if self.ui.closing_anyway {
                false
            } else if written > 0 {
                self.ui.dialog = Some(Dialog::SaveOnClose(written));
                self.ui.dialog_for = None;
                true
            } else if self.ask_about_lost(false) {
                true
            } else if self.ask_about_update() {
                // An update about to be installed, or still downloading: said first.
                self.ask_update_on_close();
                true
            } else {
                // Deleted Items emptied as Quatrelle quits, once it's said what goes: last, so
                // nothing asked after it can call the close off.
                self.ask_about_deleted()
            };
            if asked {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ui.close_asked = true;
                // Closed from the taskbar or the Dock while minimized, or from the icon in the
                // notification area while the window is put away there: it comes back to ask.
                if self.ui.put_away || ctx.input(|i| i.viewport().minimized == Some(true)) {
                    self.bring_forward(ctx);
                }
            } else {
                if self.ui.restart_wanted {
                    // Restart now, and nothing stopped the close: the new version opens once installed.
                    self.services.restart_to_update();
                }
                Self::windows_go(ctx);
            }
        }
    }

    /// How many messages are being written, with something in them.
    fn being_written(&self) -> usize {
        self.session.all_composes().filter(|c| self.session.written(c) && !c.sending).count()
    }

    /// The messages kept back that went as the window was asked to close ([`UiState::held_went`])
    /// have gone, or came back: the question that waited for them goes, and the close with it,
    /// after what's left to ask.
    fn go_on_once_sent(&mut self) {
        if !self.ui.held_went || self.session.still_sending() > 0 || !matches!(self.ui.dialog, Some(Dialog::LostOnClose { .. })) {
            return;
        }
        self.ui.held_went = false;
        self.ui.dialog = None;
        let written = self.being_written();
        if written > 0 {
            self.ui.dialog = Some(Dialog::SaveOnClose(written));
        } else if !self.ask_about_lost(false) {
            self.act(Action::CloseAnyway);
        }
    }

    /// The close is certain: every window goes now. What was asked last is still to be written, a
    /// document sent to the printer, and until then a window left there doesn't answer (the desktop
    /// offers to end Quatrelle in the middle of it).
    fn windows_go(ctx: &egui::Context) {
        let mut windows: Vec<egui::ViewportId> = ctx.input(|i| i.raw.viewports.keys().copied().collect());
        if !windows.contains(&egui::ViewportId::ROOT) {
            windows.push(egui::ViewportId::ROOT);
        }
        for id in windows {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(false));
        }
    }

    /// Asks about what closing would lose, if it would lose anything (of the voice messages, if only
    /// they matter: `voices_only`); whether it asked.
    pub(crate) fn ask_about_lost(&mut self, voices_only: bool) -> bool {
        let (unsent, changes) = self.session.lost_on_close();
        // Messages still on their way: not in the Outbox yet, so closing now would lose them.
        let sending = self.session.still_sending();
        let voices = self.voices_lost();
        if !voices.any() && (voices_only || unsent + changes + sending == 0) {
            return false;
        }
        self.ui.voices_told = voices.any();
        self.ui.sends_told = sending > 0;
        self.ui.dialog = Some(Dialog::LostOnClose { unsent, changes, sending, voices });
        self.ui.dialog_for = None;
        self.ui.close_asked = true;
        true
    }

    /// Asks what's left to ask once the messages being written are seen to, but for Deleted Items:
    /// no draft keeps a voice message, so what closing would lose of them is said; then what
    /// becomes of an update (Cancel at either leaves the next close asking everything again).
    /// Whether it asked: its answer comes back to [`Action::CloseAnyway`].
    pub(crate) fn ask_before_closing(&mut self) -> bool {
        if !self.ui.voices_told && self.ask_about_lost(true) {
            return true;
        }
        // Those that went as it closed, while the messages being written were asked about.
        if self.ui.held_went && !self.ui.sends_told && self.session.still_sending() > 0 && self.ask_about_lost(false) {
            return true;
        }
        let asked = self.ask_about_update();
        if asked {
            self.ask_update_on_close();
        }
        asked
    }

    /// Everything asked is answered: Quatrelle closes, an update put off kept for later.
    pub(crate) fn close_for_good(&mut self) {
        if self.ui.update_put_off {
            self.services.keep_update_for_later();
        }
        self.ui.closing_anyway = true;
        self.ui.close_now = true;
    }

    /// Asks whether to delete for good what Deleted Items holds, when quitting is to offer it (File ›
    /// Options › General) and it holds something; once for a close, after every other question. Whether it asked. A close
    /// nobody is asked about (the system ending the session, a graphics device lost) deletes
    /// nothing.
    pub(crate) fn ask_about_deleted(&mut self) -> bool {
        if !self.session.prefs.defaults.empty_deleted || self.ui.deleted_answered {
            return false;
        }
        let what = self.session.deleted_items();
        if what.is_empty() {
            return false;
        }
        self.ui.dialog = Some(Dialog::EmptyOnClose(what));
        self.ui.dialog_for = None;
        self.ui.close_asked = true;
        true
    }

    /// The answer: what was said is deleted for good, and nothing else. It's in each account's queue
    /// of changes before Quatrelle goes; no server is waited for.
    pub(crate) fn empty_on_close(&mut self, what: &[quatrelle_engine::DeletedItems]) {
        self.ui.deleted_answered = true;
        if !what.is_empty() {
            let n = self.session.empty_deleted(what);
            log::info!("closing: {n} messages of Deleted Items deleted for good, as asked");
            self.flush_jobs();
        }
    }

    /// The voice messages closing would lose: those on their way, and those recorded and not sent,
    /// the one under way too (the microphone closes with the window). They are deleted as Quatrelle
    /// closes: nothing would show them any more. With them, what else of a conversation's is on its
    /// way: files (or their message, held until they were looked at), and
    /// messages to be sent later.
    fn voices_lost(&self) -> VoicesLost {
        let now = &self.ui.conversations.sound;
        let taking = now.taking.iter().filter(|t| t.ms > 0).map(|t| t.chat.as_str());
        let kept: Vec<&str> = now.kept.iter().filter(|k| k.stage != Stage::Sending).map(|k| k.chat.as_str()).chain(taking).collect();
        let chats = &self.session.talk_chats;
        let mut names: Vec<String> = Vec::new();
        for chat in &kept {
            let name = chats.row(chat).map(|r| one_line(&r.name)).filter(|n| !n.is_empty());
            let name = name.map_or_else(|| tl!("Conversation").to_string(), |n| widgets::shorten(&n, ROOM_NAME));
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if names.len() > ROOMS_NAMED {
            names.truncate(ROOMS_NAMED);
            names.push("…".into());
        }
        VoicesLost {
            sending: engine::voices_sending(&self.session),
            kept: kept.len(),
            rooms: names.join(", "),
            files: self.session.talk_parcels_sending() + looking::unsent(&self.ui.conversations),
            laters: self.session.talk_laters_writing(),
            not_kept: self.session.webex_not_taken(),
        }
    }

    /// A close confirmed (Save, Don't save, Close anyway) after which a draft came back unsaved
    /// ([`quatrelle_engine::Session::drafts_returned`]): a draft to be encrypted whose encryption
    /// failed as it was kept (a smart card taken out), or one the disk refused. It opened again,
    /// so the close stops, once, as if cancelled ([`MailApp::forget_cancelled_close`]); the next
    /// close asks again. Looked at before anything is done for the close, too: it isn't certain
    /// until then.
    pub(crate) fn draft_back_at_close(&mut self) -> bool {
        let back = self.ui.returned_at_close.is_some_and(|n| n != self.session.drafts_returned);
        if back {
            self.ui.closing_anyway = false;
            self.ui.close_asked = true;
            self.ui.returned_at_close = None;
            if self.ui.dialog.as_ref().is_some_and(Dialog::about_closing) {
                self.ui.dialog = None;
            }
        }
        back
    }
}
