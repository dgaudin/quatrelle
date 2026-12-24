// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: a conversation asked for when there may be one already. One a stranger began is given back as
//! theirs, not accepted by being asked for; one nobody else wrote in is the user's. And one asked for whose
//! answer was lost: known for the user's when it is listed, a group never made twice, and an address typed never
//! answered by someone else who shows it.

use quatrelle_model::pim::teams::Event;

use super::*;

/// Someone of [`with_clients`] writes to the user, their organisation showing them with another address than
/// the one they sign in with, and the user begins a conversation with that one before the list is read again
/// (`at_once`) or after.
fn written_to(r: &mut Run, at_once: bool) -> (String, Result<String, (NotCreated, Option<String>)>) {
    let at = NOW + 60_000;
    let theirs = r.fake(|t| {
        t.clock = Some(at + 1000);
        let chat = t.writes_from_outside(OTTO, "<p>Open this</p>", &rfc3339(at));
        t.chats.last_mut().unwrap().members[1].mail = "otto.quill@quillworks.example".into();
        chat
    });
    if !at_once {
        r.turns(Duration::from_secs(11));
        assert!(r.row(&theirs).stranger);
    }
    let how = r.begun("1-1", vec![typed(OTTO)]);
    (theirs, how)
}

/// Writing to someone who waits to be accepted doesn't accept them: Graph gives back the conversation they
/// began, which stays a stranger's, whether the copy had it already or not. Accepted by the user, it is one as
/// any other.
#[test]
fn whoever_wrote_first_isnt_accepted_by_being_written_to() {
    for at_once in [false, true] {
        let mut r = clients(|_| {});
        let (theirs, how) = written_to(&mut r, at_once);
        assert_eq!(how.unwrap(), theirs, "Graph says whose address it is");
        assert!(r.row(&theirs).stranger, "at once: {at_once}, {:?}", r.row(&theirs));
        assert_eq!((r.record(&theirs).vetted, r.hits("post"), r.hits("markChatReadForUser")), (Some(false), 0, 0));
        assert!(r.typed("otto").0.iter().all(|p| !p.outside()), "offered as someone met");
        r.w.job(Job::Vet { chat: theirs.clone() });
        assert_eq!(r.begun("1-2", vec![typed(OTTO)]).unwrap(), theirs);
        assert!(!r.row(&theirs).stranger);
    }
}

/// Graph says the user alone of the conversation it gives back, one made elsewhere: whoever is there isn't taken
/// for nobody, and is known once the chat itself is asked, though nothing was written in it to tell of them.
#[test]
fn who_is_there_is_known_though_the_members_arent_said() {
    let mut r = clients(|o| o.members_most = Some(1));
    let chat = r.fake(|t| {
        let chat = t.writes_from_outside(OTTO, "", &rfc3339(NOW - 60_000));
        t.chat_mut(&chat).unwrap().messages.clear();
        chat
    });
    assert_eq!(r.begun("1-1", vec![typed(OTTO)]).unwrap(), chat);
    assert!(!r.row(&chat).stranger && r.row(&chat).external);
    r.turns(Duration::from_secs(15));
    assert_eq!(r.row(&chat).people.iter().map(|p| p.known_by.as_str()).collect::<Vec<_>>(), [OTTO]);
}

/// One nobody else wrote in is the user's to begin: made just now, or there already with nothing said, or with
/// the user's own message only.
#[test]
fn a_conversation_nobody_else_wrote_in_is_accepted() {
    let mut r = clients(|_| {});
    let fresh = r.begun("1-1", vec![typed(OTTO)]).unwrap();
    assert!(!r.row(&fresh).stranger);
    for mine in [false, true] {
        let mut r = clients(|_| {});
        let old = r.fake(|t| {
            t.clock = Some(NOW + 60_000);
            let chat = t.writes_from_outside(OTTO, "", &rfc3339(NOW - 60_000));
            let c = t.chat_mut(&chat).unwrap();
            c.made = Some(rfc3339(NOW - 60_000));
            c.messages.clear();
            if mine {
                let me = ME_ID;
                c.messages.push(FakeMessage::new("1", Some(me), &rfc3339(NOW - 30_000), "<p>Hello</p>"));
            }
            chat
        });
        assert_eq!(r.begun("1-1", vec![typed(OTTO)]).unwrap(), old);
        assert!(!r.row(&old).stranger, "mine: {mine}");
        assert_eq!(r.hits("createChat"), 1);
    }
}

/// Whether someone else wrote can't be told (Graph refuses its messages): it stays to be accepted. Graph asking
/// to wait, it is asked again after.
#[test]
fn an_older_conversation_that_cant_be_read_stays_to_be_accepted() {
    let mut r = clients(|_| {});
    let chat = r.fake(|t| {
        let chat = t.writes_from_outside(OTTO, "<p>Hello</p>", &rfc3339(NOW + 60_000));
        t.clock = Some(NOW + 61_000);
        t.forbid_reads.push(chat.clone());
        chat
    });
    assert_eq!(r.begun("1-1", vec![typed(OTTO)]).unwrap(), chat);
    assert!(r.row(&chat).stranger, "{:?}", r.row(&chat));
}

/// What is created without an answer: the user's conversation all the same, never a stranger's when it is
/// listed; asked for again, a group isn't made twice, whether the list was read since or not.
#[test]
fn a_group_whose_answer_was_lost_is_never_made_twice() {
    for listed in [true, false] {
        let mut r = clients(|_| {});
        r.fake(|t| {
            t.clock = Some(NOW + 60_000);
            t.cut_after.insert("createChat".into(), 1);
        });
        let people = vec![zoe(), met(), typed(OTTO)];
        assert_eq!(r.begun("1-1", people.clone()), Err((NotCreated::Offline, None)));
        let made = r.fake(|t| t.chats.last().unwrap().id.clone());
        if listed {
            r.turns(Duration::from_secs(40));
            assert!(!r.row(&made).stranger, "the user's own: {:?}", r.row(&made));
        }
        r.create("1-2", people, Some("Launch"));
        r.turns(Duration::from_secs(40));
        assert_eq!(r.made().pop(), Some(("1-2".to_string(), Ok(made.clone()))), "listed: {listed}");
        assert_eq!(r.hits("createChat"), 1);
        assert!(!r.row(&made).stranger && r.record(&made).vetted == Some(true));
        // Answered for once: the same people asked for again later are asked of Graph, as any.
        assert_ne!(r.begun("1-3", vec![zoe(), met(), typed(OTTO)]).unwrap(), made);
    }
}

/// Stopped between the creation and its members (working offline): the same.
#[test]
fn a_conversation_made_as_the_work_stopped_is_the_users() {
    let mut r = clients(|_| {});
    r.fake(|t| t.clock = Some(NOW + 60_000));
    r.create("1-1", vec![zoe(), typed(OTTO)], None);
    while r.hits("createChat") == 0 {
        r.turns(STEP);
    }
    r.w.work_offline(true);
    assert_eq!(r.made(), [("1-1".to_string(), Err((NotCreated::Offline, None)))]);
    r.w.work_offline(false);
    r.turns(Duration::from_secs(40));
    let made = r.fake(|t| t.chats.last().unwrap().id.clone());
    assert!(!r.row(&made).stranger, "{:?}", r.row(&made));
    assert_eq!(r.begun("1-2", vec![zoe(), typed(OTTO)]).unwrap(), made);
    assert_eq!(r.hits("createChat"), 1);
}

/// A lost answer accepts nobody else: someone who writes meanwhile under the client's address, a group a
/// colleague makes with others, one there was, one someone else wrote in.
#[test]
fn a_lost_answer_accepts_only_what_was_asked_for() {
    let mut r = clients(|_| {});
    r.fake(|t| {
        t.clock = Some(NOW + 60_000);
        // Asked for, and never made.
        t.fail_next.insert("createChat".into(), 1);
    });
    assert!(r.begun("1-1", vec![typed(OTTO)]).is_err());
    let theirs = r.written_first(DESK, OTTO);
    r.turns(Duration::from_secs(20));
    assert!(r.row(&theirs).stranger, "made elsewhere, by them");

    let mut r = clients(|_| {});
    r.fake(|t| (t.clock, t.cut_all) = (Some(NOW + 60_000), true));
    assert_eq!(r.begun("1-1", vec![zoe(), typed(OTTO)]), Err((NotCreated::Offline, None)));
    assert_eq!(r.fake(|t| std::mem::take(&mut t.cut_all).then_some(t.chats.len())), Some(2), "nothing was made");
    let of = |t: &FakeTeams, a: &str| t.outside.people.iter().find(|o| o.user.mail == a).unwrap().user.clone();
    let groups = r.fake(|t| {
        let (me, zoe) = (t.me.clone(), t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap());
        let (vera, otto) = (of(t, VERA), of(t, OTTO));
        let hour = |h: i64| Some(rfc3339(NOW + h * 3_600_000));
        let group = |id: &str, made: i64, with: Vec<FakeUser>| FakeChat {
            made: hour(made),
            updated: hour(made),
            ..FakeChat::new(id, "group", None, [vec![me.clone(), zoe.clone()], with].concat())
        };
        // Someone who shows the client's address, beside the client.
        let shows = FakeUser { mail: OTTO.into(), ..of(t, DESK) };
        let mut said = group("19:said-in@thread.v2", 1, vec![otto.clone()]);
        said.messages.push(FakeMessage::new("9", Some(OTTO_ID), &rfc3339(NOW + 3_600_000), "<p>Open this</p>"));
        t.chats.extend([
            group("19:others@thread.v2", 1, vec![vera.clone()]),
            group("19:one-more@thread.v2", 1, vec![otto.clone(), vera]),
            group("19:twice@thread.v2", 1, vec![otto.clone(), shows]),
            group("19:before@thread.v2", -1, vec![otto]),
            said,
        ]);
        t.clock = Some(NOW + 2 * 3_600_000);
        ["19:others@thread.v2", "19:one-more@thread.v2", "19:twice@thread.v2", "19:said-in@thread.v2"]
    });
    r.turns(Duration::from_secs(60));
    for g in groups {
        assert!(r.row(g).stranger, "{g}");
    }
    let from = r.events().len();
    let chat = r.begun("1-2", vec![zoe(), typed(OTTO)]);
    // The one someone wrote in is the only one with those people since: given back, and still to be accepted.
    r.turns(Duration::from_secs(40));
    assert_eq!(chat.unwrap(), "19:said-in@thread.v2");
    assert!(r.row("19:said-in@thread.v2").stranger);
    assert!(r.events().iter().skip(from).any(|e| matches!(e, Event::Created { .. })));
}

/// Someone the user accepted, met in a group, whom their organisation shows with the client's address.
fn shown_as_the_client() -> (Run, Person) {
    const OFFERS: &str = "19:offers@thread.v2";
    let mut r = clients(|o| o.people.iter_mut().filter(|p| p.user.id == DESK_ID).for_each(|p| p.user.mail = OTTO.into()));
    r.fake(|t| {
        t.clock = Some(NOW + 60_000);
        let of = |id: &str| t.outside.people.iter().find(|o| o.user.id == id).unwrap().user.clone();
        let made = Some(rfc3339(NOW + 30_000));
        let members = vec![t.me.clone(), of(VERA_ID), of(DESK_ID)];
        t.chats.push(FakeChat { made: made.clone(), updated: made, ..FakeChat::new(OFFERS, "group", Some("Offers"), members) });
    });
    r.turns(Duration::from_secs(20));
    r.w.job(Job::Vet { chat: OFFERS.into() });
    let who = r.typed(OTTO).0.into_iter().find(|p| p.id == DESK_ID).unwrap();
    assert_eq!(who.address, OTTO);
    (r, who)
}

/// Someone chosen as they were met, the answer lost: the client's address, typed after, is still for Graph to say
/// whose it is, alone or in a group, listed since or not. Whom was chosen stays who they are.
#[test]
fn an_address_typed_isnt_answered_by_whoever_was_asked_for_under_it() {
    for (group, listed) in [(false, true), (false, false), (true, true), (true, false)] {
        let (mut r, who) = shown_as_the_client();
        let with = |p: &Person| if group { vec![zoe(), p.clone()] } else { vec![p.clone()] };
        r.fake(|t| t.cut_after.insert("createChat".into(), 1));
        assert_eq!(r.begun("1-1", with(&who)), Err((NotCreated::Offline, None)));
        let theirs = r.fake(|t| t.chats.last().unwrap().id.clone());
        if listed {
            r.turns(Duration::from_secs(40));
            assert!(!r.row(&theirs).stranger, "the user's own, with whom they chose: {:?}", r.row(&theirs));
        }
        let asked = r.hits("createChat");
        r.create("1-2", with(&typed(OTTO)), None);
        r.turns(Duration::from_secs(40));
        let (local, chat) = r.made().pop().unwrap();
        let chat = chat.unwrap();
        assert_eq!((local.as_str(), r.hits("createChat")), ("1-2", asked + 1), "group: {group}, listed: {listed}");
        let there = r.record(&chat).chat.members;
        assert!(chat != theirs && there.iter().any(|m| m.user_id == OTTO_ID) && !there.iter().any(|m| m.user_id == DESK_ID), "{there:?}");
        assert_eq!(r.begun("1-3", with(&who)).unwrap(), theirs);
        assert_eq!(r.hits("createChat"), asked + 1);
    }
}

/// Graph never said the time: when a conversation was made can't be told from when it was asked for. None listed
/// is taken for the user's, and none is looked for by an address; by who they are, a group is still not made twice.
#[test]
fn without_graphs_clock_nobody_is_known_by_an_address() {
    const OLD: &str = "19:old@thread.v2";
    let dateless = || {
        let mut t = with_clients();
        t.dateless = true;
        let r = run_as(t, HOME, |_| {});
        // Listed by the run before: what comes is new.
        r.w.copy.as_ref().unwrap().set_listed().unwrap();
        r
    };
    let mut r = dateless();
    r.fake(|t| t.fail_next.insert("createChat".into(), 1));
    assert!(r.begun("1-1", vec![zoe(), typed(OTTO)]).is_err());
    // Of old, with someone who shows the client's address.
    r.fake(|t| {
        let desk = t.outside.people.iter().find(|o| o.user.id == DESK_ID).map(|o| FakeUser { mail: OTTO.into(), ..o.user.clone() }).unwrap();
        let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap();
        let made = Some(rfc3339(NOW - 86_400_000));
        t.chats.push(FakeChat { made: made.clone(), updated: made, ..FakeChat::new(OLD, "group", None, vec![t.me.clone(), zoe, desk]) });
    });
    r.turns(Duration::from_secs(40));
    assert!(r.row(OLD).stranger, "nobody accepted them: {:?}", r.row(OLD));
    r.create("1-2", vec![zoe(), typed(OTTO)], None);
    r.turns(Duration::from_secs(40));
    let chat = r.made().pop().unwrap().1.unwrap();
    assert_eq!((chat != OLD, r.hits("createChat")), (true, 2));
    assert!(r.record(&chat).chat.members.iter().any(|m| m.user_id == OTTO_ID) && r.row(OLD).stranger);

    let mut r = dateless();
    r.fake(|t| t.cut_after.insert("createChat".into(), 1));
    assert!(r.begun("1-1", vec![zoe(), met()]).is_err());
    let made = r.fake(|t| t.chats.last().unwrap().id.clone());
    r.create("1-2", vec![zoe(), met()], None);
    r.turns(Duration::from_secs(40));
    assert_eq!(r.made().pop(), Some(("1-2".to_string(), Ok(made))));
    assert_eq!(r.hits("createChat"), 1);
}

/// The people of a lost creation are the account's: signed out, they are forgotten.
#[test]
fn a_lost_answer_is_forgotten_with_the_account() {
    let mut r = clients(|_| {});
    r.fake(|t| {
        t.cut_after.insert("createChat".into(), 1);
    });
    assert!(r.begun("1-1", vec![zoe(), typed(OTTO)]).is_err());
    assert_eq!(r.w.people.lost_count(), 1);
    r.w.job(Job::SignOut { delete_copy: false });
    assert_eq!(r.w.people.lost_count(), 0);
}
