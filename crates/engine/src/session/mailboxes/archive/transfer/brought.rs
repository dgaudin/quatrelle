// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what a move or a copy between accounts brings into an Inbox isn't new mail there.
//! It isn't announced again, and no rule takes it on: two rules that send mail to each other's
//! account would pass a message round for ever. What is expected is kept on disk: a message on
//! its way may arrive after Quatrelle was closed.

use quatrelle_model::thread::norm_id;
use serde::{Deserialize, Serialize};

use super::*;

/// The document of what is expected, and the most of it read back.
const BROUGHT_DOC: &str = "brought.json";
const BROUGHT_BYTES: u64 = 64 << 20;
/// As many as one gesture can send.
const BROUGHT_MAX: usize = 50_000;
/// How long a message is expected, in seconds: one can wait for its account to be connected.
const BROUGHT_FOR: i64 = 60 * 86_400;
/// The longest mark kept of a message, in characters.
const MARK_MAX: usize = 1_000;

/// Messages on their way into a folder where new mail is looked for, as the document has them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Brought {
    account: String,
    folder: String,
    /// What tells it there: [`mark`].
    mark: String,
    /// How many times it's expected with a number not known yet, and since when.
    times: u32,
    at: i64,
    /// The numbers its server gave the copies filed.
    uids: Vec<u32>,
}

/// How a message is expected.
#[derive(Clone, Debug, Default)]
pub(super) struct Awaited {
    times: u32,
    at: i64,
    uids: Vec<u32>,
}

impl Awaited {
    fn is_over(&self) -> bool {
        self.times == 0 && self.uids.is_empty()
    }
}

/// The same in memory, by account, folder and mark.
pub(super) type Expected = HashMap<(String, String, String), Awaited>;

/// What tells a message once it's in another account: its Message-ID, or without one (a server
/// may give it one) who wrote it, when and about what.
fn mark(id: &str, m: &Summary) -> String {
    let id = norm_id(id);
    let mark = if id.is_empty() { format!("={}|{}|{}", m.from.email.to_lowercase(), m.date, m.subject) } else { id };
    mark.chars().take(MARK_MAX).collect()
}

impl Session {
    /// Messages about to go into `folder` of `account`: expected there, if new mail is looked for
    /// in it. Written before they go.
    pub(in crate::session::mailboxes) fn expect_brought(&mut self, mail: &[Arc<Summary>], account: &str, folder: &str) {
        let looked_at = matches!(self.folder(account, folder).map(|f| f.role), Some(FolderRole::Inbox | FolderRole::Junk));
        if !looked_at || mail.is_empty() {
            return;
        }
        let at = self.clock.now;
        let all = self.brought();
        for m in mail {
            let e = all.entry((account.to_string(), folder.to_string(), mark(&m.message_id, m))).or_default();
            (e.times, e.at) = (e.times.saturating_add(1), at);
        }
        self.keep_brought();
    }

    /// Messages filed, each with its copy's id: where that id is the number the copy has in its
    /// folder (IMAP), that one alone is expected from now on, and another message of the same
    /// Message-ID is new mail. Asked while the originals are still listed.
    pub(in crate::session::mailboxes) fn brought_as(&mut self, filed: &[(MessageKey, String)], account: &str, folder: &str) {
        if self.brought().is_empty() || self.account(account).is_none_or(|a| a.config.is_api()) {
            return;
        }
        let known: Vec<(String, u32)> = filed
            .iter()
            .filter_map(|(k, id)| Some((self.folder_state(&k.account, &k.folder).find(k.uid).map(|m| mark(&m.message_id, m))?, id.parse().ok()?)))
            .collect();
        let mut changed = false;
        for (mark, uid) in known {
            let key = (account.to_string(), folder.to_string(), mark);
            // None left: it came in before its server's answer did.
            if let Some(e) = self.brought().get_mut(&key).filter(|e| e.times > 0) {
                e.times = e.times.saturating_sub(1);
                e.uids.push(uid);
                changed = true;
            }
        }
        if changed {
            self.keep_brought();
        }
    }

    /// Those of `mail` that `folder` of `account` has already, or is about to (the same marks).
    pub(super) fn already_there(&mut self, mail: &[Arc<Summary>], account: &str, folder: &str) -> HashSet<MessageKey> {
        let mut has: HashSet<String> = self.folder_state(account, folder).messages.iter().map(|m| mark(&m.message_id, m)).collect();
        has.extend(self.brought().keys().filter(|(a, f, _)| a == account && f == folder).map(|(_, _, m)| m.clone()));
        mail.iter().filter(|m| has.contains(&mark(&m.message_id, m))).map(|m| m.key.clone()).collect()
    }

    /// Messages that stayed where they were aren't expected any more.
    pub(in crate::session::mailboxes) fn not_brought(&mut self, stayed: &[MessageKey], account: &str, folder: &str) {
        if self.brought().is_empty() {
            return;
        }
        let marks: Vec<String> =
            stayed.iter().filter_map(|k| self.folder_state(&k.account, &k.folder).find(k.uid).map(|m| mark(&m.message_id, m))).collect();
        let mut gone = false;
        for m in marks {
            gone |= self.take_brought(account, folder, &m, None);
        }
        if gone {
            self.keep_brought();
        }
    }

    /// `arrived` in `folder` of `account`, without what moves and copies brought there: each
    /// accounts for one message.
    pub(crate) fn not_from_elsewhere(&mut self, account: &str, folder: &str, arrived: Vec<Summary>) -> Vec<Summary> {
        if arrived.is_empty() || self.brought().is_empty() {
            return arrived;
        }
        let mut gone = false;
        let new = arrived.into_iter().filter(|m| {
            // Its server may have given it a Message-ID it didn't have.
            let uid = Some(m.key.uid);
            let brought = self.take_brought(account, folder, &mark(&m.message_id, m), uid) || self.take_brought(account, folder, &mark("", m), uid);
            gone |= brought;
            !brought
        });
        let new = new.collect();
        if gone {
            self.keep_brought();
        }
        new
    }

    /// One message of `mark` less to expect: the copy numbered `uid`, else one whose number isn't
    /// known.
    fn take_brought(&mut self, account: &str, folder: &str, mark: &str, uid: Option<u32>) -> bool {
        let all = self.brought();
        let key = (account.to_string(), folder.to_string(), mark.to_string());
        let Some(e) = all.get_mut(&key) else { return false };
        match uid.and_then(|uid| e.uids.iter().position(|u| *u == uid)) {
            Some(i) => drop(e.uids.swap_remove(i)),
            None if e.times > 0 => e.times = e.times.saturating_sub(1),
            None => return false,
        }
        if e.is_over() {
            all.remove(&key);
        }
        true
    }

    /// What is expected, read when first asked for.
    fn brought(&mut self) -> &mut Expected {
        if self.work.transfers.brought.is_none() {
            let since = self.clock.now.saturating_sub(BROUGHT_FOR);
            let read = self.store.as_ref().map(|s| s.load_doc_within::<Vec<Brought>>(BROUGHT_DOC, BROUGHT_BYTES));
            let all = match read {
                Some(Ok(all)) => all,
                Some(Err(e)) => {
                    log::warn!("what moves brought wasn't read: {e}");
                    Vec::new()
                }
                None => Vec::new(),
            };
            let all = all.into_iter().map(|b| ((b.account, b.folder, b.mark), Awaited { times: b.times, at: b.at, uids: b.uids }));
            let all = all.filter(|(_, e)| e.at >= since && !e.is_over()).collect();
            self.work.transfers.brought = Some(all);
        }
        self.work.transfers.brought.get_or_insert_default()
    }

    /// Written, the oldest let go past the most kept.
    fn keep_brought(&mut self) {
        let Some(all) = &mut self.work.transfers.brought else { return };
        if all.len() > BROUGHT_MAX {
            let mut ages: Vec<i64> = all.values().map(|e| e.at).collect();
            ages.sort_unstable();
            let since = ages.get(ages.len().saturating_sub(BROUGHT_MAX)).copied().unwrap_or(i64::MIN);
            all.retain(|_, e| e.at >= since);
        }
        let of = |((account, folder, mark), e): (&(String, String, String), &Awaited)| Brought {
            account: account.clone(),
            folder: folder.clone(),
            mark: mark.clone(),
            times: e.times,
            at: e.at,
            uids: e.uids.clone(),
        };
        let doc: Vec<Brought> = all.iter().map(of).collect();
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(BROUGHT_DOC, &doc)
        {
            log::warn!("what moves brought wasn't kept: {e}");
        }
    }
}
