// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: how the message list looks: every other message shaded, the categories by
//! name, a tagged message tinted; the table's columns moved; the checkboxes' column.

use super::*;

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
    let laid = ["flag", "attachments", "checkboxes", "importance", "icon", "from", "subject", "received", "size", "categories"];
    assert_eq!(moved["order"], json!(laid));
    assert_eq!(s.prefs.table_columns(), laid);
    // Again: the rest stand as they were moved.
    s.run("view.columnOrder", &json!({"order": ["received"]})).unwrap();
    assert_eq!(s.prefs.table_columns()[..3], ["received", "flag", "attachments"]);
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
    assert_eq!(s.prefs.table_columns()[0], "checkboxes");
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
