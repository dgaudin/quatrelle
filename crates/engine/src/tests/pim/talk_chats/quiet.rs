// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Talk's own notification settings, and Do not disturb: messages are silent, a call
//! still rings unless the user says otherwise, and a missed call isn't told.

use quatrelle_model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};
use quatrelle_model::pim::teams::NotifyOf;

use super::*;
use crate::ChatService;

const ACCOUNT: &str = "sample";

fn notice(id: i64, token: &str, kind: NoteKind, what: Noticed) -> TalkNotice {
    let actor = Some(NoteActor { id: "bob".into(), name: "Bob".into(), guest: false, federated: None });
    let note = TalkNote { id, token: token.into(), kind, at: NOW, actor, should_notify: true, room_name: String::new() };
    TalkNotice { note, what, fresh: true }
}

fn notices(s: &mut Session, list: Vec<TalkNotice>) {
    s.apply(event(talk::Event::Notices { account: ACCOUNT.into(), notices: list, first: false }));
}

#[test]
fn messages_are_silent_under_do_not_disturb_and_not_told_after() {
    let mut s = started("talk-quiet-1");
    s.run("notify.silence", &json!({"for": "1h"})).unwrap();
    news(&mut s, "r1", message("r1", 5, user("bob", "Bob")));
    notices(&mut s, vec![notice(1, "r2", NoteKind::Chat { message: 7, thread: None }, Noticed::Mention { text: "hi".into() })]);
    assert!(announced(&mut s).is_empty());
    s.run("notify.silence", &json!({"for": "end"})).unwrap();
    s.set_clock(NOW + 60, 0);
    // The same said again by the server isn't new.
    news(&mut s, "r1", message("r1", 5, user("bob", "Bob")));
    notices(&mut s, vec![notice(1, "r2", NoteKind::Chat { message: 7, thread: None }, Noticed::Mention { text: "hi".into() })]);
    assert!(announced(&mut s).is_empty());
    news(&mut s, "r1", message("r1", 6, user("bob", "Bob")));
    assert_eq!(announced(&mut s).len(), 1);
    // Ended before the window looked: what came in it isn't told either.
    s.run("notify.silence", &json!({"for": "1h"})).unwrap();
    news(&mut s, "r1", message("r1", 7, user("bob", "Bob")));
    notices(&mut s, vec![notice(2, "r2", NoteKind::Chat { message: 8, thread: None }, Noticed::Mention { text: "hi".into() })]);
    s.run("notify.silence", &json!({"for": "end"})).unwrap();
    s.set_clock(NOW + 120, 0);
    assert!(announced(&mut s).is_empty());
    done(s);
}

#[test]
fn a_call_goes_through_do_not_disturb_unless_told_not_to() {
    for (through, told) in [(true, true), (false, false)] {
        let mut s = started("talk-quiet-2");
        s.run("notify.silence", &json!({"for": "untilEnded"})).unwrap();
        s.run("notify.through", &json!({"calls": through})).unwrap();
        notices(&mut s, vec![notice(1, "r1", NoteKind::Call, Noticed::Ringing)]);
        assert_eq!(s.talk_ringing().map(|r| (r.desktop, r.sound)), Some((told, told)), "the bar in the window stays");
        // Not answered: a missed call, which waits in silence.
        s.set_clock(NOW + 50, 0);
        s.take_talk_ring_changes();
        assert!(announced(&mut s).is_empty());
        done(s);
    }
}

/// Talk goes on as it was with Teams' settings until one of them is changed; then each has its own.
#[test]
fn talk_keeps_what_it_had_and_goes_its_own_way() {
    let mut s = started("talk-quiet-3");
    s.prefs.teams.notify_only_direct = true;
    assert_eq!(s.prefs.chat_notify(ChatService::Talk).of, NotifyOf::Direct);
    s.run("teams.settings", &json!({"notify": false})).unwrap();
    let talk = s.prefs.chat_notify(ChatService::Talk);
    assert!(talk.show && talk.of == NotifyOf::Direct, "Teams' change isn't Talk's: {talk:?}");
    s.run("notify.source", &json!({"source": "talk", "of": "all", "sound": true, "text": false})).unwrap();
    let talk = s.prefs.chat_notify(ChatService::Talk);
    assert!(talk.sound && !talk.text && talk.of == NotifyOf::All);
    let teams = s.prefs.chat_notify(ChatService::Teams);
    assert!(!teams.show && !teams.sound && teams.of == NotifyOf::Direct, "{teams:?}");
    // Kept from one start to the next.
    let back: crate::Prefs = serde_json::from_value(serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(back.chat_notify(ChatService::Talk), talk);
    done(s);
}

/// "None" leaves a mention in a conversation at the default untold, whichever way it comes; one
/// with a level of its own, and an invitation, are told.
#[test]
fn none_is_none_but_where_the_conversation_says() {
    let mut s = started("talk-quiet-4");
    s.run("notify.source", &json!({"source": "talk", "of": "none"})).unwrap();
    rooms(&mut s, ACCOUNT, vec![room("dflt", "Default", 100), TalkRoom { notification_level: 2, ..room("ment", "Mentions", 100) }]);
    let mention = |id, token: &str| notice(id, token, NoteKind::Chat { message: id, thread: None }, Noticed::Mention { text: "hi".into() });
    notices(&mut s, vec![mention(1, "dflt"), mention(2, "ment")]);
    news(&mut s, "dflt", message("dflt", 9, user("bob", "Bob")));
    let a = announced(&mut s);
    assert_eq!(a.iter().map(|a| a.chat.as_str()).collect::<Vec<_>>(), [row_id(ACCOUNT, "ment")]);
    done(s);
}

/// The calls' sound was the mail's: turned off from the page, the mail's no longer takes it along.
#[test]
fn the_calls_ring_keeps_its_sound_when_the_mail_loses_its_own() {
    let mut s = started("talk-quiet-5");
    s.run("notify.source", &json!({"source": "mail", "sound": false})).unwrap();
    assert!(!s.prefs.notify_sound && s.prefs.talk_rings());
    s.run("notify.source", &json!({"source": "talk", "ring": false})).unwrap();
    assert!(!s.prefs.talk_rings());
    done(s);
}
