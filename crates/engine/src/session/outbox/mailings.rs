// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mail merges going from the Outbox: how many of their messages went, how many are left,
//! what the server said; stopped at the user's word; and how each ended, said once, not message
//! by message. The worker sends them a few at a time (`net/src/worker/send/outbox.rs`); the
//! sample mailbox, which has none, files them in its Sent folder here, one a second.

use std::collections::HashMap;
use std::sync::Mutex;

use quatrelle_store::{GOING, Mailing};

use super::*;

/// How long, in seconds, a merge the server asked to wait for waits before it's tried again; twice
/// as long each time it asks again, up to the most.
const WAIT: i64 = 60;
const WAIT_MAX: i64 = 900;

/// A mail merge in the Outbox, as the window says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutboxMerge {
    pub id: u64,
    pub account: String,
    /// Its subject as it was written, its fields by their names.
    pub subject: String,
    /// How many messages it has, how many went, and how many are still to go.
    pub of: usize,
    pub sent: usize,
    pub left: usize,
    /// Those the server refused, and those that may have gone: in the Outbox, each with why.
    pub refused: usize,
    pub unsure: usize,
    pub stopped: bool,
    /// When they go, when it's later (Unix seconds).
    pub not_before: i64,
    /// What the server said for the rest to wait: tried again in a while.
    pub waits: Option<String>,
}

/// When a merge the server asked to wait for is tried again.
struct Wait {
    why: String,
    /// `None`: not by itself (the sign-in was refused).
    at: Option<i64>,
    after: i64,
}

/// The session's side of the merges in the Outbox.
#[derive(Default)]
pub(crate) struct InOutbox {
    /// The sample mailbox's go one a second, for the window to show; all at once without one.
    pub(in crate::session) a_few_at_a_time: bool,
    /// What's written down of each, with its account.
    files: Vec<(String, Mailing)>,
    now: Vec<OutboxMerge>,
    /// Whether what's written down was looked for since the session opened.
    looked: bool,
    waits: HashMap<u64, Wait>,
    /// Those said to wait here for their time.
    said_here: HashSet<u64>,
    /// Their messages' rows in the Outbox, once read: their sources don't change.
    rows: Mutex<HashMap<(String, u64), Summary>>,
    sample_at: i64,
}

fn maybe_gone(item: &OutboxItem) -> bool {
    item.error.as_deref().is_some_and(|e| e.starts_with(MAYBE_GONE))
}

impl Session {
    /// The mail merges in the Outbox, some of their messages still to go or to be looked at.
    pub fn outbox_merges(&self) -> &[OutboxMerge] {
        &self.merges.outbox.now
    }

    /// What's written down of the merges read again with the Outbox ([`Session::refresh_outbox`]):
    /// nothing is read while there are none.
    pub(super) fn note_mailings(&mut self) {
        let any = self.outbox.iter().any(|(_, i)| i.batch.is_some());
        let mine = &self.merges.outbox;
        if !any && mine.files.is_empty() && mine.looked {
            return;
        }
        let Some(store) = self.store.clone() else { return };
        let accounts = self.accounts.iter().map(|a| a.config.id.clone());
        let files = accounts.flat_map(|a| store.outbox_mailings(&a).into_iter().filter(|m| m.ready).map(move |m| (a.clone(), m))).collect();
        (self.merges.outbox.files, self.merges.outbox.looked) = (files, true);
        let there: HashSet<(&str, u64)> = self.outbox.iter().map(|(a, i)| (a.as_str(), i.id)).collect();
        lock(&self.merges.outbox.rows).retain(|(a, id), _| there.contains(&(a.as_str(), *id)));
        self.count_mailings();
    }

    fn count_mailings(&mut self) {
        let now = self.merges.outbox.files.iter().map(|(account, m)| {
            let items = self.outbox.iter().filter(|(a, i)| a == account && i.batch.is_some_and(|b| b.id == m.id)).map(|(_, i)| i);
            let mut out =
                OutboxMerge { id: m.id, account: account.clone(), subject: m.subject.clone(), of: m.of, stopped: m.stopped, ..Default::default() };
            let mut there = 0usize;
            for item in items {
                there = there.saturating_add(1);
                let count = match item.error.as_deref() {
                    Some(e) if e.starts_with(REFUSED) => &mut out.refused,
                    Some(e) if e != GOING && e.starts_with(MAYBE_GONE) => &mut out.unsure,
                    _ => &mut out.left,
                };
                *count = count.saturating_add(1);
                out.not_before = out.not_before.max(item.not_before);
            }
            out.sent = m.of.saturating_sub(m.taken_out).saturating_sub(there);
            out.waits = self.merges.outbox.waits.get(&m.id).filter(|_| out.left > 0).map(|w| w.why.clone());
            out
        });
        self.merges.outbox.now = now.collect();
    }

    /// The merges with nothing left to go: how each ended said, once, then forgotten when none of
    /// its messages is in the Outbox any more.
    fn mailings_over(&mut self) {
        if self.merges.outbox.now.iter().all(|m| m.left > 0) {
            return;
        }
        let Some(store) = self.store.clone() else { return };
        for m in self.merges.outbox.now.clone().into_iter().filter(|m| m.left == 0) {
            let told = self.merges.outbox.files.iter().any(|(a, f)| *a == m.account && f.id == m.id && f.told);
            if !told {
                let (sent, of) = (m.sent.to_string(), m.of.to_string());
                log::info!("{}: mail merge over: {sent} of {of} sent, {} refused, {} may have gone", m.account, m.refused, m.unsure);
                match (still_there(&m), m.sent == m.of) {
                    (0, true) => self.notice_with("Mail merge: all {count} messages were sent", &[("count", &of)], false),
                    (0, false) => self.notice_with(
                        "Mail merge: {sent} of {of} messages were sent, the others were taken out of the Outbox",
                        &[("sent", &sent), ("of", &of)],
                        false,
                    ),
                    _ => self.notice_with(
                        "Mail merge: {sent} of {of} messages were sent, the others are in the Outbox, each with why",
                        &[("sent", &sent), ("of", &of)],
                        true,
                    ),
                }
            }
            self.merges.outbox.waits.remove(&m.id);
            if still_there(&m) == 0 {
                store.outbox_mailing_end(&m.account, m.id);
                self.merges.outbox.files.retain(|(a, f)| !(*a == m.account && f.id == m.id));
            } else if !told {
                if let Err(e) = store.outbox_mailing_change(&m.account, m.id, |f| f.told = true) {
                    log::warn!("{}: {e}", m.account);
                }
                for (_, f) in self.merges.outbox.files.iter_mut().filter(|(a, f)| *a == m.account && f.id == m.id) {
                    f.told = true;
                }
            }
        }
        self.count_mailings();
    }

    /// A merge just entered the Outbox whole: on its way.
    pub(in crate::session) fn mailing_begins(&mut self, account: &str, count: usize, not_before: i64) {
        if self.account(account).is_some_and(AccountState::is_local) {
            if !self.merges.outbox.a_few_at_a_time {
                while self.send_one_here() {}
                self.mailings_over();
            }
            return;
        }
        if not_before == 0 || self.server_may_have(account) {
            self.jobs.push(Job::FlushOutbox { account: account.to_string() });
        }
        if not_before > self.clock.now {
            let when = quatrelle_model::dates::full_time(not_before, &self.clock);
            self.notice_with("Mail merge: its {count} messages will be sent {when}", &[("count", &count.to_string()), ("when", &when)], false);
        }
    }

    /// The message `id` left the Outbox, sent or in its server's hands, and it was a merge's:
    /// counted, nothing said of it alone. `false`: it's no merge's.
    pub(in crate::session) fn mailing_went(&mut self, account: &str, id: u64) -> bool {
        let Some(at) = self.outbox.iter().position(|(a, i)| a == account && i.id == id && i.batch.is_some()) else { return false };
        // Out of the list alone: the Outbox isn't read again from the disk for each of hundreds.
        let before = self.outbox_rows();
        let (_, item) = self.outbox.remove(at);
        if let Some(b) = item.batch {
            self.merges.outbox.waits.remove(&b.id);
        }
        lock(&self.merges.outbox.rows).remove(&(account.to_string(), id));
        self.forget_opened_in(OUTBOX);
        self.outbox_rows_moved(&before);
        self.count_mailings();
        self.mailings_over();
        true
    }

    /// The message `id` of a merge stays in the Outbox: what's written with it now read again.
    /// `false`: it's no merge's.
    pub(in crate::session) fn mailing_kept(&mut self, account: &str, id: u64) -> bool {
        let Some((_, item)) = self.outbox.iter_mut().find(|(a, i)| a == account && i.id == id && i.batch.is_some()) else { return false };
        if let Some(now) = self.store.as_ref().and_then(|s| s.outbox_item(account, id)) {
            *item = now;
        }
        let here = item.not_before > self.clock.now && item.error.as_deref().is_some_and(|e| e.starts_with(KEPT_HERE));
        let (batch, at) = (item.batch.map(|b| b.id).unwrap_or_default(), item.not_before);
        // Said once for them all.
        if here && self.merges.outbox.said_here.insert(batch) {
            self.waits_here(at);
        }
        let before = self.outbox_rows();
        self.outbox_rows_moved(&before);
        self.count_mailings();
        self.mailings_over();
        true
    }

    /// The server asked for the rest of the merge `id` to wait, or the connection was lost
    /// ([`Event::MailingWaits`]): tried again in a while, unless it's the sign-in.
    pub(in crate::session) fn mailing_waits(&mut self, id: u64, error: &str, again: bool) {
        let after = self.merges.outbox.waits.get(&id).map_or(WAIT, |w| w.after.saturating_mul(2).min(WAIT_MAX));
        let at = again.then_some(self.clock.now.saturating_add(after));
        self.merges.outbox.waits.insert(id, Wait { why: error.to_string(), at, after });
        // One going as its merge was stopped didn't go after all: it's out of the Outbox.
        self.after_outbox_change();
        self.mailings_over();
    }

    /// The merges whose wait is over tried again; the sample mailbox's next message sent. Each
    /// frame ([`Session::tick`]).
    pub(in crate::session) fn mailings_due(&mut self) {
        // Those that ended while Quatrelle was closed.
        if !self.merges.outbox.now.is_empty() {
            self.mailings_over();
        }
        if self.merges.outbox.now.is_empty() {
            return;
        }
        let now = self.clock.now;
        let mut again: Vec<String> = Vec::new();
        for m in &self.merges.outbox.now {
            if let Some(w) = self.merges.outbox.waits.get_mut(&m.id).filter(|w| w.at.is_some_and(|at| at <= now)) {
                w.at = Some(now.saturating_add(w.after));
                if !again.contains(&m.account) {
                    again.push(m.account.clone());
                }
            }
        }
        self.jobs.extend(again.into_iter().map(|account| Job::FlushOutbox { account }));
        if self.merges.outbox.a_few_at_a_time && self.merges.outbox.sample_at != now {
            self.merges.outbox.sample_at = now;
            self.send_one_here();
        }
    }

    /// The next message of a merge from an account with no server (the sample mailbox) filed in its
    /// Sent folder, as an ordinary one sent from there is.
    fn send_one_here(&mut self) -> bool {
        let waiting = |i: &OutboxItem| i.batch.is_some() && i.error.is_none();
        let next = self.outbox.iter().find(|(a, i)| waiting(i) && self.account(a).is_some_and(AccountState::is_local)).cloned();
        let (Some((account, item)), Some(store)) = (next, self.store.clone()) else { return false };
        let folder = item.sent_folder.as_ref().filter(|_| item.options.copy != quatrelle_model::SentCopy::None);
        let sent = match (store.outbox_raw(&account, item.id), folder) {
            (None, _) => Err(CmdError::Failed("the message is gone".into())),
            (Some(raw), Some(folder)) => self.file_locally(&account, folder, &raw, true).map(|_| ()),
            (Some(_), None) => Ok(()),
        };
        let sent = sent.and_then(|()| store.outbox_remove(&account, item.id).map_err(CmdError::from));
        if let Err(e) = sent {
            log::warn!("{account}: a message of a mail merge wasn't sent: {e}");
            let _ = store.outbox_change(&account, item.id, |i| {
                i.error = Some(format!("{REFUSED}{e}"));
                true
            });
            self.mailing_kept(&account, item.id);
            // (One that can't even be marked isn't tried over and over.)
            return self.outbox.iter().any(|(a, i)| *a == account && i.id == item.id && i.error.is_some());
        }
        self.mailing_went(&account, item.id)
    }

    /// Stop the mail merge `id` (the only one, without): what hasn't gone never does. One being
    /// sent just now may have gone, and is counted once the server says.
    pub fn stop_mailing(&mut self, id: Option<u64>) -> CmdResult {
        let going: Vec<OutboxMerge> =
            self.outbox_merges().iter().filter(|m| m.left > 0 && !m.stopped && id.is_none_or(|id| m.id == id)).cloned().collect();
        let [m] = going.as_slice() else {
            let why = if going.is_empty() { "no mail merge is going" } else { "say which mail merge to stop" };
            return Err(CmdError::Disabled(why.into()));
        };
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("no mail cache".into()))?;
        let stopped = store.outbox_mailing_stop(&m.account, m.id, maybe_gone).map_err(|e| CmdError::Failed(format!("{NOT_DELETED}: {e}")))?;
        log::info!("{}: mail merge stopped, {stopped} messages not sent", m.account);
        if self.account(&m.account).is_some_and(AccountState::is_local) {
            store.outbox_clear_stopped(&m.account, false);
        } else {
            // Its worker clears them away, and takes back those its server has.
            self.jobs.push(Job::FlushOutbox { account: m.account.clone() });
        }
        self.after_outbox_change();
        self.mailings_over();
        Ok(serde_json::json!({ "stopped": m.id, "notSent": stopped }))
    }

    /// The user took messages out of the Outbox: those of a merge counted as such.
    pub(super) fn mailings_taken_out(&mut self, taken: &[(String, OutboxItem)]) {
        let Some(store) = self.store.clone() else { return };
        for (account, batch) in taken.iter().filter_map(|(a, i)| Some((a, i.batch?))) {
            if let Err(e) = store.outbox_mailing_change(account, batch.id, |m| m.taken_out = m.taken_out.saturating_add(1)) {
                log::warn!("{account}: {e}");
            }
        }
    }

    /// Mail merges cut short as they went into the Outbox, when Quatrelle stopped: cleared away,
    /// and said. To be called once as the window opens (never by a program beside it, which would
    /// clear one it's making).
    pub fn drop_unfinished_merges(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for account in self.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            for m in store.outbox_drop_unready(&account) {
                log::warn!("{account}: a mail merge of {} messages was cut short before any was sent; cleared away", m.of);
                self.notice_with(
                    "The mail merge “{subject}” was cut short before it was ready: nothing of it was sent",
                    &[("subject", &m.subject)],
                    true,
                );
            }
        }
    }

    /// The row of a merge's message `item` in the Outbox, kept once read.
    pub(super) fn mailing_row(&self, account: &str, item: &OutboxItem, read: impl FnOnce() -> Summary) -> Summary {
        if item.batch.is_none() {
            return read();
        }
        let key = (account.to_string(), item.id);
        if let Some(row) = lock(&self.merges.outbox.rows).get(&key) {
            return row.clone();
        }
        let row = read();
        lock(&self.merges.outbox.rows).insert(key, row.clone());
        row
    }
}

fn still_there(m: &OutboxMerge) -> usize {
    m.refused.saturating_add(m.unsure)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
