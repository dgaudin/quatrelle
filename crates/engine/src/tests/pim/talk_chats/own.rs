// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: one's own presence in Talk. A status or a message is asked of the account of the
//! open room (else the first), of the one named, or of all of them, and only where the server has
//! the user status app; the clock decides when a message clears itself; a refusal is said once; a
//! ready-made list of an old ask is dropped; the worker is told once when the window is quiet or
//! back, and again after it restarts; and junk params are refused before anything is asked.

use quatrelle_model::pim::talk::{CLEAR_MAX_SECS, ClearAfter, MAX_PREDEFINED, Predefined, SET_TEXT, StatusChange, StatusKind, TalkOwn, TalkStatus};

use super::*;
use crate::IDLE_AWAY_SECS;

/// The account `id`'s server has the user status app, or has not.
fn status_app(s: &mut Session, id: &str, on: bool) {
    let caps = NextcloudCaps { talk: true, chat: true, user_status: on, max_length: TALK_MAX_LENGTH, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: id.into(), caps: Some(caps), error: None, token_user: None });
}

/// The started session with its server's user status app, Talk's jobs taken.
fn one(name: &str) -> Session {
    let mut s = started(name);
    status_app(&mut s, "sample", true);
    s.take_jobs();
    s
}

/// Two accounts, both with the app: `sample` and the other's id.
fn two(name: &str) -> (Session, String) {
    let mut s = started(name);
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    rooms(&mut s, &b, vec![room("b1", "Budget B", 150)]);
    status_app(&mut s, "sample", true);
    status_app(&mut s, &b, true);
    s.take_jobs();
    (s, b)
}

/// The status changes asked in `jobs`: (account, ask, change).
fn changes(jobs: Vec<talk::Job>) -> Vec<(String, u64, StatusChange)> {
    jobs.into_iter()
        .filter_map(|j| match j {
            talk::Job::SetStatus { account, ask, change } => Some((account, ask, change)),
            _ => None,
        })
        .collect()
}

fn custom(icon: &str, text: &str, clear_at: i64) -> StatusChange {
    StatusChange::Custom { icon: icon.into(), text: text.into(), clear_at }
}

#[test]
fn setting_a_status_asks_the_open_rooms_account() {
    let (mut s, b) = two("talk-own-1");
    let mut both = vec!["sample".to_string(), b.clone()];
    both.sort();
    assert_eq!(s.talk_chats.status_accounts(), both);
    // No room open: the first account.
    let r = s.run("talk.setStatus", &json!({"status": "dnd"})).unwrap();
    assert!(r.is_object(), "{r}");
    let asked = changes(talk_jobs(&mut s));
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((asked[0].0.as_str(), &asked[0].2), (both[0].as_str(), &StatusChange::Kind(StatusKind::Dnd)));
    assert_eq!(s.talk_chats.status_account().as_deref(), Some(both[0].as_str()));
    // A room of the other account open: that account.
    let other = if both[0] == "sample" { b.clone() } else { "sample".to_string() };
    let token = if other == "sample" { "r1" } else { "b1" };
    s.run("talk.open", &json!({"chat": row_id(&other, token)})).unwrap();
    talk_jobs(&mut s);
    assert_eq!(s.talk_chats.status_account().as_deref(), Some(other.as_str()));
    s.run("talk.setStatus", &json!({"status": "away"})).unwrap();
    let asked = changes(talk_jobs(&mut s));
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0].0.as_str(), &asked[0].2), (other.as_str(), &StatusChange::Kind(StatusKind::Away)));
    // An account named wins over the open room's; the four kinds a user can choose go.
    for (word, kind) in [("online", StatusKind::Online), ("away", StatusKind::Away), ("dnd", StatusKind::Dnd), ("invisible", StatusKind::Invisible)] {
        s.run("talk.setStatus", &json!({"status": word, "account": both[0]})).unwrap();
        let asked = changes(talk_jobs(&mut s));
        assert_eq!((asked[0].0.as_str(), &asked[0].2), (both[0].as_str(), &StatusChange::Kind(kind)), "{word}");
    }
    done(s);
}

#[test]
fn for_all_accounts_asks_each_and_one_refusal_is_said() {
    let (mut s, b) = two("talk-own-2");
    s.run("talk.setStatus", &json!({"status": "invisible", "all": true})).unwrap();
    let asked = changes(talk_jobs(&mut s));
    assert_eq!(asked.len(), 2, "{asked:?}");
    let mut accounts: Vec<&str> = asked.iter().map(|a| a.0.as_str()).collect();
    accounts.sort();
    let mut want = vec!["sample", b.as_str()];
    want.sort();
    assert_eq!(accounts, want);
    assert_ne!(asked[0].1, asked[1].1, "each has its own ask");
    // One refuses, the other is done: the refusal is said, once.
    s.apply(event(talk::Event::StatusSet {
        account: asked[0].0.clone(),
        ask: asked[0].1,
        error: Some("Nextcloud can't be reached right now".into()),
    }));
    s.apply(event(talk::Event::StatusSet { account: asked[1].0.clone(), ask: asked[1].1, error: None }));
    assert_eq!(s.take_talk_error().as_deref(), Some("Nextcloud can't be reached right now"));
    assert_eq!(s.take_talk_error(), None);
    // A message and its clearing go to all as well.
    s.run("talk.setStatusMessage", &json!({"message": "Away", "all": true})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s)).len(), 2);
    s.run("talk.clearStatusMessage", &json!({"all": true})).unwrap();
    let cleared = changes(talk_jobs(&mut s));
    assert!(cleared.len() == 2 && cleared.iter().all(|c| c.2 == StatusChange::ClearMessage), "{cleared:?}");
    done(s);
}

#[test]
fn the_clock_decides_when_a_message_clears() {
    let mut s = one("talk-own-3");
    let clock = s.clock;
    let ask = |s: &mut Session, p: serde_json::Value| -> Result<StatusChange, CmdError> {
        s.run("talk.setStatusMessage", &p)?;
        Ok(changes(talk_jobs(s)).remove(0).2)
    };
    for (word, at) in [
        ("never", 0),
        ("30m", NOW + 1_800),
        ("1h", NOW + 3_600),
        ("4h", NOW + 14_400),
        ("today", ClearAfter::Today.at(&clock)),
        ("week", ClearAfter::Week.at(&clock)),
    ] {
        let said = ask(&mut s, json!({"message": "In a meeting", "icon": "\u{1F4C5}", "clear": word})).unwrap();
        assert_eq!(said, custom("\u{1F4C5}", "In a meeting", at), "{word}");
    }
    assert!(ClearAfter::Today.at(&clock) > NOW && ClearAfter::Week.at(&clock) > ClearAfter::Today.at(&clock) - 1);
    // Without a word the message stays; trimmed.
    assert_eq!(ask(&mut s, json!({"message": "  Out  "})).unwrap(), custom("", "Out", 0));
    // The time is the session's clock: later in the day, later is what is sent.
    s.set_clock(NOW + 600, 0);
    assert_eq!(ask(&mut s, json!({"message": "Out", "clear": "30m"})).unwrap(), custom("", "Out", NOW + 600 + 1_800));
    // 400 days is the farthest; more is refused, and so is anything that is not a time.
    let farthest = format!("{}m", CLEAR_MAX_SECS / 60);
    assert!(ask(&mut s, json!({"message": "Out", "clear": farthest})).is_ok());
    for bad in ["576001m", "9999999999h", "0m", "-5m", "yesterday", "", "m", "1d", "30 m"] {
        assert!(ask(&mut s, json!({"message": "Out", "clear": bad})).is_err(), "{bad:?}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing asked for a refusal");
    done(s);
}

#[test]
fn a_status_needs_the_user_status_app() {
    let mut s = started("talk-own-4");
    assert!(s.talk_chats.status_accounts().is_empty() && s.talk_chats.status_account().is_none());
    for (id, p) in [
        ("talk.setStatus", json!({"status": "dnd"})),
        ("talk.setStatusMessage", json!({"message": "Out"})),
        ("talk.clearStatusMessage", json!({})),
        ("talk.predefinedStatuses", json!({})),
    ] {
        assert!(matches!(s.run(id, &p), Err(CmdError::Disabled(_))), "{id} without the app");
    }
    assert!(talk_jobs(&mut s).is_empty());
    status_app(&mut s, "sample", true);
    assert_eq!(s.talk_chats.status_accounts(), ["sample"]);
    s.run("talk.setStatus", &json!({"status": "dnd"})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s)).len(), 1);
    // The app taken away again: refused again.
    status_app(&mut s, "sample", false);
    assert!(s.run("talk.setStatus", &json!({"status": "dnd"})).is_err());
    // An account without the app is not one to name either.
    status_app(&mut s, "sample", true);
    assert!(s.run("talk.setStatus", &json!({"status": "dnd", "account": "nobody"})).is_err());
    done(s);
}

#[test]
fn idle_is_told_once_per_change_and_again_after_a_restart() {
    let (mut s, b) = two("talk-own-5");
    let idles = |s: &mut Session| -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = talk_jobs(s)
            .into_iter()
            .filter_map(|j| match j {
                talk::Job::Idle { account, away } => Some((account, away)),
                _ => None,
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(IDLE_AWAY_SECS, 300);
    for quiet in [0, 1, 299] {
        s.talk_idle(quiet);
    }
    assert!(idles(&mut s).is_empty(), "active: nothing to say");
    s.talk_idle(300);
    let mut both = vec![("sample".to_string(), true), (b.clone(), true)];
    both.sort();
    assert_eq!(idles(&mut s), both, "one for each running account");
    for quiet in [301, 4_000, u64::MAX] {
        s.talk_idle(quiet);
    }
    assert!(idles(&mut s).is_empty(), "said once");
    // A worker that restarts (the account's server changes) is told again at its start.
    s.talk_start();
    let jobs = talk_jobs(&mut s);
    let started: Vec<usize> = jobs.iter().enumerate().filter(|(_, j)| matches!(j, talk::Job::Start { .. })).map(|(i, _)| i).collect();
    assert_eq!(started.len(), 2, "{jobs:?}");
    for (account, _) in &both {
        let start = jobs.iter().position(|j| matches!(j, talk::Job::Start { account: a, .. } if a == account)).expect("its start");
        let idle = jobs.iter().position(|j| matches!(j, talk::Job::Idle { account: a, away: true } if a == account)).expect("told again");
        assert!(idle > start, "after its start: {jobs:?}");
    }
    s.talk_idle(500);
    assert!(idles(&mut s).is_empty(), "already told");
    // Back: told once, and a restart then says nothing.
    s.talk_idle(2);
    let mut back = vec![("sample".to_string(), false), (b.clone(), false)];
    back.sort();
    assert_eq!(idles(&mut s), back, "told once when back");
    s.talk_start();
    assert!(idles(&mut s).is_empty(), "active at a start: nothing");
    done(s);
}

#[test]
fn a_refusal_of_a_status_is_said_once() {
    let mut s = one("talk-own-6");
    s.run("talk.setStatus", &json!({"status": "dnd"})).unwrap();
    let (account, ask, _) = changes(talk_jobs(&mut s)).remove(0);
    // An answer for an ask nobody made, or for another account, is nothing.
    s.apply(event(talk::Event::StatusSet { account: account.clone(), ask: ask + 1000, error: Some("Nope".into()) }));
    assert_eq!(s.take_talk_error(), None);
    s.apply(event(talk::Event::StatusSet { account: "ghost".into(), ask, error: Some("Nope".into()) }));
    assert_eq!(s.take_talk_error(), None);
    // The refusal is said once, however many times it is repeated.
    let hostile = format!("Bad\n\u{202E}{}", "x".repeat(10_000));
    s.apply(event(talk::Event::StatusSet { account: account.clone(), ask, error: Some(hostile.clone()) }));
    s.apply(event(talk::Event::StatusSet { account: account.clone(), ask, error: Some(hostile) }));
    let said = s.take_talk_error().expect("said");
    assert!(said.chars().count() <= talk::MAX_NAME + 1 && !said.contains(['\n', '\u{202E}']), "{said:?}");
    assert_eq!(s.take_talk_error(), None);
    // A status that went through says nothing.
    s.run("talk.setStatus", &json!({"status": "away"})).unwrap();
    let (account, ask, _) = changes(talk_jobs(&mut s)).remove(0);
    s.apply(event(talk::Event::StatusSet { account, ask, error: None }));
    assert_eq!(s.take_talk_error(), None);
    done(s);
}

fn ready(id: &str, message: &str, clear: ClearAfter) -> Predefined {
    Predefined { id: id.into(), icon: "\u{1F4C5}".into(), message: message.into(), clear }
}

#[test]
fn a_predefined_answer_of_an_old_ask_is_dropped() {
    let mut s = one("talk-own-7");
    assert!(s.talk_chats.predefined.is_none());
    let ask_of = |s: &mut Session| -> (String, u64) {
        let r = s.run("talk.predefinedStatuses", &json!({})).unwrap();
        let ask = r["ask"].as_u64().unwrap();
        let jobs = talk_jobs(s);
        match jobs.as_slice() {
            [talk::Job::Predefined { account, ask: a }] => {
                assert_eq!(*a, ask);
                (account.clone(), ask)
            }
            other => panic!("{other:?}"),
        }
    };
    let (account, first) = ask_of(&mut s);
    let (_, second) = ask_of(&mut s);
    assert_ne!(first, second);
    let meeting = ready("meeting", "In a meeting", ClearAfter::Minutes(60));
    let answer = |ask: u64, account: &str, list: Vec<Predefined>| event(talk::Event::Predefined { account: account.into(), ask, list });
    s.apply(answer(first, &account, vec![meeting.clone()]));
    assert!(s.talk_chats.predefined.as_ref().is_none_or(|(_, _, l)| l.is_empty()), "the old ask's list is dropped");
    s.apply(answer(second, "ghost", vec![meeting.clone()]));
    assert!(s.talk_chats.predefined.as_ref().is_none_or(|(_, _, l)| l.is_empty()), "another account's is dropped");
    // The right one is kept, bounded: at most 50, only plain ids, one line each.
    let mut list: Vec<Predefined> = (0..200).map(|i| ready(&format!("m{i}"), &format!("Message {i}"), ClearAfter::Never)).collect();
    list.insert(1, ready("../x", "Bad id", ClearAfter::Never));
    list.insert(2, ready("long", &format!("a\n\u{202E}{}", "y".repeat(10_000)), ClearAfter::Today));
    list.insert(0, meeting);
    s.apply(answer(second, &account, list));
    let (ask, who, kept) = s.talk_chats.predefined.clone().expect("kept");
    assert_eq!((ask, who.as_str()), (second, account.as_str()));
    assert_eq!(kept.len(), MAX_PREDEFINED);
    assert!(
        kept.iter().all(|p| Predefined::valid_id(&p.id) && p.message.chars().count() <= 100 && !p.message.contains(['\n', '\u{202E}'])),
        "{kept:?}"
    );
    // Said twice, taken once: the list stays.
    s.apply(answer(second, &account, vec![]));
    assert_eq!(s.talk_chats.predefined.as_ref().map(|p| p.2.len()), Some(MAX_PREDEFINED), "an answer is taken once");
    done(s);
}

#[test]
fn a_ready_made_message_goes_by_its_id_and_its_own_time() {
    let mut s = one("talk-own-8");
    let r = s.run("talk.predefinedStatuses", &json!({})).unwrap();
    let ask = r["ask"].as_u64().unwrap();
    talk_jobs(&mut s);
    let list = vec![
        ready("meeting", "In a meeting", ClearAfter::Minutes(60)),
        ready("sick", "Out sick", ClearAfter::Today),
        ready("far", "Far", ClearAfter::Minutes(u32::MAX)),
    ];
    s.apply(event(talk::Event::Predefined { account: "sample".into(), ask, list }));
    // Its own clearing time unless one is given.
    s.run("talk.setStatusMessage", &json!({"predefined": "meeting"})).unwrap();
    let asked = changes(talk_jobs(&mut s));
    assert_eq!(asked[0].2, StatusChange::Predefined { id: "meeting".into(), clear_at: NOW + 3_600 });
    s.run("talk.setStatusMessage", &json!({"predefined": "meeting", "clear": "4h"})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s))[0].2, StatusChange::Predefined { id: "meeting".into(), clear_at: NOW + 14_400 });
    s.run("talk.setStatusMessage", &json!({"predefined": "sick", "clear": "never"})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s))[0].2, StatusChange::Predefined { id: "sick".into(), clear_at: 0 });
    // One the list doesn't have, or whose own time is no time, is refused.
    assert!(s.run("talk.setStatusMessage", &json!({"predefined": "nothing"})).is_err());
    assert!(s.run("talk.setStatusMessage", &json!({"predefined": "far"})).is_err());
    assert!(s.run("talk.setStatusMessage", &json!({"predefined": "far", "clear": "30m"})).is_ok());
    talk_jobs(&mut s);
    done(s);
}

#[test]
fn a_ready_made_message_is_set_on_the_account_its_list_came_from_only() {
    let (mut s, b) = two("talk-own-11");
    let r = s.run("talk.predefinedStatuses", &json!({"account": "sample"})).unwrap();
    let ask = r["ask"].as_u64().unwrap();
    talk_jobs(&mut s);
    s.apply(event(talk::Event::Predefined { account: "sample".into(), ask, list: vec![ready("meeting", "In a meeting", ClearAfter::Never)] }));
    // For all accounts, or for the other one, the list's ids mean nothing: refused, nothing sent.
    for p in [json!({"predefined": "meeting", "all": true}), json!({"predefined": "meeting", "account": b})] {
        let refused = s.run("talk.setStatusMessage", &p);
        assert!(matches!(refused, Err(CmdError::Params(_))), "{p}: {refused:?}");
    }
    assert!(changes(talk_jobs(&mut s)).is_empty(), "nothing was sent");
    // For the account the list came from, it goes; a message of one's own still goes to all.
    s.run("talk.setStatusMessage", &json!({"predefined": "meeting", "account": "sample"})).unwrap();
    let asked = changes(talk_jobs(&mut s));
    assert_eq!(asked.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["sample"]);
    s.run("talk.setStatusMessage", &json!({"message": "Out", "all": true})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s)).len(), 2);
    done(s);
}

#[test]
fn the_own_status_is_kept_bounded_and_for_a_running_account() {
    let mut s = one("talk-own-9");
    assert!(s.talk_chats.own("sample").is_none());
    let own = TalkOwn {
        status: TalkStatus {
            kind: StatusKind::Dnd,
            icon: format!("\u{1F4C5}\u{202E}{}", "x".repeat(40)),
            message: format!("{}\u{202E}\n", "m".repeat(10_000)),
            clear_at: -9,
        },
        user_defined: true,
    };
    s.apply(event(talk::Event::Own { account: "sample".into(), own: Some(own) }));
    let kept = s.talk_chats.own("sample").expect("kept");
    assert!(kept.user_defined && kept.status.kind == StatusKind::Dnd);
    assert!(kept.status.message.chars().count() <= talk::STATUS_TEXT && !kept.status.message.contains(['\n', '\u{202E}']));
    assert!(kept.status.icon.chars().count() <= talk::STATUS_ICON && kept.status.clear_at == 0);
    s.apply(event(talk::Event::Own { account: "ghost".into(), own: Some(TalkOwn::default()) }));
    assert!(s.talk_chats.own("ghost").is_none());
    // None: no status known (the app is missing, or none was ever set).
    s.apply(event(talk::Event::Own { account: "sample".into(), own: None }));
    assert!(s.talk_chats.own("sample").is_none());
    done(s);
}

#[test]
fn talk_status_commands_refuse_junk_params() {
    let (mut s, b) = two("talk-own-10");
    let long = "m".repeat(SET_TEXT + 1);
    let ok = "m".repeat(SET_TEXT);
    let bad = [
        ("talk.setStatus", json!({"status": "busy"})),
        ("talk.setStatus", json!({"status": "offline"})),
        ("talk.setStatus", json!({"status": "Online"})),
        ("talk.setStatus", json!({"status": 5})),
        ("talk.setStatus", json!({})),
        ("talk.setStatus", json!({"status": "dnd", "account": "nobody"})),
        ("talk.setStatus", json!({"status": "dnd", "account": 5})),
        ("talk.setStatus", json!({"status": "dnd", "all": "yes"})),
        ("talk.setStatusMessage", json!({})),
        ("talk.setStatusMessage", json!({"message": ""})),
        ("talk.setStatusMessage", json!({"message": "   "})),
        ("talk.setStatusMessage", json!({"message": long})),
        ("talk.setStatusMessage", json!({"message": "a\nb"})),
        ("talk.setStatusMessage", json!({"message": "a\u{202E}b"})),
        ("talk.setStatusMessage", json!({"message": "a\u{200B}b"})),
        ("talk.setStatusMessage", json!({"message": "hi", "icon": "a\u{7}"})),
        ("talk.setStatusMessage", json!({"message": "hi", "icon": "123456789"})),
        ("talk.setStatusMessage", json!({"message": "hi", "icon": "a b"})),
        ("talk.setStatusMessage", json!({"message": "hi", "icon": 5})),
        ("talk.setStatusMessage", json!({"message": 5})),
        ("talk.setStatusMessage", json!({"message": "hi", "clear": "yesterday"})),
        ("talk.setStatusMessage", json!({"message": "hi", "clear": 30})),
        ("talk.setStatusMessage", json!({"message": "hi", "account": "nobody"})),
        ("talk.setStatusMessage", json!({"predefined": "never-listed"})),
        ("talk.setStatusMessage", json!({"predefined": "../x"})),
        ("talk.setStatusMessage", json!({"predefined": 5})),
        ("talk.clearStatusMessage", json!({"account": "nobody"})),
        ("talk.predefinedStatuses", json!({"account": "nobody"})),
    ];
    for (id, p) in &bad {
        assert!(s.run(id, p).is_err(), "{id} {p}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing was asked for junk");
    // The longest that fits goes, with an icon of eight characters.
    s.run("talk.setStatusMessage", &json!({"message": ok, "icon": "12345678", "account": b})).unwrap();
    assert_eq!(changes(talk_jobs(&mut s)).len(), 1);
    // Junk of any shape is an error, never a panic.
    for p in [
        json!(null),
        json!([]),
        json!("x"),
        json!({"status": ["dnd"], "all": [], "account": {}}),
        json!({"message": [], "predefined": {}, "clear": null}),
    ] {
        for id in ["talk.setStatus", "talk.setStatusMessage", "talk.clearStatusMessage", "talk.predefinedStatuses"] {
            let _ = s.run(id, &p);
        }
    }
    talk_jobs(&mut s);
    done(s);
}
