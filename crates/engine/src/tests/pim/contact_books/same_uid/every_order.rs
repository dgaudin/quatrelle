// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: every order in which a person's gestures, the syncs that leave and their answers
//! can come, over a server kept here. A sync works from what was saved as it left, with
//! what the worker remembers of the ones before ([`SentCards`]); its answer comes later, after more
//! gestures, after the next sync has left. Whatever the order: no contact still here waits to be
//! deleted, none goes or comes without the person, no change of theirs is lost, and once all is
//! quiet the server has exactly what they have here.

use std::collections::{BTreeMap, VecDeque};

use quatrelle_model::pim::{Pim, SentCards};

use super::*;

/// The address books of the account, by the letter they go by here.
const BOOKS: [&str; 3] = ["a", "b", "c"];
/// One kept on this computer alone.
const HERE: &str = "local:here";

/// An account's contacts on its server, by their item.
#[derive(Clone, Default)]
struct Server {
    /// Exchange or Microsoft 365: an item has an address of its own (`contact:…`), its contact's uid
    /// once read, and another one once moved. Else CardDAV: its address book's and its uid's, a
    /// contact moved being made in the new book, and deleted from the first by the next sync.
    exchange: bool,
    cards: BTreeMap<String, StoredCard>,
    versions: u32,
}

impl Server {
    /// `c` stored at `href`, under a new version.
    fn store(&mut self, href: String, c: &StoredCard) -> StoredCard {
        self.versions += 1;
        let now = StoredCard { href: href.clone(), etag: format!("v{}", self.versions), dirty: false, ..c.clone() };
        self.cards.insert(href, now.clone());
        now
    }

    /// A sync, as `net` does one: the deletions, then what changed here, then every address book
    /// read.
    fn sync(&mut self, pim: &Pim) -> DavSync {
        let books = pim.books.iter().filter(|b| !is_local_book(&b.id)).cloned().collect();
        let mut out = DavSync { carddav_home: Some(HOMES[0].into()), books: Some(books), ..Default::default() };
        for t in &pim.deleted {
            // (CardDAV: another version than the one named, that says something else, stays.)
            let changed = |c: &StoredCard| c.etag != t.etag && Some(quatrelle_model::pim::books::card_print(&c.card)) != t.card;
            if self.exchange || !self.cards.get(&t.href).is_some_and(changed) {
                self.cards.remove(&t.href);
            }
            out.deleted.push(t.href.clone());
        }
        for c in pim.cards.iter().filter(|c| c.dirty && !is_local_book(&c.book)) {
            let moved = !c.href.is_empty() && pim.card_bases.get(&c.href).is_some_and(|b| b.book != c.book);
            if self.exchange { self.push_item(c, moved, &mut out) } else { self.push_card(c, moved, &mut out) }
        }
        out.synced_books = BOOKS.map(|n| book(0, n)).to_vec();
        out.cards = self.listed();
        out
    }

    fn push_card(&mut self, c: &StoredCard, moved: bool, out: &mut DavSync) {
        let anew = c.href.is_empty() || moved;
        let url = if anew { format!("{}{}.vcf", c.book, c.card.uid) } else { c.href.clone() };
        match self.cards.get(&url).filter(|_| !anew) {
            // Changed there since it was read, or gone from there: the server's stays.
            Some(there) if there.etag != c.etag => out.cards_set_aside.push((c.book.clone(), c.card.uid.clone())),
            None if !anew => out.gone_cards.push(c.href.clone()),
            // (There already, made anew: the answer to an earlier store lost, stored over.)
            _ => out.card_stored(c, self.store(url, c)),
        }
    }

    fn push_item(&mut self, c: &StoredCard, moved: bool, out: &mut DavSync) {
        let there = self.cards.contains_key(&c.href);
        // Moved, or made (again when it's gone): under another address.
        let href = if there && !moved { c.href.clone() } else { format!("contact:C{}", self.versions + 1) };
        if there {
            self.cards.remove(&c.href);
        }
        out.card_stored(c, self.store(href, c));
    }

    fn listed(&self) -> Vec<StoredCard> {
        let mut all: Vec<StoredCard> = self.cards.values().cloned().collect();
        for c in all.iter_mut().filter(|_| self.exchange) {
            c.card.uid = c.href.clone();
        }
        all
    }
}

/// Everything there is at a moment: what's here, what's there, what's on its way, and what the
/// person expects to have (each contact by its name: its book, its note).
#[derive(Clone)]
struct World {
    pim: Pim,
    server: Server,
    sent: SentCards,
    waiting: VecDeque<DavSync>,
    /// The last answer taken in.
    last: Option<DavSync>,
    want: BTreeMap<&'static str, (String, String)>,
    notes: u32,
    path: Vec<String>,
}

/// How many of each may still happen.
#[derive(Clone, Copy)]
struct Left {
    gestures: u8,
    syncs: u8,
    /// Answers taken in once more, as soon as they were.
    twice: u8,
    /// Answers taken in before the one that came first.
    ahead: u8,
}

struct Walk {
    s: Session,
    id: String,
    /// The account's, with no contact.
    empty: Pim,
    /// Whether answers come as they do, each once and in order: what's here is then always what the
    /// person expects. (One come late shows what was there before.)
    in_order: bool,
    /// Whether each contact has the last change made to it, wherever it is.
    changes: bool,
    seen: usize,
    /// What went wrong: from which contacts, by which steps, and what.
    wrong: Vec<(Vec<StoredCard>, Vec<String>, String)>,
    from: Vec<StoredCard>,
    exchange: bool,
}

const ONE: &str = "Ana one";
const TWIN: &str = "Ana twin";

impl Walk {
    fn new(name: &str) -> Walk {
        let (s, [id, _]) = twins(name);
        // (Nothing written at each step: there are thousands.)
        let mut s = s;
        if let Some(store) = s.store.take() {
            let _ = std::fs::remove_dir_all(store.root());
        }
        let empty = Pim { cards: Vec::new(), ..s.pim[&id].clone() };
        Walk { s, id, empty, in_order: true, changes: true, seen: 0, wrong: Vec::new(), from: Vec::new(), exchange: false }
    }

    /// What's here as `cards`, all of it on the server but those with no item.
    fn world(&mut self, cards: Vec<StoredCard>) -> World {
        self.from.clone_from(&cards);
        let mut pim = self.empty.clone();
        let ids = BOOKS.map(|n| book(0, n)).into_iter().chain([HERE.to_string()]);
        pim.books = ids.map(|id| BookInfo { name: id.clone(), id, ..Default::default() }).collect();
        let mut server = Server { exchange: self.exchange, ..Default::default() };
        let mut want = BTreeMap::new();
        pim.cards = cards;
        for c in &mut pim.cards {
            if !c.href.is_empty() {
                *c = server.store(c.href.clone(), c);
            }
            want.insert(if c.card.name == ONE { ONE } else { TWIN }, (c.book.clone(), c.card.note.clone()));
        }
        World { pim, server, sent: SentCards::default(), waiting: VecDeque::new(), last: None, want, notes: 0, path: Vec::new() }
    }

    /// `w`'s contacts put in the session, `f` done there, and taken back.
    fn with(&mut self, w: &mut World, f: impl FnOnce(&mut Session, &str)) {
        *self.s.pim_mut(&self.id) = w.pim.clone();
        f(&mut self.s, &self.id);
        w.pim = self.s.pim[&self.id].clone();
        self.s.take_jobs();
        self.s.notices.clear();
    }

    /// What's true at every moment.
    fn check(&mut self, w: &World) {
        self.seen += 1;
        let going = |href: &str| !href.is_empty() && w.pim.deleted.iter().any(|t| t.href == href);
        if let Some(c) = w.pim.cards.iter().find(|c| going(&c.href)) {
            self.found(w, format!("{} waits to be deleted", c.card.name));
        }
        if self.in_order {
            self.as_wanted(w);
        }
    }

    /// Whether what there is isn't what's wanted: nothing else, or, answers coming as they don't,
    /// each contact somewhere, with the last change made to it (`changes`).
    fn wrong_from<T: PartialEq>(&self, there: &[(T, T, T)], want: &[(T, T, T)]) -> bool {
        let has = |(name, _, note): &(T, T, T)| there.iter().any(|t| t.0 == *name && (!self.changes || t.2 == *note));
        if self.in_order { there != want } else { !want.iter().all(has) }
    }

    /// What's here is what the person expects.
    fn as_wanted(&mut self, w: &World) {
        let mut here: Vec<(&str, &str, &str)> = w.pim.cards.iter().map(|c| (c.card.name.as_str(), c.book.as_str(), c.card.note.as_str())).collect();
        here.sort_unstable();
        let want: Vec<(&str, &str, &str)> = w.want.iter().map(|(name, (book, note))| (*name, book.as_str(), note.as_str())).collect();
        if self.wrong_from(&here, &want) {
            self.found(w, format!("here {here:?}, wanted {want:?}"));
        }
    }

    /// The gestures there are for `name` now, each with what the person expects after.
    fn gestures(&mut self, w: &World, name: &'static str) -> Vec<World> {
        let Some((at, _)) = w.want.get(name).cloned() else { return Vec::new() };
        // (Not shown for now, an answer come late having taken it back: nothing to do with it.)
        if !self.in_order && !w.pim.cards.iter().any(|c| c.card.name == name) {
            return Vec::new();
        }
        let who = |s: &Session, id: &str| {
            s.pim[id].cards.iter().find(|c| c.card.name == name).map(|c| crate::session::pim::card_ref(id, &c.book, &c.card.uid))
        };
        let in_order = self.in_order;
        let mut out = Vec::new();
        let mut next = |what: String, change: &dyn Fn(&mut World), f: &dyn Fn(&mut Session, &str)| {
            let mut n = w.clone();
            n.path.push(format!("{name} {what}"));
            change(&mut n);
            self.with(&mut n, f);
            out.push(n);
        };
        let note = format!("n{}", w.notes + 1);
        next(
            "changed".into(),
            &|n| {
                n.notes += 1;
                n.want.insert(name, (at.clone(), note.clone()));
            },
            &|s, id| {
                let who = who(s, id).unwrap_or_default();
                let _ = s.update_card(&who, |c| c.note.clone_from(&note));
            },
        );
        next("deleted".into(), &|n| drop(n.want.remove(name)), &|s, id| {
            let who = who(s, id).unwrap_or_default();
            let _ = s.delete_card(&who);
        });
        for to in BOOKS.map(|n| book(0, n)).into_iter().chain([HERE.to_string()]).filter(|to| *to != at) {
            let note = w.want[name].1.clone();
            let short = to.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
            next(format!("to {short}"), &|n| drop(n.want.insert(name, (to.clone(), note.clone()))), &|s, id| {
                let who = who(s, id).unwrap_or_default();
                let moved = s.move_contact(&who, None, &to);
                // (There already, an answer come late having moved it back.)
                assert!(moved.is_ok() || !in_order, "{:?}", moved.err());
            });
        }
        out
    }

    fn leaves(&mut self, w: &mut World) {
        w.path.push("a sync leaves".into());
        let mut saved = w.pim.clone();
        w.sent.carry(&mut saved);
        let answer = w.server.sync(&saved);
        w.sent.record(&answer);
        w.waiting.push_back(answer);
    }

    fn answered(&mut self, w: &mut World) {
        let answer = w.waiting.pop_front();
        self.taken_in(w, "answer", answer);
    }

    /// The last answer once more.
    fn again(&mut self, w: &mut World) {
        let answer = w.last.clone();
        self.taken_in(w, "the same answer", answer);
    }

    /// The last sync's answer before those of the ones that left first.
    fn ahead(&mut self, w: &mut World) {
        let answer = w.waiting.pop_back();
        self.taken_in(w, "the last sync's answer first", answer);
    }

    fn taken_in(&mut self, w: &mut World, step: &str, answer: Option<DavSync>) {
        let Some(answer) = answer else { return };
        w.path.push(step.into());
        self.with(w, |s, id| s.apply_dav(id, &answer));
        w.last = Some(answer);
        self.check(w);
    }

    fn walk(&mut self, w: &World, left: Left) {
        // Enough said to look into.
        if self.wrong.len() > 40 {
            return;
        }
        if left.gestures > 0 {
            for name in [ONE, TWIN] {
                for next in self.gestures(w, name) {
                    self.check(&next);
                    self.walk(&next, Left { gestures: left.gestures - 1, ..left });
                }
            }
        }
        if left.syncs > 0 {
            let mut next = w.clone();
            self.leaves(&mut next);
            self.walk(&next, Left { syncs: left.syncs - 1, ..left });
        }
        if !w.waiting.is_empty() {
            let mut next = w.clone();
            self.answered(&mut next);
            self.walk(&next, left);
        }
        if left.twice > 0 && w.path.last().is_some_and(|step| step == "answer") {
            let mut next = w.clone();
            self.again(&mut next);
            self.walk(&next, Left { twice: left.twice - 1, ..left });
        }
        if left.ahead > 0 && w.waiting.len() > 1 {
            let mut next = w.clone();
            self.ahead(&mut next);
            self.walk(&next, Left { ahead: left.ahead - 1, ..left });
        }
        if left.gestures == 0 && left.syncs == 0 && w.waiting.is_empty() {
            self.quiet(w.clone());
        }
    }

    /// Syncs until nothing is left to send: the server has then what's here, and no more.
    fn quiet(&mut self, mut w: World) {
        for _ in 0..4 {
            self.leaves(&mut w);
            self.answered(&mut w);
        }
        self.as_wanted(&w);
        let left = w.pim.cards.iter().any(|c| c.dirty && !is_local_book(&c.book)) || !w.pim.deleted.is_empty();
        if self.in_order && left {
            self.found(&w, "still something to send".into());
        }
        let mut there: Vec<(String, String, String)> = w.server.listed().into_iter().map(|c| (c.card.name, c.book, c.card.note)).collect();
        there.sort_unstable();
        let want: Vec<(String, String, String)> = w
            .want
            .iter()
            .filter(|(_, (book, _))| !is_local_book(book))
            .map(|(name, (book, note))| (name.to_string(), book.clone(), note.clone()))
            .collect();
        if self.wrong_from(&there, &want) {
            self.found(&w, format!("on the server {there:?}, wanted {want:?}"));
        }
    }

    fn found(&mut self, w: &World, what: String) {
        self.wrong.push((self.from.clone(), w.path.clone(), what));
    }

    /// Nothing went wrong; else the shortest way there, step by step.
    fn done(mut self) {
        assert!(self.seen > 10_000, "{} moments seen: too few to say anything", self.seen);
        let Some((from, path, what)) = self.wrong.iter().min_by_key(|(_, path, _)| path.len()).cloned() else { return };
        let mut said = format!("{} moments seen, {} wrong at least, the shortest: {what}", self.seen, self.wrong.len());
        let short = |text: &str| text.replace(HOMES[0], "");
        let mut w = self.world(from);
        for step in [String::new()].into_iter().chain(path) {
            match step.as_str() {
                "" => {}
                "a sync leaves" => self.leaves(&mut w),
                "answer" => self.answered(&mut w),
                "the same answer" => self.again(&mut w),
                "the last sync's answer first" => self.ahead(&mut w),
                step => {
                    let (one, twin) = (self.gestures(&w, ONE), self.gestures(&w, TWIN));
                    w = one.into_iter().chain(twin).find(|n| n.path.last().is_some_and(|p| p == step)).unwrap();
                }
            }
            let cards =
                w.pim.cards.iter().map(|c| format!("{} in {} [{} {}]{}", c.card.name, c.book, c.href, c.etag, if c.dirty { " to send" } else { "" }));
            let going = w.pim.deleted.iter().map(|t| format!("{} {}", t.href, t.etag));
            let there = w.server.cards.values().map(|c| format!("{} {} {} in {}", c.href, c.etag, c.card.name, c.book));
            let all = [cards.collect::<Vec<_>>(), going.collect(), there.collect()].map(|l| short(&l.join("; ")));
            said.push_str(&format!("\n  {step}: here {} | to delete {} | held {} | there {}", all[0], all[1], w.pim.held.len(), all[2]));
        }
        panic!("{}", said);
    }
}

/// Ana, in the book `n`: on the server, or new (`href` empty).
fn ana(name: &str, n: &str, new: bool) -> StoredCard {
    let c = stored(0, n, UID, name);
    if new { StoredCard { href: String::new(), etag: String::new(), dirty: true, ..c } } else { c }
}

/// A contact moved, two syncs leaving before the answer of the first is taken in: made in its new
/// book once, and said twice. It stays, sent, and only what it left behind goes.
#[test]
fn a_move_answered_twice_deletes_what_it_left_alone() {
    let (mut s, id) = super::sync::both_books("order-twice");
    s.pim_mut(&id).cards.retain(|c| c.book == book(0, "a"));
    let who = named(&mut s, "Ana of the contacts");
    s.run("contact.move", &json!({"ref": who, "book": book(0, "b")})).unwrap();
    let was = s.pim[&id].cards[0].clone();
    let made = StoredCard { href: format!("{}{UID}.vcf", book(0, "b")), etag: "e2".into(), dirty: false, ..was.clone() };
    for etag in ["e2", "e3"] {
        let mut answer = DavSync::default();
        answer.card_stored(&was, StoredCard { etag: etag.into(), ..made.clone() });
        s.apply_dav(&id, &answer);
        assert_eq!(s.pim[&id].deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [was.href.as_str()], "{etag}");
        assert_eq!(cards(&s, &id), [StoredCard { etag: etag.into(), ..made.clone() }], "{etag}");
    }
    done(s);
}

/// One contact, on the server or new.
#[test]
fn every_order_of_three_gestures_and_two_syncs() {
    let mut walk = Walk::new("order-one");
    for new in [false, true] {
        let w = walk.world(vec![ana(ONE, "a", new)]);
        walk.walk(&w, Left { gestures: 3, syncs: 2, twice: 0, ahead: 0 });
    }
    walk.done();
}

/// Two under one uid, each in its book, either of them new.
#[test]
fn every_order_with_another_of_the_same_uid() {
    let mut walk = Walk::new("order-twin");
    for (one, twin) in [(false, false), (true, false), (false, true), (true, true)] {
        let w = walk.world(vec![ana(ONE, "a", one), ana(TWIN, "b", twin)]);
        walk.walk(&w, Left { gestures: 2, syncs: 2, twice: 0, ahead: 0 });
    }
    walk.done();
}

/// On Exchange, one contact or two: those new have one uid, in two address books.
#[test]
fn every_order_on_exchange() {
    let mut walk = Walk::new("order-exchange");
    walk.exchange = true;
    let item = |name: &str, n: &str, new: bool| {
        let mut c = ana(name, n, new);
        if !new {
            c.href = format!("contact:{}", if name == ONE { "one" } else { "twin" });
            c.card.uid.clone_from(&c.href);
        }
        c
    };
    for one in [false, true] {
        let w = walk.world(vec![item(ONE, "a", one)]);
        walk.walk(&w, Left { gestures: 3, syncs: 2, twice: 0, ahead: 0 });
        for twin in [false, true] {
            let w = walk.world(vec![item(ONE, "a", one), item(TWIN, "b", twin)]);
            walk.walk(&w, Left { gestures: 2, syncs: 2, twice: 0, ahead: 0 });
        }
    }
    walk.done();
}

/// An answer taken in twice in a row. (The worker says each once and in the order the syncs left,
/// one thread and one channel for an account's contacts: this and the next are to be safe, not what
/// happens.) Nothing here waits to be deleted either, and no contact nor change of theirs is lost
/// once the syncs are quiet, here nor on the server.
#[test]
fn every_order_with_an_answer_twice() {
    let mut walk = Walk::new("order-twice-said");
    walk.in_order = false;
    for new in [false, true] {
        let w = walk.world(vec![ana(ONE, "a", new)]);
        walk.walk(&w, Left { gestures: 2, syncs: 2, twice: 1, ahead: 0 });
        let w = walk.world(vec![ana(ONE, "a", new), ana(TWIN, "b", !new)]);
        walk.walk(&w, Left { gestures: 2, syncs: 1, twice: 1, ahead: 0 });
    }
    walk.done();
}

/// The second sync's answer before the first's: nothing here waits to be deleted, and no contact is
/// lost, here nor on the server. (A change can be, the first answer showing a contact as it was
/// before the change the second said was stored; and so can one of two of the same uid moved, both,
/// to the same book meanwhile: not walked.)
#[test]
fn every_order_with_an_answer_come_late() {
    let mut walk = Walk::new("order-late");
    (walk.in_order, walk.changes) = (false, false);
    for new in [false, true] {
        let w = walk.world(vec![ana(ONE, "a", new)]);
        walk.walk(&w, Left { gestures: 2, syncs: 2, twice: 0, ahead: 1 });
        let w = walk.world(vec![ana(ONE, "a", new), ana(TWIN, "b", !new)]);
        walk.walk(&w, Left { gestures: 1, syncs: 2, twice: 0, ahead: 1 });
    }
    walk.done();
}
