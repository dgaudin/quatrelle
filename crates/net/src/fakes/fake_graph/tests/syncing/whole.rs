// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A folder that keeps every message (as the app keeps them all, or those of a time) asks only
//! what changed too: listed whole at every sync and every start, it was half an hour for 57,000
//! messages.

use quatrelle_store::Store;

use super::delta::{inbox_of, listing, options, signed_in, subjects, sync};
use super::*;
use crate::jmap::State;
use crate::sync::SyncOptions;

type Signed = (crate::graph::Client, State, Store);

const ALL: usize = usize::MAX;

/// An Inbox of `n` messages, a second apart, `Note 1` the oldest; the server and its id.
fn big_inbox(n: u32) -> (Server, String) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    for i in 1..=n {
        let at = format!("2024-05-01T{:02}:{:02}:{:02}Z", i / 3600, i / 60 % 60, i % 60);
        d.deliver(&inbox, &mail(&format!("Note {i}"), &format!("n{i}")), false, &at);
    }
    (serve(d), inbox)
}

/// Whether a request began a delta round (not its next page, nor a link).
fn begins(call: &str) -> bool {
    call.contains("/messages/delta?$select=")
}

fn seen_of(store: &Store, subject: &str) -> Option<bool> {
    store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == subject).map(|m| m.flags.seen)
}

/// Every message kept, stopped once the list took more `stop_at` times: how many messages the
/// list had each time, with its newest, and the requests made.
fn sync_seen(server: &Server, (c, st, store): &mut Signed, stop_at: usize) -> (Vec<(usize, String)>, Vec<String>) {
    server.data.lock().unwrap().calls.clear();
    let mut lists = Vec::new();
    let r = crate::graph::sync_folder_then(c, st, store, "a1", "INBOX", &options(ALL), &mut |_| {
        let list = subjects(store);
        lists.push((list.len(), list.first().cloned().unwrap_or_default()));
        lists.len() < stop_at
    });
    assert_eq!(r.is_err(), lists.len() >= stop_at, "{r:?}");
    (lists, server.data.lock().unwrap().calls.clone())
}

/// Its first round is the whole folder, with no date to filter by nor a message to skip to; then
/// what changed is asked, and nothing else.
#[test]
fn keep_all_messages_asks_only_what_changed_too() {
    let (server, inbox, _, ids) = inbox_of(4);
    let mut s = signed_in(&server, "graph-whole-all");
    let (first, calls) = sync(&server, &mut s, ALL);
    assert_eq!((first.new, first.total), (4, 4), "{calls:?}");
    assert!(calls.iter().any(|c| begins(c) && !c.contains("receivedDateTime%20ge")), "unfiltered: {calls:?}");
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "{calls:?}");
    assert!(s.1.deltas.contains_key(&inbox), "its link kept");
    {
        let mut d = server.data.lock().unwrap();
        d.messages.retain(|m| m.id != ids[0]);
        d.deliver(&inbox, &mail("Fresh", "fresh"), false, "2024-04-01T09:00:00Z");
    }
    let (r, calls) = sync(&server, &mut s, ALL);
    assert_eq!((r.new, r.removed), (1, 1), "{calls:?}");
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "not listed again: {calls:?}");
    assert_eq!(subjects(&s.2), ["Fresh", "Note 3", "Note 2", "Note 1"]);
    let (quiet, calls) = sync(&server, &mut s, ALL);
    assert!(!quiet.touched(), "{quiet:?}");
    assert_eq!(calls.len(), 2, "what changed, and the counts: {calls:?}");
}

/// A list kept from before, all its messages numbered: the link its first round ends with is on
/// disk, and the next start asks what changed.
#[test]
fn the_link_of_a_folder_with_nothing_new_is_there_at_the_next_start() {
    let (server, inbox, _, _) = inbox_of(4);
    let mut s = signed_in(&server, "graph-whole-start");
    server.data.lock().unwrap().delta_refused = true;
    sync(&server, &mut s, ALL);
    s.1.save(&s.2, "a1").unwrap();
    server.data.lock().unwrap().delta_refused = false;
    s.1 = State::load(&s.2, "a1").unwrap();
    let (r, calls) = sync(&server, &mut s, ALL);
    assert!(!r.touched() && calls.iter().any(|c| begins(c)), "{r:?} {calls:?}");
    s.1.save(&s.2, "a1").unwrap();
    s.1 = State::load(&s.2, "a1").unwrap();
    assert!(s.1.deltas.contains_key(&inbox), "its link kept");
    let (_, calls) = sync(&server, &mut s, ALL);
    assert_eq!(calls.len(), 2, "what changed, and the counts: {calls:?}");
}

/// Mail kept for a time, every message of it (the app's own way): few enough for a delta query
/// asked by date, only they are asked for; older mail never comes in, and goes as it ages.
#[test]
fn every_message_of_a_time_asks_only_what_changed() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap();
    let day = |i: i64| crate::ews_pim::utc(now - i * 86_400 - 60);
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    for i in 0..12 {
        d.deliver(&inbox, &mail(&format!("Day {i}"), &format!("d{i}")), false, &day(i));
    }
    let server = serve(d);
    let mut s = signed_in(&server, "graph-whole-time");
    let run = |s: &mut Signed, days: u32| {
        server.data.lock().unwrap().calls.clear();
        let opts = SyncOptions { since_days: days, ..options(ALL) };
        let r = crate::graph::sync_folder(&s.0, &mut s.1, &s.2, "a1", "INBOX", &opts).unwrap();
        (r, server.data.lock().unwrap().calls.clone())
    };
    let (_, calls) = run(&mut s, 10);
    assert_eq!(subjects(&s.2).len(), 10);
    assert!(calls.iter().any(|c| begins(c) && c.contains("receivedDateTime%20ge")), "asked by date: {calls:?}");
    let old = {
        let mut d = server.data.lock().unwrap();
        d.messages.retain(|m| !String::from_utf8_lossy(&m.raw).contains("Subject: Day 3\r"));
        d.deliver(&inbox, &mail("Fresh", "fresh"), false, &day(0));
        d.deliver(&inbox, &mail("Moved in, old", "old"), false, &day(30))
    };
    let (r, calls) = run(&mut s, 10);
    assert_eq!((r.new, r.removed, calls.len()), (1, 1, 2), "{calls:?}");
    // Less time kept: what's older goes, and only what changed is asked.
    let (r, calls) = run(&mut s, 5);
    assert_eq!((r.removed, subjects(&s.2).len(), calls.len()), (5, 5, 2), "{r:?} {calls:?}");
    // More: asked for again.
    let (_, calls) = run(&mut s, 40);
    assert!(calls.iter().any(|c| begins(c)), "{calls:?}");
    assert_eq!(subjects(&s.2).len(), 13);
    assert!(s.1.known(&old).is_some());
}

/// The whole folder said by its round, only the mail of the time kept comes in, then and as
/// what changed is asked (a delta query asked by date wouldn't say more than 5,000).
#[test]
fn a_whole_folders_round_leaves_out_mail_older_than_the_time_kept() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap();
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    for i in 0..5_001 {
        d.deliver(&inbox, &mail(&format!("New {i}"), &format!("n{i}")), false, &crate::ews_pim::utc(now - 3_600 - i));
    }
    for i in 0..3 {
        d.deliver(&inbox, &mail(&format!("Old {i}"), &format!("o{i}")), false, "2020-05-01T09:00:00Z");
    }
    let server = serve(d);
    let mut s = signed_in(&server, "graph-whole-time-many");
    let opts = SyncOptions { since_days: 5, ..options(ALL) };
    let run = |s: &mut Signed| {
        server.data.lock().unwrap().calls.clear();
        let r = crate::graph::sync_folder(&s.0, &mut s.1, &s.2, "a1", "INBOX", &opts).unwrap();
        (r, server.data.lock().unwrap().calls.clone())
    };
    let (_, calls) = run(&mut s);
    assert!(calls.iter().any(|c| begins(c) && !c.contains("receivedDateTime%20ge")), "the whole folder: {:?}", calls.first());
    let list = subjects(&s.2);
    assert_eq!((list.len(), list.iter().filter(|l| l.starts_with("Old")).count()), (5_001, 0));
    // An old message changed elsewhere is said, and stays out.
    server.data.lock().unwrap().messages.iter_mut().rev().take(1).for_each(|m| m.read = true);
    let (r, calls) = run(&mut s);
    assert_eq!((r.new, calls.len(), subjects(&s.2).len()), (0, 2, 5_001), "{r:?} {calls:?}");
}

/// Asked to keep fewer after every message, the folder is listed again: the link of the whole
/// folder, asked, would keep every message it had.
#[test]
fn keeping_fewer_after_keep_all_messages_lists_the_window_again() {
    let (server, inbox, _, _) = inbox_of(4);
    let mut s = signed_in(&server, "graph-whole-then-fewer");
    sync(&server, &mut s, ALL);
    let link = s.1.deltas.get(&inbox).cloned();
    let (r, calls) = sync(&server, &mut s, 2);
    assert_eq!(r.removed, 2, "{calls:?}");
    assert_eq!(subjects(&s.2), ["Note 3", "Note 2"]);
    assert!(calls.iter().any(|c| c.contains("receivedDateTime%20ge")), "a filtered first round: {calls:?}");
    assert_ne!(s.1.deltas.get(&inbox), link.as_ref(), "a new link");
}

/// A sync that keeps more, and stops after the new list is saved, leaves no link of the smaller
/// window to ask: a change to an older message shows at the next. (On disk neither: the app
/// closed there, its next start asks for every message, not what changed in the newest.)
#[test]
fn a_link_of_a_smaller_window_is_never_asked_for_every_message() {
    let (server, inbox, _, ids) = inbox_of(6);
    let mut s = signed_in(&server, "graph-whole-widened");
    // Every message numbered already.
    server.data.lock().unwrap().delta_refused = true;
    sync(&server, &mut s, ALL);
    server.data.lock().unwrap().delta_refused = false;
    s.1.delta_refused = false;
    sync(&server, &mut s, 3);
    s.1.save(&s.2, "a1").unwrap();
    let on_disk = State::load(&s.2, "a1").unwrap();
    assert!(on_disk.deltas.contains_key(&inbox));
    sync(&server, &mut s, ALL);
    assert_eq!(subjects(&s.2).len(), 6, "the new list saved");
    // The state's not: what's on disk is what was there.
    s.1 = on_disk;
    server.data.lock().unwrap().messages.iter_mut().filter(|m| m.id == ids[0]).for_each(|m| m.read = true);
    sync(&server, &mut s, ALL);
    assert_eq!(seen_of(&s.2, "Note 0"), Some(true), "the oldest read elsewhere");
}

/// A download that fails after the round doesn't have the whole folder said again.
#[test]
fn a_failed_download_after_the_round_keeps_its_link() {
    let (server, _, _, ids) = inbox_of(6);
    let mut s = signed_in(&server, "graph-whole-download");
    server.data.lock().unwrap().unreadable = ids;
    let (c, st, store) = &mut s;
    let opts = SyncOptions { window: ALL, prefetch: 10, ..Default::default() };
    assert!(crate::graph::sync_folder(c, st, store, "a1", "INBOX", &opts).is_err(), "its downloads failed");
    assert_eq!(subjects(store).len(), 6);
    server.data.lock().unwrap().unreadable.clear();
    let (_, calls) = sync(&server, &mut s, ALL);
    assert!(!calls.iter().any(|c| begins(c)), "{calls:?}");
}

/// A new message whose headers the server is too busy to give, past every retry, is listed from
/// what the listing said of it: the link goes past it, and no later round would say it again.
#[test]
fn a_new_message_the_server_is_too_busy_to_give_is_listed_still() {
    let (server, _, _, _) = inbox_of(2);
    let mut s = signed_in(&server, "graph-delta-busy-headers");
    server.data.lock().unwrap().at_once = Some(0);
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!(r.new, 2, "{calls:?}");
    server.data.lock().unwrap().at_once = None;
    let (quiet, _) = sync(&server, &mut s, 1000);
    assert!(!quiet.touched(), "{quiet:?}");
    assert_eq!(subjects(&s.2), ["Note 1", "Note 0"]);
}

/// The first sync of a big folder shows its newest at once, and the rest as they come: nothing
/// showed till all of it was read.
#[test]
fn a_whole_folders_first_round_shows_as_it_comes() {
    let (server, inbox) = big_inbox(3500);
    let mut s = signed_in(&server, "graph-whole-shown");
    let (lists, calls) = sync_seen(&server, &mut s, ALL);
    assert_eq!(lists.first(), Some(&(1000, "Note 3500".to_string())), "the newest first");
    let counts: Vec<usize> = lists.iter().map(|l| l.0).collect();
    assert!(counts.iter().any(|n| (1001..3500).contains(n)), "some of the rest on the way: {counts:?}");
    assert_eq!(subjects(&s.2).len(), 3500);
    assert_eq!(calls.iter().filter(|c| begins(c)).count(), 1);
    assert!(s.1.deltas.contains_key(&inbox), "its link kept");
    let (_, calls) = sync(&server, &mut s, ALL);
    assert_eq!(calls.len(), 2, "then what changed, and the counts: {calls:?}");
}

/// One stopped on the way keeps what came and goes on from there, taking out what left the
/// server meanwhile; the marks made meanwhile stay.
#[test]
fn a_whole_folders_round_stopped_goes_on_from_there() {
    let (server, inbox) = big_inbox(3500);
    let mut s = signed_in(&server, "graph-whole-stopped");
    let (lists, first) = sync_seen(&server, &mut s, 2);
    let came = lists.last().map_or(0, |l| l.0);
    assert!((1000..3500).contains(&came), "stopped on the way: {lists:?}");
    assert!(!s.1.deltas.contains_key(&inbox), "no link yet");
    {
        let mut d = server.data.lock().unwrap();
        d.messages.remove(0);
        d.messages.iter_mut().rev().take(1).for_each(|m| m.read = true);
    }
    let mut fs = s.2.load_folder("a1", "INBOX").unwrap();
    fs.messages.iter_mut().take(1).for_each(|m| m.flags.seen = true);
    s.2.save_folder("a1", "INBOX", &fs).unwrap();
    let (_, rest) = sync_seen(&server, &mut s, ALL);
    assert!(!rest.iter().any(|c| begins(c) || listing(c)), "not begun again: {rest:?}");
    let pages = |calls: &[String]| calls.iter().filter(|c| c.contains("/messages/delta?")).count();
    assert_eq!(pages(&first) + pages(&rest), 70, "each page of 50 once");
    assert_eq!(seen_of(&s.2, "Note 3500"), Some(true), "no old mark put back");
    sync(&server, &mut s, ALL);
    assert_eq!(subjects(&s.2).len(), 3499, "all but the one gone meanwhile");
}

/// The connection lost on the way (here the server failing): what came is kept, and gone on with;
/// and by another connection of the account's, as the app reads folders.
#[test]
fn a_whole_folders_round_that_failed_goes_on_from_there() {
    let (server, _) = big_inbox(3500);
    let mut s = signed_in(&server, "graph-whole-failed");
    let numbering = s.1.numbering();
    let mut reader = s.1.reserve(1_000_000, &numbering);
    server.data.lock().unwrap().delta_stops_at = Some(3000);
    assert!(crate::graph::sync_folder(&s.0, &mut reader, &s.2, "a1", "INBOX", &options(ALL)).is_err());
    assert!(subjects(&s.2).len() == 3_000, "what came is kept: {}", subjects(&s.2).len());
    s.1.absorb(reader);
    server.data.lock().unwrap().delta_stops_at = None;
    let (_, calls) = sync(&server, &mut s, ALL);
    assert!(!calls.iter().any(|c| begins(c)), "not begun again: {calls:?}");
    assert_eq!(subjects(&s.2).len(), 3500);
}

/// The folder's list cleared since the round stopped, or its place no longer known there: begun
/// again.
#[test]
fn a_round_stopped_on_the_way_is_begun_again_when_it_cant_go_on() {
    let (server, _) = big_inbox(3500);
    let mut s = signed_in(&server, "graph-whole-cleared");
    sync_seen(&server, &mut s, 2);
    s.2.clear_folder("a1", "INBOX").unwrap();
    let (_, calls) = sync_seen(&server, &mut s, 2);
    assert!(calls.iter().any(|c| begins(c)), "{calls:?}");
    server.data.lock().unwrap().forget_rounds();
    let (_, calls) = sync_seen(&server, &mut s, ALL);
    assert!(calls.iter().any(|c| begins(c)), "{calls:?}");
    assert_eq!(subjects(&s.2).len(), 3500);
    assert!(!s.1.delta_refused);
}

/// The app closed on the way: the part it had is no list to ask what changed of, even with a link
/// of the whole folder from before on disk.
#[test]
fn a_part_of_a_folder_is_never_taken_for_the_whole() {
    let (server, _) = big_inbox(3500);
    let mut s = signed_in(&server, "graph-whole-part");
    sync(&server, &mut s, ALL);
    s.1.save(&s.2, "a1").unwrap();
    s.2.clear_folder("a1", "INBOX").unwrap();
    sync_seen(&server, &mut s, 2);
    s.1 = State::load(&s.2, "a1").unwrap();
    let (_, calls) = sync(&server, &mut s, ALL);
    assert!(calls.iter().any(|c| begins(c)), "{calls:?}");
    assert_eq!(subjects(&s.2).len(), 3500);
}

/// What a whole folder's newest, listed first, changed is told of when the server then refuses
/// its round and the folder is listed whole.
#[test]
fn what_changed_before_a_refused_round_is_told_of() {
    let (server, inbox) = big_inbox(1100);
    let mut s = signed_in(&server, "graph-whole-refused");
    sync(&server, &mut s, ALL);
    s.1.drop_delta(&inbox);
    {
        let mut d = server.data.lock().unwrap();
        d.delta_refused = true;
        d.messages.iter_mut().rev().take(1).for_each(|m| m.read = true);
    }
    let (r, _) = sync(&server, &mut s, ALL);
    assert_eq!((r.new, r.changed, r.total), (0, 1, 1100), "{r:?}");
}

/// The worker, reading folders on connections of their own as the app does, shows a big one as it
/// comes, and then asks only what changed.
#[test]
fn the_worker_shows_a_big_folder_as_it_comes_then_asks_what_changed() {
    let (server, _) = big_inbox(2500);
    server.data.lock().unwrap().folder("Projects", None, None);
    let store = crate::fake::store("graph-whole-worker");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    (pool.opts.parallel, pool.opts.window, pool.opts.prefetch) = (2, ALL, 0);
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(TOKEN)) });
    let mut told = 0;
    until(&pool, "online", |e| {
        told += usize::from(matches!(e, Event::FolderSynced { folder, .. } | Event::FolderChanged { folder, .. } if folder == "INBOX"));
        matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. })
    });
    assert!(told >= 2, "told {told} times");
    eventually("the whole Inbox", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.len() == 2500));
    server.data.lock().unwrap().calls.clear();
    pool.submit(Job::SyncAll { account: "a1".into() });
    eventually("asked what changed", || server.data.lock().unwrap().calls.iter().any(|c| c.contains("$deltatoken=")));
    let calls = server.data.lock().unwrap().calls.clone();
    assert!(!calls.iter().any(|c| listing(c) || begins(c)), "{calls:?}");
    pool.submit(Job::Remove { account: "a1".into() });
}
