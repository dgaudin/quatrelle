// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: a search's answer, carried on while its index grows.
//!
//! The window asks for a slice of the index a frame. Looking through the whole index after each
//! slice made every frame dearer than the last, quadratic over a big mailbox's scan; the answer
//! is kept with the index instead, and a slice looks only at the messages indexed since. What it
//! found is looked up again where something changed: a folder told of changes, a body that came
//! in, a folder that came back.

use std::collections::VecDeque;
use std::ops::Range;

use super::*;

/// What a search found so far.
#[derive(Default)]
pub(crate) struct Answer {
    /// The query it answers, as the index reads it.
    pub(super) query: Query,
    /// The messages waiting for a reply then, when the query asks about them: they change with
    /// the clock and with mail anywhere else, and the answer starts over when they do.
    pub(super) awaiting: HashSet<MessageKey>,
    /// The messages looked at so far, by number: the index's, then the folder being read's.
    pub(super) checked: u32,
    /// What it found, in the order found.
    pub(super) found: Vec<Found>,
    pub(super) have: Keys,
    /// Folders whose messages found are looked up again: their list changed, or they went.
    pub(super) recheck: HashSet<(String, String)>,
    /// Folders whose messages are all looked at again (a sync changed the folder: one marked
    /// unread may answer `is:unread` now, or it came back to the search). A set: a busy folder
    /// changing a hundred times is looked at once.
    pub(super) dirty: HashSet<(String, String)>,
    /// Messages looked at again, by number: changed here, or a body came in.
    pub(super) again: BTreeSet<u32>,
    /// The messages the index found for the query and not looked at yet: a slice's worth is
    /// looked at a call (a new query over a big index, or a big folder that changed, doesn't
    /// load every folder in one frame). A set: queued twice, a message is looked at once.
    pub(super) todo: BTreeSet<u32>,
    /// Taken from `todo` to be looked at first: the others found in the page of a folder's list
    /// just read (its folder not in memory), looked at while it's here.
    pub(super) next: VecDeque<u32>,
    /// The pages of folders' lists last read for it, kept from one call to the next.
    pages: Pages,
    /// How many were found when the list last showed them.
    pub(super) shown: usize,
    /// Something found went or changed since the list last showed them.
    pub(super) changed: bool,
}

/// A message found.
pub(super) struct Found {
    /// As its folder's list had it when last looked at.
    pub(super) summary: Arc<Summary>,
    /// Where it was in that list (looked at there first).
    pub(super) pos: usize,
    /// Its number in the index.
    pub(super) doc: u32,
}

/// Messages by folder and number: a set of keys without a copy of their folder's name each
/// (a search finding most of a big mailbox kept as many).
#[derive(Default)]
pub(super) struct Keys(HashMap<String, HashMap<String, HashSet<(u32, u32)>>>);

impl Keys {
    fn contains(&self, k: &MessageKey) -> bool {
        self.0.get(&k.account).and_then(|f| f.get(&k.folder)).is_some_and(|s| s.contains(&(k.validity, k.uid)))
    }

    fn insert(&mut self, k: &MessageKey) {
        self.0.entry(k.account.clone()).or_default().entry(k.folder.clone()).or_default().insert((k.validity, k.uid));
    }

    fn remove(&mut self, k: &MessageKey) {
        if let Some(s) = self.0.get_mut(&k.account).and_then(|f| f.get_mut(&k.folder)) {
            s.remove(&(k.validity, k.uid));
        }
    }
}

/// While few are found, the list shows each slice's finds; past this, each time a quarter more
/// are found (showing it sorts all of them: each slice's would grow with what's found).
const SHOW_EACH_UP_TO: usize = 500;

/// Whether a query needs the messages' words: one the summaries answer alone (flags, sizes,
/// categories, waiting for a reply, words of the sender, recipients or subject) reads no message
/// and builds no index of words: the summaries are looked through a slice at a time (a big data
/// file's every message was read for `is:unread`).
pub(super) fn query_words(q: &Query) -> bool {
    !summaries_answer(q)
}

fn summaries_answer(q: &Query) -> bool {
    fn on_summary(t: &quatrelle_model::search::Term) -> bool {
        use quatrelle_model::search::{Field, Term};
        match t {
            Term::Words(f, _) | Term::Phrase(f, _) => matches!(f, Field::From | Field::To | Field::Subject),
            Term::AnyOf(ts) => ts.iter().all(on_summary),
            Term::All(cs) => cs.iter().all(|c| on_summary(&c.term)),
            _ => true,
        }
    }
    q.clauses.iter().all(|c| on_summary(&c.term))
}

/// Messages looked at for one indexed, in a slice: looking at one (found where it was in its
/// list, checked against the query) costs a small part of indexing one.
const LOOKS_PER_MESSAGE_INDEXED: usize = 8;

/// What a message is checked against: the query, and what's waiting for a reply.
struct Looking<'a> {
    query: &'a Query,
    awaiting: &'a HashSet<MessageKey>,
}

/// What a call looks messages up in: each folder in memory's messages by number (made once a
/// call when a message isn't where it was), and the pages of lists read for folders that aren't.
#[derive(Default)]
struct Lists {
    places: HashMap<(String, String), HashMap<u32, usize>>,
    pages: Pages,
    /// The page just read, if one was: its folder and the numbers in it.
    fresh: Option<((String, String), HashSet<u32>)>,
}

/// The latest pages of folders' lists read alone, each by its messages' numbers: the candidates
/// in a page are looked at while it's here (the index's order is the list's, newest first, not
/// the pages', by number), the last one or two kept from a call to the next.
#[derive(Default)]
pub(super) struct Pages(VecDeque<((String, String), HashMap<u32, Arc<Summary>>)>);

/// Pages kept at most (4096 messages each).
const PAGES_KEPT: usize = 2;

impl Pages {
    fn get(&self, k: &(String, String), uid: u32) -> Option<&Arc<Summary>> {
        self.0.iter().rev().filter(|(f, _)| f == k).find_map(|(_, p)| p.get(&uid))
    }

    fn keep(&mut self, k: (String, String), page: HashMap<u32, Arc<Summary>>) {
        while self.0.len() >= PAGES_KEPT {
            self.0.pop_front();
        }
        self.0.push_back((k, page));
    }
}

impl Session {
    /// The query as the index reads it: `category:Work` means the Work category's keyword
    /// (`$label2`), or its name's as Exchange keeps it (`work`); `is:categorized` means one of the
    /// categories.
    pub(crate) fn search_query(&self, q: &str) -> Query {
        let mut query = Query::parse(q);
        use quatrelle_model::search::Term;
        let both = |c: &quatrelle_model::organize::Category| [c.keyword.clone(), quatrelle_model::keyword_for(&c.name)];
        // Inside groups and `OR`s too.
        query.each_term_mut(|t| {
            if let Term::Keyword(k) = t
                && let Some(cat) = self.category(k)
            {
                *t = Term::Categorized(both(cat).to_vec());
            }
            if let Term::Categorized(ks) = t
                && ks.is_empty()
            {
                *ks = self.prefs.categories.iter().flat_map(both).collect();
            }
        });
        // `received:2024` is the year where the user is.
        query.resolve(&self.clock);
        query
    }

    /// The query as the index reads it, and the parts of it a server's finds are checked against
    /// here: [`Self::search_query`] whole, what was surely asked of an IMAP or JMAP server (a word
    /// list as its OR is), and what was asked of an Exchange one (never a list or a group, its
    /// search leaves them out).
    pub(crate) fn server_check(&self, q: &str) -> (Query, Query, Query) {
        let full = self.search_query(q);
        let trusting = |lists: bool| {
            let mut query = full.clone();
            query.clauses.retain(|c| c.negated || !super::asks_field_words(&c.term, lists));
            query
        };
        (full.clone(), trusting(true), trusting(false))
    }

    /// Whether a server's find for the query holds here: the dates, and the parts the server
    /// wasn't surely asked, read in what came with the find (its subject, addresses and preview;
    /// nothing vouches for them, as the index does for what it found). One only its body, not
    /// here, would answer is left out, rather than every find shown.
    pub(crate) fn server_find_holds(full: &Query, recheck: &Query, m: &Summary, awaiting: bool) -> bool {
        full.dates_hold(m) && recheck.matches(&quatrelle_model::search::Doc { summary: m, body: None, names: None, indexed: false, awaiting })
    }

    /// A slice more of the search's index (whatever is left, for a search asked for at once), and
    /// its answer brought up to date. Whether the list should show the answer again now: always
    /// once the index is done; while it's being built, at a pace that keeps a slice's cost flat.
    pub(super) fn search_step(&mut self, q: &str, scope: SearchScope) -> bool {
        let query = self.search_query(q);
        if query.is_empty() {
            self.search_pending = false;
            return true;
        }
        let words = query_words(&query);
        // The other index's answer goes: nothing would look at what it piles up meanwhile.
        if let Some(ix) = if words { self.summary_index.as_mut() } else { self.index.as_mut() } {
            ix.answer = None;
        }
        self.with_index(words, |s| s.step_in(&query, scope))
    }

    /// [`Session::search_step`] in the index the query is answered from.
    fn step_in(&mut self, query: &Query, scope: SearchScope) -> bool {
        let query = query.clone();
        self.ensure_index(scope, query_words(&query));
        self.index_step();
        self.update_answer(&query);
        let done = !self.index.as_ref().is_some_and(SearchIndex::pending);
        self.search_pending = !done;
        let Some(a) = self.index.as_ref().and_then(|ix| ix.answer.as_ref()) else { return true };
        let more = a.found.len().saturating_sub(a.shown);
        done || a.changed || (more > 0 && (a.found.len() <= SHOW_EACH_UP_TO || more >= a.shown / 4))
    }

    /// The search's answer for the list: the index brought up to date first when its scan is
    /// done (what came into the folders since, a slice at most), each message as its folder's
    /// list in memory has it now (marked read since, flagged…).
    pub(crate) fn search_results(&mut self, q: &str, scope: SearchScope) -> Vec<Arc<Summary>> {
        let query = self.search_query(q);
        if query.is_empty() {
            self.search_pending = false;
            return Vec::new();
        }
        let words = query_words(&query);
        self.with_index(words, |s| s.results_in(&query, scope))
    }

    /// [`Session::search_results`] from the index the query is answered from.
    fn results_in(&mut self, query: &Query, scope: SearchScope) -> Vec<Arc<Summary>> {
        let query = query.clone();
        self.ensure_index(scope, query_words(&query));
        if self.index.as_ref().is_some_and(|ix| ix.done && !ix.stale.is_empty()) {
            self.search_pace.again();
            self.index_step();
        }
        self.update_answer(&query);
        self.search_pending = self.index.as_ref().is_some_and(SearchIndex::pending);
        let Some(mut ix) = self.index.take() else { return Vec::new() };
        let Some(mut answer) = ix.answer.take() else {
            self.index = Some(ix);
            return Vec::new();
        };
        // Each one as its list in memory has it; a folder whose list moved is looked up again.
        let mut redo = Vec::new();
        let mut moved: HashSet<(String, String)> = HashSet::new();
        let mut list: Option<(&str, &str, Option<&FolderState<Arc<Summary>>>)> = None;
        for (i, f) in answer.found.iter().enumerate() {
            let key = &f.summary.key;
            if !list.is_some_and(|(a, fo, _)| a == key.account && fo == key.folder) {
                let st = self.cache.get(&(key.account.clone(), key.folder.clone()));
                list = Some((key.account.as_str(), key.folder.as_str(), st));
            }
            let Some((_, _, Some(st))) = list else { continue };
            match st.messages.get(f.pos) {
                Some(m) if m.key == *key => {
                    if !Arc::ptr_eq(m, &f.summary) {
                        redo.push((i, m.clone()));
                    }
                }
                _ => {
                    moved.insert((key.account.clone(), key.folder.clone()));
                }
            }
        }
        if !redo.is_empty() || !moved.is_empty() {
            let awaiting = answer.awaiting.clone();
            let looking = Looking { query: &query, awaiting: &awaiting };
            let mut drop = HashSet::new();
            for (i, m) in redo {
                let Some(f) = answer.found.get_mut(i) else { continue };
                let has_body = ix.doc(f.doc).is_some_and(|(_, b)| b);
                f.summary = m;
                if !self.answers(&looking, &f.summary, has_body) {
                    drop.insert(i);
                }
            }
            if !drop.is_empty() {
                let mut i = 0;
                answer.found.retain(|f| {
                    i += 1;
                    let keep = !drop.contains(&(i - 1));
                    if !keep {
                        answer.have.remove(&f.summary.key);
                    }
                    keep
                });
            }
            self.recheck_found(&mut ix, &mut answer, &looking, moved);
        }
        let out = answer.found.iter().map(|f| f.summary.clone()).collect();
        answer.shown = answer.found.len();
        answer.changed = false;
        ix.answer = Some(answer);
        self.index = Some(ix);
        out
    }

    /// Bring the answer up to date: what it found in folders that changed is looked up again;
    /// the messages to look at again (a folder that changed, a body that came in, a folder back)
    /// and those indexed since it last looked queue up as the index finds them; a slice's worth
    /// of the queue is looked at. A new query starts a new answer, and so does a change in what is
    /// waiting for a reply when it asks about that.
    fn update_answer(&mut self, query: &Query) {
        let awaiting = self.awaiting_for(query);
        let Some(mut ix) = self.index.take() else { return };
        let mut answer = match ix.answer.take() {
            Some(a) if a.query == *query && a.awaiting == awaiting => a,
            _ => Answer { query: query.clone(), awaiting: awaiting.clone(), changed: true, ..Default::default() },
        };
        let total = ix.total();
        if answer.recheck.is_empty()
            && answer.dirty.is_empty()
            && answer.again.is_empty()
            && answer.todo.is_empty()
            && answer.next.is_empty()
            && answer.checked >= total
        {
            ix.answer = Some(answer);
            self.index = Some(ix);
            return;
        }
        let looking = Looking { query, awaiting: &awaiting };
        let folders = std::mem::take(&mut answer.recheck);
        self.recheck_found(&mut ix, &mut answer, &looking, folders);
        // Finding the candidates costs their words, not their messages: they queue up whole (once
        // each), and the messages are looked at a slice's worth a call.
        for k in std::mem::take(&mut answer.dirty) {
            for r in ix.docs_of(&k) {
                answer.todo.extend(ix.candidates_in(query, r));
            }
        }
        // Single messages, in runs of numbers (an operation on a whole folder's selection).
        let mut run: Option<Range<u32>> = None;
        for d in std::mem::take(&mut answer.again).into_iter().map(Some).chain([None]) {
            match (&mut run, d) {
                (Some(r), Some(d)) if r.end == d => r.end = d.saturating_add(1),
                _ => {
                    if let Some(r) = run.take() {
                        answer.todo.extend(ix.candidates_in(query, r));
                    }
                    run = d.map(|d| d..d.saturating_add(1));
                }
            }
        }
        if answer.checked < total {
            answer.todo.extend(ix.candidates_in(query, answer.checked..total));
            answer.checked = total;
        }
        // A slice's worth, a message begun only while the call's time allows one more (at least
        // one a call: what's found shows while the index is read).
        let room = self.search_pace.units.max(1).saturating_mul(LOOKS_PER_MESSAGE_INDEXED);
        let mut looked = 0;
        let mut lists = Lists { pages: std::mem::take(&mut answer.pages), ..Lists::default() };
        while looked < room
            && (looked == 0 || self.search_pace.look_more())
            && let Some(d) = answer.next.pop_front().or_else(|| answer.todo.pop_first())
        {
            // Found already or gone from the search: nothing to look at (and nothing counted).
            let Some((key, has_body)) = ix.doc(d) else { continue };
            if answer.have.contains(key) || ix.is_gone(key) {
                continue;
            }
            looked += 1;
            let key = key.clone();
            let got = self.look_up(&mut lists, &key, ix.hint(d, &key));
            // A page read: the others the index found in it are looked at next, while it's here.
            if let Some((k, uids)) = lists.fresh.take() {
                for r in ix.docs_of(&k) {
                    let here: Vec<u32> = answer.todo.range(r).copied().filter(|&o| ix.doc(o).is_some_and(|(m, _)| uids.contains(&m.uid))).collect();
                    for o in here {
                        answer.todo.remove(&o);
                        answer.next.push_back(o);
                    }
                }
            }
            let Some((m, pos)) = got else { continue };
            if self.answers(&looking, &m, has_body) {
                answer.have.insert(&key);
                answer.found.push(Found { summary: m, pos, doc: d });
            }
        }
        answer.pages = lists.pages;
        ix.answer = Some(answer);
        self.index = Some(ix);
    }

    /// The messages found in these folders, looked up again in their lists: gone from there (or
    /// their folder gone from the search), they go; changed, they're checked again.
    fn recheck_found(&mut self, ix: &mut SearchIndex, answer: &mut Answer, looking: &Looking<'_>, folders: HashSet<(String, String)>) {
        if folders.is_empty() {
            return;
        }
        let mut lists = Lists { pages: std::mem::take(&mut answer.pages), ..Lists::default() };
        let mut kept = Vec::with_capacity(answer.found.len());
        for mut f in std::mem::take(&mut answer.found) {
            let key = f.summary.key.clone();
            if !folders.iter().any(|(a, fo)| *a == key.account && *fo == key.folder) {
                kept.push(f);
                continue;
            }
            let gone = ix.is_gone(&key);
            let now = if gone { None } else { self.look_up(&mut lists, &key, f.pos) };
            match now {
                Some((m, _)) if Arc::ptr_eq(&m, &f.summary) => kept.push(f),
                Some((m, pos)) => {
                    let has_body = ix.doc(f.doc).is_some_and(|(_, b)| b);
                    answer.changed = true;
                    if self.answers(looking, &m, has_body) {
                        f.summary = m;
                        f.pos = pos;
                        kept.push(f);
                    } else {
                        answer.have.remove(&key);
                    }
                }
                None => {
                    answer.changed = true;
                    answer.have.remove(&key);
                }
            }
        }
        answer.found = kept;
        answer.pages = lists.pages;
    }

    /// Whether a message the index found for the query's words answers it, its body read again
    /// only when the index can't settle it.
    fn answers(&mut self, looking: &Looking<'_>, m: &Summary, has_body: bool) -> bool {
        let body = if has_body && looking.query.needs_body() { self.words_of(&m.key) } else { None };
        looking.query.matches(&Doc {
            summary: m,
            body: body.as_deref(),
            names: body.as_ref().map(BodyWords::names),
            indexed: true,
            awaiting: looking.awaiting.contains(&m.key),
        })
    }

    /// A message as its folder's list has it now, and where: looked at where it was first, else
    /// found by number (the folder's numbers made once a call). A folder whose list isn't in
    /// memory isn't read whole for it: the page of the list the message is in is read (kept for
    /// the rest of the call, the next candidates are mostly in it), as a mark reads only its
    /// message's page. A search of everything in a mailbox bigger than the lists kept in memory
    /// read most folders' lists again at every search, each pushing out another.
    fn look_up(&mut self, lists: &mut Lists, key: &MessageKey, hint: usize) -> Option<(Arc<Summary>, usize)> {
        let k = (key.account.clone(), key.folder.clone());
        // (A local account's marks being written elsewhere are in its list read whole.)
        let local = self.account(&key.account).is_none_or(AccountState::is_local);
        if !local
            && !self.cache.contains_key(&k)
            && let Some(store) = self.store.clone()
        {
            if let Some(m) = lists.pages.get(&k, key.uid) {
                return Some((m.clone(), hint)).filter(|(m, _)| m.key == *key);
            }
            match store.load_page_of(&key.account, &key.folder, key.uid) {
                Ok(page) => {
                    self.note_page_read(page.len());
                    let page: HashMap<u32, Arc<Summary>> = page.into_iter().map(|m| (m.key.uid, Arc::new(m))).collect();
                    let got = page.get(&key.uid).filter(|m| m.key == *key).map(|m| (m.clone(), hint));
                    lists.fresh = Some((k.clone(), page.keys().copied().collect()));
                    lists.pages.keep(k, page);
                    return got;
                }
                Err(e) => {
                    log::warn!("a page of a folder's list couldn't be read: {e}");
                    return None;
                }
            }
        }
        let st = self.scan_state(&key.account, &key.folder);
        if let Some(m) = st.messages.get(hint).filter(|m| m.key == *key) {
            return Some((m.clone(), hint));
        }
        let at =
            lists.places.entry(k).or_insert_with(|| st.messages.iter().enumerate().map(|(i, m)| (m.key.uid, i)).collect()).get(&key.uid).copied()?;
        st.messages.get(at).filter(|m| m.key == *key).map(|m| (m.clone(), at))
    }

    /// How many messages the search's answer has queued to look at (again or for the first
    /// time), for the tests of what a cleared search keeps.
    #[cfg(test)]
    pub(crate) fn search_queue_len(&self) -> usize {
        let Some(a) = self.index.as_ref().and_then(|ix| ix.answer.as_ref()) else { return 0 };
        let ix = self.index.as_ref().map_or(0, |ix| a.dirty.iter().flat_map(|k| ix.docs_of(k)).map(|r| r.len()).sum::<usize>());
        ix + a.again.len() + a.todo.len() + a.next.len()
    }

    /// `f` run with the index a query is answered from as `self.index`: the words' (`words`), or
    /// the summaries' (swapped in for the call, and back).
    fn with_index<R>(&mut self, words: bool, f: impl FnOnce(&mut Session) -> R) -> R {
        if words {
            return f(self);
        }
        std::mem::swap(&mut self.index, &mut self.summary_index);
        let out = f(self);
        std::mem::swap(&mut self.index, &mut self.summary_index);
        out
    }

    /// The messages waiting for a reply, when the query asks about them.
    fn awaiting_for(&mut self, query: &Query) -> HashSet<MessageKey> {
        if query.clauses.iter().any(|c| asks_awaiting(&c.term)) { self.awaiting_now() } else { HashSet::new() }
    }
}
