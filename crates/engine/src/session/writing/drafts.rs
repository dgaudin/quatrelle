// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Drafts: the copies of a message being written kept in Drafts (saved, and every one kept as
//! Quatrelle closes), found again by their `Message-ID`; a reply written in the reading pane set
//! aside when another message is read, as Outlook sets it aside, and taken up again; a draft from
//! Drafts carried on; the messages a reply waits for, marked in the list.

use quatrelle_model::job::{DRAFT_KEY_NOT_READY, DRAFT_NO_KEY};
use quatrelle_model::thread::norm_id;

use super::*;

/// Most replies set aside at once: past that, the oldest stays in Drafts only.
const MAX_SET_ASIDE: usize = 20;

/// File for the messages sent or discarded whose saves may still come into Drafts
/// ([`Session::drafts_done`]).
pub(crate) const DRAFTS_DONE: &str = "drafts-done.json";

/// Most messages kept in [`DRAFTS_DONE`]: the oldest go first (a save comes within a sync, or at
/// the next connection).
const MAX_DRAFTS_DONE: usize = 200;

/// How long, in seconds, a save's copy not listed in Drafts yet keeps the next save from replacing
/// any: after that the list is taken as it is (a Drafts read again only as changes, never told
/// as read anew, kept every later save from replacing its copies).
const UNLISTED_FOR: i64 = 60;

impl Session {
    /// File `c` in Drafts in place of its earlier copies (`keep`: kept on this computer first,
    /// as Quatrelle closes). The new copy's key when it's known at once (a local account's), and
    /// the `Message-ID` the copies go by.
    pub(super) fn file_draft(&mut self, c: &Compose, keep: bool) -> Result<(Option<MessageKey>, String), CmdError> {
        if let Some(e) = self.draft_refusal(c) {
            return Err(e);
        }
        let (raw, folder, mid) = self.draft_bytes(c)?;
        self.file_draft_bytes(c, raw, folder, mid, keep)
    }

    /// [`Session::file_draft`] with its copy built ([`Session::draft_bytes`]): `raw` in `folder`,
    /// under `mid`.
    pub(crate) fn file_draft_bytes(
        &mut self,
        c: &Compose,
        raw: Vec<u8>,
        folder: String,
        mid: String,
        keep: bool,
    ) -> Result<(Option<MessageKey>, String), CmdError> {
        // Before anything is changed: a copy saved before stays as it was.
        if let Some(e) = self.draft_refusal(c) {
            return Err(e);
        }
        // Its follow-up kept with the draft, in Quatrelle's own data, never in the message.
        self.keep_draft_follow_up(c, &mid);
        // Being written again: its copies are wanted.
        if self.drafts_done.iter().any(|(_, m)| *m == mid) {
            self.drafts_done.retain(|(_, m)| *m != mid);
            self.save_drafts_done();
        }
        let mut earlier = self.copies_to_replace(c);
        if self.account(&c.account).is_none_or(AccountState::is_local) {
            // The new copy first: the earlier ones go only once this one is kept.
            let key = self.file_locally(&c.account, &folder, &raw, false)?;
            if !earlier.is_empty() {
                self.apply_op(&c.account.clone(), Op::Expunge { keys: earlier, tidy: true });
            }
            return Ok((Some(key), mid));
        }
        // The server numbers the new copy: the worker puts it in place of the earlier one, and
        // any other (saved again before the first was listed) goes.
        let replaces = (!earlier.is_empty()).then(|| earlier.remove(0));
        if !earlier.is_empty() {
            self.apply_op(&c.account.clone(), Op::Expunge { keys: earlier, tidy: true });
        }
        let job = self.draft_job(c, raw, folder, keep, replaces);
        self.jobs.push(job);
        Ok((None, mid))
    }

    /// The copies of `c` in Drafts: the one saved on this computer, and those its account's
    /// Drafts lists under its `Message-ID`.
    pub(super) fn saved_copies(&mut self, c: &Compose) -> Vec<MessageKey> {
        let mut keys: Vec<MessageKey> = c.draft.iter().cloned().collect();
        if c.saved_id.is_empty() {
            return keys;
        }
        let Some(drafts) = self.account(&c.account).and_then(|a| a.folder(FolderRole::Drafts)).map(|f| f.path.clone()) else { return keys };
        for m in &self.folder_state(&c.account, &drafts).messages {
            if m.message_id == c.saved_id && !keys.contains(&m.key) {
                keys.push(m.key.clone());
            }
        }
        keys
    }

    /// The copies of `c` to replace at its next save: as [`Session::saved_copies`], but when its
    /// last save, made less than [`UNLISTED_FOR`] ago, isn't listed in Drafts yet
    /// ([`Compose::unlisted`]), none — the copy the list shows may be one that save replaced
    /// (found with #327: saved again at once, the copy the list still showed was replaced, and
    /// the newer one stayed too).
    pub(super) fn copies_to_replace(&mut self, c: &Compose) -> Vec<MessageKey> {
        let lately = c.saved_at.is_some_and(|at| self.clock.now.saturating_sub(at) < UNLISTED_FOR);
        if c.unlisted && c.draft.is_none() && lately {
            return Vec::new();
        }
        self.saved_copies(c)
    }

    /// `c` is sent or discarded: its copies in Drafts go, those listed now and, on a server,
    /// those its saves still on their way put there later ([`Session::drafts_done`]).
    pub(crate) fn remove_saved_copies(&mut self, c: &Compose) {
        // Its draft's follow-up goes with them (sent, it's watched under the id it went with).
        self.forget_draft_follow_up(&c.saved_id);
        let keys = self.saved_copies(c);
        if let Some(account) = keys.first().map(|k| k.account.clone()) {
            self.apply_op(&account, Op::Expunge { keys, tidy: true });
        }
        // A save of its own may be behind a sync (sending goes on a connection of its own) or
        // kept on this computer while offline: its copy comes after this.
        let server = self.account(&c.account).is_some_and(|a| !a.is_local());
        if server && !c.saved_id.is_empty() && !self.drafts_done.iter().any(|(_, m)| *m == c.saved_id) {
            if self.drafts_done.len() >= MAX_DRAFTS_DONE {
                self.drafts_done.remove(0);
            }
            self.drafts_done.push((c.account.clone(), c.saved_id.clone()));
            self.save_drafts_done();
        }
        self.note_drafts();
    }

    /// `account`'s `folder` written by the network side: in its Drafts, the copies of messages
    /// sent or discarded that came after them go, as Quatrelle's own tidying. None that a message
    /// being written goes by.
    pub(crate) fn drop_drafts_done(&mut self, account: &str, folder: &str) {
        if !self.drafts_done.iter().any(|(a, _)| a == account) {
            return;
        }
        if !self.account(account).and_then(|a| a.folder(FolderRole::Drafts)).is_some_and(|f| f.path == folder) {
            return;
        }
        let done: HashSet<String> = self
            .drafts_done
            .iter()
            .filter(|(a, m)| a == account && !self.all_composes().chain(&self.held_sends).any(|c| c.saved_id == *m))
            .map(|(_, m)| m.clone())
            .collect();
        let mut keys: Vec<MessageKey> =
            self.folder_state(account, folder).messages.iter().filter(|m| done.contains(&m.message_id)).map(|m| m.key.clone()).collect();
        keys.retain(|k| !self.drafts_kept_there.contains(k));
        if !keys.is_empty() {
            log::info!("{account}: {} draft(s) of messages sent or discarded came into Drafts after them, and go", keys.len());
            self.apply_op(account, Op::Expunge { keys, tidy: true });
            self.note_drafts();
        }
    }

    /// The server kept the copies `keys` in Drafts: nobody asked for them to go, so nothing is said (the log has
    /// it). Its refusal has Drafts read again, which would ask for them again, without end: not these any more.
    pub(in crate::session) fn tidying_failed(&mut self, keys: &[MessageKey]) {
        for k in keys.iter().filter(|k| !self.drafts_kept_there.contains(k)).cloned().collect::<Vec<_>>() {
            if self.drafts_kept_there.len() >= MAX_DRAFTS_DONE {
                self.drafts_kept_there.remove(0);
            }
            self.drafts_kept_there.push(k);
        }
    }

    /// Reads [`DRAFTS_DONE`] as the session opens: a damaged one is set aside and read as none (a
    /// late copy may then stay, as before); one that can't be read isn't saved over.
    pub(in crate::session) fn load_drafts_done(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<Vec<(String, String)>>(DRAFTS_DONE, 256 << 10) {
            Ok(mut list) => {
                let over = list.len().saturating_sub(MAX_DRAFTS_DONE);
                list.drain(..over);
                self.drafts_done = list;
            }
            Err(e) => {
                log::warn!("{DRAFTS_DONE}: {e}");
                self.docs_unread.insert(DRAFTS_DONE);
            }
        }
    }

    fn save_drafts_done(&self) {
        if self.docs_unread.contains(DRAFTS_DONE) {
            return;
        }
        let Some(store) = &self.store else { return };
        if let Err(e) = store.save_doc(DRAFTS_DONE, &self.drafts_done) {
            log::warn!("{DRAFTS_DONE}: {e}");
        }
    }

    /// The messages a reply waits for, from the replies set aside and every account's Drafts
    /// (their `In-Reply-To`, read with their source): the list marks them, as Outlook marks a
    /// message with a reply not sent yet.
    pub(crate) fn note_drafts(&mut self) {
        let mut ids: HashSet<String> = self.set_aside.iter().map(|c| norm_id(&c.in_reply_to)).filter(|m| !m.is_empty()).collect();
        for (account, path) in drafts_of(self) {
            ids.extend(self.folder_state(&account, &path).messages.iter().map(|m| norm_id(&m.in_reply_to)).filter(|m| !m.is_empty()));
        }
        self.drafted = ids;
        let mut forwarded: HashSet<MessageKey> =
            self.set_aside.iter().filter(|c| c.mode == Some(ReplyMode::Forward)).filter_map(|c| c.source.clone()).collect();
        for (account, path) in drafts_of(self) {
            forwarded.extend(self.folder_state(&account, &path).messages.iter().filter_map(|m| MessageKey::from_id(&m.forward_of)));
        }
        self.forwarded = forwarded;
    }

    /// Whether a reply to `m`, or a forward of it, waits in Drafts (or set aside).
    pub fn has_draft_reply(&self, m: &Summary) -> bool {
        (!m.message_id.is_empty() && self.drafted.contains(&m.message_id)) || self.forwarded.contains(&m.key)
    }

    /// The message going by `Message-ID` `mid` in the account: among its folders read so far,
    /// else in its Inbox.
    pub(super) fn find_message(&mut self, account: &str, mid: &str) -> Option<MessageKey> {
        let wanted = norm_id(mid);
        if wanted.is_empty() {
            return None;
        }
        let read = self.cache.iter().filter(|((a, _), _)| a == account).find_map(|(_, st)| st.messages.iter().find(|m| m.message_id == wanted));
        if let Some(m) = read {
            return Some(m.key.clone());
        }
        let inbox = self.account(account)?.folder(FolderRole::Inbox)?.path.clone();
        self.folder_state(account, &inbox).messages.iter().find(|m| m.message_id == wanted).map(|m| m.key.clone())
    }

    /// The reading pane moves on to `next` (another message, or another folder: `None`) while a
    /// reply is written there: it's set aside, as Outlook sets it aside — kept in Drafts, and
    /// taken up again when its message is read again ([`Session::take_up`]). Left as it came
    /// (nothing typed) it simply goes; one being sent, or read again, stays.
    pub(crate) fn set_compose_aside(&mut self, next: Option<&MessageKey>) {
        let Some(c) = self.compose.as_ref() else { return };
        if c.window || c.sending || next.is_some_and(|k| c.source.as_ref() == Some(k) || c.draft.as_ref() == Some(k)) {
            return;
        }
        let keep = self.written(c) && !c.untouched();
        let Some(mut c) = self.compose.take() else { return };
        if !keep {
            return;
        }
        let links = self.saved_link_locals(&c);
        match self.file_draft(&c, false) {
            Ok((draft, saved_id)) => {
                for l in c.links.iter_mut().filter(|l| links.contains(&l.local)) {
                    l.saved = true;
                }
                // Said, and so is where it went: a save on its own before kept that quiet.
                self.quiet_saves.remove(&c.account);
                self.set_aside.push(Compose { draft, saved_id, ..c });
                if self.set_aside.len() > MAX_SET_ASIDE {
                    self.set_aside.remove(0);
                }
                self.notice("Draft saved", false);
            }
            // It can't go in Drafts (the account has none, or nothing to encrypt it with): in a
            // window of its own, not lost; a refusal said, as no save is.
            Err(e) => {
                if self.draft_refusal(&c).is_some() {
                    self.notice(format!("The message being written couldn't be saved in Drafts: {e}"), true);
                }
                self.composes.push(Compose { window: true, ..c });
            }
        }
        self.note_drafts();
    }

    /// A reply set aside for the message `key` (or the draft `key` itself), taken up again in
    /// the reading pane. Whether there was one.
    pub(crate) fn take_up(&mut self, key: &MessageKey) -> bool {
        let at = self.set_aside.iter().position(|c| c.source.as_ref() == Some(key) || c.draft.as_ref() == Some(key)).or_else(|| {
            let id = self.summary(key).map(|m| m.message_id.clone()).filter(|m| !m.is_empty())?;
            self.set_aside.iter().position(|c| c.saved_id == id)
        });
        let Some(at) = at else { return false };
        let c = self.set_aside.remove(at);
        self.bring_back(c);
        self.note_drafts();
        true
    }

    /// Act on `c` again as it was left (its signing and encryption as chosen): the message being
    /// written, if anything's in it, is set aside in a window of its own.
    pub(super) fn bring_back(&mut self, c: Compose) {
        if let Some(mut old) = self.compose.take()
            && (self.written(&old) || old.sending)
        {
            old.window = true;
            self.composes.push(old);
        }
        self.compose = Some(c);
    }

    /// Carry on writing the draft `key` from Drafts (a reply set aside comes back as it was
    /// left): its copy is replaced at the next save, and goes once the message is sent or
    /// discarded. Where it's written is where new mail is (`Prefs::new_mail_window`).
    pub fn edit_draft(&mut self, key: &MessageKey) -> CmdResult {
        if self.take_up(key) {
            return Ok(serde_json::json!({ "compose": self.compose.as_ref().map(|c| c.id) }));
        }
        // Sent a moment ago and kept back: its Send is undone, never written in two places.
        if let Some(id) = self.held_draft(key) {
            return self.undo_send(Some(id));
        }
        // Being written already (in a window of its own): that one.
        let open = self.all_composes().find(|c| c.draft.as_ref() == Some(key)).map(|c| c.id);
        if let Some(id) = open {
            self.activate_compose(id);
            return Ok(serde_json::json!({ "compose": id }));
        }
        // Only a draft: in the account's Drafts, or marked a draft (as opening a message tells
        // them). A message received is never read as one: its headers would be taken for what
        // the user saved (links, send options, the message it answers).
        let in_drafts = self.folder(&key.account, &key.folder).is_some_and(|f| f.role == FolderRole::Drafts);
        if !in_drafts && !self.summary_where(key).is_some_and(|m| m.flags.draft) {
            return Err(CmdError::Disabled("this message isn't a draft".into()));
        }
        let raw = self.readable_raw(key).ok_or_else(|| CmdError::Disabled("the draft is still downloading".into()))?;
        // One kept encrypted (a message to be sent encrypted is, on the server) opens once it's
        // been decrypted, never as what encrypts it.
        if crate::session::security::is_sealed(&raw) {
            return Err(CmdError::Disabled("the draft is encrypted: it opens once it has been decrypted".into()));
        }
        // As it was saved ([`Session::compose_from_saved`]).
        let mut c = self.compose_from_saved(&key.account.clone(), key, &raw)?;
        c.draft = Some(key.clone());
        // Kept encrypted, it was to be sent encrypted: it still is, whatever the account does by
        // itself (opened again and sent, it went in the clear, with the text it quoted).
        if self.kept_or_held(key).is_some_and(|stored| crate::session::security::is_sealed(&stored)) {
            c.encrypt = true;
        }
        c.window = self.prefs.new_mail_window;
        // As it was saved: closed unchanged, there's nothing to ask.
        c.started = Some(c.fingerprint());
        let id = c.id;
        self.bring_back(c);
        Ok(serde_json::json!({ "compose": id }))
    }
}

/// Every account's Drafts folder: the account and its path.
fn drafts_of(s: &Session) -> Vec<(String, String)> {
    s.accounts.iter().filter_map(|a| a.folder(FolderRole::Drafts).map(|f| (a.config.id.clone(), f.path.clone()))).collect()
}

impl Session {
    /// Save the message being written to Drafts.
    pub fn save_draft(&mut self) -> CmdResult {
        let id = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("nothing to save".into()))?.id;
        self.save_compose_draft(id, false)?;
        Ok(serde_json::json!({ "saved": id }))
    }

    /// Save the message being written `id` to Drafts, in place of its earlier copies; `quiet`
    /// when it's saved on its own every few minutes (#327): the message says when it was saved
    /// beside Save draft, and no notice is said for the save.
    pub(crate) fn save_compose_draft(&mut self, id: u64, quiet: bool) -> Result<(), CmdError> {
        let Some(c) = self.compose_by_id(id) else { return Err(CmdError::Disabled("nothing to save".into())) };
        // The links its copy carries (built from the same message just below).
        let links = self.saved_link_locals(&c);
        match self.file_draft(&c, false) {
            Ok((draft, mid)) => {
                self.draft_saved(id, &c.account, draft, mid, c.fingerprint(), quiet, &links);
                Ok(())
            }
            Err(e) => {
                if quiet {
                    self.quiet_save_failed(id, &c.account, &e);
                }
                Err(e)
            }
        }
    }

    /// The message being written `id` saved in Drafts, under `mid` (`draft`: its copy, when its
    /// key is known at once), holding what `fp` says, and the links `links`; `quiet`: on its own.
    pub(crate) fn draft_saved(&mut self, id: u64, account: &str, draft: Option<MessageKey>, mid: String, fp: u64, quiet: bool, links: &[u64]) {
        self.links_saved(id, links);
        let now = self.clock.now;
        let server = self.account(account).is_some_and(|a| !a.is_local());
        if let Some(cm) = self.compose_mut(id) {
            cm.draft = draft;
            cm.saved_id = mid;
            // The time of the save before, said again if this one comes back unkept.
            cm.autosave.saved_before = cm.saved_at.replace(now);
            cm.autosave.saved_fp = Some(fp);
            // A copy of it still being built holds less than this one.
            cm.autosave.building = None;
            if server {
                // The server numbers the new copy: the list may still show one it replaced.
                cm.unlisted = true;
                // And it's on its way, not kept, until the server's word comes back.
                cm.autosave.on_way = Some(now);
            } else {
                cm.autosave.failed = false;
            }
        }
        if quiet {
            // Where that draft goes ([`Event::DraftNotice`]) isn't said: the message says it.
            self.quiet_saves.insert(account.to_string());
        } else {
            self.quiet_saves.remove(account);
            self.notice("Draft saved", false);
        }
    }

    /// Every message being written with something in it, kept as a draft as Quatrelle closes:
    /// on this computer at once, and in Drafts on the server at the next connection. How many.
    pub fn keep_drafts(&mut self) -> usize {
        let written: Vec<Compose> = self.all_composes().filter(|c| self.written(c) && !c.sending).cloned().collect();
        let mut kept = 0;
        for c in written {
            let links = self.saved_link_locals(&c);
            if self.file_draft(&c, true).is_ok() {
                self.links_saved(c.id, &links);
                kept += 1;
            }
        }
        kept
    }

    /// Why `c`'s draft can't be filed now (upstream GHSA-8cfv-w723-3rmf): the message is to be
    /// encrypted, its drafts go to a server, and there's nothing to encrypt the draft with, no
    /// certificate and no OpenPGP key in use ([`DRAFT_NO_KEY`]), or not yet, being imported or
    /// made ([`DRAFT_KEY_NOT_READY`]). Filed as it is, the server would keep in the clear what is
    /// to go encrypted. A local account's drafts, and a POP account's, stay on this computer.
    pub(crate) fn draft_refusal(&self, c: &Compose) -> Option<CmdError> {
        if !c.encrypt || self.seals_with_pgp(c) || self.identity(&c.account).is_some() {
            return None;
        }
        if !self.account(&c.account).is_some_and(|a| !a.is_local() && a.config.pop.is_none()) {
            return None;
        }
        let why = if self.keys_coming.contains(&c.account) { DRAFT_KEY_NOT_READY } else { DRAFT_NO_KEY };
        Some(CmdError::Failed(why.into()))
    }

    /// How many messages being written couldn't be kept as drafts now
    /// ([`Session::draft_refusal`]): closing Quatrelle says so, as they would be lost.
    pub fn drafts_refused(&self) -> usize {
        self.all_composes().filter(|c| self.written(c) && !c.sending && self.draft_refusal(c).is_some()).count()
    }

    /// The job filing `c`'s draft `raw` in `folder` on the server in place of `replaces`
    /// (`keep`: kept on this computer first, as Quatrelle closes): encrypted to the account's
    /// own certificate (or OpenPGP key) first when the message is to be encrypted.
    pub(super) fn draft_job(&self, c: &Compose, raw: Vec<u8>, folder: String, keep: bool, replaces: Option<MessageKey>) -> Job {
        let config = self.account(&c.account).map(|a| a.config.clone());
        match config {
            Some(account) if self.seals_with_pgp(c) => {
                Job::Pgp { account, work: quatrelle_model::job::PgpWork::SealDraft { raw: quatrelle_model::Private(raw), folder, replaces, keep } }
            }
            Some(account) if c.encrypt && self.identity(&c.account).is_some() => {
                Job::SealDraft { account, raw: quatrelle_model::Private(raw), folder, replaces, keep }
            }
            _ if keep => Job::KeepDraft { account: c.account.clone(), raw, folder, replaces },
            _ => Job::SaveDraft { account: c.account.clone(), raw, folder, replaces },
        }
    }

    /// A message as a draft's source, the Drafts folder it goes in, and the `Message-ID` it goes
    /// by (the one its earlier copies went by, so that they're found).
    pub(crate) fn draft_bytes(&mut self, c: &Compose) -> Result<(Vec<u8>, String, String), CmdError> {
        let (raw, filing) = self.draft_build(c, c.attachments.clone())?.build();
        Ok((raw.map_err(CmdError::Failed)?, filing.folder, filing.mid))
    }
}
