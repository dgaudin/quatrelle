// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the user's own status: read and told, changed (a kind, a message, none), and kept
//! up by the heartbeat, which says "online" while the user is there and "away" when they are not
//! and never touches a status they chose. The fake Nextcloud serves it; the clock is a number the
//! test moves, so nothing sleeps.

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{ClearAfter, Event, Job, MAX_PREDEFINED, STATUS_ICON, STATUS_TEXT, StatusChange, StatusKind, TalkOwn, TalkStatus};
use serde_json::json;

use super::super::worker_tests::{ACCOUNT, Harness, harness};
use super::own::beat_for;
use super::*;
use crate::fake_nextcloud::{APP_PASSWORD, Call, LOGIN, Server};

const PATH: &str = "/ocs/v2.php/apps/user_status/api/v1/";

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret(APP_PASSWORD.into()))
}

/// What an OCS answer with this `data` looks like on the wire.
fn wire(data: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": data}}).to_string().into_bytes()
}

fn status_calls(server: &Server) -> Vec<Call> {
    server.calls().into_iter().filter(|c| c.target.starts_with(PATH)).collect()
}

/// The calls to the app that are not reads.
fn writes(server: &Server) -> Vec<Call> {
    status_calls(server).into_iter().filter(|c| c.method != "GET").collect()
}

fn owns(events: &[Event]) -> Vec<Option<TalkOwn>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Own { own, .. } => Some(own.clone()),
            _ => None,
        })
        .collect()
}

fn set(h: &mut Harness, ask: u64, change: StatusChange) -> Option<String> {
    h.job(Job::SetStatus { account: ACCOUNT.into(), ask, change });
    let events = h.take();
    let Some(Event::StatusSet { ask: got, error, .. }) = events.iter().find(|e| matches!(e, Event::StatusSet { .. })) else { panic!("{events:?}") };
    assert_eq!(*got, ask);
    error.clone()
}

fn idle(h: &mut Harness, away: bool) {
    h.job(Job::Idle { account: ACCOUNT.into(), away });
}

fn meeting() -> Value {
    json!({"id": "meeting", "icon": "📅", "message": "In a meeting", "clearAt": {"type": "period", "time": 3600}})
}

#[test]
fn own_status_is_read_at_start_and_told_once() {
    let mut h = harness(vec![]);
    h.settle();
    let events = h.take();
    let own = TalkOwn { status: TalkStatus { kind: StatusKind::Online, ..TalkStatus::default() }, user_defined: false };
    assert_eq!(owns(&events), [Some(own)], "{events:?}");
    // Read again every five minutes, and told only when it changed.
    h.pass_time(700);
    h.settle();
    assert!(owns(&h.take()).is_empty());
    h.server().set_user_status(LOGIN, "dnd", "📅", "In a meeting", 0);
    h.pass_time(301);
    let events = h.take();
    let told = owns(&events);
    assert_eq!(told.len(), 1, "{events:?}");
    let Some(Some(own)) = told.first() else { panic!("{events:?}") };
    assert_eq!((own.status.kind, own.status.message.as_str(), own.user_defined), (StatusKind::Dnd, "In a meeting", true));
    // `Own` reads it now.
    h.server().set_user_status(LOGIN, "away", "", "", 0);
    h.job(Job::Own { account: ACCOUNT.into() });
    h.settle();
    assert!(matches!(owns(&h.take()).as_slice(), [Some(o)] if o.status.kind == StatusKind::Away));
}

#[test]
fn setting_a_status_goes_out_and_is_read_back() {
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    assert_eq!(set(&mut h, 7, StatusChange::Kind(StatusKind::Dnd)), None);
    h.settle();
    let events = h.take();
    assert!(matches!(owns(&events).as_slice(), [Some(o)] if o.status.kind == StatusKind::Dnd && o.user_defined), "{events:?}");
    let sent = writes(h.server());
    let put = sent.iter().find(|c| c.route() == format!("PUT {PATH}user_status/status")).expect("the kind was sent");
    assert_eq!(put.form, [("statusType".to_string(), "dnd".to_string())]);
    assert_eq!(h.server().own_status().status, "dnd");
    // A kind the user can't choose is refused here, nothing sent.
    let before = writes(h.server()).len();
    for kind in [StatusKind::Busy, StatusKind::Offline] {
        assert!(set(&mut h, 8, StatusChange::Kind(kind)).is_some(), "{kind:?}");
    }
    assert_eq!(writes(h.server()).len(), before);
    // A server that refuses is told as it said it, and the status is left as it was.
    h.server().data.lock().unwrap().next.push_back((400, r#"{"ocs":{"meta":{"message":"Nope"},"data":{}}}"#.into()));
    let why = set(&mut h, 9, StatusChange::Kind(StatusKind::Away));
    assert!(why.is_some_and(|w| w.contains("Nope")));
    assert_eq!(h.server().own_status().status, "dnd");
}

#[test]
fn a_message_goes_out_predefined_and_custom_with_its_clear_at() {
    let mut h = harness(vec![]);
    h.server().data.lock().unwrap().statuses.predefined = vec![meeting()];
    h.settle();
    h.take();
    let clear = 1_793_003_600;
    assert_eq!(set(&mut h, 1, StatusChange::Predefined { id: "meeting".into(), clear_at: clear }), None);
    h.settle();
    let own = h.server().own_status();
    assert_eq!((own.icon.as_str(), own.message.as_str(), own.clear_at), ("📅", "In a meeting", clear));
    let sent = writes(h.server());
    let put = sent.last().unwrap();
    assert_eq!(put.route(), format!("PUT {PATH}user_status/message/predefined"));
    assert_eq!(put.form, [("messageId".to_string(), "meeting".to_string()), ("clearAt".to_string(), clear.to_string())]);
    // The status told is read back, with its message.
    let events = h.take();
    assert!(matches!(owns(&events).as_slice(), [Some(o)] if o.status.message == "In a meeting" && o.status.clear_at == clear), "{events:?}");
    // A message of one's own: the clear time left out when it never clears, and the icon when none.
    assert_eq!(set(&mut h, 2, StatusChange::Custom { icon: "🌴".into(), text: "On holiday".into(), clear_at: 0 }), None);
    let put = writes(h.server()).pop().unwrap();
    assert_eq!(put.route(), format!("PUT {PATH}user_status/message/custom"));
    assert_eq!(put.form, [("statusIcon".to_string(), "🌴".to_string()), ("message".to_string(), "On holiday".to_string())]);
    assert_eq!(set(&mut h, 3, StatusChange::Custom { icon: String::new(), text: "Back soon".into(), clear_at: clear }), None);
    let put = writes(h.server()).pop().unwrap();
    assert_eq!(put.form, [("message".to_string(), "Back soon".to_string()), ("clearAt".to_string(), clear.to_string())]);
    // What can't be sent is refused here: nothing goes out.
    let before = writes(h.server()).len();
    let long = "x".repeat(81);
    for change in [
        StatusChange::Custom { icon: String::new(), text: long, clear_at: 0 },
        StatusChange::Custom { icon: String::new(), text: "two\nlines".into(), clear_at: 0 },
        StatusChange::Custom { icon: String::new(), text: "  ".into(), clear_at: 0 },
        StatusChange::Custom { icon: "123456789".into(), text: "ok".into(), clear_at: 0 },
        StatusChange::Custom { icon: String::new(), text: "ok".into(), clear_at: -1 },
        StatusChange::Predefined { id: "../x".into(), clear_at: 0 },
        StatusChange::Predefined { id: String::new(), clear_at: 0 },
    ] {
        assert!(set(&mut h, 4, change.clone()).is_some(), "{change:?}");
    }
    assert_eq!(writes(h.server()).len(), before);
    // Eighty characters is the most.
    assert_eq!(set(&mut h, 5, StatusChange::Custom { icon: String::new(), text: "y".repeat(80), clear_at: 0 }), None);
}

#[test]
fn clearing_the_message_deletes_it() {
    let mut h = harness(vec![]);
    h.settle();
    set(&mut h, 1, StatusChange::Custom { icon: "🌴".into(), text: "On holiday".into(), clear_at: 0 });
    h.settle();
    h.take();
    assert_eq!(set(&mut h, 2, StatusChange::ClearMessage), None);
    h.settle();
    let put = writes(h.server()).pop().unwrap();
    assert_eq!(put.route(), format!("DELETE {PATH}user_status/message"));
    assert!(h.server().own_status().message.is_empty());
    let events = h.take();
    assert!(matches!(owns(&events).as_slice(), [Some(o)] if o.status.message.is_empty()), "{events:?}");
}

#[test]
fn offline_a_change_says_nextcloud_cant_be_reached() {
    let mut h = harness(vec![]);
    h.settle();
    h.w.set_offline(true);
    h.take();
    let before = h.calls();
    assert_eq!(set(&mut h, 1, StatusChange::Kind(StatusKind::Dnd)).as_deref(), Some("Nextcloud can't be reached right now"));
    h.job(Job::Predefined { account: ACCOUNT.into(), ask: 2 });
    assert!(matches!(h.take().as_slice(), [Event::Predefined { ask: 2, list, .. }] if list.is_empty()));
    assert_eq!(h.calls(), before);
}

#[test]
fn predefined_statuses_are_read_bounded() {
    let mut h = harness(vec![]);
    {
        let mut data = h.server().data.lock().unwrap();
        let many = (0..80).map(|i| json!({"id": format!("s{i}"), "icon": "📅", "message": format!("Status {i}"), "clearAt": null}));
        data.statuses.predefined = many.collect();
        data.statuses.predefined.insert(0, json!({"id": "../x", "icon": "x", "message": "Never", "clearAt": null}));
        data.statuses.predefined.insert(
            1,
            json!({"id": "long", "icon": "123456789012", "message": format!("A\n\u{202e}B{}", "z".repeat(5_000)), "clearAt": {"type": "end-of", "time": "day"}}),
        );
        data.statuses.predefined.insert(2, json!({"id": "a b", "icon": "x", "message": "Space", "clearAt": null}));
        data.statuses.predefined.insert(3, json!({"id": "x".repeat(65), "icon": "x", "message": "Too long an id", "clearAt": null}));
    }
    h.job(Job::Predefined { account: ACCOUNT.into(), ask: 3 });
    let events = h.take();
    let Some(Event::Predefined { ask: 3, list, .. }) = events.iter().find(|e| matches!(e, Event::Predefined { .. })) else { panic!("{events:?}") };
    assert_eq!(list.len(), MAX_PREDEFINED);
    assert!(list.iter().all(|p| p.id != "../x" && p.id != "a b" && p.id.len() <= 64));
    let long = list.iter().find(|p| p.id == "long").expect("kept");
    assert!(long.message.chars().count() <= STATUS_TEXT && !long.message.contains(['\n', '\u{202e}']), "{:?}", long.message);
    assert!(long.icon.chars().count() <= STATUS_ICON);
    assert_eq!(long.clear, ClearAfter::Today);
}

#[test]
fn predefined_clear_times_are_read_as_they_are_written() {
    let body = wire(json!([
        {"id": "a", "icon": "", "message": "A", "clearAt": null},
        {"id": "b", "icon": "", "message": "B", "clearAt": {"type": "period", "time": 3600}},
        {"id": "c", "icon": "", "message": "C", "clearAt": {"type": "end-of", "time": "day"}},
        {"id": "d", "icon": "", "message": "D", "clearAt": {"type": "end-of", "time": "week"}},
        {"id": "e", "icon": "", "message": "E", "clearAt": {"type": "end-of", "time": "month"}},
        {"id": "f", "icon": "", "message": "F", "clearAt": {"type": "period", "time": -5}},
        {"id": "g", "icon": "", "message": "G", "clearAt": {"type": "period", "time": 1e30}},
        {"id": "h", "icon": "", "message": "H", "clearAt": {"type": "period", "time": 30}},
        {"id": "i", "icon": "", "message": "I", "clearAt": "tomorrow"},
        {"id": "j", "icon": "", "message": "", "clearAt": null},
        {"id": 5, "icon": "", "message": "K", "clearAt": null},
    ]));
    let list: Vec<(String, ClearAfter)> = predefined_of(&body).unwrap().into_iter().map(|p| (p.id, p.clear)).collect();
    let never = ClearAfter::Never;
    let expected = [
        ("a", never),
        ("b", ClearAfter::Minutes(60)),
        ("c", ClearAfter::Today),
        ("d", ClearAfter::Week),
        ("e", never),
        ("f", never),
        ("g", never),
        ("h", never),
        ("i", never),
    ];
    assert_eq!(list, expected.map(|(id, c)| (id.to_string(), c)));
    // Not a list, not JSON: nothing, or an error.
    assert!(predefined_of(&wire(json!({"a": 1}))).unwrap().is_empty());
    assert!(predefined_of(b"nonsense").is_err());
    // A period past the farthest is kept to it.
    let far = predefined_of(&wire(json!([{"id": "z", "message": "Z", "clearAt": {"type": "period", "time": 999_999_999_999_i64}}]))).unwrap();
    assert_eq!(far[0].clear, ClearAfter::Minutes(u32::try_from(quatrelle_model::pim::talk::CLEAR_MAX_SECS / 60).unwrap()));
}

#[test]
fn the_own_status_is_bounded_and_an_unknown_one_is_none() {
    let long = "m".repeat(10_000);
    let body = wire(
        json!({"status": "dnd", "statusIsUserDefined": true, "icon": "1234567890123456", "message": format!("a\n\u{202e}b{long}"), "clearAt": -5}),
    );
    let own = own_of(&body).unwrap().expect("a status");
    assert_eq!(own.status.kind, StatusKind::Dnd);
    assert!(own.user_defined);
    assert!(own.status.message.chars().count() <= STATUS_TEXT && !own.status.message.contains(['\n', '\u{202e}']));
    assert!(own.status.icon.chars().count() <= STATUS_ICON);
    assert_eq!(own.status.clear_at, 0);
    for data in [json!({"status": "weird"}), json!({"status": null}), json!({"status": 3}), json!({}), json!([]), json!("x"), json!(null)] {
        assert_eq!(own_of(&wire(data.clone())).unwrap(), None, "{data}");
    }
    // A clear time far away is kept within the calendar.
    let far = own_of(&wire(json!({"status": "online", "clearAt": 1e30}))).unwrap().unwrap();
    assert!((0..=253_402_300_799).contains(&far.status.clear_at));
    assert!(own_of(b"{").is_err());
}

#[test]
fn the_requests_name_nothing_but_the_status() {
    let server = crate::fake_nextcloud::serve(crate::fake_nextcloud::Data::default());
    let n = signed_in(&server);
    server.data.lock().unwrap().statuses.predefined = vec![meeting()];
    assert!(n.talk_own_status().unwrap().is_some());
    assert_eq!(n.talk_predefined().unwrap().len(), 1);
    n.talk_set_kind(StatusKind::Invisible).unwrap();
    n.talk_set_predefined("meeting", 0).unwrap();
    n.talk_clear_message().unwrap();
    n.talk_heartbeat(true).unwrap();
    let routes: Vec<String> = status_calls(&server).iter().map(Call::route).collect();
    let all = [
        "GET user_status",
        "GET predefined_statuses",
        "PUT user_status/status",
        "PUT user_status/message/predefined",
        "DELETE user_status/message",
        "PUT heartbeat",
    ];
    let want: Vec<String> = all.iter().map(|r| r.replacen(' ', &format!(" {PATH}"), 1)).collect();
    assert_eq!(routes, want);
    // The heartbeat says its word and nothing else; a predefined message without a time has no time.
    let calls = status_calls(&server);
    assert_eq!(calls[5].form, [("status".to_string(), "away".to_string())]);
    assert_eq!(calls[3].form, [("messageId".to_string(), "meeting".to_string())]);
    // The app absent: no status, no list, nothing made up.
    server.set_user_status_app(false);
    assert_eq!(n.talk_own_status().unwrap(), None);
    assert!(n.talk_heartbeat(false).is_err());
}

#[test]
fn the_heartbeat_says_online_while_active_every_five_minutes() {
    let mut h = harness(vec![]);
    h.settle();
    assert_eq!(h.server().heartbeats(), ["online"]);
    h.pass_time(240);
    assert_eq!(h.server().heartbeats(), ["online"], "not before five minutes");
    h.pass_time(61);
    assert_eq!(h.server().heartbeats(), ["online", "online"]);
    // Its own request says one word.
    let beat = writes(h.server()).into_iter().find(|c| c.method == "PUT" && c.target.contains("heartbeat")).unwrap();
    assert_eq!(beat.form, [("status".to_string(), "online".to_string())]);
    // The status is read before each beat and after it.
    let reads = status_calls(h.server()).iter().filter(|c| c.method == "GET" && c.route().ends_with("/v1/user_status")).count();
    assert!(reads >= 4, "{reads}");
}

#[test]
fn idle_says_away_once_then_online_when_back() {
    let mut h = harness(vec![]);
    h.settle();
    assert_eq!(h.server().heartbeats(), ["online"]);
    idle(&mut h, true);
    h.settle();
    assert_eq!(h.server().heartbeats(), ["online", "away"]);
    // Turn after turn, nothing more: one is sent for each five minutes.
    for _ in 0..10 {
        h.w.work();
    }
    h.pass_time(120);
    assert_eq!(h.server().heartbeats(), ["online", "away"]);
    assert_eq!(h.server().own_status().status, "away");
    h.pass_time(200);
    assert_eq!(h.server().heartbeats(), ["online", "away", "away"], "kept away, as the server forgets a status nobody keeps up");
    // Saying "away" again isn't news, and neither is a second "idle".
    idle(&mut h, true);
    h.settle();
    assert_eq!(h.server().heartbeats().len(), 3);
    // Back: online at once.
    idle(&mut h, false);
    h.settle();
    assert_eq!(h.server().heartbeats(), ["online", "away", "away", "online"]);
    assert_eq!(h.server().own_status().status, "online");
}

#[test]
fn a_chosen_status_is_never_undone_by_the_heartbeat() {
    for chosen in ["dnd", "invisible", "away"] {
        let mut h = harness(vec![]);
        h.server().set_user_status(LOGIN, chosen, "", "", 0);
        h.settle();
        idle(&mut h, true);
        h.settle();
        h.pass_time(900);
        idle(&mut h, false);
        h.settle();
        h.pass_time(900);
        assert!(h.server().heartbeats().is_empty(), "{chosen}: {:?}", h.server().heartbeats());
        assert_eq!(h.server().own_status().status, chosen);
        assert!(writes(h.server()).is_empty(), "{chosen}: {:?}", writes(h.server()));
    }
}

#[test]
fn a_chosen_online_is_never_made_away_and_says_nothing_while_idle() {
    let mut h = harness(vec![]);
    h.server().set_user_status(LOGIN, "online", "", "", 0);
    h.settle();
    // At the machine: online goes out, as it always did.
    h.pass_time(700);
    let beats = h.server().heartbeats();
    assert!(!beats.is_empty() && beats.iter().all(|b| b == "online"), "{beats:?}");
    // Idle: nothing goes out for as long as it lasts (the server keeps the status that was chosen).
    idle(&mut h, true);
    h.settle();
    let before = h.server().heartbeats().len();
    for _ in 0..4 {
        h.pass_time(400);
    }
    assert_eq!(h.server().heartbeats().len(), before, "{:?}", h.server().heartbeats());
    assert_eq!(h.server().own_status().status, "online");
    // Back: online at once.
    idle(&mut h, false);
    h.settle();
    assert_eq!(h.server().heartbeats().len(), before + 1);
}

#[test]
fn a_status_the_server_does_not_call_chosen_is_taken_as_chosen() {
    // A server that leaves the flag out (or null) can't be trusted to say it was not chosen.
    for data in [json!({"status": "dnd"}), json!({"status": "dnd", "statusIsUserDefined": null})] {
        let own = own_of(&wire(data)).unwrap().unwrap();
        assert!(own.user_defined);
        assert_eq!(beat_for(&own, false), None);
        assert_eq!(beat_for(&own, true), None);
    }
    // One that says it was not is not.
    let own = own_of(&wire(json!({"status": "online", "statusIsUserDefined": false}))).unwrap().unwrap();
    assert!(!own.user_defined);
    // Through the worker: a Do not disturb without the flag is never undone.
    let mut h = harness(vec![]);
    h.server().set_user_status(LOGIN, "dnd", "", "", 0);
    h.server().data.lock().unwrap().statuses.omit_user_defined = true;
    h.settle();
    h.pass_time(900);
    assert!(h.server().heartbeats().is_empty(), "{:?}", h.server().heartbeats());
}

#[test]
fn the_small_answers_are_read_for_at_most_64_kb() {
    let big = "x".repeat(100_000);
    let server = crate::fake_nextcloud::serve(crate::fake_nextcloud::Data::default());
    let n = signed_in(&server);
    for what in 0..3 {
        let body = String::from_utf8(wire(json!({"status": "online", "message": big, "id": "a"}))).unwrap_or_default();
        server.data.lock().unwrap().next.push_back((200, body));
        match what {
            0 => assert!(n.talk_own_status().is_err()),
            1 => assert!(n.talk_predefined().is_err()),
            _ => assert!(n.talk_heartbeat(false).is_err()),
        }
    }
    // What fits is read as before.
    server.data.lock().unwrap().statuses.predefined = vec![meeting()];
    assert_eq!(n.talk_predefined().unwrap().len(), 1);
}

#[test]
fn nothing_is_sent_until_the_own_status_is_known() {
    let mut h = harness(vec![]);
    h.server().data.lock().unwrap().statuses.own_fails = Some(500);
    h.settle();
    idle(&mut h, true);
    h.pass_time(900);
    assert!(h.server().heartbeats().is_empty());
    assert!(owns(&h.take()).is_empty());
    // A status the worker can't make sense of is no more known.
    h.server().data.lock().unwrap().statuses.own_fails = None;
    h.server().set_user_status(LOGIN, "weird", "", "", 0);
    h.pass_time(900);
    assert!(h.server().heartbeats().is_empty());
    // Once it is known the beat goes: away, as the user is.
    h.server().set_user_status_app(true);
    h.server().data.lock().unwrap().statuses.users.clear();
    h.pass_time(4_000);
    let beats = h.server().heartbeats();
    assert!(!beats.is_empty() && beats.iter().all(|b| b == "away"), "{beats:?}");
    assert!(matches!(owns(&h.take()).last(), Some(Some(_))));
}

#[test]
fn no_user_status_app_is_asked_once_an_hour() {
    let mut h = harness(vec![]);
    h.server().set_user_status_app(false);
    h.settle();
    let events = h.take();
    assert_eq!(owns(&events), [None], "{events:?}");
    let reads = |h: &Harness| status_calls(h.server()).len();
    assert_eq!(reads(&h), 1);
    // Nothing more for an hour, and no error in the status of the connection.
    h.pass_time(3_500);
    h.settle();
    assert_eq!(reads(&h), 1);
    assert!(h.take().iter().all(|e| !matches!(e, Event::Status { status: quatrelle_model::pim::teams::Status::Failed { .. }, .. })));
    h.pass_time(200);
    assert_eq!(reads(&h), 2);
    // Said once: the second look didn't tell it again.
    assert!(owns(&h.take()).is_empty());
    assert!(h.server().heartbeats().is_empty());
    // The app comes: it is read, told, and the beat starts.
    h.server().set_user_status_app(true);
    h.pass_time(3_700);
    assert!(matches!(owns(&h.take()).as_slice(), [Some(_)]));
    assert!(!h.server().heartbeats().is_empty());
}

#[test]
fn after_sleep_the_heartbeat_resumes() {
    let mut h = harness(vec![]);
    h.settle();
    assert_eq!(h.server().heartbeats(), ["online"]);
    // The computer slept for three hours: the wall clock went on, the loop's own clock did not.
    h.clock.sleep(3 * 3_600);
    h.w.work();
    assert_eq!(h.server().heartbeats(), ["online", "online"]);
    // And no more than one beat for it.
    h.w.work();
    h.w.work();
    assert_eq!(h.server().heartbeats().len(), 2);
    // Idle through a long sleep: one "away", not one for each turn.
    idle(&mut h, true);
    h.settle();
    h.clock.sleep(5 * 3_600);
    for _ in 0..5 {
        h.w.work();
    }
    let aways = h.server().heartbeats().iter().filter(|b| *b == "away").count();
    assert_eq!(aways, 2, "{:?}", h.server().heartbeats());
}

#[test]
fn a_busy_server_slows_the_status_alone() {
    let mut h = harness(vec![super::super::worker_tests::room("abc123", 1..=2)]);
    h.server().data.lock().unwrap().statuses.busy = 1;
    h.settle();
    let events = h.take();
    // The rest of the worker went on: the rooms were listed, nothing waits.
    assert!(events.iter().any(|e| matches!(e, Event::Rooms { full: true, .. })), "{events:?}");
    assert!(!h.w.blocked());
    assert!(owns(&events).is_empty());
    assert_eq!(status_calls(h.server()).len(), 1);
    // The status waits 30 seconds, not the whole worker: the list is read again in 30.
    h.advance(20);
    h.w.work();
    assert_eq!(status_calls(h.server()).len(), 1);
    h.advance(11);
    h.settle();
    assert!(matches!(owns(&h.take()).as_slice(), [Some(_)]));
    assert_eq!(h.server().heartbeats(), ["online"]);
}

#[test]
fn background_reads_never_set_the_status() {
    let mut h = harness(vec![super::super::worker_tests::room("abc123", 1..=3), super::super::worker_tests::room("def456", 1..=2)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.advance(31);
    h.settle();
    h.pass_time(400);
    h.open("abc123", false);
    h.settle();
    let reads: Vec<Call> = h
        .server()
        .calls()
        .into_iter()
        .filter(|c| c.method == "GET" && (c.target.contains("/api/v1/chat/") || c.target.contains("/api/v4/room?")))
        .collect();
    assert!(reads.len() >= 3, "{reads:?}");
    for c in &reads {
        assert!(c.target.contains("noStatusUpdate=1"), "{}", c.target);
    }
}

#[test]
fn beat_for_follows_the_rule() {
    let own = |kind, user_defined| TalkOwn { status: TalkStatus { kind, ..TalkStatus::default() }, user_defined };
    let table = [
        // Not chosen: what the user is doing.
        (own(StatusKind::Online, false), false, Some(false)),
        (own(StatusKind::Online, false), true, Some(true)),
        (own(StatusKind::Away, false), false, Some(false)),
        (own(StatusKind::Away, false), true, Some(true)),
        (own(StatusKind::Offline, false), true, Some(true)),
        (own(StatusKind::Busy, false), false, Some(false)),
        // Chosen "online": online while there, never away, nothing while idle.
        (own(StatusKind::Online, true), false, Some(false)),
        (own(StatusKind::Online, true), true, None),
        // Chosen anything else: nothing.
        (own(StatusKind::Dnd, true), false, None),
        (own(StatusKind::Dnd, true), true, None),
        (own(StatusKind::Invisible, true), false, None),
        (own(StatusKind::Invisible, true), true, None),
        (own(StatusKind::Away, true), false, None),
        (own(StatusKind::Away, true), true, None),
        (own(StatusKind::Busy, true), true, None),
    ];
    for (own, away, want) in table {
        assert_eq!(beat_for(&own, away), want, "{own:?} away={away}");
    }
}

#[test]
fn a_predefined_list_the_server_wont_give_is_empty() {
    let mut h = harness(vec![]);
    h.settle();
    h.server().set_user_status_app(false);
    h.job(Job::Predefined { account: ACCOUNT.into(), ask: 6 });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Predefined { ask: 6, list, .. } if list.is_empty())), "{events:?}");
}

#[test]
fn an_account_without_a_status_is_not_an_absent_app() {
    // The app is installed (the capabilities say so) but the account never had a status: the
    // server answers 404. That is "no status yet", not "no app": nothing waits an hour, and the
    // heartbeat goes at once, which makes the status.
    let mut h = harness(vec![]);
    h.server().data.lock().unwrap().statuses.no_status_yet = true;
    idle(&mut h, true);
    h.settle();
    let events = h.take();
    assert_eq!(owns(&events).first(), Some(&None), "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Status { status: quatrelle_model::pim::teams::Status::Failed { .. }, .. })), "{events:?}");
    assert_eq!(h.server().heartbeats(), ["away"]);
    // Read back, it is a status like any other, told; and the beat goes on every five minutes.
    assert!(matches!(owns(&events).last(), Some(Some(o)) if o.status.kind == StatusKind::Away && !o.user_defined), "{events:?}");
    idle(&mut h, false);
    h.settle();
    h.pass_time(301);
    assert_eq!(h.server().heartbeats(), ["away", "online", "online"]);
}

#[test]
fn when_the_capabilities_cant_be_known_a_missing_status_waits_an_hour() {
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    let before = h.server().heartbeats().len();
    {
        // The status is a 404, and so is what says whether the app is there.
        let mut data = h.server().data.lock().unwrap();
        data.next.push_back((404, r#"{"ocs":{"meta":{"statuscode":404},"data":{}}}"#.into()));
        data.next.push_back((500, String::new()));
    }
    h.job(Job::Own { account: ACCOUNT.into() });
    h.w.work();
    assert_eq!(owns(&h.take()), [None]);
    h.pass_time(3_000);
    assert_eq!(h.server().heartbeats().len(), before, "nothing is sent while the app isn't known to be there");
}
