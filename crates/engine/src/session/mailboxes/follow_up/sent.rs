// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Following up mail sent (adapted from upstream d2f0df6, issue #297): a message flagged while
//! it's written, as Outlook's Follow Up in a message window flags one for its sender, is flagged
//! in Sent once its copy is there, due on its day and reminding when asked, so it's in the
//! To-Do List; a reply to it from anyone else marks it complete.
//!
//! What's watched is kept by Message-ID ([`REPLY_WATCHES`]). Its copy is found among the mail a
//! sync brings into the account's own Sent folder (filed by Quatrelle or by the server, before or
//! after a restart); a reply among the mail a sync brings into any other folder mail is read in
//! (not Drafts, Deleted Items or Junk), by its `In-Reply-To` or the last of its `References`
//! ([`answered_ids`]), never by its subject. An automatic answer (an out-of-office, RFC 3834's
//! `Auto-Submitted`, `Precedence: bulk`), a report or a receipt (Exchange's message class, a
//! `multipart/report`), or the user's own mail isn't a reply. Nothing reads the
//! folders through for it: only what comes or changes is looked at.
//!
//! Exchange keeps the flag, its day and its reminder on the copy itself (as Follow Up does on any
//! message); the other servers keep the flag, and the days are kept here by Message-ID.

use quatrelle_model::organize::sent_follow_up::{
    FOLLOW_UPS_FILE_MAX, REPLY_WATCHES, ReplyWatch, SentFollowUp, WATCHES_MAX, answered_ids, sound_watches,
};
use quatrelle_model::thread::norm_id;

use super::*;

impl Session {
    /// The mail sent to follow up and the drafts' follow-ups, as the session opens. A damaged
    /// file is set aside and read as none; one that can't be read is never written over.
    pub(crate) fn load_follow_ups(&mut self) {
        let Some(store) = self.store.clone() else { return };
        match store.load_doc_within::<Vec<ReplyWatch>>(REPLY_WATCHES, FOLLOW_UPS_FILE_MAX) {
            Ok(w) => self.reply_watches = sound_watches(w),
            Err(e) => {
                // Mail sent with a follow-up flag: its copy may not be flagged, nor a reply mark
                // it complete. Kept as it is on the disk.
                log::warn!("the mail sent waiting for a reply couldn't be read: {e}");
                self.docs_unread.insert(REPLY_WATCHES);
                self.notice("The mail sent to follow up couldn't be read: a reply to it won't mark it complete", true);
            }
        }
        self.load_draft_follow_ups(&store);
    }

    /// `c`, as `raw`, is on its way (or waits in the Outbox until `at`): with a follow-up flag,
    /// its copy is looked for in Sent, then a reply to it. Nothing of it goes in the message.
    pub(crate) fn watch_for_reply(&mut self, c: &Compose, raw: &[u8], at: i64) {
        let Some(follow_up) = c.follow_up else { return };
        let message_id = written_message_id(raw);
        let watch = ReplyWatch { account: c.account.clone(), message_id, follow_up, flagged: false, since: at };
        if !watch.sound() {
            return;
        }
        self.reply_watches.retain(|w| w.message_id != watch.message_id);
        if self.reply_watches.len() >= WATCHES_MAX {
            self.reply_watches.remove(0);
        }
        self.reply_watches.push(watch);
        self.save_reply_watches();
    }

    /// Whether `count` messages more can be watched for a reply, none of those watched let go of.
    pub(crate) fn can_watch(&self, count: usize) -> bool {
        self.reply_watches.len().saturating_add(count) <= WATCHES_MAX
    }

    /// [`Session::watch_for_reply`] for each message of a mail merge, by its `Message-ID`.
    pub(crate) fn watch_for_replies(&mut self, c: &Compose, ids: &[String], at: i64) {
        let Some(follow_up) = c.follow_up.filter(|_| !ids.is_empty()) else { return };
        for id in ids {
            let watch = ReplyWatch { account: c.account.clone(), message_id: norm_id(id), follow_up, flagged: false, since: at };
            if watch.sound() && self.reply_watches.len() < WATCHES_MAX {
                self.reply_watches.push(watch);
            }
        }
        self.save_reply_watches();
    }

    /// Mail waiting in the Outbox with Message-ID `id` is taken back to be written again: it's no
    /// longer watched under it (it goes under another), and its follow-up comes back.
    pub(crate) fn take_watch(&mut self, id: &str) -> Option<SentFollowUp> {
        let id = norm_id(id);
        let at = self.reply_watches.iter().position(|w| !w.flagged && !id.is_empty() && w.message_id == id)?;
        let w = self.reply_watches.remove(at);
        self.save_reply_watches();
        Some(w.follow_up)
    }

    /// A sync brought `arrived` into `account`'s `folder` (new, or changed).
    pub(crate) fn follow_up_arrived(&mut self, account: &str, folder: &str, arrived: &[Arc<Summary>]) {
        if self.reply_watches.is_empty() {
            return;
        }
        self.follow_up_among(account, folder, arrived.to_vec());
    }

    /// `account`'s `folder` was read anew (a change not told message by message, or a message
    /// filed here): its Sent folder looked through for the copies still waiting; another folder
    /// only as far as it's in memory already, never read from the disk for this.
    pub(crate) fn follow_up_reloaded(&mut self, account: &str, folder: &str) {
        if self.reply_watches.is_empty() {
            return;
        }
        let sent = self.own_folder_role(account, folder) == Some(FolderRole::Sent);
        let messages = if sent {
            if !self.reply_watches.iter().any(|w| !w.flagged && w.account == account) {
                return self.follow_up_among(account, folder, Vec::new());
            }
            self.folder_state(account, folder).messages.clone()
        } else {
            self.cache.get(&(account.to_string(), folder.to_string())).map(|st| st.messages.clone()).unwrap_or_default()
        };
        self.follow_up_among(account, folder, messages);
    }

    /// The watches let go when their time is past; then, in `account`'s Sent folder, the copies
    /// among `messages` flagged; in a folder mail is read in, the replies among them marking
    /// theirs complete.
    fn follow_up_among(&mut self, account: &str, folder: &str, messages: Vec<Arc<Summary>>) {
        let now = self.clock.now;
        let before = self.reply_watches.len();
        self.reply_watches.retain(|w| w.let_go_at() > now);
        let mut changed = self.reply_watches.len() != before;
        match self.own_folder_role(account, folder) {
            Some(FolderRole::Sent) => changed |= self.flag_sent_copies(account, &messages),
            Some(FolderRole::Drafts | FolderRole::Trash | FolderRole::Junk) | None => {}
            Some(_) => changed |= self.replies_arrived(&messages),
        }
        if changed {
            self.save_reply_watches();
        }
    }

    /// A folder's role when it's the account's own (not a colleague's mailbox opened in it).
    fn own_folder_role(&self, account: &str, folder: &str) -> Option<FolderRole> {
        let a = self.account(account)?;
        let f = a.folders.iter().find(|f| f.path == folder)?;
        (f.mailbox.is_none() && a.config.folder_owner(folder).is_none()).then_some(f.role)
    }

    /// The copies among `messages` (in `account`'s Sent folder) of mail sent with a follow-up
    /// flag, flagged as it was written; whether any was.
    fn flag_sent_copies(&mut self, account: &str, messages: &[Arc<Summary>]) -> bool {
        let waiting: HashMap<&str, SentFollowUp> =
            self.reply_watches.iter().filter(|w| !w.flagged && w.account == account).map(|w| (w.message_id.as_str(), w.follow_up)).collect();
        if waiting.is_empty() {
            return false;
        }
        let found: Vec<(Arc<Summary>, SentFollowUp)> = messages
            .iter()
            .filter(|m| !m.flags.deleted && m.key.account == account)
            .filter_map(|m| waiting.get(m.message_id.as_str()).map(|f| (m.clone(), *f)))
            .collect();
        let Some(folder) = found.first().map(|(m, _)| m.key.folder.clone()) else { return false };
        // In memory, so the flag shows at once (a server's change is made there and on the
        // server, and the folder read from the disk would come without it until the next sync):
        // only when a copy came, never for the copies looked for.
        self.folder_state(account, &folder);
        for (m, f) in found {
            // Not on Undo: Quatrelle did it, as the message was written to have it.
            let undo = std::mem::take(&mut self.undo);
            let reminder = f.reminder.map(Some);
            if let Err(e) = self.follow_up_set_for(std::slice::from_ref(&m), None, Some(f.due), reminder, None) {
                log::warn!("a copy in Sent couldn't be flagged to follow up: {e}");
            }
            self.undo = undo;
            for w in self.reply_watches.iter_mut().filter(|w| w.message_id == m.message_id) {
                w.flagged = true;
            }
        }
        true
    }

    /// The replies among `messages` from anyone else to mail sent with a follow-up flag: its
    /// copy, still flagged, is marked complete, and it's no longer watched; whether any was.
    fn replies_arrived(&mut self, messages: &[Arc<Summary>]) -> bool {
        // Only mail come since the first of them went (a day's leeway for clocks) can answer one.
        let oldest = self.reply_watches.iter().map(|w| w.since).min().unwrap_or(0).saturating_sub(86_400);
        let watched: HashSet<&str> = self.reply_watches.iter().map(|w| w.message_id.as_str()).collect();
        let mut candidates: Vec<&Arc<Summary>> = messages
            .iter()
            .filter(|m| m.received_at() >= oldest && !m.bulk && may_answer(m.kind))
            .filter(|m| answered_ids(&m.in_reply_to, &m.references).any(|id| watched.contains(id)))
            .collect();
        if candidates.is_empty() {
            return false;
        }
        // The user's own mail answers nothing: a reply to all copied to them, a message they sent
        // from elsewhere.
        let mine: HashSet<String> = self.accounts.iter().flat_map(|a| self.own_addresses_of(&a.config.id)).collect();
        candidates.retain(|m| !mine.contains(&m.from.email.trim().to_lowercase()));
        let answered: HashSet<String> = candidates
            .iter()
            .flat_map(|m| answered_ids(&m.in_reply_to, &m.references))
            .filter(|id| watched.contains(id))
            .map(str::to_string)
            .collect();
        if answered.is_empty() {
            return false;
        }
        let (done, kept): (Vec<ReplyWatch>, Vec<ReplyWatch>) =
            std::mem::take(&mut self.reply_watches).into_iter().partition(|w| answered.contains(&w.message_id));
        self.reply_watches = kept;
        for w in done.into_iter().filter(|w| w.flagged) {
            let still: Vec<Arc<Summary>> = self.sent_copies(&w.account, &w.message_id).into_iter().filter(|m| m.flags.flagged).collect();
            if !still.is_empty() {
                // Not on Undo either: the reply did it.
                let undo = std::mem::take(&mut self.undo);
                if let Err(e) = self.complete_for(&still) {
                    log::warn!("a copy in Sent couldn't be marked complete: {e}");
                }
                self.undo = undo;
            }
        }
        true
    }

    /// The copies in `account`'s own Sent folder of the message with this Message-ID.
    fn sent_copies(&mut self, account: &str, message_id: &str) -> Vec<Arc<Summary>> {
        let Some(sent) = self.account(account).and_then(|a| a.folder(FolderRole::Sent)).map(|f| f.path.clone()) else { return Vec::new() };
        self.folder_state(account, &sent).messages.iter().filter(|m| !m.flags.deleted && m.message_id == message_id).cloned().collect()
    }

    pub(crate) fn save_reply_watches(&self) {
        // What couldn't be read isn't written over.
        if self.docs_unread.contains(REPLY_WATCHES) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(REPLY_WATCHES, &self.reply_watches)
        {
            log::warn!("{REPLY_WATCHES}: {e}");
        }
    }
}

/// Whether mail of this kind can be someone's reply: ordinary mail (or not said yet) and meeting
/// messages. An automatic reply, a delivery report, a receipt or a recall names the message it's
/// about without answering it.
fn may_answer(kind: quatrelle_model::MessageKind) -> bool {
    use quatrelle_model::MessageKind as K;
    matches!(kind, K::Unknown | K::Plain | K::MeetingRequest | K::MeetingCanceled | K::MeetingAccepted | K::MeetingTentative | K::MeetingDeclined)
}

/// The Message-ID `raw` goes with, as it's kept ([`norm_id`]): read from its header alone (a
/// message signed or encrypted keeps it outside).
pub(crate) fn written_message_id(raw: &[u8]) -> String {
    let mut head = mime::smime::outer_headers(raw);
    head.extend_from_slice(b"\r\n");
    let s = mime::summary_from_header(&head, MessageKey::default(), Default::default(), 0, 0);
    norm_id(&s.message_id)
}
