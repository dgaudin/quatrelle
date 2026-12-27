// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What JMAP sync keeps between runs (states, ids), and messages' summaries from their properties.

use std::sync::Arc;

use super::*;

pub(crate) mod counter;
mod ids;
mod old;
mod right;
mod ticks;
use counter::Counter;
pub(crate) use ids::Ids;
pub use old::{Checked, Said, mark_of};
pub use ticks::{TICKS_TRIES, Ticks};

/// What an account keeps between syncs: the numbers given to message ids, and the mailbox id
/// behind each folder path.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// The last number given here (what numbers are still to give is `counter`'s to say).
    #[serde(default)]
    pub(super) next: u32,
    /// Gives each number once, for every connection of the account.
    #[serde(skip)]
    counter: Arc<Counter>,
    /// Written by a version that sets its numbers aside. One from before leaves it out as it
    /// writes the numbering again: run in between, it's known by that, and the numbers it gave
    /// are taken for old ones ([`old`]).
    #[serde(default)]
    counted: bool,
    /// What the messages shown from no list on this run were shown as ([`State::shown`]).
    #[serde(skip)]
    shown: HashMap<u32, u64>,
    /// Both ways, each id kept small ([`Ids`]): an Exchange id is some 150 characters, and a
    /// 530,000-message mailbox's ids were in memory twice, three times during a full sync —
    /// some 500 MB.
    #[serde(default)]
    pub(super) ids: Ids,
    #[serde(default)]
    pub mailboxes: BTreeMap<String, String>,
    /// The folders of other mailboxes opened in the account: folder path → the mailbox's
    /// address (Microsoft Graph reaches them under `/users/<address>`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub owners: BTreeMap<String, String>,
    /// Messages a search of the server found in each folder (issue #4), kept there past the
    /// newest window while the server has them there.
    #[serde(default)]
    pub found: BTreeMap<String, Vec<u32>>,
    /// Microsoft Graph's delta links (issue #460), by folder id: asked, each says what changed
    /// in its folder since the last ask.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deltas: BTreeMap<String, String>,
    /// The age of mail kept when each delta link was kept: another one lists the folder again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub delta_since: BTreeMap<String, u32>,
    /// What each delta link says the changes of, but for those of a folder's newest window.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub delta_of: BTreeMap<String, LinkOf>,
    /// The folders whose delta link says each message's categories and whether it's in Other. One
    /// kept by a version that asked for neither never does: its folder is listed once more. (Kept
    /// apart, for that version to read the rest as it did.)
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub delta_sorts: std::collections::BTreeSet<String>,
    /// First delta rounds of whole folders that stopped on the way, by folder id: gone on with on
    /// this run, begun again on the next.
    #[serde(skip)]
    rounds: BTreeMap<String, Arc<Round>>,
    /// The server refused a delta query on this run: its folders are listed whole.
    #[serde(skip)]
    pub delta_refused: bool,
    /// A reader's ([`State::reserve`]): the folders whose delta link it kept or let go, for
    /// [`State::absorb`] to take as it left them.
    #[serde(skip)]
    delta_touched: std::collections::BTreeSet<String>,
    /// The messages moved out of each folder (by its id) since its delta link was kept
    /// ([`State::moved`]).
    #[serde(skip)]
    left: HashMap<String, std::collections::HashSet<u32>>,
    /// Where each folder was when last read in full (Exchange): a folder found as it was is
    /// left alone — one look at it rather than a listing of up to its whole window, folder after
    /// folder, every pass.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, FolderMark>,
    /// Exchange: the one pass reading the follow-ups marked complete before they were read here
    /// ([`Ticks`]).
    #[serde(default, skip_serializing_if = "Ticks::is_new", deserialize_with = "ticks::lenient")]
    pub ticks: Ticks,
    /// Exchange: the one pass reading the messages replied to or forwarded before they were read
    /// here ([`Ticks`] too).
    #[serde(default, skip_serializing_if = "Ticks::is_new", deserialize_with = "ticks::lenient")]
    pub replies: Ticks,
    /// Exchange: the one pass reading what mail kept before this version read it is (meeting
    /// messages, reports, S/MIME…: [`Ticks`] too).
    #[serde(default, skip_serializing_if = "Ticks::is_new", deserialize_with = "ticks::lenient")]
    pub kinds: Ticks,
    /// Exchange: the one pass reading the follow-ups Outlook flagged before they were read here
    /// (their dates and reminder: a sync that asks only what changed never brings them), as
    /// [`Ticks`] too.
    #[serde(default, skip_serializing_if = "Ticks::is_new", deserialize_with = "ticks::lenient")]
    pub follow_ups: Ticks,
    /// Exchange: the folders that pass failed in this run, not asked again before Quatrelle
    /// next starts ([`State::kinds_failed`]); never written.
    #[serde(skip)]
    kinds_put_off: std::collections::BTreeSet<String>,
    /// What was last written ([`State::fingerprint`]): the same isn't written again.
    #[serde(skip)]
    saved: std::cell::Cell<u64>,
    /// A reader's ([`State::reserve`]): the numbering it started from, looked up, never changed.
    #[serde(skip)]
    base: Option<Arc<Numbering>>,
    /// A reader's: the numbers it gave since it last told ([`State::take_given`]).
    #[serde(skip)]
    given: Vec<(String, u32)>,
}

/// The messages a folder's delta link says the changes of, when it isn't asked for its newest
/// window: a link of one is never asked of a list kept for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkOf {
    /// All of the time kept, asked by date: few enough for a delta query to say.
    TimeKept,
    /// The whole folder.
    Whole,
}

/// A whole folder's delta round read in part, all it said so far in the folder's list.
#[derive(Clone, Debug, Default)]
pub struct Round {
    /// The address of its next page.
    pub next: String,
    /// The numbers of the messages it said.
    pub said: std::collections::HashSet<u32>,
}

/// An account's numbering as it was when a full sync handed folders to readers of their own:
/// one copy shared by them all.
#[derive(Debug, Default)]
pub struct Numbering {
    ids: Ids,
}

/// A folder as it was when last read in full: its last change as the server stamps it, its
/// counts, the window it was read with, and when (seconds) — a mark this old isn't trusted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMark {
    pub stamp: String,
    pub total: u32,
    pub unread: u32,
    pub window: usize,
    pub at: i64,
    /// How many of its newest were to be kept downloaded then (more asked: it's read again).
    #[serde(default)]
    pub ahead: usize,
    /// Exchange's state of the folder as read (`SyncFolderItems`): the next read asks only what
    /// changed since. Empty: unknown, the folder is listed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sync: String,
    /// When the folder was found too big to follow by its changes (Exchange: more than a state
    /// is read for): it's listed without asking again until a week later. Asked at every pass,
    /// two folders of 100,000 reports each took a quarter of an hour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_big: Option<i64>,
    /// The age kept then ([`SyncOptions::since_days`]): another one lists the folder again.
    #[serde(default)]
    pub days: u32,
    /// Exchange: its messages' categories were read (they weren't before Quatrelle read
    /// categories: those Outlook put on earlier are asked for once).
    #[serde(default)]
    pub categories: bool,
}

/// Messages a folder's search of the server brings in, at most.
pub const FOUND_MAX: usize = 500;

pub(super) const STATE_DOC: &str = "jmap.json";

/// Said (before why) when an account's numbering couldn't be read: its mail isn't synchronized.
/// Translated whole by `i18n::error`, which cuts at the first `: `: keep it free of one.
pub const NUMBERING_UNREAD: &str = "this account's message numbering couldn't be read, so its mail isn't synchronized for now";

/// Said of a message the server didn't say the nature of, asked before it's changed or downloaded:
/// nothing was done with it.
pub const UNSAID: &str = "it didn't say which message this is, so nothing was done with it";

/// How [`State::mailbox`] says a folder isn't in the listing it holds: not the server's word, and
/// the listing may only be behind (a folder renamed or made since it was read).
pub const NO_FOLDER: &str = "there is no folder ";

impl State {
    /// Whose mailbox a folder is in, when it's another one opened in the account.
    pub fn owner(&self, path: &str) -> Option<&str> {
        self.owners.get(path).map(String::as_str)
    }

    /// What the account kept (none yet: an empty numbering). One that can't be read, or is damaged,
    /// is an error and stays where it is, as it is (never set aside, never written over): taken for
    /// an empty one, every message would be numbered again and the whole account downloaded again,
    /// an old number standing for another message besides.
    pub fn load(store: &Store, account: &str) -> Result<State> {
        let mut s: State = store.load_account_doc_strict(account, STATE_DOC)?;
        s.next = s.next.max(s.ids.numbers().max().unwrap_or(0));
        let as_read = s.fingerprint();
        s.saved.set(as_read);
        s.count_from(store, account, as_read)?;
        s.counted = true;
        Ok(s)
    }

    /// The server's id of the account's folder `path`, as last kept: for whoever has no use for the
    /// numbering, tens of megabytes for a big mailbox, none of which is held. `None`: not listed,
    /// or it couldn't be read.
    pub fn kept_mailbox(store: &Store, account: &str, path: &str) -> Option<String> {
        #[derive(Default, Deserialize)]
        struct Folders {
            #[serde(default)]
            mailboxes: BTreeMap<String, String>,
        }
        store.load_account_doc_strict::<Folders>(account, STATE_DOC).ok()?.mailboxes.remove(path)
    }

    /// A numbering of its own, read from no store: numbers from 1, noted nowhere (tests).
    /// ([`State::default`] stands for one not read: it gives none, and is never kept.)
    #[doc(hidden)]
    pub fn on_its_own() -> State {
        State { counter: Counter::on_its_own(), ..State::default() }
    }

    /// A digest of what's kept: what was written is written again only once it has changed.
    /// The numbering of a big mailbox is tens of megabytes, and it was rewritten after every
    /// folder read, changed or not.
    fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.next, self.ids.len(), self.counted).hash(&mut h);
        self.ids.numbers().fold(0u64, |a, n| a.wrapping_add(u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15))).hash(&mut h);
        self.mailboxes.hash(&mut h);
        self.owners.hash(&mut h);
        self.found.hash(&mut h);
        for (k, m) in &self.marks {
            (k, &m.stamp, m.total, m.unread, m.window, m.at, m.ahead, &m.sync).hash(&mut h);
        }
        self.ticks.hash(&mut h);
        self.replies.hash(&mut h);
        self.kinds.hash(&mut h);
        self.follow_ups.hash(&mut h);
        // Which folders have a link, and of what (not the link itself, new at every sync: an
        // older one says what changed since then too). A folder whose messages were all numbered
        // before is asked what changed at the next start, not said whole again.
        for id in self.deltas.keys() {
            (id, self.delta_since.get(id), self.delta_of.get(id), self.delta_sorts.contains(id)).hash(&mut h);
        }
        h.finish()
    }

    /// Keep the numbering on disk — never an empty one over the one there: a state that lost
    /// its ids (a mistake, a connection refused mid-way) would take every cached message's key
    /// with it, and the next sync would wipe the folder states and download everything again.
    /// Nor one that was never read, whatever came into it since.
    pub fn save(&self, store: &Store, account: &str) -> Result<()> {
        if self.ids.is_empty() {
            return Ok(());
        }
        if self.counter.is_unread() {
            log::error!("{account}: a numbering that was never read isn't kept over the one there");
            return Ok(());
        }
        let now = self.fingerprint();
        if now == self.saved.get() {
            return Ok(());
        }
        store.save_account_doc(account, STATE_DOC, self)?;
        self.saved.set(now);
        Ok(())
    }

    /// The number standing for a message id: given on first sight, never one given before, even
    /// to a message since forgotten or by a run cut short ([`counter`]). An error when it can't
    /// be noted as given (the disk failing).
    pub fn number(&mut self, id: &str) -> Result<u32> {
        if let Some(n) = self.known(id) {
            return Ok(n);
        }
        let n = self.counter.next()?;
        self.set_number(id, n);
        Ok(n)
    }

    /// Give an id the number it had: a message found again after the numbering lost it.
    pub fn set_number(&mut self, id: &str, n: u32) {
        self.ids.insert(id, n);
        self.next = self.next.max(n);
        self.counter.past(n);
        if self.base.is_some() {
            self.given.push((id.to_string(), n));
        }
    }

    /// How many message ids the numbering knows (none: it numbered nothing yet).
    pub fn len(&self) -> usize {
        self.ids.len() + self.base.as_ref().map_or(0, |b| b.ids.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The message id a number stands for.
    pub fn id(&self, n: u32) -> Option<String> {
        self.ids.id(n).or_else(|| self.base.as_ref().and_then(|b| b.ids.id(n)))
    }

    /// The message id a number stands for, when it's surely the message listed: not one given
    /// before numbers were set aside that the server hasn't confirmed ([`State::to_check`]).
    /// What's done unasked (a source downloaded ahead) goes by it.
    pub fn sure_id(&self, n: u32) -> Option<String> {
        if self.counter.unsure(n) { None } else { self.id(n) }
    }

    /// The number a message id has, if it has one (none is given).
    pub fn known(&self, id: &str) -> Option<u32> {
        self.ids.get(id).or_else(|| self.base.as_ref().and_then(|b| b.ids.get(id)))
    }

    /// The mailbox id behind a folder path; one this state doesn't list is refused with words
    /// starting [`NO_FOLDER`].
    pub fn mailbox(&self, path: &str) -> Result<&str> {
        self.mailboxes.get(path).map(String::as_str).ok_or_else(|| Error::No(format!("{NO_FOLDER}{} on the server", utf7::decode(path))))
    }

    /// A copy of this state for a connection syncing on its own: it takes its numbers where this
    /// one does, so that two connections never give the same number to different messages. Those
    /// it gave are taken back by [`State::absorb`].
    ///
    /// It knows the numbers given before (`numbering`, [`State::numbering`]): one that didn't
    /// numbered every message of a folder it listed again (their downloads thrown away, edits
    /// made meanwhile on the old numbers lost) and ignored the read marks and deletions of the
    /// messages it had.
    pub fn reserve(&self, numbering: &Arc<Numbering>) -> State {
        State {
            next: self.next,
            counter: self.counter.clone(),
            counted: self.counted,
            shown: HashMap::new(),
            ids: Ids::default(),
            mailboxes: self.mailboxes.clone(),
            owners: self.owners.clone(),
            found: BTreeMap::new(),
            // Its folders are asked what changed, as this connection would ask them: without the
            // links, every full sync paid a first round and the whole window again, folder after
            // folder, the reader's new links thrown away with it.
            deltas: self.deltas.clone(),
            delta_since: self.delta_since.clone(),
            delta_of: self.delta_of.clone(),
            delta_sorts: self.delta_sorts.clone(),
            rounds: self.rounds.clone(),
            delta_refused: self.delta_refused,
            delta_touched: std::collections::BTreeSet::new(),
            left: HashMap::new(),
            marks: self.marks.clone(),
            ticks: self.ticks.clone(),
            replies: self.replies.clone(),
            kinds: self.kinds.clone(),
            follow_ups: self.follow_ups.clone(),
            kinds_put_off: self.kinds_put_off.clone(),
            saved: std::cell::Cell::new(0),
            base: Some(numbering.clone()),
            given: Vec::new(),
        }
    }

    /// The numbering as it is, for readers of their own ([`State::reserve`]).
    pub fn numbering(&self) -> Arc<Numbering> {
        Arc::new(Numbering { ids: self.ids.clone() })
    }

    /// A reader's: the numbers it gave since it last told, for the main connection to know them
    /// at once ([`State::learn`]) — not only once the reader is done, a whole first sync later,
    /// while a message it brought in is read and the mark found no number to go to the server.
    pub fn take_given(&mut self) -> Vec<(String, u32)> {
        std::mem::take(&mut self.given)
    }

    /// The numbers a reader gave ([`State::take_given`]).
    pub fn learn(&mut self, given: Vec<(String, u32)>) {
        for (id, n) in given {
            self.ids.insert(&id, n);
            self.next = self.next.max(n);
        }
    }

    /// Take what a connection of its own numbered while it read folders.
    pub fn absorb(&mut self, other: State) {
        self.ids.absorb(&other.ids);
        self.next = self.next.max(other.next);
        // A folder it listed for the first time, or another mailbox it met.
        for (path, id) in other.mailboxes {
            self.mailboxes.entry(path).or_insert(id);
        }
        self.owners.extend(other.owners);
        // The folders it read, as they were: the newer mark of each (it started from a copy of
        // these, so its other marks are older than any this connection set meanwhile).
        for (folder, m) in other.marks {
            if self.marks.get(&folder).is_none_or(|cur| cur.at < m.at) {
                self.marks.insert(folder, m);
            }
        }
        // The folders it gave the passes for completed follow-ups, for replies and forwards, and
        // for what mail is; and those the last failed in (counted there, not again here).
        self.ticks.absorb(other.ticks);
        self.replies.absorb(other.replies);
        self.kinds.absorb(other.kinds);
        self.follow_ups.absorb(other.follow_ups);
        for f in other.kinds_put_off {
            self.put_off_kinds(&f);
        }
        // The delta links of the folders it read, as it left them (kept, or let go); a refusal
        // stands for the whole account, as on this connection.
        if other.delta_refused {
            self.refuse_deltas();
        } else {
            for id in other.delta_touched {
                match (other.deltas.get(&id), other.delta_since.get(&id)) {
                    (Some(link), Some(days)) => self.keep_delta(&id, link.clone(), *days, other.delta_of.get(&id).copied()),
                    _ => self.drop_delta(&id),
                }
                match other.rounds.get(&id) {
                    Some(round) => self.rounds.insert(id, round.clone()),
                    None => self.rounds.remove(&id),
                };
            }
        }
    }

    /// Keep folder `id`'s delta link, with the age of mail kept then and what it says the changes
    /// of (`None`: its newest window).
    pub fn keep_delta(&mut self, id: &str, link: String, since_days: u32, of: Option<LinkOf>) {
        self.left.remove(id);
        self.deltas.insert(id.to_string(), link);
        self.delta_since.insert(id.to_string(), since_days);
        self.delta_sorts.insert(id.to_string());
        match of {
            Some(of) => self.delta_of.insert(id.to_string(), of),
            None => self.delta_of.remove(id),
        };
        self.touch_delta(id);
    }

    /// Let go of folder `id`'s delta link: it's listed whole next.
    pub fn drop_delta(&mut self, id: &str) {
        self.left.remove(id);
        self.deltas.remove(id);
        self.delta_since.remove(id);
        self.delta_of.remove(id);
        self.delta_sorts.remove(id);
        self.touch_delta(id);
    }

    /// The server moved `keys` to the folder `to`. One back in a folder it left since that folder's
    /// link was kept (deleted, then undone at once) may not be among what the link says: the folder
    /// is as it was, but the list here let the message go. The folder is listed whole next.
    pub fn moved(&mut self, keys: &[MessageKey], to: &str) {
        for k in keys.iter().filter(|k| k.folder != to) {
            let Some(from) = self.mailboxes.get(&k.folder).filter(|id| self.deltas.contains_key(*id)) else { continue };
            self.left.entry(from.clone()).or_default().insert(k.uid);
        }
        let Some(id) = self.mailboxes.get(to).cloned() else { return };
        if self.left.get(&id).is_some_and(|gone| keys.iter().any(|k| gone.contains(&k.uid))) {
            self.drop_delta(&id);
        }
    }

    /// Keep folder `id`'s round, stopped on the way, to go on with.
    pub fn keep_round(&mut self, id: &str, round: Round) {
        self.rounds.insert(id.to_string(), Arc::new(round));
        self.touch_delta(id);
    }

    /// Folder `id`'s round that stopped on the way, taken to be gone on with.
    pub fn take_round(&mut self, id: &str) -> Option<Round> {
        let round = self.rounds.remove(id)?;
        self.touch_delta(id);
        Some(Arc::unwrap_or_clone(round))
    }

    /// Let go of folder `id`'s round.
    pub fn drop_round(&mut self, id: &str) {
        if self.rounds.remove(id).is_some() {
            self.touch_delta(id);
        }
    }

    /// The server refused a delta query: every folder is listed whole on this run.
    pub fn refuse_deltas(&mut self) {
        self.delta_refused = true;
        self.deltas.clear();
        self.delta_since.clear();
        self.delta_of.clear();
        self.delta_sorts.clear();
        self.rounds.clear();
    }

    fn touch_delta(&mut self, id: &str) {
        if self.base.is_some() {
            self.delta_touched.insert(id.to_string());
        }
    }

    /// Forget numbers no cached message uses any more.
    pub fn prune(&mut self, keep: &std::collections::HashSet<u32>) {
        self.ids.retain(|n| keep.contains(&n));
        for v in self.found.values_mut() {
            v.retain(|n| keep.contains(n));
        }
        self.found.retain(|_, v| !v.is_empty());
    }

    /// Whether a search of the server found this message in this folder (kept past the window).
    pub fn was_found(&self, folder: &str, n: u32) -> bool {
        self.found.get(folder).is_some_and(|v| v.contains(&n))
    }

    /// What a folder's search of the server found, added to what earlier ones did (the newest
    /// finds first, [`FOUND_MAX`] at most), as IMAP keeps what it fetches.
    pub fn add_found(&mut self, folder: &str, found: &[u32]) {
        if found.is_empty() || (self.found.len() >= 1000 && !self.found.contains_key(folder)) {
            return;
        }
        let v = self.found.entry(folder.to_string()).or_default();
        let mut next: Vec<u32> = found.to_vec();
        next.extend(v.iter().filter(|n| !found.contains(n)));
        next.truncate(FOUND_MAX);
        *v = next;
    }

    /// Keep, of a folder's finds, those its server still has there.
    pub fn keep_found(&mut self, folder: &str, still: impl Fn(u32) -> bool) {
        if let Some(v) = self.found.get_mut(folder) {
            v.retain(|n| still(*n));
            if v.is_empty() {
                self.found.remove(folder);
            }
        }
    }

    /// The server ids of a folder's cached messages that are there only because a search found
    /// them (out of the newest window `wanted`): to check they're still there, and their flags.
    pub fn found_outside(&self, folder: &str, cached: &[Summary], wanted: &HashMap<u32, Flags>) -> Vec<String> {
        cached.iter().filter(|m| !wanted.contains_key(&m.key.uid) && self.was_found(folder, m.key.uid)).filter_map(|m| self.id(m.key.uid)).collect()
    }
}

/// How a folder sync goes.
#[derive(Clone, Copy, Debug)]
pub struct SyncOptions {
    /// How many of the newest messages the first sync of a folder fetches.
    pub window: usize,
    /// How many of the newest message sources to keep downloaded.
    pub prefetch: usize,
    /// Sources larger than this are only downloaded when opened.
    pub prefetch_max_bytes: u32,
    /// Folders read on connections of their own, beside the main one (0: one at a time). The
    /// main connection then stays free for what someone is waiting on.
    pub parallel: usize,
    /// The newest `window` listed, nothing more: no state of the folder is asked for to follow
    /// its changes (a public folder opened but not followed, read again each time it's opened).
    pub list_only: bool,
    /// Mail received in the last this many days is kept (0: all of it), as Outlook's "Mail to
    /// keep offline" in Cached Exchange Mode; older mail stays on the server, read there.
    pub since_days: u32,
    /// Every message kept is downloaded whole in the end, a few at a time while nothing else
    /// is asked (`prefetch` of the newest come with the folder's list, the rest after).
    pub full: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions { window: 1000, prefetch: 40, prefetch_max_bytes: 2 << 20, parallel: 0, list_only: false, since_days: 0, full: false }
    }
}

impl SyncOptions {
    /// The oldest a message kept may be (Unix seconds, as of `now`), if the age is limited.
    pub fn since(&self, now: i64) -> Option<i64> {
        (self.since_days > 0).then(|| now.saturating_sub(i64::from(self.since_days).saturating_mul(86_400)))
    }
}

/// What a folder sync changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub new: usize,
    pub changed: usize,
    pub removed: usize,
    pub total: u32,
    pub unread: u32,
    /// The cache was emptied because UIDVALIDITY changed.
    pub reset: bool,
    /// When the server received the newest of the messages that came in (Unix seconds, IMAP's
    /// INTERNALDATE), for the log to say how soon it was told of; the others leave it out.
    pub newest: Option<i64>,
    /// Message sources downloaded ahead (their summaries filled in, their words searchable).
    pub fetched: usize,
    /// What IMAP's `SELECT` said as the sync began: UIDVALIDITY and UIDNEXT (0 when the server
    /// didn't say), the count being `total`. What the Inbox's sync was told, for the look before
    /// IDLE; the others leave them out.
    pub validity: u32,
    pub uid_next: u32,
}

impl SyncReport {
    pub fn touched(&self) -> bool {
        self.new + self.changed + self.removed + self.fetched > 0 || self.reset
    }
}

/// Past this many bytes a source isn't read for what kind of message it is.
pub(super) const MAX_KIND_SOURCE: usize = 8 * 1024 * 1024;

/// Fill in what only the full source tells (preview, attachments, size).
pub fn fill_from_source(m: &mut Summary, raw: &[u8]) {
    let full = mime::summary_from_full(raw, m.key.clone(), m.flags.clone(), m.size, m.date);
    m.preview = full.preview;
    m.has_attachments = full.has_attachments;
    // Entries built from a Graph listing carry no References or List-Id: take them now.
    let threaded = !m.in_reply_to.is_empty() || !m.references.is_empty();
    if !threaded {
        (m.in_reply_to, m.references) = (full.in_reply_to, full.references);
    }
    m.bulk = m.bulk || full.bulk;
    if m.list_id.is_empty() {
        m.list_id = full.list_id;
    }
    // A draft's header as Graph and EWS list it may leave out the message it forwards.
    if !full.forward_of.is_empty() {
        m.forward_of = full.forward_of;
    }
    if m.sensitivity.is_normal() {
        m.sensitivity = full.sensitivity;
    }
    if m.expires == 0 {
        m.expires = full.expires;
    }
    m.importance = if m.importance != 0 { m.importance } else { full.importance };
    // What the source says it is: its own S/MIME word beats the server's class, which can be
    // ambiguous; saying nothing removes nothing. A huge source isn't read for its kind.
    if !full.smime.is_none() {
        m.smime = full.smime;
    }
    m.kind = if raw.len() > MAX_KIND_SOURCE {
        if m.kind == MessageKind::Unknown { MessageKind::Plain } else { m.kind }
    } else {
        m.kind.settled_by_source(mime::message_kind(raw))
    };
    if m.size == 0 {
        m.size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
    }
}

/// A message's source just downloaded, kept: cached, and its summary in its folder's list filled
/// from it and saved. The summary as saved, when the folder has the message (for the window to
/// take, [`quatrelle_model::Event::Filled`], rather than reading the folder again).
pub fn keep_source(store: &Store, key: &MessageKey, raw: &[u8]) -> std::result::Result<Option<Summary>, StoreError> {
    store.write_body(key, raw)?;
    let mut fs = store.load_folder(&key.account, &key.folder)?;
    if fs.validity != key.validity {
        return Ok(None);
    }
    let Some(m) = fs.find_mut(key.uid) else { return Ok(None) };
    fill_from_source(m, raw);
    let filled = m.clone();
    store.save_folder(&key.account, &key.folder, &fs)?;
    Ok(Some(filled))
}

/// A message's list entry from its `Email/get` details.
pub(super) fn email_summary(e: &Value, key: MessageKey) -> Summary {
    let mut header = Vec::new();
    for h in list(Some(e), "headers").iter().take(500) {
        let (Some(name), Some(value)) = (h.get("name").and_then(Value::as_str), h.get("value").and_then(Value::as_str)) else { continue };
        if name.is_empty() || name.contains([':', '\r', '\n']) {
            continue;
        }
        header.extend_from_slice(format!("{name}:{value}\r\n").as_bytes());
    }
    header.extend_from_slice(b"\r\n");
    let size = e.get("size").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let received = e.get("receivedAt").and_then(Value::as_str).and_then(utc_date).unwrap_or(0);
    let mut s = mime::summary_from_header(&header, key, keywords(e.get("keywords")), size, received);
    s.preview = e.get("preview").and_then(Value::as_str).map(mime::preview).unwrap_or_default();
    s.has_attachments = e.get("hasAttachment").and_then(Value::as_bool).unwrap_or(false);
    s
}
