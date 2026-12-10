// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An appointment window's Talk meeting: asked for (one at a time), taken in when Nextcloud
//! answers or the refusal said; deleted when the window leaves it unsaved, or Quatrelle closes
//! with the window open; and the meeting the saved appointment no longer holds deleted once it's
//! saved without it. What each of these does to the form is in `pim_dialogs/event/talk.rs`.

use crate::pim_dialogs::EventForm;
use crate::pim_dialogs::talk::{error_text, has_talk, leaving, saved_without, take_meeting};
use crate::pim_dialogs::teams_meeting::has_webex;
use crate::*;

impl MailApp {
    /// Window `w` asks for a meeting: it waits for the answer, its server's account kept, or says
    /// why the engine refused. A window gone, already waiting for one or holding one, or holding a
    /// Teams or Webex meeting or waiting for one (whatever asked first in the frame), asks nothing.
    pub(in crate::app) fn for_talk(&mut self, w: u64, p: Value) {
        let free = |f: &EventForm| {
            f.talk.wait.is_none() && f.webex_wait.is_none() && f.teams_wait.is_none() && !has_talk(f) && !f.has_teams_meeting() && !has_webex(f)
        };
        let Some((_, f)) = self.ui.event_windows.iter_mut().find(|(x, f)| *x == w && free(f)) else { return };
        match self.session.run("talk.createMeeting", &p) {
            Ok(v) => {
                f.talk.wait = v.get("ask").and_then(Value::as_u64);
                f.talk.account = f.talk.wait.and_then(|ask| self.session.talk.asks.get(&ask)).map(|a| a.account.clone());
            }
            Err(e) => {
                let said = e.to_string();
                let said = said.trim_start_matches("bad parameters: ").trim_start_matches("not available: ");
                f.error = Some(crate::i18n::error(said));
            }
        }
    }

    /// Each window's answer from Talk, once it's in: the meeting put in the appointment, with the
    /// account whose server made it, or why not said there. One the window made before and didn't
    /// save, which the new one replaces, is deleted: nothing would hold it any more.
    pub(in crate::app) fn talk_answers(&mut self) {
        let mut replaced = Vec::new();
        for (_, f) in &mut self.ui.event_windows {
            let Some((account, answer)) = f.talk.wait.and_then(|ask| self.session.talk_take_answer(ask)) else { continue };
            f.talk.wait = None;
            match answer {
                Ok(m) => {
                    replaced.extend(leaving(f).filter(|_| f.talk.link.as_deref() != Some(m.link.as_str())));
                    f.talk.account = Some(account);
                    take_meeting(f, &m);
                }
                Err(e) => f.error = Some(error_text(&e)),
            }
        }
        for p in replaced {
            self.run("talk.deleteMeeting", p);
        }
    }

    /// Window `w` is going without saving: nothing stays on Nextcloud for it. The saved
    /// appointment's meeting stays as the appointment does.
    pub(in crate::app) fn talk_left(&mut self, w: u64) {
        let left = self.ui.event_windows.iter().find(|(x, _)| *x == w).and_then(|(_, f)| leaving(f));
        if let Some(p) = left {
            self.run("talk.deleteMeeting", p);
        }
    }

    /// Window `w`'s appointment was saved with params `p`: the meeting it no longer holds (the
    /// saved one's taken out, or one made here and erased) is deleted. The engine never deletes it
    /// by itself on a save.
    pub(in crate::app) fn talk_saved(&mut self, w: u64, p: &Value) {
        let gone = self.ui.event_windows.iter().find(|(x, _)| *x == w).map(|(_, f)| saved_without(f, &self.session, p)).unwrap_or_default();
        for p in gone {
            self.run("talk.deleteMeeting", p);
        }
    }

    /// Quatrelle is closing: what the open windows leave unsaved goes from Nextcloud, each window
    /// once (`session.talk.closing`). The windows are read, not taken: [`Self::webex_closing`]
    /// takes them after, which is why this is asked first. `true` while a delete is on its way, or
    /// a creation given up may bring a meeting to delete, for the caller to ask again shortly. With
    /// nothing on its way, `false` at once: closing waits for nothing, and a delete Nextcloud can't
    /// take (signed out) has nothing to wait for.
    pub fn talk_closing(&mut self) -> bool {
        if !self.session.talk.closing {
            self.session.talk.closing = true;
            let left: Vec<Value> = self.ui.event_windows.iter().filter_map(|(_, f)| leaving(f)).collect();
            for p in left {
                // Refused, it leaves nothing to wait for.
                let _ = self.session.run("talk.deleteMeeting", &p);
            }
        }
        if !self.session.talk_deleting() {
            return false;
        }
        // In this order: an answer may bring one more meeting to delete.
        self.pump();
        self.flush_jobs();
        self.session.talk_deleting()
    }
}
