// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a file of the user's own Nextcloud looked for across all their folders (one
//! search at a time, the last one typed taking the place of the one that waits), the recent files
//! and the favorites, a server that has no search, the view last chosen, and the files chosen in
//! several folders attached together, with what was known of each.

use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, CloudEntry, Listing, MAX_LINKS, NO_SEARCH, Place, View};

use super::cloud_links::{allowed, cloud_jobs, ev, started};
use super::*;
use crate::{Listed, PATHS_MAX};

fn file(path: &str, size: u64) -> CloudEntry {
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    CloudEntry { path: path.into(), name, size: Some(size), shareable: true, writable: true, ..CloudEntry::default() }
}

/// The listings asked for: their ask and what they are of.
fn asked(s: &mut Session) -> Vec<(u64, Place)> {
    cloud_jobs(s)
        .into_iter()
        .map(|j| match j {
            cloud::Job::List { ask, of, .. } => (ask, of),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn answer(s: &mut Session, ask: u64, entries: Vec<CloudEntry>) {
    let result = Ok(Listing { path: "/".into(), entries, more: false });
    s.apply(ev(cloud::Event::Listed { ask, account: "sample".into(), result }));
}

fn look_for(s: &mut Session, text: &str) -> u64 {
    s.run("cloud.find", &json!({"account": "sample", "what": "name", "text": text})).unwrap()["ask"].as_u64().unwrap()
}

fn listed(s: &Session, of: &Place) -> Option<Listed> {
    s.cloud.listings.values().rev().find(|l| l.of == *of).cloned()
}

fn named(text: &str) -> Place {
    Place::Named(text.into())
}

/// Seven letters typed one after the other while the first search is on its way: two are asked,
/// not seven; and what comes is kept with what it answers, never as the answer to another.
#[test]
fn typing_fast_searches_twice_at_most() {
    let mut s = started("cloud-find-fast", allowed());
    let first = look_for(&mut s, "con");
    assert_eq!(asked(&mut s), [(first, named("con"))]);
    for text in ["cont", "contr", "contra", " contrat "] {
        look_for(&mut s, text);
    }
    assert!(asked(&mut s).is_empty(), "one at a time");
    assert!(listed(&s, &named("contr")).is_none(), "replaced while it waited");
    assert!(listed(&s, &named("contrat")).is_some_and(|l| l.listing.is_none() && l.error.is_none()), "waiting");
    answer(&mut s, first, vec![file("/Conseil.txt", 1)]);
    let next = asked(&mut s);
    let [(last, of)] = &next[..] else { panic!("{next:?}") };
    assert_eq!(*of, named("contrat"), "the last one typed goes");
    answer(&mut s, *last, vec![file("/a/Contrat.pdf", 9)]);
    // The first answered again, late: not one that is waited for.
    answer(&mut s, first, vec![file("/late.txt", 1)]);
    let contrat = listed(&s, &named("contrat")).and_then(|l| l.listing).unwrap();
    assert_eq!(contrat.entries[0].path, "/a/Contrat.pdf");
    assert!(listed(&s, &named("con")).and_then(|l| l.listing).is_none_or(|l| l.entries[0].path == "/Conseil.txt"));
    assert!(asked(&mut s).is_empty());
    // What is on its way typed again takes the place of what waits, and isn't asked twice.
    let ask = look_for(&mut s, "devis");
    look_for(&mut s, "devis 2");
    assert_eq!(look_for(&mut s, "devis"), ask);
    assert_eq!(asked(&mut s).len(), 1);
    answer(&mut s, ask, vec![]);
    assert!(asked(&mut s).is_empty(), "nothing more to ask");
    done(s);
}

/// An answer that never comes doesn't stop what is asked after it: past three minutes, the same
/// place or another search is asked for again.
#[test]
fn an_answer_lost_is_not_waited_for_for_ever() {
    let mut s = started("cloud-find-lost", allowed());
    let first = look_for(&mut s, "contrat");
    let folder = s.run("cloud.list", &json!({"account": "sample", "path": "/"})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(asked(&mut s).len(), 2);
    s.clock.now += 170;
    look_for(&mut s, "devis");
    assert_eq!(s.run("cloud.list", &json!({"account": "sample", "path": "/"})).unwrap()["ask"].as_u64(), Some(folder));
    assert!(asked(&mut s).is_empty(), "still waited for");
    s.clock.now += 20;
    assert!(s.cloud_lost(first) && s.cloud_lost(folder));
    let next = look_for(&mut s, "devis");
    assert!(next != first && asked(&mut s) == [(next, named("devis"))], "asked for all the same");
    let again = s.run("cloud.list", &json!({"account": "sample", "path": "/"})).unwrap()["ask"].as_u64().unwrap();
    assert!(again != folder && asked(&mut s).len() == 1);
    // The lost one after all: it's nobody's answer any more.
    answer(&mut s, first, vec![file("/late.txt", 1)]);
    assert!(listed(&s, &named("contrat")).is_none_or(|l| l.listing.is_none()));
    assert!(asked(&mut s).is_empty());
    answer(&mut s, next, vec![]);
    answer(&mut s, again, vec![]);
    assert!(s.cloud.asks.is_empty(), "nothing is waited for any more: {:?}", s.cloud.asks);
    done(s);
}

/// The account taken off while its search is on its way and another waits: the one that waits is
/// said not to go, and nothing is asked of its server any more.
#[test]
fn an_account_taken_off_meanwhile_is_asked_nothing() {
    let mut s = started("cloud-find-gone", allowed());
    let first = look_for(&mut s, "contrat");
    look_for(&mut s, "devis");
    assert_eq!(asked(&mut s).len(), 1);
    s.run("account.remove", &json!({"account": "sample"})).unwrap();
    cloud_jobs(&mut s);
    answer(&mut s, first, vec![file("/a.txt", 1)]);
    assert!(cloud_jobs(&mut s).is_empty(), "the one that waited doesn't go");
    assert!(listed(&s, &named("devis")).is_none_or(|l| l.error.is_some()), "and says so");
    assert!(s.run("cloud.find", &json!({"account": "sample", "what": "recent"})).is_err());
    done(s);
}

#[test]
fn a_search_too_short_or_junk_is_refused() {
    let mut s = started("cloud-find-short", allowed());
    for bad in [
        json!({"account": "sample", "what": "name", "text": "a"}),
        json!({"account": "sample", "what": "name", "text": " \u{0} "}),
        json!({"account": "sample", "what": "name", "text": "x".repeat(101)}),
        json!({"account": "sample", "what": "name"}),
        json!({"account": "sample", "what": "everything"}),
        json!({"account": "nobody", "what": "recent"}),
        json!({"what": "recent"}),
    ] {
        assert!(s.run("cloud.find", &bad).is_err(), "{bad}");
    }
    assert!(cloud_jobs(&mut s).is_empty());
    done(s);
}

/// The searches never push out the folder on screen, however many are typed; and a place asked
/// for again while it is on its way isn't asked twice.
#[test]
fn searches_leave_the_folder_shown_alone() {
    let mut s = started("cloud-find-evict", allowed());
    let folder = s.run("cloud.list", &json!({"account": "sample", "path": "/Plans"})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(s.run("cloud.list", &json!({"account": "sample", "path": "/Plans"})).unwrap()["ask"].as_u64(), Some(folder));
    assert_eq!(asked(&mut s).len(), 1, "asked once");
    answer(&mut s, folder, vec![file("/Plans/site.pdf", 1)]);
    for i in 0..30 {
        let ask = look_for(&mut s, &format!("plan {i}"));
        answer(&mut s, ask, vec![]);
    }
    assert!(listed(&s, &Place::Folder("/Plans".into())).is_some_and(|l| l.listing.is_some()), "still there");
    assert!(s.cloud.listings.len() <= 4, "{}", s.cloud.listings.len());
    for what in ["recent", "favorites"] {
        let ask = s.run("cloud.find", &json!({"account": "sample", "what": what})).unwrap()["ask"].as_u64().unwrap();
        assert_eq!(s.run("cloud.find", &json!({"account": "sample", "what": what})).unwrap()["ask"].as_u64(), Some(ask), "{what}");
    }
    assert_eq!(asked(&mut s).iter().map(|(_, of)| of.clone()).collect::<Vec<_>>()[30..], [Place::Recent, Place::Favorites]);
    done(s);
}

/// A server without a search is asked once: then the window knows, until the server is looked
/// at again (it may have been brought up to date).
#[test]
fn a_server_without_a_search_is_remembered() {
    let mut s = started("cloud-find-none", allowed());
    assert!(s.cloud_searches("sample"));
    let ask = look_for(&mut s, "contrat");
    asked(&mut s);
    s.apply(ev(cloud::Event::Listed { ask, account: "sample".into(), result: Err(NextcloudError::Failed(NO_SEARCH.into())) }));
    assert!(!s.cloud_searches("sample"));
    let again = s.run("cloud.find", &json!({"account": "sample", "what": "name", "text": "contrat"}));
    assert!(matches!(&again, Err(CmdError::Disabled(_))), "{again:?}");
    assert!(s.run("cloud.find", &json!({"account": "sample", "what": "recent"})).is_err());
    assert!(cloud_jobs(&mut s).is_empty());
    assert!(s.run("cloud.list", &json!({"account": "sample", "path": "/"})).is_ok(), "the folders are still there");
    // Asked all the same when the user says so: it may have been a proxy's answer. Its recent files
    // are there again once it answers.
    let again = json!({"account": "sample", "what": "name", "text": "contrat", "again": true});
    let ask = s.run("cloud.find", &again).unwrap()["ask"].as_u64().unwrap();
    s.apply(ev(cloud::Event::Listed { ask, account: "sample".into(), result: Err(NextcloudError::Failed(NO_SEARCH.into())) }));
    assert!(!s.cloud_searches("sample"), "it still has none");
    let ask = s.run("cloud.find", &again).unwrap()["ask"].as_u64().unwrap();
    answer(&mut s, ask, vec![]);
    assert!(s.cloud_searches("sample"));
    let ask = look_for(&mut s, "contrat");
    s.apply(ev(cloud::Event::Listed { ask, account: "sample".into(), result: Err(NextcloudError::Failed(NO_SEARCH.into())) }));
    super::cloud_links::signed_in(&mut s, allowed());
    assert!(s.cloud_searches("sample"));
    assert!(s.run("cloud.find", &json!({"account": "sample", "what": "recent"})).is_ok());
    // A search that failed for another reason is tried again.
    let ask = look_for(&mut s, "devis");
    s.apply(ev(cloud::Event::Listed { ask, account: "sample".into(), result: Err(NextcloudError::Network("cut".into())) }));
    assert!(s.cloud_searches("sample"));
    done(s);
}

#[test]
fn the_view_last_chosen_is_kept() {
    let mut s = started("cloud-view", allowed());
    assert_eq!(s.prefs.cloud_view, View::Recent, "the recent files the first time");
    s.run("cloud.view", &json!({"view": "favorites"})).unwrap();
    assert_eq!(s.prefs.cloud_view, View::Favorites);
    assert!(s.run("cloud.view", &json!({"view": "junk"})).is_err());
    let mut kept: Value = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(kept["cloudView"], "favorites");
    for junk in [json!("elsewhere"), json!(7), json!({"a": []}), Value::Null] {
        kept["cloudView"] = junk;
        assert_eq!(serde_json::from_value::<crate::Prefs>(kept.clone()).unwrap().cloud_view, View::Recent, "junk is the first view");
    }
    done(s);
}

/// Two files chosen in two folders go together, each with its size and its rights, though many
/// folders were looked through in between.
#[test]
fn files_of_two_folders_are_attached_together() {
    let mut s = started("cloud-two-folders", allowed());
    let list = |s: &mut Session, path: &str, entries: Vec<CloudEntry>| {
        let ask = s.run("cloud.list", &json!({"account": "sample", "path": path})).unwrap()["ask"].as_u64().unwrap();
        answer(s, ask, entries);
    };
    list(&mut s, "/A", vec![CloudEntry { writable: false, ..file("/A/one.pdf", 1_111) }]);
    s.run("cloud.pick", &json!({"account": "sample", "paths": ["/A/one.pdf"]})).unwrap();
    for i in 0..20 {
        list(&mut s, &format!("/F{i}"), vec![]);
    }
    let ask = look_for(&mut s, "two");
    answer(&mut s, ask, vec![file("/B/two.pdf", 2_222), CloudEntry { shareable: false, ..file("/B/secret.pdf", 3) }]);
    s.run("cloud.pick", &json!({"account": "sample", "paths": ["/A/one.pdf", "/B/two.pdf"]})).unwrap();
    for i in 0..20 {
        list(&mut s, &format!("/G{i}"), vec![]);
    }
    cloud_jobs(&mut s);
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/A/one.pdf", "/B/two.pdf"], "as": "link"})).unwrap();
    let links = &s.compose.as_ref().unwrap().links;
    let said: Vec<_> = links.iter().map(|l| (l.name.as_str(), l.size, l.writable)).collect();
    assert_eq!(said, [("one.pdf", Some(1_111), false), ("two.pdf", Some(2_222), true)]);
    assert_eq!(cloud_jobs(&mut s).len(), 2);
    // A path nothing told of is let be, as is a list too long.
    s.run("cloud.pick", &json!({"account": "sample", "paths": ["/never/seen.pdf"]})).unwrap();
    assert!(s.run("cloud.pick", &json!({"account": "sample", "paths": vec!["/x"; PATHS_MAX + 1]})).is_err());
    assert!(s.run("cloud.pick", &json!({"account": "sample", "paths": "junk"})).is_err());
    done(s);
}

/// Fifty copies at once at most; a message still holds twenty links.
#[test]
fn fifty_files_at_once_and_twenty_links() {
    assert_eq!(PATHS_MAX, 50);
    let mut s = started("cloud-fifty", allowed());
    let paths: Vec<String> = (0..PATHS_MAX).map(|i| format!("/f{i}.txt")).collect();
    let links = s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths[..=MAX_LINKS], "as": "link"}));
    assert!(matches!(&links, Err(CmdError::Disabled(_))), "{links:?}");
    assert_eq!(s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths, "as": "copy"})).unwrap()["copies"], 50);
    let more: Vec<String> = (0..=PATHS_MAX).map(|i| format!("/g{i}.txt")).collect();
    assert!(s.run("compose.attachCloud", &json!({"account": "sample", "paths": more, "as": "copy"})).is_err());
    done(s);
}
