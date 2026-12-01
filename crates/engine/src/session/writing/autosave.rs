// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: each message being written saved in Drafts on its own every few minutes while
//! it changes (issue #327), as Outlook saves items not sent yet, so a computer that loses its
//! power, or Quatrelle ended hard, loses a few minutes of it at most. Quietly: the message says
//! when it was saved, beside Save draft, and a save is said only when it couldn't keep it.

use quatrelle_model::thread::norm_id;

use super::*;

/// The most minutes between saves, as Outlook's setting goes (1 to 99).
pub const SAVE_DRAFTS_MAX: u32 = 99;

/// What saving a message on its own keeps between looks at it: the session's bookkeeping, not
/// the message, so two messages alike are alike whatever it says (a message checked to have
/// stayed as it was had been looked at meanwhile).
#[derive(Clone, Debug, Default)]
pub struct AutoSave {
    /// When it's next looked at (Unix seconds, the session's clock): saved then if it changed
    /// since it was last saved.
    pub(crate) at: Option<i64>,
    /// What it held as it was last saved ([`Compose::fingerprint`]): saved again only once it
    /// changed since.
    pub(crate) saved_fp: Option<u64>,
    /// A save of its own couldn't keep it, and that was said: said once, until a save keeps it.
    pub(crate) failed: bool,
}

impl PartialEq for AutoSave {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for AutoSave {}

impl Session {
    /// Each message being written that changed since it was last saved, saved as a draft once
    /// its time comes: every `prefs.save_drafts_minutes` (3 unless set; 0: never), counted from
    /// when it was first looked at, then from each look. Not one being sent; nor one whose save
    /// is still on its way (two saves of it at once could make two drafts: the next look saves
    /// what changed since); nor one of no account (kept as Quatrelle closes). Called each frame
    /// ([`Session::tick`]), cheap when none is due: the clock is the session's, set by the app,
    /// so the browser's build reads none of its own.
    pub(crate) fn save_drafts_due(&mut self) {
        let every = i64::from(self.prefs.save_drafts_minutes.min(SAVE_DRAFTS_MAX)) * 60;
        // Off: turned on again, each is counted from then.
        if every == 0 {
            for c in self.all_composes_mut() {
                c.autosave.at = None;
            }
            return;
        }
        let now = self.clock.now;
        let next = now.saturating_add(every);
        // Due, or never looked at, or set further than the setting now says (the clock put back,
        // the setting shortened): those are counted from now.
        let due: Vec<(u64, bool)> = self
            .all_composes()
            .filter(|c| c.autosave.at.is_none_or(|at| at <= now || at > next))
            .map(|c| (c.id, c.autosave.at.is_some_and(|at| at <= now)))
            .collect();
        if due.is_empty() {
            return;
        }
        for (id, is_due) in due {
            if let Some(c) = self.compose_mut(id) {
                c.autosave.at = Some(next);
            }
            if is_due {
                self.save_compose_if_changed(id);
            }
        }
    }

    /// The message being written `id`, when its time is come and it changed since its last save:
    /// saved as a draft on its own, quietly (#327).
    fn save_compose_if_changed(&mut self, id: u64) {
        let Some(c) = self.compose_by_id(id) else { return };
        if c.sending || self.account(&c.account).is_none() || !self.written(&c) || c.untouched() {
            return;
        }
        if c.autosave.saved_fp == Some(c.fingerprint()) {
            return;
        }
        if self.draft_save_in_flight(&c) {
            return;
        }
        // A save that couldn't keep it is said once, inside ([`Session::save_compose_draft`]).
        let _ = self.save_compose_draft(id, true);
    }

    /// A save of `c`'s draft is still queued for the network layer: two saves of it at once
    /// could make two drafts, so the next look saves what changed since.
    fn draft_save_in_flight(&self, c: &Compose) -> bool {
        if c.saved_id.is_empty() {
            return false;
        }
        let needle = format!("Message-ID: <{}>", norm_id(&c.saved_id));
        self.jobs.iter().any(|j| match j {
            Job::SaveDraft { account, raw, .. } | Job::KeepDraft { account, raw, .. } => {
                *account == c.account && String::from_utf8_lossy(raw).contains(&needle)
            }
            _ => false,
        })
    }

    /// `account`'s `folder` read again ([`Event::FolderChanged`]): in its Drafts, the copies of
    /// the messages being written whose saves are done are found in its list again.
    pub(crate) fn drafts_listed(&mut self, account: &str, folder: &str) {
        if !self.account(account).and_then(|a| a.folder(FolderRole::Drafts)).is_some_and(|f| f.path == folder) {
            return;
        }
        for c in self.all_composes_mut().filter(|c| c.account == account) {
            c.unlisted = false;
        }
    }
}
