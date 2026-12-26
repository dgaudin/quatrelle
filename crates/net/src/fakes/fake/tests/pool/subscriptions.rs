// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! IMAP subscriptions over the fake server: a folder unsubscribed from leaves this computer and
//! stays on the server, comes back when subscribed to, and what the server won't say or do.

use super::*;

/// An account over `st`, synced once with `hidden` folders and the subscribed ones `only`.
fn synced(st: &Arc<Mutex<State>>, tag: &str, hidden: &[&str], only: bool) -> (crate::worker::Pool, Store) {
    let store = store(tag);
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: serve_tcp(st), security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        hidden_folders: hidden.iter().map(|h| h.to_string()).collect(),
        subscribed_only: only,
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    (pool, store)
}

fn box_of(name: &str) -> Mailbox {
    Mailbox { name: name.into(), attr: "", validity: 500, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() }
}

type Answer = (Option<Vec<(String, bool)>>, Vec<(String, bool)>, Option<String>);

fn answer(pool: &crate::worker::Pool, n: u64) -> Answer {
    let seen = until(pool, "the subscriptions", |e| matches!(e, Event::Subscriptions { ask, .. } if *ask == n));
    let Some(Event::Subscriptions { folders, done, error, .. }) = seen.into_iter().last() else { panic!("no answer") };
    (folders.map(|f| f.into_iter().map(|f| (f.path, f.subscribed)).collect()), done, error)
}

fn ask(pool: &mut crate::worker::Pool, n: u64, set: &[(&str, bool)], only: Option<bool>) -> Answer {
    let set = set.iter().map(|(p, on)| (p.to_string(), *on)).collect();
    pool.submit(Job::Subscriptions { account: "a1".into(), ask: n, set, only });
    answer(pool, n)
}

fn sync(pool: &mut crate::worker::Pool) {
    pool.submit(Job::SyncAll { account: "a1".into() });
    until(pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
}

fn here(store: &Store) -> Vec<String> {
    store.load_folders("a1").unwrap().into_iter().map(|f| f.path).collect()
}

fn said(st: &Arc<Mutex<State>>, start: &str) -> usize {
    st.lock().unwrap().log.iter().filter(|l| l.starts_with(start)).count()
}

const CAFE: &str = "Projects/Caf&AOk-";

#[test]
fn a_folder_unsubscribed_from_leaves_this_computer_and_not_the_server() {
    let st = State::new();
    st.lock().unwrap().add(CAFE, "plan", &[]);
    let (mut pool, store) = synced(&st, "unsubscribed", &[], false);
    assert_eq!(store.load_folder("a1", CAFE).unwrap().messages.len(), 1);
    assert_eq!(said(&st, "LSUB"), 0, "an account that hides nothing asks nothing more");

    let (folders, done, error) = ask(&mut pool, 1, &[(CAFE, false)], None);
    assert_eq!((done, error), (vec![(CAFE.to_string(), false)], None));
    let folders = folders.unwrap();
    assert_eq!(folders.iter().filter(|(_, on)| !on).map(|(p, _)| p.as_str()).collect::<Vec<_>>(), [CAFE], "still listed for the window");
    sync(&mut pool);
    assert!(!here(&store).contains(&CAFE.to_string()));
    assert!(store.load_folder("a1", CAFE).unwrap().messages.is_empty(), "no copy of its mail stays here");
    {
        let mut s = st.lock().unwrap();
        assert_eq!(s.mailbox(CAFE).unwrap().msgs.len(), 1, "the server has it, mail and all");
        assert!(!s.log.iter().any(|l| l.starts_with("DELETE") || l.starts_with("EXPUNGE") || l.starts_with("UID STORE")));
    }
    // Subscribed to again: back, with its mail.
    assert_eq!(ask(&mut pool, 2, &[(CAFE, true)], None).2, None);
    sync(&mut pool);
    assert!(here(&store).contains(&CAFE.to_string()));
    assert_eq!(store.load_folder("a1", CAFE).unwrap().messages.len(), 1);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The subscribed ones alone, as another program left them: the folders with a role stay, one
/// deleted but still subscribed to isn't made up, a parent not subscribed to is only a place.
#[test]
fn only_the_subscribed_folders_can_be_shown() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        s.boxes.extend(["Clients", "Clients/Old", "Films"].map(box_of));
        s.subscribed = vec!["inbox".into(), "Clients/Old".into(), "Long gone".into()];
    }
    let (mut pool, store) = synced(&st, "subscribed-only", &[], false);
    assert_eq!(here(&store).len(), 7);
    assert_eq!(ask(&mut pool, 1, &[], Some(true)).2, None);
    sync(&mut pool);
    let mut now: Vec<(String, bool)> = store.load_folders("a1").unwrap().into_iter().map(|f| (f.path, f.selectable)).collect();
    now.sort();
    let is = |p: &str, on: bool| (p.to_string(), on);
    assert_eq!(now, [is("Archive", true), is("Clients", false), is("Clients/Old", true), is("INBOX", true), is("Sent", true)]);
    ask(&mut pool, 2, &[], Some(false));
    sync(&mut pool);
    assert_eq!(here(&store).len(), 7, "all of them again");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that keeps no subscriptions: the window says so, what's hidden stays so, and no
/// other folder goes. A change refused stops none of the others.
#[test]
fn a_server_that_refuses_is_told_and_loses_no_folder() {
    let st = State::new();
    st.lock().unwrap().refuse_lsub = true;
    st.lock().unwrap().boxes.push(box_of("Films"));
    let (mut pool, store) = synced(&st, "subscriptions-refused", &["Films"], true);
    assert_eq!(here(&store).len(), 4, "{:?}", here(&store));
    let (folders, _, error) = ask(&mut pool, 1, &[], Some(false));
    assert!(folders.is_none() && error.is_some_and(|e| e.contains("subscriptions aren't kept here")));

    st.lock().unwrap().refuse_lsub = false;
    st.lock().unwrap().refuse_on.push(("UNSUBSCRIBE \"FILMS\"".into(), "not that one".into(), 1));
    let (folders, done, error) = ask(&mut pool, 2, &[("Films", false), (CAFE, false)], None);
    assert_eq!(done, [(CAFE.to_string(), false)]);
    assert!(folders.is_some() && error.is_some_and(|e| e.contains("not that one")));
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server with `LIST`'s own selection (RFC 5258) is asked by it, and not by `LSUB`.
#[test]
fn list_extended_is_asked_instead_of_lsub() {
    let st = State::new();
    st.lock().unwrap().caps = "IMAP4rev1 UIDPLUS LIST-EXTENDED";
    let mut c = login(&st);
    assert_eq!(c.subscribed().unwrap().len(), 4);
    assert_eq!((said(&st, "LSUB"), said(&st, "LIST (SUBSCRIBED)")), (0, 1));
}

/// A server that subscribes to nothing by itself: the subscribed ones alone asked for, no folder goes.
#[test]
fn a_server_that_subscribes_to_nothing_loses_no_folder() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        s.boxes.push(box_of("Films"));
        s.subscribed.clear();
    }
    let (mut pool, store) = synced(&st, "subscribed-to-nothing", &[], false);
    let all = here(&store);
    assert_eq!(ask(&mut pool, 1, &[], Some(true)).2, None);
    sync(&mut pool);
    assert_eq!(here(&store), all);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A folder hidden here, then deleted elsewhere: the session is told once, and the server isn't
/// asked for its subscriptions any more.
#[test]
fn a_hidden_folder_deleted_elsewhere_is_forgotten() {
    let st = State::new();
    st.lock().unwrap().boxes.push(box_of("Films"));
    let (mut pool, store) = synced(&st, "hidden-gone", &["Films"], false);
    st.lock().unwrap().boxes.retain(|b| b.name != "Films");
    pool.submit(Job::SyncAll { account: "a1".into() });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let told: Vec<_> =
        seen.iter().filter_map(|e| if let Event::Subscriptions { ask: 0, done, .. } = e { Some(done.clone()) } else { None }).collect();
    assert_eq!(told, [vec![("Films".to_string(), true)]]);
    let asked = said(&st, "LSUB");
    sync(&mut pool);
    assert_eq!(said(&st, "LSUB"), asked, "nothing is hidden any more");
    let _ = std::fs::remove_dir_all(store.root());
}
