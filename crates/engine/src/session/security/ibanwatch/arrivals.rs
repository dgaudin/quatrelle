// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the fraud watch reads the mail that comes into the cache, whatever brought it —
//! a sync downloading new mail ahead (Exchange's Cached Exchange Mode, IMAP, JMAP, Graph), a
//! message opened and downloaded, POP. Most of them tell the window only that a folder changed:
//! the cache notes every source written ([`Store::take_arrivals`]), and the watch takes them
//! from there, each message once. The same reading looks for a mention of the account's own
//! address ([`quatrelle_mime::rich::mention::mentions_own`]), fraud watch on or off: a message
//! that mentions you is marked so in its folder ([`Session::mark_mentioned`]).
//!
//! Reading a stranger's message (parsing it, its HTML made text) is done on the window's
//! watching lane where it has one ([`Session::take_fraud_work`]), here otherwise (the command
//! line, the browser, the tests). What is read is weighed on the session's side, in the order
//! the messages came to the server: a first sync brings the newest first, and a supplier's
//! older number read after its newer one is their history, not a change.
//!
//! Hostile input is bounded: a source over [`SOURCE_MAX`] isn't read, a panic in the parser is
//! a message passed over, so many messages wait at most ([`MAX_WAITING`]), so many are read in
//! one piece of work ([`BATCH`]). Mail that came to the server over a month ago isn't read (what
//! a first sync or Download all brings is the mailbox's past), nor the user's own (Sent Items,
//! Drafts, the Outbox), another mailbox's, a public folder's, an Outlook data file's or the
//! Archives account's (copies). Nothing is read again at a start: only what the cache gets from
//! then on.

use std::collections::VecDeque;
use std::sync::Mutex;

use quatrelle_model::lookalike::iban;
use quatrelle_store::Store;

use super::*;

/// Mail that came to the server longer ago than this isn't read (seconds).
pub(crate) const FRESH_SECS: i64 = 30 * 86_400;
/// Messages waiting to be read, at most: past it, the oldest are let go.
const MAX_WAITING: usize = 4096;
/// Messages read in one piece of work.
const BATCH: usize = 32;
/// What was read waits this long at most (seconds) for the rest to be read before it's weighed.
const WEIGH_AFTER: i64 = 20;
/// Messages read with a number in them, at most, before they're weighed, whatever is left.
const WEIGH_MAX: usize = 200;

/// A message to read: its key; when it came to the server, when the folder in memory says; and
/// its source, when the cache doesn't keep it.
pub(crate) struct Arrival {
    key: MessageKey,
    came: Option<i64>,
    raw: Option<Arc<[u8]>>,
    /// Read for bank account numbers: the fraud watch is on.
    fraud: bool,
    /// The account's own addresses, when it is looked at for a mention of them.
    own: Option<Arc<[String]>>,
}

/// A message read that carries bank account numbers: its print, when it came to the server, its
/// sender, the numbers, and whether it asks for a change of bank details.
pub(crate) struct Scanned {
    key: MessageKey,
    print: u64,
    came: i64,
    from: String,
    ibans: Vec<String>,
    asked: bool,
}

/// What the session and the lane's work share: what the work read, and whether one is out.
#[derive(Default)]
pub(crate) struct Shared {
    done: Vec<Scanned>,
    mentioned: Vec<MessageKey>,
    out: bool,
}

/// What a piece of reading found: the messages with bank account numbers in them, and those
/// that mention the account.
#[derive(Default)]
struct Found {
    scanned: Vec<Scanned>,
    mentioned: Vec<MessageKey>,
}

/// The reading of the mail that comes into the cache.
#[derive(Default)]
pub(crate) struct Reading {
    /// The window reads on a lane of its own ([`Session::take_fraud_work`]).
    lane: bool,
    waiting: VecDeque<Arrival>,
    shared: Arc<Mutex<Shared>>,
    /// Read, waiting to be weighed with the rest; since when (the session's clock).
    read: Vec<Scanned>,
    since: i64,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Work for the window's watching lane: a few messages read.
pub struct FraudWork {
    store: Option<Store>,
    items: Vec<Arrival>,
    now: i64,
    shared: Arc<Mutex<Shared>>,
}

impl FraudWork {
    pub fn run(self) {
        let (store, items, now) = (self.store, self.items, self.now);
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || read_all(store.as_ref(), items, now))).unwrap_or_default();
        let mut shared = lock(&self.shared);
        shared.done.extend(read.scanned);
        shared.mentioned.extend(read.mentioned);
        shared.out = false;
    }
}

/// The messages read: those with a bank account number in them, and those that mention the
/// account.
fn read_all(store: Option<&Store>, items: Vec<Arrival>, now: i64) -> Found {
    // The folders' pages read for when their messages came (a few per piece of work).
    let mut pages: HashMap<(String, String), HashMap<u32, i64>> = HashMap::new();
    let mut out = Found::default();
    for a in items {
        let came = a.came.or_else(|| store.and_then(|s| came_of(s, &a.key, &mut pages))).filter(|t| *t > 0).unwrap_or(now);
        if came < now.saturating_sub(FRESH_SECS) {
            continue;
        }
        let Some(raw) = a.raw.or_else(|| store.and_then(|s| s.read_body(&a.key)).map(Arc::from)) else { continue };
        if raw.len() > SOURCE_MAX {
            continue;
        }
        if let Some(own) = &a.own {
            let html = std::panic::AssertUnwindSafe(|| {
                quatrelle_mime::html_body(&raw).is_some_and(|h| quatrelle_mime::rich::mention::mentions_own(&h, own))
            });
            if std::panic::catch_unwind(html).unwrap_or(false) {
                out.mentioned.push(a.key.clone());
            }
        }
        if !a.fraud {
            continue;
        }
        let found = std::panic::catch_unwind(|| numbers_in(&raw)).unwrap_or_else(|_| {
            log::warn!("fraud watch: a message couldn't be read (the parser failed)");
            None
        });
        if let Some((from, ibans, asked)) = found {
            out.scanned.push(Scanned { print: iban::print(&raw), key: a.key, came, from, ibans, asked });
        }
    }
    out
}

/// When the message came to the server, as its folder's list says (its page read once).
fn came_of(store: &Store, key: &MessageKey, pages: &mut HashMap<(String, String), HashMap<u32, i64>>) -> Option<i64> {
    let k = (key.account.clone(), key.folder.clone());
    if let Some(t) = pages.get(&k).and_then(|p| p.get(&key.uid)) {
        return Some(*t);
    }
    let page = store.load_page_of(&key.account, &key.folder, key.uid).unwrap_or_default();
    let known = pages.entry(k).or_default();
    for m in page.iter().filter(|m| m.key.validity == key.validity) {
        known.insert(m.key.uid, m.received);
    }
    // Not in its list: not asked again.
    Some(*known.entry(key.uid).or_insert(0))
}

/// A source's sender, the bank account numbers its text carries (plain, and HTML made text),
/// and whether it asks for a change; `None` without a sender or a number.
fn numbers_in(raw: &[u8]) -> Option<(String, Vec<String>, bool)> {
    let parsed = quatrelle_mime::parse(raw)?;
    let from = parsed.from.email.trim().to_string();
    if from.is_empty() {
        return None;
    }
    let mut text = parsed.text;
    if let Some(html) = quatrelle_mime::html_body(raw) {
        text.push('\n');
        text.push_str(&quatrelle_mime::html_to_text(&html));
    }
    let ibans = iban::extract(&text);
    if ibans.is_empty() {
        return None;
    }
    let asked = iban::asks_change(&text);
    Some((from, ibans, asked))
}

impl Session {
    /// From now on, the mail the cache gets is read on the window's watching lane
    /// ([`Session::take_fraud_work`]), where it has one.
    pub fn defer_fraud_reading(&mut self, on: bool) {
        self.fraud.reading.lane = on;
    }

    /// Whether a message of this key is the watch's to read: in the account's own folders, and
    /// not the user's own mail.
    fn fraud_reads(&self, key: &MessageKey) -> bool {
        let Some(a) = self.account(&key.account) else { return false };
        // An Outlook data file opened here is old mail; the Archives account's are copies of mail
        // read where it came.
        if a.is_data_file()
            || self.archives_id().as_deref() == Some(key.account.as_str())
            || key.folder == OUTBOX
            || quatrelle_model::job::is_public_folder(&key.folder)
            || a.config.folder_owner(&key.folder).is_some()
        {
            return false;
        }
        match a.folders.iter().find(|f| f.path == key.folder) {
            Some(f) => !matches!(f.role, FolderRole::Sent | FolderRole::Drafts | FolderRole::Outbox) && f.mailbox.is_none() && !f.archive,
            None => true,
        }
    }

    /// When the message came to the server, when its folder is in memory.
    fn came_here(&self, key: &MessageKey) -> Option<i64> {
        let st = self.cache.get(&(key.account.clone(), key.folder.clone())).filter(|st| st.validity == key.validity)?;
        st.find(key.uid).map(|m| m.received).filter(|t| *t > 0)
    }

    fn wait_to_read(&mut self, a: Arrival) {
        let waiting = &mut self.fraud.reading.waiting;
        if waiting.len() >= MAX_WAITING {
            waiting.pop_front();
        }
        waiting.push_back(a);
    }

    /// The sources the cache got since this last looked: those the watch reads wait to be read,
    /// for bank account numbers when the fraud watch is on, for a mention of the account always.
    fn collect_arrivals(&mut self) {
        let Some(store) = self.store.as_ref() else { return };
        let (keys, dropped) = store.take_arrivals();
        if dropped > 0 {
            log::info!("fraud watch: {dropped} message(s) came into the cache faster than they could be read: not read");
        }
        if keys.is_empty() {
            return;
        }
        let fraud = self.prefs.watch_fraud;
        let mut owns: HashMap<String, Arc<[String]>> = HashMap::new();
        for key in keys {
            if !self.fraud_reads(&key) {
                continue;
            }
            let own = owns.entry(key.account.clone()).or_insert_with(|| Arc::from(self.own_addresses_of(&key.account))).clone();
            let own = (!own.is_empty()).then_some(own);
            if fraud || own.is_some() {
                let came = self.came_here(&key);
                self.wait_to_read(Arrival { key, came, raw: None, fraud, own });
            }
        }
    }

    /// A message's source came to the window: read when the cache doesn't keep it (one it keeps
    /// was noted as it was written, or is from before: read then, or old).
    pub(crate) fn read_arrived(&mut self, key: &MessageKey, raw: &[u8]) {
        if !self.prefs.watch_fraud || !self.fraud_reads(key) || self.store.as_ref().is_some_and(|s| s.has_body(key)) {
            return;
        }
        let came = self.came_here(key);
        // A mention in it is looked at as it comes to the window ([`Session::mentioned_arrived`]).
        self.wait_to_read(Arrival { key: key.clone(), came, raw: Some(Arc::from(raw)), fraud: true, own: None });
    }

    /// The work for the watching lane, when messages wait to be read and none is out: the window
    /// sends it to its lane each frame there's one. What the last one read is weighed here.
    pub fn take_fraud_work(&mut self) -> Option<FraudWork> {
        self.collect_arrivals();
        self.weigh_read(false);
        let r = &mut self.fraud.reading;
        if !r.lane || r.waiting.is_empty() {
            return None;
        }
        {
            let mut shared = lock(&r.shared);
            if shared.out {
                return None;
            }
            shared.out = true;
        }
        let n = r.waiting.len().min(BATCH);
        let items = r.waiting.drain(..n).collect();
        Some(FraudWork { store: self.store.clone(), items, now: self.clock.now, shared: r.shared.clone() })
    }

    /// Where the window has no lane: what came into the cache read now (after each event).
    pub(crate) fn read_arrivals_here(&mut self) {
        if self.fraud.reading.lane {
            return;
        }
        self.collect_arrivals();
        if self.fraud.reading.waiting.is_empty() && self.fraud.reading.read.is_empty() {
            return;
        }
        let items: Vec<Arrival> = self.fraud.reading.waiting.drain(..).collect();
        let read = read_all(self.store.as_ref(), items, self.clock.now);
        for key in read.mentioned {
            self.mark_mentioned(&key);
        }
        self.fraud.reading.read.extend(read.scanned);
        self.weigh_read(true);
    }

    /// What was read, weighed once all of it is in (or it waited long enough), in the order the
    /// messages came to the server; a message read before (its print kept) isn't weighed again.
    fn weigh_read(&mut self, all_in: bool) {
        let now = self.clock.now;
        let (done, mentioned, out) = {
            let mut shared = lock(&self.fraud.reading.shared);
            (std::mem::take(&mut shared.done), std::mem::take(&mut shared.mentioned), shared.out)
        };
        // A mention is marked at once: nothing to weigh it with.
        for key in mentioned {
            self.mark_mentioned(&key);
        }
        let r = &mut self.fraud.reading;
        if r.read.is_empty() {
            r.since = now;
        }
        r.read.extend(done);
        if r.read.is_empty() {
            return;
        }
        let all_read = all_in || (r.waiting.is_empty() && !out);
        if !all_read && now.saturating_sub(r.since) < WEIGH_AFTER && r.read.len() < WEIGH_MAX {
            return;
        }
        let mut read = std::mem::take(&mut r.read);
        read.sort_by_key(|s| s.came);
        if !self.prefs.watch_fraud {
            return;
        }
        let own = self.own_addresses();
        let mut touched: Vec<String> = Vec::new();
        for s in read {
            // The user's own mail (copied to themselves) carries the numbers they give out.
            if own.iter().any(|a| a.email.trim().eq_ignore_ascii_case(&s.from)) {
                continue;
            }
            let account = s.key.account.clone();
            let found = {
                let doc = self.fraud_doc(&account);
                (!doc.read_before(s.print)).then(|| iban::audit_found(doc, now, s.came, &s.from, &s.ibans, s.asked).0)
            };
            let Some(findings) = found else { continue };
            log::debug!("fraud watch: {account}: a message with {} bank account number(s) read, {} finding(s)", s.ibans.len(), findings.len());
            if !touched.contains(&account) {
                touched.push(account.clone());
            }
            self.fraud_found(&account, findings);
        }
        // What was read is kept at once: a restart mustn't make the next number the first.
        for account in touched {
            self.save_fraud(&account);
        }
    }
}
