// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The setting that has Quatrelle update itself.

use super::*;

/// On at first, and on when read from a preferences file written before it was there; kept when
/// turned off.
#[test]
fn update_automatically_defaults_on_and_survives_an_old_prefs_file() {
    let s = sample_session("update-automatically-default");
    assert!(s.prefs.update_automatically, "on at first");
    let mut saved = serde_json::to_value(&s.prefs).unwrap();
    saved.as_object_mut().map(|o| o.remove("updateAutomatically"));
    assert!(serde_json::from_value::<crate::Prefs>(saved).unwrap().update_automatically, "on for preferences kept before it");
    let mut s = s;
    s.run("options.updateAutomatically", &json!({"on": false})).unwrap();
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["updateAutomatically"], false);
    assert!(!serde_json::from_value::<crate::Prefs>(saved).unwrap().update_automatically, "off is kept");
}

/// The command switches without a value, and says what it set when given one.
#[test]
fn the_update_setting_switches_or_is_set() {
    let mut s = sample_session("update-automatically-command");
    assert_eq!(s.run("options.updateAutomatically", &json!({})).unwrap()["on"], false, "switched");
    assert!(!s.prefs.update_automatically);
    assert_eq!(s.run("options.updateAutomatically", &json!({})).unwrap()["on"], true, "switched back");
    assert_eq!(s.run("options.updateAutomatically", &json!({"on": true})).unwrap()["on"], true, "set, not switched");
    assert_eq!(s.run("options.updateAutomatically", &json!({"on": false})).unwrap()["on"], false);
    assert_eq!(s.run("options.updateAutomatically", &json!({"on": false})).unwrap()["on"], false, "set again");
}
