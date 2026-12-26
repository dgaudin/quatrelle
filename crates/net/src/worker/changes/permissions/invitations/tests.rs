// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Calendars shared with the account's owner, answered through a worker: what's held is listed,
//! an answer goes once and to what was shown, a lost one is settled by what the server says.

use quatrelle_model::pim::{PIM_DOC, Pim};
use quatrelle_model::{Security, ServerConfig};

use super::*;
use crate::dav::Dialect;
use crate::fakes::fake_dav::{self, invitations::Held};

fn held(uid: &str, from: &str) -> Held {
    Held {
        uid: uid.into(),
        from: from.into(),
        address: format!("{uid}@studio.example"),
        calendar: "Work & more".into(),
        write: uid == "ana",
        state: "invite-noresponse",
    }
}

fn worker(s: &fake_dav::Server, name: &str) -> (Worker, Pool) {
    {
        let mut d = s.data.lock().unwrap();
        d.shares.dialect = Some(Dialect::CalendarServer);
        d.invites.held = vec![held("ana", "Ana Diaz"), held("bo", "Bo")];
    }
    let nowhere = ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None };
    let acc = AccountConfig { id: "a1".into(), email: fake_dav::USER.into(), imap: nowhere.clone(), smtp: nowhere, ..Default::default() };
    let store = crate::fake::tests_store(name);
    let pim = Pim { caldav_home: Some(format!("{}/dav/cal/", s.base)), ..Default::default() };
    store.save_account_doc("a1", PIM_DOC, &pim).unwrap();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    (Worker::new(acc, Auth::shared(fake_dav::PASSWORD.to_string().into()), store, pool.sink.clone(), SyncOptions::default()), pool)
}

fn ask(w: &mut Worker, pool: &Pool, answer: Option<ShareAnswer>) -> (Option<ShareInvitations>, bool, Option<String>) {
    w.handle(Job::ShareInvitations { account: "a1".into(), ask: 3, answer });
    loop {
        if let Event::ShareInvitations { read, done, error, ask: 3, .. } = pool.wait(std::time::Duration::from_secs(5)).expect("an answer") {
            return (read, done, error);
        }
    }
}

#[test]
fn a_calendar_shared_with_me_is_accepted_once() {
    let s = fake_dav::serve();
    let (mut w, pool) = worker(&s, "invited-accept");
    s.data.lock().unwrap().invites.others = true;
    let (read, done, error) = ask(&mut w, &pool, None);
    let read = read.expect("listed");
    assert!(!done && error.is_none(), "{error:?}");
    assert!(s.data.lock().unwrap().invites.posted.is_empty(), "looking answers nothing");
    // The one that can't be read is counted, another kind isn't an invitation.
    assert_eq!((read.waiting.len(), read.unread, read.more, read.by_itself), (2, 1, false, false));
    let ana = read.waiting[0].clone();
    assert_eq!((ana.from.as_str(), ana.address.as_str(), ana.calendar.as_str(), ana.write), ("Ana Diaz", "ana@studio.example", "Work & more", true));
    let (read, done, error) = ask(&mut w, &pool, Some(ShareAnswer { to: ana.clone(), accept: true }));
    assert!(done && error.is_none(), "{error:?}");
    assert_eq!(read.unwrap().waiting.iter().map(|i| i.uid.as_str()).collect::<Vec<_>>(), ["bo"]);
    let d = s.data.lock().unwrap();
    let [posted] = d.invites.posted.as_slice() else { panic!("sent once: {:?}", d.invites.posted) };
    for part in
        ["<cs:invite-accepted/>", "<cs:in-reply-to>ana</cs:in-reply-to>", "<d:href>/dav/calendars/ana/work/</d:href>", "mailto:me@studio.example"]
    {
        assert!(posted.contains(part), "{part}: {posted}");
    }
    assert_eq!(d.invites.held.len(), 1, "the answered one's notification taken away, the other's left");
}

#[test]
fn an_answer_goes_to_what_was_shown_alone() {
    let s = fake_dav::serve();
    let (mut w, pool) = worker(&s, "invited-changed");
    let bo = ask(&mut w, &pool, None).0.unwrap().waiting[1].clone();
    // Sharing something else under the same id since.
    s.data.lock().unwrap().invites.held[1].calendar = "Something else".into();
    let (read, done, error) = ask(&mut w, &pool, Some(ShareAnswer { to: bo, accept: true }));
    assert!(!done && error.unwrap().contains("changed on the server"));
    assert_eq!(read.unwrap().waiting.len(), 2);
    assert!(s.data.lock().unwrap().invites.posted.is_empty(), "nothing answered");
}

#[test]
fn a_lost_answer_is_what_the_server_says_it_is() {
    for (tells, settled) in [(true, true), (false, false)] {
        let s = fake_dav::serve();
        let (mut w, pool) = worker(&s, if tells { "invited-lost-told" } else { "invited-lost" });
        let ana = ask(&mut w, &pool, None).0.unwrap().waiting[0].clone();
        {
            let mut d = s.data.lock().unwrap();
            (d.invites.tells, d.invites.lose_answer) = (tells, true);
        }
        let (_, done, error) = ask(&mut w, &pool, Some(ShareAnswer { to: ana, accept: false }));
        assert_eq!((done, error.is_none()), (settled, settled), "{error:?}");
        let d = s.data.lock().unwrap();
        assert_eq!((d.invites.posted.len(), d.invites.held.len()), (1, 2), "asked once, nothing taken away on a doubt");
    }
}

#[test]
fn a_refusal_and_a_server_without_invitations_are_said() {
    let s = fake_dav::serve();
    let (mut w, pool) = worker(&s, "invited-refused");
    let ana = ask(&mut w, &pool, None).0.unwrap().waiting[0].clone();
    s.data.lock().unwrap().invites.refuse = Some("403 Forbidden");
    let (read, done, error) = ask(&mut w, &pool, Some(ShareAnswer { to: ana, accept: true }));
    assert!(!done && error.is_some() && read.unwrap().waiting.len() == 2);
    s.data.lock().unwrap().invites.none = true;
    let (read, _, error) = ask(&mut w, &pool, None);
    assert!(error.is_none() && read.unwrap().by_itself);
    // Said to be on another server: nothing goes there.
    let other = fake_dav::serve();
    {
        let mut d = s.data.lock().unwrap();
        (d.invites.none, d.invites.elsewhere) = (false, Some(format!("{}/dav/notifications/me/", other.base)));
    }
    let (read, _, error) = ask(&mut w, &pool, None);
    assert!(read.is_none() && error.is_some());
    assert!(other.data.lock().unwrap().log.is_empty(), "{:?}", other.data.lock().unwrap().log);
}

/// A notification said to be somewhere else than right in the notifications' collection — one of
/// the person's own appointments, by whatever way there — is neither read nor deleted.
#[test]
fn only_a_notification_is_ever_deleted() {
    for at in [
        "/dav/cal/work/ana.ics",
        "/dav/notifications/me/../../cal/work/ana.ics",
        "/dav/notifications/me/%2e%2e%2F%2e%2e%2Fcal%2Fwork%2Fana.ics",
        "/dav/notifications/me/..",
        "/dav/notifications/me",
        "/dav/notifications/meg/ana.xml",
    ] {
        let s = fake_dav::serve();
        let (mut w, pool) = worker(&s, "invited-beside");
        s.data.lock().unwrap().invites.first_at = Some(at.into());
        let read = ask(&mut w, &pool, None).0.expect("listed");
        for ana in read.waiting.iter().filter(|i| i.uid == "ana") {
            ask(&mut w, &pool, Some(ShareAnswer { to: ana.clone(), accept: false }));
        }
        let log = s.data.lock().unwrap().log.clone();
        assert!(!log.iter().any(|l| l.starts_with("DELETE") || l == &format!("GET {at}")), "{at}: {log:?}");
        assert_eq!((read.waiting.len(), read.unread), (1, 1), "{at}: said to be unreadable here");
        // The other one, where it should be, is answered and taken away as before.
        assert!(ask(&mut w, &pool, Some(ShareAnswer { to: read.waiting[0].clone(), accept: false })).1);
        assert!(s.data.lock().unwrap().log.iter().any(|l| l == "DELETE /dav/notifications/me/bo.xml"));
    }
}

/// Accepted, a calendar is named with whom it's from, and never as one of the person's own is.
#[test]
fn an_accepted_calendar_says_whom_its_from() {
    for (own, name) in [
        (vec!["Work & more"], "<cs:summary>Work &amp; more (ana@studio.example)</cs:summary>"),
        (
            vec!["WORK & more (Ana@studio.example)", "work & more (ana@studio.example) 2"],
            "<cs:summary>Work &amp; more (ana@studio.example) 3</cs:summary>",
        ),
    ] {
        let s = fake_dav::serve();
        let (mut w, pool) = worker(&s, "invited-named");
        let calendars = own.iter().map(|n| quatrelle_model::pim::CalendarInfo { id: (*n).into(), name: (*n).into(), ..Default::default() }).collect();
        let pim = Pim { caldav_home: Some(format!("{}/dav/cal/", s.base)), calendars, ..Default::default() };
        w.store.save_account_doc("a1", PIM_DOC, &pim).unwrap();
        let ana = ask(&mut w, &pool, None).0.unwrap().waiting[0].clone();
        assert!(ask(&mut w, &pool, Some(ShareAnswer { to: ana, accept: true })).1);
        let posted = s.data.lock().unwrap().invites.posted.clone();
        assert!(posted.iter().any(|p| p.contains(name)), "{own:?}: {posted:?}");
    }
}
