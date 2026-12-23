// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what was sent to other accounts from a Gmail account that keeps it (one without a
//! Trash folder here, so nothing is deleted from it for good). A rule run again meets the same
//! messages: what went is written down, by its mark and the number its copy was given, so that new
//! mail costs a look in memory, whatever the size of the folder it goes to. That folder's list is read
//! only for a message that went there already, to see whether its copy is still there: deleted since,
//! it goes again; where that can't be told (not listed yet, or older than the list goes), it doesn't.

use super::brought::mark;
use super::*;

/// The document of what was sent, and the most of it read back.
const SENT_DOC: &str = "sent-on.json";
const SENT_BYTES: u64 = 32 << 20;
/// The most messages remembered, for all the folders: past them, the first sent are forgotten.
const SENT_MAX: usize = 20_000;

/// One message sent, as the document has it, the first sent first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sent {
    account: String,
    folder: String,
    mark: String,
    /// The number of its copy there, when it is known.
    uid: Option<u32>,
}

/// The same in memory: by account, folder and mark, with when it was sent (a count, not a time).
#[derive(Debug, Default)]
pub(super) struct SentOn {
    all: HashMap<(String, String, String), (u64, Option<u32>)>,
    last: u64,
}

impl SentOn {
    fn note(&mut self, place: (String, String, String), uid: Option<u32>) {
        self.last = self.last.saturating_add(1);
        self.all.insert(place, (self.last, uid));
    }

    /// Those remembered, the first sent first, past the most let go.
    fn listed(&mut self) -> Vec<Sent> {
        let mut all: Vec<(&(String, String, String), &(u64, Option<u32>))> = self.all.iter().collect();
        all.sort_unstable_by_key(|(_, (n, _))| *n);
        let over = all.len().saturating_sub(SENT_MAX);
        let kept = all.into_iter().skip(over);
        let kept: Vec<Sent> = kept
            .map(|((account, folder, mark), (_, uid))| Sent { account: account.clone(), folder: folder.clone(), mark: mark.clone(), uid: *uid })
            .collect();
        if over > 0 {
            *self = SentOn::default();
            kept.iter().for_each(|s| self.note((s.account.clone(), s.folder.clone(), s.mark.clone()), s.uid));
        }
        kept
    }
}

impl Session {
    /// Messages `filed` in `folder` of `account` (each with its copy's number), which stay where they were
    /// all the same. Asked while they are listed.
    pub(super) fn note_sent_on(&mut self, filed: &[(MessageKey, Option<u32>)], account: &str, folder: &str) {
        let marks: Vec<(String, Option<u32>)> = filed
            .iter()
            .filter_map(|(k, uid)| Some((self.folder_state(&k.account, &k.folder).find(k.uid).map(|m| mark(&m.message_id, m))?, *uid)))
            .collect();
        if marks.is_empty() {
            return;
        }
        let sent = self.sent_on();
        for (mark, uid) in marks {
            sent.note((account.to_string(), folder.to_string(), mark), uid);
        }
        let doc = sent.listed();
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(SENT_DOC, &doc)
        {
            log::warn!("what was sent on wasn't kept: {e}");
        }
    }

    /// Those of `mail` that went to `folder` of `account` before, still there as far as can be told.
    pub(super) fn already_there(&mut self, mail: &[Arc<Summary>], account: &str, folder: &str) -> HashSet<MessageKey> {
        let sent = self.sent_on();
        let place = |m: &Summary| (account.to_string(), folder.to_string(), mark(&m.message_id, m));
        let met: Vec<(&Arc<Summary>, Option<u32>)> = mail.iter().filter_map(|m| Some((m, sent.all.get(&place(m))?.1))).collect();
        if met.is_empty() {
            return HashSet::new();
        }
        // An account whose mail is on this computer only lists all of it.
        let whole = self.account(account).is_some_and(|a| a.is_local() || a.config.pop.is_some());
        let list = self.folder_state(account, folder);
        let (numbers, next): (HashSet<u32>, u32) = (list.messages.iter().map(|m| m.key.uid).collect(), list.uid_next);
        let cut = !whole && (list.window == 0 || list.messages.len() >= list.window);
        let oldest = list.messages.iter().map(|m| m.received_at()).min().filter(|_| cut);
        // By its mark, one whose number was never known.
        let marks: HashSet<String> =
            if met.iter().all(|(_, uid)| uid.is_some()) { HashSet::new() } else { list.messages.iter().map(|m| mark(&m.message_id, m)).collect() };
        // How far back the list goes: the days kept here, and the oldest it has when it isn't whole.
        let days = if whole { 0 } else { i64::from(self.prefs.keep_days) };
        let since = if days > 0 { self.clock.now.saturating_sub(days.saturating_mul(86_400)) } else { i64::MIN };
        let there = |m: &Summary, uid: Option<u32>| {
            let listed = uid.map_or_else(|| marks.contains(&mark(&m.message_id, m)), |uid| uid >= next || numbers.contains(&uid));
            listed || m.received_at() < since || oldest.is_some_and(|t| m.received_at() < t)
        };
        met.into_iter().filter(|(m, uid)| there(m, *uid)).map(|(m, _)| m.key.clone()).collect()
    }

    /// What was sent on, read when first asked for.
    fn sent_on(&mut self) -> &mut SentOn {
        if self.work.transfers.sent.is_none() {
            let read = self.store.as_ref().map(|s| s.load_doc_within::<Vec<Sent>>(SENT_DOC, SENT_BYTES));
            let all = match read {
                Some(Ok(all)) => all,
                Some(Err(e)) => {
                    log::warn!("what was sent on wasn't read: {e}");
                    Vec::new()
                }
                None => Vec::new(),
            };
            let mut sent = SentOn::default();
            all.into_iter().for_each(|s| sent.note((s.account, s.folder, s.mark), s.uid));
            self.work.transfers.sent = Some(sent);
        }
        self.work.transfers.sent.get_or_insert_default()
    }
}
