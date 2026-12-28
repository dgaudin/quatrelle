// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mail merges going from the Outbox: how many of their messages went, how many are left or
//! in their server's hands until their time, what the server said; stopped at the user's word; and
//! how each ended, said once, not message by message. What became of each message is what's
//! written down of it ([`quatrelle_store::Mailing`]), never what's missing. The worker sends them
//! a few at a time (`net/src/worker/send/merges.rs`); the sample mailbox, which has none, files
//! them in its Sent folder here.

use std::collections::HashMap;

use quatrelle_store::{GOING, Left, Mailing};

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
    /// How many messages it has, how many went, and how many are still to go from here.
    pub of: usize,
    pub sent: usize,
    pub left: usize,
    /// Those its server has, to send at their time; and those asked back from it, the merge
    /// stopped, that it hasn't answered for.
    pub held: usize,
    pub asked_back: usize,
    /// Those the server refused, and those that may have gone: in the Outbox, each with why.
    pub refused: usize,
    pub unsure: usize,
    /// Those its server had and that couldn't be taken back from it: they may still go.
    pub may_go: usize,
    pub stopped: bool,
    /// When they go, when it's later (Unix seconds).
    pub not_before: i64,
    /// What the server said for the rest to wait: tried again in a while, unless it's
    /// `given_up`, until the account connects again or it's asked to.
    pub waits: Option<String>,
    pub given_up: bool,
}

impl OutboxMerge {
    /// Some of its messages may still go, or come back.
    pub fn is_going(&self) -> bool {
        self.left > 0 || self.held > 0 || self.asked_back > 0
    }

    pub fn can_stop(&self) -> bool {
        !self.stopped && (self.left > 0 || self.held > 0)
    }
}

/// When a merge the server asked to wait for is tried again.
struct Wait {
    why: String,
    /// `None`: not by itself (the sign-in, or the sender, was refused).
    at: Option<i64>,
    after: i64,
}

/// The session's side of the merges in the Outbox.
#[derive(Default)]
pub(crate) struct InOutbox {
    /// What's written down of each, with its account.
    files: Vec<(String, Mailing)>,
    now: Vec<OutboxMerge>,
    /// Whether what's written down was looked for since the session opened.
    looked: bool,
    waits: HashMap<u64, Wait>,
    /// Those said to wait here for their time.
    said_here: HashSet<u64>,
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
        self.count_mailings();
    }

    fn count_mailings(&mut self) {
        let now = self.merges.outbox.files.iter().map(|(account, m)| {
            let mut out = OutboxMerge {
                id: m.id,
                account: account.clone(),
                subject: m.subject.clone(),
                of: m.of,
                sent: m.count(Left::Sent),
                held: m.count(Left::Held),
                asked_back: m.count(Left::AskedBack),
                may_go: m.count(Left::MayGo),
                stopped: m.stopped,
                ..Default::default()
            };
            for (_, item) in self.outbox.iter().filter(|(a, i)| a == account && merge_of(i) == Some(m.id)) {
                let count = match item.error.as_deref() {
                    Some(e) if e.starts_with(REFUSED) => &mut out.refused,
                    Some(e) if e != GOING && e.starts_with(MAYBE_GONE) => &mut out.unsure,
                    _ => &mut out.left,
                };
                *count = count.saturating_add(1);
                out.not_before = out.not_before.max(item.not_before);
            }
            if out.held > 0 {
                out.not_before = m.at;
            }
            if let Some(w) = self.merges.outbox.waits.get(&m.id).filter(|_| out.is_going()) {
                (out.waits, out.given_up) = (Some(w.why.clone()), w.at.is_none());
            }
            out
        });
        self.merges.outbox.now = now.collect();
    }

    /// The merges with nothing left to go: how each ended said, once, then forgotten when none of
    /// its messages is in the Outbox any more.
    fn mailings_over(&mut self) {
        if self.merges.outbox.now.iter().all(OutboxMerge::is_going) {
            return;
        }
        let Some(store) = self.store.clone() else { return };
        for m in self.merges.outbox.now.clone().into_iter().filter(|m| !m.is_going()) {
            let is = |(a, f): &(String, Mailing)| *a == m.account && f.id == m.id;
            let told = self.merges.outbox.files.iter().any(|f| is(f) && f.1.told);
            if !told {
                self.mailing_ended(&m);
            }
            self.merges.outbox.waits.remove(&m.id);
            // Those there say why; nothing more is said of the merge.
            let there = m.refused.saturating_add(m.unsure) > 0;
            let ended = !there && store.outbox_mailing_end(&m.account, m.id);
            if !ended
                && !told
                && let Err(e) = store.outbox_mailing_told(&m.account, m.id)
            {
                log::warn!("{}: {e}", m.account);
            }
            if there {
                self.merges.outbox.files.iter_mut().filter(|f| is(f)).for_each(|(_, f)| f.told = true);
            } else {
                self.merges.outbox.files.retain(|f| !is(f));
            }
        }
        self.count_mailings();
    }

    /// How the merge `m` ended, said.
    fn mailing_ended(&mut self, m: &OutboxMerge) {
        let (sent, of) = (m.sent.to_string(), m.of.to_string());
        log::info!("{}: mail merge over: {sent} of {of} sent, {} refused, {} may have gone, {} may go", m.account, m.refused, m.unsure, m.may_go);
        if m.sent == m.of && m.of == 1 {
            return self.notice("Mail merge: its message was sent", false);
        }
        if m.sent == m.of {
            return self.notice_with("Mail merge: all {count} messages were sent", &[("count", &of)], false);
        }
        if m.may_go > 0 {
            let count = m.may_go.to_string();
            return self.notice_with(
                "Mail merge: {sent} of {of} messages were sent, and the server may still send {count} more; check the account's Outbox and Sent Items",
                &[("sent", &sent), ("of", &of), ("count", &count)],
                true,
            );
        }
        let counts = [("sent", sent.as_str()), ("of", of.as_str())];
        if m.refused > 0 || m.unsure > 0 {
            self.notice_with("Mail merge: {sent} of {of} messages were sent, the others are in the Outbox, each with why", &counts, true);
        } else {
            self.notice_with("Mail merge: {sent} of {of} messages were sent, the others were taken out of the Outbox", &counts, false);
        }
    }

    /// A merge just entered the Outbox whole: on its way.
    pub(in crate::session) fn mailing_begins(&mut self, account: &str, count: usize, not_before: i64) {
        if self.account(account).is_some_and(AccountState::is_local) {
            self.send_mailings_here(account);
            return self.mailings_over();
        }
        if not_before == 0 || self.server_may_have(account) {
            self.jobs.push(Job::FlushOutbox { account: account.to_string() });
        }
        if not_before > self.clock.now {
            let when = quatrelle_model::dates::full_time(not_before, &self.clock);
            match count {
                1 => self.notice_with("Mail merge: its message will be sent {when}", &[("when", &when)], false),
                _ => {
                    self.notice_with("Mail merge: its {count} messages will be sent {when}", &[("count", &count.to_string()), ("when", &when)], false)
                }
            }
        }
    }

    /// Something became of the message `id` of a merge: it went, its server has it, it's refused
    /// or waits. What's kept of it, and of its merge, read again; nothing is said of it alone.
    /// `false`: it's no merge's (or one nothing is written down of any more).
    pub(in crate::session) fn mailing_moved(&mut self, account: &str, id: u64) -> bool {
        let Some(at) = self.outbox.iter().position(|(a, i)| a == account && i.id == id) else { return false };
        let Some(mailing) = self.outbox.get(at).and_then(|(_, i)| merge_of(i)) else { return false };
        let Some(store) = self.store.clone() else { return false };
        let Some(now) = store.outbox_mailing(account, mailing) else { return false };
        let before = self.outbox_rows();
        // The message alone: the Outbox isn't read again from the disk for each of hundreds.
        match store.outbox_item(account, id) {
            Some(item) => {
                let here = item.not_before > self.clock.now && item.error.as_deref().is_some_and(|e| e.starts_with(KEPT_HERE));
                // Said once for them all.
                if here && self.merges.outbox.said_here.insert(mailing) {
                    self.waits_here(item.not_before);
                }
                if let Some((_, i)) = self.outbox.get_mut(at) {
                    *i = item;
                }
            }
            None => {
                self.outbox.remove(at);
                self.forget_opened_in(OUTBOX);
                self.merges.outbox.waits.remove(&mailing);
            }
        }
        if let Some((_, f)) = self.merges.outbox.files.iter_mut().find(|(a, f)| a == account && f.id == mailing) {
            *f = now;
        }
        self.outbox_rows_moved(&before);
        self.count_mailings();
        self.mailings_over();
        true
    }

    /// What's written down of the merges changed ([`Event::MailingsChanged`]).
    pub(in crate::session) fn mailings_changed(&mut self) {
        self.after_outbox_change();
        self.mailings_over();
    }

    /// The server asked for the rest of the merge `id` to wait, or the connection was lost
    /// ([`Event::MailingWaits`]): tried again in a while, unless it won't be for the asking.
    pub(in crate::session) fn mailing_waits(&mut self, id: u64, error: &str, again: bool) {
        let before = self.merges.outbox.waits.get(&id);
        let (first, gave_up) = (before.is_none(), before.is_some_and(|w| w.at.is_none()));
        let after = before.map_or(WAIT, |w| w.after.saturating_mul(2).min(WAIT_MAX));
        let at = again.then_some(self.clock.now.saturating_add(after));
        self.merges.outbox.waits.insert(id, Wait { why: error.to_string(), at, after });
        self.mailings_changed();
        let Some(m) = self.merges.outbox.now.iter().find(|m| m.id == id && m.is_going()).cloned() else { return };
        if !again && !gave_up {
            let count = m.left.saturating_add(m.asked_back).to_string();
            self.notice_with(
                "Mail merge waiting, {count} of its messages in the Outbox; it doesn't go on by itself: {error}",
                &[("count", &count), ("error", error)],
                true,
            );
        } else if m.asked_back > 0 && first {
            let count = m.asked_back.to_string();
            self.notice_with(
                "Mail merge: the server hasn't given back {count} of its messages yet, which may still be sent; it's asked again as soon as it answers",
                &[("count", &count)],
                true,
            );
        }
    }

    /// The merges whose wait is over tried again. Each frame ([`Session::tick`]).
    pub(in crate::session) fn mailings_due(&mut self) {
        if self.merges.outbox.now.is_empty() {
            return;
        }
        // Those that ended while Quatrelle was closed.
        self.mailings_over();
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
    }

    /// The messages of the merges of `account`, which has no server (the sample mailbox), filed in
    /// its Sent folder, as an ordinary one sent from there is.
    fn send_mailings_here(&mut self, account: &str) {
        let Some(store) = self.store.clone() else { return };
        let waiting: Vec<OutboxItem> =
            self.outbox.iter().filter(|(a, i)| a == account && i.batch.is_some() && i.error.is_none()).map(|(_, i)| i.clone()).collect();
        for item in waiting {
            let folder = item.sent_folder.as_ref().filter(|_| item.options.copy != quatrelle_model::SentCopy::None);
            let sent = match (store.outbox_raw(account, item.id), folder) {
                (None, _) => Err(CmdError::Failed("the message is gone".into())),
                (Some(raw), Some(folder)) => self.file_locally(account, folder, &raw, true).map(|_| ()),
                (Some(_), None) => Ok(()),
            };
            if let Err(e) = sent.and_then(|()| store.outbox_left(account, item.id, Left::Sent).map_err(CmdError::from)) {
                log::warn!("{account}: a message of a mail merge wasn't sent: {e}");
                let _ = store.outbox_change(account, item.id, |i| {
                    i.error = Some(format!("{REFUSED}{e}"));
                    true
                });
            }
            self.mailing_moved(account, item.id);
        }
    }

    /// Stop the mail merge `id` (the only one, without): what hasn't gone never does, and what its
    /// server has until its time is asked back. One being sent just now may have gone, and is
    /// counted once the server says.
    pub fn stop_mailing(&mut self, id: Option<u64>) -> CmdResult {
        let going: Vec<OutboxMerge> = self.outbox_merges().iter().filter(|m| m.can_stop() && id.is_none_or(|id| m.id == id)).cloned().collect();
        let [m] = going.as_slice() else {
            let why = if going.is_empty() { "no mail merge is going" } else { "say which mail merge to stop" };
            return Err(CmdError::Disabled(why.into()));
        };
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("no mail cache".into()))?;
        let (out, back) = store.outbox_mailing_stop(&m.account, m.id).map_err(|e| CmdError::Failed(format!("{NOT_DELETED}: {e}")))?;
        log::info!("{}: mail merge stopped, {out} messages not sent, {back} asked back from the server", m.account);
        self.merges.outbox.waits.remove(&m.id);
        if self.server_may_have(&m.account) {
            // Its worker takes them back.
            self.jobs.push(Job::FlushOutbox { account: m.account.clone() });
        }
        self.mailings_changed();
        Ok(serde_json::json!({ "stopped": m.id, "notSent": out, "askedBack": back }))
    }

    /// What Quatrelle stopping left of mail merges cleared away: those cut short as they went into
    /// the Outbox, which is said. To be called once as the window opens (never by a program beside
    /// it, which would clear one it's making).
    pub fn drop_unfinished_merges(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for account in self.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            for m in store.outbox_tidy_mailings(&account) {
                log::warn!("{account}: a mail merge of {} messages was cut short before any was sent; cleared away", m.of);
                self.notice_with(
                    "The mail merge “{subject}” was cut short before it was ready: nothing of it was sent",
                    &[("subject", &m.subject)],
                    true,
                );
            }
        }
    }
}

/// The merge `item` is of.
fn merge_of(item: &OutboxItem) -> Option<u64> {
    item.batch.as_ref().map(|b| b.id)
}
