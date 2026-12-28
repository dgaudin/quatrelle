// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contacts changed here, stored on the server one card at a time, and what each answer
//! leaves, as for an appointment: stored; found there already (the answer to an earlier store
//! lost) and stored over; gone from the server meanwhile, changed there, or refused for that card
//! alone: the server wins, as Outlook's Cached Exchange Mode has it, and the change made here is
//! set aside (the engine keeps a copy); or tried again next time. A card changed on both sides
//! was refused (412) at every sync, said each time, and neither change ever went the other way.

use std::collections::HashMap;

use quatrelle_model::pim::books::card_print;
use quatrelle_model::pim::notices::warnings;
use quatrelle_model::pim::{DavSync, Pim, StoredCard, Tombstone, is_local_book};
use quatrelle_model::vcard;

use super::super::{CARDDAV, Kind};
use super::*;

/// A contact's type, as it's stored.
const CARD_DATA: &str = "text/vcard; charset=utf-8";

/// What became of a card refused for having changed on the server since it was read (412).
enum Again {
    /// Never stored here, and there already (the answer to an earlier store lost): stored over
    /// that copy, its new version.
    There(String),
    /// Gone from the server meanwhile: the server wins, the change made here goes.
    Gone,
    /// The server's copy wins.
    ServerWins,
    /// Not settled this time: tried again next time, said.
    Later(String),
}

/// The contacts changed here stored (a sync's second step), what became of them in `out`.
/// Returns those whose server's copy won, by book and address, to read again whatever their
/// versions say: the server's copy comes back in their place.
pub(in super::super) fn store_cards(dav: &Dav, pim: &Pim, out: &mut DavSync) -> Result<Vec<(String, String)>> {
    let mut reread = Vec::new();
    let mut versions = HashMap::new();
    for c in pim.cards.iter().filter(|c| c.dirty && !is_local_book(&c.book)) {
        // Moved here to another of the account's books: made there first, as a card of its own;
        // the copy where it was is deleted once the engine knows it's made (CardDAV keeps no
        // Deleted Items to take it back from).
        let moved = !c.href.is_empty() && pim.card_bases.get(&c.href).is_some_and(|b| b.book != c.book);
        let url = if c.href.is_empty() || moved {
            format!("{}/{}", c.book.trim_end_matches('/'), resource_name(&c.card.uid, "vcf"))
        } else {
            c.href.clone()
        };
        let etag = (!c.href.is_empty() && !moved).then_some(c.etag.as_str());
        // A picture too big to keep here stays the server's: read again from its card, it goes
        // back with it. Not read, the card waits rather than lose it.
        let mut card = std::borrow::Cow::Borrowed(&c.card);
        if c.card.photo_left_out && c.card.photo.is_none() && !c.href.is_empty() {
            let book = pim.card_bases.get(&c.href).map_or(c.book.as_str(), |b| b.book.as_str());
            match dav.multiget(Kind::Contacts, book, std::slice::from_ref(&c.href)) {
                Ok(got) => card.to_mut().extra.extend(got.iter().find_map(|(_, _, data)| vcard::photo_line(data))),
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                Err(e) => {
                    out.errors.push(format!("{}: {e}", c.card.display()));
                    continue;
                }
            }
        }
        // A contact group as its server's vCards name one.
        if c.card.is_group() {
            match older_groups(dav, c, &mut versions) {
                Ok(true) => card = std::borrow::Cow::Owned(card.as_older_group(|address| member_uid(pim, &c.book, address))),
                Ok(false) => {}
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                Err(e) => {
                    out.errors.push(format!("{}: {e}", c.card.display()));
                    continue;
                }
            }
        }
        let data = vcard::write(&card);
        match dav.store(&url, CARD_DATA, &data, etag) {
            Ok(Stored::Yes(new)) => out.card_stored(c, StoredCard { href: url, etag: new, dirty: false, ..c.clone() }),
            // Changed on the server since it was read, or there already when stored as new.
            Ok(Stored::Changed) => match changed_there(dav, c, &url, &data, etag.is_some())? {
                Again::There(new) => out.card_stored(c, StoredCard { href: url, etag: new, dirty: false, ..c.clone() }),
                Again::Gone => out.gone_cards.push(c.href.clone()),
                Again::ServerWins => set_aside(c, url, out, &mut reread),
                Again::Later(why) => out.errors.push(format!("{}: {why}", c.card.display())),
            },
            // Refused for that card alone (a condition of the server's): the server's copy wins.
            // One never stored there has no copy to come back: it waits, said.
            Ok(Stored::Refused(why)) if etag.is_some() => {
                out.errors.push(format!("{}: the server refused the change ({why})", c.card.display()));
                set_aside(c, url, out, &mut reread);
            }
            Ok(Stored::Refused(why)) => out.errors.push(format!("{}: not allowed ({why})", c.card.display())),
            Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
            Err(e) => out.errors.push(format!("{}: {e}", c.card.display())),
        }
    }
    Ok(reread)
}

/// Whether group `c` is stored the way vCard 3's clients write one: its server's copy is a vCard 3,
/// or its address book takes no vCard 4 (`versions`: the books asked) and the server's copy, if
/// there's one, isn't one all the same.
fn older_groups(dav: &Dav, c: &StoredCard, versions: &mut HashMap<String, bool>) -> Result<bool> {
    if c.card.version == "3.0" {
        return Ok(true);
    }
    let four = match versions.get(&c.book) {
        Some(four) => *four,
        None => {
            let four = dav.takes_vcard_4(&c.book)?;
            versions.insert(c.book.clone(), four);
            four
        }
    };
    if four || c.href.is_empty() {
        return Ok(!four);
    }
    let theirs = dav.multiget(Kind::Contacts, &c.book, std::slice::from_ref(&c.href))?;
    Ok(!theirs.iter().any(|(_, _, data)| data.lines().take(20).any(|l| l.trim().eq_ignore_ascii_case("VERSION:4.0"))))
}

/// The UID of the contact of `book` with this address, for a group that names its members so.
fn member_uid(pim: &Pim, book: &str, address: &str) -> Option<String> {
    let has = |c: &&StoredCard| c.book == book && !c.card.is_group() && c.card.emails.iter().any(|e| e.value.trim().eq_ignore_ascii_case(address));
    pim.cards.iter().find(has).map(|c| c.card.uid.clone())
}

impl Dav {
    /// Whether address book `book` takes vCard 4 (RFC 6352 §6.2.2: one that doesn't say takes
    /// vCard 3 alone).
    fn takes_vcard_4(&self, book: &str) -> Result<bool> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"DAV:\" xmlns:card=\"{CARDDAV}\"><d:prop><card:supported-address-data/></d:prop></d:propfind>"
        );
        let (resp, _) = self.answered("PROPFIND", book, Some("0"), &body, &[])?;
        // Not understood: nothing said.
        if resp.status != 207 {
            return Ok(false);
        }
        Ok(multistatus(&String::from_utf8_lossy(&resp.body)).iter().any(|i| i.card_versions.iter().any(|v| v == "4.0")))
    }
}

/// A card whose server's copy won: no longer sent (a copy of the version here kept by the
/// engine), and its item at `url` read again whatever its version says.
fn set_aside(c: &StoredCard, url: String, out: &mut DavSync, reread: &mut Vec<(String, String)>) {
    out.cards_set_aside.push((c.book.clone(), c.card.uid.clone()));
    reread.push((c.book.clone(), url));
}

/// After a 412 on a card stored at `url`: its copy on the server read again. Stored before
/// (`stored_before`, sent with its version): gone there, it goes here too; there, the server's
/// copy wins. Never stored here (new, or moved to this book): the server's copy is the one stored
/// before, its answer lost, when it's the same contact, and it's stored over, once; another card
/// there is left alone.
fn changed_there(dav: &Dav, c: &StoredCard, url: &str, data: &str, stored_before: bool) -> Result<Again> {
    let theirs = match dav.multiget(Kind::Contacts, &c.book, &[url.to_string()]) {
        Ok(got) => got.into_iter().find(|(h, _, _)| h == url),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
        Err(e) => return Ok(Again::Later(format!("{}: {e}", warnings::CHANGED_THERE_UNREAD))),
    };
    if stored_before {
        return Ok(if theirs.is_some() { Again::ServerWins } else { Again::Gone });
    }
    let Some((_, tag, theirs)) = theirs else { return Ok(Again::Later(warnings::ADDRESS_TAKEN.into())) };
    let cards = vcard::parse(&theirs);
    if tag.is_empty() || cards.len() != 1 || cards.iter().any(|t| t.uid != c.card.uid) {
        return Ok(Again::Later(warnings::ADDRESS_TAKEN_BY_ANOTHER.into()));
    }
    // As it was sent: nothing to store again.
    if cards.first() == Some(&c.card) {
        return Ok(Again::There(tag));
    }
    // Once: refused again (changed again meanwhile), the server's copy wins.
    match dav.store(url, CARD_DATA, data, Some(&tag)) {
        Ok(Stored::Yes(new)) => Ok(Again::There(new)),
        Ok(Stored::Changed | Stored::Refused(_)) => Ok(Again::ServerWins),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => Err(e),
        Err(e) => Ok(Again::Later(e.to_string())),
    }
}

/// What became of the contact of a deletion the server didn't do (`why`), as it changed there since
/// it was read (412): its card read again, and its book when it stays. The same card under another
/// version (a server that says none as it stores, or writes its cards anew) is deleted, asked once
/// more. Changed by someone else, it stays there, and comes back here: a deletion wouldn't have
/// been of what the user saw. (Refused, it waited at every sync, for good, and wasn't read again.)
/// `None`: not that, or it can't be told this time; the deletion waits, said as any refusal. A
/// contact alone, by its address under the address books' `home`: a task changed there is kept
/// (`tasks::kept_there`), an appointment waits.
pub(in super::super) fn changed_since(dav: &Dav, home: Option<&str>, t: &Tombstone, why: &str) -> Result<Option<Changed>> {
    let contact = home.is_some_and(|h| !h.is_empty() && t.href.starts_with(h));
    let Some((book, _)) = t.href.rsplit_once('/').filter(|_| contact && why.contains("HTTP 412")) else { return Ok(None) };
    let book = format!("{book}/");
    let there = match dav.multiget(Kind::Contacts, &book, std::slice::from_ref(&t.href)) {
        Ok(got) => got.into_iter().find(|(h, _, _)| *h == t.href),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
        Err(_) => None,
    };
    let Some((_, etag, data)) = there else { return Ok(None) };
    let cards = vcard::parse(&data);
    // (Kept by a version that didn't note what the card was: it can't be told, and it stays.)
    if t.card.is_none() || cards.len() != 1 || cards.first().map(card_print) != t.card {
        return Ok(Some(Changed::Stays { name: cards.first().map(vcard::Card::display).unwrap_or_default(), book }));
    }
    match dav.delete_as(&t.href, &etag, t.quiet) {
        Ok(()) => Ok(Some(Changed::Deleted)),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => Err(e),
        // Changed again at once: at the next sync.
        Err(_) => Ok(None),
    }
}

/// What became of a contact to delete that changed on the server ([`changed_since`]).
pub(in super::super) enum Changed {
    Deleted,
    /// It stays, in this address book.
    Stays {
        name: String,
        book: String,
    },
}
