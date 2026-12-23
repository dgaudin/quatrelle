// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: mail moved or copied to another account taken back (Undo). Each copy is known by
//! the id its server gave it, kept as it was filed; the target account is asked where it is now
//! ([`transfer::Job::Find`]), and only one that is still there, and still the message sent, is
//! taken: back to its folder by a transfer of its own when its original left, else to the
//! target's Deleted Items. Anything moved, deleted or changed since stays as it is, and is said.
//! Undone on its way, what isn't handed over stays where it is, and what is on its way is seen
//! to its end, then taken back: its original isn't deleted.

use quatrelle_model::job::transfer::{TRANSFER_UNDO_CHANGED, TRANSFER_UNDO_LAST, TRANSFER_UNDO_LATER, TRANSFER_UNDO_NO_PLACE, plain_message_id};

use super::*;
use crate::agents::{UndoSaid, went_back};

/// A message sent to another account, as the list showed it.
#[derive(Debug)]
pub(super) struct Sent {
    was: Arc<Summary>,
    /// The target's folder it goes to.
    folder: String,
    /// Its copy there, once filed and checked.
    copy: Option<String>,
    /// Its original was deleted: it goes back, rather than its copy to Deleted Items.
    left: bool,
    /// The target account was asked where its copy is.
    asked: bool,
    /// Its copy, found: to be deleted for good once the account of its original says that one is
    /// still there.
    alone: Option<Arc<Summary>>,
}

/// What one gesture sent to another account, for Undo.
#[derive(Debug, Default)]
pub(super) struct Gone {
    to: String,
    target_server: String,
    /// The originals stay.
    copy: bool,
    /// The accounts the messages were in, each with its server then.
    sources: BTreeMap<String, String>,
    sent: HashMap<MessageKey, Sent>,
    /// Undone: nothing more of it goes, and no more originals are deleted.
    pub(super) undone: bool,
    /// Offered again though its account was connected: the next time, after what came before it.
    unread: bool,
}

/// How a message's subject reads, however its lines were folded.
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split_whitespace()
}

/// Whether `copy` is still the message sent: its Message-ID and its subject, and what else tells
/// when it has none.
fn is_still(was: &Summary, copy: &Summary) -> bool {
    let id = plain_message_id(&was.message_id);
    let same_id = id.is_none() || id == plain_message_id(&copy.message_id);
    let same_otherwise = id.is_some() || (was.date == copy.date && was.from.email.eq_ignore_ascii_case(&copy.from.email));
    same_id && same_otherwise && words(&was.subject).eq(words(&copy.subject)) && was.has_attachments == copy.has_attachments
}

impl Gone {
    pub(super) fn new(to: &str, target_server: &str, copy: bool) -> Gone {
        Gone { to: to.into(), target_server: target_server.into(), copy, ..Default::default() }
    }

    pub(super) fn add(&mut self, m: &Arc<Summary>, folder: &str, source_server: &str) {
        self.sources.entry(m.key.account.clone()).or_insert_with(|| source_server.to_string());
        self.sent.insert(m.key.clone(), Sent { was: m.clone(), folder: folder.into(), copy: None, left: false, asked: false, alone: None });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// A message filed as `id`; `left` when its original is deleted.
    pub(super) fn filed(&mut self, key: &MessageKey, id: &str, left: bool) {
        if let Some(s) = self.sent.get_mut(key) {
            (s.copy, s.left) = (Some(id.to_string()), left);
        }
    }

    /// A message that stays: nothing of it to take back.
    pub(super) fn stayed(&mut self, key: &MessageKey) {
        self.sent.remove(key);
    }

    fn asking(&self) -> bool {
        self.sent.values().any(|s| s.asked || s.alone.is_some())
    }
}

impl Session {
    /// Undo what gesture `n` sent to another account (`also`: what it did in the target account
    /// itself).
    pub(in crate::session::mailboxes) fn undo_transfer(&mut self, n: u64, also: Vec<Undo>) -> CmdResult {
        let Some(g) = self.work.transfers.gone.get(&n) else { return Err(CmdError::Disabled("nothing to undo".into())) };
        if !self.account(&g.to).is_some_and(|a| target_server(&a.config) == g.target_server) {
            self.work.transfers.gone.remove(&n);
            return Err(CmdError::Disabled(TRANSFER_TARGET_CHANGED.into()));
        }
        // Written first: a stop from here on deletes no original whose copy may be in Deleted
        // Items by then.
        let lots: Vec<LotId> = self.work.transfers.lots.iter().filter(|(_, m)| m.undo == Some(n)).map(|(i, _)| i.clone()).collect();
        if let Some(store) = self.store.clone() {
            for (lot, source) in &lots {
                if let Err(e) = store.update_transfer_lot(source, *lot, |l| l.copy = true) {
                    self.undo.push(Undo::Transfer { gesture: n, also });
                    return Err(CmdError::Failed(e.to_string()));
                }
            }
        }
        if let Some(g) = self.work.transfers.gone.get_mut(&n) {
            g.undone = true;
        }
        for id in &lots {
            self.keep_rest(id, TRANSFER_CANCELLED);
        }
        let asked = self.find_copies(n);
        self.transfers_on();
        for u in also {
            // Its own refusal is its own: said, and the rest goes on.
            if let Err(e) = self.undo_one(u) {
                self.notice(e.to_string(), true);
            }
        }
        self.forget_gone();
        Ok(serde_json::json!({ "undone": "transfer", "count": asked, "stopped": lots.len() }))
    }

    /// Ask the target account where the copies of gesture `n` not asked about yet are. How many.
    pub(super) fn find_copies(&mut self, n: u64) -> usize {
        let Some(g) = self.work.transfers.gone.get_mut(&n).filter(|g| g.undone) else { return 0 };
        let mut by_folder: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for s in g.sent.values_mut().filter(|s| !s.asked && s.alone.is_none()) {
            if let Some(id) = &s.copy {
                s.asked = true;
                by_folder.entry(s.folder.clone()).or_default().push(id.clone());
            }
        }
        let account = g.to.clone();
        let local = self.account(&account).is_none_or(AccountState::is_local);
        let mut asked = 0usize;
        for (folder, mut ids) in by_folder {
            ids.sort();
            asked = asked.saturating_add(ids.len());
            self.jobs.push(Job::Transfer { job: transfer::Job::Find { account: account.clone(), folder, undo: n, ids, local } });
        }
        asked
    }

    /// Where the copies `asked` about of gesture `n`, in `folder`, are now
    /// ([`transfer::Event::Found`]). One filed since they were asked about waits for an answer of
    /// its own.
    pub(super) fn copies_found(&mut self, n: u64, folder: &str, asked: &[String], found: Vec<(String, MessageKey)>, read: bool) {
        let Some(g) = self.work.transfers.gone.get_mut(&n) else { return };
        let found: HashMap<String, MessageKey> = found.into_iter().collect();
        let asked: HashSet<&str> = asked.iter().map(String::as_str).collect();
        let of_these = |s: &Sent| s.asked && s.folder == folder && s.copy.as_deref().is_some_and(|id| asked.contains(id));
        let keys: Vec<MessageKey> = g.sent.iter().filter(|(_, s)| of_these(s)).map(|(k, _)| k.clone()).collect();
        let (mut there, mut gone, mut unknown) = (Vec::new(), 0usize, 0usize);
        for k in keys {
            let Some(s) = g.sent.get_mut(&k) else { continue };
            match s.copy.as_ref().and_then(|id| found.get(id)) {
                Some(copy) => {
                    let copy = copy.clone();
                    there.extend(g.sent.remove(&k).map(|s| (s, copy)));
                }
                None if read => {
                    g.sent.remove(&k);
                    gone = gone.saturating_add(1);
                }
                None => {
                    s.asked = false;
                    unknown = unknown.saturating_add(1);
                }
            }
        }
        let (to, sources) = (g.to.clone(), g.sources.clone());
        let list: HashMap<MessageKey, Arc<Summary>> = {
            let state = self.folder_state(&to, folder);
            there.iter().filter_map(|(_, k)| state.messages.iter().find(|m| m.key == *k)).map(|m| (m.key.clone(), m.clone())).collect()
        };
        // Deleted for good, where there are no Deleted Items: only once the server of the original
        // says it still has it (its list here may be old).
        let for_good = self.account(&to).is_some_and(|a| a.is_local() && a.folder_beside(folder, FolderRole::Trash).is_none());
        let mut ask: BTreeMap<(String, String), Vec<MessageKey>> = BTreeMap::new();
        let (mut back, mut drop_copies) = (BTreeMap::<(String, String), Vec<Arc<Summary>>>::new(), Vec::new());
        for (s, key) in there {
            match list.get(&key).filter(|copy| is_still(&s.was, copy)) {
                None => gone = gone.saturating_add(1),
                Some(copy) if s.left => {
                    let from = &s.was.key;
                    back.entry((from.account.clone(), from.folder.clone())).or_default().push(self.with_categories(copy, &s.was));
                }
                Some(copy) if for_good && self.has_server(&s.was.key.account) => {
                    let (was, copy) = (s.was.key.clone(), copy.clone());
                    ask.entry((was.account.clone(), was.folder.clone())).or_default().push(was.clone());
                    if let Some(g) = self.work.transfers.gone.get_mut(&n) {
                        g.sent.insert(was, Sent { asked: false, alone: Some(copy), ..s });
                    }
                }
                Some(copy) => drop_copies.push((copy.clone(), s.was.key.clone())),
            }
        }
        for ((account, folder), mut keys) in ask {
            keys.sort();
            self.jobs.push(Job::Transfer { job: transfer::Job::Check { account, folder, undo: n, keys } });
        }
        self.not_taken_back(gone, TRANSFER_UNDO_CHANGED);
        for ((account, folder), mail) in back {
            let same = self.account(&account).is_some_and(|a| sources.get(&account).is_some_and(|was| *was == target_server(&a.config)));
            if same && self.refuse_target(&account, &folder, true).is_ok() {
                self.queue_transfer(&mail, &account, &folder, Way::Back);
            } else {
                self.not_taken_back(mail.len(), TRANSFER_UNDO_NO_PLACE);
            }
        }
        self.drop_copies(&to, folder, drop_copies);
        self.offer_again(n, &to, unknown);
        self.forget_gone();
        self.refresh_list();
    }

    /// `unknown` copies of gesture `n` aren't known to be where they were, `account` not having
    /// said: they stay, and Undo is offered again. Once only at the top while that account is
    /// connected: past that, after the changes made before, which it would keep Undo from.
    fn offer_again(&mut self, n: u64, account: &str, unknown: usize) {
        if unknown == 0 {
            return;
        }
        self.not_taken_back(unknown, TRANSFER_UNDO_LATER);
        if self.undo.iter().any(|u| matches!(u, Undo::Transfer { gesture, .. } if *gesture == n)) {
            return;
        }
        let connected = self.account(account).is_some_and(|a| a.status.is_online());
        let again = self.work.transfers.gone.get_mut(&n).is_some_and(|g| if connected { std::mem::replace(&mut g.unread, true) } else { g.unread });
        let u = Undo::Transfer { gesture: n, also: Vec::new() };
        if again && connected { self.undo.insert(0, u) } else { self.remember(u) }
    }

    /// Whether an account's mail is on a server, which another device may have changed since.
    fn has_server(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| !a.is_local() && a.config.pop.is_none())
    }

    /// Which of the originals `asked` about, in `from` (their account and folder), are still there
    /// ([`transfer::Event::Checked`]): their copies are deleted for good. The copy of one that is
    /// gone may be the last there is: it stays.
    pub(super) fn originals_checked(&mut self, n: u64, from: (&str, &str), asked: &[MessageKey], there: &[MessageKey], read: bool) {
        let there: HashSet<&MessageKey> = there.iter().collect();
        let listed: HashSet<MessageKey> = self.folder_state(from.0, from.1).messages.iter().map(|m| m.key.clone()).collect();
        let Some(g) = self.work.transfers.gone.get_mut(&n) else { return };
        let same = self.accounts.iter().find(|a| a.config.id == from.0).map(|a| target_server(&a.config)) == g.sources.get(from.0).cloned();
        let to = g.to.clone();
        let (mut keys, mut last, mut unknown) = (Vec::new(), 0usize, 0usize);
        for k in asked {
            let Some(s) = g.sent.get_mut(k) else { continue };
            let Some(copy) = s.alone.take() else { continue };
            if !read {
                unknown = unknown.saturating_add(1);
                continue;
            }
            g.sent.remove(k);
            if same && there.contains(k) && listed.contains(k) {
                keys.push(copy.key.clone());
            } else {
                last = last.saturating_add(1);
            }
        }
        if !keys.is_empty() {
            self.apply_op(&to, Op::Expunge { keys, tidy: false });
        }
        self.not_taken_back(last, TRANSFER_UNDO_LAST);
        self.offer_again(n, from.0, unknown);
        self.forget_gone();
        self.refresh_list();
    }

    /// The copy as it goes back, with the categories its original had when the account it is in
    /// doesn't say them (Microsoft 365: they may no longer be known here).
    fn with_categories(&self, copy: &Arc<Summary>, was: &Summary) -> Arc<Summary> {
        if self.account(&copy.key.account).is_none_or(|a| a.config.graph.is_none()) {
            return copy.clone();
        }
        let mut m = Summary::clone(copy);
        let new = was.flags.keywords.iter().filter(|k| !copy.flags.keywords.contains(k));
        m.flags.keywords.extend(new.cloned());
        Arc::new(m)
    }

    /// Copies whose originals are where they were put in Deleted Items. An account on this
    /// computer that has none loses the copy, checked byte for byte when it was made, once its
    /// original is seen in its list.
    pub(super) fn drop_copies(&mut self, account: &str, folder: &str, copies: Vec<(Arc<Summary>, MessageKey)>) {
        let trash = self.account(account).and_then(|a| a.folder_beside(folder, FolderRole::Trash)).map(|f| f.path.clone());
        // Copied into Deleted Items: there already.
        if copies.is_empty() || trash.as_deref() == Some(folder) {
            return;
        }
        if trash.is_none() && self.account(account).is_some_and(AccountState::is_local) {
            let (mut keys, mut alone) = (Vec::new(), 0usize);
            for (copy, was) in copies {
                if self.folder_state(&was.account, &was.folder).find(was.uid).is_some_and(|m| m.key == was) {
                    keys.push(copy.key.clone());
                } else {
                    alone = alone.saturating_add(1);
                }
            }
            if !keys.is_empty() {
                self.apply_op(account, Op::Expunge { keys, tidy: false });
            }
            return self.not_taken_back(alone, TRANSFER_UNDO_LAST);
        }
        let mail: Vec<Arc<Summary>> = copies.into_iter().map(|(m, _)| m).collect();
        let r = self.apart(|s| s.move_messages(&mail, &MoveTarget::Role(FolderRole::Trash))).0;
        if let Err(e) = r {
            log::info!("{account}: copies made here stay: {e}");
            self.not_taken_back(mail.len(), TRANSFER_UNDO_NO_PLACE);
        }
    }

    /// Say that `n` messages stay in the account they were sent to, and why.
    pub(super) fn not_taken_back(&mut self, n: usize, why: &str) {
        if n > 0 {
            self.notice_with("{count} messages weren't taken back: {error}", &[("count", &n.to_string()), ("error", why)], true);
        }
    }

    /// `f`, and what it would have put on Undo rather than there.
    pub(super) fn apart<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> (T, Vec<Undo>) {
        let kept = std::mem::take(&mut self.undo);
        let said = f(self);
        (said, std::mem::replace(&mut self.undo, kept))
    }

    /// Let go of what no Undo can take back any more.
    pub(super) fn forget_gone(&mut self) {
        let on_offer: BTreeSet<u64> =
            self.undo.iter().filter_map(|u| if let Undo::Transfer { gesture, .. } = u { Some(*gesture) } else { None }).collect();
        let t = &mut self.work.transfers;
        let lots = &t.lots;
        t.gone.retain(|n, g| on_offer.contains(n) || g.asking() || (g.undone && lots.values().any(|m| m.undo == Some(*n))));
    }

    /// An account removed: nothing goes back from it nor to it.
    pub(super) fn forget_gone_with(&mut self, account: &str) {
        let t = &mut self.work.transfers;
        for g in t.gone.values_mut() {
            g.sent.retain(|k, _| k.account != account);
        }
        t.gone.retain(|_, g| g.to != account && !g.is_empty());
        let left: BTreeSet<u64> = t.gone.keys().copied().collect();
        self.undo.retain(|u| !matches!(u, Undo::Transfer { gesture, .. } if !left.contains(gesture)));
    }

    /// What undoing gesture `n` does, for the question asked when an agent wants it: a message whose
    /// original is gone, or hidden until it is, comes back; the copy of another goes.
    pub(crate) fn transfer_says(&self, n: u64) -> Vec<UndoSaid> {
        let Some(g) = self.work.transfers.gone.get(&n) else { return Vec::new() };
        let returns = |s: &&Sent| s.left || (s.copy.is_none() && !g.copy);
        let mut out = Vec::new();
        let place = |s: &Sent| ((g.to.clone(), s.folder.clone()), (s.was.key.account.clone(), s.was.key.folder.clone()));
        went_back(g.sent.values().filter(returns).map(place), &mut out);
        let mut copies: BTreeMap<&str, usize> = BTreeMap::new();
        for s in g.sent.values().filter(|s| !returns(s)) {
            let n = copies.entry(&s.folder).or_default();
            *n = n.saturating_add(1);
        }
        out.extend(copies.into_iter().filter_map(|(folder, n)| self.copies_go(&g.to, folder, n)));
        out
    }

    /// Whether the last change Undo takes back is mail sent as `g` was.
    pub(super) fn undo_is_of(&self, g: &Gesture) -> bool {
        let Some(Undo::Transfer { gesture, .. }) = self.undo.last() else { return false };
        self.work.transfers.gone.get(gesture).is_some_and(|x| x.to == g.to && x.sent.values().any(|s| s.folder == g.folder && s.left != g.copy))
    }
}
