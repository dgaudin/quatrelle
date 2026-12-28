// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: one of the user's accounts invited by another of theirs. The invitation is that
//! account's to answer, and the answer goes back for that guest alone, not for the user's others
//! invited to the same meeting (28/12).

use super::*;

/// The account that organizes, and a third one of the user's, invited too.
const HOME: &str = "riley@home.example";
const CLUB: &str = "riley@club.example";

/// [`RILEY`] with its Inbox and calendars known, and the user's two other accounts.
fn three(name: &str) -> (Session, String, String) {
    let (mut s, id) = imap_session(name, true);
    let mut add = |email: &str| s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let home = add(HOME);
    add(CLUB);
    // The organizer's Inbox, looked at once too.
    let inbox =
        quatrelle_model::Folder { account: home.clone(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: home.clone(), folders: vec![inbox] });
    let empty: quatrelle_store::FolderState = quatrelle_store::FolderState { validity: 7, uid_next: 1000, ..Default::default() };
    s.store.as_ref().unwrap().save_folder(&home, "INBOX", &empty).unwrap();
    s.apply(Event::FolderChanged { account: home.clone(), folder: "INBOX".into() });
    s.apply(Event::DavSynced { account: home.clone(), sync: Box::new(DavSync { checked: NOW, ..Default::default() }) });
    s.take_jobs();
    (s, id, home)
}

/// The meeting made in the account `home` with the two others invited, and what was mailed.
fn invited(s: &mut Session, home: &str) -> (String, Vec<u8>) {
    let p = json!({"account": home, "summary": "Rehearsal", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": format!("{RILEY}, {CLUB}")});
    let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let sent: Vec<_> = mails(s);
    assert_eq!(sent.len(), 1, "one invitation, to both");
    assert_eq!(sent[0].1, [RILEY, CLUB]);
    (uid, sent[0].2.clone())
}

/// What's mailed since last looked at: from which account, to whom, its source.
fn mails(s: &mut Session) -> Vec<(String, Vec<String>, Vec<u8>)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| if let Job::Send { account, recipients, raw, .. } = j { Some((account, recipients, raw)) } else { None })
        .collect()
}

fn copy<'a>(s: &'a Session, account: &str, uid: &str) -> Option<&'a StoredEvent> {
    s.pim.get(account)?.events.iter().find(|e| e.event.uid == uid)
}

fn line(e: &StoredEvent, email: &str) -> String {
    e.event.attendees.iter().find(|a| a.email.eq_ignore_ascii_case(email)).map(|a| a.partstat.clone()).unwrap_or_default()
}

/// The invitation comes into the other account as anyone's: in its calendar, awaiting its answer,
/// not the user's to move there. Answered, that account's place alone is, and the organizer's own
/// copy has it on the right guest.
#[test]
fn an_invitation_from_another_of_ones_accounts_is_answered_for_that_one() {
    let (mut s, id, home) = three("accounts-own-invited");
    let (uid, invitation) = invited(&mut s, &home);
    let key = arrive(&mut s, &id, 1001, invitation);
    let here = copy(&s, &id, &uid).expect("in the invited account's calendar");
    assert_eq!(line(here, RILEY), "NEEDS-ACTION");
    let day = || (NOW, NOW + 2 * 86_400);
    let shown = |s: &Session, account: &str| s.agenda(day().0, day().1).into_iter().find(|i| i.uid == uid && i.account == account).unwrap();
    let theirs = shown(&s, &id);
    assert!(theirs.needs_reply && !theirs.organized && !theirs.movable, "someone's meeting there");
    let own = shown(&s, &home);
    assert!(!own.needs_reply && own.organized && own.movable, "the user's own in the account that organizes it");
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let card = s.invite().expect("its card");
    assert!(card.problem.is_none(), "{:?}", card.problem);
    assert_eq!(s.agent_writes_to("invite.respond", &json!({"answer": "accepted"})).len(), 1, "an agent asks first");
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let here = copy(&s, &id, &uid).unwrap();
    assert_eq!((line(here, RILEY).as_str(), line(here, CLUB).as_str()), ("ACCEPTED", "NEEDS-ACTION"), "the other account hasn't answered");
    let sent = mails(&mut s);
    let [(from, to, raw)] = sent.as_slice() else { panic!("one answer: {}", sent.len()) };
    assert_eq!((from.as_str(), to.as_slice()), (id.as_str(), [HOME.to_string()].as_slice()));
    let parsed = quatrelle_mime::parse(raw).unwrap();
    let index = parsed.attachments.iter().find(|a| a.mime.starts_with("text/calendar")).unwrap().index;
    let text = String::from_utf8(quatrelle_mime::attachment_data(raw, index).unwrap()).unwrap();
    let reply = ical::parse(&text, 0);
    let named: Vec<(&str, &str)> = reply.events[0].attendees.iter().map(|a| (a.email.as_str(), a.partstat.as_str())).collect();
    assert_eq!(named, [(RILEY, "ACCEPTED")], "for that guest alone");
    // Back in the organizer's Inbox, it's noted on that guest.
    let raw = raw.clone();
    let key = arrive(&mut s, &home, 1002, raw);
    if line(copy(&s, &home, &uid).unwrap(), RILEY) != "ACCEPTED" {
        s.run("folder.open", &json!({"account": home, "folder": "INBOX"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run("invite.apply", &json!({})).unwrap();
    }
    let own = copy(&s, &home, &uid).unwrap();
    assert_eq!((line(own, RILEY).as_str(), line(own, CLUB).as_str()), ("ACCEPTED", "NEEDS-ACTION"));
    done(s);
}

/// The invited account's copy is one guest's: changed or deleted there, the others aren't told
/// anything, and the meeting stays in the account that organizes it.
#[test]
fn the_invited_accounts_copy_calls_nothing_off() {
    let (mut s, id, home) = three("accounts-own-copy");
    let (uid, invitation) = invited(&mut s, &home);
    arrive(&mut s, &id, 1001, invitation);
    let sequence = copy(&s, &id, &uid).unwrap().event.sequence;
    s.run("event.update", &json!({"uid": uid, "account": id, "reminder": 30})).unwrap();
    assert!(mails(&mut s).is_empty(), "a reminder of one's own tells no one");
    assert_eq!(copy(&s, &id, &uid).unwrap().event.sequence, sequence);
    s.run("event.delete", &json!({"uid": uid, "account": id})).unwrap();
    assert!(copy(&s, &id, &uid).is_none() && copy(&s, &home, &uid).is_some());
    for (_, to, raw) in mails(&mut s) {
        let text = String::from_utf8_lossy(&raw).into_owned();
        assert!(!text.contains("method=CANCEL") && to == [HOME], "nothing called off: {to:?}");
    }
    done(s);
}

/// On Exchange and Microsoft 365, the invited account answers on its server's copy, for itself.
#[test]
fn an_exchange_account_answers_another_of_ones_accounts() {
    for graph in [false, true] {
        let mut s = sample_session(&format!("own-exchange-{graph}"));
        let mine = s.account("sample").unwrap().config.email.clone();
        s.run("account.add", &json!({"email": HOME, "password": "pw"})).unwrap();
        s.run("account.add", &json!({"email": CLUB, "password": "pw"})).unwrap();
        if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
            if graph {
                a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
            } else {
                a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
            }
        }
        let who = |email: &str| Attendee { email: email.into(), partstat: "NEEDS-ACTION".into(), ..Default::default() };
        let p = s.pim_mut("sample");
        p.calendars = vec![CalendarInfo { id: "calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }];
        p.events = vec![StoredEvent {
            calendar: "calendar".into(),
            href: "S2".into(),
            etag: "ck".into(),
            event: CalEvent {
                uid: "own-1".into(),
                summary: "Rehearsal".into(),
                start: NOW + 86_400,
                end: NOW + 90_000,
                organizer: Some(Attendee { email: HOME.into(), ..Default::default() }),
                attendees: vec![who(&mine), who(CLUB)],
                ..Default::default()
            },
            ..Default::default()
        }];
        s.take_jobs();
        let shown = s.agenda(NOW, NOW + 2 * 86_400).into_iter().find(|i| i.uid == "own-1").unwrap();
        assert!(shown.needs_reply && !shown.organized && !shown.movable, "{graph}");
        s.run("event.respond", &json!({"uid": "own-1", "answer": "tentative"})).unwrap();
        let e = copy(&s, "sample", "own-1").unwrap();
        assert_eq!(e.respond.as_deref(), Some("TENTATIVE"), "{graph}: given to its server");
        assert_eq!((line(e, &mine).as_str(), line(e, CLUB).as_str()), ("TENTATIVE", "NEEDS-ACTION"), "{graph}");
        assert!(!e.notify, "{graph}");
        done(s);
    }
}

/// An invitation to an address of the user's that isn't this account's (their mail forwarded
/// here) is still theirs to answer here.
#[test]
fn mail_forwarded_from_another_account_is_still_answered_here() {
    let (mut s, id, _) = three("accounts-own-forwarded");
    let event = CalEvent {
        uid: "fwd@soundlab.example".into(),
        summary: "Grade review".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![Attendee { email: CLUB.into(), partstat: "NEEDS-ACTION".into(), ..Default::default() }],
        ..Default::default()
    };
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[event]));
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let e = copy(&s, &id, "fwd@soundlab.example").unwrap();
    assert_eq!((e.event.attendees.len(), line(e, CLUB).as_str()), (1, "ACCEPTED"), "no second line for the same person");
    done(s);
}
