// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rules run here: on mail as it arrives, on a folder's when asked, on what an account sends.
//!
//! A rule may look at more than a message's summary (its text, its headers), or send it on: such
//! a message waits for its source ([`Held`]), fetched, then read a few at a time by the clock so
//! that a folder of thousands never holds the window. What waits is kept on the disk, and taken
//! off it before anything is done: a crash in between leaves a message as it came, never one
//! sent twice. When its source doesn't come for days, a rule that needs it does nothing.

use mime::Ruled;
use quatrelle_model::organize::{Seen, rules_for};

use super::*;

/// An account's messages waiting for their source, kept with its cache.
const HELD_DOC: &str = "rules-held.json";
/// The most that wait of an account's arrivals, and of a run asked for.
const HELD_MAX: usize = 500;
const ASKED_MAX: usize = 2_000;
/// The most sources asked of the network at once, and read in one go of the clock.
const FETCHES_MAX: usize = 8;
pub(super) const READS_MAX: usize = 20;
pub(super) const READ_BYTES_MAX: usize = 4 << 20;
/// A source longer than this isn't read for the rules: what needs it isn't known.
pub(super) const SOURCE_MAX: usize = 25 << 20;
/// How long a source is tried for, and how many times for a run asked for.
const GIVE_UP: i64 = 3 * 86_400;
const ASKED_TRIES: u32 = 2;

/// A message whose rules wait for its source.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Held {
    pub(super) key: MessageKey,
    since: i64,
    #[serde(default)]
    tries: u32,
    #[serde(default)]
    pub(super) next: i64,
    /// On its way from the network.
    #[serde(skip)]
    pub(super) fetching: bool,
    /// Being read on another thread.
    #[serde(skip)]
    pub(super) reading: bool,
    /// Whether its source is in the cache, once looked for: the disk isn't asked again before
    /// something may have changed there.
    #[serde(skip)]
    pub(super) here: Option<bool>,
    /// Its source as it arrived, until it's read: only what the cache didn't keep.
    #[serde(skip)]
    pub(super) raw: Option<Arc<[u8]>>,
    /// One this account sent, in Sent: its source is read when it's here, never asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sent: bool,
    /// The rules of a run asked for (`None`: those there are, on a message that arrived). A run
    /// asked for ends with the session.
    #[serde(skip)]
    asked: Option<Arc<Vec<Rule>>>,
}

impl Held {
    fn new(key: MessageKey, since: i64, sent: bool, asked: Option<Arc<Vec<Rule>>>) -> Held {
        Held { key, since, tries: 0, next: 0, fetching: false, reading: false, here: None, raw: None, sent, asked }
    }
}

/// What a rule asks to be told of in a notification of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleAlert {
    /// Its own words, else the rule's name.
    pub text: String,
    pub message: crate::Told,
    pub from: String,
    pub subject: String,
}

/// What the rules run here have under way.
#[derive(Default)]
pub(crate) struct RulesWork {
    pub(super) held: Vec<Held>,
    /// Taken off the list this session, as they were (Undo gives them back).
    pub(super) let_go: Vec<Rule>,
    pub(super) sendings: HashMap<String, sending::Sendings>,
    /// The messages rules sent that aren't answered for yet: each one's rule.
    pub(super) out: HashMap<u64, String>,
    alerts: Vec<RuleAlert>,
    /// How long the batch being read on another thread has been waited for, and when that was
    /// counted last.
    pub(super) waited: i64,
    pub(super) counted: i64,
    /// How many messages the last run asked for matched so far.
    matched: usize,
}

/// What brought the rules to a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    Arrived,
    Asked,
    Sent,
}

/// What the rules did with some messages, as a whole.
#[derive(Default)]
struct Done {
    /// Those not worth announcing: marked read, deleted, sent to Junk.
    quiet: Vec<MessageKey>,
    /// Mail for another account's folder: sent there once the rest is done.
    across: Vec<(String, String, Arc<Summary>)>,
}

/// Where a message goes: a folder of an account, or nowhere.
enum Dest {
    Folder(String, String),
    Gone,
}

impl Session {
    /// The addresses that are the account's own: what "sent to me" looks for. Its address, the
    /// name it signs in with when that's one, and those mail was sent from through it; each with
    /// any `+detail` too.
    pub fn addresses_of(&self, account: &str) -> Vec<String> {
        let Some(a) = self.account(account) else { return Vec::new() };
        let known = [&a.config.email, &a.config.username].into_iter().map(|e| e.trim().to_string());
        let sent_from = a.config.send_from.iter().filter_map(|f| quatrelle_model::addr::parse_list(f).ok()).flatten().map(|a| a.email);
        let mut out: Vec<String> = Vec::new();
        for e in known.chain(sent_from).filter(|e| e.contains('@')) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&e)) {
                out.push(e);
            }
        }
        out
    }

    /// Whether the account's server runs this rule by itself.
    pub(super) fn runs_there(&self, r: &Rule) -> bool {
        r.server && r.refused.is_none()
    }

    /// Whether the account's mail is known by its headers alone until it's read (IMAP): whether
    /// files come with a message is a guess then.
    fn guesses_files(&self, account: &str) -> bool {
        self.server_kind(account) == Some(ServerKind::Sieve) && !self.account(account).is_some_and(AccountState::is_local)
    }

    /// The rules that hold for `m`, as far as is known of it; `None` when its source has to say.
    fn holding(&self, m: &Summary, rules: &[Rule], turn: Turn, read: Option<&Ruled>, settled: bool) -> Option<Vec<Rule>> {
        let me = self.addresses_of(&m.key.account);
        let seen = Seen {
            summary: m,
            source: read.map(|r| &r.source),
            me: &me,
            categories: &self.prefs.categories,
            guessed: self.guesses_files(&m.key.account),
        };
        // One the server has run already, which can't be told from the summary, is worth no
        // download: what it does again here changes nothing. One that stops the others is.
        let there = |r: &Rule| turn == Turn::Arrived && self.runs_there(r) && !r.stop && r.judge(&seen).is_none();
        // One about the person is the server's to judge: it knows all their addresses, and has
        // done what it says. It does nothing here, so it stops no other either. One that would
        // delete for good by their absence is never judged here at all.
        let theirs = |r: &Rule| (turn == Turn::Arrived && self.runs_there(r) && r.about_me()) || r.loses_by_absence();
        let turns = |r: &&Rule| r.sent == (turn == Turn::Sent) && !there(r) && !theirs(r);
        let holds: Vec<Rule> = rules_for(rules.iter().filter(turns), &seen, settled)?.into_iter().cloned().collect();
        let sends = holds.iter().any(|r| r.sends() && !(turn == Turn::Arrived && self.runs_there(r)));
        (settled || read.is_some() || !sends).then_some(holds)
    }

    /// Run the rules on mail that has just arrived: their actions become ordinary changes.
    /// Returns the keys the rules marked read, deleted or sent to Junk (no need to announce those).
    pub(in crate::session) fn run_rules<M: std::borrow::Borrow<Summary>>(&mut self, msgs: &[M]) -> Vec<MessageKey> {
        if self.rules.iter().all(|r| r.sent || !r.enabled) {
            return Vec::new();
        }
        self.run_on(msgs.iter().map(M::borrow), Turn::Arrived, None)
    }

    /// Run `asked`, or the rules there are, on messages: the keys not worth announcing.
    fn run_on<'m>(&mut self, msgs: impl Iterator<Item = &'m Summary>, turn: Turn, asked: Option<Arc<Vec<Rule>>>) -> Vec<MessageKey> {
        let rules = asked.clone().unwrap_or_else(|| Arc::new(self.rules_in_force()));
        let (mut done, mut waits) = (Done::default(), Vec::new());
        for m in msgs {
            match self.holding(m, &rules, turn, None, false) {
                Some(holds) => {
                    self.rules_work.matched = self.rules_work.matched.saturating_add(usize::from(!holds.is_empty()));
                    self.act(m, &holds, turn, None, &mut done);
                }
                None => waits.push(Held::new(m.key.clone(), self.clock.now, turn == Turn::Sent, asked.clone())),
            }
        }
        self.hold(waits);
        self.finish_acts(&mut done);
        // Those whose source is here already are read at once.
        self.rules_step();
        done.quiet
    }

    /// Have these wait for their source, as many as there is room for.
    fn hold(&mut self, waits: Vec<Held>) {
        let (mut left, mut accounts) = (0usize, BTreeSet::new());
        for h in waits {
            let mine = |x: &&Held| x.key.account == h.key.account && x.asked.is_some() == h.asked.is_some();
            let most = if h.asked.is_some() { ASKED_MAX } else { HELD_MAX };
            if self.rules_work.held.iter().any(|x| x.key == h.key && x.asked.is_some() == h.asked.is_some()) {
                continue;
            }
            if self.rules_work.held.iter().filter(mine).count() >= most {
                left = left.saturating_add(1);
                continue;
            }
            if h.asked.is_none() {
                accounts.insert(h.key.account.clone());
            }
            self.rules_work.held.push(h);
        }
        for a in accounts {
            self.save_held(&a);
        }
        if left > 0 {
            self.notice_with("Too much mail for the rules to read at once: {n} messages were left as they are", &[("n", &left.to_string())], true);
        }
    }

    fn save_held(&self, account: &str) {
        let Some(store) = self.store.as_ref().filter(|_| self.account(account).is_some()) else { return };
        let mine: Vec<&Held> = self.rules_work.held.iter().filter(|h| h.key.account == account && h.asked.is_none()).collect();
        if let Err(e) = store.save_account_doc(account, HELD_DOC, &mine) {
            log::warn!("{account}: the mail waiting for its rules couldn't be kept: {e}");
        }
    }

    /// What waited when the last session ended.
    pub(in crate::session) fn load_held(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for account in self.accounts.iter().map(|a| a.config.id.clone()) {
            let held: Vec<Held> = store.load_account_doc(&account, HELD_DOC).unwrap_or_else(|e| {
                log::warn!("{account}: the mail waiting for its rules couldn't be read: {e}");
                Vec::new()
            });
            self.rules_work.held.extend(held.into_iter().filter(|h| h.key.account == account).take(HELD_MAX));
        }
    }

    /// The account is gone: nothing of it waits.
    pub(in crate::session) fn forget_rules_work(&mut self, account: &str) {
        self.rules_work.held.retain(|h| h.key.account != account);
        self.rules_work.sendings.remove(account);
    }

    /// A message's source came: its rules, if they waited for it.
    pub(in crate::session) fn rules_body(&mut self, key: &MessageKey, raw: &[u8]) {
        if !self.rules_work.held.iter().any(|h| h.key == *key) {
            return;
        }
        if self.body.defer {
            // Read on another thread, with what else waits to be.
            // One too long isn't read, and nothing of it is kept; one in the cache is read there.
            let cached = raw.len() <= SOURCE_MAX && self.store.as_ref().is_some_and(|s| s.has_body(key));
            let raw: Option<Arc<[u8]>> = (!cached).then(|| Arc::from(if raw.len() <= SOURCE_MAX { raw } else { &[] }));
            for h in self.rules_work.held.iter_mut().filter(|h| h.key == *key && !h.reading) {
                (h.fetching, h.here, h.raw) = (false, Some(cached), raw.clone());
            }
            return;
        }
        while let Some(i) = self.rules_work.held.iter().position(|h| h.key == *key) {
            self.rules_settle(i, Some(raw));
        }
    }

    /// It didn't come: tried again later, each time less often.
    pub(in crate::session) fn rules_body_failed(&mut self, key: &MessageKey) {
        let now = self.clock.now;
        for h in self.rules_work.held.iter_mut().filter(|h| h.key == *key && h.fetching) {
            (h.fetching, h.here) = (false, None);
            h.tries = h.tries.saturating_add(1);
            h.next = now.saturating_add(60i64.saturating_mul(1i64 << h.tries.min(8)));
            if h.asked.is_some() {
                h.next = now;
            }
        }
    }

    /// The connection stopped: what was asked of it is asked again.
    pub(in crate::session) fn rules_fetch_lost(&mut self, account: &str) {
        for h in self.rules_work.held.iter_mut().filter(|h| h.key.account == account) {
            (h.fetching, h.here) = (false, None);
        }
    }

    /// Go on with the messages that wait: those whose source is here are read, a few at a time;
    /// the others' is asked for. Called at every frame: the disk is asked once for each, a few
    /// at a time.
    pub(in crate::session) fn rules_step(&mut self) {
        let now = self.clock.now;
        self.rules_read_late();
        // (A source that came and waits to be read is one on its way: only so many in memory.)
        let mut fetching = self.rules_work.held.iter().filter(|h| h.fetching || h.raw.is_some()).count();
        let (mut i, mut reads, mut bytes) = (0usize, 0usize, 0usize);
        while let Some(h) = self.rules_work.held.get(i) {
            // Here, it's for [`Session::take_rules_work`].
            if h.fetching || h.reading || h.next > now || (self.body.defer && (h.raw.is_some() || h.here == Some(true))) {
                i = i.saturating_add(1);
                continue;
            }
            let late = if h.asked.is_some() { h.tries >= ASKED_TRIES } else { now.saturating_sub(h.since) > GIVE_UP };
            let key = h.key.clone();
            // Kept on this computer alone, its source is here or nowhere.
            let late = late || h.sent || self.account(&key.account).is_none_or(AccountState::is_local);
            if h.here == Some(false) && !late && fetching >= FETCHES_MAX {
                i = i.saturating_add(1);
                continue;
            }
            if reads >= READS_MAX || bytes >= READ_BYTES_MAX {
                break;
            }
            reads = reads.saturating_add(1);
            if h.here != Some(false) {
                let raw = if self.body.defer { None } else { self.kept_or_held(&key) };
                if let Some(raw) = raw {
                    bytes = bytes.saturating_add(raw.len());
                    self.rules_settle(i, Some(&raw));
                    continue;
                }
                let here = self.body.defer && self.source_here(&key);
                if let Some(h) = self.rules_work.held.get_mut(i) {
                    h.here = Some(here);
                }
                if here {
                    i = i.saturating_add(1);
                    continue;
                }
            }
            if late || self.held_message(&key).is_none() {
                self.rules_settle(i, None);
                continue;
            }
            if fetching < FETCHES_MAX {
                fetching = fetching.saturating_add(1);
                if let Some(h) = self.rules_work.held.get_mut(i) {
                    h.fetching = true;
                }
                self.jobs.push(Job::FetchBody { key });
            }
            i = i.saturating_add(1);
        }
    }

    /// The message a held one names, if it's still where it was.
    fn held_message(&mut self, key: &MessageKey) -> Option<Summary> {
        self.account(&key.account)?;
        self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == *key && !m.flags.deleted).map(|m| Summary::clone(m))
    }

    /// Run what waited at `i` with its source, or without when it won't come.
    fn rules_settle(&mut self, i: usize, raw: Option<&[u8]>) {
        let read = raw.and_then(|r| Some((r, reading::read(r)?)));
        self.rules_settle_read(i, read.as_ref().map(|(raw, r)| (*raw, r)));
    }

    /// The same, its source read already. It's off the list, and off the disk, before anything is
    /// done.
    pub(super) fn rules_settle_read(&mut self, i: usize, read: Option<(&[u8], &Ruled)>) {
        if i >= self.rules_work.held.len() {
            return;
        }
        let h = self.rules_work.held.remove(i);
        if h.asked.is_none() {
            self.save_held(&h.key.account);
        }
        // Moved, deleted, read by nobody any more: nothing to do.
        let Some(m) = self.held_message(&h.key) else { return };
        let turn = match (&h.asked, h.sent) {
            (Some(_), _) => Turn::Asked,
            (None, true) => Turn::Sent,
            (None, false) => Turn::Arrived,
        };
        let rules = h.asked.unwrap_or_else(|| Arc::new(self.rules_in_force()));
        let holds = self.holding(&m, &rules, turn, read.map(|(_, r)| r), true).unwrap_or_default();
        self.rules_work.matched = self.rules_work.matched.saturating_add(usize::from(!holds.is_empty()));
        let mut done = Done::default();
        self.act(&m, &holds, turn, read, &mut done);
        self.finish_acts(&mut done);
        // Announced as it came: what a rule put out of sight since isn't new mail any more.
        self.new_mail.retain(|n| !done.quiet.contains(&n.key));
    }

    /// Do what the rules `holds` say to `m`, in their order. Its move comes last, so that marks
    /// and copies are made while it's still there, and one move only: the last one asked for.
    fn act(&mut self, m: &Summary, holds: &[Rule], turn: Turn, read: Option<(&[u8], &Ruled)>, done: &mut Done) {
        let a = m.key.account.clone();
        let keys = vec![m.key.clone()];
        let stuck = self.read_only_folder(&a, &m.key.folder);
        let mut dest: Option<Dest> = None;
        for r in holds {
            let there = turn == Turn::Arrived && self.runs_there(r);
            // Its sendings first: a message that couldn't go isn't deleted by the same rule.
            let mut went = true;
            if turn != Turn::Sent && !there {
                for act in r.actions.iter().filter(|x| x.sends()) {
                    went &= self.rule_mail(m, r, act, turn, read);
                }
            }
            for act in &r.actions {
                if there && (act.once() || *act == RuleAction::DeleteForGood) {
                    continue;
                }
                let own = |path: Option<String>| path.map(|p| Dest::Folder(a.clone(), p));
                let trash = || self.account(&a).and_then(|x| x.folder(FolderRole::Trash)).map(|f| f.path.clone());
                match act {
                    RuleAction::MarkRead => {
                        self.apply_op(&a, Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true, all: false });
                        done.quiet.push(m.key.clone());
                    }
                    RuleAction::Flag => self.apply_op(&a, Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on: true, all: false }),
                    RuleAction::Pin => self.apply_op(&a, Op::SetKeyword { keys: keys.clone(), keyword: PINNED.into(), on: true, name: None }),
                    RuleAction::Categorize(c) => {
                        if let Some(c) = self.category(c).cloned() {
                            self.apply_op(&a, Op::SetKeyword { keys: keys.clone(), keyword: c.keyword, on: true, name: Some(c.name) });
                        }
                    }
                    RuleAction::CopyTo(f) => {
                        let to = self.folder(&a, f).filter(|f| f.selectable).map(|f| f.path.clone()).filter(|to| *to != m.key.folder);
                        if let Some(to) = to.filter(|to| !stuck && !self.read_only_folder(&a, to)) {
                            self.apply_op(&a, Op::Copy { keys: keys.clone(), to, ahead: None });
                        }
                    }
                    RuleAction::MoveTo(f) => dest = own(self.folder(&a, f).map(|f| f.path.clone())).or(dest),
                    RuleAction::MoveToRole(r) => dest = own(self.account(&a).and_then(|x| x.folder(*r)).map(|f| f.path.clone())).or(dest),
                    RuleAction::Delete if went => dest = own(trash()).or(dest),
                    // Sent on by this same rule, it may still come back refused: it goes to
                    // Deleted Items, where it can be found.
                    RuleAction::DeleteForGood if went && r.sends() => dest = own(trash()).or(dest),
                    RuleAction::DeleteForGood if went && turn != Turn::Sent => dest = Some(Dest::Gone),
                    RuleAction::Delete | RuleAction::DeleteForGood => {}
                    // A folder a damaged file names out of bounds, or one not here, moves nothing.
                    RuleAction::MoveToAccount { account, folder } => {
                        if act.within_bounds() && self.folder(account, folder).is_some_and(|f| f.selectable) {
                            dest = Some(Dest::Folder(account.clone(), folder.clone()));
                        }
                    }
                    RuleAction::Notify(words) => self.rule_alert(m, r, words),
                    // A server's alone, or done above.
                    RuleAction::SetImportance(_)
                    | RuleAction::Forward(_)
                    | RuleAction::ForwardAsAttachment(_)
                    | RuleAction::Redirect(_)
                    | RuleAction::Reply(_) => {}
                }
            }
        }
        if stuck {
            return;
        }
        // Mail filed in a folder is still new mail (announced, as Outlook does); mail a rule
        // deletes or sends to Junk isn't.
        match dest {
            None => {}
            Some(Dest::Gone) => {
                done.quiet.push(m.key.clone());
                self.apply_op(&a, Op::Expunge { keys, tidy: false });
            }
            Some(Dest::Folder(account, to)) => {
                if (account == a && to == m.key.folder) || self.read_only_folder(&account, &to) {
                    return;
                }
                if account != a {
                    done.across.push((account, to, Arc::new(m.clone())));
                    return;
                }
                if matches!(self.folder(&a, &to).map(|f| f.role), Some(FolderRole::Trash | FolderRole::Junk)) {
                    done.quiet.push(m.key.clone());
                }
                self.apply_op(&a, Op::Move { keys, to });
            }
        }
    }

    fn finish_acts(&mut self, done: &mut Done) {
        let across = std::mem::take(&mut done.across);
        if !across.is_empty() {
            self.rules_move_across(across, &mut done.quiet);
        }
    }

    fn rule_alert(&mut self, m: &Summary, r: &Rule, words: &str) {
        // Bounded: a burst of mail is a few notifications, not hundreds.
        if self.rules_work.alerts.len() < 20 {
            let text = if words.trim().is_empty() { r.name.clone() } else { words.trim().chars().take(200).collect() };
            self.rules_work.alerts.push(RuleAlert {
                text,
                message: crate::Told::of(m),
                from: m.from.display().to_string(),
                subject: m.subject.clone(),
            });
        }
    }

    /// The notifications rules asked for since the last call.
    pub fn take_rule_alerts(&mut self) -> Vec<RuleAlert> {
        std::mem::take(&mut self.rules_work.alerts)
    }

    /// Mark what the accounts' Sent folders hold, when a rule looks at sent mail: what comes
    /// after is what's sent from then on.
    pub(in crate::session) fn mark_sent(&mut self) {
        let sent = |a: &AccountState| a.folder(FolderRole::Sent).map(|f| (a.config.id.clone(), f.path.clone()));
        for (account, folder) in self.accounts.iter().filter_map(sent).collect::<Vec<_>>() {
            if !self.rules.iter().any(|r| r.sent && r.enabled) {
                self.seen_uid.remove(&(account, folder));
            } else if !self.seen_uid.contains_key(&(account.clone(), folder.clone())) {
                self.sent_arrived(&account, &folder);
            }
        }
    }

    /// A Sent folder changed: the rules for sent mail run on what is new there.
    pub(in crate::session) fn sent_arrived(&mut self, account: &str, folder: &str) {
        let of_account = |r: &Rule| r.sent && r.enabled && r.account.as_deref().is_none_or(|a| a == account);
        if !self.rules.iter().any(of_account) || self.folder(account, folder).is_none_or(|f| f.role != FolderRole::Sent) {
            return;
        }
        let k = (account.to_string(), folder.to_string());
        let seen = self.seen_uid.get(&k).copied();
        let st = self.folder_state(account, folder);
        let max = st.messages.iter().map(|m| m.key.uid).max().unwrap_or(0);
        let new = |m: &&Arc<Summary>| seen.is_some_and(|s| m.key.uid > s) && m.key.validity == st.validity;
        let fresh: Vec<Summary> = st.messages.iter().filter(new).map(|m| Summary::clone(m)).collect();
        self.seen_uid.insert(k, max);
        // Sent from here or elsewhere, today: not what a sync after weeks away brings back, nor
        // what was moved there.
        let me = self.addresses_of(account);
        let day = self.clock.now.saturating_sub(86_400);
        let mine = |m: &&Summary| m.date >= day && me.iter().any(|a| quatrelle_model::organize::same_person(a, &m.from.email));
        let msgs: Vec<Summary> = fresh.iter().filter(mine).cloned().collect();
        self.run_on(msgs.iter(), Turn::Sent, None);
    }

    /// Run the rules (or one) now, on the list on screen, on the mail already in the Inbox of
    /// the accounts they apply to, or on one folder's, as Outlook's "run this rule now". What
    /// would leave, or be gone for good, is said first ([`Session::rules_run_ask`]) unless
    /// `confirmed`.
    pub fn run_rules_now(&mut self, only: Option<usize>, scope: RulesScope, confirmed: bool) -> CmdResult {
        let (rules, msgs) = self.rules_run_plan(only, &scope)?;
        if let Some(ask) = self.rules_run_ask(&rules, &msgs)?.filter(|_| !confirmed) {
            return Ok(serde_json::json!({ "ask": ask }));
        }
        let (n, waits) = self.run_asked(rules, &msgs);
        match (n, waits) {
            (1, 0) => self.notice("Rules ran on the mail there now: 1 message matched", false),
            (n, 0) => self.notice_with("Rules ran on the mail there now: {n} messages matched", &[("n", &n.to_string())], false),
            (n, w) => self.say_reading(n, w),
        }
        Ok(serde_json::json!({ "matched": n, "reading": waits }))
    }

    fn say_reading(&mut self, n: usize, waits: usize) {
        self.notice_with(
            "Rules ran on the mail there now: {n} messages matched, {waiting} more are being read",
            &[("n", &n.to_string()), ("waiting", &waits.to_string())],
            false,
        );
    }

    /// Run `rules` on `msgs`: how many matched, and how many wait for their source.
    fn run_asked(&mut self, rules: Vec<Rule>, msgs: &[Arc<Summary>]) -> (usize, usize) {
        self.rules_work.matched = 0;
        self.run_on(msgs.iter().map(Arc::as_ref), Turn::Asked, Some(Arc::new(rules)));
        (self.rules_work.matched, self.rules_work.held.iter().filter(|h| h.asked.is_some()).count())
    }

    /// The rules of a run asked for, and the messages it looks at.
    pub(super) fn rules_run_plan(&mut self, only: Option<usize>, scope: &RulesScope) -> Result<(Vec<Rule>, Vec<Arc<Summary>>), CmdError> {
        let rules: Vec<Rule> = match only {
            Some(i) => {
                let r = self.rules.get(i).cloned().ok_or_else(|| CmdError::Params(format!("no rule {i}")))?;
                if r.sent {
                    return Err(CmdError::Disabled("a rule for the mail you send runs as it's sent".into()));
                }
                if r.loses_by_absence() {
                    self.runs_here_refusal(&r)?;
                }
                vec![Rule { enabled: true, ..r }]
            }
            None => self.rules.iter().filter(|r| !r.loses_by_absence()).cloned().collect(),
        };
        let only_account = only.and_then(|_| rules.first()).and_then(|r| r.account.clone());
        let folders: Vec<(String, String)> = match scope {
            RulesScope::List => return Ok((rules, self.list.clone())),
            RulesScope::Inbox => self
                .accounts
                .iter()
                .filter(|a| only_account.as_ref().is_none_or(|o| *o == a.config.id))
                .filter_map(|a| a.folder(FolderRole::Inbox).map(|f| (a.config.id.clone(), f.path.clone())))
                .collect(),
            // A rule made from a message in another folder runs on that folder's mail: the
            // rule's account's, else the one on screen.
            RulesScope::Folder { account, folder } => {
                let account = account
                    .clone()
                    .or_else(|| only_account.clone())
                    .or_else(|| self.current_account().map(|a| a.config.id.clone()))
                    .ok_or_else(|| CmdError::Params("`account` is required".into()))?;
                if self.folder(&account, folder).is_none() {
                    return Err(CmdError::Params(format!("no folder `{folder}` in that account")));
                }
                vec![(account, folder.clone())]
            }
        };
        let mut msgs = Vec::new();
        for (a, f) in &folders {
            msgs.extend(self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted).cloned());
        }
        Ok((rules, msgs))
    }

    /// A rule the account's server keeps, and the mail of its Inbox, to run it here.
    pub(super) fn server_rule_plan(&mut self, account: &str, id: &str) -> Result<(Vec<Rule>, Vec<Arc<Summary>>), CmdError> {
        let f = self
            .foreign_rules
            .iter()
            .find(|r| r.account == account && r.id == id)
            .ok_or_else(|| CmdError::Params(format!("no rule `{id}` on that server")))?;
        let rule = f.rule.clone().ok_or_else(|| {
            CmdError::Disabled("Quatrelle can't run this rule here: it uses a condition or an action Quatrelle doesn't know".into())
        })?;
        let rule = Rule { enabled: true, account: Some(account.to_string()), sent: false, ..rule };
        self.runs_here_refusal(&rule)?;
        let inbox = self.account(account).and_then(|a| a.folder(FolderRole::Inbox)).map(|x| x.path.clone());
        let Some(inbox) = inbox else { return Err(CmdError::Disabled("that account has no Inbox yet".into())) };
        let msgs = self.folder_state(account, &inbox).messages.iter().filter(|m| !m.flags.deleted).cloned().collect();
        Ok((vec![rule], msgs))
    }

    /// Run one of the server's own rules on the mail already in the Inbox (Outlook's "Run this
    /// rule now"): only for a rule every part of which Quatrelle knows, and can do itself.
    pub fn run_server_rule(&mut self, account: &str, id: &str, confirmed: bool) -> CmdResult {
        let (rules, msgs) = self.server_rule_plan(account, id)?;
        if let Some(ask) = self.rules_run_ask(&rules, &msgs)?.filter(|_| !confirmed) {
            return Ok(serde_json::json!({ "ask": ask }));
        }
        let (n, waits) = self.run_asked(rules, &msgs);
        match (n, waits) {
            (1, 0) => self.notice("The rule ran on the mail there now: 1 message matched", false),
            (n, 0) => self.notice_with("The rule ran on the mail there now: {n} messages matched", &[("n", &n.to_string())], false),
            (n, w) => self.say_reading(n, w),
        }
        Ok(serde_json::json!({ "matched": n, "reading": waits }))
    }

    /// What a run asked for would send, and delete for good: how many messages at most, and to
    /// whom. `None` when neither.
    pub(super) fn rules_run_ask(&self, rules: &[Rule], msgs: &[Arc<Summary>]) -> Result<Option<asked::RunAsk>, CmdError> {
        let grave = |r: &Rule| r.sends() || r.actions.contains(&RuleAction::DeleteForGood);
        if !rules.iter().any(|r| r.enabled && !r.sent && grave(r)) {
            return Ok(None);
        }
        let mut ask = asked::RunAsk::default();
        for m in msgs {
            let me = self.addresses_of(&m.key.account);
            let guessed = self.guesses_files(&m.key.account);
            let seen = Seen { summary: m, source: None, me: &me, categories: &self.prefs.categories, guessed };
            let (mut sends, mut gone, mut sure) = (0usize, false, true);
            for r in rules.iter().filter(|r| !r.sent) {
                let holds = r.judge(&seen);
                if holds == Some(false) {
                    continue;
                }
                sure &= holds.is_some() || !grave(r);
                sends = sends.saturating_add(r.actions.iter().filter(|a| a.sends()).count());
                gone |= !r.sends() && r.actions.contains(&RuleAction::DeleteForGood);
                if r.sends() {
                    ask.replies |= r.actions.iter().any(|a| matches!(a, RuleAction::Reply(_)));
                    for a in r.recipients() {
                        if !ask.to.iter().any(|t| t.eq_ignore_ascii_case(&a)) {
                            ask.to.push(a);
                        }
                    }
                }
                if holds == Some(true) && r.stop {
                    break;
                }
            }
            ask.sends = ask.sends.saturating_add(sends);
            ask.deletes = ask.deletes.saturating_add(usize::from(gone));
            ask.unread = ask.unread.saturating_add(usize::from(!sure));
        }
        if ask.sends == 0 && ask.deletes == 0 {
            return Ok(None);
        }
        // Asked for all at once, more than rules may send in an hour is refused as a whole.
        if ask.sends > sending::HOUR_MAX && ask.unread == 0 {
            return Err(CmdError::Disabled(format!(
                "that would send {} messages: rules send {} an hour at most. Run it on fewer messages",
                ask.sends,
                sending::HOUR_MAX
            )));
        }
        Ok(Some(ask))
    }
}
