// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the new mail notification's sound (issue #308), the notifications' settings by
//! source and Do not disturb over them.

use super::*;

mod told;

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

/// A refused command changes nothing; the older commands and the page's change the same settings.
#[test]
fn a_source_is_set_whole_or_not_at_all() {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    for bad in [
        json!({}),
        json!({"source": "fax", "show": false}),
        json!({"source": "mail", "show": false, "sound": 1}),
        json!({"source": "mail", "show": false, "of": "all"}),
        json!({"source": "teams", "show": false, "of": "some"}),
        json!({"source": "teams", "show": false, "ring": true}),
    ] {
        assert!(s.run("notify.source", &bad).is_err(), "{bad}");
    }
    assert_eq!(serde_json::to_value(&s.prefs).unwrap().get("notifying"), None, "nothing changed, nothing saved");
    assert!(s.prefs.notify && s.prefs.teams.notify);
    s.run("notify.source", &json!({"source": "mail", "show": false, "text": false})).unwrap();
    assert!(!s.prefs.notify && s.prefs.notify_sound && !s.prefs.notifying.mail_text);
    s.run("notify.source", &json!({"source": "reminders", "sound": false})).unwrap();
    assert!(s.prefs.notifying.reminders && !s.prefs.notifying.reminders_sound && s.reminders_told());
    // What a file says that can't be read is as at first, the other settings kept.
    let odd: crate::Prefs = serde_json::from_str(r#"{"notify": false, "notifying": {"quiet": 3}}"#).unwrap();
    assert!(!odd.notify && odd.notifying == crate::Notifying::default());
}

/// A reminder goes through Do not disturb unless the user says otherwise.
#[test]
fn a_reminder_goes_through_do_not_disturb_unless_told_not_to() {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    let said = s.run("notify.silence", &json!({"for": "30m"})).unwrap();
    assert_eq!(said, json!({"silent": true, "until": NOW + 1_800}));
    assert!(s.reminders_told());
    s.run("notify.through", &json!({"reminders": false})).unwrap();
    assert!(!s.reminders_told() && s.reminders_silenced());
    s.set_clock(NOW + 1_800, 0);
    assert!(s.reminders_told() && !s.reminders_silenced());
    assert!(s.run("notify.silence", &json!({"for": "a while"})).is_err());
}

#[test]
fn quiet_hours_are_checked_before_they_are_kept() {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    let before = s.prefs.notifying.clone();
    for bad in [json!({"on": true, "from": "25:00"}), json!({"on": true, "to": 7}), json!({"on": true, "days": [7]}), json!({"on": true, "days": 1})]
    {
        assert!(s.run("notify.quietHours", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.notifying, before);
    let said = s.run("notify.quietHours", &json!({"on": true, "from": "21:30", "to": "06:00", "days": [4, 0, 4]})).unwrap();
    assert_eq!(said, json!({"on": true, "from": "21:30", "to": "06:00", "days": [0, 4]}));
}
