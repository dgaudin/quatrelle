// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: how the message list looks: every other message shaded, the categories by
//! name, a tagged message tinted; the table's columns moved; the checkboxes' column.

use super::*;

mod folders;
mod formatting;

/// Every other message shaded: off at first, switched by its command, kept with the
/// preferences, and read back as saved.
#[test]
fn every_other_message_is_shaded_when_asked() {
    let mut s = Session::blank();
    assert!(!s.prefs.striped_list, "off at first");
    assert_eq!(s.run("view.stripedList", &json!({})).unwrap()["on"], true);
    assert_eq!(s.run("view.stripedList", &json!({"on": true})).unwrap()["on"], true, "stays on");
    let saved = s.prefs.to_saved();
    assert_eq!(saved["stripedList"], true);
    assert!(crate::session::Prefs::from_saved(&saved).is_some_and(|(p, _)| p.striped_list));
    assert_eq!(s.run("view.stripedList", &json!({"on": false})).unwrap()["on"], false);
    assert_eq!(s.run("view.stripedList", &json!({"on": "yes"})).unwrap()["on"], true, "not a yes or no: the other way");
}

/// The categories by name and a tagged message tinted: both off at first, switched by their
/// commands, kept with the preferences.
#[test]
fn category_names_and_tint_are_switched() {
    let mut s = Session::blank();
    assert!(!s.prefs.category_names && !s.prefs.category_tint, "off at first");
    for (id, key) in [("view.categoryNames", "categoryNames"), ("view.categoryTint", "categoryTint")] {
        assert_eq!(s.run(id, &json!({})).unwrap()["on"], true, "{id}");
        assert_eq!(s.prefs.to_saved()[key], true, "{key}");
        assert_eq!(s.run(id, &json!({"on": false})).unwrap()["on"], false, "{id}");
    }
    s.run("view.categoryTint", &json!({"on": true})).unwrap();
    assert!(crate::session::Prefs::from_saved(&s.prefs.to_saved()).is_some_and(|(p, _)| p.category_tint && !p.category_names));
}

/// The table's columns moved: those named first, the rest as they stand; put back; a column it
/// doesn't know, one named twice or too many refused, changing nothing.
#[test]
fn the_tables_columns_are_moved() {
    let mut s = Session::blank();
    let own = crate::session::TABLE_COLUMNS;
    assert_eq!(s.run("view.columnOrder", &json!({})).unwrap()["order"], json!(own));
    let moved = s.run("view.columnOrder", &json!({"order": ["flag", "attachments"]})).unwrap();
    let rest = own.into_iter().filter(|c| !["flag", "attachments"].contains(c));
    let laid: Vec<&str> = ["flag", "attachments"].into_iter().chain(rest).collect();
    assert_eq!(moved["order"], json!(laid));
    assert_eq!(s.list_look().columns(), laid);
    // Again: the rest stand as they were moved.
    s.run("view.columnOrder", &json!({"order": ["received"]})).unwrap();
    assert_eq!(s.list_look().columns()[..3], ["received", "flag", "attachments"]);
    let before = s.prefs.column_order.clone();
    let too_many: Vec<&str> = own.iter().chain(own.iter()).copied().collect();
    for bad in
        [json!({"order": ["zoe"]}), json!({"order": ["flag", "flag"]}), json!({"order": "flag"}), json!({"order": too_many}), json!({"order": [3]})]
    {
        assert!(s.run("view.columnOrder", &bad).is_err(), "{bad}");
        assert_eq!(s.prefs.column_order, before, "{bad}: nothing changed");
    }
    assert_eq!(s.run("view.columnOrder", &json!({"reset": true})).unwrap()["order"], json!(own));
    assert!(s.prefs.column_order.is_empty());
    // Moved back to Quatrelle's own: nothing kept.
    s.run("view.columnOrder", &json!({"order": own})).unwrap();
    assert!(s.prefs.column_order.is_empty());
}

/// The checkboxes' column (#358): off at first, chosen like the other columns, first in the
/// table's order and kept with the preferences; its heading selects every message, or none.
#[test]
fn the_checkboxes_column_is_chosen_and_selects_all_or_none() {
    let mut s = sample_session("list-look-checkboxes");
    assert!(!s.prefs.checkbox_column, "off at first");
    assert_eq!(s.list_look().columns()[0], "checkboxes");
    assert_eq!(s.run("view.column", &json!({"name": "checkboxes"})).unwrap()["on"], true);
    assert!(s.prefs.checkbox_column && s.prefs.hidden_columns.is_empty());
    let (back, _) = crate::session::Prefs::from_saved(&s.prefs.to_saved()).unwrap();
    assert!(back.checkbox_column, "kept with the preferences");
    assert_eq!(s.run("view.column", &json!({"name": "checkboxes", "on": false})).unwrap()["on"], false);
    assert!(!s.prefs.checkbox_column);

    assert!(s.list.len() > 1);
    let k = s.list[0].key.clone();
    s.run("list.open", &json!({"key": k.to_id()})).unwrap();
    assert_eq!(s.run("list.selectAll", &json!({})).unwrap()["selected"], s.list.len());
    assert_eq!(s.run("list.selectNone", &json!({})).unwrap()["selected"], 0);
    assert!(s.selection.is_empty() && s.reading.is_none(), "nothing read");
    // Nothing selected already: still none.
    assert_eq!(s.run("list.selectNone", &json!({})).unwrap()["selected"], 0);
}

/// The columns added (off at first), left out again, wide as asked and back; a name the table
/// doesn't know, or a width that isn't one, refused and changing nothing.
#[test]
fn columns_are_added_and_made_wider() {
    let mut s = sample_session("list-look-added");
    for name in crate::session::ADDED_COLUMNS {
        assert!(!s.list_look().shows(name), "{name}: off at first");
        assert_eq!(s.run("view.column", &json!({"name": name})).unwrap()["on"], true, "{name}");
        assert!(s.list_look().shows(name), "{name}");
    }
    assert_eq!(s.run("view.column", &json!({"name": "cc"})).unwrap()["on"], false);
    assert_eq!(s.run("view.column", &json!({"name": "from", "on": false})).unwrap()["on"], false, "the sender can be left out");
    assert!(s.run("view.column", &json!({"name": "subject"})).is_err(), "the subject stays");
    assert_eq!(s.run("view.columnWidth", &json!({"name": "sent", "width": 90})).unwrap()["widths"], json!({"sent": 90}));
    let bounds = crate::session::column_bounds("size").unwrap();
    s.run("view.columnWidth", &json!({"name": "size", "width": 1e12})).unwrap();
    assert_eq!(s.list_look().widths["size"], bounds.1, "within reason");
    let before = s.list_look();
    for bad in [json!({}), json!({"name": "zoe", "width": 90}), json!({"name": "icon", "width": 90}), json!({"name": "size", "width": "wide"})] {
        assert!(s.run("view.columnWidth", &bad).is_err(), "{bad}");
        assert_eq!(s.list_look(), before, "{bad}: nothing changed");
    }
    // Kept with the preferences.
    let (back, unread) = crate::session::Prefs::from_saved(&s.prefs.to_saved()).unwrap();
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(back.shared_look(), before);
    s.run("view.columnWidth", &json!({"name": "size", "width": null})).unwrap();
    assert!(!s.list_look().widths.contains_key("size"), "as the table sets it");
    assert_eq!(s.run("view.columnWidth", &json!({"reset": true})).unwrap()["widths"], json!({}));
}

/// A folder's own columns and sort: what's changed there stays there; given to every folder;
/// dropped, it shares again; they follow a folder renamed and go with one deleted.
#[test]
fn a_folder_keeps_columns_of_its_own() {
    let mut s = sample_session("list-look-own");
    let account = s.accounts[0].config.id.clone();
    let open = |s: &mut Session, folder: &str| {
        s.run("folder.open", &json!({"account": account, "folder": folder})).unwrap();
    };
    open(&mut s, "Sent");
    let shared = s.list_look();
    assert_eq!(s.run("view.ownColumns", &json!({})).unwrap()["on"], true);
    assert_eq!(s.list_look(), shared, "those it showed, to begin with");
    s.run("view.column", &json!({"name": "to", "on": true})).unwrap();
    s.run("view.arrange", &json!({"by": "sent", "reverse": true})).unwrap();
    s.run("view.columnOrder", &json!({"order": ["to"]})).unwrap();
    let sent = s.list_look();
    assert!(sent.shows("to") && s.reverse_sort() && s.arrange() == Arrange::Sent);
    assert!(s.list.windows(2).all(|w| w[0].date <= w[1].date), "sorted as it says");
    open(&mut s, "INBOX");
    assert_eq!(s.list_look(), shared, "the others stay as they were");
    assert!(!s.has_own_list() && s.arrange() == Arrange::Date);
    assert!(s.list.windows(2).all(|w| w[0].received_at() >= w[1].received_at()));
    // And what's changed there doesn't reach it.
    s.run("view.column", &json!({"name": "size", "on": false})).unwrap();
    open(&mut s, "Sent");
    assert_eq!(s.list_look(), sent);
    let (back, unread) = crate::session::Prefs::from_saved(&s.prefs.to_saved()).unwrap();
    assert!(unread.is_empty() && back.folder_lists == s.prefs.folder_lists, "read back as saved");
    // Given to every folder: none has its own then.
    assert!(s.run("view.giveColumns", &json!({"to": "some"})).is_err());
    s.run("view.giveColumns", &json!({"to": "all"})).unwrap();
    assert!(s.prefs.folder_lists.is_empty());
    open(&mut s, "INBOX");
    assert_eq!(s.list_look(), sent);
    // Its own dropped: the others' again.
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    s.run("view.arrange", &json!({"by": "size"})).unwrap();
    assert_eq!(s.run("view.ownColumns", &json!({"on": false})).unwrap()["on"], false);
    assert_eq!(s.arrange(), Arrange::Sent);
    // Renamed, moved and deleted.
    let own = |s: &Session| s.prefs.folder_lists.keys().cloned().collect::<Vec<_>>();
    s.prefs.folder_lists = [("Work", "a"), ("Work/2026", "b"), ("Works", "c")]
        .map(|(f, _)| (format!("folder:{account}/{f}"), sent.clone()))
        .into_iter()
        .chain([("folder:other/Work".to_string(), sent.clone())])
        .collect();
    s.lists_follow_folder(&account, "Work", "Archive/Job", Some('/'));
    let at = |f: &str| format!("folder:{account}/{f}");
    let mut want = vec![at("Archive/Job"), at("Archive/Job/2026"), at("Works"), "folder:other/Work".to_string()];
    want.sort();
    assert_eq!(own(&s), want);
    s.lists_forget(&account, Some("Archive/Job"), Some('/'));
    assert!(own(&s).len() == 2 && own(&s).contains(&at("Works")), "{:?}", own(&s));
    s.lists_forget(&account, None, None);
    assert_eq!(own(&s), ["folder:other/Work"]);
    done(s);
}

/// The columns' own arrangements: each sorts and heads the list by what its column says, a
/// follow-up's day set or undone moves the message at once.
#[test]
fn added_columns_arrange_the_list() {
    let mut s = sample_session("list-look-arrange");
    s.run("view.conversations", &json!({"on": false})).unwrap();
    let n = s.list.len();
    for arrange in Arrange::EVERY {
        for reverse in [false, true] {
            s.run("view.arrange", &json!({"by": arrange.code(), "reverse": reverse})).unwrap();
            assert_eq!((s.list.len(), s.arrange()), (n, arrange));
            assert!(matches!(s.rows()[0], Row::Header(_) | Row::Group(_)), "{arrange:?}: under a heading");
        }
    }
    s.run("view.arrange", &json!({"by": "due"})).unwrap();
    let last = s.list[n - 1].key.clone();
    let today = quatrelle_model::dates::today(&s.clock);
    s.run("list.open", &json!({"key": last.to_id()})).unwrap();
    s.follow_up_set_for(&[s.list[n - 1].clone()], None, Some(Some(today - 1)), None, None).unwrap();
    assert_eq!(s.list[0].key, last, "due before the others");
    assert_eq!(s.rows()[0], Row::Header("Overdue"));
    s.run("edit.undo", &json!({})).unwrap();
    assert_ne!(s.rows()[0], Row::Header("Overdue"), "undone: not due any more");
    done(s);
}

/// A saved view keeps the columns added, their order and their widths; one from before leaves
/// them as they are; saved in a folder with its own, it keeps those shown there.
#[test]
fn a_view_keeps_the_columns_added_moved_and_widened() {
    let mut s = sample_session("list-look-view");
    s.run("view.column", &json!({"name": "cc", "on": true})).unwrap();
    s.run("view.columnOrder", &json!({"order": ["cc"]})).unwrap();
    s.run("view.columnWidth", &json!({"name": "cc", "width": 77})).unwrap();
    s.run("view.saveAs", &json!({"name": "Copies"})).unwrap();
    let kept = s.list_look();
    s.run("view.apply", &json!({"view": "standard"})).unwrap();
    s.run("view.reset", &json!({})).unwrap();
    assert_eq!(s.list_look(), crate::session::ListLook::default(), "Quatrelle's own has none");
    s.run("view.apply", &json!({"name": "Copies"})).unwrap();
    assert_eq!(s.list_look(), kept);
    // In a folder with its own: those it shows are the view's.
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    s.run("view.column", &json!({"name": "due", "on": true})).unwrap();
    s.run("view.saveAs", &json!({"name": "Due"})).unwrap();
    let own = s.list_look();
    assert!(own.shows("due"));
    s.run("view.apply", &json!({"name": "Copies"})).unwrap();
    assert_eq!(s.list_look(), kept, "a view chosen there is seen there");
    s.run("view.apply", &json!({"name": "Due"})).unwrap();
    assert_eq!(s.list_look(), own);
    done(s);
}

/// By the commands: a folder renamed keeps its columns, one deleted for good leaves none.
#[test]
fn a_renamed_folder_keeps_its_columns() {
    let mut s = sample_session("list-look-renamed");
    let account = s.accounts[0].config.id.clone();
    s.run("folder.open", &json!({"account": account, "folder": "Projects"})).unwrap();
    s.run("view.ownColumns", &json!({"on": true})).unwrap();
    s.run("view.column", &json!({"name": "due", "on": true})).unwrap();
    s.run("folder.rename", &json!({"folder": "Projects", "name": "Films"})).unwrap();
    // On view as it's renamed: still its own, and what's changed then is its alone.
    assert!(s.has_own_list() && s.list_look().shows("due"));
    let shared = s.prefs.added_columns.clone();
    s.run("view.column", &json!({"name": "cc", "on": true})).unwrap();
    assert_eq!(s.prefs.added_columns, shared);
    s.run("folder.open", &json!({"account": account, "folder": "Films"})).unwrap();
    assert!(s.has_own_list() && s.list_look().shows("due"), "{:?}", s.prefs.folder_lists.keys());
    assert_eq!(s.prefs.folder_lists.len(), 1);
    s.run("folder.delete", &json!({"folder": "Films"})).unwrap();
    s.run("folder.delete", &json!({"folder": "Trash/Films"})).unwrap();
    assert!(s.prefs.folder_lists.is_empty(), "{:?}", s.prefs.folder_lists.keys());
    done(s);
}
