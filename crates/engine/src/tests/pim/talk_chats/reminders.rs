// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a Talk message's reminder in the Reminders window, beside the calendar's and the
//! tasks'. It comes due from the server's notification as the worker reads it (`Event::Notices`,
//! then `Event::Reminders`), and is told once, there: never as an ordinary Talk notification too.
//! Opening it goes to its message (`talk.openHit`, a conversation that isn't open too);
//! dismissing it tells the server nothing; a snooze is a new reminder on the server, and until
//! the server took it the reminder stays due.

use quatrelle_model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};
use quatrelle_model::pim::teams::{ChatSetting, Outcome, SetReminder};

use super::actions::{checked, full_caps};
use super::*;
use crate::session::pim::chat_reminder_key;
use crate::{ChatReminder, ChatService, DueReminder};

const ACCOUNT: &str = "sample";
/// When the reminder on Carl's message 17 of `r1` came due.
const DUE: i64 = NOW - 60;

fn reminder(token: &str, message: &str, at: i64) -> SetReminder {
    SetReminder { room: token.into(), message: message.into(), at }
}

/// The notification Talk sends when a reminder comes due, as the worker reads it: named by the
/// room and the message, dated at the reminder's time, from the message's author.
fn noticed(id: i64, token: &str, message: i64, at: i64, from: &str, guest: bool) -> TalkNotice {
    TalkNotice {
        note: TalkNote {
            id,
            token: token.into(),
            kind: NoteKind::Reminder { message },
            at,
            actor: Some(NoteActor { id: from.to_lowercase(), name: from.into(), guest, federated: None }),
            should_notify: true,
            room_name: String::new(),
        },
        what: Noticed::Reminder { message: message.to_string() },
        fresh: true,
    }
}

/// What the worker says once it has read the notifications: the list, then the reminders due.
fn read(s: &mut Session, notices: Vec<TalkNotice>, set_here: Vec<SetReminder>, due: Vec<SetReminder>) {
    s.apply(event(talk::Event::Notices { account: ACCOUNT.into(), notices, first: false }));
    s.apply(event(talk::Event::Reminders { account: ACCOUNT.into(), set_here, due }));
}

/// The sample's Talk with every capability, `r1` (Agenda) and `r2` (Budget) listed, and the
/// reminder on Carl's message 17 of `r1` due.
fn due_one(name: &str) -> Session {
    let mut s = started(name);
    checked(&mut s, full_caps());
    read(&mut s, vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false)], vec![], vec![reminder("r1", "17", DUE)]);
    s.take_jobs();
    s
}

/// The conversations' reminders due now.
fn chats_due(s: &Session) -> Vec<DueReminder> {
    s.due_reminders(s.clock.now).into_iter().filter(|r| r.chat.is_some()).collect()
}

fn keys(s: &Session) -> Vec<String> {
    chats_due(s).into_iter().map(|r| r.key).collect()
}

fn setting_done(s: &mut Session, setting: ChatSetting, outcome: Outcome) {
    s.apply(event(talk::Event::SettingDone { account: ACCOUNT.into(), room: "r1".into(), setting, outcome }));
}

#[test]
fn a_talk_reminder_comes_due_from_its_notice() {
    let mut s = started("talk-reminders-due");
    checked(&mut s, full_caps());
    let row = row_id(ACCOUNT, "r1");
    // The notification alone says nothing due: the worker's list of reminders is the word.
    s.apply(event(talk::Event::Notices { account: ACCOUNT.into(), notices: vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false)], first: false }));
    assert!(chats_due(&s).is_empty());
    s.apply(event(talk::Event::Reminders { account: ACCOUNT.into(), set_here: vec![], due: vec![reminder("r1", "17", DUE)] }));
    let due = chats_due(&s);
    let [r] = due.as_slice() else { panic!("one due: {due:?}") };
    assert_eq!(r.key, format!("talk|{row}|17|{DUE}"));
    assert_eq!(r.key, chat_reminder_key(ChatService::Talk, &row, "17", DUE));
    let carl = ChatReminder {
        service: ChatService::Talk,
        chat: row.clone(),
        message: "17".into(),
        sender: "Carl Diaz".into(),
        guest: false,
        conversation: "Agenda".into(),
    };
    assert_eq!(r.chat.as_ref(), Some(&carl));
    assert_eq!((r.account.as_str(), r.due, r.start, r.task, r.message.is_none()), (ACCOUNT, DUE, DUE, false, true));
    // The command gives it with its conversation and message.
    let listed = s.run("reminders.list", &json!({})).unwrap();
    let one = listed.as_array().unwrap().iter().find(|x| x["key"] == json!(r.key)).cloned().unwrap();
    assert_eq!(
        one["chat"],
        json!({"service": "talk", "chat": row, "message": "17", "sender": "Carl Diaz", "guest": false, "conversation": "Agenda"})
    );
    // Never an ordinary Talk notification as well: the Reminders window tells it, once.
    s.set_clock(NOW + 120, 0);
    assert!(announced(&mut s).is_empty());
    // The list read again (the worker says it whole), and a guest's message in Budget: marked.
    read(
        &mut s,
        vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false), noticed(10, "r2", 40, DUE + 30, "Visitor", true)],
        vec![],
        vec![reminder("r1", "17", DUE), reminder("r2", "40", DUE + 30)],
    );
    let chats: Vec<ChatReminder> = chats_due(&s).into_iter().filter_map(|r| r.chat).collect();
    let visitor = ChatReminder {
        chat: row_id(ACCOUNT, "r2"),
        message: "40".into(),
        sender: "Visitor".into(),
        guest: true,
        conversation: "Budget".into(),
        ..carl.clone()
    };
    assert_eq!(chats, [carl, visitor]);
    assert!(announced(&mut s).is_empty());
    // A notification whose message the server didn't name (a conversation kept private) can't be
    // opened at its message: not listed.
    read(&mut s, vec![], vec![], vec![reminder("r1", "", DUE)]);
    assert!(chats_due(&s).is_empty());
    done(s);
}

#[test]
fn opening_a_chat_reminder_goes_to_its_message() {
    let mut s = due_one("talk-reminders-open");
    // Another conversation is open: the reminder's opens, at its message.
    open(&mut s, "r2");
    s.take_jobs();
    let c = chats_due(&s).into_iter().find_map(|r| r.chat).expect("one due");
    s.run("talk.openHit", &json!({"chat": c.chat, "message": c.message})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [talk::Job::Open { room: Some(open), .. }, talk::Job::OpenAt { room, message: 17, .. }] if open == "r1" && room == "r1"),
        "{jobs:?}"
    );
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id(ACCOUNT, "r1").as_str()));
    // Opening doesn't answer it.
    assert_eq!(chats_due(&s).len(), 1);
    done(s);
}

#[test]
fn dismissing_sends_nothing_to_the_server() {
    let mut s = due_one("talk-reminders-dismiss");
    let key = keys(&s).pop().expect("one due");
    s.run("reminders.dismiss", &json!({"key": key})).unwrap();
    assert!(talk_jobs(&mut s).is_empty(), "the server is told nothing");
    assert!(chats_due(&s).is_empty());
    assert_eq!(s.prefs.reminders.get(&key), Some(&0));
    // The server still has its notification, and the worker says it again: still answered.
    read(&mut s, vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false)], vec![], vec![reminder("r1", "17", DUE)]);
    assert!(chats_due(&s).is_empty());
    // Dismiss All: another one goes too, nothing sent either.
    read(
        &mut s,
        vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false), noticed(10, "r2", 40, DUE + 10, "Bob", false)],
        vec![],
        vec![reminder("r1", "17", DUE), reminder("r2", "40", DUE + 10)],
    );
    assert_eq!(chats_due(&s).len(), 1);
    s.run("reminders.dismiss", &json!({})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    assert!(chats_due(&s).is_empty());
    done(s);
}

/// Review focus 5: a snooze that the server hasn't taken (offline, or refused) leaves the
/// reminder in the window; once taken, the reminder is due again at its new time only.
#[test]
fn a_snooze_that_fails_keeps_the_reminder_due() {
    let mut s = due_one("talk-reminders-snooze");
    let row = row_id(ACCOUNT, "r1");
    let key = keys(&s).pop().expect("one due");
    let later = NOW + 3_600;
    let snooze = ChatSetting::Remind { message: "17".into(), at: later };
    // Offline: the snooze waits with the worker, as every setting does; the reminder stays due.
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    s.run("reminders.snooze", &json!({"key": key, "minutes": 60})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [talk::Job::Setting { account, room, setting }] if account == ACCOUNT && room == "r1" && *setting == snooze),
        "{jobs:?}"
    );
    assert_eq!(keys(&s), std::slice::from_ref(&key), "due while the server hasn't taken the snooze");
    assert_eq!(s.prefs.reminders.get(&key), None);
    setting_done(&mut s, snooze.clone(), Outcome::Offline);
    assert_eq!(keys(&s), std::slice::from_ref(&key));
    // Refused: still due.
    setting_done(&mut s, snooze.clone(), Outcome::Refused { code: 412 });
    assert_eq!(keys(&s), std::slice::from_ref(&key));
    assert_eq!(s.prefs.reminders.get(&key), None);
    // Back, snoozed again and taken: no longer due.
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::UpToDate }));
    s.run("reminders.snooze", &json!({"key": key, "minutes": 60})).unwrap();
    talk_jobs(&mut s);
    setting_done(&mut s, snooze, Outcome::Done);
    assert!(keys(&s).is_empty());
    assert_eq!(s.prefs.reminders.get(&key), Some(&0));
    s.apply(event(talk::Event::Reminders { account: ACCOUNT.into(), set_here: vec![reminder("r1", "17", later)], due: vec![] }));
    assert!(keys(&s).is_empty());
    // Its new time: due again, once (the server keeps the first notification too).
    s.set_clock(later + 30, 0);
    read(
        &mut s,
        vec![noticed(9, "r1", 17, DUE, "Carl Diaz", false), noticed(11, "r1", 17, later, "Carl Diaz", false)],
        vec![],
        vec![reminder("r1", "17", DUE), reminder("r1", "17", later)],
    );
    assert_eq!(keys(&s), [chat_reminder_key(ChatService::Talk, &row, "17", later)]);
    // A snooze of a conversation no longer listed is refused, and nothing is sent.
    rooms(&mut s, ACCOUNT, vec![room("r2", "Budget", 200)]);
    let key = keys(&s).pop().expect("still due");
    assert!(s.run("reminders.snooze", &json!({"key": key, "minutes": 5})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}
