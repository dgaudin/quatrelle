// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a folder with columns and a sort of its own beside the views saved, the headings
//! collapsed, the folders the server lists; and what arranging by folder costs.

use super::*;
use crate::ViewModule;

fn open(s: &mut Session, folder: &str) {
    let account = s.accounts[0].config.id.clone();
    s.run("folder.open", &json!({"account": account, "folder": folder})).unwrap();
}

/// A session whose Sent has columns of its own (`due` added, by size), its Inbox shown last.
fn sent_apart(name: &str) -> Session {
    let mut s = sample_session(name);
    open(&mut s, "Sent");
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    s.run("view.column", &json!({"name": "due", "on": true})).unwrap();
    s.run("view.arrange", &json!({"by": "size"})).unwrap();
    s
}

/// A view saved in a folder with its own look writes that view and nothing else; refused,
/// nothing at all.
#[test]
fn a_view_saved_in_a_folder_apart_changes_no_other_setting() {
    let mut s = sent_apart("folders-save");
    let before = s.prefs.to_saved();
    s.run("view.saveAs", &json!({"name": "Late"})).unwrap();
    let own = s.prefs.views.own_of(ViewModule::Mail)[0].clone();
    assert_eq!((&own.settings["arrange"], &own.settings["addedColumns"]), (&json!("size"), &json!(["due"])), "what's shown there");
    s.prefs.views.own.clear();
    assert_eq!(s.prefs.to_saved(), before, "nothing else written, nor another view chosen");
    // Refused: the name taken, then too many.
    s.run("view.saveAs", &json!({"name": "Late"})).unwrap();
    s.run("view.column", &json!({"name": "cc", "on": true})).unwrap();
    let before = s.prefs.to_saved();
    assert!(s.run("view.saveAs", &json!({"name": "late"})).is_err());
    assert_eq!(s.prefs.to_saved(), before);
    for i in 1..crate::VIEWS_MAX {
        s.run("view.saveAs", &json!({"name": format!("View {i}")})).unwrap();
    }
    let before = s.prefs.to_saved();
    assert!(s.run("view.saveAs", &json!({"name": "One more"})).is_err());
    assert_eq!(s.prefs.to_saved(), before);
    // Chosen, it's every folder's.
    s.run("view.apply", &json!({"name": "Late"})).unwrap();
    open(&mut s, "INBOX");
    assert!(s.list_look().shows("due") && s.arrange() == Arrange::Size);
    done(s);
}

/// The view the other folders show, replaced from the folder apart, keeps what was saved: neither
/// their next change nor the next start puts their own columns back in it.
#[test]
fn a_view_replaced_from_a_folder_apart_stays_as_saved() {
    let mut s = sample_session("folders-replace");
    s.run("view.saveAs", &json!({"name": "Mine"})).unwrap();
    open(&mut s, "Sent");
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    s.run("view.column", &json!({"name": "due", "on": true})).unwrap();
    s.run("view.saveAs", &json!({"name": "Mine", "replace": true})).unwrap();
    let kept = |s: &Session| s.prefs.views.own_of(ViewModule::Mail)[0].settings.clone();
    assert_eq!(kept(&s)["addedColumns"], json!(["due"]));
    open(&mut s, "INBOX");
    assert!(!s.list_look().shows("due"), "not theirs until it's chosen");
    s.run("view.preview", &json!({"on": false})).unwrap();
    assert_eq!((&kept(&s)["preview"], &kept(&s)["addedColumns"]), (&json!(false), &json!(["due"])));
    s.restore_views();
    assert_eq!(kept(&s)["addedColumns"], json!(["due"]), "after the next start");
    done(s);
}

/// What the views say is set is the list shown's; changed there, the others' view stays.
#[test]
fn the_views_say_what_the_list_shown_has() {
    let mut s = sent_apart("folders-now");
    let said = s.run("view.views", &json!({})).unwrap();
    assert_eq!((&said["settings"]["arrange"], &said["changed"]), (&json!("size"), &json!(true)), "{said}");
    open(&mut s, "INBOX");
    let said = s.run("view.views", &json!({})).unwrap();
    assert_eq!((&said["settings"]["arrange"], &said["changed"]), (&json!("date"), &json!(false)), "{said}");
    // The other way round: the others changed, this one as made.
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    open(&mut s, "Drafts");
    s.run("view.column", &json!({"name": "size", "on": false})).unwrap();
    assert!(s.view_changed(ViewModule::Mail, ""));
    open(&mut s, "INBOX");
    assert!(!s.view_changed(ViewModule::Mail, ""), "as it was made, here");
    done(s);
}

/// A heading collapsed in a folder isn't in one arranged otherwise, though named the same.
#[test]
fn headings_collapsed_stay_with_the_arrangement() {
    let mut s = sent_apart("folders-folded");
    open(&mut s, "INBOX");
    s.run("list.collapse", &json!({"heading": "Today", "collapsed": true})).unwrap();
    assert!(s.heading_collapsed("Today"));
    open(&mut s, "Drafts");
    assert!(s.heading_collapsed("Today"), "arranged alike: as before");
    open(&mut s, "Sent");
    assert!(!s.heading_collapsed("Today"));
    done(s);
}

/// A folder renamed or deleted elsewhere: the server's list no longer has it, nor are its columns
/// kept for another of its name. Those of other accounts stay, and an empty list says nothing.
#[test]
fn columns_go_with_a_folder_gone_from_the_server() {
    let mut s = sent_apart("folders-gone");
    let id = s.accounts[0].config.id.clone();
    let look = s.list_look();
    for place in [format!("folder:{id}/Projects"), "folder:other/Projects".to_string(), "all:inbox".to_string()] {
        s.prefs.folder_lists.insert(place, look.clone());
    }
    let mut folders = s.accounts[0].folders.clone();
    folders.retain(|f| f.path != "Projects" && f.path != "Projects/Short film");
    s.apply(Event::Folders { account: id.clone(), folders: s.accounts[0].folders.clone() });
    assert_eq!(s.prefs.folder_lists.len(), 4, "all still there");
    // One renamed here, not sent yet: the server's list hasn't its new name, and its columns wait.
    let store = s.store.clone().unwrap();
    let renamed = Op::RenameFolder { from: "Films".into(), to: "Projects".into() };
    store.add_op(&id, renamed.clone()).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders: folders.clone() });
    assert_eq!(s.prefs.folder_lists.len(), 4, "a change to the folders waits");
    store.remove_op(&id, &renamed).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders: folders.clone() });
    let left: Vec<&String> = s.prefs.folder_lists.keys().collect();
    assert_eq!(left, ["all:inbox", "folder:other/Projects", &format!("folder:{id}/Sent")]);
    // The one shown gone too: the Inbox is, with its own arrangement.
    folders.retain(|f| f.path != "Sent");
    s.apply(Event::Folders { account: id.clone(), folders });
    assert_eq!(s.prefs.folder_lists.len(), 2);
    assert_eq!((s.arrange(), s.has_own_list()), (Arrange::Date, false));
    s.prefs.folder_lists.insert(format!("folder:{id}/INBOX"), look);
    s.apply(Event::Folders { account: id, folders: Vec::new() });
    assert_eq!(s.prefs.folder_lists.len(), 3, "an empty list isn't one");
    done(s);
}

/// Arranged by folder, a folder's name is looked for once, not for each of its messages.
#[test]
fn a_folders_name_is_looked_for_once() {
    use crate::session::FOLDER_NAMES_LOOKED as LOOKED;
    let mut s = sample_session("folders-names");
    s.run("view.conversations", &json!({"on": false})).unwrap();
    assert!(s.list.len() > 5);
    LOOKED.set(0);
    s.run("view.arrange", &json!({"by": "folder"})).unwrap();
    s.run("view.reverseSort", &json!({"on": true})).unwrap();
    assert!((1..=4).contains(&LOOKED.get()), "{} for one folder's {} messages, listed twice", LOOKED.get(), s.list.len());
    done(s);
}
