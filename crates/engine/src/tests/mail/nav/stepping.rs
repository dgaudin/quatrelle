// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the next unread message and the next folder, for keys of the user's own
//! (issue #414).

use super::*;

fn folder(s: &Session) -> String {
    match &s.view {
        View::Folder { folder, .. } => folder.clone(),
        v => format!("{v:?}"),
    }
}

/// The unread messages of the list, in its order.
fn unread(s: &Session) -> Vec<MessageKey> {
    s.row_keys().into_iter().filter(|k| s.summary(k).is_some_and(|m| !m.flags.seen)).collect()
}

/// Only the `nth` messages of the list unread, each its own row.
fn only_unread(s: &mut Session, nth: &[usize]) -> Vec<MessageKey> {
    s.run("view.conversations", &json!({"on": false})).unwrap();
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    let keys = s.row_keys();
    for n in nth {
        s.run("list.select", &json!({"key": keys[*n].to_id()})).unwrap();
        s.run("mail.markUnread", &json!({})).unwrap();
    }
    s.run("list.selectNone", &json!({})).unwrap();
    nth.iter().map(|n| keys[*n].clone()).collect()
}

/// Down the list from unread to unread, passing what's read, and round from the end to the top;
/// back the other way. With none left it stays where it is.
#[test]
fn next_unread_goes_round_the_list() {
    let mut s = sample_session("next-unread");
    let want = only_unread(&mut s, &[1, 3, 5]);
    assert_eq!(unread(&s), want);
    let keys = s.row_keys();
    s.run("list.open", &json!({"key": keys[2].to_id()})).unwrap();
    s.run("list.nextUnread", &json!({})).unwrap();
    assert_eq!(s.focus.as_ref(), Some(&want[1]));
    assert_eq!(s.reading.as_ref().map(|r| &r.key), Some(&want[1]), "read, as Down reads one");
    s.run("list.prevUnread", &json!({})).unwrap();
    assert_eq!(s.focus.as_ref(), Some(&want[0]));
    s.run("list.prevUnread", &json!({})).unwrap();
    assert_eq!(s.focus.as_ref(), Some(&want[2]), "up past the top, from the end");
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    s.run("list.open", &json!({"key": keys[2].to_id()})).unwrap();
    let at = folder(&s);
    assert_eq!(s.run("list.nextUnread", &json!({})).unwrap()["key"], json!(null));
    assert_eq!((s.focus.as_ref(), folder(&s)), (Some(&keys[2]), at));
    done(s);
}

/// Unread mail under a heading folded away: its mail is shown, and the message read.
#[test]
fn next_unread_opens_a_folded_heading() {
    for id in ["list.nextUnread", "list.prevUnread"] {
        let mut s = sample_session(&format!("unread-folded-{id}"));
        let last = s.row_keys().len() - 1;
        s.run("view.conversations", &json!({"on": false})).unwrap();
        let last = last.max(s.row_keys().len() - 1);
        let want = only_unread(&mut s, &[last]);
        let all = s.row_keys().len();
        s.run("list.collapse", &json!({})).unwrap();
        assert!(s.row_keys().is_empty());
        s.run(id, &json!({})).unwrap();
        assert_eq!(s.focus.as_ref(), Some(&want[0]), "{id}");
        assert!(s.row_keys().contains(&want[0]), "its mail is shown");
        assert!(s.row_keys().len() < all, "{id}: the others stay folded");
        done(s);
    }
}

/// Folded headings with nothing unread under them are passed without being unfolded one by one:
/// the rows are built again once for the heading opened, whatever the number passed.
#[test]
fn next_unread_passes_folded_headings_without_building_the_rows_for_each() {
    let mut s = sample_session("unread-folded-builds");
    s.run("view.conversations", &json!({"on": false})).unwrap();
    s.run("view.arrange", &json!({"by": "from"})).unwrap();
    let last = s.row_keys().len() - 1;
    let want = only_unread(&mut s, &[last]);
    s.run("list.collapse", &json!({})).unwrap();
    let headings = s.rows().iter().filter(|r| !matches!(r, Row::Message { .. })).count();
    assert!(headings >= 5, "headings to pass: {headings}");
    s.focus = None;
    let before = s.nav_structure();
    s.run("list.nextUnread", &json!({})).unwrap();
    assert_eq!(s.focus.as_ref(), Some(&want[0]));
    let built = s.nav_structure().wrapping_sub(before);
    assert!(built <= 2, "rows built {built} times for {headings} headings");
    done(s);
}

/// A conversation's unread messages are gone to one by one, the oldest first: opening its newest
/// left the older ones unread, and the key came back to it for ever.
#[test]
fn next_unread_goes_through_a_conversation() {
    let mut s = sample_session("unread-conversation");
    s.run("view.conversations", &json!({"on": true})).unwrap();
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    let newest = s.rows().iter().find_map(|r| match r {
        Row::Message { index, count, .. } if *count > 1 => s.list.get(*index).map(|m| m.key.clone()),
        _ => None,
    });
    let mut of = s.thread_of(&newest.expect("a conversation in the sample"));
    of.sort_by_key(|k| s.summary(k).map(|m| m.received_at()));
    s.selection = of.clone();
    s.run("mail.markUnread", &json!({})).unwrap();
    s.run("list.selectNone", &json!({})).unwrap();
    s.focus = None;
    for k in &of {
        s.run("list.nextUnread", &json!({})).unwrap();
        assert_eq!(s.focus.as_ref(), Some(k));
    }
    assert_eq!(s.run("list.nextUnread", &json!({})).unwrap()["key"], json!(null), "all of it read");
    done(s);
}

/// With `folders`, a list with nothing unread gives way to the next folder that has some, never
/// Junk or Deleted Items.
#[test]
fn next_unread_goes_on_to_the_next_folder() {
    let mut s = sample_session("unread-folders");
    let first = s.row_keys()[0].to_id();
    s.run("list.select", &json!({"key": first})).unwrap();
    s.run("mail.move", &json!({"folder": "Projects", "account": "sample"})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    let want = only_unread(&mut s, &[0]);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    only_unread(&mut s, &[]);
    for a in &mut s.accounts {
        for f in &mut a.folders {
            f.unread = u32::from(f.path == "Projects" || f.role == FolderRole::Junk || f.role == FolderRole::Trash);
        }
    }
    s.run("list.nextUnread", &json!({})).unwrap();
    assert_eq!(folder(&s), "INBOX", "not asked to leave the folder");
    s.run("list.nextUnread", &json!({"folders": true})).unwrap();
    assert_eq!((folder(&s).as_str(), s.focus.as_ref()), ("Projects", Some(&want[0])));
    done(s);
}

/// From folder to folder as the pane shows them: what's collapsed away is passed, and the ends
/// are ends. Toggle folds the folder open, and shows again the one a hidden folder is in.
#[test]
fn folders_step_in_the_panes_order() {
    let mut s = sample_session("step-folders");
    s.run("folder.create", &json!({"account": "sample", "name": "Inner", "parent": "Projects"})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert_eq!(s.run("folderPane.prev", &json!({})).unwrap()["folder"], json!(null), "the Inbox is the first");
    let mut went = vec![folder(&s)];
    while s.run("folderPane.next", &json!({})).unwrap()["folder"] != json!(null) {
        went.push(folder(&s));
        assert!(went.len() < 100, "{went:?}");
    }
    let shown: Vec<String> = s.pane_tree().into_iter().filter(|(f, shown)| *shown && f.selectable).map(|(f, _)| f.path.clone()).collect();
    assert_eq!(went, shown);
    let inner = went.iter().find(|f| f.ends_with("Inner")).unwrap().clone();
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    assert_eq!(s.run("folderPane.toggle", &json!({})).unwrap()["collapsed"], json!(true));
    s.run("folderPane.next", &json!({})).unwrap();
    assert_ne!(folder(&s), inner, "collapsed away");
    s.run("folder.open", &json!({"account": "sample", "folder": inner})).unwrap();
    assert_eq!(s.run("folderPane.toggle", &json!({})).unwrap()["collapsed"], json!(false), "shown again");
    assert_eq!(s.run("folderPane.toggle", &json!({})).unwrap()["key"], json!(null), "nothing in it to fold");
    s.run("folder.unified", &json!({"role": "inbox"})).unwrap();
    s.run("folderPane.next", &json!({})).unwrap();
    assert_eq!(folder(&s), went[0]);
    done(s);
}

/// The message read is asked to scroll, a few lines or a pane's height at a time, and two asks
/// before the window draws are two.
#[test]
fn reading_scroll_is_asked_of_the_window() {
    let mut s = sample_session("reading-scroll");
    assert!(matches!(s.run("reading.scrollDown", &json!({})), Err(CmdError::Disabled(_))), "nothing open");
    let k = s.row_keys()[0].clone();
    s.run("list.open", &json!({"key": k.to_id()})).unwrap();
    s.run("reading.scrollDown", &json!({})).unwrap();
    s.run("reading.scrollDown", &json!({"page": true})).unwrap();
    s.run("reading.scrollUp", &json!({})).unwrap();
    assert_eq!(s.reading_scroll, Some((k.clone(), 0, 1)), "one down, one page, one up");
    // Another message open: the ask is for it, not the one before.
    let k2 = s.row_keys()[1].clone();
    s.run("list.open", &json!({"key": k2.to_id()})).unwrap();
    s.run("reading.scrollDown", &json!({})).unwrap();
    assert_eq!(s.reading_scroll, Some((k2, 1, 0)));
    // Every command with a key, for the window to list.
    let keys = s.run("help.keys", &json!({})).unwrap();
    assert!(keys["keys"].as_array().is_some_and(|k| k.iter().any(|x| x["command"] == "list.next" && x["keys"] == "Down / J")), "{keys}");
    done(s);
}
