// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail that was in Junk Email once is never put back there by the level: taken out of it, here,
//! on a phone or in a webmail, it comes to the Inbox under a new number, as mail that arrives.
//!
//! * **What is remembered:** a print of each message seen in Junk or filed there, and of those
//!   the user moves to the Inbox; for a month, [`KEPT`] an account, the oldest let go first.
//!   Kept with the account's cache, and gone with the account. Only while a level is on.
//! * **Told by its content, not its Message-ID alone,** which its sender chooses: another message
//!   that borrows one is looked at. The very same message sent twice is taken for one.
//! * **Two computers don't send a message to and fro:** what the other one took out of Junk was
//!   there once, so it stays out.
//!
//! And an account whose Sent Items were never read here: who the user writes to from it isn't
//! known, so the level files nothing of its mail yet.

use sha2::{Digest as _, Sha256};

use super::*;

const DOC: &str = "junked.json";
/// The most of it read: a longer document is set aside, as a damaged one.
const DOC_BYTES: u64 = 2 * 1024 * 1024;
/// The most messages remembered for an account, and how long (seconds). The level only looks at
/// mail of the day; a server that dates a message anew as it's moved has the rest of the month.
pub(in crate::session) const KEPT: usize = 5000;
const FOR: i64 = 30 * 86_400;
/// One seen again is dated anew once it's this old, not at every look.
const AGAIN: i64 = 7 * 86_400;

/// The messages of an account that were in Junk: their prints, and when they were seen last.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Junked {
    seen: BTreeMap<String, i64>,
}

/// What the level goes by as mail arrives, beside who the user knows.
#[derive(Debug, Default)]
pub(crate) struct Arriving {
    /// Mail that came before that could be told.
    pub(super) waiting: Vec<MessageKey>,
    /// By account, read from the disk when first asked for.
    junked: HashMap<String, Junked>,
    /// The accounts whose Sent Items were read when the people known were last looked at.
    sent_read: HashSet<String>,
}

/// A message's print: the same wherever its server moves it, whatever its number there.
fn print(m: &Summary) -> String {
    let id = m.message_id.trim();
    let date = if id.is_empty() { m.date.to_string() } else { String::new() };
    let mut h = Sha256::new();
    for part in [id, &m.from.email.trim().to_ascii_lowercase(), m.subject.trim(), &date] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

impl Session {
    fn junked(&mut self, account: &str) -> &mut Junked {
        let store = &self.store;
        self.junk_arriving.junked.entry(account.to_string()).or_insert_with(|| {
            let read = store.as_ref().map(|s| s.load_account_doc_within(account, DOC, DOC_BYTES));
            read.transpose()
                .unwrap_or_else(|e| {
                    log::warn!("{account}: what was in Junk couldn't be read: {e}");
                    None
                })
                .unwrap_or_default()
        })
    }

    /// Whether the message was in Junk once.
    pub(super) fn was_junk(&mut self, m: &Summary) -> bool {
        self.junked(&m.key.account).seen.contains_key(&print(m))
    }

    /// Remembers that these messages of `account` were in Junk, or were put in the Inbox by the
    /// user; nothing while no level is on.
    pub(super) fn note_junk<'a>(&mut self, account: &str, msgs: impl IntoIterator<Item = &'a Summary>) {
        if self.prefs.junk_level.is_default() {
            return;
        }
        let now = self.clock.now;
        let junked = self.junked(account);
        let mut changed = false;
        for m in msgs {
            let at = junked.seen.entry(print(m)).or_insert(i64::MIN);
            if *at < now.saturating_sub(AGAIN) {
                *at = now;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        junked.seen.retain(|_, at| now.saturating_sub(*at) <= FOR);
        if junked.seen.len() > KEPT {
            let mut dates: Vec<i64> = junked.seen.values().copied().collect();
            dates.sort_unstable_by(|a, b| b.cmp(a));
            let oldest = dates.get(KEPT.saturating_sub(1)).copied().unwrap_or(i64::MIN);
            // Those of the last date kept, only as many as there's room for.
            let mut room = KEPT.saturating_sub(dates.iter().filter(|d| **d > oldest).count());
            junked.seen.retain(|_, at| {
                *at > oldest
                    || (*at == oldest && room > 0 && {
                        room -= 1;
                        true
                    })
            });
        }
        if let (Some(store), Some(junked)) = (&self.store, self.junk_arriving.junked.get(account))
            && let Err(e) = store.save_account_doc(account, DOC, junked)
        {
            log::warn!("{account}: what was in Junk wasn't kept: {e}");
        }
    }

    /// What a Junk folder holds, remembered: all of it the first time it's looked at, then what
    /// came since the number `after`.
    pub(in crate::session) fn note_junk_folder(&mut self, account: &str, folder: &str, after: Option<u32>) {
        if self.prefs.junk_level.is_default() {
            return;
        }
        let since = self.clock.now.saturating_sub(FOR);
        let new = |m: &&Arc<Summary>| after.is_none_or(|a| m.key.uid > a) && m.received_at() >= since;
        let held: Vec<Arc<Summary>> = self.folder_state(account, folder).messages.iter().filter(new).take(KEPT).cloned().collect();
        self.note_junk(account, held.iter().map(|m| &**m));
    }

    /// A level just chosen, or read with the settings (the session opens before them): what is in
    /// Junk now is remembered.
    pub fn junk_level_chosen(&mut self) {
        let junk = |a: &AccountState| a.folder(FolderRole::Junk).map(|f| (a.config.id.clone(), f.path.clone()));
        for (account, folder) in self.accounts.iter().filter_map(junk).collect::<Vec<_>>() {
            self.note_junk_folder(&account, &folder, None);
        }
    }

    /// Mail moved to the Inbox here (dragged there, not junk, undone): the user wants it there.
    pub(in crate::session) fn note_moved_in(&mut self, account: &str, op: &Op) {
        let Op::Move { keys, to } = op else { return };
        if self.prefs.junk_level.is_default() || self.folder(account, to).is_none_or(|f| f.role != FolderRole::Inbox) {
            return;
        }
        let mut by_folder: BTreeMap<&str, HashSet<&MessageKey>> = BTreeMap::new();
        for k in keys.iter().filter(|k| k.account == account) {
            by_folder.entry(&k.folder).or_default().insert(k);
        }
        let mut moved: Vec<Arc<Summary>> = Vec::new();
        for (folder, keys) in by_folder {
            moved.extend(self.folder_state(account, folder).messages.iter().filter(|m| keys.contains(&m.key)).cloned());
        }
        self.note_junk(account, moved.iter().map(|m| &**m));
    }

    /// The account gone: so is what was remembered of its mail.
    pub(in crate::session) fn forget_junked(&mut self, account: &str) {
        self.junk_arriving.junked.remove(account);
        self.junk_arriving.sent_read.remove(account);
        if let Some(store) = &self.store
            && let Err(e) = store.remove_account_doc(account, DOC)
        {
            log::warn!("{account}: what was in Junk is still kept: {e}");
        }
    }

    /// The people known were just gathered, or are still those of the address book: the accounts
    /// whose Sent Items are part of it.
    pub(in crate::session) fn note_sent_read(&mut self) {
        if self.accounts.iter().all(|a| self.junk_arriving.sent_read.contains(&a.config.id)) {
            return;
        }
        let read: Vec<String> = self.accounts.iter().filter(|a| self.sent_items_read(a)).map(|a| a.config.id.clone()).collect();
        self.junk_arriving.sent_read.extend(read);
    }

    /// Whether the account's Sent Items are in the address book, or the server has none.
    fn sent_items_read(&self, a: &AccountState) -> bool {
        if a.is_local() {
            return true;
        }
        let Some(sent) = a.folder(FolderRole::Sent) else { return !a.folders.is_empty() };
        match self.contacts_mark(&a.config.id, &sent.path) {
            // Of a list that was synced: it's numbered, or holds something.
            Some((validity, top)) if validity != 0 || top != 0 => true,
            _ => a.status.is_online() && sent.total == 0,
        }
    }

    pub(super) fn knows_whom_it_writes_to(&self, account: &str) -> bool {
        self.junk_arriving.sent_read.contains(account)
    }
}
