// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether Webex's chat runs. It does once it is switched on (File › Options › Webex) and a sign-in was
//! given its permissions; the meetings' sign-in is the same, and never depends on it. Switched off,
//! nothing of it is asked for, nor its permissions at the next sign-in.
//!
//! The copy is one person's: signed out, or in as someone else, theirs is deleted with what waited to be
//! sent. A sign-in lost any other way (its token refused) keeps it: the worker goes on, says so, and the
//! list stays there to be read.

use quatrelle_model::pim::webex::WebexChatSettings;
use quatrelle_model::valid_oauth_client_id;

use super::*;

const OFF: &str = "switch Webex messaging on in File › Options › Webex first";
const NOT_ALLOWED: &str = "allow Webex messaging in File › Options › Webex first";

/// Whether the chat may be switched on: it is all written, or this is a test of the part that is.
fn written() -> bool {
    webex::WRITTEN || cfg!(test)
}

impl Session {
    /// Why Webex's chat can't be used now, for a command to say.
    pub fn webex_unavailable(&self) -> Option<&'static str> {
        match &self.prefs.webex_chat {
            c if !c.on => Some(if written() { OFF } else { webex::NOT_YET }),
            c if !(c.allowed && c.me.usable()) => Some(NOT_ALLOWED),
            _ => None,
        }
    }

    /// Webex's chat at start: the worker goes on with the sign-in kept. Off, its module isn't shown.
    pub(crate) fn webex_start(&mut self) {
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
                    (self.webex_chats.run, self.webex_chats.running) = (run, Some((client_id.clone(), me.clone())));
                    self.push_job(Job::WebexChat { job: webex::Job::Start { run, client_id, me } });
                    // One that takes over from a worker that ended knows nothing of the space open.
                    if self.webex_chats.open.is_some() {
                        self.webex_tell_open();
                    }
                }
                (None, None) => {}
            }
        }
        self.webex_fallback();
    }

    /// The worker ends, the copy kept for `me` deleted when `forget`; nothing of it stays in memory but
    /// which spaces the list shows.
    fn webex_stop(&mut self, me: WebexMe, forget: bool) {
        self.webex_chats = WebexChats { filter: self.webex_chats.filter, background: self.webex_chats.background, ..WebexChats::default() };
        self.push_job(Job::WebexChat { job: webex::Job::Stop { me, forget } });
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
        if on && !written() {
            return Err(not_yet());
        }
        self.prefs.webex_chat.on = on;
        if !on && delete_copy && self.prefs.webex_chat.me.usable() {
            let me = self.prefs.webex_chat.me.clone();
            self.webex_stop(me, true);
        }
        self.webex_reconcile();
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
            self.webex_stop(before, true);
            self.prefs.webex_chat.me = WebexMe::default();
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
