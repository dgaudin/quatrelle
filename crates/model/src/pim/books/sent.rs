// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The contacts an account's syncs put on the server, each with its item there, until what's
//! saved shows it: the window takes a sync's answer in a moment after it's given, and the next sync
//! can leave before, from what was saved. A contact still new there was made a second time, one
//! moved was moved again, and one changed was refused for its older version. What the sync before
//! did is put back on what was saved instead; a deletion waiting there is of the version stored.

use std::collections::{HashMap, HashSet, VecDeque};

use super::super::{DavSync, HeldDeletion, HeldKind, Pim};
use super::*;
use crate::vcard;

/// The most contacts remembered (the oldest go first).
const SENT_MAX: usize = 500;
/// The most items remembered of one before the one it has.
const FROM_MAX: usize = 16;

/// What a card says, as a number that stays from a run to the next (FNV-1a, 64 bits, of the card
/// as it's written once read back): the same card gives the same one, read or sent. Nothing rests
/// on it but whether a contact changed: a server that has two cards give one deceives about its own.
pub fn card_print(card: &Card) -> u64 {
    let text = vcard::write(card);
    let text = vcard::parse(&text).first().map_or(text, vcard::write);
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A contact a sync put on the server.
#[derive(Clone, Debug)]
struct Sent {
    /// The items it had before, the latest first (empty: none, a new one): moved again by the next
    /// sync, what was saved can still have the first.
    from: Vec<String>,
    /// Whether it was made in the place of one just deleted, at the same address (CardDAV).
    in_place: bool,
    /// As it was stored.
    now: StoredCard,
}

/// The contacts an account's syncs put on the server, until what's saved shows them.
#[derive(Clone, Debug, Default)]
pub struct SentCards {
    cards: VecDeque<Sent>,
}

impl SentCards {
    /// What a sync put on the server, each in place of what an earlier sync put there; and what it
    /// read of those put there before.
    pub fn record(&mut self, sync: &DavSync) {
        // (A sync deletes before it stores: what it deleted isn't what it stored there since.)
        self.cards.retain(|e| !sync.deleted.contains(&e.now.href));
        for x in sync.pushed_cards.iter().filter(|x| !x.href.is_empty()) {
            let was = sync.cards_from.get(&x.href).unwrap_or(&x.href);
            let mut from = vec![was.clone()];
            let mut in_place = sync.deleted.contains(&x.href);
            if let Some(before) = self.cards.iter().find(|e| e.now.href == *was) {
                in_place |= before.in_place && *was == x.href;
                from.extend(before.from.iter().filter(|f| *f != was).take(FROM_MAX).cloned());
            }
            // (By its uid in its address book: another book can have a contact of the same one.)
            let same = |e: &StoredCard| e.card.uid == x.card.uid && e.book == x.book;
            self.cards.retain(|e| !same(&e.now) && e.now.href != x.href && e.now.href != *was);
            self.cards.push_back(Sent { from, in_place, now: x.clone() });
            if self.cards.len() > SENT_MAX {
                self.cards.pop_front();
            }
        }
        if self.cards.is_empty() {
            return;
        }
        // No longer where it was: nothing to know of it.
        let read: HashMap<&str, &StoredCard> = sync.cards.iter().map(|c| (c.href.as_str(), c)).collect();
        let kept: HashSet<&str> = sync.kept.iter().map(String::as_str).collect();
        self.cards.retain_mut(|e| {
            let (href, theirs) = (e.now.href.as_str(), e.now.href.starts_with("contact:"));
            match read.get(href) {
                // Read since under another version: of the same card, it's that one's (a server that
                // says none as it stores, or another); changed there by someone else, nothing more
                // is known of it. (Exchange has its item all the same, and names it otherwise.)
                Some(there) if there.etag != e.now.etag => {
                    e.now.etag.clone_from(&there.etag);
                    theirs || card_print(&there.card) == card_print(&e.now.card)
                }
                Some(_) => true,
                None => theirs || kept.contains(href) || !sync.synced_books.contains(&e.now.book),
            }
        });
    }

    /// What was saved, with what the syncs made since and the window hasn't taken in yet. How many
    /// contacts were given what became of them.
    pub fn carry(&mut self, pim: &mut Pim) -> usize {
        let mut carried = 0usize;
        let mut lost: Vec<String> = Vec::new();
        self.cards.retain(|e| {
            let given = give_stored(e, pim, false);
            carried = carried.saturating_add(given.unwrap_or_default());
            if given == Some(0) {
                lost.push(e.now.href.clone());
            }
            given.is_some()
        });
        // New ones moved to another book since, once each other has what's its own; not one deleted
        // since (held by the book it was in), nor one that can be another's deleted elsewhere.
        let lost = |e: &&Sent| lost.contains(&e.now.href);
        for e in self.cards.iter().filter(lost) {
            let made_in = |book: &str| self.cards.iter().filter(lost).any(|o| o.now.card.uid == e.now.card.uid && o.now.book == book);
            let theirs = |h: &HeldDeletion| h.kind == HeldKind::Card && h.uid == e.now.card.uid && (h.book == e.now.book || !made_in(&h.book));
            if pim.held.iter().any(theirs) {
                continue;
            }
            carried = carried.saturating_add(give_stored(e, pim, true).unwrap_or_default());
        }
        // An item a contact here has now isn't one to delete: it was left once, and made again.
        let here: HashSet<&str> = pim.cards.iter().map(|c| c.href.as_str()).filter(|h| !h.is_empty()).collect();
        pim.deleted.retain(|t| !here.contains(t.href.as_str()));
        carried
    }
}

/// `e` given to what was saved: the contact of the item it was sent from has the one it was stored
/// as, in the version stored, and has still to be sent only what changed since. How many; `None`:
/// what was saved shows it. `elsewhere`: a new one, moved to another book since, when it's the only
/// one of its uid there is to make.
fn give_stored(e: &Sent, pim: &mut Pim, elsewhere: bool) -> Option<usize> {
    let x = &e.now;
    if let Some(at) = pim.deleted.iter().position(|t| t.href == x.href) {
        if e.in_place && pim.deleted.get(at).is_some_and(|t| t.etag != x.etag) {
            // Of the one before, deleted there already.
            pim.deleted.remove(at);
        } else {
            // Deleted since that sync: in the version it left.
            if let Some(t) = pim.deleted.get_mut(at) {
                t.etag.clone_from(&x.etag);
                t.card = Some(card_print(&x.card));
            }
            // (One of its uid there now is another, still to be made.)
            if e.from.iter().any(String::is_empty) {
                return Some(0);
            }
        }
    }
    if pim.cards.iter().any(|c| c.href == x.href && (!c.dirty || c.etag == x.etag)) {
        return None;
    }
    let at = |of: &dyn Fn(&StoredCard) -> bool| pim.cards.iter().position(of);
    let new = |c: &StoredCard| c.card.uid == x.card.uid && c.href.is_empty() && !is_local_book(&c.book);
    let before = |from: &str| match from {
        "" if elsewhere => {
            let alone = pim.cards.iter().filter(|c| new(c)).nth(1).is_none();
            at(&|c| alone && new(c))
        }
        "" => at(&|c| new(c) && c.book == x.book),
        from => at(&|c| c.href == from && c.dirty),
    };
    let of = at(&|c| c.href == x.href).or_else(|| e.from.iter().find_map(|from| before(from)));
    let Some(c) = of.and_then(|at| pim.cards.get_mut(at)) else { return Some(0) };
    pim.card_bases.remove(&c.href);
    c.href.clone_from(&x.href);
    c.etag.clone_from(&x.etag);
    c.dirty = c.card != x.card || c.book != x.book;
    if c.dirty {
        pim.card_bases.insert(x.href.clone(), CardBase { book: x.book.clone(), card: x.card.clone() });
    }
    Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A contact made by the sync before, not taken in by the window yet, gives its item to that
    /// contact alone: not to one of the same uid still to be made in another book, which would then
    /// be written over it. On Exchange, whose uid is the item's own, a contact moved meanwhile is
    /// still the same.
    #[test]
    fn a_contact_made_gives_its_item_to_no_other() {
        let card = |book: &str, href: &str| StoredCard {
            book: book.into(),
            href: href.into(),
            card: Card { uid: "ana-1".into(), ..Default::default() },
            dirty: true,
            ..Default::default()
        };
        let after = |made: StoredCard, from: StoredCard, saved: Vec<StoredCard>| {
            let mut sync = DavSync::default();
            sync.card_stored(&from, made);
            let (mut sent, mut pim) = (SentCards::default(), Pim { cards: saved, ..Default::default() });
            sent.record(&sync);
            sent.carry(&mut pim);
            pim.cards.iter().map(|c| c.href.clone()).collect::<Vec<_>>()
        };
        assert_eq!(after(card("/a/", "/a/ana-1.vcf"), card("/a/", ""), vec![card("/b/", ""), card("/a/", "")]), ["", "/a/ana-1.vcf"]);
        let (was, now) = (card("ews:contacts", "contact:C1"), card("ews:book:F1", "contact:C9"));
        assert_eq!(after(now, was.clone(), vec![was]), ["contact:C9"]);
    }

    /// A CardDAV server's: a contact moved, or changed, while the window hasn't said so yet, is as
    /// the sync before left it, with only what changed since to send; and the deletion of one is of
    /// the version that sync stored. A version read since of the same card is that one's; changed by
    /// someone else, it's left as it was saved.
    #[test]
    fn what_a_sync_stored_is_known_to_the_next() {
        let card = |book: &str, href: &str, etag: &str, note: &str| StoredCard {
            book: book.into(),
            href: href.into(),
            etag: etag.into(),
            card: Card { uid: "ana-1".into(), name: "Ana".into(), note: note.into(), ..Default::default() },
            dirty: true,
        };
        let stored = |c: &StoredCard| StoredCard { dirty: false, ..c.clone() };
        let base = |c: &StoredCard| CardBase { book: c.book.clone(), card: c.card.clone() };
        // Moved from /a/ to /b/; changed again since, or not.
        let (was, now) = (card("/b/", "/a/1.vcf", "e1", "n"), card("/b/", "/b/1.vcf", "e2", "n"));
        let mut sync = DavSync::default();
        sync.card_stored(&was, stored(&now));
        for (note, dirty) in [("n", false), ("since", true)] {
            let mut sent = SentCards::default();
            sent.record(&sync);
            let mut pim = Pim { cards: vec![card("/b/", "/a/1.vcf", "e1", note)], ..Default::default() };
            pim.card_bases.insert("/a/1.vcf".into(), CardBase { book: "/a/".into(), card: was.card.clone() });
            pim.deleted = vec![Tombstone::of_card("/b/1.vcf", "e0", &was.card)];
            assert_eq!(sent.carry(&mut pim), 1);
            assert_eq!(pim.cards, [StoredCard { dirty, ..card("/b/", "/b/1.vcf", "e2", note) }], "{note}");
            assert_eq!(pim.card_bases.into_iter().collect::<Vec<_>>(), if dirty { vec![("/b/1.vcf".to_string(), base(&now))] } else { Vec::new() });
            assert!(pim.deleted.is_empty(), "it's here");
        }
        // Changed where it is, then read under another version.
        for (theirs, version) in [("n", "e3"), ("someone else's", "e1")] {
            let mut sync = DavSync::default();
            sync.card_stored(&card("/a/", "/a/1.vcf", "e1", "n"), stored(&card("/a/", "/a/1.vcf", "e2", "n")));
            sync.cards = vec![stored(&card("/a/", "/a/1.vcf", "e3", theirs))];
            let mut sent = SentCards::default();
            sent.record(&sync);
            let mut pim = Pim { cards: vec![card("/a/", "/a/1.vcf", "e1", "since")], ..Default::default() };
            sent.carry(&mut pim);
            assert_eq!(pim.cards[0].etag, version, "{theirs}");
            let mut pim = Pim { deleted: vec![Tombstone { href: "/a/1.vcf".into(), etag: "e1".into(), ..Default::default() }], ..Default::default() };
            sent.carry(&mut pim);
            assert_eq!(pim.deleted[0].etag, version, "{theirs}: its deletion");
        }
    }

    #[test]
    fn a_card_read_back_has_the_print_it_was_sent_with() {
        let card = Card { uid: "ana-1".into(), name: "Ana Lima".into(), note: "Two\nlines, a comma".into(), ..Default::default() };
        let read = vcard::parse(&vcard::write(&card)).remove(0);
        assert_eq!(card_print(&card), card_print(&read));
        assert_ne!(card_print(&card), card_print(&Card { note: "Other".into(), ..card.clone() }));
        // Kept from a run to the next: always this one.
        assert_eq!(card_print(&Card::default()), card_print(&Card::default()));
    }
}
