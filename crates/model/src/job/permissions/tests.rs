// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a folder's permissions: levels and their rights, the summary before a write, and
//! what the server didn't do.

use super::*;

fn user(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

fn entry(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

#[test]
fn each_level_is_its_rights_and_back() {
    for calendar in [false, true] {
        for &l in Level::named(calendar) {
            let r = l.rights().expect("a named level has rights");
            assert_eq!(Level::of(&r, calendar), l, "{l:?}");
            assert_eq!(Level::from_ews(l.ews()), Some(l));
            assert_eq!(Level::from_name(serde_json::to_value(l).unwrap().as_str().unwrap()), Some(l));
        }
    }
    // Every level's rights tell it apart from the others.
    let all: std::collections::HashSet<Rights> = Level::CALENDAR.iter().filter_map(|l| l.rights()).collect();
    assert_eq!(all.len(), Level::CALENDAR.len());
    // A calendar's availability isn't a level of another folder: there it's Custom.
    let busy = Level::FreeBusyTimeOnly.rights().unwrap();
    assert_eq!(Level::of(&busy, false), Level::Custom);
    assert_eq!(Level::of(&busy, true), Level::FreeBusyTimeOnly);
    // An owner who isn't the folder's contact: no level is that.
    let r = Rights { folder_contact: false, ..Level::Owner.rights().unwrap() };
    assert_eq!(Level::of(&r, true), Level::Custom);
    assert_eq!(Level::Custom.rights(), None);
    assert_eq!(Level::from_ews(" Reviewer "), Some(Level::Reviewer));
    assert_eq!(Level::from_ews("Sometimes"), None);
    assert_eq!(Level::from_name("publishingEditor"), Some(Level::PublishingEditor));
    assert_eq!(Level::from_name("Owner"), None);
}

#[test]
fn everyone_is_warned_about_past_the_usual() {
    let calendar = [entry(Who::Default, Level::FreeBusyTimeOnly), entry(Who::Anonymous, Level::None)];
    assert!(everyone_widened(true, &calendar).is_empty());
    let calendar = [
        entry(Who::Default, Level::Reviewer),
        entry(Who::Anonymous, Level::FreeBusyTimeAndSubjectAndLocation),
        entry(user("a@x.example"), Level::Owner),
    ];
    assert_eq!(everyone_widened(true, &calendar), [Who::Default, Who::Anonymous]);
    // In another folder, the least is nothing at all.
    assert_eq!(everyone_widened(false, &[entry(Who::Default, Level::Contributor)]), [Who::Default]);
    assert!(everyone_widened(false, &[entry(Who::Default, Level::None)]).is_empty());
}

#[test]
fn the_summary_says_what_a_write_changes() {
    let read = PermissionSet {
        calendar: true,
        entries: vec![
            entry(Who::Default, Level::FreeBusyTimeOnly),
            entry(user("Anne@X.example"), Level::Reviewer),
            entry(user("bo@x.example"), Level::Editor),
        ],
        unknown: vec!["S-1-5-21-9".into()],
        cut: false,
        terms: None,
    };
    // Nothing changed: nothing to say (not even the unknown entries).
    assert!(permission_changes(&read, &read.entries).is_empty());
    let wanted =
        vec![entry(Who::Default, Level::Reviewer), entry(user("anne@x.example"), Level::Reviewer), entry(user("cy@x.example"), Level::Author)];
    let c = permission_changes(&read, &wanted);
    assert_eq!(
        c,
        [
            PermissionChange::Changed { who: Who::Default, from: Level::FreeBusyTimeOnly, to: Level::Reviewer },
            PermissionChange::Added { who: user("cy@x.example"), level: Level::Author },
            PermissionChange::Removed { who: user("bo@x.example"), level: Level::Editor },
            PermissionChange::Unknown { count: 1 },
        ]
    );
}

#[test]
fn a_set_that_cant_go_back_whole_says_why() {
    let mut set = PermissionSet { entries: vec![entry(Who::Default, Level::None), entry(user("a@x.example"), Level::Author)], ..Default::default() };
    assert_eq!(set.unwritable(), None);
    set.entries.push(entry(user("A@x.example"), Level::Reviewer));
    assert!(set.unwritable().is_some_and(|w| w.contains("twice")));
    set.entries.pop();
    set.entries.push(entry(Who::User { address: String::new(), name: "Someone".into(), sid: String::new() }, Level::Reviewer));
    assert!(set.unwritable().is_some_and(|w| w.contains("no address")));
    set.entries.pop();
    set.cut = true;
    assert!(set.unwritable().is_some_and(|w| w.contains("more people")));
}

#[test]
fn the_gaps_are_what_the_server_didnt_do() {
    let before =
        PermissionSet { entries: vec![entry(Who::Default, Level::None), entry(user("gone@x.example"), Level::Editor)], ..Default::default() };
    let asked = vec![entry(Who::Default, Level::None), entry(user("anne@x.example"), Level::Editor), entry(user("nobody@x.example"), Level::None)];
    // All done (someone given nothing may be left out).
    let got = PermissionSet { entries: vec![entry(Who::Default, Level::None), entry(user("ANNE@x.example"), Level::Editor)], ..Default::default() };
    assert!(permission_gaps(&asked, &before, &got).is_empty());
    // The server gave less, kept someone taken off, and lists another address.
    let got = PermissionSet {
        entries: vec![
            entry(Who::Default, Level::None),
            entry(user("anne@x.example"), Level::Reviewer),
            entry(user("gone@x.example"), Level::Editor),
            entry(user("a.other@x.example"), Level::Author),
        ],
        ..Default::default()
    };
    assert_eq!(
        permission_gaps(&asked, &before, &got),
        [
            PermissionGap::Other { who: user("anne@x.example"), asked: Level::Editor, got: Level::Reviewer },
            PermissionGap::Kept { who: user("gone@x.example"), level: Level::Editor },
            PermissionGap::Extra { who: user("a.other@x.example"), level: Level::Author },
        ]
    );
    // Default missing from what came back is said.
    let got = PermissionSet { entries: vec![entry(user("anne@x.example"), Level::Editor)], ..Default::default() };
    assert_eq!(permission_gaps(&asked, &before, &got), [PermissionGap::Missing { who: Who::Default, asked: Level::None }]);
}

#[test]
fn whom_an_entry_is_for_is_told_apart_and_shown() {
    assert_eq!(user("A@X.example").key(), user("a@x.example").key());
    let sid = Who::User { address: String::new(), name: "Old".into(), sid: "S-1-5".into() };
    assert_eq!(sid.key(), "sid:S-1-5");
    assert!(sid.writable() && sid.shown() == "Old" && sid.address().is_none());
    let named = Who::User { address: String::new(), name: "Only a name".into(), sid: String::new() };
    assert!(!named.writable());
    assert!(Who::Default.is_everyone() && Who::Anonymous.writable());
    assert!(!Who::External { identity: String::new() }.writable());
    // Kept as a command gives it.
    let p = entry(user("a@x.example"), Level::Author);
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Permission>(&text).unwrap(), p);
    let f = PermissionFolder::Calendar { id: "ews:calendar".into() };
    assert!(f.is_calendar() && f.kind() == "calendar");
    assert_eq!(
        serde_json::from_str::<PermissionFolder>(r#"{"kind":"mail","path":"Inbox"}"#).unwrap(),
        PermissionFolder::Mail { path: "Inbox".into() }
    );
}

fn found(href: &str, group: bool) -> Who {
    Who::Principal { href: href.into(), name: "Zoé".into(), address: "zoe@x.example".into(), group }
}

/// A server that takes people one by one hears of those who change, and of nobody else.
#[test]
fn people_are_written_one_by_one() {
    let (zoe, team) = (found("principal:users/zoe", false), found("principal:groups/team", true));
    assert_ne!(zoe.key(), team.key());
    let kept = entry(user("kept@x.example"), Level::Reviewer);
    let read = PermissionSet {
        calendar: true,
        entries: vec![kept.clone(), entry(zoe.clone(), Level::Reviewer), entry(team.clone(), Level::Editor)],
        ..Default::default()
    };
    assert_eq!(permission_steps(&read, &read.entries), (vec![], vec![]));
    let new = entry(user("new@x.example"), Level::Reviewer);
    let wanted = [kept, entry(zoe, Level::Editor), new.clone()];
    let (given, off) = permission_steps(&read, &wanted);
    assert_eq!(given, [wanted[1].clone(), new]);
    assert_eq!(off, [team]);
}

#[test]
fn each_server_gives_its_own_levels() {
    let (zoe, me) = (user("zoe@x.example"), user("me@x.example"));
    let exchange = PermissionSet { calendar: true, ..Default::default() };
    assert_eq!(exchange.levels_for(&zoe), Level::CALENDAR);
    assert!(exchange.removable(&zoe) && !exchange.removable(&Who::Default) && !exchange.is_public());
    let terms = Terms {
        levels: vec![Level::Editor, Level::Reviewer],
        public: true,
        own_levels: [(me.key(), vec![Level::Reviewer])].into(),
        fixed: [me.key()].into(),
        ..Default::default()
    };
    let dav = PermissionSet { calendar: true, terms: Some(terms), ..Default::default() };
    assert_eq!(dav.levels_for(&zoe), [Level::Editor, Level::Reviewer]);
    assert_eq!(dav.levels_for(&me), [Level::Reviewer]);
    assert!(dav.removable(&zoe) && !dav.removable(&me) && dav.is_public());
    let text = serde_json::to_string(&dav).unwrap();
    assert_eq!(serde_json::from_str::<PermissionSet>(&text).unwrap(), dav);
}

/// A delegate's rights are told apart from an editor's, and what was kept before roles still reads.
#[test]
fn a_delegate_is_not_an_editor() {
    let delegate = Level::Delegate.rights().unwrap();
    assert_eq!(Level::of(&delegate, true), Level::Delegate);
    assert_eq!(Level::of(&Level::DelegateWithPrivate.rights().unwrap(), true), Level::DelegateWithPrivate);
    assert_eq!(Level::of(&Rights { role: Role::Unknown, ..Level::Editor.rights().unwrap() }, true), Level::Custom);
    let mut old = serde_json::to_value(Level::Editor.rights().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("role");
    assert_eq!(serde_json::from_value::<Rights>(old).unwrap(), Level::Editor.rights().unwrap());
}

/// A public link, or someone who can no longer be taken off, since: another set than the one the
/// summary was made on; whether someone accepted meanwhile isn't.
#[test]
fn a_set_holds_while_its_terms_do() {
    let terms = |public, fixed: &[&str], replied: bool| {
        let who = user("ana@studio.example");
        let mut terms = Terms { levels: vec![Level::Reviewer], public, fixed: fixed.iter().map(|k| k.to_string()).collect(), ..Default::default() };
        if replied {
            terms.replies.insert(who.key(), ShareReply::Waiting);
        }
        PermissionSet { calendar: true, entries: vec![entry(who, Level::Reviewer)], terms: Some(terms), ..Default::default() }
    };
    let seen = terms(false, &[], true);
    assert!(seen.same_as(&terms(false, &[], false)));
    assert!(!seen.same_as(&terms(true, &[], true)), "a public link");
    assert!(!terms(true, &[], true).same_as(&seen), "one taken away");
    assert!(!seen.same_as(&terms(false, &["ana"], true)));
}
