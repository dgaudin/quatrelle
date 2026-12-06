// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the message a task was made from, looked for through every folder kept on this
//! computer, off the window's thread.

use crate::TASK_MESSAGE_GONE;

use super::*;

/// The sample, its memory cache small, with twenty folders kept on the disk only, a hundred
/// messages each (`m-<folder>-<n>@disk.example`).
fn twenty_folders(name: &str) -> Session {
    let mut s = sample_session(name);
    s.set_cache_limit(10);
    for i in 0..20u32 {
        let path = format!("Disk-{i}");
        s.accounts[0].folders.push(quatrelle_model::Folder { account: "sample".into(), path: path.clone(), selectable: true, ..Default::default() });
        let mut st = quatrelle_store::FolderState { validity: 1, ..Default::default() };
        for u in 1..=100u32 {
            st.messages.push(Summary {
                key: MessageKey { account: "sample".into(), folder: path.clone(), validity: 1, uid: u },
                message_id: format!("m-{i}-{u}@disk.example"),
                subject: format!("Disk {i}-{u}"),
                ..Default::default()
            });
        }
        s.store.as_ref().unwrap().save_folder("sample", &path, &st).unwrap();
        let k = ("sample".to_string(), path);
        s.cache.remove(&k);
        s.cache_order.retain(|o| *o != k);
    }
    s.store.as_ref().unwrap().save_folders("sample", &s.accounts[0].folders).unwrap();
    s
}

/// A task's message filed in the 18th of twenty folders, more than the memory keeps, where the
/// window has a lane: the command reads no folder's list on the window's thread (it was sixteen
/// lists at once, and the 18th folder never reached), the lane reads every one, and the message
/// opens at the next frame. One nowhere is said not to be here once every list was read.
#[test]
fn a_tasks_message_far_down_the_folders_is_found_off_the_window() {
    let mut s = twenty_folders("task-message-far");
    s.defer_index_reading(true);
    let uid = uid_of(&s.run("task.create", &json!({"subject": "Answer", "message": "<m-17-42@disk.example>"})).unwrap());
    let before = s.lists_read();
    let r = s.run("task.openMessage", &json!({"uid": uid}));
    assert_eq!(s.lists_read() - before, 0, "no list read on the window's thread");
    assert_eq!(r.unwrap()["looking"], json!(true));
    assert!(s.windows.is_empty() && s.task_message_looking());
    // Asked again while it's looked for: one look.
    s.run("task.openMessage", &json!({"uid": uid})).unwrap();
    let work = s.take_link_work().expect("work for the lane");
    assert!(s.take_link_work().is_none(), "one look");
    work.run();
    s.tick();
    let key = MessageKey { account: "sample".into(), folder: "Disk-17".into(), validity: 1, uid: 42 };
    assert_eq!(s.windows.iter().map(|w| w.key.clone()).collect::<Vec<_>>(), vec![key]);
    assert!(!s.task_message_looking());
    assert!(s.lists_read() - before <= 2, "{} lists read on the window's thread", s.lists_read() - before);

    // A message nowhere: said once every list was read, not before.
    let gone = uid_of(&s.run("task.create", &json!({"subject": "Gone", "message": "nowhere@disk.example"})).unwrap());
    s.notices.clear();
    s.run("task.openMessage", &json!({"uid": gone})).unwrap();
    s.tick();
    assert!(s.notices.is_empty(), "not said while it's looked for");
    s.take_link_work().unwrap().run();
    s.tick();
    assert!(s.notices.iter().any(|n| n.error && n.text == TASK_MESSAGE_GONE), "{:?}", s.notices);
    assert_eq!(s.windows.len(), 1);
    done(s);
}

/// Where the window has no lane (the browser, the command line), every list is read in the call,
/// none kept in the memory cache: a message in the 18th folder is found, one nowhere refused.
#[test]
fn without_a_lane_every_folder_is_looked_through_in_the_call() {
    let mut s = twenty_folders("task-message-no-lane");
    let uid = uid_of(&s.run("task.create", &json!({"subject": "Answer", "message": "m-17-42@disk.example"})).unwrap());
    let cached = s.cache.len();
    let r = s.run("task.openMessage", &json!({"uid": uid})).unwrap();
    assert_eq!(r["key"], json!("sample:1:42:Disk-17"));
    assert!(s.cache.len() <= cached.saturating_add(1), "the lists read aren't kept");
    let gone = uid_of(&s.run("task.create", &json!({"subject": "Gone", "message": "nowhere@disk.example"})).unwrap());
    assert!(matches!(s.run("task.openMessage", &json!({"uid": gone})), Err(CmdError::Disabled(m)) if m == TASK_MESSAGE_GONE));
    done(s);
}
