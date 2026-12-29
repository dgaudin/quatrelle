// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether Webex's chat runs. It does once it is switched on (File › Options › Webex) and a sign-in was
//! given its permissions; the meetings' sign-in is the same, and never depends on it. Switched off,
//! nothing of it is asked for, nor its permissions at the next sign-in.
//!
//! The copy is one person's: signed out, or in as someone else, theirs is deleted with what waited to be
//! sent. A sign-in lost any other way (its token refused) keeps it: the worker goes on, says so, and the
//! list stays there to be read.

use quatrelle_model::pim::teams::one_line;
use quatrelle_model::pim::webex::WebexChatSettings;
use quatrelle_model::valid_oauth_client_id;

use super::*;

const OFF: &str = "switch Webex messaging on in File › Options › Webex first";
const NOT_ALLOWED: &str = "allow Webex messaging in File › Options › Webex first";
const NOT_OFFERED: &str = "this version has no Webex messaging";
/// The web app has no thread to ask Webex with, nor a browser of its own to sign in: settings brought there
/// from a computer start nothing.
const NOT_IN_A_BROWSER: &str = "Webex messaging isn't in the web app";

impl Session {
    /// Why Webex's chat can't be used now, for a command to say.
    pub fn webex_unavailable(&self) -> Option<&'static str> {
        match &self.prefs.webex_chat {
            _ if cfg!(target_arch = "wasm32") && !self.sample_webex() => Some(NOT_IN_A_BROWSER),
            c if !c.on => Some(if webex::WRITTEN { OFF } else { NOT_OFFERED }),
            c if !(c.allowed && c.me.usable()) => Some(NOT_ALLOWED),
            _ => None,
        }
    }

    /// Webex's chat at start, and once the settings kept are read (the session opened before they came): the
    /// worker goes on with the sign-in kept. Off, its module isn't shown.
    pub fn webex_start(&mut self) {
        self.sample_webex_on();
        self.webex_reconcile();
    }

    /// The worker runs as the settings say it should: started, started again for another integration,
    /// or stopped (its copy kept). Nothing when it already does.
    pub(crate) fn webex_reconcile(&mut self) {
        let client_id = self.prefs.webex_client_id.clone();
        let wanted = (self.webex_unavailable().is_none() && valid_oauth_client_id(&client_id)).then(|| (client_id, self.prefs.webex_chat.me.clone()));
        if self.webex_chats.running != wanted {
            match (self.webex_chats.running.take(), wanted) {
                (Some((_, before)), None) => self.webex_stop(before, false),
                (before, Some((client_id, me))) => {
                    if let Some((_, before)) = before.filter(|(_, before)| !before.same(&me)) {
                        self.webex_stop(before, false);
                    }
                    let run = self.fresh_id();
                    let c = &mut self.webex_chats;
                    (c.run, c.running) = (run, Some((client_id.clone(), me.clone())));
                    // The images the one before was asked for are nobody's now: the window asks again.
                    c.previews = Default::default();
                    if c.first_run == 0 {
                        c.first_run = run;
                    }
                    self.push_job(Job::WebexChat { job: webex::Job::Start { run, client_id, me } });
                    // One that takes over from a worker that ended knows nothing of the space open.
                    if self.webex_chats.open.is_some() {
                        self.webex_tell_open();
                    }
                    if !self.webex_chats.reading.rows_shown.is_empty() {
                        self.webex_tell_rows();
                    }
                }
                (None, None) => {}
            }
        }
        self.webex_fallback();
    }

    /// The worker ends, the copy kept for `me` deleted when `forget`; nothing of it stays in memory but
    /// which spaces the list shows, and, when nobody said that the chat was to be off (its permissions, or
    /// the integration, are gone), the messages the worker never took: they are nowhere else. That is said,
    /// so that they can still be saved.
    fn webex_stop(&mut self, me: WebexMe, forget: bool) {
        self.prefs.webex_chat.waiting = if forget { 0 } else { self.webex_in_copy() };
        let held = if forget || !self.prefs.webex_chat.on { writing::Writing::default() } else { self.webex_chats.writing.taken_by_nobody() };
        let lost = held.handed().count();
        self.webex_chats =
            WebexChats { filter: self.webex_chats.filter, background: self.webex_chats.background, writing: held, ..WebexChats::default() };
        self.webex_chats.outgoing_changed();
        self.push_job(Job::WebexChat { job: webex::Job::Stop { me, forget } });
        match lost {
            0 => {}
            1 => self.notice_with(
                "Webex messaging is no longer allowed: 1 message not sent is held in memory only. Allow it again before closing Quatrelle, or it will be lost",
                &[],
                true,
            ),
            n => self.notice_with(
                "Webex messaging is no longer allowed: {n} messages not sent are held in memory only. Allow it again before closing Quatrelle, or they will be lost",
                &[("n", &n.to_string())],
                true,
            ),
        }
    }

    /// How many messages wait to be sent: as the worker says, or, until it does, as it was when it
    /// stopped; and those in memory alone. What deleting the copy would lose.
    pub fn webex_unsent(&self) -> u32 {
        let c = &self.webex_chats;
        if c.reading.told_outbox {
            return c.unsent;
        }
        let not_kept = u32::try_from(self.webex_not_taken()).unwrap_or(u32::MAX);
        c.unsent.max(self.prefs.webex_chat.waiting.saturating_add(not_kept))
    }

    /// How many of them the copy has, which it keeps while the chat is off: the others are in memory alone
    /// ([`Session::webex_not_taken`]).
    pub fn webex_in_copy(&self) -> u32 {
        self.webex_unsent().saturating_sub(u32::try_from(self.webex_not_taken()).unwrap_or(u32::MAX))
    }

    /// The Webex module left for Mail while its chat can't be used.
    pub(crate) fn webex_fallback(&mut self) {
        if self.module == Module::Webex && self.webex_unavailable().is_some() {
            self.module = Module::Mail;
        }
    }

    /// `webex.chat`: the chat switched on or off; off, its copy is deleted too when `delete_copy`. Its
    /// permissions stay given: switched on again, it goes on.
    pub(crate) fn webex_switch(&mut self, on: bool, delete_copy: bool) -> Result<(), CmdError> {
        if on && !webex::WRITTEN {
            return Err(CmdError::Disabled(NOT_OFFERED.into()));
        }
        self.prefs.webex_chat.on = on;
        if !on && delete_copy && self.prefs.webex_chat.me.usable() {
            let me = self.prefs.webex_chat.me.clone();
            self.webex_stop(me, true);
        }
        self.webex_reconcile();
        if !on {
            // Those held since its permissions were lost: the question said that they go.
            self.webex_chats.writing = writing::Writing::default();
            self.webex_chats.outgoing_changed();
        }
        Ok(())
    }

    /// Someone signed in to Webex, at `address` when it is known; `me`: with the chat's permissions. The
    /// copy of anyone else is deleted.
    pub(in crate::session) fn webex_chat_signed_in(&mut self, address: Option<&str>, me: Option<WebexMe>) {
        let before = self.prefs.webex_chat.me.clone();
        let someone_else = match &me {
            Some(me) => !before.same(me),
            None => address.is_some_and(|a| !a.eq_ignore_ascii_case(&before.address)),
        };
        if before.usable() && someone_else {
            let lost = self.webex_unsent();
            let (n, whose) = (lost.to_string(), one_line(&before.address));
            self.webex_stop(before, true);
            self.prefs.webex_chat.me = WebexMe::default();
            if lost > 0 {
                // Who would be picked in the browser couldn't be known: it is said as soon as it is.
                let named = [("n", n.as_str()), ("address", whose.as_str())];
                if lost == 1 {
                    self.notice_with("Someone else signed in to Webex: 1 message {address} hadn't sent yet is deleted", &named[1..], true);
                } else {
                    self.notice_with("Someone else signed in to Webex: {n} messages {address} hadn't sent yet are deleted", &named, true);
                }
            }
        }
        self.prefs.webex_chat.allowed = me.is_some();
        if let Some(me) = me {
            self.prefs.webex_chat.me = me;
            // Told again even when nothing else changed: a worker waiting on the sign-in goes on now.
            self.webex_chats.running = None;
        }
        self.webex_reconcile();
    }

    /// Signed out of Webex: the copy goes, with what waited to be sent.
    pub(crate) fn webex_chat_signed_out(&mut self) {
        let WebexChatSettings { on, noted, me, .. } = std::mem::take(&mut self.prefs.webex_chat);
        self.prefs.webex_chat = WebexChatSettings { on, noted, ..WebexChatSettings::default() };
        if me.usable() {
            self.webex_stop(me, true);
        }
        self.webex_fallback();
    }
}
