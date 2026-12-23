// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: File › Options › Notifications. A card per source, light and dark and right to left;
//! each switch runs its command; what the desktop hides is said, asked once per opening; a
//! notification to try; Do not disturb held shows under the modules and one click ends it. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the page is painted there.

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::Action;

/// A window tall enough for the whole page.
const PAGE: (usize, usize) = (1280, 2150);

/// The page shown, with Talk and Teams used.
fn page_app(name: &str) -> (MailApp, std::path::PathBuf, Rc<RefCell<Told>>) {
    let (mut a, dir, _, told) = talk_with_rooms(name);
    a.session.prefs.teams.on = true;
    a.act(Action::NotificationsOptions);
    (a, dir, told)
}

#[test]
fn the_page_has_a_card_for_each_source() {
    let (mut a, dir, told) = page_app("notices-page");
    told.borrow_mut().hidden = Some(NoticesHidden::DoNotDisturb);
    a.run("notify.quietHours", json!({"on": true}));
    a.run("notify.silence", json!({"for": "1h"}));
    let ctx = egui::Context::default();
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (code, dark, name) in [("en", false, "light"), ("en", true, "dark"), ("fr", false, "fr"), ("de", false, "de"), ("ar", false, "ar")] {
        a.ui.dark = Some(dark);
        a.ui.language = code.into();
        for _ in 0..4 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, PAGE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("notifications-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, PAGE);
        let shown = texts_of(&shapes);
        let wanted = [
            "Do not disturb",
            "Silence everything",
            "Quiet hours",
            "Your desktop is in Do Not Disturb: it hides notifications",
            "Mail",
            "Reminders",
            "Talk",
            "Teams",
            "For which messages",
            "What a conversation is set to on the Nextcloud server comes before what is chosen here: its bell changes it.",
            "Show reminders on top of other windows",
        ];
        for w in wanted {
            let w = crate::i18n::t(w);
            let at = texts_with(&shown, w);
            assert!(!at.is_empty(), "{code}: {w:?} in {shown:?}");
            assert!(at.iter().all(|r| r.left() >= 0.0 && r.right() <= PAGE.0 as f32), "{code}: {w:?} at {at:?}");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    // Off, a card is only its first switch.
    a.ui.language = "en".into();
    for source in ["mail", "reminders", "talk", "teams"] {
        a.run("notify.source", json!({"source": source, "show": false}));
    }
    let shown = settled_at(&ctx, &mut a, PAGE);
    assert!(texts_with(&shown, "Play a sound").is_empty() && texts_with(&shown, "For which messages").is_empty(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The switches run their commands, whichever source they are of.
#[test]
fn the_switches_change_the_settings() {
    let (mut a, dir, _) = page_app("notices-page-switches");
    let ctx = egui::Context::default();
    for (name, now) in [
        ("Silence everything", (|a: &MailApp| a.session.silence().is_some()) as fn(&MailApp) -> bool),
        ("Quiet hours", |a| a.session.prefs.notifying.quiet.hours),
        ("Reminders still come through", |a| !a.session.prefs.notifying.quiet.reminders),
        ("Talk calls still ring", |a| !a.session.prefs.notifying.quiet.calls),
        ("Show a desktop notification when new mail arrives", |a| a.session.prefs.notify),
        ("Show a notification when a reminder comes", |a| a.session.prefs.notifying.reminders),
        ("Ring when a call comes in", |a| a.session.prefs.talk_rings()),
        ("Show reminders on top of other windows", |a| a.session.prefs.reminders_on_top),
    ] {
        let was = now(&a);
        assert_eq!(control(&ctx, &mut a, name, PAGE).map(|c| c.0), Some(Some(was)), "{name}");
        press(&ctx, &mut a, name, PAGE);
        assert_eq!(now(&a), !was, "{name}");
        press(&ctx, &mut a, name, PAGE);
        assert_eq!(now(&a), was, "{name}, back");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The desktop is asked once as the page opens, never while it's elsewhere, and again at the next
/// opening; saying nothing, nothing is said.
#[test]
fn the_desktop_is_asked_once_as_the_page_opens() {
    let (mut a, dir, told) = page_app("notices-page-desktop");
    let ctx = egui::Context::default();
    a.ui.backstage = None;
    settled_at(&ctx, &mut a, PAGE);
    assert_eq!(told.borrow().asked, 0);
    a.act(Action::NotificationsOptions);
    let shown = settled_at(&ctx, &mut a, PAGE);
    assert_eq!(told.borrow().asked, 1);
    let warned = |shown: &[(String, egui::Rect)]| !texts_with(shown, "it hides notifications").is_empty();
    assert!(!warned(&shown));
    told.borrow_mut().hidden = Some(NoticesHidden::DoNotDisturb);
    assert!(warned(&settled_at(&ctx, &mut a, PAGE)));
    told.borrow_mut().hidden = Some(NoticesHidden::TurnedOff);
    let shown = settled_at(&ctx, &mut a, PAGE);
    assert!(!texts_with(&shown, "Your desktop's settings hide Quatrelle's notifications").is_empty() && !warned(&shown));
    a.ui.backstage = None;
    settled_at(&ctx, &mut a, PAGE);
    a.act(Action::NotificationsOptions);
    settled_at(&ctx, &mut a, PAGE);
    assert_eq!(told.borrow().asked, 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// "Try it" shows one, even while everything is silenced: it's asked for.
#[test]
fn try_it_shows_a_notification() {
    let (mut a, dir, told) = page_app("notices-page-try");
    a.run("notify.silence", json!({"for": "untilEnded"}));
    let ctx = egui::Context::default();
    press(&ctx, &mut a, "Try it", PAGE);
    assert_eq!(told.borrow().plain, [("Quatrelle".to_string(), "This is what a notification from Quatrelle looks like.".to_string())]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Silent, a struck bell is under the modules whatever is shown; clicked, the silence ends and it
/// goes, the quiet hours running with it too.
#[test]
fn the_silence_shows_under_the_modules_and_one_click_ends_it() {
    let (mut a, dir, _, _) = talk_with_rooms("notices-silent");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    let size = (1280, 800);
    assert!(control(&ctx, &mut a, "Do not disturb", size).is_none());
    a.run("notify.silence", json!({"for": "tomorrow"}));
    assert!(control(&ctx, &mut a, "Do not disturb", size).is_some());
    press(&ctx, &mut a, "Do not disturb", size);
    assert_eq!(a.session.silence(), None);
    assert!(control(&ctx, &mut a, "Do not disturb", size).is_none());
    a.run("notify.quietHours", json!({"on": true, "from": "00:00", "to": "00:00"}));
    assert!(control(&ctx, &mut a, "Do not disturb", size).is_some(), "{:?}", a.session.prefs.notifying.quiet);
    press(&ctx, &mut a, "Do not disturb", size);
    assert_eq!(a.session.silence(), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// The window with everything silenced and a conversation told of nothing: a struck bell under the
/// modules, another in the conversation's header, light and dark.
#[test]
fn the_struck_bells_in_the_window() {
    let (mut a, dir, _, _) = talk_with_rooms("notices-bells");
    let caps = NextcloudCaps { talk: true, chat: true, notification_levels: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    open(&mut a, "r1");
    a.run("notify.source", json!({"source": "talk", "of": "none"}));
    a.run("notify.silence", json!({"for": "1h"}));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, name) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..4 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1280, 700));
        }
        let png = pictures.as_ref().map(|d| d.join(format!("notifications-bells-{name}.png")));
        let (names, _) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, (1280, 700));
        for wanted in ["Do not disturb", "Notifications: Nothing"] {
            assert!(names.iter().any(|n| n == wanted), "{wanted:?}, {name}: {names:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The pages the settings were on lead to this one.
#[test]
fn the_older_pages_lead_here() {
    for section in ["mail", "teams"] {
        let (mut a, dir, _) = page_app(&format!("notices-page-from-{section}"));
        a.ui.backstage = Some(crate::backstage::Backstage::at(crate::backstage::Page::Options, section));
        let ctx = egui::Context::default();
        press(&ctx, &mut a, "Notifications settings", (1280, 2600));
        assert!(a.ui.backstage.as_ref().is_some_and(crate::backstage::Backstage::shows_notifications), "from {section}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
