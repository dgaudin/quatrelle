// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what a move or a copy between accounts brings into an Inbox isn't new mail there.
//! It isn't announced again, and no rule takes it on: two rules that send mail to each other's
//! account would pass a message round for ever. What is expected is kept on disk: a message on
//! its way may arrive after Quatrelle was closed.
//!
//! The same message may also come in by itself (written to both addresses): only the number its
//! server gave the copy tells the two apart, and that is known with the answer. What comes in
//! once a copy was handed over and before its answer waits for it: announced and given to the
//! rules when it isn't the copy, left alone when it is. So nothing is lost, and no rule takes a
//! copy on.
//!
//! Behind a web API the number is one given here to the id the server answered. Were it to list the
//! copy under another id, the copy would pass for other mail, and two rules would never be done with it:
//! until that number is seen, what comes in waits as well, and past [`SEEN_WITHIN`] it is announced
//! and given to no rule.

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

/// The most messages of one mark held back until an answer comes: past them, one isn't announced.
const HELD_MAX: usize = 1_000;

/// How long a web API has to list a copy under the id it answered, in seconds: its folder is read
/// again right after the answer.
const SEEN_WITHIN: i64 = 600;

/// Messages on their way into a folder where new mail is looked for, as the document has them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Brought {
    account: String,
    folder: String,
    /// What tells it there: [`mark`].
    mark: String,
    /// How many copies are there, or perhaps, with a number nobody knows, and since when.
    times: u32,
    at: i64,
    /// The numbers its server gave the copies filed.
    uids: Vec<u32>,
    /// The originals whose copies have no answer yet ([`MessageKey::to_id`]).
    asked: Vec<String>,
    /// The numbers of what came in meanwhile ([`Awaited::held`]).
    held: Vec<u32>,
}

/// How a message is expected.
#[derive(Clone, Debug, Default)]
struct Awaited {
    times: u32,
    at: i64,
    uids: Vec<u32>,
    asked: Vec<MessageKey>,
    /// Those of this mark that came in while a copy handed over had no answer: one of them may be
    /// it. Neither announced nor given to a rule until the answer says which, then new mail for
    /// those that aren't.
    held: Vec<u32>,
}

impl Awaited {
    fn is_over(&self) -> bool {
        self.times == 0 && self.uids.is_empty() && self.asked.is_empty() && self.held.is_empty()
    }

    /// What was held back at `place` let go, as other mail for `sure` or as what may be a copy.
    fn free(&mut self, place: &Place, sure: bool, freed: &mut Vec<Freed>) {
        freed.extend(std::mem::take(&mut self.held).into_iter().map(|uid| Freed { place: place.clone(), uid, sure }));
    }
}

/// An account, a folder of it and a mark.
type Place = (String, String, String);

/// The same in memory, and where the copies of each original are expected.
#[derive(Debug, Default)]
pub(super) struct Expected {
    all: HashMap<Place, Awaited>,
    of: HashMap<MessageKey, Vec<Place>>,
}

/// A message held back that is nobody's copy: new mail there, to be taken in as such. Not `sure`:
/// one of several, a copy among them with a number nobody knows; announced, but no rule takes it.
#[derive(Debug)]
pub(super) struct Freed {
    place: Place,
    uid: u32,
    sure: bool,
}

/// What is known of the copy of a message, once its answer came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session::mailboxes) enum Copied {
    /// It has this number in its folder's list.
    As(u32),
    /// It is there, or will be, under a number nobody knows.
    There,
    /// It may be there: nobody will say.
    Perhaps,
    /// There is none.
    Not,
}

impl Expected {
    fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn expect(&mut self, key: &MessageKey, place: Place, at: i64) {
        let e = self.all.entry(place.clone()).or_default();
        e.at = at;
        e.asked.push(key.clone());
        self.of.entry(key.clone()).or_default().push(place);
    }

    /// The answer for the copy of `key` into `account` (into this folder of it, when one is
    /// named). What was held back for it alone and isn't it goes in `freed`; whether one was
    /// expected. `api`: the number is one of an id, still to be seen ([`SEEN_WITHIN`]).
    fn answered(&mut self, key: &MessageKey, to: (&str, Option<&str>, bool), copied: Copied, now: i64, freed: &mut Vec<Freed>) -> bool {
        let (account, folder, api) = to;
        let Some(places) = self.of.get_mut(key) else { return false };
        let Some(i) = places.iter().position(|(a, f, _)| a == account && folder.is_none_or(|x| x == f)) else { return false };
        let place = places.swap_remove(i);
        if places.is_empty() {
            self.of.remove(key);
        }
        let Some(e) = self.all.get_mut(&place) else { return false };
        if let Some(i) = e.asked.iter().position(|k| k == key) {
            e.asked.swap_remove(i);
        }
        match copied {
            // In already, held back: that was it.
            Copied::As(uid) => match e.held.iter().position(|u| *u == uid) {
                Some(i) => drop(e.held.remove(i)),
                None => {
                    e.uids.push(uid);
                    e.at = now;
                }
            },
            // The one held is it; of several, or when there may be none, nobody knows which.
            Copied::There if e.held.len() == 1 => e.held.clear(),
            Copied::There | Copied::Perhaps if !e.held.is_empty() => {
                e.free(&place, false, freed);
            }
            Copied::There => e.times = e.times.saturating_add(1),
            Copied::Perhaps | Copied::Not => {}
        }
        if e.asked.is_empty() && !(api && !e.uids.is_empty()) {
            e.free(&place, true, freed);
        }
        if e.is_over() {
            self.all.remove(&place);
        }
        true
    }

    /// Those held back until a number is seen that nobody saw in time.
    fn unseen(&mut self, now: i64, freed: &mut Vec<Freed>) {
        for (place, e) in &mut self.all {
            if e.asked.is_empty() && now.saturating_sub(e.at) >= SEEN_WITHIN {
                e.free(place, false, freed);
            }
        }
    }

    /// Whether the message numbered `uid` that came in at `place` is a copy brought there, or may be:
    /// held back then, while one that is there has no answer (`unsaid` says so of an original), or one
    /// has a number `api` hasn't shown yet.
    fn takes(&mut self, place: &Place, uid: u32, api: bool, unsaid: impl Fn(&MessageKey) -> bool, freed: &mut Vec<Freed>) -> bool {
        let Some(e) = self.all.get_mut(place) else { return false };
        if let Some(i) = e.uids.iter().position(|u| *u == uid) {
            e.uids.swap_remove(i);
            if e.asked.is_empty() && e.uids.is_empty() {
                e.free(place, true, freed);
            }
        } else if e.held.contains(&uid) {
            return true;
        } else if e.asked.iter().any(unsaid) || (api && !e.uids.is_empty()) {
            if e.held.len() < HELD_MAX {
                e.held.push(uid);
            }
        } else if e.times > 0 {
            e.times = e.times.saturating_sub(1);
        } else {
            return false;
        }
        if e.is_over() {
            self.all.remove(place);
        }
        true
    }
}

/// What tells a message once it's in another account: its Message-ID, or without one (a server
/// may give it one) who wrote it, when and about what.
pub(super) fn mark(id: &str, m: &Summary) -> String {
    let id = norm_id(id);
    let mark = if id.is_empty() { format!("={}|{}|{}", m.from.email.to_lowercase(), m.date, m.subject) } else { id };
    mark.chars().take(MARK_MAX).collect()
}

/// Its marks: its server may have given it a Message-ID it didn't have.
fn marks(m: &Summary) -> [String; 2] {
    [mark(&m.message_id, m), mark("", m)]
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
            all.expect(&m.key, (account.to_string(), folder.to_string(), mark(&m.message_id, m)), at);
        }
        self.keep_brought();
    }

    /// Messages of an account whose copies into `account` (into this `folder` of it, when one is
    /// named) had their answer: from now on a copy is expected by its number alone, and another
    /// message of the same Message-ID is new mail, even come in before the answer did.
    pub(in crate::session::mailboxes) fn brought_as(
        &mut self,
        said: impl IntoIterator<Item = (MessageKey, Copied)>,
        account: &str,
        folder: Option<&str>,
    ) {
        if self.brought().is_empty() {
            return;
        }
        let (mut changed, mut freed) = (false, Vec::new());
        let (now, api) = (self.clock.now, self.account(account).is_some_and(|a| a.config.is_api()));
        let all = self.brought();
        for (key, copied) in said {
            changed |= all.answered(&key, (account, folder, api), copied, now, &mut freed);
        }
        self.work.transfers.freed.extend(freed);
        if changed {
            self.keep_brought();
        }
    }

    /// The transfers a stop cut short were taken up again: of what else was on its way (put back
    /// from Archives), no answer will come.
    pub(super) fn brought_unanswered(&mut self) {
        let asked: Vec<(MessageKey, Vec<Place>)> = self.brought().of.iter().map(|(k, p)| (k.clone(), p.clone())).collect();
        for (key, places) in asked {
            let going = |s: &Session| s.leaving.contains_key(&key) || s.work.transfers.lots.values().any(|m| m.keys.contains(&key));
            if !going(self) {
                places.iter().for_each(|(a, f, _)| self.brought_as([(key.clone(), Copied::There)], a, Some(f)));
            }
        }
    }

    /// `arrived` in `folder` of `account`, without what moves and copies brought there, nor what
    /// they may have: each accounts for one message.
    pub(crate) fn not_from_elsewhere(&mut self, account: &str, folder: &str, arrived: Vec<Summary>) -> Vec<Summary> {
        if arrived.is_empty() || self.brought().is_empty() {
            return arrived;
        }
        let Some(mut all) = self.work.transfers.brought.take() else { return arrived };
        let unsaid = |key: &MessageKey| self.may_be_there(key, account, folder);
        let api = self.account(account).is_some_and(|a| a.config.is_api());
        let (mut gone, mut freed) = (false, Vec::new());
        let new = arrived.into_iter().filter(|m| {
            let place = |mark| (account.to_string(), folder.to_string(), mark);
            let brought = marks(m).into_iter().any(|mark| all.takes(&place(mark), m.key.uid, api, unsaid, &mut freed));
            gone |= brought;
            !brought
        });
        let new = new.collect();
        self.work.transfers.brought = Some(all);
        self.work.transfers.freed.extend(freed);
        if gone {
            self.keep_brought();
        }
        new
    }

    /// Whether the copy of `key` may be in `folder` of `account` though no answer came yet: its lot is
    /// being filed there, or was with the answer lost. One not handed over isn't there: what comes in
    /// is other mail. True when nothing here says how far it is (put back from Archives, or a
    /// transfer not taken up again yet).
    fn may_be_there(&self, key: &MessageKey, account: &str, folder: &str) -> bool {
        let t = &self.work.transfers;
        let of = |m: &Moving| m.gesture.to == account && m.gesture.folder == folder && m.keys.contains(key);
        let mut lots = t.lots.iter().filter(|(_, m)| of(m)).peekable();
        lots.peek().is_none() || lots.any(|(id, m)| m.unanswered || t.filing.get(account) == Some(id))
    }

    /// What was held back and is nobody's copy, taken in as the new mail it was all along.
    pub(crate) fn take_in_held(&mut self) {
        let mut late = Vec::new();
        if let Some(all) = &mut self.work.transfers.brought {
            all.unseen(self.clock.now, &mut late);
        }
        if !late.is_empty() {
            self.work.transfers.freed.extend(late);
            self.keep_brought();
        }
        let mut by_folder: BTreeMap<(String, String, bool), Vec<(u32, String)>> = BTreeMap::new();
        for Freed { place: (account, folder, mark), uid, sure } in std::mem::take(&mut self.work.transfers.freed) {
            by_folder.entry((account, folder, sure)).or_default().push((uid, mark));
        }
        for ((account, folder, sure), held) in by_folder {
            // By its mark too: a folder numbered anew since has others under these numbers.
            let is = |m: &Summary| held.iter().any(|(uid, mark)| *uid == m.key.uid && marks(m).contains(mark));
            let mail: Vec<Summary> = self.folder_state(&account, &folder).messages.iter().filter(|m| is(m)).map(|m| Summary::clone(m)).collect();
            self.mail_arrived(&account, &folder, mail, sure);
        }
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
            let mut expected = Expected::default();
            for b in all.into_iter().filter(|b| b.at >= since) {
                let place = (b.account, b.folder, b.mark);
                let asked: Vec<MessageKey> = b.asked.iter().filter_map(|id| MessageKey::from_id(id)).collect();
                for key in &asked {
                    expected.of.entry(key.clone()).or_default().push(place.clone());
                }
                let e = Awaited { times: b.times, at: b.at, uids: b.uids, asked, held: b.held };
                if !e.is_over() {
                    expected.all.insert(place, e);
                }
            }
            self.work.transfers.brought = Some(expected);
        }
        self.work.transfers.brought.get_or_insert_default()
    }

    /// Written, the oldest let go past the most kept.
    fn keep_brought(&mut self) {
        let Some(Expected { all, of: places }) = &mut self.work.transfers.brought else { return };
        if all.len() > BROUGHT_MAX {
            let mut ages: Vec<i64> = all.values().map(|e| e.at).collect();
            ages.sort_unstable();
            let since = ages.get(ages.len().saturating_sub(BROUGHT_MAX)).copied().unwrap_or(i64::MIN);
            all.retain(|_, e| e.at >= since);
            places.values_mut().for_each(|p| p.retain(|p| all.contains_key(p)));
            places.retain(|_, p| !p.is_empty());
        }
        let of = |((account, folder, mark), e): (&Place, &Awaited)| Brought {
            account: account.clone(),
            folder: folder.clone(),
            mark: mark.clone(),
            times: e.times,
            at: e.at,
            uids: e.uids.clone(),
            asked: e.asked.iter().map(MessageKey::to_id).collect(),
            held: e.held.clone(),
        };
        let doc: Vec<Brought> = all.iter().map(of).collect();
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(BROUGHT_DOC, &doc)
        {
            log::warn!("what moves brought wasn't kept: {e}");
        }
    }
}
