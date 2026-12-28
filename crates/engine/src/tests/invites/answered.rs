// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an answered invitation, and the meeting's earlier invitations in the Inbox, go
//! to Deleted Items (behind `Prefs::tidy_answered_invites`); a newer update stays. An answer
//! Exchange refused is sent again once; refused again, it's said once and not sent again.

use super::*;

mod leaving;

const ZOE: (&str, &str) = ("Zoe Park", "zoe@soundlab.example");

/// Ana's meeting, with the user among its guests, in version `sequence`.
fn meeting(summary: &str, sequence: u32) -> CalEvent {
    CalEvent {
        uid: "review@soundlab.example".into(),
        summary: summary.into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![me("NEEDS-ACTION")],
        sequence,
        ..Default::default()
    }
}

/// The message put as `n` in a folder of the sample account.
fn key(s: &Session, folder: &str, n: u32) -> quatrelle_model::MessageKey {
    let validity = s.store.as_ref().unwrap().load_folder("sample", folder).unwrap().validity;
    quatrelle_model::MessageKey { account: "sample".into(), folder: folder.into(), validity, uid: 9000 + n }
}

fn trash(s: &Session) -> String {
    s.account("sample").and_then(|a| a.folder(FolderRole::Trash)).map(|f| f.path.clone()).unwrap()
}

/// The Message-IDs in a folder of the sample account (angle brackets aside).
fn ids(s: &mut Session, folder: &str) -> Vec<String> {
    s.folder_state("sample", folder).messages.iter().map(|m| m.message_id.trim_matches(['<', '>']).to_string()).collect()
}

/// Message `n` is in the list shown.
fn listed(s: &Session, n: u32) -> bool {
    s.list.iter().any(|m| m.message_id.trim_matches(['<', '>']) == format!("i{n}@x"))
}

#[test]
fn answered_in_the_message_takes_its_earlier_versions_and_leaves_a_newer_one() {
    let mut s = sample_session("answered-versions");
    // Read: n=5 (version 2). Below it, Zoe's lunch (n=4) stays, then the earlier version (n=3)
    // goes, then another of Zoe's (n=2) stays: the list goes on at n=4, under the message read,
    // not at n=2, under the lowest one going.
    let lunch = CalEvent { uid: "lunch@soundlab.example".into(), ..meeting("Lunch", 1) };
    let notes = CalEvent { uid: "notes@soundlab.example".into(), ..meeting("Notes", 1) };
    put(&mut s, "INBOX", 2, ZOE, "Notes", "REQUEST", &[notes], NOW);
    put(&mut s, "INBOX", 3, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    put(&mut s, "INBOX", 4, ZOE, "Lunch", "REQUEST", &[lunch], NOW);
    put(&mut s, "INBOX", 6, ANA, "Updated: Mix review", "REQUEST", &[meeting("Mix review", 3)], NOW);
    deliver(&mut s, 5, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    let (k2, k3, k4, k5) = (key(&s, "INBOX", 2), key(&s, "INBOX", 3), key(&s, "INBOX", 4), key(&s, "INBOX", 5));
    // The next message is anchored at the one read, not after the lowest one going.
    assert_eq!(s.successor_of(&k5, &[k3.clone(), k5.clone()]), Some(k4.clone()));
    assert_eq!(s.successor(&[k3.clone(), k5.clone()]), Some(k2), "the two rules differ here");
    assert!(!s.list.iter().find(|m| m.key == k4).unwrap().flags.seen);

    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    let t = trash(&s);
    let gone = ids(&mut s, &t);
    assert!(gone.contains(&"i3@x".to_string()) && gone.contains(&"i5@x".to_string()), "{gone:?}");
    assert!(!listed(&s, 3) && !listed(&s, 5), "out of the Inbox");
    assert!(listed(&s, 2) && listed(&s, 4), "the other meetings stay");
    assert!(listed(&s, 6), "the newer update stays");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(k4.clone()), "the one under the message read");
    assert!(!s.list.iter().find(|m| m.key == k4).unwrap().flags.seen, "not marked read");
    done(s);
}

#[test]
fn with_the_switch_off_nothing_moves() {
    let mut s = sample_session("answered-off");
    assert!(s.prefs.tidy_answered_invites, "on at first");
    assert_eq!(s.run("view.tidyAnsweredInvites", &json!({"on": false})).unwrap(), json!({"on": false}));
    assert!(!s.prefs.tidy_answered_invites);
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    deliver(&mut s, 2, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    let k2 = key(&s, "INBOX", 2);
    s.pop_out(&k2).unwrap();
    assert_eq!(s.windows.len(), 1);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 0, "{r}");
    assert!(listed(&s, 1) && listed(&s, 2), "both stay in the Inbox");
    assert!(s.windows.is_empty(), "its window still closes");
    // Without `on`, it toggles.
    assert_eq!(s.run("view.tidyAnsweredInvites", &json!({})).unwrap(), json!({"on": true}));
    done(s);
}

#[test]
fn undo_puts_them_back() {
    let mut s = sample_session("answered-undo");
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    deliver(&mut s, 2, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    assert!(!listed(&s, 1) && !listed(&s, 2));
    s.run("edit.undo", &json!({})).unwrap();
    assert!(listed(&s, 1) && listed(&s, 2), "back in the Inbox");
    let t = trash(&s);
    let left = ids(&mut s, &t);
    assert!(!left.contains(&"i1@x".to_string()) && !left.contains(&"i2@x".to_string()), "{left:?}");
    done(s);
}

#[test]
fn only_messages_named_by_title_or_organizer_are_looked_at() {
    let mut s = sample_session("answered-filter");
    // From the organizer under another subject: found by its sender.
    put(&mut s, "INBOX", 1, ANA, "New time", "REQUEST", &[meeting("Mix review", 1)], NOW);
    // Neither the title nor the organizer: not looked at, though it carries the meeting.
    put(&mut s, "INBOX", 3, ZOE, "Agenda", "REQUEST", &[meeting("Mix review", 1)], NOW);
    deliver(&mut s, 2, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    assert!(!listed(&s, 1), "the organizer's goes");
    assert!(listed(&s, 3), "the one not looked at stays");
    done(s);
}

#[test]
fn a_message_not_downloaded_stays_and_isnt_fetched() {
    let mut s = sample_session("answered-not-here");
    // Numbered above the one answered, so that it isn't the next one shown (which is fetched).
    let k3 = put(&mut s, "INBOX", 3, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    s.store.as_ref().unwrap().remove_body(&k3);
    deliver(&mut s, 2, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    s.take_jobs();
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 1, "{r}");
    assert!(listed(&s, 3), "not downloaded: it stays");
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::FetchBody { key } if *key == k3)), "{jobs:?}");
    done(s);
}

/// The 16 MB read is checked before each source is read, by the size its summary gives: two
/// earlier versions claiming 8 MB each use it up, and a third (its summary's size 0) isn't read:
/// it stays.
#[test]
fn the_read_budget_is_checked_before_reading() {
    let mut s = sample_session("answered-budget");
    let keys: Vec<_> = [4, 3, 2].iter().map(|&n| put(&mut s, "INBOX", n, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW)).collect();
    let store = s.store.clone().unwrap();
    let mut state = store.load_folder("sample", "INBOX").unwrap();
    for m in state.messages.iter_mut().filter(|m| keys[..2].contains(&m.key)) {
        m.size = 8 << 20;
    }
    store.save_folder("sample", "INBOX", &state).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    deliver(&mut s, 5, ANA, "REQUEST", &[meeting("Mix review", 2)], NOW);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 3, "{r}");
    assert!(!listed(&s, 4) && !listed(&s, 3) && !listed(&s, 5), "read within the budget: gone");
    assert!(listed(&s, 2), "past the budget: not read, it stays");
    done(s);
}

#[test]
fn a_short_title_matches_no_subject() {
    let mut s = sample_session("answered-short");
    put(&mut s, "INBOX", 1, ZOE, "ab ab", "REQUEST", &[meeting("ab", 1)], NOW);
    put(&mut s, "INBOX", 3, ANA, "Something", "REQUEST", &[meeting("ab", 1)], NOW);
    deliver(&mut s, 2, ANA, "REQUEST", &[meeting("ab", 2)], NOW);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    assert!(listed(&s, 1), "a two-letter title names nothing");
    assert!(!listed(&s, 3), "the organizer's goes");
    done(s);
}

#[test]
fn answered_in_deleted_items_it_stays_and_the_inbox_ones_go() {
    let mut s = sample_session("answered-in-trash");
    let t = trash(&s);
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    let k2 = put(&mut s, &t, 2, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 2)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": t})).unwrap();
    s.run("list.open", &json!({"key": k2.to_id()})).unwrap();
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 1, "{r}");
    let in_trash = ids(&mut s, &t);
    assert!(in_trash.contains(&"i1@x".to_string()), "the Inbox one is in Deleted Items: {in_trash:?}");
    assert_eq!(in_trash.iter().filter(|m| *m == "i2@x").count(), 1, "the answered one is there once");
    assert!(!ids(&mut s, "INBOX").contains(&"i1@x".to_string()));
    done(s);
}

#[test]
fn an_occurrence_answered_moves_only_its_invitations() {
    let mut s = sample_session("answered-occurrence");
    let master = weekly_series(&mut s);
    let week = |n: i64| master.start + n * WEEK;
    let one = |n: i64, seq: u32| CalEvent {
        recurrence_id: Some(week(n)),
        start: week(n) + 3600,
        end: week(n) + 7200,
        rrule: None,
        sequence: seq,
        attendees: vec![me("NEEDS-ACTION")],
        ..master.clone()
    };
    // An earlier version of week 3: goes with it.
    put(&mut s, "INBOX", 1, ANA, "Mix review (week 3)", "REQUEST", &[one(3, 1)], NOW);
    // The whole series, and another week: stay.
    let series = CalEvent { attendees: vec![me("NEEDS-ACTION")], ..master.clone() };
    put(&mut s, "INBOX", 3, ANA, "Mix review", "REQUEST", &[series], NOW);
    put(&mut s, "INBOX", 4, ANA, "Mix review (week 4)", "REQUEST", &[one(4, 1)], NOW);
    deliver(&mut s, 2, ANA, "REQUEST", &[one(3, 2)], NOW);
    let r = s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    assert!(!listed(&s, 1) && !listed(&s, 2), "week 3's go");
    assert!(listed(&s, 3), "the series' stays");
    assert!(listed(&s, 4), "week 4's stays");
    done(s);
}

/// Put a meeting in a server calendar of the sample account (`calendar`), as a sync would.
fn in_calendar(s: &mut Session, calendar: &str, href: &str, event: CalEvent) {
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: calendar.into(), name: "Work".into(), ..Default::default() }]),
        events: vec![StoredEvent { calendar: calendar.into(), href: href.into(), etag: "\"1\"".into(), event, ..Default::default() }],
        synced_calendars: vec![calendar.into()],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: "sample".into(), sync: Box::new(sync) });
}

const WORK: &str = "https://dav.example.org/cal/work/";

/// Ana's meeting at version 2 in the calendar, its invitations at versions 1 (n=1) and 2 (n=3)
/// in the Inbox, and Zoe's lunch (n=2) between them.
fn answered_from_the_calendar(name: &str) -> (Session, CalEvent) {
    let mut s = sample_session(name);
    let m = meeting("Mix review", 2);
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), m.clone());
    let lunch = CalEvent { uid: "lunch@soundlab.example".into(), ..meeting("Lunch", 1) };
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    put(&mut s, "INBOX", 2, ZOE, "Lunch", "REQUEST", &[lunch], NOW);
    put(&mut s, "INBOX", 3, ANA, "Updated: Mix review", "REQUEST", &[meeting("Mix review", 2)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    (s, m)
}

#[test]
fn answered_in_the_calendar_takes_the_inbox_invitations() {
    let (mut s, m) = answered_from_the_calendar("answered-calendar");
    let other = s.list.iter().find(|m| m.key.uid < 9000).map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": other.to_id()})).unwrap();
    let r = s.run("event.respond", &json!({"uid": m.uid, "answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    let t = trash(&s);
    let gone = ids(&mut s, &t);
    assert!(gone.contains(&"i1@x".to_string()) && gone.contains(&"i3@x".to_string()), "{gone:?}");
    assert!(!listed(&s, 1) && !listed(&s, 3), "out of the Inbox");
    assert!(listed(&s, 2), "another meeting's stays");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(other), "the message read stays");
    done(s);
}

#[test]
fn answered_in_the_calendar_while_its_invitation_is_read_goes_on() {
    let (mut s, m) = answered_from_the_calendar("answered-calendar-read");
    let (k1, k2, k3) = (key(&s, "INBOX", 1), key(&s, "INBOX", 2), key(&s, "INBOX", 3));
    s.run("list.open", &json!({"key": k3.to_id()})).unwrap();
    // Under the message read (n=3), not under the lowest one going (n=1).
    assert_ne!(s.successor(&[k1.clone(), k3.clone()]), Some(k2.clone()), "the two rules differ here");
    let r = s.run("event.respond", &json!({"uid": m.uid, "answer": "tentative"})).unwrap();
    assert_eq!(r["moved"], 2, "{r}");
    assert!(!listed(&s, 1) && !listed(&s, 3), "out of the Inbox");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(k2), "the list goes on");
    done(s);
}

#[test]
fn ones_own_meeting_answered_in_the_calendar_moves_nothing() {
    let mut s = sample_session("answered-own");
    let riley = Some(Attendee { email: "riley@studio.example".into(), name: "Riley".into(), ..Default::default() });
    let own = |sequence: u32| CalEvent { organizer: riley.clone(), ..meeting("Mix review", sequence) };
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), own(2));
    put(&mut s, "INBOX", 1, ("Riley", "riley@studio.example"), "Mix review", "REQUEST", &[own(1)], NOW);
    put(&mut s, "INBOX", 2, ("Riley", "riley@studio.example"), "Mix review", "REQUEST", &[own(2)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let r = s.run("event.respond", &json!({"uid": own(2).uid, "answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 0, "{r}");
    assert!(listed(&s, 1) && listed(&s, 2), "the user's own meeting is left alone");
    done(s);
}

/// On Exchange a colleague's meeting comes with no organizer (an internal address), and its
/// appointment is kept as `UID#start`: its invitations are found by the title.
#[test]
fn an_exchange_colleagues_meeting_is_tidied_by_its_title() {
    let mut s = sample_session("answered-exchange");
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    const PAT: (&str, &str) = ("Pat Kim", "pat@contoso.example");
    let budget = |sequence: u32| CalEvent {
        uid: "budget@contoso.example".into(),
        summary: "Budget review".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: PAT.1.into(), name: PAT.0.into(), ..Default::default() }),
        attendees: vec![me("NEEDS-ACTION")],
        sequence,
        ..Default::default()
    };
    let appointment = CalEvent { uid: format!("budget@contoso.example#{}", NOW + 86_400), organizer: None, ..budget(2) };
    in_calendar(&mut s, "calendar", "AAMk-budget", appointment.clone());
    put(&mut s, "INBOX", 1, PAT, "Budget review", "REQUEST", &[budget(1)], NOW);
    put(&mut s, "INBOX", 2, PAT, "Budget review", "REQUEST", &[budget(2)], NOW);
    put(&mut s, "INBOX", 3, PAT, "Budget review", "REQUEST", &[budget(3)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let r = s.run("event.respond", &json!({"uid": appointment.uid, "answer": "accepted"})).unwrap();
    assert_eq!(r["byServer"], true, "{r}");
    assert_eq!(r["moved"], 2, "{r}");
    assert!(!listed(&s, 1) && !listed(&s, 2), "out of the Inbox");
    assert!(listed(&s, 3), "the newer update stays");
    done(s);
}

#[test]
fn removing_a_cancelled_meeting_takes_the_cancellation_and_its_invitations() {
    let mut s = sample_session("answered-cancelled");
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), meeting("Mix review", 1));
    put(&mut s, "INBOX", 1, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 1)], NOW);
    // Sent again after the cancellation: stays, to be answered.
    put(&mut s, "INBOX", 3, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 3)], NOW);
    let cancel = CalEvent { status: "CANCELLED".into(), ..meeting("Mix review", 2) };
    deliver(&mut s, 2, ANA, "CANCEL", &[cancel], NOW);
    let r = s.run("invite.apply", &json!({})).unwrap();
    assert_eq!(r["removed"], true, "{r}");
    assert_eq!(r["moved"], 2, "{r}");
    let t = trash(&s);
    let gone = ids(&mut s, &t);
    assert!(gone.contains(&"i1@x".to_string()) && gone.contains(&"i2@x".to_string()), "{gone:?}");
    assert!(!listed(&s, 1) && !listed(&s, 2), "the cancellation and the first invitation go");
    assert!(listed(&s, 3), "the later invitation stays");
    done(s);
}

/// A colleague's shared calendar holding the meeting at a newer version than the user's own copy
/// isn't the version answered: the update the user hasn't seen stays.
#[test]
fn a_colleagues_copy_ahead_doesnt_move_an_unseen_update() {
    let mut s = sample_session("answered-colleague");
    let m = meeting("Mix review", 2);
    in_calendar(&mut s, WORK, &format!("{WORK}review.ics"), m.clone());
    {
        let theirs = "shared:zoe@soundlab.example";
        let p = s.pim_mut("sample");
        p.calendars.insert(0, CalendarInfo { id: theirs.into(), name: "Zoe".into(), ..Default::default() });
        let copy = StoredEvent { calendar: theirs.into(), href: "zoe-item".into(), event: meeting("Mix review", 3), ..Default::default() };
        p.events.insert(0, copy);
    }
    put(&mut s, "INBOX", 2, ANA, "Mix review", "REQUEST", &[meeting("Mix review", 2)], NOW);
    put(&mut s, "INBOX", 3, ANA, "Updated: Mix review", "REQUEST", &[meeting("Mix review", 3)], NOW);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let r = s.run("event.respond", &json!({"uid": m.uid, "answer": "accepted"})).unwrap();
    assert_eq!(r["moved"], 1, "{r}");
    assert!(!listed(&s, 2), "the version answered goes");
    assert!(listed(&s, 3), "the update not seen yet stays");
    done(s);
}

/// The sample session on Exchange, the sample's invitation open: answered by the server.
fn on_exchange(name: &str) -> Session {
    let mut s = sample_session(name);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    let k = s.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": k.to_id()})).unwrap();
    s.settle_whose();
    s
}

/// A refusal of Exchange's, as the server's words come with the field it named.
const REFUSED: &str = "Set action is invalid for property. (ErrorInvalidPropertySet: calendar:Organizer)";

/// The notices saying why the answer was refused.
fn refusals(s: &Session) -> Vec<&crate::Notice> {
    s.notices.iter().filter(|n| n.text.contains(REFUSED)).collect()
}

/// Whether anything is left to answer about the sample's meeting, or a sync was asked for since
/// the jobs were last taken (they're taken here).
fn anything_to_answer(s: &mut Session) -> bool {
    let asked = s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. }));
    let waiting = s.pim["sample"]
        .events
        .iter()
        .any(|e| quatrelle_model::pim::same_meeting(&e.event.uid, "mix@sample.quatrelle") && (e.respond.is_some() || e.dirty));
    waiting || asked
}

/// The user's answer among a meeting's guests.
fn my_partstat(e: &CalEvent) -> Option<&str> {
    e.attendees.iter().find(|a| a.email == "riley@studio.example").map(|a| a.partstat.as_str())
}

/// The server's meeting, as Exchange's is kept: `UID#start`, with its item's address, the user
/// among its guests, unanswered.
fn the_servers_meeting(s: &mut Session) -> StoredEvent {
    let p = s.pim_mut("sample");
    let e = p.events.iter_mut().find(|e| e.event.uid == "mix@sample.quatrelle").expect("the sample's meeting");
    e.event.uid = format!("{}#{}", e.event.uid, e.event.start);
    e.calendar = "calendar".into();
    e.href = "E1".into();
    e.etag = "ck1".into();
    e.event.my_answer = "NEEDS-ACTION".into();
    e.clone()
}

/// A sync that read `theirs` again, as the server keeps it, and the server refusing the answer to
/// `uid`.
fn refusing(theirs: &StoredEvent, uid: &str) -> DavSync {
    DavSync {
        calendars: Some(vec![CalendarInfo { id: theirs.calendar.clone(), name: "Calendar".into(), ..Default::default() }]),
        events: vec![theirs.clone()],
        synced_calendars: vec![theirs.calendar.clone()],
        refused_answers: vec![(uid.to_string(), REFUSED.into())],
        checked: NOW,
        ..Default::default()
    }
}

/// An answer Exchange refuses for good was sent again at every sync. Refused once, it's kept and sent again at the next sync,
/// nothing said (a busy server refuses for a while: too many connections, an internal error).
/// Refused again, it's said once, with why, and the meeting is shown as the server has it,
/// unanswered, from the sync that brought that refusal: nothing is sent again, at this sync or
/// the next.
#[test]
fn a_refused_answer_is_said_once_and_not_sent_again() {
    let mut s = on_exchange("answered-refused");
    let theirs = the_servers_meeting(&mut s);
    assert_eq!(my_partstat(&theirs.event), Some("NEEDS-ACTION"));
    let (server_uid, summary) = (theirs.event.uid.clone(), theirs.event.summary.clone());
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert!(anything_to_answer(&mut s), "the server is to answer");
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == server_uid).unwrap();
    assert_eq!((my_partstat(&e.event), e.event.my_answer.as_str()), (Some("ACCEPTED"), "ACCEPTED"), "shown answered meanwhile");
    // The sync that tried brings the refusal and the meeting read again, as the server keeps it:
    // a first refusal, the answer kept for the next sync.
    let sync = refusing(&theirs, &server_uid);
    s.apply_dav("sample", &sync);
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == server_uid).unwrap();
    assert_eq!((e.respond.as_deref(), e.dirty), (Some("ACCEPTED"), true), "kept, to be sent again");
    assert_eq!(my_partstat(&e.event), Some("ACCEPTED"), "still shown answered");
    assert!(refusals(&s).is_empty(), "nothing said yet: {:?}", s.notices);
    assert!(anything_to_answer(&mut s), "sent again at the next sync");
    // Refused again at the next sync: let go.
    s.apply_dav("sample", &sync);
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == server_uid).unwrap();
    assert_eq!((e.respond.as_deref(), e.dirty), (None, false));
    assert_eq!((my_partstat(&e.event), e.event.my_answer.as_str()), (Some("NEEDS-ACTION"), "NEEDS-ACTION"), "as the server has it");
    let said = refusals(&s);
    assert_eq!(said.len(), 1, "{:?}", s.notices);
    assert!(!summary.is_empty() && said[0].text.contains(&summary) && said[0].error, "{:?}", said[0]);
    assert!(!anything_to_answer(&mut s), "not sent again");
    s.apply_dav("sample", &DavSync::default());
    assert!(!anything_to_answer(&mut s), "nor at the next sync");
    assert_eq!(refusals(&s).len(), 1, "said once");
    done(s);
}

/// An answer refused once and given at the next sync is never said refused; answered anew later
/// and refused, that's a first refusal again, kept to be sent again.
#[test]
fn an_answer_refused_once_then_given_is_never_said_refused() {
    let mut s = on_exchange("answered-refused-then-given");
    let theirs = the_servers_meeting(&mut s);
    let uid = theirs.event.uid.clone();
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    s.apply_dav("sample", &refusing(&theirs, &uid));
    assert!(refusals(&s).is_empty(), "{:?}", s.notices);
    let given = DavSync { responded: vec![(uid.clone(), "ACCEPTED".into())], checked: NOW, ..Default::default() };
    s.apply_dav("sample", &given);
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == uid).unwrap();
    assert_eq!((e.respond.as_deref(), e.dirty, my_partstat(&e.event)), (None, false, Some("ACCEPTED")), "given");
    assert!(refusals(&s).is_empty(), "{:?}", s.notices);
    // Answered anew, and refused: the refusal before was forgotten once the answer was given.
    s.run("event.respond", &json!({"uid": uid, "answer": "tentative"})).unwrap();
    s.apply_dav("sample", &refusing(&theirs, &uid));
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == uid).unwrap();
    assert_eq!((e.respond.as_deref(), e.dirty), (Some("TENTATIVE"), true), "kept, to be sent again");
    assert!(refusals(&s).is_empty(), "never said: {:?}", s.notices);
    done(s);
}

/// Answered before the calendar here had the meeting, the answer waited for it and was refused
/// once it was read: kept the first time, to be answered there at the next sync; refused again,
/// what waited goes too, or it would be made the answer on the server's meeting again, and
/// refused again, at every sync.
#[test]
fn an_answer_refused_before_the_meeting_was_here_isnt_made_again() {
    let mut s = on_exchange("answered-refused-waiting");
    s.pim_mut("sample").events.retain(|e| e.event.uid != "mix@sample.quatrelle");
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let waiting = s.pim["sample"].events.iter().find(|e| e.href.is_empty() && e.respond.is_some()).cloned().expect("waiting for the meeting");
    s.take_jobs();
    // The sync read the server's meeting, and Exchange refused the answer there.
    let theirs =
        CalEvent { uid: format!("{}#{}", waiting.event.uid, waiting.event.start), attendees: vec![me("NEEDS-ACTION")], ..waiting.event.clone() };
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: "calendar".into(), name: "Calendar".into(), ..Default::default() }]),
        events: vec![StoredEvent { calendar: "calendar".into(), href: "E1".into(), etag: "ck".into(), event: theirs, ..Default::default() }],
        synced_calendars: vec!["calendar".into()],
        refused_answers: vec![(waiting.event.uid.clone(), REFUSED.into())],
        checked: NOW,
        ..Default::default()
    };
    s.apply_dav("sample", &sync);
    let p = &s.pim["sample"];
    let kept = p.events.iter().find(|e| e.href.is_empty() && e.event.uid == waiting.event.uid).expect("what waited, kept");
    assert_eq!((kept.respond.as_deref(), kept.dirty), (Some("ACCEPTED"), true), "to be answered at the next sync");
    assert!(refusals(&s).is_empty(), "nothing said yet: {:?}", s.notices);
    assert!(anything_to_answer(&mut s), "answered again at the next sync");
    // Refused again: let go.
    s.apply_dav("sample", &sync);
    let p = &s.pim["sample"];
    assert!(!p.events.iter().any(|e| e.href.is_empty() && e.event.uid == waiting.event.uid), "what waited goes");
    assert!(p.events.iter().any(|e| e.href == "E1"), "the server's meeting stays");
    assert!(!anything_to_answer(&mut s), "not made the answer on the server's meeting");
    assert_eq!(refusals(&s).len(), 1, "{:?}", s.notices);
    done(s);
}

/// Issue #469: the answer to a meeting another of the user's accounts organizes goes in the
/// answering account's own calendar. The meeting was looked for in every account, the
/// organizer's copy found first, and the invitation said the meeting was in the calendar already.
#[test]
fn an_answer_goes_in_the_answering_accounts_calendar() {
    let mut s = sample_session("answer-other-account");
    let desk = s.run("account.add", &json!({"email": "desk@studio.example", "password": "pw", "pop": true})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let team = ("Team desk", "desk@studio.example");
    let meeting = CalEvent {
        uid: "d2@studio.example".into(),
        summary: "Team lunch".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: team.1.into(), name: team.0.into(), ..Default::default() }),
        attendees: vec![me("NEEDS-ACTION")],
        sequence: 1,
        ..Default::default()
    };
    // The organizer's copy, in the other account's calendar with its place on its server.
    let team_copy = StoredEvent {
        calendar: "team-calendar".into(),
        href: "https://desk.example/d2.ics".into(),
        etag: "e1".into(),
        event: meeting.clone(),
        ..Default::default()
    };
    s.pim_mut(&desk).events.push(team_copy.clone());
    deliver(&mut s, 1, team, "REQUEST", std::slice::from_ref(&meeting), NOW);
    assert!(!s.invite().unwrap().in_calendar, "not in the answering account's calendar yet");
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let mine: Vec<&StoredEvent> = s.pim["sample"].events.iter().filter(|e| e.event.uid == "d2@studio.example").collect();
    assert_eq!(mine.len(), 1, "the answer made one copy in the answering account");
    assert!(
        mine[0].calendar != "team-calendar" && mine[0].href != "https://desk.example/d2.ics",
        "the answering account's own, not the organizer's: {:?}",
        (&mine[0].calendar, &mine[0].href)
    );
    assert!(mine[0].event.attendees.iter().any(|a| a.email == "riley@studio.example" && a.partstat == "ACCEPTED"));
    let theirs: Vec<&StoredEvent> = s.pim[&desk].events.iter().filter(|e| e.event.uid == "d2@studio.example").collect();
    assert_eq!(theirs, [&team_copy], "the organizer's copy as it was");
    done(s);
}
