// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: meeting messages and a calendar server that could send them itself (RFC 6638).
//! Quatrelle stays the one that mails them, once the server has the change, and each goes once:
//! a guest's answer to a meeting the server put in the calendar is the server's to send, and
//! Microsoft 365 sends the user's meetings itself.

use quatrelle_model::ical;
use quatrelle_model::pim::MAX_NOTICES;

use super::*;

const OWN: &str = "https://dav.example.org/cal/riley/personal/";
const ANN: &str = "ann@studio.example";
const RILEY: &str = "riley@studio.example";

/// An IMAP account whose calendars are on a CalDAV server, its Inbox looked at once (so what
/// comes next arrives).
fn imap_session(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": RILEY, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Trash", FolderRole::Trash)] });
    let inbox: quatrelle_store::FolderState = quatrelle_store::FolderState { validity: 7, uid_next: 1000, ..Default::default() };
    s.store.as_ref().unwrap().save_folder(&id, "INBOX", &inbox).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    (s, id)
}

/// What the server said in a sync: whether it schedules, what it stored and deleted, and its
/// copies read again.
fn synced(s: &mut Session, id: &str, schedules: bool, pushed: Vec<StoredEvent>, events: Vec<StoredEvent>, deleted: Vec<String>) {
    let sync = DavSync {
        caldav_home: Some("https://dav.example.org/cal/riley/".into()),
        calendars: Some(vec![CalendarInfo { id: OWN.into(), name: "Personal".into(), ctag: "1".into(), ..Default::default() }]),
        events,
        synced_calendars: vec![OWN.into()],
        pushed_events: pushed,
        deleted,
        auto_schedule: Some(schedules),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// The meeting messages sent since last looked at: each one's method and calendar.
fn sent(s: &mut Session) -> Vec<(String, String)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Send { raw, .. } => {
                let parsed = quatrelle_mime::parse(&raw)?;
                let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar"))?;
                let text = quatrelle_mime::attachment_text(&raw, part.index)?;
                Some((ical::parse(&text, 0).method.unwrap_or_default(), text))
            }
            _ => None,
        })
        .collect()
}

/// The meeting's copies in the account.
fn copies<'a>(s: &'a Session, id: &str, uid: &str) -> Vec<&'a StoredEvent> {
    s.pim[id].events.iter().filter(|e| e.event.uid == uid).collect()
}

/// The server stored what was sent of the meeting `uid`, and its copy is read again, with what
/// the server changed in it (`change`).
/// The user's meeting is stored saying Quatrelle sends its messages, as the network side does.
fn stored(s: &mut Session, id: &str, uid: &str, change: impl Fn(&mut CalEvent)) {
    let says = |e: &CalEvent| e.client_scheduled || (e.organizer.as_ref().is_some_and(|o| o.email == RILEY) && !e.attendees.is_empty());
    let mine: Vec<StoredEvent> = copies(s, id, uid).into_iter().cloned().collect();
    let href = format!("{OWN}{uid}.ics");
    let pushed = mine
        .iter()
        .map(|e| {
            let event = CalEvent { client_scheduled: says(&e.event), ..e.event.clone() };
            StoredEvent { href: href.clone(), etag: "\"2\"".into(), dirty: false, event, ..e.clone() }
        })
        .collect();
    let read = mine
        .iter()
        .map(|e| {
            let mut x = CalEvent { client_scheduled: says(&e.event), ..e.event.clone() };
            change(&mut x);
            StoredEvent { calendar: OWN.into(), href: href.clone(), etag: format!("\"{}\"", x.sequence + 7), event: x, ..Default::default() }
        })
        .collect();
    synced(s, id, true, pushed, read, Vec::new());
}

/// A meeting the user organizes, with Ann as its guest; its UID.
fn create(s: &mut Session, id: &str, title: &str) -> String {
    let made = s.run("event.create", &json!({"account": id, "summary": title, "start": "2026-11-10T10:00", "attendees": format!("Ann <{ANN}>")}));
    made.unwrap()["uid"].as_str().unwrap().to_string()
}

/// A meeting a colleague on the same server organized, as the server put it in the user's
/// calendar.
fn colleagues(uid: &str, partstat: &str) -> StoredEvent {
    let e = CalEvent {
        uid: uid.into(),
        summary: "Review".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(Attendee { email: ANN.into(), ..Default::default() }),
        attendees: vec![Attendee { email: RILEY.into(), partstat: partstat.into(), rsvp: true, ..Default::default() }],
        // As the organizer's Quatrelle stored it.
        client_scheduled: true,
        ..Default::default()
    };
    StoredEvent { calendar: OWN.into(), href: format!("{OWN}{uid}.ics"), etag: "\"1\"".into(), event: e, ..Default::default() }
}

/// A message from `from` carrying a calendar arrives in the account's Inbox, and is opened.
fn arrive(s: &mut Session, id: &str, n: u32, from: &str, method: &str, events: &[CalEvent]) {
    let ics = ical::write(events, Some(method), NOW);
    let d = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", RILEY)],
        subject: format!("{method} {n}"),
        body: "See the calendar.".into(),
        attachments: vec![quatrelle_mime::OutAttachment {
            name: "invite.ics".into(),
            mime: format!("text/calendar; method={method}"),
            data: ics.into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&d, &EmailAddress::new("", from), NOW, &format!("<s{n}@x>")).unwrap();
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder(id, "INBOX").unwrap();
    let key = MessageKey { account: id.into(), folder: "INBOX".into(), validity: 7, uid: n };
    inbox.messages.insert(0, quatrelle_mime::summary_from_full(&raw, key.clone(), quatrelle_model::Flags::default(), 0, NOW));
    store.save_folder(id, "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    s.forget_echoes(id);
    s.apply(Event::FolderChanged { account: id.into(), folder: "INBOX".into() });
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
}

/// The user's meeting on a server that schedules: nothing is mailed until the server has it, then
/// the guests get the version it stored (a server may raise its `SEQUENCE`, and the copy it puts
/// in a colleague's calendar is that one: an older one mailed would read as out of date there).
/// A change, the same; the meeting called off, once the server deleted it.
#[test]
fn the_users_meeting_is_mailed_once_the_server_has_it() {
    let (mut s, id) = imap_session("sched-organizer");
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    assert!(s.pim[&id].auto_schedule, "kept from the sync");
    s.take_jobs();
    let uid = create(&mut s, &id, "Planning");
    assert!(sent(&mut s).is_empty(), "not before the server has it");
    assert_eq!(s.pim[&id].notices.len(), 1);
    let saved: quatrelle_model::pim::Pim = s.store.as_ref().unwrap().load_account_doc(&id, quatrelle_model::pim::PIM_DOC).unwrap();
    assert_eq!(saved.notices.len(), 1, "kept across a restart");
    // The sync stored nothing (it failed): still waiting.
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    assert!(sent(&mut s).is_empty() && s.pim[&id].notices.len() == 1);
    stored(&mut s, &id, &uid, |e| e.sequence = 1);
    let mail = sent(&mut s);
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert_eq!(mail[0].0, "REQUEST");
    assert!(mail[0].1.contains("SEQUENCE:1") && !mail[0].1.contains("SCHEDULE-AGENT"), "{}", mail[0].1);
    assert!(s.pim[&id].notices.is_empty());

    s.run("event.update", &json!({"uid": uid, "summary": "Planning (moved)"})).unwrap();
    assert!(sent(&mut s).is_empty());
    stored(&mut s, &id, &uid, |e| e.sequence = 3);
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "REQUEST", "{mail:?}");
    assert!(mail[0].1.contains("SEQUENCE:3") && mail[0].1.contains("Planning (moved)"), "{mail:?}");

    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(sent(&mut s).is_empty(), "not before the server deleted it");
    let href = format!("{OWN}{uid}.ics");
    assert!(s.pim[&id].deleted.iter().any(|t| t.href == href));
    // The deletion failed: still waiting.
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    assert!(sent(&mut s).is_empty());
    synced(&mut s, &id, true, Vec::new(), Vec::new(), vec![href]);
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "CANCEL" && mail[0].1.contains("SEQUENCE:4"), "{mail:?}");
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// Called off before the server had it: the guests, never invited, hear nothing. Changed before
/// the server had it: one invitation, with the change. And a server that delivered the
/// invitations itself after all (it says so: `SCHEDULE-STATUS`), though asked not to: Quatrelle
/// doesn't send them again.
#[test]
fn nothing_is_mailed_twice_or_for_nothing() {
    let (mut s, id) = imap_session("sched-nothing");
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    s.take_jobs();
    let gone = create(&mut s, &id, "Gone");
    s.run("event.delete", &json!({"uid": gone})).unwrap();
    assert!(sent(&mut s).is_empty() && s.pim[&id].notices.is_empty(), "{:?}", s.pim[&id].notices);

    let changed = create(&mut s, &id, "Draft");
    s.run("event.update", &json!({"uid": changed, "summary": "Planning"})).unwrap();
    assert_eq!(s.pim[&id].notices.len(), 1, "one message waits: {:?}", s.pim[&id].notices);
    stored(&mut s, &id, &changed, |_| {});
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "REQUEST" && mail[0].1.contains("Planning"), "{mail:?}");

    let theirs = create(&mut s, &id, "Delivered");
    stored(&mut s, &id, &theirs, |e| e.server_delivered = true);
    assert!(sent(&mut s).is_empty(), "the server sent them");
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// A move of the user's meeting the server doesn't have yet: its mail waits for it, and the move
/// says so rather than that it was mailed.
#[test]
fn a_move_whose_mail_waits_says_so() {
    let (mut s, id) = imap_session("sched-told");
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    s.take_jobs();
    let uid = create(&mut s, &id, "Planning");
    let r = s.run("event.move", &json!({"uid": uid, "start": "2026-11-11T10:00"})).unwrap();
    assert_eq!(r["told"], "later", "{r}");
    assert!(sent(&mut s).is_empty());
    stored(&mut s, &id, &uid, |_| {});
    assert_eq!(sent(&mut s).len(), 1, "once the server has it");
    done(s);
}

/// One occurrence of the user's series called off: its cancellation waits for the series to be
/// stored without it, and goes as new as the version the server keeps.
#[test]
fn one_occurrence_called_off_waits_for_the_series() {
    let (mut s, id) = imap_session("sched-occurrence");
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    s.take_jobs();
    let made =
        s.run("event.create", &json!({"account": id, "summary": "Stand-up", "start": "2026-11-10T10:00", "repeat": "weekly", "attendees": ANN}));
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    stored(&mut s, &id, &uid, |e| e.sequence = 1);
    assert_eq!(sent(&mut s).len(), 1);
    let at = copies(&s, &id, &uid)[0].event.start + 7 * 86_400;
    s.run("event.delete", &json!({"uid": uid, "occurrence": at})).unwrap();
    assert!(sent(&mut s).is_empty(), "not before the series is stored without it");
    assert_eq!(s.pim[&id].notices.len(), 1);
    stored(&mut s, &id, &uid, |e| e.sequence = 5);
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "CANCEL", "{mail:?}");
    assert!(mail[0].1.contains("RECURRENCE-ID") && mail[0].1.contains("SEQUENCE:5"), "{}", mail[0].1);
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// On a server that doesn't schedule, everything is mailed at once, as before.
#[test]
fn a_server_that_doesnt_schedule_changes_nothing() {
    let (mut s, id) = imap_session("sched-plain");
    synced(&mut s, &id, false, Vec::new(), Vec::new(), Vec::new());
    s.take_jobs();
    let uid = create(&mut s, &id, "Planning");
    assert_eq!(sent(&mut s).len(), 1);
    s.run("event.update", &json!({"uid": uid, "summary": "Planning (moved)"})).unwrap();
    assert_eq!(sent(&mut s).len(), 1);
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "CANCEL", "{mail:?}");
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// A meeting the server put in the user's calendar: answered there, and the server takes the
/// answer to the organizer (it mails it, or writes it in the organizer's copy). Quatrelle mailing
/// it too gave the organizer two.
#[test]
fn an_answer_to_a_meeting_the_server_put_there_is_the_servers_to_send() {
    let (mut s, id) = imap_session("sched-delivered");
    synced(&mut s, &id, true, Vec::new(), vec![colleagues("c1", "NEEDS-ACTION")], Vec::new());
    s.take_jobs();
    s.run("event.respond", &json!({"uid": "c1", "answer": "accepted"})).unwrap();
    assert!(sent(&mut s).is_empty());
    stored(&mut s, &id, "c1", |_| {});
    assert!(sent(&mut s).is_empty(), "the server sends it");
    assert!(s.pim[&id].notices.is_empty());
    // Declined, it leaves the calendar, and the server tells the organizer as it deletes it.
    s.run("event.respond", &json!({"uid": "c1", "answer": "declined"})).unwrap();
    assert!(copies(&s, &id, "c1").is_empty());
    let gone: Vec<(String, bool)> = s.pim[&id].deleted.iter().map(|t| (t.href.clone(), t.quiet)).collect();
    assert_eq!(gone, [(format!("{OWN}c1.ics"), false)]);
    synced(&mut s, &id, true, Vec::new(), Vec::new(), vec![format!("{OWN}c1.ics")]);
    assert!(sent(&mut s).is_empty());
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// An invitation from elsewhere, put in the calendar by Quatrelle (the copy is marked as the
/// guest's own): answered from the calendar, Quatrelle mails the answer once the server has it.
#[test]
fn an_answer_to_a_guests_own_copy_is_mailed() {
    let (mut s, id) = imap_session("sched-guest-copy");
    let mut copy = colleagues("g1", "ACCEPTED");
    copy.event.organizer = Some(Attendee { email: "zoe@elsewhere.example".into(), ..Default::default() });
    ical::mark_guest_copy(&mut copy.event);
    synced(&mut s, &id, true, Vec::new(), vec![copy], Vec::new());
    assert_eq!(s.pim[&id].guest_copies, ["g1"], "learnt from the mark");
    s.take_jobs();
    s.run("event.respond", &json!({"uid": "g1", "answer": "tentative"})).unwrap();
    assert!(sent(&mut s).is_empty(), "not before the server has it");
    stored(&mut s, &id, "g1", |_| {});
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "REPLY", "{mail:?}");
    assert!(mail[0].1.contains("PARTSTAT=TENTATIVE") && !mail[0].1.contains(ical::GUEST_COPY), "{}", mail[0].1);
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// An invitation answered in its message before the calendar was read again: Quatrelle can't tell
/// yet whether the server has the meeting (a colleague's) or not (from elsewhere). The answer
/// waits for the sync: the server's copy unmarked, it's the server's to send; marked as the
/// guest's own, Quatrelle mails it.
#[test]
fn an_answer_from_the_message_waits_to_know_who_sends_it() {
    for server_had_it in [true, false] {
        let (mut s, id) = imap_session(if server_had_it { "sched-msg-theirs" } else { "sched-msg-mine" });
        synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
        let invitation = CalEvent { client_scheduled: false, ..colleagues("m1", "NEEDS-ACTION").event };
        arrive(&mut s, &id, 1, ANN, "REQUEST", &[invitation]);
        s.take_jobs();
        s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
        assert!(sent(&mut s).is_empty());
        assert_eq!(copies(&s, &id, "m1").len(), 1, "in the calendar, to store");
        stored(&mut s, &id, "m1", |e| {
            if !server_had_it {
                ical::mark_guest_copy(e);
            }
        });
        let mail = sent(&mut s);
        assert_eq!(mail.len(), usize::from(!server_had_it), "{mail:?}");
        assert!(s.pim[&id].notices.is_empty());
        done(s);
    }
}

/// An invitation from elsewhere declined in its message, its copy stored on the server before:
/// the answer is mailed once the copy is deleted there (Quatrelle's own copy, which the server
/// answers nothing for).
#[test]
fn a_guests_own_copy_declined_is_mailed_once_deleted() {
    let (mut s, id) = imap_session("sched-declined");
    let mut copy = colleagues("d1", "NEEDS-ACTION");
    copy.event.organizer = Some(Attendee { email: "zoe@elsewhere.example".into(), ..Default::default() });
    ical::mark_guest_copy(&mut copy.event);
    synced(&mut s, &id, true, Vec::new(), vec![copy.clone()], Vec::new());
    let mut invitation = copy.event.clone();
    invitation.extra.clear();
    invitation.client_scheduled = false;
    arrive(&mut s, &id, 1, "zoe@elsewhere.example", "REQUEST", &[invitation]);
    s.take_jobs();
    s.run("invite.respond", &json!({"answer": "declined"})).unwrap();
    assert!(copies(&s, &id, "d1").is_empty());
    assert!(sent(&mut s).is_empty(), "not before it's deleted");
    synced(&mut s, &id, true, Vec::new(), Vec::new(), vec![copy.href.clone()]);
    let mail = sent(&mut s);
    assert!(mail.len() == 1 && mail[0].0 == "REPLY" && mail[0].1.contains("PARTSTAT=DECLINED"), "{mail:?}");
    assert!(s.pim[&id].notices.is_empty() && s.pim[&id].guest_copies.is_empty(), "nothing left of it");
    done(s);
}

/// Microsoft 365 mails the invitations, changes and cancellations of a meeting stored there
/// itself: Quatrelle never does, nor makes them wait, even when the sync says the server
/// schedules.
#[test]
fn graph_sends_the_users_meeting_itself() {
    let mut s = Session::open(Some(temp("sched-graph")), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "ana@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = None;
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
    }
    let cal = "AAMkMain=".to_string();
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        calendars: Some(vec![CalendarInfo { id: cal.clone(), name: "Calendar".into(), main: true, ..Default::default() }]),
        synced_calendars: vec![cal.clone()],
        auto_schedule: Some(true),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    s.take_jobs();
    let uid = create(&mut s, &id, "Planning");
    assert_eq!(copies(&s, &id, &uid)[0].calendar, cal);
    s.run("event.update", &json!({"uid": uid, "summary": "Planning (moved)"})).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert!(sent(&mut s).is_empty());
    assert!(s.pim[&id].notices.is_empty());
    done(s);
}

/// The messages waiting for the server are bounded: past [`MAX_NOTICES`], the oldest goes (said
/// in the log, without who or what), and the newest wait.
#[test]
fn waiting_mail_is_bounded() {
    // Kept in memory only: 600 meetings saved one by one took a minute and a half.
    let mut s = Session::open(None, quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": RILEY, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    synced(&mut s, &id, true, Vec::new(), Vec::new(), Vec::new());
    s.take_jobs();
    let uids: Vec<String> = (0..600).map(|n| create(&mut s, &id, &format!("Meeting {n}"))).collect();
    let waiting: Vec<&str> = s.pim[&id].notices.iter().map(|n| n.uid.as_str()).collect();
    assert_eq!(waiting.len(), MAX_NOTICES);
    assert_eq!(waiting, uids.iter().skip(600 - MAX_NOTICES).map(String::as_str).collect::<Vec<_>>(), "the newest wait");
    assert!(sent(&mut s).is_empty());
}

/// The user's meeting the server already schedules (stored there by another program, or by
/// Quatrelle before it said who sends): the server tells the guests of a change, and calls it off
/// as it deletes it. Quatrelle mails nothing of it, nor makes anything wait.
#[test]
fn a_meeting_the_server_schedules_is_never_mailed() {
    let (mut s, id) = imap_session("sched-server");
    let theirs = CalEvent {
        uid: "s1".into(),
        summary: "Planning".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(Attendee { email: RILEY.into(), ..Default::default() }),
        attendees: vec![Attendee { email: ANN.into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() }],
        ..Default::default()
    };
    let copy = StoredEvent { calendar: OWN.into(), href: format!("{OWN}s1.ics"), etag: "\"1\"".into(), event: theirs, ..Default::default() };
    synced(&mut s, &id, true, Vec::new(), vec![copy], Vec::new());
    s.take_jobs();
    s.run("event.update", &json!({"uid": "s1", "summary": "Planning (moved)"})).unwrap();
    assert!(s.pim[&id].notices.is_empty(), "{:?}", s.pim[&id].notices);
    // Stored as it was: the server's copy still schedules it.
    let now: Vec<StoredEvent> = copies(&s, &id, "s1").into_iter().map(|e| StoredEvent { etag: "\"2\"".into(), dirty: false, ..e.clone() }).collect();
    synced(&mut s, &id, true, now.clone(), now, Vec::new());
    assert!(sent(&mut s).is_empty(), "the server told the guests");
    s.run("event.delete", &json!({"uid": "s1"})).unwrap();
    assert!(s.pim[&id].notices.is_empty(), "{:?}", s.pim[&id].notices);
    synced(&mut s, &id, true, Vec::new(), Vec::new(), vec![format!("{OWN}s1.ics")]);
    assert!(sent(&mut s).is_empty(), "the server called it off");
    done(s);
}

/// A guest's own copy (an invitation put in the calendar as it came), answered, while the server
/// had the meeting already (a colleague's, its invitation come before the sync that brings it):
/// the network side found it and answered over the server's copy, so the server takes the
/// answer to the organizer. Nothing is mailed from here, and the server's copy stays.
#[test]
fn an_answer_put_on_the_servers_own_copy_is_never_mailed() {
    let (mut s, id) = imap_session("sched-servers-copy");
    let mut copy = colleagues("m2", "ACCEPTED");
    copy.href = String::new();
    copy.etag = String::new();
    copy.dirty = true;
    copy.event.client_scheduled = false;
    ical::mark_guest_copy(&mut copy.event);
    {
        let p = s.pim_mut(&id);
        p.auto_schedule = true;
        p.events = vec![copy.clone()];
        p.guest_copies = vec!["m2".into()];
        p.notices = vec![quatrelle_model::pim::Notice {
            uid: "m2".into(),
            method: "REPLY".into(),
            answer: "ACCEPTED".into(),
            event: copy.event.clone(),
            by_mail: true,
            ..Default::default()
        }];
    }
    let href = format!("{OWN}server-made.ics");
    let theirs = CalEvent { client_scheduled: false, ..colleagues("m2", "ACCEPTED").event };
    let sync = DavSync {
        caldav_home: Some("https://dav.example.org/cal/riley/".into()),
        calendars: Some(vec![CalendarInfo { id: OWN.into(), name: "Personal".into(), ctag: "2".into(), ..Default::default() }]),
        events: vec![StoredEvent { calendar: OWN.into(), href: href.clone(), etag: "\"9\"".into(), event: theirs.clone(), ..Default::default() }],
        synced_calendars: vec![OWN.into()],
        pushed_events: vec![StoredEvent { href: href.clone(), etag: "\"9\"".into(), dirty: false, ..copy }],
        servers_copies: vec!["m2".into()],
        auto_schedule: Some(true),
        checked: NOW,
        ..Default::default()
    };
    s.take_jobs();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    assert!(sent(&mut s).is_empty(), "the server's to send");
    assert!(s.pim[&id].notices.is_empty() && s.pim[&id].guest_copies.is_empty());
    let here = copies(&s, &id, "m2");
    assert!(here.len() == 1 && here[0].href == href && here[0].event == theirs, "{here:?}");
    done(s);
}
