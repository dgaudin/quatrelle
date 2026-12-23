// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The largest message a server takes, known before one is read: for a whole IMAP server or a
//! folder of it (`APPENDLIMIT`, RFC 7889), for a JMAP one (`maxSizeUpload`), for Microsoft 365.

use super::*;
use quatrelle_model::job::transfer::{TRANSFER_GRAPH_TOO_BIG, TransferState};

/// A message of a few kilobytes more than `mail`'s.
fn large(id: &str) -> Vec<u8> {
    [mail(id, id), "Hello again.\r\n".repeat(300).into_bytes()].concat()
}

fn says(most: &str) -> String {
    format!("it is too large for its new folder, largest message allowed: {most}")
}

fn read() -> transfer::Job {
    transfer::Job::Read { account: "a1".into(), lot: 1 }
}

fn file() -> transfer::Job {
    transfer::Job::File { account: "a2".into(), from: "a1".into(), lot: 1, local: false }
}

fn states(store: &Store) -> Vec<TransferState> {
    store.transfer_lot("a1", 1).unwrap().unwrap().entries.into_iter().map(|e| e.state).collect()
}

fn why(store: &Store, i: usize) -> String {
    match states(store).get(i) {
        Some(TransferState::Kept { why }) => why.clone(),
        other => panic!("not kept: {other:?}"),
    }
}

/// A small message and a large one of the IMAP account "a1", on their way to Work of `to`.
fn on_their_way(name: &str, to: &Peer, large: &[u8]) -> (Store, Peer, crate::worker::Pool) {
    let store = store(&format!("transfer-limits-{name}"));
    let from = Peer::new(Kind::Imap, "a1");
    from.deliver(&store, "INBOX", &mail("one", "one"), false);
    from.deliver(&store, "INBOX", large, false);
    let pool = online(&store, &[&from, to]);
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
    (store, from, pool)
}

/// Whether the source's server was asked for its message `uid`'s source.
fn was_read(from: &Peer, uid: u32) -> bool {
    let Server::Imap(st, _) = &from.server else { return false };
    st.lock().unwrap().log.iter().any(|l| l.contains(&format!("UID FETCH {uid} ")) && l.contains("BODY.PEEK[]"))
}

fn refused_unread(name: &str, to: &Peer, allowed: &str) {
    let (store, from, mut pool) = on_their_way(name, to, &large("two"));
    step(&mut pool, read());
    assert_eq!(states(&store)[0], TransferState::Staged, "{name}");
    assert_eq!(why(&store, 1), says(allowed), "{name}");
    assert!(was_read(&from, 1) && !was_read(&from, 2), "{name}: read for nothing");
    step(&mut pool, file());
    assert_eq!(subjects(&to.held(&store, "Work")), ["one"], "{name}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

fn imap_saying(cap: &str, folders: &[(&str, u64)]) -> Peer {
    let to = Peer::new(Kind::Imap, "a2");
    if let Server::Imap(st, _) = &to.server {
        let mut st = st.lock().unwrap();
        st.caps = Box::leak(format!("{} {cap}", st.caps).into_boxed_str());
        st.append_limits = folders.iter().map(|(f, n)| ((*f).to_string(), *n)).collect();
    }
    to
}

#[test]
fn an_imap_server_says_its_limit_for_every_folder() {
    refused_unread("all", &imap_saying("APPENDLIMIT=2048", &[]), "2 KB");
}

#[test]
fn an_imap_server_says_its_limit_folder_by_folder() {
    refused_unread("folder", &imap_saying("APPENDLIMIT", &[("Work", 3072), ("Archive", 10)]), "3 KB");
}

#[test]
fn a_jmap_server_says_the_largest_file_it_takes() {
    let to = Peer::new(Kind::Jmap, "a2");
    if let Server::Jmap(s) = &to.server {
        s.data.lock().unwrap().max_upload = Some(2048);
    }
    refused_unread("jmap", &to, "2 KB");
    if let Server::Jmap(s) = &to.server {
        assert_eq!(s.data.lock().unwrap().uploads, 1, "the large one isn't tried");
    }
}

/// Files of 3 MB take more than 4 MB in a message's source: one well past that can't go.
#[test]
fn microsoft_365_is_not_read_for_what_it_cant_take() {
    let (store, from, mut pool) = on_their_way("graph", &Peer::new(Kind::Graph, "a2"), &[mail("two", "two"), vec![b'x'; 6 << 20]].concat());
    step(&mut pool, read());
    assert_eq!(why(&store, 1), TRANSFER_GRAPH_TOO_BIG);
    assert!(!was_read(&from, 2));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A list that doesn't say the size, or says less than it is: told once read, before it is set
/// aside or handed over.
#[test]
fn a_size_the_list_didnt_say_is_told_once_read() {
    let to = imap_saying("APPENDLIMIT=2048", &[]);
    let (store, from, mut pool) = on_their_way("unsaid", &to, &large("two"));
    store.update_transfer_lot("a1", 1, |l| l.entries[1].size = None).unwrap();
    step(&mut pool, read());
    assert!(was_read(&from, 2));
    assert_eq!(why(&store, 1), says("2 KB"));
    assert_eq!(set_aside(&store, "a1"), 1);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The folder's limit went down once the message was set aside: it is asked again before the
/// messages are handed over, and nothing is sent for nothing.
#[test]
fn a_limit_that_went_down_is_seen_before_the_message_is_sent() {
    let to = imap_saying("APPENDLIMIT", &[]);
    let (store, _from, mut pool) = on_their_way("down", &to, &large("two"));
    step(&mut pool, read());
    assert!(states(&store).iter().all(|s| *s == TransferState::Staged), "{:?}", states(&store));
    let Server::Imap(st, _) = &to.server else { return };
    st.lock().unwrap().append_limits.insert("Work".into(), 2048);
    step(&mut pool, file());
    assert_eq!(why(&store, 1), says("2 KB"));
    assert_eq!(st.lock().unwrap().appends, 1);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A limit that went up is known at the next connection: nothing is refused for good by what a
/// server said once.
#[test]
fn a_limit_that_went_up_is_known_at_the_next_connection() {
    let to = imap_saying("APPENDLIMIT", &[("Work", 10)]);
    let (store, from, pool) = on_their_way("up", &to, &large("two"));
    drop(pool);
    if let Server::Imap(st, _) = &to.server {
        st.lock().unwrap().append_limits.clear();
    }
    let mut pool = online(&store, &[&from, &to]);
    step(&mut pool, read());
    assert!(states(&store).iter().all(|s| *s == TransferState::Staged), "{:?}", states(&store));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
