// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: another of the user's own accounts invited to their meeting is a guest like any
//! other. A meeting whose guests were all the user's accounts was saved without inviting anyone,
//! and nothing said so (28/12).

use super::*;

/// The user's other address, an account here too.
const HOME: &str = "zoe@home.example";

/// How the first account's server tells guests of a meeting.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Ews,
    Graph,
    /// None: they're told by mail from here.
    Mail,
}

/// Two accounts of the user, [`ME`] on a server of this `kind`, then [`HOME`]; a calendar each.
fn two(name: &str, kind: Kind) -> (Session, String, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let mut add = |params: Value| s.run("account.add", &params).unwrap()["account"].as_str().unwrap().to_string();
    let mut first = json!({"email": ME, "password": "pw"});
    if kind == Kind::Ews {
        first["ews"] = json!("https://mail.contoso.example/EWS/Exchange.asmx");
    }
    let (id, home) = (add(first), add(json!({"email": HOME, "password": "pw"})));
    if kind == Kind::Graph
        && let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id)
    {
        a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
    }
    for (account, calendar) in [(&id, "work"), (&home, "home")] {
        s.pim_mut(account).calendars = vec![CalendarInfo { id: calendar.into(), name: "Calendar".into(), main: true, ..Default::default() }];
    }
    s.take_jobs();
    (s, id, home)
}

/// The recipients of what's mailed since last looked at.
fn mailed(s: &mut Session) -> Vec<Vec<String>> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::Send { recipients, .. } = j { Some(recipients) } else { None }).collect()
}

fn made(s: &mut Session, account: &str, attendees: &str) -> String {
    let p = json!({"account": account, "summary": "Dentist", "start": "2026-10-20T10:00", "end": "2026-10-20T11:00", "attendees": attendees});
    s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string()
}

fn kept(s: &Session, account: &str, uid: &str) -> StoredEvent {
    s.pim[account].events.iter().find(|e| e.event.uid == uid).cloned().unwrap()
}

/// Made with that account as its one guest, the meeting is announced: by its server, or by mail.
#[test]
fn a_meeting_with_another_of_ones_accounts_is_announced() {
    for kind in [Kind::Ews, Kind::Graph, Kind::Mail] {
        let (mut s, id, _) = two(&format!("own-made-{kind:?}"), kind);
        let uid = made(&mut s, &id, HOME);
        let by_server = kind != Kind::Mail;
        assert_eq!(kept(&s, &id, &uid).notify, by_server, "{kind:?}: its server is asked to invite them");
        assert_eq!(mailed(&mut s), if by_server { vec![] } else { vec![vec![HOME.to_string()]] }, "{kind:?}");
        assert!(s.organizes(&kept(&s, &id, &uid).event), "{kind:?}");
        let at = kept(&s, &id, &uid).event.start;
        let shown = s.agenda(at - 60, at + 60).into_iter().find(|i| i.uid == uid && i.account == id).unwrap();
        assert!(shown.organized && shown.movable, "{kind:?}: the user's own meeting, with someone to tell");
        done(s);
    }
}

/// An appointment given that account as a guest is announced as it's saved; so is a later change.
#[test]
fn an_appointment_given_another_of_ones_accounts_is_announced() {
    for kind in [Kind::Ews, Kind::Graph, Kind::Mail] {
        let (mut s, id, _) = two(&format!("own-added-{kind:?}"), kind);
        let uid = made(&mut s, &id, "");
        assert!(!kept(&s, &id, &uid).notify && mailed(&mut s).is_empty(), "{kind:?}: no one to tell yet");
        s.run("event.update", &json!({"uid": uid, "attendees": HOME})).unwrap();
        let told = |s: &mut Session| {
            let marked = s.pim_mut(&id).events.iter_mut().find(|e| e.event.uid == uid).map(|e| std::mem::take(&mut e.notify)).unwrap();
            (marked, mailed(s))
        };
        let expected = if kind == Kind::Mail { (false, vec![vec![HOME.to_string()]]) } else { (true, vec![]) };
        assert_eq!(told(&mut s), expected, "{kind:?}");
        // Moved: they're asked again, their answer standing for the old time.
        if let Some(e) = s.pim_mut(&id).events.iter_mut().find(|e| e.event.uid == uid) {
            e.event.attendees.iter_mut().for_each(|a| a.partstat = "ACCEPTED".into());
        }
        s.run("event.update", &json!({"uid": uid, "start": "2026-10-21T10:00", "end": "2026-10-21T11:00"})).unwrap();
        assert_eq!(told(&mut s), expected, "{kind:?}: moved");
        assert_eq!(kept(&s, &id, &uid).event.attendees[0].partstat, "NEEDS-ACTION", "{kind:?}");
        done(s);
    }
}

/// Deleted, the meeting is called off with that account, as with any guest.
#[test]
fn a_meeting_with_another_of_ones_accounts_is_called_off() {
    for kind in [Kind::Ews, Kind::Graph, Kind::Mail] {
        let (mut s, id, _) = two(&format!("own-deleted-{kind:?}"), kind);
        let uid = made(&mut s, &id, HOME);
        mailed(&mut s);
        // On its server by now.
        for e in s.pim_mut(&id).events.iter_mut() {
            (e.href, e.etag, e.dirty, e.notify) = ("I9".into(), "ck".into(), false, false);
        }
        assert_eq!(s.agent_writes_to("event.delete", &json!({"uid": uid})), [HOME], "{kind:?}: an agent asks first");
        s.run("event.delete", &json!({"uid": uid})).unwrap();
        let gone = s.pim[&id].deleted.iter().map(|t| t.notify).collect::<Vec<_>>();
        if kind == Kind::Mail {
            assert_eq!(mailed(&mut s), [[HOME]], "called off by mail");
        } else {
            assert_eq!(gone, [true], "{kind:?}: its server is asked to call it off");
        }
        done(s);
    }
}

/// The organizer alone, under both of their account's addresses: nobody to tell.
#[test]
fn ones_two_addresses_in_one_account_are_no_guests() {
    let alias = "z.dupre@contoso.example";
    for attendees in [vec![alias], vec![ME], vec![ME, alias], vec!["MAILTO:Z.Dupre@Contoso.example"]] {
        let (mut s, id) = exchange_with("own-alias", attendees.iter().map(|a| person(a, "ACCEPTED")).collect());
        if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
            a.config.username = alias.into();
        }
        s.run("event.update", &json!({"uid": "test-1", "summary": "x"})).unwrap();
        let e = stored(&s, &id);
        assert!(e.dirty && !e.notify, "{attendees:?}: {e:?}");
        assert!(!s.organizes(&e.event), "{attendees:?}");
        s.run("event.delete", &json!({"uid": "test-1"})).unwrap();
        assert!(s.pim[&id].deleted.iter().all(|t| !t.notify), "{attendees:?}");
        done(s);
    }
}
