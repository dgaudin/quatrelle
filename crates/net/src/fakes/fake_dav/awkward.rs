// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Syncs with a server that fails, refuses or changed something meanwhile: what's right still
//! syncs, and nothing is asked, or said, over and over.

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::{Pim, StoredCard};
use quatrelle_model::vcard::{self, Card, Typed};
use quatrelle_model::zone::Zone;

use super::*;
use crate::dav::{Dav, sync};

/// A session for the fake server's account, trusting the server.
fn session(server: &Server, password: &str) -> Dav {
    let acc = quatrelle_model::AccountConfig { email: USER.into(), ..Default::default() };
    Dav::new(USER, password, quatrelle_model::addr::trust::Trust::of(&acc, &[&server.base]))
}

/// The account's homes on the server, found before: nothing is looked for out on the network.
fn pim(server: &Server) -> Pim {
    let home = |k: &str| Some(format!("{}/dav/{k}/", server.base));
    let mut pim = Pim { caldav_home: home("cal"), carddav_home: home("card"), dav_checked: Some(100), ..Default::default() };
    pim.ensure_defaults();
    pim
}

fn event(uid: &str) -> String {
    let start = 1_800_000_000;
    ical::write(&[CalEvent { uid: uid.into(), summary: uid.into(), start, end: start + 3600, ..Default::default() }], None, 0)
}

/// A server answered 500 to the whole listing of the calendars when one of them, subscribed to
/// and gone, couldn't say its tag, and the account had no calendars at all (and here, as the
/// listing's error stopped the sync, no contacts either). Listed without the tags, all of them
/// are read, the broken one by its items' etags.
#[test]
fn a_calendar_whose_tag_fails_hides_no_other() {
    let server = serve();
    {
        let mut d = server.data.lock().unwrap();
        d.home = true;
        d.put(&format!("{CAL}a.ics"), &event("Review"));
        d.put(&format!("{HOME}b.ics"), &event("Dentist"));
        d.broken_tag = Some(HOME.into());
    }
    let dav = session(&server, PASSWORD);
    let mut pim = pim(&server);
    let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let calendars = out.calendars.clone().unwrap();
    assert_eq!(calendars.iter().map(|c| (c.name.as_str(), c.ctag.is_empty())).collect::<Vec<_>>(), [("Work", false), ("Home", true)]);
    let mut read: Vec<&str> = out.events.iter().map(|e| e.event.summary.as_str()).collect();
    read.sort_unstable();
    assert_eq!((read, out.errors.len()), (vec!["Dentist", "Review"], 0), "{:?}", out.errors);
    assert_eq!(out.books.as_ref().map(Vec::len), Some(1), "the contacts are read too");

    // Synced again: the one with a tag is left alone, and the other's items aren't read again.
    (pim.calendars, pim.events) = (calendars, out.events);
    pim.tasks_read_as = quatrelle_model::pim::tasks::TASKS_READ_AS;
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!((out.unchanged_calendars, out.events.len(), out.kept.len()), (vec![format!("{}{CAL}", server.base)], 0, 1));

    // The home itself gone (every listing refused): said, as before.
    pim.caldav_home = Some(format!("{}/dav/nowhere/", server.base));
    let e = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap_err().to_string();
    assert!(e.contains("404"), "{e}");
}

/// A calendar, or an address book, that answers its own listing or the reading of its items with
/// an error (one shared and gone, one the account may no longer read) stopped the sync: no other
/// calendar was read, nor any contact. The others are read, what's kept of that one stays, and
/// it's said; answering again, it's read, though its tag is the one it had.
#[test]
fn a_collection_that_answers_with_errors_stops_no_other() {
    let second = "/dav/card/old/";
    for what in [Broken::Listing, Broken::Reading] {
        for status in ["500 Internal Server Error", "404 Not Found", "403 Forbidden"] {
            for broken in [HOME, second] {
                let at = format!("{what:?} {status} {broken}");
                let server = serve();
                {
                    let mut d = server.data.lock().unwrap();
                    d.home = true;
                    d.books.insert(second.into(), "Old".into());
                    d.put(&format!("{CAL}a.ics"), &event("Review"));
                    d.put(&format!("{HOME}b.ics"), &event("Dentist"));
                    d.put(&format!("{BOOK}zoe.vcf"), &vcard::write(&card("Zoe", "zoe@studio.example")));
                    d.put(&format!("{second}max.vcf"), &vcard::write(&Card { uid: "max".into(), ..card("Max", "max@studio.example") }));
                    d.broken = Some((broken.into(), what, status));
                }
                let dav = session(&server, PASSWORD);
                let mut pim = pim(&server);
                let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap_or_else(|e| panic!("{at}: stopped: {e}"));
                let calendar = broken == HOME;
                let read: Vec<&str> = out.events.iter().map(|e| e.event.summary.as_str()).collect();
                assert_eq!(read, if calendar { vec!["Review"] } else { vec!["Review", "Dentist"] }, "{at}");
                let cards: Vec<&str> = out.cards.iter().map(|c| c.card.name.as_str()).collect();
                assert_eq!(cards, if calendar { vec!["Zoe", "Max"] } else { vec!["Zoe"] }, "{at}");
                let status = &status[..3];
                assert!(out.errors.len() == 1 && out.errors[0].contains(status), "{at}: {:?}", out.errors);
                let id = format!("{}{broken}", server.base);
                assert_eq!(
                    if calendar { &out.unchanged_calendars } else { &out.unchanged_books },
                    std::slice::from_ref(&id),
                    "{at}: what's kept of it stays"
                );
                // It answers again, nothing changed there since.
                server.data.lock().unwrap().broken = None;
                (pim.calendars, pim.events) = (out.calendars.unwrap(), out.events);
                (pim.books, pim.cards) = (out.books.unwrap(), out.cards);
                let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
                assert_eq!(
                    (out.events.len(), out.cards.len(), out.errors.len()),
                    (usize::from(calendar), usize::from(!calendar), 0),
                    "{at}: read then"
                );
            }
        }
    }
}

fn card(name: &str, email: &str) -> Card {
    Card { uid: "zoe".into(), name: name.into(), emails: vec![Typed { value: email.into(), kind: String::new() }], ..Default::default() }
}

/// A contact read from the server, then changed here (`mine`, sent with the version `etag` it
/// was made to, at `href`; none: new here), as the sync's start: the server, its session, what
/// the engine keeps (the address book as last read) and where the card lives.
fn contact_read(server: &Server) -> (Dav, Pim, String, String) {
    let path = format!("{BOOK}zoe.vcf");
    server.data.lock().unwrap().put(&path, &vcard::write(&card("Zoe Park", "zoe@studio.example")));
    let dav = session(server, PASSWORD);
    let mut pim = pim(server);
    let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    (pim.books, pim.cards) = (out.books.unwrap(), out.cards);
    (dav, pim, path.clone(), format!("{}{path}", server.base))
}

/// The card changed here, made to the version `etag` of the server's copy at `href` (both empty:
/// new here).
fn mine(server: &Server, etag: &str, href: &str) -> StoredCard {
    StoredCard {
        book: format!("{}{BOOK}", server.base),
        href: href.into(),
        etag: etag.into(),
        card: card("Zoe P.", "zoe@studio.example"),
        dirty: true,
    }
}

/// A contact changed here and on the server was refused (412) at every sync, "changed on the
/// server meanwhile" said each time, and neither change ever went the other way. The server's
/// copy wins, as Outlook's Cached Exchange Mode has it: nothing is stored over it, the change
/// here is set aside (the engine keeps a copy), and the server's copy is read in its place.
#[test]
fn a_contact_changed_on_both_sides_takes_the_servers_copy() {
    let server = serve();
    let (dav, mut pim, path, href) = contact_read(&server);
    let first = pim.cards[0].etag.clone();
    server.data.lock().unwrap().put(&path, &vcard::write(&card("Zoe Park", "zoe@new.example")));
    pim.cards = vec![mine(&server, &first, &href)];
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!((out.errors.clone(), out.pushed_cards.len()), (Vec::<String>::new(), 0));
    assert_eq!(out.cards_set_aside, [(format!("{}{BOOK}", server.base), "zoe".to_string())], "the change here set aside");
    assert_eq!(out.cards.iter().map(|c| c.card.emails[0].value.as_str()).collect::<Vec<_>>(), ["zoe@new.example"]);
    assert!(server.data.lock().unwrap().items[&path].1.contains("zoe@new.example"), "the server's copy stays");
}

/// A contact the server refuses to have changed (403, for that card alone): the server's copy
/// wins, said, and is read again in its place though neither its address book nor the card
/// changed there.
#[test]
fn a_contact_refused_for_itself_takes_the_servers_copy() {
    let server = serve();
    let (dav, mut pim, path, href) = contact_read(&server);
    let tag = pim.cards[0].etag.clone();
    server.data.lock().unwrap().forbidden.push(path.clone());
    pim.cards = vec![mine(&server, &tag, &href)];
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(out.errors.len() == 1 && out.errors[0].contains("the server refused the change"), "{:?}", out.errors);
    assert_eq!(out.cards_set_aside, [(format!("{}{BOOK}", server.base), "zoe".to_string())]);
    assert_eq!(out.cards.iter().map(|c| (c.card.name.as_str(), c.etag.as_str())).collect::<Vec<_>>(), [("Zoe Park", tag.as_str())]);
}

/// A contact changed here and deleted on the server meanwhile: the server wins, so it isn't
/// brought back; it goes here too (the engine keeps a copy).
#[test]
fn a_contact_deleted_on_the_server_isnt_brought_back() {
    let server = serve();
    let (dav, mut pim, _, href) = contact_read(&server);
    let tag = pim.cards[0].etag.clone();
    server.data.lock().unwrap().items.clear();
    pim.cards = vec![mine(&server, &tag, &href)];
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!((out.errors.clone(), out.pushed_cards.len()), (Vec::<String>::new(), 0));
    assert!(server.data.lock().unwrap().items.is_empty(), "not brought back");
    assert_eq!((out.gone_cards, out.cards_set_aside), (vec![href], Vec::new()), "gone here too");
}

/// A contact new here, there already under its name (stored by a sync whose answer never came):
/// stored over that copy, once.
#[test]
fn a_contact_stored_before_its_answer_was_lost_is_stored_over() {
    let server = serve();
    let (dav, mut pim, path, _) = contact_read(&server);
    pim.cards = vec![mine(&server, "", "")];
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!((out.errors.clone(), out.pushed_cards.len()), (Vec::<String>::new(), 1));
    assert!(server.data.lock().unwrap().items[&path].1.contains("Zoe P."));
    assert_eq!(out.pushed_cards[0].href, format!("{}{path}", server.base));
    assert!(out.cards_set_aside.is_empty());
}

/// One uid in two address books, as a server allows (RFC 6352 §5.1): each is read, and changed
/// here it's stored where it is, the other as it was. Where an earlier version kept the last one
/// read alone, both books unchanged since, the one missing here is read again, once.
#[test]
fn a_uid_in_two_address_books_is_read_in_both() {
    use quatrelle_model::pim::{BookChange, CARDS_READ_AS};
    let server = serve();
    let dav = session(&server, PASSWORD);
    let mut pim = pim(&server);
    pim.book_changes = vec![BookChange::Create { name: "Clients".into() }];
    let made = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap().books.unwrap();
    let clients = made.iter().find(|b| b.name == "Clients").expect("made").id.trim_start_matches(&server.base).to_string();
    pim.book_changes.clear();
    let card = |name: &str| vcard::write(&Card { uid: "ana-1".into(), name: name.into(), ..Default::default() });
    let paths = [format!("{BOOK}ana-1.vcf"), format!("{clients}ana-1.vcf")];
    for (path, name) in paths.iter().zip(["Ana of the studio", "Ana of the clients"]) {
        server.data.lock().unwrap().put(path, &card(name));
    }
    let first = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    let names = |cards: &[StoredCard]| {
        let mut names: Vec<String> = cards.iter().map(|c| c.card.name.clone()).collect();
        names.sort_unstable();
        names
    };
    assert_eq!(names(&first.cards), ["Ana of the clients", "Ana of the studio"]);
    // As that version left it.
    pim.books = first.books.clone().unwrap();
    pim.cards = first.cards.iter().filter(|c| c.card.name.ends_with("clients")).cloned().collect();
    let again = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap();
    assert_eq!((names(&again.cards), &again.kept), (vec!["Ana of the studio".to_string()], &vec![pim.cards[0].href.clone()]));
    // Read as this one does: nothing asked again.
    pim.cards = first.cards.clone();
    pim.cards_read_as = CARDS_READ_AS;
    let still = sync(&dav, USER, "imap.example", &pim, 400, Zone::UTC).unwrap();
    assert_eq!((still.cards.len(), still.unchanged_books.len()), (0, 2), "{:?}", still.synced_books);
    // One changed here: stored where it is.
    let mine = pim.cards.iter_mut().find(|c| c.card.name.ends_with("studio")).unwrap();
    (mine.card.name, mine.dirty) = ("Ana Lima".into(), true);
    let sent = sync(&dav, USER, "imap.example", &pim, 500, Zone::UTC).unwrap();
    assert_eq!((sent.errors.len(), names(&sent.pushed_cards)), (0, vec!["Ana Lima".to_string()]));
    let d = server.data.lock().unwrap();
    let stored = paths.each_ref().map(|p| vcard::parse(&d.items[p].1).remove(0).name);
    assert_eq!(stored, ["Ana Lima", "Ana of the clients"]);
}

/// A contact deleted here, the server refusing it for another version (412). The same card under
/// that version is deleted, asked once more. One someone changed there since stays, said by its
/// name, and is read again though its address book's tag didn't change; so does one it isn't known
/// what it was. Neither is asked about again. One gone already is done; an appointment waits.
#[test]
fn a_contact_deleted_here_and_changed_there_stays_and_is_said() {
    use quatrelle_model::pim::Tombstone;
    let server = serve();
    let card = |name: &str, note: &str| Card { uid: name.into(), name: name.into(), note: note.into(), ..Default::default() };
    let path = |name: &str| format!("{BOOK}{name}.vcf");
    let meeting = format!("{CAL}m.ics");
    {
        let mut d = server.data.lock().unwrap();
        d.put(&path("Same"), &vcard::write(&card("Same", "as it was")));
        d.put(&path("Changed"), &vcard::write(&card("Changed", "by someone else")));
        d.put(&path("Unknown"), &vcard::write(&card("Unknown", "as it was")));
        d.put(&meeting, &event("Review"));
    }
    let dav = session(&server, PASSWORD);
    let mut pim = pim(&server);
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    pim.books = first.books.unwrap();
    pim.cards_read_as = quatrelle_model::pim::CARDS_READ_AS;
    let at = |path: &str| format!("{}{path}", server.base);
    pim.deleted = ["Same", "Changed", "Gone"].map(|n| Tombstone::of_card(&at(&path(n)), "\"older\"", &card(n, "as it was"))).to_vec();
    pim.deleted.extend([at(&path("Unknown")), at(&meeting)].map(|href| Tombstone { href, etag: "\"older\"".into(), ..Default::default() }));
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!(out.deleted, ["Same", "Changed", "Gone", "Unknown"].map(|n| at(&path(n))), "the appointment's still to do");
    let said = |name: &str| format!("{name}: deleted here, but changed on the server since: it's kept there, and is back here");
    assert_eq!(out.errors[..2], [said("Changed"), said("Unknown")]);
    assert!(out.errors.len() == 3 && out.errors[2].contains("412"), "{:?}", out.errors);
    let back: Vec<(&str, &str)> = out.cards.iter().map(|c| (c.card.name.as_str(), c.card.note.as_str())).collect();
    assert_eq!(back, [("Changed", "by someone else"), ("Unknown", "as it was")]);
    let d = server.data.lock().unwrap();
    let there: Vec<&String> = d.items.keys().collect();
    assert_eq!(there, [&meeting, &path("Changed"), &path("Unknown")]);
}

/// What a sync says of the contacts it stored: the item each was sent from, when it has another
/// now, so that the window finds the one meant, whatever became of it meanwhile.
#[test]
fn a_contact_stored_says_the_item_it_was_sent_from() {
    let server = serve();
    let dav = session(&server, PASSWORD);
    let mut pim = pim(&server);
    let book = format!("{}{BOOK}", server.base);
    let old = format!("{}/dav/card/old/", server.base);
    let card = |uid: &str, href: &str| StoredCard {
        book: book.clone(),
        href: href.into(),
        etag: if href.is_empty() { String::new() } else { "\"e1\"".into() },
        card: Card { uid: uid.into(), name: uid.into(), ..Default::default() },
        dirty: true,
    };
    let (here, moved) = (format!("{book}here.vcf"), format!("{old}moved.vcf"));
    server.data.lock().unwrap().items.insert(format!("{BOOK}here.vcf"), ("\"e1\"".into(), vcard::write(&card("here", &here).card)));
    pim.cards = vec![card("here", &here), card("moved", &moved), card("new", "")];
    let base = quatrelle_model::pim::CardBase { book: old, card: card("moved", &moved).card };
    pim.card_bases.insert(moved.clone(), base);
    let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    assert_eq!((out.errors.len(), out.pushed_cards.len()), (0, 3), "{:?}", out.errors);
    let from: Vec<(&str, &str)> = out.cards_from.iter().map(|(now, was)| (now.as_str(), was.as_str())).collect();
    assert_eq!(from, [(format!("{book}moved.vcf").as_str(), moved.as_str()), (format!("{book}new.vcf").as_str(), "")]);
}
