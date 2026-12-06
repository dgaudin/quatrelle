// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A follow-up chosen while writing, kept with the message's draft (adapted from upstream
//! d2f0df6, issue #297), as Outlook keeps the flag on the draft: saved in Drafts and opened
//! again, the message still goes with it.
//!
//! It's kept in Quatrelle's own data ([`DRAFT_FOLLOW_UPS`]) under the Message-ID the draft's
//! copies share, never in the message: a header written in a draft would go to the recipients
//! with it.

use quatrelle_model::organize::sent_follow_up::{DRAFT_FOLLOW_UPS, DraftFollowUp, FOLLOW_UPS_FILE_MAX, SentFollowUp, WATCHES_MAX, sound_drafts};
use quatrelle_model::thread::norm_id;

use super::*;

impl Session {
    /// The drafts' follow-ups, as the session opens ([`Session::load_follow_ups`]). One that
    /// can't be read: a draft opened again goes without its follow-up, and the file is kept.
    pub(super) fn load_draft_follow_ups(&mut self, store: &Store) {
        match store.load_doc_within::<Vec<DraftFollowUp>>(DRAFT_FOLLOW_UPS, FOLLOW_UPS_FILE_MAX) {
            Ok(d) => self.draft_follow_ups = sound_drafts(d),
            Err(e) => {
                log::warn!("the drafts' follow-ups couldn't be read: {e}");
                self.docs_unread.insert(DRAFT_FOLLOW_UPS);
            }
        }
    }

    /// `c` is kept as a draft with Message-ID `mid`: its follow-up is kept with it (none: the one
    /// it had goes).
    pub(crate) fn keep_draft_follow_up(&mut self, c: &Compose, mid: &str) {
        let (was, now) = (norm_id(&c.saved_id), norm_id(mid));
        let before = self.draft_follow_ups.clone();
        self.draft_follow_ups.retain(|d| d.message_id != was && d.message_id != now);
        if let Some(follow_up) = c.follow_up {
            let kept = DraftFollowUp { message_id: now, follow_up };
            if kept.sound() {
                if self.draft_follow_ups.len() >= WATCHES_MAX {
                    self.draft_follow_ups.remove(0);
                }
                self.draft_follow_ups.push(kept);
            }
        }
        if self.draft_follow_ups != before {
            self.save_draft_follow_ups();
        }
    }

    /// The follow-up kept with the draft with Message-ID `id`, if it has one.
    pub(crate) fn draft_follow_up(&self, id: &str) -> Option<SentFollowUp> {
        let id = norm_id(id);
        self.draft_follow_ups.iter().find(|d| !id.is_empty() && d.message_id == id).map(|d| d.follow_up)
    }

    /// The draft with Message-ID `id` was sent or discarded: its follow-up went with it.
    pub(crate) fn forget_draft_follow_up(&mut self, id: &str) {
        let id = norm_id(id);
        if id.is_empty() {
            return;
        }
        let before = self.draft_follow_ups.len();
        self.draft_follow_ups.retain(|d| d.message_id != id);
        if self.draft_follow_ups.len() != before {
            self.save_draft_follow_ups();
        }
    }

    fn save_draft_follow_ups(&self) {
        // What couldn't be read isn't written over.
        if self.docs_unread.contains(DRAFT_FOLLOW_UPS) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(DRAFT_FOLLOW_UPS, &self.draft_follow_ups)
        {
            log::warn!("{DRAFT_FOLLOW_UPS}: {e}");
        }
    }
}
