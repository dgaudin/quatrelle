// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contacts changed here, stored on the server one card at a time, and what each answer
//! leaves, as for an appointment: stored; found there already (the answer to an earlier store
//! lost) and stored over; gone from the server meanwhile, changed there, or refused for that card
//! alone: the server wins, as Outlook's Cached Exchange Mode has it, and the change made here is
//! set aside (the engine keeps a copy); or tried again next time. A card changed on both sides
//! was refused (412) at every sync, said each time, and neither change ever went the other way.

use quatrelle_model::pim::{DavSync, Pim, StoredCard, is_local_book};
use quatrelle_model::vcard;

use super::super::Kind;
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
        let data = vcard::write(&card);
        match dav.store(&url, CARD_DATA, &data, etag) {
            Ok(Stored::Yes(new)) => out.pushed_cards.push(StoredCard { href: url, etag: new, dirty: false, ..c.clone() }),
            // Changed on the server since it was read, or there already when stored as new.
            Ok(Stored::Changed) => match changed_there(dav, c, &url, &data, etag.is_some())? {
                Again::There(new) => out.pushed_cards.push(StoredCard { href: url, etag: new, dirty: false, ..c.clone() }),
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

/// A card whose server's copy won: no longer sent (a copy of the version here kept by the
/// engine), and its item at `url` read again whatever its version says.
fn set_aside(c: &StoredCard, url: String, out: &mut DavSync, reread: &mut Vec<(String, String)>) {
    out.cards_set_aside.push(c.card.uid.clone());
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
        Err(e) => return Ok(Again::Later(format!("changed on the server meanwhile, and it couldn't be read again: {e}"))),
    };
    if stored_before {
        return Ok(if theirs.is_some() { Again::ServerWins } else { Again::Gone });
    }
    let Some((_, tag, theirs)) = theirs else { return Ok(Again::Later("its address is taken on the server".into())) };
    let cards = vcard::parse(&theirs);
    if tag.is_empty() || cards.len() != 1 || cards.iter().any(|t| t.uid != c.card.uid) {
        return Ok(Again::Later("its address is taken on the server by another item".into()));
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
