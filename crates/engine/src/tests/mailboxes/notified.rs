// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the new mail notification's sound (issue #308).

use super::*;

/// The system's new mail sound is on unless turned off, as a setting kept with the others
/// (`notifySound`); settings saved before it was one have it on.
#[test]
fn the_new_mail_sound_is_on_unless_turned_off() {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(s.prefs.notify_sound);
    assert_eq!(s.run("view.notifySound", &json!({"on": false})).unwrap(), json!({"on": false}));
    assert!(!s.prefs.notify_sound && s.prefs.notify, "the notifications stay");
    assert_eq!(serde_json::to_value(&s.prefs).unwrap()["notifySound"], json!(false));
    assert_eq!(s.run("view.notifySound", &json!({})).unwrap(), json!({"on": true}), "toggled");
    let before: crate::Prefs = serde_json::from_str(r#"{"notify": true}"#).unwrap();
    assert!(before.notify_sound);
}
