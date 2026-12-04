// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The edit writer's thread (`pool::edit_writer`): a change to mail made in the cache whatever
//! holds it up a while.

use super::*;

/// A mark made while `hold` keeps its folder's list open for two seconds: once the pool is
/// closed (closing waits for every change handed over), the mark is in the cache and no failure
/// was said.
fn a_mark_made_while_its_list_is_held(name: &str, hold: impl FnOnce(&std::path::Path) -> std::fs::File) {
    let store = crate::fake::store(name);
    let account = name;
    let key = |uid| MessageKey { account: account.into(), folder: "INBOX".into(), validity: 3, uid };
    let messages = (1..=3).map(|uid| quatrelle_model::Summary { key: key(uid), subject: format!("m{uid}"), ..Default::default() }).collect();
    store.save_folder(account, "INBOX", &quatrelle_store::FolderState { validity: 3, uid_next: 4, messages, ..Default::default() }).unwrap();
    // The folder's list: a small one is in its head alone, written again with each mark.
    let list = store.body_path(&key(2)).parent().and_then(|p| p.parent()).unwrap().join("state.json");
    assert!(list.exists(), "{}", list.display());
    let held = hold(&list);
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        drop(held);
    });
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Apply { account: account.into(), op: Op::SetFlag { keys: vec![key(2)], flag: Flag::Seen, on: true, all: false } });
    pool.shutdown();
    letting_go.join().unwrap();
    let failed: Vec<Event> = pool.poll().into_iter().filter(|e| matches!(e, Event::Notice { .. })).collect();
    assert!(failed.is_empty(), "the mark failed: {failed:?}");
    let marked = store.load_folder(account, "INBOX").unwrap().find(2).is_some_and(|m| m.flags.seen);
    let _ = std::fs::remove_dir_all(store.root());
    assert!(marked, "the mark is in the cache");
}

/// On Windows: another program holds the folder's list for longer than a rename's own retries
/// (an antivirus scanning the list just written, on a busy computer; no delete sharing, as it
/// holds one) while a message is marked read. The edit writer's thread waits it out and the
/// mark is in the cache (the origin's e6329421: it wasn't, and the message showed unread again).
#[cfg(windows)]
#[test]
fn a_mark_outlasts_a_list_held_for_seconds() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;
    a_mark_made_while_its_list_is_held("held-marks", |list| std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(list).unwrap());
}

/// Elsewhere a file open in another program never holds up a rename: the same mark, its list
/// open meanwhile, is made at once (and the Windows test's steps are built and run here).
#[cfg(not(windows))]
#[test]
fn a_mark_made_while_its_list_is_open_elsewhere_is_kept() {
    a_mark_made_while_its_list_is_held("open-marks", |list| std::fs::File::open(list).unwrap());
}
