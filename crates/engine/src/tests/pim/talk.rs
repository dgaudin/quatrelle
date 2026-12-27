// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk meetings in appointments: which account's server makes one, what's asked of it, its
//! answer waiting for its window, and the appointment's changes followed only where it is the
//! user's own and its link on one of the user's Nextcloud servers.

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::LOCAL;
use quatrelle_model::{AccountConfig, NextcloudCaps, NextcloudError, TalkFields, TalkMeeting, talk_link};

use super::*;
use crate::TALK_ASKS_MAX;

const SERVER: &str = "https://cloud.example.org";
const TOKEN: &str = "abcd1234";

fn link() -> String {
    talk_link(SERVER, TOKEN)
}

fn meeting() -> TalkMeeting {
    TalkMeeting { token: TOKEN.into(), link: link() }
}

/// The account `id` has the Nextcloud server at `server`, signed in, with Talk.
fn signed_in(s: &mut Session, id: &str, server: &str) {
    s.run("nextcloud.settings", &json!({"account": id, "server": server})).unwrap();
    let server = s.account(id).unwrap().config.nextcloud.clone().unwrap();
    s.apply(Event::NextcloudSignedIn { account: id.into(), server, user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked {
        account: id.into(),
        caps: Some(NextcloudCaps { talk: true, event_rooms: true, ..Default::default() }),
        error: None,
        token_user: None,
    });
    s.take_jobs();
}

/// The sample, signed in to [`SERVER`].
fn session(name: &str) -> Session {
    let mut s = sample_session(name);
    signed_in(&mut s, "sample", SERVER);
    s
}

fn config(s: &Session, id: &str) -> AccountConfig {
    s.account(id).unwrap().config.clone()
}

fn talk_jobs(s: &mut Session) -> Vec<Job> {
    s.take_jobs().into_iter().filter(|j| matches!(j, Job::TalkCreate { .. } | Job::TalkUpdate { .. } | Job::TalkDelete { .. })).collect()
}

/// An appointment of the sample's without guests, its Talk meeting at `link` (as a sync reads
/// it back: `talkLink` takes only a meeting made in the session); its uid.
fn alone(s: &mut Session, link: &str) -> String {
    let made = s.run("event.create", &json!({"summary": "Budget", "start": "2026-10-21T15:00", "end": "2026-10-21T16:00"}));
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    with_link(s, &uid, link);
    uid
}

/// The appointment `uid`'s Talk meeting kept as `link`, one Quatrelle made (in an earlier run).
fn with_link(s: &mut Session, uid: &str, link: &str) {
    for e in s.pim_mut("sample").events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.talk_link = Some(link.to_string());
    }
    s.talk.made.push_back(link.to_string());
}

fn add_local(s: &mut Session, email: &str) -> String {
    s.run("account.add", &json!({"email": email, "local": true})).unwrap()["account"].as_str().unwrap().to_string()
}

#[test]
fn a_meeting_asks_once_and_its_answer_waits_for_its_window() {
    let mut s = session("talk-ask");
    let made = s
        .run("talk.createMeeting", &json!({"account": "sample", "summary": "Budget", "start": "2026-10-21T09:00", "end": "2026-10-21T10:00"}))
        .unwrap();
    let ask = made["ask"].as_u64().unwrap();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkCreate { ask: asked, account, fields, event_room }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((*asked, account, fields.title.as_str(), *event_room), (ask, &config(&s, "sample"), "Budget", true));
    assert_eq!((fields.end - fields.start, fields.series), (3600, false));
    assert_eq!(s.talk_take_answer(ask), None, "not answered yet");
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    assert!(s.take_jobs().is_empty());
    assert_eq!(s.talk.sent.get(&link()), Some(fields), "what it was made with");
    assert_eq!(s.talk_take_answer(ask), Some(("sample".into(), Ok(meeting()))), "with the account that made it");
    assert_eq!(s.talk_take_answer(ask), None, "taken once");
    // An answer nobody asked for is dropped.
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    assert_eq!(s.talk_take_answer(ask), None);

    // Refused: told to its window; a lost sign-in is said in File › Info too.
    let ask = s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 1, "the current account's server");
    s.apply(Event::TalkCreated { ask, meeting: None, error: Some(NextcloudError::SignIn) });
    assert_eq!(s.talk_take_answer(ask), Some(("sample".into(), Err(NextcloudError::SignIn))));
    assert_eq!(s.nextcloud_of("sample").and_then(|n| n.error.clone()), Some(NextcloudError::SignIn));
    // A link Nextcloud gave on another server is refused.
    let ask = s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    let elsewhere = TalkMeeting { token: TOKEN.into(), link: talk_link("https://cloud.elsewhere.example", TOKEN) };
    s.apply(Event::TalkCreated { ask, meeting: Some(elsewhere.clone()), error: None });
    assert!(matches!(s.talk_take_answer(ask), Some((_, Err(NextcloudError::Failed(_))))));
    assert!(!s.talk.sent.contains_key(&elsewhere.link));
    // A meeting needs a title and a start.
    assert!(matches!(s.run("talk.createMeeting", &json!({"summary": " ", "start": "2026-10-21T09:00"})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("talk.createMeeting", &json!({"summary": "Budget"})), Err(CmdError::Params(_))));
    done(s);
}

#[test]
fn a_room_answered_after_its_window_closed_is_deleted() {
    let mut s = session("talk-abandoned");
    let ask = s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    talk_jobs(&mut s);
    s.run("talk.deleteMeeting", &json!({"ask": ask})).unwrap();
    assert!(talk_jobs(&mut s).is_empty() && s.talk_deleting(), "waiting for the room to delete it");
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, "sample"), link: link() }]);
    assert!(s.talk_take_answer(ask).is_none() && s.talk.sent.is_empty());
    assert!(s.talk_deleting());
    s.apply(Event::TalkDeleted { link: link(), error: None });
    assert!(!s.talk_deleting());
    // An answer nobody took: its room goes too.
    let ask = s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    talk_jobs(&mut s);
    s.run("talk.deleteMeeting", &json!({"ask": ask})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, "sample"), link: link() }]);
    done(s);
}

#[test]
fn a_strangers_talk_link_sends_nothing() {
    let mut s = session("talk-stranger");
    // A colleague's meeting, its link on the account's own server.
    let uid = alone(&mut s, &link());
    let stranger = Attendee { email: "boss@elsewhere.example".into(), name: "Boss".into(), ..Default::default() };
    s.pim_mut("sample").events.iter_mut().find(|e| e.event.uid == uid).unwrap().event.organizer = Some(stranger);
    s.talk.sent.insert(link(), TalkFields::default());
    talk_jobs(&mut s);
    s.run("event.update", &json!({"uid": uid, "summary": "Mine now"})).unwrap();
    s.run("event.move", &json!({"uid": uid, "start": "2026-10-22T09:00"})).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    // The user's own appointment, its link on a server none of the accounts has.
    for other in ["https://cloud.elsewhere.example", "https://cloud.example.org.evil.test", "https://cloud.example.org:8443"] {
        let elsewhere = talk_link(other, TOKEN);
        let uid = alone(&mut s, &elsewhere);
        s.talk.sent.insert(elsewhere.clone(), TalkFields::default());
        s.run("event.update", &json!({"uid": uid, "summary": "Moved"})).unwrap();
        s.run("event.move", &json!({"uid": uid, "start": "2026-10-23T09:00"})).unwrap();
        s.run("event.delete", &json!({"uid": uid})).unwrap();
        assert!(talk_jobs(&mut s).is_empty(), "{other}");
    }
    // Nor do the commands act on a link off the account's server.
    let elsewhere = talk_link("https://cloud.elsewhere.example", TOKEN);
    for (id, p) in [
        ("talk.updateMeeting", json!({"account": "sample", "link": elsewhere, "summary": "x", "start": "2026-10-21T09:00"})),
        ("talk.deleteMeeting", json!({"account": "sample", "link": elsewhere})),
        ("talk.deleteMeeting", json!({"account": "sample", "link": "https://cloud.example.org/index.php/call/NOT-A-TOKEN"})),
    ] {
        assert!(matches!(s.run(id, &p), Err(CmdError::Params(_))), "{id} {p}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn times_changed_before_first_save_unbind() {
    let mut s = session("talk-first-save");
    let made = s
        .run("talk.createMeeting", &json!({"account": "sample", "summary": "Budget", "start": "2026-10-21T09:00", "end": "2026-10-21T10:00"}))
        .unwrap();
    let ask = made["ask"].as_u64().unwrap();
    let Some(Job::TalkCreate { fields: clicked, .. }) = talk_jobs(&mut s).pop() else { panic!("no creation") };
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    // The window's times moved before the first save: the worker unbinds the room.
    let uid = s
        .run("event.create", &json!({"summary": "Budget", "start": "2026-10-21T10:00", "end": "2026-10-21T11:00", "talkLink": link()}))
        .unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkUpdate { account, link: l, before, after }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((account, l), (&config(&s, "sample"), &link()));
    assert_eq!(before, &clicked);
    assert_eq!((after.start - before.start, after.end - before.end, after.title.as_str()), (3600, 3600, "Budget"));
    assert_eq!(s.talk.sent.get(&link()), Some(after));
    s.apply(Event::TalkUpdated { link: link(), error: None });
    assert!(s.talk.unacknowledged.is_empty() && s.notices.is_empty());
    // Saved again with the same title and times: nothing more.
    s.run("event.update", &json!({"uid": uid, "location": "Room 2"})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    // A failed update is sent again by the next save.
    let sent = s.talk.sent.get(&link()).cloned().unwrap();
    s.run("event.update", &json!({"uid": uid, "summary": "Budget 2027"})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 1);
    s.apply(Event::TalkUpdated { link: link(), error: Some(NextcloudError::Failed("offline".into())) });
    assert_eq!(s.talk.sent.get(&link()), Some(&sent), "Talk still has what it had");
    assert_eq!(s.notices.last().map(|n| n.text.as_str()), Some("The Talk meeting couldn't be updated: offline"));
    s.run("event.update", &json!({"uid": uid, "location": "Room 3"})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkUpdate { before, after, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((before, after.title.as_str()), (&sent, "Budget 2027"));
    done(s);
}

#[test]
fn moving_the_appointment_updates_the_room() {
    let mut s = session("talk-move");
    let uid = alone(&mut s, &link());
    let before = TalkFields::of(&s.find_event(&uid).unwrap().1.event);
    assert!(talk_jobs(&mut s).is_empty(), "nothing made here to compare with");
    s.run("event.move", &json!({"uid": uid, "start": "2026-10-22T09:00"})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkUpdate { before: b, after, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(b, &before);
    assert_eq!(after.end - after.start, before.end - before.start);
    s.run("edit.undo", &json!({})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkUpdate { after, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(after.start, before.start, "undone, it follows back");
    done(s);
}

/// An appointment that came by a sync with a Talk link Quatrelle never made (someone else
/// writing in a shared calendar, without organizer or guests): its changes and its deletion ask
/// nothing of Talk, which would rename or delete a conversation the user moderates.
#[test]
fn a_talk_link_never_made_here_is_not_followed() {
    let mut s = session("talk-never-made");
    let made = s.run("event.create", &json!({"summary": "Budget", "start": "2026-10-21T15:00", "end": "2026-10-21T16:00"}));
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    for e in s.pim_mut("sample").events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.talk_link = Some(link());
    }
    talk_jobs(&mut s);
    s.run("event.update", &json!({"uid": uid, "summary": "Renamed"})).unwrap();
    s.run("event.move", &json!({"uid": uid, "start": "2026-10-22T09:00"})).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn deleting_the_appointment_deletes_the_room() {
    let mut s = session("talk-delete");
    let uid = alone(&mut s, &link());
    talk_jobs(&mut s);
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, "sample"), link: link() }]);
    assert!(s.talk_deleting());
    s.apply(Event::TalkDeleted { link: link(), error: Some(NextcloudError::SignIn) });
    assert!(!s.talk_deleting());
    assert_eq!(s.notices.last().map(|n| n.text.as_str()), Some("The Talk meeting couldn't be deleted: Sign in to Nextcloud again"));
    assert_eq!(s.nextcloud_of("sample").and_then(|n| n.error.clone()), Some(NextcloudError::SignIn));
    // By command, as the window does when its meeting is taken out.
    let said = s.notices.len();
    s.run("talk.deleteMeeting", &json!({"account": "sample", "link": link()})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, "sample"), link: link() }]);
    s.apply(Event::TalkDeleted { link: link(), error: None });
    assert_eq!(s.notices.len(), said, "a delete that went says nothing");
    done(s);
}

#[test]
fn one_occurrence_leaves_the_room() {
    let mut s = session("talk-occurrence");
    let made =
        s.run("event.create", &json!({"summary": "Weekly", "start": "2026-10-21T15:00", "end": "2026-10-21T16:00", "repeat": "weekly"})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    with_link(&mut s, &uid, &link());
    let start = s.find_event(&uid).unwrap().1.event.start;
    let second = start + 7 * 86_400;
    talk_jobs(&mut s);
    s.run("event.move", &json!({"uid": uid, "occurrence": second, "start": second + 3600})).unwrap();
    s.run("event.delete", &json!({"uid": uid, "occurrence": second + 7 * 86_400})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    s.run("event.move", &json!({"uid": uid, "start": "2026-10-22T09:00"})).unwrap();
    assert!(matches!(&talk_jobs(&mut s)[..], [Job::TalkUpdate { after, .. }] if after.series), "the series' own move follows");
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(matches!(&talk_jobs(&mut s)[..], [Job::TalkDelete { .. }]), "and so does its deletion");
    done(s);
}

#[test]
fn no_server_greys_the_meeting() {
    let mut s = sample_session("talk-no-server");
    assert_eq!(s.talk_server_for("sample"), None);
    assert!(s.talk_servers().is_empty());
    let p = json!({"summary": "Budget", "start": "2026-10-21T09:00"});
    assert!(matches!(s.run("talk.createMeeting", &p), Err(CmdError::Disabled(_))));
    // A server, not signed in yet: refused too.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    assert_eq!(s.talk_server_for("sample").as_deref(), Some("sample"));
    assert!(matches!(s.run("talk.createMeeting", &p), Err(CmdError::Disabled(_))));
    // Signed in to a server without Talk.
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(NextcloudCaps::default()), error: None, token_user: None });
    assert!(matches!(s.run("talk.createMeeting", &p), Err(CmdError::Disabled(_))));
    // What it offers not known yet: asked, as an ordinary conversation.
    s.apply(Event::NextcloudChecked {
        account: "sample".into(),
        caps: None,
        error: Some(NextcloudError::Failed("offline".into())),
        token_user: None,
    });
    s.take_jobs();
    s.run("talk.createMeeting", &p).unwrap();
    assert!(matches!(&talk_jobs(&mut s)[..], [Job::TalkCreate { event_room: false, .. }]));
    // Which appointments may hold one: Webex's rule.
    let mine = quatrelle_model::ical::CalEvent::default();
    let guest = Attendee { email: "zoe@studio.example".into(), ..Default::default() };
    let theirs = quatrelle_model::ical::CalEvent { attendees: vec![guest], ..Default::default() };
    for e in [mine, theirs] {
        assert_eq!(s.talk_can_hold(&e), s.webex_can_hold(&e));
    }
    done(s);
}

#[test]
fn two_servers_elsewhere_ask_which() {
    let mut s = sample_session("talk-which");
    let zoe = add_local(&mut s, "zoe@studio.example");
    let ana = add_local(&mut s, "ana@studio.example");
    s.run("nextcloud.settings", &json!({"account": zoe, "server": SERVER})).unwrap();
    // One elsewhere: that one.
    assert_eq!(s.talk_server_for("sample"), Some(zoe.clone()));
    s.run("nextcloud.settings", &json!({"account": ana, "server": "https://talk.example.net"})).unwrap();
    // Two elsewhere: the button asks which.
    assert_eq!(s.talk_server_for("sample"), None);
    assert_eq!(s.talk_servers(), [(zoe.clone(), "zoe@studio.example".to_string()), (ana.clone(), "ana@studio.example".to_string())]);
    // The appointment's own account's comes first.
    assert_eq!(s.talk_server_for(&ana), Some(ana.clone()));
    assert!(matches!(s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})), Err(CmdError::Disabled(_))));
    done(s);
}

#[test]
fn a_meeting_on_another_accounts_server_is_followed_there() {
    let mut s = sample_session("talk-other-account");
    let zoe = add_local(&mut s, "zoe@studio.example");
    signed_in(&mut s, &zoe, SERVER);
    // The sample's appointment, its meeting made on Zoe's account's server.
    let uid = alone(&mut s, &link());
    talk_jobs(&mut s);
    s.run("event.update", &json!({"uid": uid, "summary": "Budget 2027"})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [Job::TalkUpdate { account, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(account, &config(&s, &zoe));
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, &zoe), link: link() }]);
    done(s);
}

#[test]
fn a_talk_link_is_kept_only_as_one() {
    let mut s = session("talk-link-param");
    let uid = alone(&mut s, &link());
    assert_eq!(s.find_event(&uid).unwrap().1.event.talk_link, Some(link()));
    for bad in ["http://cloud.example.org/call/abcd1234", "https://cloud.example.org/call/AB", "not a link"] {
        assert!(matches!(s.run("event.update", &json!({"uid": uid, "talkLink": bad})), Err(CmdError::Params(_))), "{bad}");
    }
    s.run("event.update", &json!({"uid": uid, "talkLink": ""})).unwrap();
    assert_eq!(s.find_event(&uid).unwrap().1.event.talk_link, None);
    done(s);
}

/// A calendar file holding a Talk link of the user's own server is someone else's word: opened
/// and added, its appointment is the user's but its link isn't kept, so renaming or deleting it
/// asks nothing of Talk. A copy of the user's own appointment, the calendar sent by mail and the
/// appointment attached to a message don't carry it either.
#[test]
fn a_talk_link_from_elsewhere_is_never_kept() {
    let mut s = session("talk-from-file");
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Elsewhere//EN\r\nBEGIN:VEVENT\r\nUID:stranger-1@elsewhere.example\r\n\
         DTSTAMP:20261001T000000Z\r\nDTSTART:20261021T150000Z\r\nDTEND:20261021T160000Z\r\nSUMMARY:Budget\r\n\
         X-QUATRELLE-TALK-LINK:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        link()
    );
    let held = s.file_events(&ics, Default::default()).unwrap();
    assert!(held.items.iter().all(|e| e.talk_link.is_none()), "read from the file without its link");
    assert_eq!(s.add_file_events(held).0, 1);
    let uid = "stranger-1@elsewhere.example";
    assert_eq!(s.find_event(uid).unwrap().1.event.talk_link, None);
    talk_jobs(&mut s);
    s.run("event.update", &json!({"uid": uid, "summary": "Renamed"})).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());

    // The user's own appointment with its meeting: copied, mailed or attached without it.
    let uid = alone(&mut s, &link());
    let (calendar, start) = s.find_event(&uid).map(|(_, e)| (e.calendar.clone(), e.event.start)).unwrap();
    let other = if calendar == LOCAL { crate::sample::STUDIO_CALENDAR.to_string() } else { LOCAL.to_string() };
    s.run("calendar.copy", &json!({"account": "sample", "calendar": calendar, "toAccount": "sample", "toCalendar": other})).unwrap();
    let copies: Vec<&CalEvent> =
        s.pim["sample"].events.iter().filter(|e| e.calendar == other && e.event.summary == "Budget").map(|e| &e.event).collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].talk_link, None, "a copy isn't the meeting's appointment");
    let day = start.div_euclid(86_400);
    let days = crate::session::pim::MailedDays { first: day - 1, last: day + 1, private: true, notes: true };
    let (_, mailed, _) = s.calendar_file("sample", &calendar, days).unwrap();
    let attached = s.item_attachment(crate::ItemKind::Event, &uid).unwrap();
    for (what, data) in [("mailed", mailed), ("attached", attached.data)] {
        let text = String::from_utf8_lossy(&data).into_owned();
        assert!(text.contains("SUMMARY:Budget"), "{what}: {text}");
        assert!(!text.contains("X-QUATRELLE-TALK-LINK"), "{what}: {text}");
    }
    done(s);
}

/// `talkLink` is taken only as the appointment's own meeting or one made in this session: a link
/// an agent (or any caller) brings from elsewhere is refused, so a later change of title asks
/// nothing of Talk. Taking the meeting out is always allowed.
#[test]
fn a_talk_link_nobody_made_here_is_refused() {
    let mut s = session("talk-unknown-link");
    let p = json!({"summary": "Budget", "start": "2026-10-21T15:00", "end": "2026-10-21T16:00", "talkLink": link()});
    let refused = s.run("event.create", &p);
    assert!(matches!(&refused, Err(CmdError::Params(m)) if m.contains("talkLink")), "{refused:?}");
    let uid = s.run("event.create", &json!({"summary": "Budget", "start": "2026-10-21T15:00"})).unwrap()["uid"].as_str().unwrap().to_string();
    assert!(matches!(s.run("event.update", &json!({"uid": uid, "talkLink": link()})), Err(CmdError::Params(_))));
    talk_jobs(&mut s);
    s.run("event.update", &json!({"uid": uid, "summary": "Renamed"})).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(talk_jobs(&mut s).is_empty());
    // Its own link, given again, and "" are fine; one made here is taken.
    let uid = alone(&mut s, &link());
    s.run("event.update", &json!({"uid": uid, "summary": "Again", "talkLink": link()})).unwrap();
    s.run("event.update", &json!({"uid": uid, "talkLink": ""})).unwrap();
    assert_eq!(s.find_event(&uid).unwrap().1.event.talk_link, None);
    let ask = s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    s.run("event.update", &json!({"uid": uid, "talkLink": link()})).unwrap();
    assert_eq!(s.find_event(&uid).unwrap().1.event.talk_link, Some(link()));
    done(s);
}

/// Two accounts on the same Nextcloud server: the one signed in to it follows a meeting there,
/// and a meeting given up is deleted by the account that made it, not the first one found.
#[test]
fn two_accounts_on_one_server_use_the_one_signed_in() {
    let mut s = sample_session("talk-same-server");
    let zoe = add_local(&mut s, "zoe@studio.example");
    let ana = add_local(&mut s, "ana@studio.example");
    s.run("nextcloud.settings", &json!({"account": zoe, "server": SERVER})).unwrap();
    signed_in(&mut s, &ana, SERVER);
    assert_eq!(s.talk_owner(None, &link()).map(|c| c.id), Some(ana.clone()), "Zoe comes first, but isn't signed in");
    assert_eq!(s.talk_owner(Some(&zoe), &link()).map(|c| c.id), Some(ana.clone()));
    let uid = alone(&mut s, &link());
    talk_jobs(&mut s);
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, &ana), link: link() }]);
    // Zoe signed in too: a meeting Ana's account made and nobody took is deleted as Ana.
    signed_in(&mut s, &zoe, SERVER);
    let ask =
        s.run("talk.createMeeting", &json!({"account": ana, "summary": "Budget", "start": "2026-10-21T09:00"})).unwrap()["ask"].as_u64().unwrap();
    s.apply(Event::TalkCreated { ask, meeting: Some(meeting()), error: None });
    talk_jobs(&mut s);
    s.run("talk.deleteMeeting", &json!({"ask": ask})).unwrap();
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, &ana), link: link() }]);
    done(s);
}

/// What an agent or the command line can pile up stays bounded: meetings asked for at once,
/// answers nobody takes, updates on their way.
#[test]
fn talk_asks_answers_and_updates_are_bounded() {
    let mut s = session("talk-bounded");
    let ask = |s: &mut Session| s.run("talk.createMeeting", &json!({"summary": "Budget", "start": "2026-10-21T09:00"}));
    let asks: Vec<u64> = (0..TALK_ASKS_MAX).map(|_| ask(&mut s).unwrap()["ask"].as_u64().unwrap()).collect();
    assert!(matches!(ask(&mut s), Err(CmdError::Disabled(_))), "a seventeenth at once");
    // Answered, none taken: the asks are free again, and the answers kept no more than that.
    for (n, ask) in asks.iter().enumerate() {
        let token = format!("room{n:04}");
        s.apply(Event::TalkCreated { ask: *ask, meeting: Some(TalkMeeting { link: talk_link(SERVER, &token), token }), error: None });
    }
    let next = ask(&mut s).unwrap()["ask"].as_u64().unwrap();
    talk_jobs(&mut s);
    s.apply(Event::TalkCreated { ask: next, meeting: Some(meeting()), error: None });
    assert_eq!(s.talk.answers.len(), TALK_ASKS_MAX);
    // The oldest nobody took went, and its conversation with it.
    assert!(s.talk_take_answer(asks[0]).is_none());
    assert_eq!(talk_jobs(&mut s), [Job::TalkDelete { account: config(&s, "sample"), link: talk_link(SERVER, "room0000") }]);
    assert!(s.talk_take_answer(next).is_some());

    // Updates on their way: past the bound, refused, and nothing kept as sent.
    let p = |n: usize| json!({"account": "sample", "link": link(), "summary": format!("Budget {n}"), "start": "2026-10-21T09:00"});
    let mut n = 0;
    while s.run("talk.updateMeeting", &p(n)).is_ok() {
        n += 1;
        assert!(n <= 64, "unbounded");
    }
    assert_eq!(n, 64);
    assert_eq!(s.talk.sent.get(&link()).map(|f| f.title.as_str()), Some("Budget 63"));
    assert!(matches!(s.run("talk.updateMeeting", &p(99)), Err(CmdError::Disabled(_))));
    done(s);
}
