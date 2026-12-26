// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sharing on a CalDAV server: both dialects read and written, whom a search finds, and what a
//! hostile or broken answer comes to.

use super::*;
use crate::fakes::fake_dav::{self, BOOK, CAL, Given, PASSWORD, USER};

fn session(s: &fake_dav::Server) -> Dav {
    Dav::new(USER, PASSWORD, Trust::of(&AccountConfig { email: USER.into(), ..Default::default() }, &[&s.base]))
}

fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

fn person(id: &str) -> Who {
    Who::Principal { href: format!("principal:principals/{id}"), name: String::new(), address: String::new(), group: false }
}

/// Nextcloud: nobody at first; found by name or address, a group too, never oneself; given,
/// changed and taken off by what changes alone; someone unknown left out by the server.
#[test]
fn a_calendar_and_a_book_are_shared_with_people_of_a_nextcloud() {
    let s = fake_dav::serve();
    s.data.lock().unwrap().shares_as_nextcloud();
    let dav = session(&s);
    let url = format!("{}{CAL}", s.base);
    let how = dav.sharing(&url, true).unwrap();
    assert_eq!((how.dialect, how.name.as_str(), how.set.entries.len()), (Dialect::Nextcloud, "Work & more", 0));
    let terms = how.set.terms.clone().unwrap();
    assert!(terms.find && !terms.public);
    assert_eq!(terms.levels, [Level::Editor, Level::Reviewer]);

    let ana = dav.sharees(&url, "ana@studio").unwrap().people;
    assert_eq!(
        ana,
        [Who::Principal {
            href: "principal:principals/users/ana".into(),
            name: "Ana Diaz".into(),
            address: "ana@studio.example".into(),
            group: false
        }]
    );
    let team = dav.sharees(&url, "team").unwrap().people;
    assert!(matches!(team.as_slice(), [Who::Principal { group: true, .. }]), "{team:?}");
    // An id with an at sign goes as the server keeps it; oneself isn't offered.
    assert_eq!(dav.sharees(&url, "Bo").unwrap().people[0].key(), "principal:principal:principals/users/bo@studio");
    assert!(dav.sharees(&url, "me@studio").unwrap().people.is_empty());

    dav.share(
        &url,
        &how,
        &[at(ana[0].clone(), Level::Editor), at(team[0].clone(), Level::Reviewer), at(person("users/nobody"), Level::Reviewer)],
        &[],
    )
    .unwrap();
    let now = dav.sharing(&url, true).unwrap();
    let levels: Vec<(String, Level)> = now.set.entries.iter().map(|e| (e.who.shown().to_string(), e.level(true))).collect();
    assert_eq!(levels, [("Ana Diaz".to_string(), Level::Editor), ("Team".into(), Level::Reviewer)]);
    dav.share(&url, &now, &[at(ana[0].clone(), Level::Reviewer)], &[team[0].clone()]).unwrap();
    let now = dav.sharing(&url, true).unwrap();
    assert_eq!(now.set.entries.len(), 1);
    assert_eq!(now.set.entries[0].level(true), Level::Reviewer);
    let last = s.data.lock().unwrap().shares.posted.last().cloned().unwrap();
    assert_eq!(last.matches("<d:href>").count(), 2, "who changes, and nobody else: {last}");
    // An address book the same way.
    let book = format!("{}{BOOK}", s.base);
    let how = dav.sharing(&book, false).unwrap();
    dav.share(&book, &how, &[at(ana[0].clone(), Level::Editor)], &[]).unwrap();
    assert_eq!(dav.sharing(&book, false).unwrap().set.entries.len(), 1);
}

/// CalendarServer's: by address, waiting for their answer, the calendar's name told; one that
/// can't be shared, one that's someone else's, a server that doesn't share, a public link.
#[test]
fn a_calendar_is_shared_by_address_where_the_server_asks_them() {
    let s = fake_dav::serve();
    s.data.lock().unwrap().shares.dialect = Some(Dialect::CalendarServer);
    let dav = session(&s);
    let url = format!("{}{CAL}", s.base);
    let how = dav.sharing(&url, true).unwrap();
    assert!(how.dialect == Dialect::CalendarServer && !how.set.terms.as_ref().unwrap().find);
    let eric = Who::User { address: "eric@example.com".into(), name: String::new(), sid: String::new() };
    dav.share(&url, &how, &[at(eric.clone(), Level::Reviewer)], &[]).unwrap();
    let posted = s.data.lock().unwrap().shares.posted.last().cloned().unwrap();
    assert!(posted.contains("<d:href>mailto:eric@example.com</d:href><s:summary>Work &amp; more</s:summary><s:read/>"), "{posted}");
    let now = dav.sharing(&url, true).unwrap();
    assert_eq!(now.set.get(&eric).map(|p| p.level(true)), Some(Level::Reviewer));
    assert_eq!(now.set.terms.unwrap().replies.get(&eric.key()), Some(&ShareReply::Waiting));

    s.data.lock().unwrap().shares.public.push(CAL.into());
    assert!(dav.sharing(&url, true).unwrap().set.is_public());
    let why = |d: &Dav| match d.sharing(&url, true) {
        Err(NetError::No(why)) => why,
        other => panic!("{other:?}"),
    };
    s.data.lock().unwrap().shares.fixed.push(CAL.into());
    assert_eq!(why(&dav), NOT_SHAREABLE);
    s.data.lock().unwrap().shares.not_mine.push(CAL.into());
    assert_eq!(why(&dav), NOT_THE_OWNER);
    s.data.lock().unwrap().shares = Default::default();
    assert_eq!(why(&dav), NO_SHARING);
}

/// A listing cut midway is no shorter list; someone the server names badly is said and never
/// written; an access it says otherwise is unreadable; more people than are read marks it.
#[test]
fn what_a_server_says_badly_is_no_ones_loss() {
    let s = fake_dav::serve();
    {
        let mut d = s.data.lock().unwrap();
        d.shares_as_nextcloud();
        d.shares.with.insert(
            CAL.into(),
            vec![Given { href: "principal:principals/users/ana".into(), name: "Ana".into(), write: true, state: "invite-accepted" }],
        );
        d.shares.cut = true;
    }
    assert!(matches!(session(&s).sharing(&format!("{}{CAL}", s.base), true), Err(NetError::Protocol(_))));

    let said = |users: &str| {
        let xml = format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:o=\"{OC}\"><d:response><d:href>/c/</d:href><d:propstat><d:prop><o:invite>{users}</o:invite></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"
        );
        sharing_in(&xml, Dialect::Nextcloud, true).unwrap().unwrap().set
    };
    let set = said(
        "<o:user><d:href>principal:principals/users/a\u{202e}b</d:href><o:common-name>Eve\u{202e}</o:common-name><o:access><o:read/></o:access></o:user>\
         <o:user><d:href>principal:principals/users/cy</d:href><o:common-name>Cy\u{202e}\nBo</o:common-name><o:access><o:admin/></o:access></o:user><o:user/>",
    );
    assert_eq!(set.unknown, ["Eve", "?"]);
    assert_eq!(set.entries.len(), 1);
    assert_eq!((set.entries[0].who.shown(), set.entries[0].level(true), set.entries[0].unreadable), ("Cy Bo", Level::Custom, true));
    let many: String = (0..MAX_PERMISSIONS + 5)
        .map(|i| format!("<o:user><d:href>principal:principals/users/u{i}</d:href><o:access><o:read/></o:access></o:user>"))
        .collect();
    let set = said(&many);
    assert!(set.cut && set.entries.len() == MAX_PERMISSIONS && set.unwritable().is_some());
    // A property refused (404) isn't one: the server's other dialect is asked for.
    let refused = "<multistatus><response><href>/c/</href><propstat><prop><invite/></prop><status>HTTP/1.1 404 Not Found</status></propstat></response></multistatus>";
    assert_eq!(sharing_in(refused, Dialect::Nextcloud, true).unwrap(), None);
    for junk in ["", "<", "<multistatus/>", "<multistatus></multistatus>", &("<x>".repeat(500) + "</multistatus>")] {
        let _ = sharing_in(junk, Dialect::CalendarServer, true);
    }
    // What's written escapes what it's given, and a level the server doesn't have isn't sent.
    let odd = Who::Principal { href: "principal:principals/users/<a>&".into(), name: String::new(), address: String::new(), group: false };
    assert!(share_xml(Dialect::Nextcloud, "", &[at(odd.clone(), Level::Editor)], &[]).unwrap().contains("users/&lt;a&gt;&amp;<"));
    assert!(share_xml(Dialect::Nextcloud, "", &[at(odd, Level::FreeBusyTimeOnly)], &[]).is_err());
}

/// The people found are bounded, each once, a room or another server's junk left out.
#[test]
fn a_searchs_answer_is_bounded() {
    let item = |href: &str, name: &str, kind: &str| Item {
        href: href.into(),
        props: [("displayname".to_string(), name.to_string()), ("calendar-user-type".to_string(), kind.to_string())].into(),
        ..Default::default()
    };
    let mut items = vec![
        item("/p/principals/users/a/", "A", ""),
        item("/p/principals/users/a", "A again", ""),
        item("/p/principals/rooms/r/", "R", "ROOM"),
        item("/elsewhere/x/", "X", ""),
        item("/p/principals/users/", "All", ""),
    ];
    assert_eq!(sharees_in(&items, "/p/principals/users/me/").people.len(), 1);
    items.extend((0..MAX_SHAREES + 10).map(|i| item(&format!("/p/principals/users/u{i}/"), "U", "INDIVIDUAL")));
    let found = sharees_in(&items, "/p/principals/users/me/");
    assert!(found.more && found.people.len() == MAX_SHAREES);
}
