// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: mail moved or copied to a folder of another account, step by step. What is asked
//! is written in carnets (500 messages each) before anything is done; the network layer reads and
//! files, a step at a time, and writes each message's state before it acts on it. The session
//! asks for the next step, deletes the originals of a move once their copies are checked, and
//! says how it went. The carnets are what is true: the counts here are read back from them.

use std::collections::BTreeSet;

use quatrelle_model::job::COPY_MAX_MESSAGES;
use quatrelle_model::job::transfer::{
    self, BROWSER_TRANSFER, Halt, SIZE_LIMITS_DOC, SIZE_LIMITS_MAX_BYTES, SizeLimits, TRANSFER_ARCHIVE_TARGET, TRANSFER_CANCELLED,
    TRANSFER_GRAPH_LEFT, TRANSFER_LOST, TRANSFER_MAYBE_TWICE, TRANSFER_NOT_MAIL, TRANSFER_OUTBOX, TRANSFER_STEP_MESSAGES, TRANSFER_TARGET_CHANGED,
    TRANSFER_TOO_MANY, TRANSFER_UNCONFIRMED, TransferEntry, TransferLot, TransferState, target_server,
};
use quatrelle_model::{archive_folder, google_mailbox, utf7};
use serde::{Deserialize, Serialize};

use super::*;
use brought::Copied;

pub(super) mod brought;
mod copied;
mod followed;
mod resume;
mod sent;
mod unanswered;
mod undo;

/// How many messages set aside a lot may have waiting to be filed before no more are read: two
/// steps' worth.
const AHEAD: usize = 2 * TRANSFER_STEP_MESSAGES;

/// A carnet: its number and the account it is kept with. Those asked first go first.
type LotId = (u64, String);

/// What the user asked for, however many carnets it takes: said once, at its end.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Gesture {
    to: String,
    folder: String,
    copy: bool,
    /// A rule's: what went well isn't said.
    by_rule: bool,
}

/// Whose doing a transfer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// The user's: on Undo. `copy`: the originals stay.
    User { copy: bool },
    /// Undo's: mail moved back where it was.
    Back,
    /// A rule's: not on Undo, and said only when something stays.
    Rule,
}

/// How a gesture is going.
#[derive(Debug, Default)]
struct Tally {
    total: usize,
    filed: usize,
    /// Filed, and their originals left: a Gmail account without a Trash folder.
    both: usize,
    /// Those whose follow-up Microsoft 365 can't keep whole: the rest is kept here.
    here_only: usize,
    /// Those whose follow-up could be kept nowhere: they have no Message-ID.
    lost: usize,
    /// Those that stay, by reason.
    kept: BTreeMap<String, usize>,
}

/// Where mail is to go ([`Session::taker`]).
struct Taker {
    to: quatrelle_model::AccountConfig,
    folder: String,
    said: SizeLimits,
}

/// A lot on its way.
#[derive(Debug, Default)]
struct Moving {
    gesture: Gesture,
    /// Its messages not settled yet.
    keys: HashSet<MessageKey>,
    /// Those still to be read, and those set aside or on their way.
    waiting: usize,
    open: usize,
    /// One was handed over and nobody knows whether it got there ([`TransferState::Sending`]).
    unanswered: bool,
    /// Since when, as its carnet says.
    since: Option<i64>,
    /// What Undo knows it by ([`Transfers::gone`]).
    undo: Option<u64>,
    reading: bool,
    /// Nothing more until the account is connected again.
    read_waits: bool,
    file_waits: bool,
}

/// The transfers going on ([`crate::session::accounts::Work`]).
#[derive(Debug, Default)]
pub(crate) struct Transfers {
    lots: BTreeMap<LotId, Moving>,
    /// The last lot's number: from a counter, never the clock.
    last: u64,
    /// The lot whose step each target account is filing: one at a time.
    filing: BTreeMap<String, LotId>,
    tallies: BTreeMap<Gesture, Tally>,
    /// What each gesture on Undo sent, by a number of its own, and the last one given.
    gone: BTreeMap<u64, undo::Gone>,
    last_gone: u64,
    /// When a step on this computer that couldn't be done is asked for again (0: none waits).
    again_at: i64,
    /// What is on its way to where new mail is looked for (`brought.rs`), once read.
    brought: Option<brought::Expected>,
    /// What was held back in case it was that, and isn't: to be taken in as new mail.
    freed: Vec<brought::Freed>,
    /// What was sent on from accounts that keep it (`sent.rs`), once read.
    sent: Option<sent::SentOn>,
}

impl Transfers {
    /// Whether some mail can still be kept from going.
    pub(crate) fn going(&self) -> bool {
        self.lots.values().any(|m| m.waiting > 0 || m.open > 0)
    }

    /// What the progress window shows for each gesture into `account`: whether it's a copy, the
    /// folder, how many are done, of how many.
    pub(crate) fn lines(&self, account: &str) -> Vec<(bool, &str, usize, usize)> {
        let done = |t: &Tally| t.kept.values().fold(t.filed, |n, k| n.saturating_add(*k));
        self.tallies.iter().filter(|(g, _)| g.to == account).map(|(g, t)| (g.copy, g.folder.as_str(), done(t), t.total)).collect()
    }
}

impl Session {
    /// How mail of account `from` goes into a folder of another account `to`.
    pub(crate) fn route(&self, from: &str, to: &str, copy: bool) -> Across {
        // The Archives account may not be made yet.
        if !copy && self.is_archives(to) && self.is_imap(from) {
            return Across::Archive;
        }
        self.across(from, to).filter(|_| !copy).unwrap_or(Across::Transfer)
    }

    /// Whether mail of the accounts `from` going to `to` is made again there from its fields, and
    /// loses what they don't hold: most of its header lines (Microsoft 365).
    pub fn made_again<'a>(&self, mut from: impl Iterator<Item = &'a str>, to: &str) -> bool {
        self.account(to).is_some_and(|a| a.config.graph.is_some()) && from.any(|a| a != to)
    }

    /// Copy the selection to `folder` of `account` (`mail.copy`), its own account or another.
    pub fn copy_across(&mut self, account: &str, folder: &str) -> CmdResult {
        let sel = self.selected();
        if sel.is_empty() {
            return Err(CmdError::Disabled("no message selected".into()));
        }
        let account = self.named_account(account);
        let (here, elsewhere): (Vec<Arc<Summary>>, Vec<Arc<Summary>>) = sel.into_iter().partition(|m| m.key.account == account);
        self.send_across(here, elsewhere, &account, folder, true, false)
    }

    /// Copy the selection to the folder `folder` of its own account.
    pub fn copy_selection(&mut self, folder: &str) -> CmdResult {
        let sel = self.selected();
        let account = sel.first().ok_or_else(|| CmdError::Disabled("no message selected".into()))?.key.account.clone();
        self.copy_across(&account, folder)
    }

    /// Whether `account` is the Archives account (made on first use).
    fn is_archives(&self, account: &str) -> bool {
        account.eq_ignore_ascii_case("archives") || self.archives_id().as_deref() == Some(account)
    }

    /// Whether mail can go into `folder` of `account`. Any folder will do in the Archives account:
    /// one it doesn't have is its own naming.
    fn refuse_target(&self, account: &str, folder: &str, from_elsewhere: bool) -> Result<(), CmdError> {
        let archives = self.is_archives(account);
        if !archives && self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        if from_elsewhere && self.read_only_folder(account, folder) {
            return Err(CmdError::Disabled(TRANSFER_ARCHIVE_TARGET.into()));
        }
        self.refuse_archive_folder(account, folder)?;
        let there = self.folder(account, folder);
        if there.is_none() && archives && from_elsewhere {
            return Ok(());
        }
        if there.is_none_or(|f| !f.selectable) || folder == OUTBOX {
            return Err(CmdError::Params(format!("no folder `{folder}`")));
        }
        Ok(())
    }

    /// Refuse to send the selection to `folder` of `account` when nothing of it could go: asked
    /// before anything else is done to it (a Quick Step's marks).
    pub(crate) fn refuse_sending(&self, account: &str, folder: &str) -> Result<(), CmdError> {
        let elsewhere: Vec<&Summary> = self.selected_iter().filter(|m| m.key.account != account).collect();
        self.refuse_target(account, folder, !elsewhere.is_empty())?;
        let there = self.taker(account, folder);
        let whys: Vec<String> = elsewhere.iter().filter_map(|m| self.stays_put(m, &there)).collect();
        match whys.first() {
            Some(why) if whys.len() == self.selection.len() => Err(CmdError::Disabled(why.clone())),
            _ => Ok(()),
        }
    }

    /// A rule's mail to `folder` of `account`, which it has: sent as the user's is, but not on
    /// Undo, and said only when something stays. What is on its way already isn't sent again.
    /// The messages that stay are handed back, with those a Gmail account keeps though they were
    /// sent before.
    pub(crate) fn rule_sends(&mut self, mail: &[Arc<Summary>], account: &str, folder: &str) -> Vec<Arc<Summary>> {
        let (mut archive, mut back, mut going, mut stay) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let there = self.taker(account, folder);
        for m in mail.iter().filter(|m| !self.leaving.contains_key(&m.key)) {
            match (self.stays_put(m, &there), self.route(&m.key.account, account, false)) {
                (Some(why), _) => stay.push((m.clone(), why)),
                (None, Across::Archive) => archive.push(m.clone()),
                (None, Across::PutBack) => back.push(m.clone()),
                (None, Across::Transfer) => going.push(m.clone()),
            }
        }
        // Gmail without a Trash folder here keeps what was sent on: sent once, not at every run.
        let mut keeps: HashMap<String, bool> = HashMap::new();
        for m in &going {
            keeps.entry(m.key.account.clone()).or_insert_with_key(|a| self.keeps_all_mail(a));
        }
        let both: Vec<Arc<Summary>> = going.iter().filter(|m| keeps.get(&m.key.account) == Some(&true)).cloned().collect();
        let had = if both.is_empty() { HashSet::new() } else { self.already_there(&both, account, folder) };
        let (there_already, mut going): (Vec<_>, Vec<_>) = going.into_iter().partition(|m| had.contains(&m.key));
        let most = usize::try_from(COPY_MAX_MESSAGES).unwrap_or(usize::MAX);
        let why = if self.store.is_none() { BROWSER_TRANSFER } else { TRANSFER_TOO_MANY };
        let most = if self.store.is_none() { 0 } else { most };
        stay.extend(going.split_off(going.len().min(most)).into_iter().map(|m| (m, why.to_string())));
        if !archive.is_empty() && self.queue_archive_into(&archive, Some(folder), true).is_err() {
            stay.extend(archive.drain(..).map(|m| (m, TRANSFER_LOST.to_string())));
        }
        if !back.is_empty() {
            self.queue_put_back(&back, account, folder, true);
        }
        self.queue_transfer(&going, account, folder, Way::Rule);
        self.say_stayed(stay.iter().map(|(_, why)| why.as_str()));
        self.refresh_list();
        stay.into_iter().map(|(m, _)| m).chain(there_already).collect()
    }

    /// The account and folder mail is to go to, and what its server said it takes.
    fn taker(&self, account: &str, folder: &str) -> Taker {
        let to = self.account(account).map(|a| a.config.clone()).unwrap_or_default();
        let said = self.store.as_ref().map(|s| s.load_account_doc_within(&to.id, SIZE_LIMITS_DOC, SIZE_LIMITS_MAX_BYTES));
        // One that can't be read refuses nothing: the server has the last word.
        let said = said.and_then(|r| r.inspect_err(|e| log::warn!("{account}: {SIZE_LIMITS_DOC} can't be read: {e}")).ok());
        Taker { to, folder: folder.to_string(), said: said.unwrap_or_default() }
    }

    /// Why a message doesn't leave its account, if it doesn't.
    fn stays_put(&self, m: &Summary, there: &Taker) -> Option<String> {
        if m.key.folder == OUTBOX {
            Some(TRANSFER_OUTBOX.to_string())
        } else if self.folder(&m.key.account, &m.key.folder).is_some_and(|f| !f.selectable) {
            Some(TRANSFER_NOT_MAIL.to_string())
        } else {
            there.said.refuse(&there.to, &there.folder, u64::from(m.size))
        }
    }

    /// Send mail to a folder of `account`: `here`, already in it, by its own server; `elsewhere`,
    /// of other accounts, archived, put back or transferred. Refused as a whole before anything
    /// is done; past that, what can't go stays and is said. `named`: archived into that folder of
    /// Archives, not into the one named after where each message was.
    pub(super) fn send_across(
        &mut self,
        here: Vec<Arc<Summary>>,
        elsewhere: Vec<Arc<Summary>>,
        account: &str,
        folder: &str,
        copy: bool,
        named: bool,
    ) -> CmdResult {
        self.refuse_target(account, folder, !elsewhere.is_empty())?;
        self.refuse_graph_crossing(here.iter().map(|m| &m.key), folder)?;
        let (mut archive, mut back, mut going, mut stay) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let there = self.taker(account, folder);
        for m in elsewhere {
            match (self.stays_put(&m, &there), self.route(&m.key.account, account, copy)) {
                (Some(why), _) => stay.push((m.key.clone(), why)),
                (None, Across::Archive) => archive.push(m),
                (None, Across::PutBack) => back.push(m),
                (None, Across::Transfer) => going.push(m),
            }
        }
        if u64::try_from(going.len()).unwrap_or(u64::MAX) > COPY_MAX_MESSAGES {
            return Err(CmdError::Disabled(TRANSFER_TOO_MANY.into()));
        }
        if let (Some((_, why)), true) = (stay.first(), here.is_empty() && archive.is_empty() && back.is_empty() && going.is_empty()) {
            return Err(CmdError::Disabled(why.clone()));
        }
        if !going.is_empty() && self.store.is_none() {
            return Err(CmdError::Failed(BROWSER_TRANSFER.into()));
        }
        let account =
            if account.eq_ignore_ascii_case("archives") && self.account(account).is_none() { self.archives_account()? } else { account.to_string() };
        let folder = if self.is_archives(&account) && self.folder(&account, folder).is_none() { "-" } else { folder };
        let next = self.successor(&self.selection.clone());
        let moved = here.len();
        // One gesture, one Undo, wherever its messages were.
        let mut also = Vec::new();
        if !here.is_empty() {
            let (r, undo) = self.apart(|s| {
                if copy { s.copy_here(&here, &account, folder) } else { s.move_messages(&here, &MoveTarget::Folder(folder.to_string())).map(drop) }
            });
            r?;
            also = undo;
        }
        if !archive.is_empty() {
            self.queue_archive_into(&archive, named.then_some(folder), false)?;
        }
        if !back.is_empty() {
            self.queue_put_back(&back, &account, folder, false);
        }
        let sent = going.len();
        match self.queue_transfer(&going, &account, folder, Way::User { copy }) {
            Some(gesture) => self.remember(Undo::Transfer { gesture, also }),
            None => also.into_iter().for_each(|u| self.remember(u)),
        }
        self.forget_gone();
        if copy && !here.is_empty() {
            let gesture = Gesture { to: account.clone(), folder: folder.to_string(), copy, by_rule: false };
            self.say_transferred(&gesture, &Tally { filed: moved, ..Default::default() });
            self.offer_undo();
        }
        self.say_stayed(stay.iter().map(|(_, why)| why.as_str()));
        if !copy {
            self.refresh_list();
            self.after_removal(next);
        }
        let word = if copy { "copied" } else { "moved" };
        Ok(serde_json::json!({ word: moved, "archiving": archive.len(), "puttingBack": back.len(), "transferring": sent, "stayed": stay.len() }))
    }

    /// Say how many of a gesture's messages stay where they are, once for each reason.
    fn say_stayed<'a>(&mut self, whys: impl Iterator<Item = &'a str>) {
        let mut kept: BTreeMap<&str, usize> = BTreeMap::new();
        for why in whys {
            let n = kept.entry(why).or_default();
            *n = n.saturating_add(1);
        }
        for (why, n) in kept {
            self.notice_with("{count} messages stay where they were: {error}", &[("count", &n.to_string()), ("error", why)], true);
        }
    }

    /// Write the carnets of these messages, take those that move out of the list, and ask for
    /// each lot's first messages. What Undo knows it by, when it's on it.
    fn queue_transfer(&mut self, sel: &[Arc<Summary>], to: &str, folder: &str, way: Way) -> Option<u64> {
        let server = self.account(to).map(|a| target_server(&a.config))?;
        let copy = matches!(way, Way::User { copy: true });
        let mut gone = matches!(way, Way::User { .. }).then(|| undo::Gone::new(to, &server, copy));
        let number = self.work.transfers.last_gone.saturating_add(1);
        let mut groups: BTreeMap<(String, String), Vec<&Arc<Summary>>> = BTreeMap::new();
        for m in sel {
            let folder = if folder == "-" { self.folder_in_archives(&m.key) } else { folder.to_string() };
            groups.entry((m.key.account.clone(), folder)).or_default().push(m);
        }
        let names: HashMap<String, String> = self.prefs.categories.iter().map(|c| (c.keyword.to_lowercase(), c.name.clone())).collect();
        let store = self.store.clone()?;
        let mut refused = None;
        for ((source, folder), mail) in groups {
            let gesture = Gesture { to: to.to_string(), folder, copy, by_rule: way == Way::Rule };
            let mut going: Vec<Arc<Summary>> = Vec::new();
            let source_server = self.account(&source).map(|a| target_server(&a.config)).unwrap_or_default();
            for batch in mail.chunks(MAX_ARCHIVE_BATCH) {
                self.work.transfers.last = self.work.transfers.last.saturating_add(1);
                let mut entries: Vec<TransferEntry> = batch.iter().map(|m| TransferEntry::waiting(m)).collect();
                for (keyword, name) in entries.iter_mut().flat_map(|e| e.marks.categories.iter_mut()) {
                    *name = names.get(&keyword.to_lowercase()).cloned().unwrap_or_default();
                }
                for (e, m) in entries.iter_mut().zip(batch) {
                    (e.marks.follow_up, e.marks.completed) = self.follow_up_marks(m, to);
                }
                let lot = TransferLot {
                    lot: self.work.transfers.last,
                    source: source.clone(),
                    to_account: gesture.to.clone(),
                    to_folder: gesture.folder.clone(),
                    target_server: server.clone(),
                    source_server: source_server.clone(),
                    copy,
                    by_rule: gesture.by_rule,
                    unanswered_since: None,
                    entries,
                };
                // Written whole before anything is done; one that can't be leaves its mail alone.
                match store.add_transfer_lot(&lot) {
                    Ok(()) => {
                        going.extend(batch.iter().map(|m| Arc::clone(m)));
                        self.follow_lot(&lot, gone.is_some().then_some(number));
                        if let Some(g) = &mut gone {
                            batch.iter().for_each(|m| g.add(m, &gesture.folder, &source_server));
                        }
                    }
                    Err(e) => refused = Some((refused.map_or(0, |(n, _)| n) + batch.len(), e.to_string())),
                }
            }
            self.expect_brought(&going, &gesture.to, &gesture.folder);
        }
        if let Some((n, why)) = refused {
            self.notice_with("{count} messages stay where they were: {error}", &[("count", &n.to_string()), ("error", &why)], true);
        }
        let gone = gone.filter(|g| !g.is_empty());
        let number = gone.is_some().then_some(number);
        if let (Some(g), Some(n)) = (gone, number) {
            self.work.transfers.last_gone = n;
            self.work.transfers.gone.insert(n, g);
        }
        self.transfers_on();
        number
    }

    /// Where a message goes in the Archives account when no folder is named: the folder named
    /// after its account and its folder, as archiving names it.
    fn folder_in_archives(&self, key: &MessageKey) -> String {
        let account = self.account(&key.account);
        let name = account.map_or("", |a| if a.config.email.trim().is_empty() { a.config.name.as_str() } else { a.config.email.as_str() });
        let delimiter = self.folder(&key.account, &key.folder).and_then(|f| f.delimiter);
        archive_folder(name, &utf7::decode(&key.folder), delimiter, '/')
    }

    /// Take a lot in: its messages counted, those of a move out of the list. `undo`: what Undo
    /// knows it by.
    fn follow_lot(&mut self, lot: &TransferLot, undo: Option<u64>) {
        let gesture = Gesture { to: lot.to_account.clone(), folder: lot.to_folder.clone(), copy: lot.copy, by_rule: lot.by_rule };
        let tally = self.work.transfers.tallies.entry(gesture.clone()).or_default();
        tally.total = tally.total.saturating_add(lot.entries.len());
        if !lot.copy {
            for e in &lot.entries {
                self.leaving.insert(e.key.clone(), Leaving { id: e.message_id.clone().unwrap_or_default(), to: None, by_rule: lot.by_rule });
            }
        }
        let (waiting, open, unanswered) = counts(lot);
        let keys = lot.entries.iter().map(|e| e.key.clone()).collect();
        let id = (lot.lot, lot.source.clone());
        self.work.transfers.lots.insert(id.clone(), Moving { gesture, keys, waiting, open, unanswered, undo, ..Default::default() });
        self.note_unanswered(&id, lot.unanswered_since);
    }

    /// What a step came to ([`Event::Transfer`]).
    pub(crate) fn transfer_event(&mut self, e: transfer::Event) {
        match e {
            transfer::Event::Staged { account, lot, kept, halt, .. } => {
                let id = (lot, account);
                let Some(m) = self.work.transfers.lots.get_mut(&id) else { return };
                m.reading = false;
                m.read_waits = matches!(halt, Some(Halt::Wait { .. }));
                if m.read_waits {
                    self.again_if_local(&id.1);
                }
                self.settle_lot(&id, Vec::new(), &[], kept);
                if let Some(Halt::Refuse { why }) = halt {
                    let source = id.1.clone();
                    self.refuse_lots(&id, &why, |i, _| i.1 == source);
                }
                self.recount_lot(&id);
            }
            transfer::Event::Filed { account, from, lot, filed, numbers, kept, halt, .. } => {
                let id = (lot, from);
                if self.work.transfers.filing.get(&account) == Some(&id) {
                    self.work.transfers.filing.remove(&account);
                }
                let Some(m) = self.work.transfers.lots.get_mut(&id) else { return };
                m.file_waits = matches!(halt, Some(Halt::Wait { .. }));
                if m.file_waits {
                    self.again_if_local(&account);
                }
                self.settle_lot(&id, filed, &numbers, kept);
                if let Some(Halt::Refuse { why }) = halt {
                    self.refuse_lots(&id, &why, |_, m| m.gesture.to == account);
                }
                self.recount_lot(&id);
            }
            transfer::Event::Settled { .. } => return,
            transfer::Event::Checked { account, folder, undo, asked, there, read } => {
                self.originals_checked(undo, (&account, &folder), &asked, &there, read)
            }
            transfer::Event::Found { folder, undo, asked, found, read, .. } => self.copies_found(undo, &folder, &asked, found, read),
        }
        self.transfers_on();
    }

    /// Messages of a lot whose fate is known: the originals of those filed (each with its copy's
    /// id) deleted if they move, those kept back in the list, and all of them out of the carnet,
    /// after the deletion. Undone meanwhile, those filed stay too, and their copies are taken back.
    /// `numbers`: those these ids have in the target's lists, where an id isn't one itself.
    fn settle_lot(&mut self, id: &LotId, filed: Vec<(MessageKey, String)>, numbers: &[(String, u32)], kept: Vec<(MessageKey, String)>) {
        let Some(m) = self.work.transfers.lots.get_mut(id) else { return };
        let filed: Vec<(MessageKey, String)> = filed.into_iter().filter(|(k, _)| m.keys.remove(k)).collect();
        let kept: Vec<(MessageKey, String)> = kept.into_iter().filter(|(k, _)| m.keys.remove(k)).collect();
        if filed.is_empty() && kept.is_empty() {
            return;
        }
        let (gesture, undo) = (m.gesture.clone(), m.undo);
        let both = !gesture.copy && !filed.is_empty() && self.keeps_all_mail(&id.1);
        let gone = undo.and_then(|n| self.work.transfers.gone.get(&n));
        let undone = gone.as_ref().is_some_and(|g| g.undone);
        let leaves = !gesture.copy && !both && !undone;
        let there: Vec<MessageKey> = filed.iter().filter(|_| !undone).map(|(k, _)| k.clone()).collect();
        let (here_only, lost) = self.keep_follow_ups(id, &gesture, &there);
        let mut gone = undo.and_then(|n| self.work.transfers.gone.get_mut(&n));
        if let Some(g) = &mut gone {
            filed.iter().for_each(|(k, copy)| g.filed(k, copy, leaves));
            kept.iter().for_each(|(k, _)| g.stayed(k));
        }
        let tally = self.work.transfers.tallies.entry(gesture.clone()).or_default();
        if undone && !filed.is_empty() {
            let n = tally.kept.entry(TRANSFER_CANCELLED.to_string()).or_default();
            *n = n.saturating_add(filed.len());
        } else {
            tally.filed = tally.filed.saturating_add(filed.len());
            tally.here_only = tally.here_only.saturating_add(here_only);
            tally.lost = tally.lost.saturating_add(lost);
            if both {
                tally.both = tally.both.saturating_add(filed.len());
            }
        }
        for (_, why) in &kept {
            let n = tally.kept.entry(why.clone()).or_default();
            *n = n.saturating_add(1);
        }
        let api = self.account(&gesture.to).is_some_and(|a| a.config.is_api());
        let number = |id: &str| if api { numbers.iter().find(|(i, _)| i == id).map(|(_, n)| *n) } else { id.parse().ok() };
        if !filed.is_empty() && self.keeps_all_mail(&id.1) {
            let sent: Vec<(MessageKey, Option<u32>)> = filed.iter().map(|(k, id)| (k.clone(), number(id))).collect();
            self.note_sent_on(&sent, &gesture.to, &gesture.folder);
        }
        let copied = filed.iter().map(|(k, id)| (k.clone(), number(id).map_or(Copied::There, Copied::As)));
        let perhaps = |why: &str| [TRANSFER_MAYBE_TWICE, TRANSFER_GRAPH_LEFT, TRANSFER_UNCONFIRMED].contains(&why);
        let stayed = kept.iter().map(|(k, why)| (k.clone(), if perhaps(why) { Copied::Perhaps } else { Copied::Not }));
        self.brought_as(copied.chain(stayed), &gesture.to, Some(&gesture.folder));
        let filed: Vec<MessageKey> = filed.into_iter().map(|(k, _)| k).collect();
        if leaves && !filed.is_empty() {
            self.apply_op(&id.1, Op::Expunge { keys: filed.clone(), tidy: false });
        }
        let keys: Vec<MessageKey> = filed.into_iter().chain(kept.into_iter().map(|(k, _)| k)).collect();
        for k in &keys {
            self.leaving.remove(k);
        }
        self.jobs.push(Job::Transfer { job: transfer::Job::Settle { account: id.1.clone(), lot: id.0, keys } });
        if let Some(n) = undo.filter(|_| undone) {
            self.find_copies(n);
        }
        if !gesture.copy {
            self.refresh_list();
        }
    }

    /// Whether a message deleted from a folder of this account stays in it all the same: a Gmail
    /// account without a Trash folder here, as for archiving.
    fn keeps_all_mail(&self, account: &str) -> bool {
        self.is_imap(account)
            && self
                .account(account)
                .is_some_and(|a| google_mailbox(&a.config.imap.host, &a.config.smtp.host) && a.folder(FolderRole::Trash).is_none())
    }

    /// What is left of the lots `of` picks stays where it is (`first` among them, whatever it
    /// says): a full mailbox, a server that changed. A lot that is lost is only its own.
    fn refuse_lots(&mut self, first: &LotId, why: &str, of: impl Fn(&LotId, &Moving) -> bool) {
        let ids: Vec<LotId> =
            self.work.transfers.lots.iter().filter(|(i, m)| *i == first || (why != TRANSFER_LOST && of(i, m))).map(|(i, _)| i.clone()).collect();
        for id in ids {
            self.keep_rest(&id, why);
        }
    }

    /// The messages of a lot not handed over yet stay, and say why. One on its way is seen to its
    /// end: it may be in the target already.
    fn keep_rest(&mut self, id: &LotId, why: &str) {
        let Some(store) = self.store.clone() else { return };
        let rest = store.update_transfer_lot(&id.1, id.0, |l| {
            let rest = l.entries.iter_mut().filter(|e| matches!(e.state, TransferState::Waiting | TransferState::Staged));
            rest.map(|e| {
                e.keep(why);
                (e.key.clone(), why.to_string())
            })
            .collect::<Vec<_>>()
        });
        match rest {
            Ok(rest) => self.settle_lot(id, Vec::new(), &[], rest.unwrap_or_default()),
            Err(e) => log::warn!("{}: transfer {} couldn't be stopped: {e}", id.1, id.0),
        }
        self.recount_lot(id);
    }

    /// Read back what is left to do of a lot. One that is no longer there leaves its messages
    /// where they are.
    fn recount_lot(&mut self, id: &LotId) {
        let Some(store) = self.store.clone() else { return };
        let Some(m) = self.work.transfers.lots.get_mut(id) else { return };
        match store.transfer_lot(&id.1, id.0) {
            Ok(Some(l)) => {
                (m.waiting, m.open, m.unanswered) = counts(&l);
                self.note_unanswered(id, l.unanswered_since);
            }
            Ok(None) => {
                (m.waiting, m.open, m.unanswered) = (0, 0, false);
                let lost = m.keys.iter().map(|k| (k.clone(), TRANSFER_LOST.to_string())).collect();
                self.settle_lot(id, Vec::new(), &[], lost);
            }
            Err(e) => {
                log::warn!("{}: transfer {} wasn't read back: {e}", id.1, id.0);
                (m.read_waits, m.file_waits) = (true, true);
            }
        }
    }

    /// Ask for every step that can be done now, and end what is done: each lot reads until two
    /// steps wait to be filed, and each target files one step at a time. While a message is
    /// unanswered, only its lot files into that folder: another's copy of the same Message-ID
    /// would be taken for its own, and its original deleted without one.
    fn transfers_on(&mut self) {
        let mut ended = BTreeSet::new();
        let ids: Vec<LotId> = self.work.transfers.lots.keys().cloned().collect();
        for id in ids {
            let to = self.work.transfers.lots.get(&id).map(|m| m.gesture.to.clone()).unwrap_or_default();
            let local = self.account(&to).is_none_or(AccountState::is_local);
            let t = &mut self.work.transfers;
            // The first one unanswered goes before every other lot into its folder.
            let held_back = t.lots.get(&id).is_some_and(|m| {
                let into = |x: &Moving| (&x.gesture.to, &x.gesture.folder) == (&m.gesture.to, &m.gesture.folder);
                t.lots.iter().find(|(_, x)| x.unanswered && into(x)).is_some_and(|(first, _)| *first != id)
            });
            let Some(m) = t.lots.get_mut(&id) else { continue };
            let filing = t.filing.get(&to) == Some(&id);
            if m.waiting == 0 && m.open == 0 && !m.reading && !filing {
                ended.insert(m.gesture.clone());
                t.lots.remove(&id);
                continue;
            }
            if m.waiting > 0 && m.open < AHEAD && !m.reading && !m.read_waits {
                m.reading = true;
                self.jobs.push(Job::Transfer { job: transfer::Job::Read { account: id.1.clone(), lot: id.0 } });
            }
            if m.open > 0 && !m.file_waits && !t.filing.contains_key(&to) && !held_back {
                self.jobs.push(Job::Transfer { job: transfer::Job::File { account: to.clone(), from: id.1.clone(), lot: id.0, local } });
                t.filing.insert(to, id);
            }
        }
        for g in ended {
            if !self.work.transfers.lots.values().any(|m| m.gesture == g)
                && let Some(t) = self.work.transfers.tallies.remove(&g)
            {
                self.say_transferred(&g, &t);
            }
        }
    }

    /// How a gesture ended: how many went, and for each reason how many stayed.
    fn say_transferred(&mut self, g: &Gesture, t: &Tally) {
        let account =
            self.account(&g.to).map(|a| if a.config.name.is_empty() { a.config.email.clone() } else { a.config.name.clone() }).unwrap_or_default();
        let folder = utf7::decode(&g.folder);
        if t.filed > 0 && !g.by_rule {
            let count = t.filed.to_string();
            let values = [("count", count.as_str()), ("account", account.as_str()), ("folder", folder.as_str())];
            if g.copy {
                self.notice_with("{count} messages copied to {account} › {folder}", &values, false);
            } else {
                self.notice_with("{count} messages moved to {account} › {folder}", &values, false);
            }
            if self.undo_is_of(g) {
                self.offer_undo();
            }
        }
        if t.both > 0 {
            self.notice_with(
                "{count} messages stay in the Gmail account too: it has no Trash folder here, so they can't be deleted for good",
                &[("count", &t.both.to_string())],
                false,
            );
        }
        if t.here_only > 0 {
            self.notice_with(
                "{count} messages keep the title or reminder of their follow-up on this computer only: Microsoft 365 has no place for them",
                &[("count", &t.here_only.to_string())],
                false,
            );
        }
        if t.lost > 0 {
            self.notice_with(
                "{count} messages lost the dates, title or reminder of their follow-up: they have no Message-ID to keep them under",
                &[("count", &t.lost.to_string())],
                false,
            );
        }
        for (why, n) in &t.kept {
            let error = why != TRANSFER_CANCELLED;
            self.notice_with("{count} messages stay where they were: {error}", &[("count", &n.to_string()), ("error", why)], error);
        }
    }

    /// Cancel all: what isn't handed over yet stays where it is, the originals back in the list;
    /// a message on its way goes to its end, or is given back too if nobody answers for it.
    pub(crate) fn stop_transfers(&mut self) {
        let ids: Vec<LotId> = self.work.transfers.lots.keys().cloned().collect();
        for id in ids {
            if self.is_filing(&id) {
                self.keep_rest(&id, TRANSFER_CANCELLED);
            } else {
                self.give_back(&id, TRANSFER_CANCELLED, |s| !matches!(s, TransferState::Filed { .. } | TransferState::Kept { .. }));
            }
        }
        self.transfers_on();
    }

    /// A connection stopped: the step it was on may never be answered, so it's asked again once
    /// the account is back.
    pub(crate) fn transfers_stopped(&mut self, account: &str) {
        let t = &mut self.work.transfers;
        if let Some(m) = t.filing.remove(account).and_then(|id| t.lots.get_mut(&id)) {
            m.file_waits = true;
            // As far as anyone knows, until its carnet is read back.
            m.unanswered = true;
        }
        for (_, m) in t.lots.iter_mut().filter(|((_, source), m)| source == account && m.reading) {
            m.reading = false;
            m.read_waits = true;
        }
    }

    /// An account removed: its own carnets went with it, and nothing more goes to it.
    pub(crate) fn forget_transfers(&mut self, account: &str) {
        let gone: Vec<LotId> = self.work.transfers.lots.keys().filter(|(_, source)| source == account).cloned().collect();
        for id in gone {
            if let Some(m) = self.work.transfers.lots.remove(&id) {
                m.keys.iter().for_each(|k| drop(self.leaving.remove(k)));
                self.brought_as(m.keys.iter().map(|k| (k.clone(), Copied::Not)), &m.gesture.to, Some(&m.gesture.folder));
                self.work.transfers.filing.retain(|_, i| *i != id);
                if !self.work.transfers.lots.values().any(|x| x.gesture == m.gesture) {
                    self.work.transfers.tallies.remove(&m.gesture);
                }
            }
        }
        self.work.transfers.filing.remove(account);
        self.forget_gone_with(account);
        let to: Vec<LotId> = self.work.transfers.lots.iter().filter(|(_, m)| m.gesture.to == account).map(|(i, _)| i.clone()).collect();
        for id in to {
            self.lose_target(&id);
        }
        self.transfers_on();
    }
}

/// How many messages of a lot are to be read, how many are set aside or on their way, and whether
/// one of these was handed over with no answer yet.
fn counts(lot: &TransferLot) -> (usize, usize, bool) {
    let waiting = lot.entries.iter().filter(|e| e.state == TransferState::Waiting).count();
    let unanswered = lot.entries.iter().any(|e| matches!(e.state, TransferState::Sending { .. }));
    (waiting, lot.entries.iter().filter(|e| e.needs_source()).count(), unanswered)
}
