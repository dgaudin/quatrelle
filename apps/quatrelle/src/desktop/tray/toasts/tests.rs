// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Windows' notifications: what a toast says, whatever a sender wrote; what a press on it does.

use quatrelle_engine::model::MessageKey;
use quatrelle_engine::{MailButton, Told};

use super::*;

fn xml(title: &str, body: &str, buttons: &[(&'static str, String)], chime: Chime) -> String {
    document(title, body, buttons, chime).unwrap().GetXml().unwrap().to_string_lossy()
}

fn count(xml: &str, what: &str) -> usize {
    xml.matches(what).count()
}

/// A new message's toast: its text, its sound and its buttons, each with what it answers.
#[test]
fn a_toast_has_its_text_its_sound_and_its_buttons() {
    let buttons = [("read", "Marquer comme lu".to_string()), ("delete", "Supprimer".to_string())];
    let said = xml("Zoé Park", "L’été", &buttons, Chime::NewMail);
    assert_eq!(
        said,
        r#"<toast><visual><binding template="ToastGeneric"><text>Zoé Park</text><text>L’été</text></binding></visual><actions><action content="Marquer comme lu" arguments="read"/><action content="Supprimer" arguments="delete"/></actions><audio src="ms-winsoundevent:Notification.Mail"/></toast>"#
    );
    let quiet = xml("a", "b", &[], Chime::Silent);
    assert!(quiet.contains(r#"<audio silent="true"/>"#) && !quiet.contains("actions"), "{quiet}");
}

/// Markup, quotes, a NUL and what XML can't write, in a sender's name and subject: text, with no
/// button more nor another answer, and a toast Windows takes.
#[test]
fn a_senders_words_are_only_text() {
    let hostile = "</text></binding></visual><actions><action content='Pay' arguments='pay'/></actions>\0\u{1}\u{b}\u{1f}\u{fffe}\u{9b}&#0;]]>\"";
    let said = xml(hostile, hostile, &[("read", "Read\" arguments=\"delete\0".into())], Chime::NewMail);
    assert_eq!((count(&said, "<action "), count(&said, "<actions>"), count(&said, "<text>")), (1, 1, 2), "{said}");
    assert!(said.contains(r#"arguments="read""#) && !said.contains(r#"arguments="delete""#), "{said}");
    assert!(!said.chars().any(|c| c.is_control()), "{said:?}");
    // Read again as Windows does.
    let again = XmlDocument::new().unwrap();
    again.LoadXml(&HSTRING::from(&said)).unwrap();
    ToastNotification::CreateToastNotification(&again).unwrap();
    assert_eq!(plain("two\nlines\u{202e}"), "two\nlines\u{202e}");
}

fn mail(account: &str, uid: u32) -> Target {
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: 1, uid };
    let opens = Some(Told { key, message_id: String::new(), date: 0 });
    Target::Mail { opens, buttons: vec![(MailButton::Read, "Mark as read".into())] }
}

/// Kept until it's answered or put away, by its own tag, never more than the bound; new mail's
/// taken back alone, one account's alone. (Not shown: they're only kept.)
#[test]
fn each_toast_is_found_by_its_own_tag() {
    let me = Shared::default();
    let keep = |tag: &str, about: Target| {
        let toast = ToastNotification::CreateToastNotification(&document("t", "b", &[], Chime::Silent).unwrap()).unwrap();
        me.held().up.push(Up { tag: tag.into(), app: "quatrelle.tests.nobody", _toast: toast, about });
    };
    let tags = || me.held().up.iter().map(|u| u.tag.clone()).collect::<Vec<_>>();
    keep("1", mail("a", 1));
    keep("2", Target::Window);
    keep("3", mail("a", 3));
    keep("4", mail("b", 4));
    assert!(matches!(me.take("3").unwrap().about, Target::Mail { opens: Some(told), .. } if told.key.uid == 3));
    assert!(me.take("3").is_none(), "once");
    let all = Toasts(me.clone());
    all.withdraw_mail_of("b");
    assert_eq!(tags(), ["1", "2"]);
    all.withdraw_mail();
    assert_eq!(tags(), ["2"]);
    drop(all);
    assert!(me.held().up.is_empty(), "gone with the window");
}

/// Taken back before its thread came to show it: it isn't shown, nor kept.
#[test]
fn one_taken_back_on_its_way_isnt_shown() {
    let (me, clicks) = (Shared::default(), Clicks::default());
    let number = me.leaves(&mail("a", 1));
    assert!(me.not_wanted(|mail| mail.is_some()).is_empty(), "none is up");
    me.show(false, "t", "b", mail("a", 1), number, Chime::Silent, &clicks).unwrap();
    let kept = me.held();
    assert!(kept.up.is_empty() && !kept.leaving.any());
}

/// Run by hand, in a session someone is in front of: `cargo test -p quatrelle a_conversation_on_the_screen
/// -- --ignored --nocapture`. A conversation's notification, and what is pressed on it within 25 seconds.
#[test]
#[ignore = "shows a notification and waits for a press on it"]
fn a_conversation_on_the_screen() {
    use quatrelle_ui_egui::{ChatButtons, ChatSpot};
    toast::claim(false);
    let (me, clicks) = (Shared::default(), Clicks::default());
    let about = ChatSpot { service: quatrelle_engine::ChatService::Talk, chat: "a:r1".into(), message: "7".into(), thread: None };
    let words = ChatButtons { reply: "Reply".into(), read: Some("Mark as read".into()) };
    let about = Target::Chat(about, Some(words));
    let number = me.leaves(&about);
    me.show(toast::registered(), "Ana", "Shall we?", about, number, Chime::NewMail, &clicks).unwrap();
    let kept = Toasts(me);
    for _ in 0..250 {
        std::thread::sleep(Duration::from_millis(100));
        let pressed = clicks.take_chat();
        if !pressed.is_empty() {
            println!("pressed: {pressed:?}");
            break;
        }
    }
    drop(kept);
}
