// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the days, title and reminder of a flagged message sent to another account are
//! kept on this computer when its new server has no place for them, once it is there, and it is
//! said when Microsoft 365 is the one.

use super::*;

const DAY: i64 = 86_400;
const HERE_ONLY: &str = "1 messages keep the title or reminder of their follow-up on this computer only: Microsoft 365 has no place for them";
const LOST: &str = "1 messages lost the dates, title or reminder of their follow-up: they have no Message-ID to keep them under";

/// Plans in the Inbox of `a1`, on an Exchange server that says its follow-up; `a2` on IMAP, or on
/// Microsoft 365.
fn followed(name: &str, title: &str, reminder: i64, graph: bool) -> Session {
    let s = three_accounts(name, &["Plans"]);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut accounts = store.load_accounts().unwrap();
    accounts[0].ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    accounts[1].graph = graph.then(|| "https://graph.example/v1.0".into());
    store.save_accounts(&accounts).unwrap();
    let mut inbox = store.load_folder("a1", "INBOX").unwrap();
    let f = &mut inbox.messages[0].flags;
    f.flagged = true;
    f.follow_up = quatrelle_model::FollowUp { start: 20_000 * DAY, due: 20_003 * DAY, reminder, title: title.into() };
    store.save_folder("a1", "INBOX", &inbox).unwrap();
    open(store)
}

/// What is kept here of the one message's: start, due, reminder, title.
fn here(s: &Session, id: &str) -> (Option<i64>, Option<i64>, Option<i64>, Option<String>) {
    let p = &s.prefs;
    let at = |m: &std::collections::BTreeMap<String, i64>| m.get(id).copied();
    (at(&p.follow_up_start), at(&p.follow_up), at(&p.follow_up_reminder), p.follow_up_title.get(id).cloned())
}

fn id(s: &Session) -> String {
    s.list[0].follow_up_id()
}

#[test]
fn what_an_imap_server_has_no_place_for_is_kept_here() {
    for command in ["mail.move", "mail.copy"] {
        let mut s = followed("followed-imap", "Call Zoe back", 20_002 * DAY + 3600, false);
        let id = id(&s);
        let jobs = send_all(&mut s, command);
        assert_eq!(here(&s, &id), (None, None, None, None), "not before it is there");
        play(&mut s, jobs);
        assert_eq!(here(&s, &id), (Some(20_000), Some(20_003), Some(20_002 * DAY + 3600), Some("Call Zoe back".into())), "{command}");
        assert!(!said(&s).iter().any(|t| t.contains("Microsoft")), "{:?}", said(&s));
        done(s);
    }
}

/// Microsoft 365 keeps the days: only the rest is kept here, and said, a rule's mail or not. A
/// flag as Outlook sets it, titled as its message, has nothing to lose.
#[test]
fn what_microsoft_365_has_no_place_for_is_kept_here_and_said() {
    for (title, reminder, told) in [("Call Zoe back", 0, true), ("Plans", 20_002 * DAY, true), ("Plans", 0, false)] {
        for by_rule in [false, true] {
            let mut s = followed("followed-graph", title, reminder, true);
            let id = id(&s);
            let jobs = if by_rule {
                let rule = json!({"name": "all", "enabled": true, "account": "a1", "conditions": [{"if": "subject", "value": "Plans"}],
                    "actions": [{"do": "moveToAccount", "value": {"account": "a2", "folder": "Work"}}]});
                s.run("rules.set", &json!({"rules": [rule]})).unwrap();
                s.take_jobs();
                s.run("rules.run", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
                s.take_jobs()
            } else {
                send_all(&mut s, "mail.move")
            };
            play(&mut s, jobs);
            let kept = Some(title.to_string()).filter(|t| t != "Plans");
            assert_eq!(here(&s, &id), (None, None, Some(reminder).filter(|r| *r > 0), kept), "{title} {reminder} {by_rule}");
            assert_eq!(said(&s).iter().filter(|t| **t == HERE_ONLY).count(), usize::from(told), "{title} {reminder} {by_rule}: {:?}", said(&s));
            done(s);
        }
    }
}

/// One that stays has everything where it was: nothing is kept twice.
#[test]
fn a_message_that_stays_leaves_nothing_here() {
    let mut s = followed("followed-kept", "Call Zoe back", 20_002 * DAY, true);
    let id = id(&s);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 0, Some((1, TRANSFER_TOO_BIG)), None);
    assert_eq!(here(&s, &id), (None, None, None, None));
    assert!(!said(&s).contains(&HERE_ONLY));
    done(s);
}

/// A reminder dismissed in the account it leaves doesn't ring again in the other.
#[test]
fn a_reminder_dismissed_doesnt_ring_again_in_its_new_account() {
    let rings = 20_002 * DAY;
    let mut s = followed("followed-dismissed", "Call Zoe back", rings, true);
    let id = id(&s);
    s.prefs.reminders.insert(format!("a1|mail|{id}|{rings}"), 0);
    let jobs = send_all(&mut s, "mail.move");
    play(&mut s, jobs);
    assert_eq!(s.prefs.reminders.get(&format!("a2|mail|{id}|{rings}")), Some(&0));
    done(s);
}

/// Stopped once the copy is filed, before the session heard of it: the carnet has it all.
#[test]
fn a_restart_keeps_the_follow_up() {
    let mut s = followed("followed-restart", "Call Zoe back", 0, true);
    let id = id(&s);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 20, None, None);
    let store = s.store.clone().unwrap();
    store.update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Filed { id: "7".into() }).unwrap();
    drop(s);
    let mut s = open(store);
    s.follow_transfers();
    assert_eq!(here(&s, &id).3.as_deref(), Some("Call Zoe back"));
    done(s);
}

/// A message without a Message-ID can't be told in its new account: what its server has no place
/// for is lost, and said to be, never said to be kept here.
#[test]
fn what_cant_be_kept_for_want_of_a_message_id_is_said_to_be_lost() {
    for (graph, title, lost) in [(true, "Call Zoe back", true), (false, "Call Zoe back", true), (false, "Plans", true), (true, "Plans", false)] {
        let s = followed("followed-no-id", title, 0, graph);
        let store = s.store.clone().unwrap();
        drop(s);
        let mut inbox = store.load_folder("a1", "INBOX").unwrap();
        inbox.messages[0].message_id.clear();
        store.save_folder("a1", "INBOX", &inbox).unwrap();
        let mut s = open(store);
        let jobs = send_all(&mut s, "mail.move");
        play(&mut s, jobs);
        assert!(!said(&s).contains(&HERE_ONLY), "{graph} {title}: {:?}", said(&s));
        assert_eq!(said(&s).iter().filter(|t| **t == LOST).count(), usize::from(lost), "{graph} {title}: {:?}", said(&s));
        done(s);
    }
}
