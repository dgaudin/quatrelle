// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: how the message list looks: every other message shaded, the categories by
//! name, a tagged message tinted.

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
