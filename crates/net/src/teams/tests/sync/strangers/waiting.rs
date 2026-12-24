// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: what waits to go to a conversation someone outside comes in to meanwhile, the user having neither written
//! in it nor accepted anyone: nothing of it goes, whether Quatrelle worked offline, started again or was only not
//! told yet. Where the user wrote already, or accepted, it goes as before.

use super::super::super::outbox::restart_as;
use super::super::super::worker::settings;
use super::*;

/// A group a colleague began.
const TEAM: &str = "19:team@thread.v2";
/// Zoe's message in it.
const HERS: i64 = NOW + MINUTE;

/// The user in a group Zoe, a colleague, began with them and Yan, another, and wrote in.
fn begun_by_a_colleague() -> Run {
    let mut r = run_as(with_clients(), HOME, |_| {});
    r.fake(|t| {
        let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap();
        let yan = FakeUser::new("00000000-0000-4000-8000-0000000000e3", "Yan Exemple");
        t.directory.push(yan.clone());
        let made = Some(rfc3339(HERS));
        let mut c = FakeChat { made: made.clone(), updated: made, ..FakeChat::new(TEAM, "group", Some("Plan"), vec![t.me.clone(), zoe, yan]) };
        c.messages.push(FakeMessage::new("1", Some(ZOE_ID), &rfc3339(HERS), "<p>The plan</p>"));
        t.chats.push(c);
        t.clock = Some(NOW + 2 * MINUTE);
    });
    r.turns(Duration::from_secs(20));
    assert!(!r.row(TEAM).stranger && r.record(TEAM).vetted == Some(false), "{:?}", r.record(TEAM));
    r
}

/// What the user does there: a message, a reaction to Zoe's, and an edit of one they sent from elsewhere.
fn writes_there(r: &mut Run) {
    let ops = [
        model::Op::Send { chat: TEAM.into(), local: "1-1".into(), body: quatrelle_mime::teams_text("Between us"), mentions: vec![], parts: vec![] },
        model::Op::React { chat: TEAM.into(), local: "1-2".into(), message: "1".into(), created: HERS, emoji: "👍".into(), on: true },
        model::Op::Edit {
            chat: TEAM.into(),
            local: "1-3".into(),
            message: "0".into(),
            created: 1,
            body: quatrelle_mime::teams_text("Between us too"),
            mentions: vec![],
        },
    ];
    ops.into_iter().for_each(|op| r.w.job(Job::Op { op }));
}

/// Someone of another organisation is put in the group.
fn someone_comes_in(r: &Run) {
    r.fake(|t| {
        let desk = t.outside.people.iter().find(|o| o.user.id == DESK_ID).unwrap().user.clone();
        let c = t.chat_mut(TEAM).unwrap();
        c.members.push(desk);
        c.updated = Some(rfc3339(NOW + 3 * MINUTE));
        t.clock = Some(NOW + 4 * MINUTE);
    });
}

/// What Teams was asked to write in the group, whatever its answer.
fn written(r: &Run) -> Vec<String> {
    r.fake(|t| t.writes.iter().filter(|(_, chat, ..)| chat == TEAM).map(|(what, ..)| what.clone()).collect())
}

fn kept(r: &Run) -> Vec<(String, OutState)> {
    r.ops().iter().map(|o| (o.local.clone(), o.outgoing().state)).collect()
}

/// Nothing goes to someone outside who came in while it waited: working offline, stopped and started again, or online
/// and not told of them yet. The message and the edit are kept, and say why; the reaction is let go. Once they are
/// accepted, what the user sends again goes.
#[test]
fn nothing_goes_to_someone_who_came_in_while_it_waited() {
    let why = || OutState::NotSent { reason: Unsent::NotAccepted, code: None };
    for how in ["offline", "restarted", "online"] {
        let mut r = begun_by_a_colleague();
        if how != "online" {
            r.w.work_offline(true);
            writes_there(&mut r);
        }
        someone_comes_in(&r);
        match how {
            "offline" => r.w.work_offline(false),
            "restarted" => {
                let who = model::TeamsSettings { object_id: ME_ID.into(), tenant_id: HOME.into(), ..settings(ME_ID) };
                r = restart_as(r, who, false).0;
            }
            _ => writes_there(&mut r),
        }
        r.turns(Duration::from_secs(40));
        assert_eq!(written(&r), Vec::<String>::new(), "{how}");
        assert!(r.row(TEAM).stranger, "{how}: {:?}", r.row(TEAM));
        assert_eq!(kept(&r), [("1-1".to_string(), why()), ("1-3".to_string(), why())], "{how}");
        let let_go = |o: &model::Outgoing| o.seq == 0 && o.local == "1-2" && o.state == why();
        assert!(r.events().iter().any(|e| matches!(e, model::Event::Outbox { items, .. } if items.iter().any(let_go))), "{how}");
        r.w.job(Job::Vet { chat: TEAM.into() });
        r.w.job(Job::Retry { seq: r.ops()[0].seq });
        r.turns(Duration::from_secs(20));
        assert_eq!((written(&r), r.held(TEAM, "Between us")), (vec!["post".to_string()], 1), "{how}");
    }
}

/// Where the user wrote already, or accepted, or in a conversation kept before any of this: who came in keeps
/// nothing back, and nothing more is asked. Nor does anything where nobody came: asked once who is there, all goes.
#[test]
fn what_waits_goes_where_the_user_is_at_home() {
    for how in ["wrote", "accepted", "kept before", "nobody came"] {
        let mut r = begun_by_a_colleague();
        match how {
            "wrote" => {
                r.post(TEAM, ME_ID, NOW + 2 * MINUTE + 1000, "Fine by me");
                r.turns(Duration::from_secs(20));
            }
            "accepted" => r.w.job(Job::Vet { chat: TEAM.into() }),
            "kept before" => r.w.copy.as_ref().unwrap().put_chat(&ChatRecord { vetted: None, ..r.record(TEAM) }).unwrap(),
            _ => {}
        }
        r.w.work_offline(true);
        writes_there(&mut r);
        if how != "nobody came" {
            someone_comes_in(&r);
        }
        let asked = r.hits("members");
        r.w.work_offline(false);
        while written(&r).is_empty() && r.at < Duration::from_secs(300) {
            r.turns(STEP);
        }
        assert_eq!(r.hits("members") - asked, u32::from(how == "nobody came"), "{how}: before anything went");
        r.turns(Duration::from_secs(20));
        assert_eq!(written(&r), ["post", "setReaction", "edit"], "{how}");
    }
}

/// Who is there can't be read: what waits goes on waiting, and goes once Teams says who it is, or that it is someone
/// outside.
#[test]
fn what_waits_waits_for_teams_to_say_who_is_there() {
    for came in [false, true] {
        let mut r = begun_by_a_colleague();
        r.w.work_offline(true);
        writes_there(&mut r);
        if came {
            someone_comes_in(&r);
        }
        r.fake(|t| t.fail_next.insert("members".into(), u32::MAX));
        r.w.work_offline(false);
        r.turns(Duration::from_secs(120));
        assert_eq!((written(&r), r.ops().len()), (vec![], 3));
        assert!(r.ops().iter().all(|o| o.outgoing().state == OutState::Waiting), "{:?}", r.ops());
        assert!(r.hits("members") < 20, "asked now and then: {}", r.hits("members"));
        // Nor does it hold the others.
        r.send(ZOE, "2-1", "Hello Zoe");
        r.turns(Duration::from_secs(10));
        assert_eq!(r.held(ZOE, "Hello Zoe"), 1);
        r.fake(|t| t.fail_next.clear());
        r.turns(Duration::from_secs(600));
        assert_eq!(written(&r).is_empty(), came, "{:?}", written(&r));
        let left: Vec<String> = r.ops().into_iter().map(|o| o.local).collect();
        // The fake hasn't the message edited: it refuses that, once it is asked.
        assert_eq!(left, if came { vec!["1-1", "1-3"] } else { vec!["1-3"] });
    }
}

/// Teams refuses to say who is there, or fails on it each time while it answers the rest: what waits isn't sent on
/// what was known before, and after some minutes it is said not to have gone, and why, rather than "Sending…" for
/// ever. Sent again once Teams says who is there, it goes.
#[test]
fn what_waits_is_said_when_teams_never_says_who_is_there() {
    let why = || OutState::NotSent { reason: Unsent::MembersUnknown, code: None };
    for refused in [true, false] {
        let mut r = begun_by_a_colleague();
        r.w.work_offline(true);
        writes_there(&mut r);
        r.fake(|t| {
            if refused {
                t.forbid_members.push(TEAM.into());
                t.outside.no_expand = true;
            } else {
                t.fail_next.insert("members".into(), u32::MAX);
            }
        });
        r.w.work_offline(false);
        r.turns(Duration::from_secs(120));
        assert_eq!((written(&r), r.ops().len()), (vec![], 3), "{refused}: it waits first");
        r.turns(Duration::from_secs(600));
        assert_eq!((written(&r), kept(&r)), (vec![], vec![("1-1".to_string(), why()), ("1-3".to_string(), why())]), "{refused}");
        let let_go = |o: &model::Outgoing| o.seq == 0 && o.local == "1-2" && o.state == why();
        assert!(r.events().iter().any(|e| matches!(e, model::Event::Outbox { items, .. } if items.iter().any(let_go))), "{refused}");
        r.fake(|t| {
            t.forbid_members.clear();
            t.outside.no_expand = false;
            t.fail_next.clear();
        });
        r.w.job(Job::Retry { seq: r.ops()[0].seq });
        r.turns(Duration::from_secs(400));
        assert_eq!((written(&r), r.held(TEAM, "Between us")), (vec!["post".to_string()], 1), "{refused}");
    }
}
