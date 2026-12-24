// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Issue #460: a Microsoft 365 folder brought up to date by Graph's delta queries: after its
//! first sync (which lists its newest window and keeps a first delta round's link), a sync asks
//! what changed since the last one, not the whole window again (minutes at each start on a big
//! mailbox).

use quatrelle_store::Store;

use super::*;

/// A server whose Inbox holds `n` messages, a day apart (`Note 0` the oldest), and a folder
/// beside it: the server, the Inbox's id, the other's and the messages'.
pub(super) fn inbox_of(n: u32) -> (Server, String, String, Vec<String>) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let other = d.folder("Kept", None, None);
    let ids =
        (0..n).map(|i| d.deliver(&inbox, &mail(&format!("Note {i}"), &format!("n{i}")), false, &format!("2024-03-{:02}T09:00:00Z", i + 1))).collect();
    (serve(d), inbox, other, ids)
}

/// Signed in, the folders listed: the client, its state and a store.
pub(super) fn signed_in(server: &Server, name: &str) -> (crate::graph::Client, crate::jmap::State, Store) {
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    (c, st, crate::fake::store(name))
}

pub(super) fn options(window: usize) -> crate::sync::SyncOptions {
    crate::sync::SyncOptions { window, prefetch: 0, ..Default::default() }
}

/// The Inbox synced: what it changed, and the requests it made.
pub(super) fn sync(
    server: &Server,
    (c, st, store): &mut (crate::graph::Client, crate::jmap::State, Store),
    window: usize,
) -> (crate::sync::SyncReport, Vec<String>) {
    server.data.lock().unwrap().calls.clear();
    let r = crate::graph::sync_folder(c, st, store, "a1", "INBOX", &options(window)).unwrap();
    (r, server.data.lock().unwrap().calls.clone())
}

pub(super) fn subjects(store: &Store) -> Vec<String> {
    store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.subject.clone()).collect()
}

/// Whether a request listed the folder's messages whole (not what changed in it, nor which is
/// the window's oldest).
pub(super) fn listing(call: &str) -> bool {
    call.contains("/messages?$top=") && !call.contains("$skip=")
}

/// After the first sync (which lists the window and keeps a first delta round's link), a sync
/// asks what changed and nothing else: mail read elsewhere, deleted, moved out and come in
/// shows; nothing changed, two requests (what changed, and the folder's counts).
#[test]
fn a_sync_after_the_first_asks_only_what_changed() {
    let (server, inbox, other, ids) = inbox_of(5);
    let mut s = signed_in(&server, "graph-delta");
    let (first, calls) = sync(&server, &mut s, 1000);
    assert_eq!(first.new, 5);
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "a first round's link kept: {calls:?}");
    assert!(s.1.deltas.contains_key(&inbox), "its link kept: {:?}", s.1.deltas);
    {
        let mut d = server.data.lock().unwrap();
        d.messages.iter_mut().filter(|m| m.id == ids[4]).for_each(|m| m.read = true);
        d.messages.retain(|m| m.id != ids[3]);
        d.messages.iter_mut().filter(|m| m.id == ids[2]).for_each(|m| m.folder = other.clone());
        d.deliver(&inbox, &mail("Fresh", "fresh"), false, "2024-04-01T09:00:00Z");
    }
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!((r.new, r.changed, r.removed, r.total, r.unread), (1, 1, 2, 4, 3), "{calls:?}");
    assert_eq!(subjects(&s.2), ["Fresh", "Note 4", "Note 1", "Note 0"]);
    let read = s.2.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Note 4").map(|m| m.flags.seen);
    assert_eq!(read, Some(true));
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "not listed again: {calls:?}");
    let (quiet, calls) = sync(&server, &mut s, 1000);
    assert!(!quiet.touched(), "{quiet:?}");
    assert_eq!(calls.len(), 2, "what changed, and the counts: {calls:?}");
}

/// The first round's link is asked with the window's oldest received time, so a first sync of a
/// folder fuller than the window brings in the newest window alone; asked to keep more (Show
/// more), the folder is listed again (its cache is for a smaller window).
#[test]
fn the_first_round_is_the_newest_window_and_a_bigger_one_lists_again() {
    let (server, _, _, _) = inbox_of(6);
    let mut s = signed_in(&server, "graph-delta-window");
    let (first, calls) = sync(&server, &mut s, 3);
    assert_eq!(first.new, 3);
    assert!(calls.iter().any(|c| c.contains("/messages/delta?") && c.contains("$filter=receivedDateTime%20ge%202024-03-04T09")), "{calls:?}");
    assert_eq!(subjects(&s.2), ["Note 5", "Note 4", "Note 3"]);
    let (more, _) = sync(&server, &mut s, 6);
    assert_eq!(more.new, 3);
    assert_eq!(subjects(&s.2).len(), 6);
    let (quiet, calls) = sync(&server, &mut s, 6);
    assert!(!quiet.touched() && calls.len() == 2, "{quiet:?} {calls:?}");
}

/// A delta link Graph no longer knows (410 Gone): the folder is listed again through a new
/// round, what went meanwhile gone, and the next sync asks what changed again.
#[test]
fn a_link_graph_forgot_lists_the_folder_again() {
    let (server, inbox, _, ids) = inbox_of(4);
    let mut s = signed_in(&server, "graph-delta-gone");
    sync(&server, &mut s, 1000);
    let link = s.1.deltas.get(&inbox).cloned();
    {
        let mut d = server.data.lock().unwrap();
        d.delta_gone = true;
        d.messages.retain(|m| m.id != ids[0]);
    }
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!((r.new, r.removed), (0, 1), "{calls:?}");
    assert!(calls.iter().any(|c| c.contains("$skip=")), "a first round again: {calls:?}");
    assert_ne!(s.1.deltas.get(&inbox), link.as_ref(), "a new link");
    server.data.lock().unwrap().deliver(&inbox, &mail("Later", "later"), false, "2024-05-01T09:00:00Z");
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!(r.new, 1);
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "what changed asked again: {calls:?}");
}

/// A server that doesn't take delta queries: its folders are listed whole, as before, without
/// asking again on this run.
#[test]
fn a_server_without_delta_queries_is_listed_whole() {
    let (server, inbox, _, ids) = inbox_of(3);
    server.data.lock().unwrap().delta_refused = true;
    let mut s = signed_in(&server, "graph-delta-refused");
    let (first, calls) = sync(&server, &mut s, 1000);
    assert_eq!(first.new, 3);
    assert!(calls.iter().any(|c| listing(c)), "{calls:?}");
    assert!(s.1.delta_refused && s.1.deltas.is_empty());
    server.data.lock().unwrap().messages.retain(|m| m.id != ids[1]);
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!(r.removed, 1);
    assert!(!calls.iter().any(|c| c.contains("/messages/delta?")), "not asked again: {calls:?}");
    assert!(calls.iter().any(|c| c.contains(&inbox)));
}

/// A delta query refused for another reason than the message kinds asked with it: the listing
/// still asks what each message is (the refusal isn't taken for one of the kinds).
#[test]
fn a_refused_delta_query_leaves_the_listing_asking_the_kinds() {
    let (server, _, _, _) = inbox_of(3);
    server.data.lock().unwrap().delta_refused = true;
    let mut s = signed_in(&server, "graph-delta-refused-kinds");
    let (_, calls) = sync(&server, &mut s, 1000);
    assert!(calls.iter().any(|c| listing(c) && c.contains("0x001A")), "{calls:?}");
}

/// A forgotten link answered with another 40X than 410 (Microsoft's documentation says "a
/// 40X-series error" with a code such as `syncStateNotFound`): the folder is listed again, where
/// the sync of it failed, at every sync.
#[test]
fn a_link_graph_forgot_with_a_404_lists_the_folder_again() {
    let (server, inbox, _, ids) = inbox_of(3);
    let mut s = signed_in(&server, "graph-delta-gone-404");
    sync(&server, &mut s, 1000);
    {
        let mut d = server.data.lock().unwrap();
        (d.delta_gone, d.delta_gone_status) = (true, Some(404));
        d.messages.retain(|m| m.id != ids[0]);
    }
    let (r, calls) = sync(&server, &mut s, 1000);
    assert_eq!((r.new, r.removed), (0, 1), "{calls:?}");
    assert!(s.1.deltas.contains_key(&inbox), "a new link");
}

/// A window past what a filtered delta query says (5,000): the folder is listed whole, as
/// before; back to a smaller window, what changed is asked again.
#[test]
fn a_window_past_what_a_delta_query_says_is_listed_whole() {
    let (server, inbox, _, _) = inbox_of(4);
    let mut s = signed_in(&server, "graph-delta-all");
    let (r, calls) = sync(&server, &mut s, 5_001);
    assert!(!calls.iter().any(|c| c.contains("/messages/delta?") || c.contains("$skip=")), "{calls:?}");
    assert!(calls.iter().any(|c| listing(c)), "{calls:?}");
    assert_eq!(subjects(&s.2).len(), 4, "{r:?}");
    assert!(!s.1.deltas.contains_key(&inbox));
    let (_, calls) = sync(&server, &mut s, 1000);
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "{calls:?}");
}

/// Account `id` on `base`, as the worker sees it.
fn account(id: &str, base: &str) -> AccountConfig {
    AccountConfig { id: id.into(), email: "me@contoso.example".into(), graph: Some(base.into()), ..Default::default() }
}

/// Issue #463: after a message is sent, Sent Items is read at once and again as Graph files the
/// copy; each read asks what changed. Each listed the folder's newest thousand again, and a big
/// Sent Items said "Updating Sent Items…" a long while after every message sent.
#[test]
fn reading_sent_items_after_a_send_asks_only_what_changed() {
    let mut d = Data { file_late: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    let sent = d.folder("Sent Items", None, Some("sentitems"));
    for i in 0..1500 {
        d.deliver(&sent, &mail(&format!("Sent {i}"), &format!("s{i}")), true, "2024-03-01T09:00:00Z");
    }
    let server = serve(d);
    let store = crate::fake::store("graph-delta-sent");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account("a1", &server.base), password: Some(Secret::from(TOKEN)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    server.data.lock().unwrap().calls.clear();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 1,
        raw: mail("Poster", "poster"),
        from: "me@contoso.example".into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { .. }));
    eventually("the copy in Sent Items", || store.load_folder("a1", "Sent Items").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Poster")));
    let calls = server.data.lock().unwrap().calls.clone();
    assert!(calls.iter().filter(|c| c.contains("/messages/delta?")).count() >= 2, "read at once and again: {calls:?}");
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "not listed again: {calls:?}");
    pool.submit(Job::Remove { account: "a1".into() });
}

/// A change made while a first delta round is being read (after the folder was listed) isn't
/// lost: the round runs before the listing, so its link says what changed since before it, and
/// the next round re-says what changed during the listing. Applying a change twice is
/// harmless: a message already there is updated, one already gone left alone.
#[test]
fn changes_made_during_a_first_round_are_not_lost() {
    let (server, inbox, _, ids) = inbox_of(3);
    let mut s = signed_in(&server, "graph-delta-first-round");
    {
        let mut d = server.data.lock().unwrap();
        let (inbox, ids) = (inbox.clone(), ids.clone());
        d.on_second_phase = Some(Box::new(move |d: &mut Data| {
            d.deliver(&inbox, &mail("During the first round", "during"), false, "2024-04-02T09:00:00Z");
            d.messages.retain(|m| m.id != ids[0]);
            for m in d.messages.iter_mut() {
                if m.id == ids[1] {
                    m.read = true;
                }
            }
        }));
    }
    let (first, _) = sync(&server, &mut s, 1000);
    assert_eq!(first.new, 3, "the listing saw the folder");
    let (r, calls) = sync(&server, &mut s, 1000);
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "what changed asked: {calls:?}");
    let subs = subjects(&s.2);
    assert!(subs.iter().any(|s| s == "During the first round"), "came in: {subs:?} {r:?}");
    assert!(!subs.iter().any(|s| s == "Note 0"), "gone: {subs:?}");
    let read = s.2.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Note 1").map(|m| m.flags.seen);
    assert_eq!(read, Some(true), "read: {r:?}");
}

/// A folder of another mailbox (shared with this account) is listed whole, as before: its id
/// is not under `/me`, no delta query is asked for it.
#[test]
fn a_shared_mailbox_folder_is_never_asked_its_delta() {
    let support = "support@contoso.example";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.shared = vec![support.into()];
    let theirs = d.shared_folder(support, "Inbox", None, Some("inbox"));
    d.deliver(&theirs, &mail("Ticket", "t1"), false, "2024-05-06T10:00:00Z");
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[support.to_string()]).unwrap();
    let store = crate::fake::store("graph-delta-shared");
    let path = format!("{support}/Inbox");
    let opts = options(1000);
    for _ in 0..2 {
        server.data.lock().unwrap().calls.clear();
        crate::graph::sync_folder(&c, &mut st, &store, "a1", &path, &opts).unwrap();
        let calls = server.data.lock().unwrap().calls.clone();
        assert!(!calls.iter().any(|c| c.contains(&format!("/me/mailFolders/{theirs}/"))), "nothing under /me for it: {calls:?}");
        assert!(!calls.iter().any(|c| c.contains("/messages/delta")), "no delta at all for it: {calls:?}");
        assert!(calls.iter().any(|c| c.contains("/messages?")), "listed whole: {calls:?}");
    }
    assert!(!st.deltas.contains_key(&theirs), "no link kept");
}

/// A round bigger than the bound (20,000 changes, in pages of at most 1,000) doesn't cut the
/// delta queries for the whole account: this folder alone is listed again, a new link kept.
#[test]
fn a_round_past_its_bound_lists_this_folder_again_without_cutting_the_accounts_delta() {
    let (server, inbox, _, _) = inbox_of(3);
    let mut s = signed_in(&server, "graph-delta-flood");
    sync(&server, &mut s, 1000);
    server.data.lock().unwrap().delta_flood = 20_001;
    let (r, calls) = sync(&server, &mut s, 1000);
    assert!(calls.iter().any(|c| listing(c)), "listed again: {calls:?}");
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "the round was read: {calls:?}");
    assert!(!s.1.delta_refused, "the delta queries aren't cut for the account");
    assert!(s.1.deltas.contains_key(&inbox), "a new link kept: {:?}", s.1.deltas);
    assert_eq!(subjects(&s.2).len(), 3, "{r:?}");
    let (quiet, calls) = sync(&server, &mut s, 1000);
    assert!(!quiet.touched(), "{quiet:?}");
    assert!(calls.iter().all(|c| !listing(c)), "and the next asks what changed: {calls:?}");
}

/// What changed brings the cache back to the window wanted: the newest `window` stay (and what
/// a search of the server found past it), the older ones go, their sources with them.
#[test]
fn a_delta_sync_brings_the_cache_back_to_the_window() {
    let (server, inbox, _, _) = inbox_of(5);
    let mut s = signed_in(&server, "graph-delta-window-kept");
    let (first, _) = sync(&server, &mut s, 3);
    assert_eq!(subjects(&s.2), ["Note 4", "Note 3", "Note 2"], "the window listed: {:?}", first);
    {
        let mut d = server.data.lock().unwrap();
        d.deliver(&inbox, &mail("Fresh 1", "f1"), false, "2024-04-01T09:00:00Z");
        d.deliver(&inbox, &mail("Fresh 2", "f2"), false, "2024-04-02T09:00:00Z");
    }
    let (r, calls) = sync(&server, &mut s, 3);
    assert_eq!(r.new, 2, "{r:?} {calls:?}");
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "what changed asked: {calls:?}");
    let subs = subjects(&s.2);
    assert_eq!(subs, ["Fresh 2", "Fresh 1", "Note 4"], "back to the newest window: {subs:?}");
    let fs = s.2.load_folder("a1", "INBOX").unwrap();
    assert_eq!(fs.messages.len(), 3);
}

/// Folders read on connections of their own (as the app reads them, two beside the main one)
/// keep their links: the next full sync asks each what changed. Each reader started without the
/// links and its own were thrown away with it, so every full sync paid a first round and the
/// whole window again, folder after folder.
#[test]
fn folders_read_on_connections_of_their_own_keep_their_links() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let mut folders = vec![("INBOX".to_string(), inbox)];
    for name in ["Projects", "Clients", "Travel"] {
        folders.push((name.to_string(), d.folder(name, None, None)));
    }
    for (i, (_, id)) in folders.iter().enumerate() {
        d.deliver(id, &mail(&format!("Note {i}"), &format!("n{i}")), false, &format!("2024-03-{:02}T09:00:00Z", i + 1));
    }
    let server = serve(d);
    let store = crate::fake::store("graph-delta-parallel");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.parallel = 2;
    pool.submit(Job::Start { account: account("a1", &server.base), password: Some(Secret::from(TOKEN)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    server.data.lock().unwrap().calls.clear();
    pool.submit(Job::SyncAll { account: "a1".into() });
    // Each folder is said once a reader is done with it.
    let mut left: Vec<String> = folders.iter().map(|(path, _)| path.clone()).collect();
    until(&pool, "every folder read again", |e| {
        if let Event::Status { status: SyncStatus::Syncing { folder }, .. } = e {
            left.retain(|p| p != folder);
        }
        left.is_empty()
    });
    let calls = server.data.lock().unwrap().calls.clone();
    let first_rounds = calls.iter().filter(|c| c.contains("/messages/delta?") && !c.contains("$deltatoken=") && !c.contains("$skiptoken=")).count();
    let listings = calls.iter().filter(|c| listing(c) || (c.contains("/messages?") && c.contains("$skip="))).count();
    assert_eq!((first_rounds, listings), (0, 0), "what changed asked, nothing listed: {calls:?}");
    for (path, id) in &folders {
        assert!(calls.iter().any(|c| c.contains(&format!("/mailFolders/{id}/messages/delta?$deltatoken="))), "{path} asked what changed: {calls:?}");
    }
    pool.submit(Job::Remove { account: "a1".into() });
}

/// Mail gone from the newest window (deleted, moved, here or elsewhere) is made up with older
/// mail, as a full listing makes it up: a delta link filtered from the window's oldest never says
/// older mail, so the folder is listed again, and a new link kept for the next sync.
#[test]
fn a_window_emptied_by_deletions_is_filled_again_with_older_mail() {
    let (server, inbox, _, ids) = inbox_of(30);
    let mut s = signed_in(&server, "graph-delta-refill");
    sync(&server, &mut s, 10);
    assert_eq!(subjects(&s.2).len(), 10);
    let newest: Vec<String> = ids[22..].to_vec();
    server.data.lock().unwrap().messages.retain(|m| !newest.contains(&m.id));
    let (r, calls) = sync(&server, &mut s, 10);
    let want: Vec<String> = (12..22).rev().map(|i| format!("Note {i}")).collect();
    assert_eq!(subjects(&s.2), want, "the window made up again: {r:?} {calls:?}");
    assert!(s.1.deltas.contains_key(&inbox), "a new link kept: {:?}", s.1.deltas);
    let (quiet, calls) = sync(&server, &mut s, 10);
    assert!(!quiet.touched(), "{quiet:?}");
    assert!(!calls.iter().any(|c| listing(c) || c.contains("$skip=")), "and the next asks what changed: {calls:?}");
    assert_eq!(subjects(&s.2), want);
}

/// A window the folder doesn't fill, mail kept for a time: a deletion asks once whether older
/// mail of that time is left (none: the folder isn't listed again); one the time kept does fill
/// is made up again with the mail of that time, never with older.
#[test]
fn a_window_emptied_within_the_time_kept_is_filled_only_with_mail_of_that_time() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap();
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    // A message a day, `Day 0` today; the time kept is the last 20 days.
    let ids: Vec<String> = (0..40)
        .map(|i| d.deliver(&inbox, &mail(&format!("Day {i}"), &format!("d{i}")), false, &crate::ews_pim::utc(now - i * 86_400 - 60)))
        .collect();
    let server = serve(d);
    let mut s = signed_in(&server, "graph-delta-refill-since");
    let opts = |window: usize| crate::sync::SyncOptions { window, since_days: 20, prefetch: 0, ..Default::default() };
    let run = |s: &mut (crate::graph::Client, crate::jmap::State, Store), window: usize| {
        server.data.lock().unwrap().calls.clear();
        let r = crate::graph::sync_folder(&s.0, &mut s.1, &s.2, "a1", "INBOX", &opts(window)).unwrap();
        (r, server.data.lock().unwrap().calls.clone())
    };
    // (Filtered by the time kept, a listing asks `$filter` first.)
    let listed = |c: &String| c.contains("/messages?") && c.contains("$orderby=") && !c.contains("$skip=");
    // A window of 30, the time kept holds 20: the folder doesn't fill it.
    run(&mut s, 30);
    assert_eq!(subjects(&s.2).len(), 20);
    server.data.lock().unwrap().messages.retain(|m| m.id != ids[0]);
    let (r, calls) = run(&mut s, 30);
    assert_eq!((r.removed, subjects(&s.2).len()), (1, 19), "{r:?} {calls:?}");
    assert!(!calls.iter().any(listed), "not listed again: {calls:?}");
    // A window of 10, filled: the three newest gone, the next three of the time kept come in.
    let (_, _) = run(&mut s, 10);
    assert_eq!(subjects(&s.2).len(), 10);
    server.data.lock().unwrap().messages.retain(|m| !ids[1..4].contains(&m.id));
    let (r, calls) = run(&mut s, 10);
    let want: Vec<String> = (4..14).map(|i| format!("Day {i}")).collect();
    assert_eq!(subjects(&s.2), want, "{r:?} {calls:?}");
    assert!(calls.iter().any(listed), "listed again: {calls:?}");
    assert!(s.1.deltas.contains_key(&inbox));
}

/// A delta round whose pages bring in more bytes than a round may keep is given up as one past
/// its count is: no link kept, the folder listed whole again at the next sync.
#[test]
fn a_round_past_its_bytes_is_given_up() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let long = "word ".repeat(300);
    for i in 0..40 {
        d.deliver(&inbox, &mail(&format!("{long}{i}"), &format!("n{i}")), false, &format!("2024-03-{:02}T09:00:00Z", i % 28 + 1));
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap().with_round_bytes(40_000);
    let mut st = crate::jmap::State::on_its_own();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let mut s = (c, st, crate::fake::store("graph-delta-bytes"));
    let (first, calls) = sync(&server, &mut s, 1000);
    assert_eq!(first.new, 40, "the listing still brings the folder in");
    assert!(calls.iter().any(|c| c.contains("/messages/delta?")), "{calls:?}");
    assert!(!s.1.deltas.contains_key(&inbox), "no link kept from a round past its bytes");
}
