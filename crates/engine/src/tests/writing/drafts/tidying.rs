// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the copies of a message sent, taken out of Drafts by Quatrelle, that the server keeps.

use super::*;

/// The copy of a message sent that the server won't take out of Drafts is nobody's change: nothing is said, the
/// folder counts it again, and it isn't asked for again each time the folder is read (which its refusal brings:
/// without end). A copy under another number, one whose id was lost and found, is; the user's own deletion
/// refused is said.
#[test]
fn a_copy_the_server_keeps_in_drafts_bothers_nobody() {
    let (mut s, id) = server_session("tidying-refused");
    let store = s.store.clone().unwrap();
    let key = |uid| MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 1, uid };
    let listed = |s: &mut Session, uid: u32| {
        let copy = Summary { key: key(uid), message_id: "m1@x".into(), subject: "Plans".into(), ..Default::default() };
        let list = quatrelle_store::FolderState { validity: 1, uid_next: uid + 1, messages: vec![copy], ..Default::default() };
        store.save_folder(&id, "Drafts", &list).unwrap();
        let f = |p: &str, role, unread| quatrelle_model::Folder {
            account: id.clone(),
            path: p.into(),
            role,
            selectable: true,
            unread,
            ..Default::default()
        };
        s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox, 0), f("Drafts", FolderRole::Drafts, 1)] });
        s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
        s.take_jobs().into_iter().find_map(|j| if let Job::Apply { op: op @ Op::Expunge { .. }, .. } = j { Some(op) } else { None })
    };
    let unread = |s: &Session| s.account(&id).and_then(|a| a.folder(FolderRole::Drafts)).map(|f| f.unread);
    s.drafts_done.push((id.clone(), "m1@x".into()));
    let before = s.notices.len();

    let op = listed(&mut s, 7).expect("the copy goes");
    assert_eq!((&op, unread(&s)), (&Op::Expunge { keys: vec![key(7)], tidy: true }, Some(0)));
    s.apply(Event::OpFailed { account: id.clone(), op, error: "the server refused: access denied".into() });
    assert_eq!((s.notices.len(), unread(&s)), (before, Some(1)), "nothing said, and the copy counts again: {:?}", said(&s));
    assert_eq!(listed(&mut s, 7), None, "asked once");
    assert_eq!(listed(&mut s, 8), Some(Op::Expunge { keys: vec![key(8)], tidy: true }));

    s.apply(Event::OpFailed { account: id.clone(), op: Op::Expunge { keys: vec![key(8)], tidy: false }, error: "no".into() });
    assert_eq!(s.notices.len(), before + 1, "the user's is said");
    let _ = std::fs::remove_dir_all(store.root());
}
