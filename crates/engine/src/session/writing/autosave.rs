// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: each message being written saved in Drafts on its own every few minutes while
//! it changes (issue #327), as Outlook saves items not sent yet, so a computer that loses its
//! power, or Quatrelle ended hard, loses a few minutes of it at most. Quietly: the message says
//! when it was saved, beside Save draft, and a save is said only when it couldn't keep it.

use quatrelle_model::thread::norm_id;

use super::*;

mod building;
pub(crate) use building::DraftBuilds;
pub use building::DraftWork;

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
    /// A save of its own couldn't keep it, and that was said: said once, until a save keeps it
    /// (on a server, once word comes back that it was kept).
    pub(crate) failed: bool,
    /// When it was saved before its last save to a server: said again beside Save draft if that
    /// save comes back unkept ([`Event::DraftReturned`]).
    pub(crate) saved_before: Option<i64>,
    /// When its last save was handed to the network, until word of it comes back (its Drafts
    /// read again, or where the draft went said): the next waits until then, or [`on_way_for`].
    pub(crate) on_way: Option<i64>,
    /// When its copy began to be built on the window's lane ([`Session::take_draft_work`]): the
    /// save that copy is for, filed once it's built.
    pub(crate) building: Option<i64>,
}

/// How long, in seconds, a save of a message with `bytes` of files waits for word of the save
/// before it, then goes all the same: ten minutes, and the time those bytes take at a megabit a
/// second (a server that never lists the copy, or a worker gone, doesn't hold saves for ever).
fn on_way_for(bytes: usize) -> i64 {
    600 + i64::try_from(bytes / 125_000).unwrap_or(i64::MAX).min(3600)
}

/// How long, in seconds, a copy being built on the lane holds the next: one never built (the
/// lane gone) is given up after that.
const BUILD_WAIT: i64 = 300;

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
        self.file_built_drafts();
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
    /// saved as a draft on its own, quietly (#327). Looked at in place: its files (tens of
    /// megabytes, say) are copied only to be saved, and its copy is built on the window's lane
    /// where it has one.
    fn save_compose_if_changed(&mut self, id: u64) {
        let now = self.clock.now;
        let Some(c) = self.all_composes().find(|c| c.id == id) else { return };
        if c.sending || self.account(&c.account).is_none() || !self.written(c) || c.untouched() {
            return;
        }
        let fp = c.fingerprint();
        if c.autosave.saved_fp == Some(fp) {
            return;
        }
        // To be encrypted with nothing to encrypt its draft: never saved as it is, said once.
        if let Some(e) = self.draft_refusal(c) {
            let account = c.account.clone();
            self.quiet_save_failed(id, &account, &e);
            return;
        }
        // Its copy still being built, or its last save not back from the network: sent again
        // behind it, the whole message (its files with it) went once more, and the copy the
        // server hadn't listed yet stayed as a second draft. The next look saves what changed.
        let size = c.attachments.iter().map(|a| a.data.len()).fold(0usize, usize::saturating_add);
        if c.autosave.building.is_some_and(|at| now.saturating_sub(at) < BUILD_WAIT)
            || c.autosave.on_way.is_some_and(|at| now.saturating_sub(at) < on_way_for(size))
            || self.draft_save_in_flight(c)
        {
            return;
        }
        if !self.drafts_built_aside() {
            // A save that couldn't keep it is said once, inside ([`Session::save_compose_draft`]).
            let _ = self.save_compose_draft(id, true);
            return;
        }
        let files = c.attachments.clone();
        let Some(c) = self.compose_without_files(id) else { return };
        match self.draft_build(&c, files) {
            Ok(mut b) => {
                b.filing.fp = fp;
                self.build_draft_aside(b);
            }
            Err(e) => self.quiet_save_failed(id, &c.account, &e),
        }
    }

    /// A save on its own of the message being written `id` couldn't keep it: said once, until a
    /// save keeps it.
    pub(crate) fn quiet_save_failed(&mut self, id: u64, account: &str, e: &CmdError) {
        let said = self.compose_mut(id).is_some_and(|cm| std::mem::replace(&mut cm.autosave.failed, true));
        if said {
            log::info!("{account}: a draft saved on its own wasn't kept: {e}");
        } else {
            self.notice(format!("The message being written couldn't be saved in Drafts: {e}"), true);
        }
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

    /// `account`'s `folder` read again (`whole`: [`Event::FolderChanged`]; else only its
    /// changes, [`Event::FolderSynced`]): in its Drafts, the saves of the messages being written
    /// are back from the network; read whole, their copies are found in its list again.
    pub(crate) fn drafts_listed(&mut self, account: &str, folder: &str, whole: bool) {
        if !self.account(account).and_then(|a| a.folder(FolderRole::Drafts)).is_some_and(|f| f.path == folder) {
            return;
        }
        for c in self.compose.iter_mut().chain(&mut self.composes).chain(&mut self.held_sends).filter(|c| c.account == account) {
            c.autosave.on_way = None;
            c.autosave.failed = false;
            if whole {
                c.unlisted = false;
            }
        }
    }

    /// Where `account`'s last draft went said by the network: its saves are back, `kept` on this
    /// computer ([`Event::DraftNotice`]) or not ([`Event::DraftReturned`]).
    pub(crate) fn draft_word(&mut self, account: &str, kept: bool) {
        for c in self.compose.iter_mut().chain(&mut self.composes).chain(&mut self.held_sends).filter(|c| c.account == account) {
            c.autosave.on_way = None;
            if kept {
                c.autosave.failed = false;
            }
        }
    }
}
