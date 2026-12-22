// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an Exchange contact's own picture (read by its item's id, whether it has an
//! address or not) and the one the directory keeps for its address, which are never taken one
//! for the other: taking the contact's away shows the directory's, and never says it's gone.

use quatrelle_model::vcard::Typed;
use quatrelle_model::{Event, Job};

use super::*;

const OWN: [u8; 4] = [0xFF, 0xD8, 0xFF, 1];
const DIRECTORYS: [u8; 4] = [0xFF, 0xD8, 0xFF, 2];

/// The contact C1 with an address (`email`; none when empty), its account's domain being
/// contoso.example.
fn contact(name: &str, email: &str) -> (Session, String) {
    let (mut s, id) = exchange(name);
    let p = s.pim_mut(&id);
    p.carddav_home = Some("ews".into());
    if let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == "C1") {
        c.etag = "k1".into();
        c.card.emails = if email.is_empty() { Vec::new() } else { vec![Typed { value: email.into(), kind: "work".into() }] };
    }
    (s, id)
}

/// The contact read again from the server, at version `etag` (its card comes without a picture).
fn read_again(s: &mut Session, id: &str, etag: &str) {
    let read =
        StoredCard { etag: etag.into(), dirty: false, card: Card { photo: None, ..card(s, id, "C1").card.clone() }, ..card(s, id, "C1").clone() };
    let sync = DavSync {
        carddav_home: Some("ews".into()),
        books: Some(s.pim[id].books.clone()),
        synced_books: vec!["ews:contacts".into()],
        cards: vec![read],
        ..Default::default()
    };
    s.apply_dav(id, &sync);
    s.take_jobs();
}

/// The pictures asked for: the account asked, the address, and the contact's id.
fn asked(s: &mut Session) -> Vec<(String, String, Option<String>)> {
    let photo = |j| if let Job::FetchPhoto { account, email, contact } = j { Some((account, email, contact)) } else { None };
    s.take_jobs().into_iter().filter_map(photo).collect()
}

fn directorys(s: &mut Session, email: &str) {
    s.apply(Event::Photo { email: email.into(), contact: None, media: "image/jpeg".into(), data: DIRECTORYS.to_vec(), error: None });
}

fn uri(data: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", quatrelle_model::vcard::base64_encode(data))
}

/// A contact without an address, changed on the server: its picture, which its card comes
/// without, is asked for by its id (it was read by the address only, and lost here for good).
#[test]
fn a_contact_without_an_address_has_its_picture_read_by_its_id() {
    let (mut s, id) = contact("photo-no-address", "");
    s.run("contact.update", &json!({"uid": "C1", "photo": uri(&OWN)})).unwrap();
    let sent = StoredCard { etag: "k2".into(), dirty: false, ..card(&s, &id, "C1").clone() };
    s.apply_dav(&id, &DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![sent], ..Default::default() });
    read_again(&mut s, &id, "k3");
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    assert_eq!(asked(&mut s), [(id.clone(), String::new(), Some("C1".to_string()))]);
    done(s);
}

/// A contact's own picture taken away: the directory's, known already, is still their address's.
#[test]
fn taking_away_a_contacts_picture_leaves_the_directorys() {
    let (mut s, _) = contact("photo-directory-stays", "zoe@contoso.example");
    directorys(&mut s, "zoe@contoso.example");
    s.run("contact.update", &json!({"uid": "C1", "photo": uri(&OWN)})).unwrap();
    let shown = |s: &Session| s.person_photo("zoe@contoso.example").and_then(|p| p.bytes(1024));
    assert_eq!(shown(&s).as_deref(), Some(&OWN[..]), "its own first");
    s.run("contact.update", &json!({"uid": "C1", "photo": ""})).unwrap();
    assert_eq!(shown(&s).as_deref(), Some(&DIRECTORYS[..]), "the directory's, at once");
    done(s);
}

/// The contact's own picture is asked of its own account, whichever has its address's domain.
#[test]
fn a_contacts_picture_is_asked_of_its_own_account() {
    let (mut s, id) = contact("photo-own-account", "ana@example.org");
    s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw", "ews": "https://mail.example.org/EWS/Exchange.asmx"})).unwrap();
    s.take_jobs();
    s.run("contact.photo", &json!({"email": "ana@example.org"})).unwrap();
    let asked = asked(&mut s);
    assert_eq!(asked.len(), 1);
    assert_eq!((&asked[0].0, asked[0].2.as_deref()), (&id, Some("C1")), "its item is only there");
    done(s);
}

/// An answer from the server: `data` for a contact's own picture (none when empty).
fn answered(s: &mut Session, email: &str, data: &[u8]) {
    let error = data.is_empty().then(|| "no picture".to_string());
    s.apply(Event::Photo { email: email.into(), contact: Some("C1".into()), media: "image/jpeg".into(), data: data.to_vec(), error });
}

fn shown(s: &Session) -> Option<Vec<u8>> {
    let c = s.find_person("C1").unwrap().card;
    s.card_photo(&c).and_then(|p| p.bytes(1024))
}

/// Read by its id, it shows; changed on the server again, it shows until the new one is here.
#[test]
fn a_contacts_picture_shows_until_the_next_one_is_read() {
    let (mut s, id) = contact("photo-until-next", "");
    assert!(!s.card_photo_known("C1"));
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    assert!(s.card_photo_known("C1"), "asked for once");
    s.take_jobs();
    answered(&mut s, "", &OWN);
    assert_eq!(shown(&s).as_deref(), Some(&OWN[..]));
    assert!(s.contact_server_photo("C1").is_some(), "to change or take away");
    read_again(&mut s, &id, "k2");
    assert!(!s.card_photo_known("C1"), "the item changed: its picture may have");
    assert_eq!(shown(&s).as_deref(), Some(&OWN[..]));
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    assert_eq!(asked(&mut s).len(), 1);
    assert_eq!(shown(&s).as_deref(), Some(&OWN[..]));
    answered(&mut s, "", &DIRECTORYS);
    assert_eq!(shown(&s).as_deref(), Some(&DIRECTORYS[..]));
    // Without one now, and no address to look up in the directory: nothing more to ask.
    read_again(&mut s, &id, "k3");
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    s.take_jobs();
    answered(&mut s, "", &[]);
    assert!(shown(&s).is_none() && s.card_photo_known("C1") && asked(&mut s).is_empty());
    done(s);
}

/// A contact without a picture of their own shows the directory's, which isn't theirs to take
/// away; one taken away here isn't brought back by an answer that was on its way, and the
/// directory's is asked for at once.
#[test]
fn a_contact_without_a_picture_shows_the_directorys() {
    let (mut s, id) = contact("photo-directorys", "ana@contoso.example");
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    assert_eq!(asked(&mut s), [(id.clone(), "ana@contoso.example".to_string(), Some("C1".to_string()))]);
    // Taken away before the answer.
    s.run("contact.update", &json!({"uid": "C1", "photo": ""})).unwrap();
    assert_eq!(asked(&mut s), [(id.clone(), "ana@contoso.example".to_string(), None)], "the directory's, at once");
    answered(&mut s, "ana@contoso.example", &OWN);
    assert!(shown(&s).is_none(), "taken away");
    directorys(&mut s, "Ana@Contoso.Example");
    assert_eq!(shown(&s).as_deref(), Some(&DIRECTORYS[..]));
    assert!(s.contact_server_photo("C1").is_none(), "not the contact's");
    // An outsider's address isn't looked up in the directory.
    let (mut s, _) = contact("photo-outsider", "ana@example.com");
    s.run("contact.photo", &json!({"uid": "C1"})).unwrap();
    s.take_jobs();
    answered(&mut s, "ana@example.com", &[]);
    assert!(asked(&mut s).is_empty() && s.card_photo_known("C1") && !s.photo_possible_for("ana@example.com"));
    done(s);
}

/// What's kept is bounded: past it the first come go, and are asked for again.
#[test]
fn the_pictures_kept_are_bounded() {
    let (mut s, _) = contact("photo-bounded", "");
    let big = vec![7u8; quatrelle_model::vcard::MAX_PHOTO];
    for i in 0..110 {
        s.apply(Event::Photo { email: format!("p{i}@contoso.example"), contact: None, media: "image/jpeg".into(), data: big.clone(), error: None });
    }
    let kept = (0..110).filter(|i| s.person_photo(&format!("p{i}@contoso.example")).is_some()).count();
    assert!((80..100).contains(&kept), "64 MiB of them: {kept}");
    assert!(s.person_photo("p109@contoso.example").is_some() && !s.person_photo_known("p0@contoso.example"));
    done(s);
}
