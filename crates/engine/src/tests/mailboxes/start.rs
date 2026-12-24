// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the folder shown as Quatrelle opens, and the reminder new events start with (File ›
//! Options).

use super::*;
use crate::View;

/// Quatrelle opened again on the same data folder with these settings.
fn opened_again(s: Session) -> Session {
    let saved = serde_json::to_value(&s.prefs).unwrap();
    let store = s.store.clone();
    drop(s);
    let mut s = Session::open(store, quatrelle_model::dates::Clock::new(NOW, 0));
    s.prefs = crate::Prefs::from_saved(&saved).unwrap().0;
    s.open_at_start();
    s
}

fn on(folder: &str) -> View {
    View::Folder { account: "sample".into(), folder: folder.into() }
}

/// The Inbox at first; the folder last shown, or one chosen, once asked for.
#[test]
fn it_opens_on_the_folder_chosen() {
    let mut s = sample_session("start-chosen");
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let mut s = opened_again(s);
    assert_eq!(s.view, on("INBOX"), "as ever");
    assert_eq!(serde_json::to_value(&s.prefs).unwrap().get("defaults"), None, "what's looked at isn't kept unless it's for this");

    s.run("options.startFolder", &json!({"at": "last"})).unwrap();
    for folder in ["Drafts", "Sent"] {
        s.run("folder.open", &json!({"account": "sample", "folder": folder})).unwrap();
        s = opened_again(s);
        assert_eq!(s.view, on(folder));
    }
    s.run("folder.unified", &json!({})).unwrap();
    s = opened_again(s);
    assert!(matches!(s.view, View::Unified { role: FolderRole::Inbox }));

    s.run("options.startFolder", &json!({"at": "folder", "account": "sample", "folder": "Drafts"})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    s = opened_again(s);
    assert_eq!(s.view, on("Drafts"));
    assert!(!s.list.is_empty() || s.folder_state("sample", "Drafts").messages.is_empty(), "its list is shown");
    done(s);
}

/// The folder chosen follows its new name; deleted, or its account gone, or a settings file that
/// says anything: the Inbox.
#[test]
fn a_folder_gone_is_the_inbox() {
    let mut s = sample_session("start-gone");
    s.run("folder.create", &json!({"account": "sample", "name": "Quarries"})).unwrap();
    s.run("options.startFolder", &json!({"at": "folder", "account": "sample", "folder": "Quarries"})).unwrap();
    s.run("folder.rename", &json!({"account": "sample", "folder": "Quarries", "name": "Clients"})).unwrap();
    s = opened_again(s);
    assert_eq!(s.view, on("Clients"));
    s.run("folder.delete", &json!({"account": "sample", "folder": "Clients"})).unwrap();
    s = opened_again(s);
    assert_eq!(s.view, on("INBOX"));
    for bad in [json!({}), json!({"at": "end"}), json!({"at": "folder"}), json!({"at": "folder", "account": "sample", "folder": "Nowhere"})] {
        assert!(s.run("options.startFolder", &bad).is_err(), "{bad}");
    }
    for odd in [
        json!({"start": {"at": "folder", "account": "gone", "folder": "INBOX"}}),
        json!({"start": {"at": "folder", "account": "", "folder": ""}}),
        json!({"start": {"at": "moon"}}),
        json!({"start": 4}),
        json!({"start": {"at": "last"}, "lastView": {"kind": "folder", "account": "gone", "folder": "x".repeat(100_000)}}),
        json!({"start": {"at": "last"}, "lastView": {"kind": "empty"}}),
        json!({"start": {"at": "last"}}),
    ] {
        s.prefs = crate::Prefs::from_saved(&json!({"defaults": odd})).unwrap().0;
        s.open_at_start();
        assert_eq!(s.view, on("INBOX"), "{odd}");
    }
    done(s);
}

/// The reminders of new events: Outlook's until others are chosen, or none; what isn't a time before
/// the start is refused, or read as the first.
#[test]
fn the_default_reminders_are_kept() {
    let mut s = sample_session("default-reminders");
    let now = |s: &Session| (s.prefs.defaults.reminder_for(false), s.prefs.defaults.reminder_for(true));
    assert_eq!(now(&s), (Some(15), Some(18 * 60)));
    s.run("calendar.defaultReminder", &json!({"minutes": null})).unwrap();
    assert_eq!(now(&s), (None, Some(18 * 60)));
    s.run("calendar.defaultReminder", &json!({"minutes": 30, "allDay": 0})).unwrap();
    let (p, _) = crate::Prefs::from_saved(&serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!((p.defaults.reminder, p.defaults.all_day_reminder), (Some(30), Some(0)));
    for bad in [json!({"minutes": -1}), json!({"minutes": 1e9}), json!({"allDay": "1 day"}), json!({"minutes": 5, "allDay": 99_999_999})] {
        assert!(s.run("calendar.defaultReminder", &bad).is_err(), "{bad}");
    }
    assert_eq!(now(&s), (Some(30), Some(0)), "nothing is changed by half");
    let (p, _) = crate::Prefs::from_saved(&json!({"defaults": {"reminder": -5, "allDayReminder": "x"}})).unwrap();
    assert_eq!((p.defaults.reminder, p.defaults.all_day_reminder), (Some(15), Some(18 * 60)));
    // An event made by a command says its own reminder: none unless given.
    s.run("event.create", &json!({"summary": "By command", "start": "2026-10-28T10:00"})).unwrap();
    let made = s.agenda(NOW - 10 * 86_400, NOW + 30 * 86_400).into_iter().find(|i| i.summary == "By command").unwrap();
    assert_eq!(made.reminder, None);
    done(s);
}
