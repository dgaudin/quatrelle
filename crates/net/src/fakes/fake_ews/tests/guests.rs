// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to a meeting asks the server to tell its guests only when it has guests, and a
//! refusal for its recipients doesn't keep the change unsent forever. On 03/11 an appointment
//! the user made, with only themselves as attendee, was sent with `SendToAllAndSaveCopy` at each
//! edit: Exchange refused it ("A message can't be sent because it contains no recipients."), the
//! appointment stayed changed here and was tried again at every sync, 61 times in an hour.
//! A meeting forwarded goes as the invitation made here, submitted as MIME, never as the
//! server's `ForwardItem`.

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::{Pim, StoredEvent};

use super::*;

const ME: &str = "riley@contoso.example";

fn person(email: &str, partstat: &str) -> Attendee {
    Attendee { email: email.into(), name: email.into(), partstat: partstat.into(), ..Default::default() }
}

/// A server whose calendar holds `test` (item E1, no one invited), and a client signed in to it.
fn calendar() -> (super::server::Server, crate::ews::Client, String) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let test = parse(
        "<t:CalendarItem><t:Subject>test</t:Subject><t:Start>2026-11-03T09:00:00Z</t:Start><t:End>2026-11-03T10:00:00Z</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>test-1</t:UID><t:CalendarItemType>Single</t:CalendarItemType></t:CalendarItem>",
    );
    d.pim.push(("E1".into(), cal.clone(), test.kids[0].clone()));
    d.refused_guests.push("gone@contoso.example".into());
    d.refused_guests.push("odd-gone@contoso.example".into());
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, ME).unwrap();
    (server, c, cal)
}

/// The appointment as changed here: on the server already (`href`) or new, with these
/// attendees, organized by the user, the guests to be told.
fn changed(href: &str, uid: &str, attendees: Vec<Attendee>) -> StoredEvent {
    StoredEvent {
        calendar: crate::ews_pim::CALENDAR.into(),
        href: href.into(),
        etag: if href.is_empty() { String::new() } else { "ck".into() },
        event: CalEvent {
            uid: uid.into(),
            summary: "test 2".into(),
            start: 1_793_696_400,
            end: 1_793_700_000,
            organizer: Some(person(ME, "")),
            attendees,
            ..Default::default()
        },
        dirty: true,
        notify: true,
        respond: None,
        changed_too: false,
        teams_meeting_taken_off: false,
        talk_link_taken_off: false,
        was: None,
        guests_wait: Default::default(),
        proposed: None,
        reply: Default::default(),
    }
}

fn subject_of(server: &super::server::Server, id: &str) -> String {
    let data = server.data.lock().unwrap();
    data.pim.iter().find(|(i, _, _)| i == id).and_then(|(_, _, el)| el.text_of("Subject")).unwrap_or_default().to_string()
}

/// A meeting whose one guest is another of the user's accounts, made in the session: the server is
/// asked to invite them, as it is when they're added to an appointment that had no one. (Both were
/// saved telling no one, 28/12.)
#[test]
fn a_meeting_with_another_of_ones_accounts_is_announced_by_the_server() {
    use quatrelle_engine::Session;
    use serde_json::json;
    let (server, c, _) = calendar();
    let mut s = Session::open(Some(quatrelle_store::Store::memory()), quatrelle_model::dates::Clock::new(1_793_600_000, 0));
    let mut add = |params: serde_json::Value| s.run("account.add", &params).unwrap()["account"].as_str().unwrap().to_string();
    let id = add(json!({"email": ME, "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}));
    add(json!({"email": "r.moreno@home.example", "password": "pw"}));
    let calendars =
        vec![quatrelle_model::pim::CalendarInfo { id: crate::ews_pim::CALENDAR.into(), name: "Calendar".into(), main: true, ..Default::default() }];
    s.pim.entry(id.clone()).or_default().calendars = calendars;
    let sync = |s: &mut Session| {
        let out = crate::ews_pim::sync(&c, &s.pim[&id], 1_793_600_000).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        s.apply(quatrelle_model::Event::DavSynced { account: id.clone(), sync: Box::new(out) });
        std::mem::take(&mut server.data.lock().unwrap().meeting_sends)
    };
    let at = json!({"account": id, "start": "2026-11-12T10:00", "end": "2026-11-12T11:00"});
    let with = |more: serde_json::Value| {
        let mut p = at.clone();
        more.as_object().unwrap().iter().for_each(|(k, v)| p[k] = v.clone());
        p
    };
    let made = |s: &mut Session, p: serde_json::Value| s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    made(&mut s, with(json!({"summary": "Dentist", "attendees": "r.moreno@home.example"})));
    assert_eq!(sync(&mut s), ["SendToAllAndSaveCopy"], "invited as it's made");
    let alone = made(&mut s, with(json!({"summary": "Haircut"})));
    assert_eq!(sync(&mut s), ["SendToNone"], "no one to tell");
    // (Its server names it its own way once it has it.)
    let uid = s.pim[&id].events.iter().find(|e| e.event.summary == "Haircut").map_or(alone, |e| e.event.uid.clone());
    s.run("event.update", &json!({"uid": uid, "attendees": "r.moreno@home.example"})).unwrap();
    assert_eq!(sync(&mut s), ["SendToAllAndSaveCopy"], "invited as they're added");
}

/// The user alone as attendee (Exchange lists the organizer among them): no one to tell. The
/// change is saved telling no one, changed or new, and nothing is left to send.
#[test]
fn an_appointment_with_only_the_user_is_saved_telling_no_one() {
    let (server, c, _) = calendar();
    let pim = Pim {
        events: vec![changed("E1", "test-1", vec![person(ME, "ACCEPTED")]), changed("", "new-1", vec![person(ME, "ACCEPTED")])],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.pushed_events.len(), 2, "both saved: {:?}", out.pushed_events);
    assert!(out.pushed_events.iter().all(|e| !e.dirty && !e.notify));
    assert_eq!(subject_of(&server, "E1"), "test 2");
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToNone", "SendToNone"]);
}

/// A guest the server won't send to: the change is saved all the same, telling no one, and
/// one error says who wasn't told, in the server's words. Nothing is left to send: the next
/// sync sends nothing.
#[test]
fn a_guest_the_server_refuses_leaves_the_change_saved_and_says_so() {
    let (server, c, _) = calendar();
    let pim = Pim {
        events: vec![changed("E1", "test-1", vec![person(ME, "ACCEPTED"), person("gone@contoso.example", "NEEDS-ACTION")])],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    let error = &out.errors[0];
    assert!(error.contains("gone@contoso.example") && error.contains("At least one recipient isn't valid."), "{error}");
    assert_eq!(out.pushed_events.len(), 1, "saved: {:?}", out.pushed_events);
    assert!(!out.pushed_events[0].dirty && !out.pushed_events[0].notify);
    assert_eq!(subject_of(&server, "E1"), "test 2");
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToAllAndSaveCopy", "SendToNone"]);
    // As the engine keeps it: what was pushed, clean.
    let next = Pim { events: out.pushed_events.clone(), ..Default::default() };
    let again = crate::ews_pim::sync(&c, &next, 1_793_600_100).unwrap();
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    assert_eq!(server.data.lock().unwrap().meeting_sends.len(), 2, "nothing sent again");
}

/// The on-premises server's code was never seen, only its words: a refusal of a send that
/// speaks of recipients is one whatever its code, and is saved telling no one just the same.
#[test]
fn a_refusal_for_recipients_under_another_code_is_treated_the_same() {
    let (server, c, _) = calendar();
    let pim = Pim {
        events: vec![changed("E1", "test-1", vec![person(ME, "ACCEPTED"), person("odd-gone@contoso.example", "NEEDS-ACTION")])],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    assert!(out.errors[0].contains("At least one recipient isn't valid."), "{}", out.errors[0]);
    assert_eq!(out.pushed_events.len(), 1);
    assert!(!out.pushed_events[0].dirty && !out.pushed_events[0].notify);
    assert_eq!(subject_of(&server, "E1"), "test 2");
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToAllAndSaveCopy", "SendToNone"]);
}

/// A hostile server reflects the `Bearer` it was sent in its refusal for a meeting's
/// recipients: the change is saved telling no one, and neither the saved error nor the log
/// carries the token.
#[test]
fn a_reflected_token_in_a_recipient_refusal_never_reaches_a_log_or_the_error() {
    let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    let tap = crate::fakes::logs::tap(|l| l.contains("saved without telling the guests") || l.contains("test 2"));
    let (server, c, _) = calendar();
    server.data.lock().unwrap().recipient_refusal_text = Some(format!("At least one recipient isn't valid: {token}"));
    let pim = Pim {
        events: vec![changed("E1", "test-1", vec![person(ME, "ACCEPTED"), person("gone@contoso.example", "NEEDS-ACTION")])],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    assert!(!out.errors[0].contains(token), "the saved error is masked: {}", out.errors[0]);
    assert!(!tap.lines().iter().any(|l| l.contains(token)), "the log is masked: {:?}", tap.lines());
    assert_eq!(out.pushed_events.len(), 1);
    assert!(!out.pushed_events[0].dirty && !out.pushed_events[0].notify);
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToAllAndSaveCopy", "SendToNone"]);
}

/// A new meeting with a guest the server refuses is created once, telling no one, with one error.
#[test]
fn a_new_meeting_with_a_refused_guest_is_created_telling_no_one() {
    let (server, c, _) = calendar();
    let pim = Pim {
        events: vec![changed("", "new-1", vec![person(ME, "ACCEPTED"), person("gone@contoso.example", "NEEDS-ACTION")])],
        ..Default::default()
    };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    assert!(out.errors[0].contains("gone@contoso.example"), "{}", out.errors[0]);
    assert_eq!(out.pushed_events.len(), 1);
    let e = &out.pushed_events[0];
    assert!(!e.href.is_empty() && !e.dirty && !e.notify, "{e:?}");
    assert_eq!(subject_of(&server, &e.href), "test 2");
    let d = server.data.lock().unwrap();
    assert_eq!(d.meeting_sends, ["SendToAllAndSaveCopy", "SendToNone"]);
    assert_eq!(d.pim.iter().filter(|(_, _, el)| el.text_of("Subject") == Some("test 2")).count(), 1, "created once");
}

/// The error names a few guests, then how many more, not all of up to 500.
#[test]
fn the_error_names_a_few_refused_guests_and_counts_the_others() {
    let (_server, c, _) = calendar();
    let mut guests = vec![person(ME, "ACCEPTED"), person("gone@contoso.example", "NEEDS-ACTION")];
    guests.extend((0..40).map(|i| person(&format!("g{i}@contoso.example"), "NEEDS-ACTION")));
    let pim = Pim { events: vec![changed("E1", "test-1", guests)], ..Default::default() };
    let out = crate::ews_pim::sync(&c, &pim, 1_793_600_000).unwrap();
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    let error = &out.errors[0];
    assert!(error.contains("(+38)"), "{error}");
    assert!(error.len() < 400, "{} bytes: {error}", error.len());
}

/// A meeting forwarded on Exchange goes as Outlook builds it there: the invitation made by
/// Quatrelle (iMIP, `method="REQUEST"`) submitted as MIME and sent, the server never asked to
/// forward its item (`ForwardItem`); Microsoft 365's own forward, asked of an EWS account, is
/// refused without a request. What it shows is the fake server carrying the iTIP as it came: a
/// real Exchange turns the message into a meeting item and writes its source again, which only
/// a capture of a real one can show.
#[test]
fn a_forward_built_here_is_carried_as_imip_by_the_fake_exchange() {
    use quatrelle_model::EmailAddress;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-forward-imip");
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: ME.into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let meeting = CalEvent {
        uid: "fwd@soundlab.example".into(),
        summary: "Grade review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        organizer: Some(Attendee { email: "ana@soundlab.example".into(), name: "Ana".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "sam@contoso.example".into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() }],
        ..Default::default()
    };
    let draft = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Sam", "sam@contoso.example")],
        subject: "Fwd: Grade review".into(),
        body: "Riley forwarded you this meeting.".into(),
        calendar: Some(quatrelle_mime::OutCalendar {
            method: "REQUEST".into(),
            data: quatrelle_model::ical::write(&[meeting], Some("REQUEST"), 1_792_000_000),
        }),
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&draft, &EmailAddress::new("Riley", ME), 1_792_000_000, "<fwd-1@x>").unwrap();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw,
        from: ME.into(),
        recipients: vec!["sam@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    pool.submit(Job::ForwardEvent { account: "a1".into(), id: 8, item: "E1".into(), to: vec![EmailAddress::new("", "sam@contoso.example")] });
    until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 8, .. }));
    let d = data.lock().unwrap();
    let sent = d.sent.last().expect("submitted").clone();
    assert!(String::from_utf8_lossy(&sent).contains("method=\"REQUEST\""), "an iTIP request");
    let parsed = quatrelle_mime::parse(&sent).expect("a message");
    let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar")).expect("its calendar");
    let ics = quatrelle_mime::attachment_text(&sent, part.index).unwrap_or_default();
    assert!(ics.contains("METHOD:REQUEST") && ics.contains("UID:fwd@soundlab.example"), "{ics}");
    assert!(!d.calls.iter().any(|c| c == "ForwardItem"), "{:?}", d.calls);
    drop(d);
    drop(pool);
}

mod elsewhere;
mod listed;
