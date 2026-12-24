// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the commands classic Outlook's keys reach from any module.

use super::*;
use crate::Module;

/// No key runs two commands: the window would run the first and never the other.
#[test]
fn every_key_is_one_commands() {
    let reg = crate::cmd::registry();
    let mut seen = std::collections::HashMap::new();
    for c in reg.all().iter().filter(|c| !c.shortcut.is_empty()) {
        for key in c.shortcut.split(" / ") {
            let was = seen.insert(key.to_ascii_lowercase(), c.id);
            assert_eq!(was, None, "{key} runs {} too", c.id);
        }
    }
    for (key, id) in [
        ("Mod+Y", "folder.open"),
        ("Mod+Shift+I", "folder.inbox"),
        ("Mod+Shift+O", "folder.outbox"),
        ("Mod+Shift+A", "event.create"),
        ("Mod+Shift+Q", "event.createMeeting"),
        ("Mod+Shift+C", "contact.create"),
        ("Mod+Shift+K", "task.create"),
        ("Mod+Shift+G", "mail.flagCustom"),
        ("Mod+Shift+F", "search.advanced"),
        ("F11", "contact.list"),
        ("F6", "view.nextPane"),
        ("Shift+F6", "view.previousPane"),
        ("F10", "view.keyTips"),
    ] {
        assert_eq!(reg.by_shortcut(key).map(|c| c.id), Some(id), "{key}");
    }
}

/// The Inbox of the folder's own account, from any module.
#[test]
fn the_inbox_from_any_module() {
    let mut s = sample_session("keys-inbox");
    s.run("folder.outbox", &json!({})).unwrap();
    s.run("view.module", &json!({"name": "calendar"})).unwrap();
    let r = s.run("folder.inbox", &json!({})).unwrap();
    assert_eq!((s.module, r["folder"].as_str()), (Module::Mail, Some("INBOX")));
    assert!(matches!(&s.view, View::Folder { account, folder } if account == "sample" && folder == "INBOX"));
    assert!(s.run("folder.inbox", &json!({"account": "nobody"})).is_err());
}

/// The advanced search's fields make the search box's query, and one at least is asked for.
#[test]
fn the_advanced_search_by_its_fields() {
    let mut s = sample_session("keys-advanced");
    s.run("view.module", &json!({"name": "people"})).unwrap();
    assert!(s.run("search.advanced", &json!({})).is_err());
    assert_eq!(s.module, Module::People, "refused, nothing moved");
    s.run("search.advanced", &json!({"subject": "q3 plan", "unread": true, "other": "larger:1MB"})).unwrap();
    assert_eq!(s.module, Module::Mail);
    assert_eq!(s.search.as_ref().map(|(q, _)| q.as_str()), Some(r#"subject:"q3 plan" is:unread larger:1MB"#));
}

/// A meeting has guests, and agents are asked, with whom it goes to; the appointment stays
/// `event.create`'s.
#[test]
fn a_meeting_asks_for_its_guests() {
    let mut s = sample_session("keys-meeting");
    let bare = json!({"summary": "Zyxplan", "start": "2026-12-10T10:00"});
    assert!(s.run("event.createMeeting", &bare).is_err());
    assert!(s.find_events("Zyxplan", crate::EventWhen::All, None, None, 5).is_empty(), "nothing made");
    let invited = json!({"summary": "Zyxplan", "start": "2026-12-10T10:00", "attendees": "ana@studio.example"});
    let reg = crate::cmd::registry();
    let asks = reg.get("event.createMeeting").and_then(|c| c.asks).unwrap();
    assert!(asks(&s, &bare) && asks(&s, &invited));
    assert_eq!(s.agent_writes_to("event.createMeeting", &invited), ["ana@studio.example"]);
    assert!(reg.params_of("event.createMeeting").contains("location"), "the appointment's fields too");
}

/// Custom's dates on the selected message; without any, it says what's missing and flags nothing.
#[test]
fn the_custom_flag_wants_a_date() {
    let mut s = sample_session("keys-flag");
    s.run("list.first", &json!({})).unwrap();
    let key = s.list.first().unwrap().key.clone();
    let was = s.summary(&key).unwrap().flags.flagged;
    assert!(s.run("mail.flagCustom", &json!({})).is_err());
    assert_eq!(s.summary(&key).unwrap().flags.flagged, was);
    s.run("mail.flagCustom", &json!({"due": "tomorrow"})).unwrap();
    assert!(s.summary(&key).unwrap().flags.flagged);
}

/// The panes and the ribbon's letters are the window's: said, not an error of nothing.
#[test]
fn what_only_the_window_does_says_so() {
    let mut s = sample_session("keys-window");
    for id in ["view.nextPane", "view.previousPane", "view.keyTips"] {
        let e = s.run(id, &json!({})).unwrap_err();
        assert!(matches!(&e, crate::CmdError::Disabled(why) if why.contains("window")), "{id}: {e:?}");
    }
}
