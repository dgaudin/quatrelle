// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Polls: read, made, voted in and ended on the fake server, read again when the room says they
//! changed, never too often; and one read as hostile JSON.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{
    Event, Job, NewPoll, POLL_ANSWER, POLL_BODY, POLL_CLOSED_ROOM, POLL_ENDED, POLL_GONE, POLL_MAYBE, POLL_NAMES, POLL_NO_VOTE, POLL_NOT_HERE,
    POLL_NOT_YOURS, POLL_OFFLINE, POLL_OPTIONS_READ, POLL_QUESTION, POLL_REFUSED, POLLS_KEPT, PollProblem, TalkPoll,
};
use quatrelle_model::pim::teams::{Attachment, MessageKind, Sender, Status};
use serde_json::{Value, json};

use super::super::messages::read_of;
use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, room, serving};
use super::poll_of;
use crate::fake_nextcloud::{ChatRoom, FakePoll, LOGIN, Message, Polls};

const ROOM: &str = "abc123";

fn days(id: i64) -> FakePoll {
    FakePoll::asked(id, "Which day?", &["Monday", "Tuesday", "Friday"])
}

/// `ROOM` open with these polls in it, what was told so far taken.
fn opened(in_room: ChatRoom, polls: Vec<FakePoll>) -> Harness {
    let mut h = harness(vec![in_room]);
    h.server().data.lock().unwrap().chat.polls.all = polls.into_iter().map(|p| (ROOM.to_string(), p)).collect();
    h.open(ROOM, true);
    h.settle();
    h.take();
    h
}

fn with(polls: Vec<FakePoll>) -> Harness {
    opened(room(ROOM, 1..=3), polls)
}

fn show(h: &mut Harness, poll: i64) {
    h.job(Job::Poll { account: ACCOUNT.into(), room: ROOM.into(), poll });
}

fn make(h: &mut Harness, poll: NewPoll) -> Option<String> {
    h.job(Job::MakePoll { account: ACCOUNT.into(), room: ROOM.into(), ask: 1, poll, place: Default::default() });
    done(h, 1)
}

fn vote(h: &mut Harness, poll: i64, options: &[u32]) -> Option<String> {
    h.job(Job::Vote { account: ACCOUNT.into(), room: ROOM.into(), ask: 2, poll, options: options.to_vec() });
    done(h, 2)
}

fn end(h: &mut Harness, poll: i64) -> Option<String> {
    h.job(Job::ClosePoll { account: ACCOUNT.into(), room: ROOM.into(), ask: 3, poll });
    done(h, 3)
}

/// How `asked` went, said once; the other events stay.
fn done(h: &Harness, asked: u64) -> Option<String> {
    let mut events = h.events.lock().unwrap();
    let at = events.iter().position(|e| matches!(e, Event::PollDone { ask, .. } if *ask == asked)).expect("an answer");
    let Event::PollDone { error, .. } = events.remove(at) else { panic!("not an answer") };
    assert!(!events.iter().any(|e| matches!(e, Event::PollDone { .. })), "{events:?}");
    error
}

/// The polls told since the last look.
fn told(h: &Harness) -> Vec<TalkPoll> {
    h.take().into_iter().filter_map(|e| if let Event::Poll { room, poll, .. } = e { (room == ROOM).then_some(poll) } else { None }).collect()
}

fn gone(h: &Harness) -> Vec<i64> {
    h.take().into_iter().filter_map(|e| if let Event::PollGone { poll, .. } = e { Some(poll) } else { None }).collect()
}

/// How many times the server was asked `method` of the polls.
fn asked(h: &Harness, method: &str) -> usize {
    h.routes_matching("/poll/").iter().filter(|r| r.starts_with(method)).count()
}

fn elsewhere(h: &Harness, change: impl FnOnce(&mut crate::fake_nextcloud::Chat)) {
    change(&mut h.server().data.lock().unwrap().chat);
}

fn new_poll() -> NewPoll {
    NewPoll { question: "Which day?".into(), options: vec!["Monday".into(), "Tuesday".into()], ..NewPoll::default() }
}

/// Whatever is asked of a poll gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_a_poll_is_always_answered() {
    let mut h = with(vec![]);
    assert_eq!(make(&mut h, NewPoll::default()).as_deref(), Some(PollProblem::NoQuestion.said()));
    assert_eq!(vote(&mut h, -7, &[0]).as_deref(), Some(POLL_GONE));
    assert_eq!(vote(&mut h, 7, &[u32::MAX]).as_deref(), Some(POLL_NO_VOTE));
    assert_eq!(vote(&mut h, 7, &[0, 0]).as_deref(), Some(POLL_NO_VOTE));
    assert_eq!(end(&mut h, 0).as_deref(), Some(POLL_GONE));
    assert!(h.routes_matching("/poll/").is_empty(), "nothing of it was asked");
    h.w.set_offline(true);
    assert_eq!(make(&mut h, new_poll()).as_deref(), Some(POLL_OFFLINE));
    assert_eq!(vote(&mut h, 7, &[0]).as_deref(), Some(POLL_OFFLINE));
    assert!(h.routes_matching("/poll/").is_empty());
}

/// A server says whether it has polls; one without them has none of their routes.
#[test]
fn a_server_says_whether_it_has_polls() {
    let server = serving(vec![room(ROOM, 1..=3)]);
    let asked = |id: i64| connecting(&server)().unwrap().talk_poll(ROOM, id);
    server.data.lock().unwrap().chat.polls = Polls { all: vec![(ROOM.into(), days(7))], ..Polls::default() };
    let caps = connecting(&server)().unwrap().capabilities().unwrap();
    assert!(caps.polls && caps.voice);
    assert_eq!(asked(7).unwrap().question, "Which day?");
    assert!(matches!(asked(8), Err(NextcloudError::Refused { status: 404, .. })), "a poll there isn't");
    server.data.lock().unwrap().chat.features_off = vec!["talk-polls", "voice-message-sharing"];
    let caps = connecting(&server)().unwrap().capabilities().unwrap();
    assert!(!caps.polls && !caps.voice);
    assert!(matches!(asked(7), Err(NextcloudError::Refused { status: 404, .. })));
}

#[test]
fn a_poll_is_made_as_written_and_its_message_is_a_card() {
    let mut h = with(vec![]);
    let several = NewPoll { question: " Which day? ".into(), options: vec!["Monday ".into(), "Tuesday".into(), "".into()], ..new_poll() };
    assert_eq!(make(&mut h, NewPoll { multiple: true, anonymous: true, ..several }), None);
    assert_eq!(make(&mut h, new_poll()), None);
    let made: Vec<FakePoll> = h.server().data.lock().unwrap().chat.polls.all.iter().map(|(_, p)| p.clone()).collect();
    let as_asked = |id, result_mode, max_votes| FakePoll {
        author: LOGIN.into(),
        result_mode,
        max_votes,
        ..FakePoll::asked(id, "Which day?", &["Monday", "Tuesday"])
    };
    assert_eq!(made, [as_asked(1, 1, 0), as_asked(2, 0, 1)]);
    h.advance(2);
    h.settle();
    let news: Vec<_> =
        h.take().into_iter().filter_map(|e| if let Event::News { messages, .. } = e { Some(messages) } else { None }).flatten().collect();
    let card = |id: &str| vec![Attachment::Poll { id: id.into(), question: "Which day?".into() }];
    assert_eq!(news.iter().map(|m| m.attachments.clone()).collect::<Vec<_>>(), [card("1"), card("2")]);
    assert_eq!((news[0].kind, news[0].body.plain()), (MessageKind::Message, String::new()));
    assert_eq!(asked(&h, "GET"), 0, "a poll nobody shows isn't read");
}

#[test]
fn a_vote_is_given_changed_and_taken_back() {
    let mut h = with(vec![days(7)]);
    show(&mut h, 7);
    h.settle();
    let first = told(&h);
    assert_eq!((first.len(), first[0].votes.clone(), first[0].voters), (1, None, None), "hidden before a vote");
    let after = |h: &mut Harness, options: &[u32]| {
        assert_eq!(vote(h, 7, options), None);
        let now = told(h).remove(0);
        (now.mine, now.votes)
    };
    // The first answer is number 0.
    assert_eq!(after(&mut h, &[0]), (vec![0], Some(vec![1, 0, 0])));
    assert_eq!(after(&mut h, &[2]), (vec![2], Some(vec![0, 0, 1])), "in place of the one before");
    assert_eq!(after(&mut h, &[]), (vec![], None), "taken back");
    assert_eq!(h.server().data.lock().unwrap().chat.polls.all[0].1.votes, []);
    assert_eq!(asked(&h, "POST"), 3);
    // More than the poll lets be chosen: the server's to refuse too.
    assert_eq!(vote(&mut h, 7, &[0, 1]).as_deref(), Some(POLL_NO_VOTE));
}

#[test]
fn an_anonymous_poll_says_its_counts_at_the_end_and_no_name_ever() {
    let mut h = with(vec![FakePoll { result_mode: 1, max_votes: 0, votes: vec![("carol".into(), vec![1])], ..days(7) }]);
    show(&mut h, 7);
    h.settle();
    assert_eq!(vote(&mut h, 7, &[0, 1]), None);
    let now = told(&h).pop().unwrap();
    assert_eq!((now.anonymous, now.mine.clone(), now.votes.clone(), now.voters), (true, vec![0, 1], None, None));
    elsewhere(&h, |c| c.close_elsewhere(ROOM, 7));
    h.advance(4);
    h.settle();
    h.settle();
    let now = told(&h).pop().unwrap();
    assert_eq!((now.closed, now.votes.clone(), now.voters, now.details.len()), (true, Some(vec![1, 2, 0]), Some(2), 0));
}

#[test]
fn a_poll_ended_says_who_voted_for_what() {
    let mut h = with(vec![FakePoll { author: LOGIN.into(), votes: vec![("carol".into(), vec![1])], ..days(7) }]);
    show(&mut h, 7);
    h.settle();
    let now = told(&h).pop().unwrap();
    assert_eq!((now.votes, now.voters), (None, Some(1)), "its author knows how many voted");
    assert_eq!(end(&mut h, 7), None);
    let now = told(&h).pop().unwrap();
    let carol = Sender::User { id: "carol".into(), name: "carol".into(), identity_type: None, tenant_id: None };
    assert_eq!((now.closed, now.votes, now.details), (true, Some(vec![0, 1, 0]), vec![(1, carol)]));
}

/// Someone votes: that poll is read again, not the others, nor one the window doesn't show.
#[test]
fn someone_elses_vote_reads_that_poll_again_alone() {
    let mut h = with(vec![days(7), days(8), days(9)]);
    show(&mut h, 7);
    show(&mut h, 8);
    h.settle();
    assert_eq!(told(&h).iter().map(|p| p.id).collect::<Vec<_>>(), [7, 8]);
    h.advance(10);
    elsewhere(&h, |c| {
        c.vote_elsewhere(ROOM, 7, "carol", &[1]);
        c.vote_elsewhere(ROOM, 9, "carol", &[1]);
    });
    h.settle();
    h.settle();
    assert_eq!(told(&h).iter().map(|p| p.id).collect::<Vec<_>>(), [7]);
    assert_eq!(asked(&h, "GET"), 3);
}

/// A hundred votes in a row cost a read every three seconds, the last vote seen.
#[test]
fn a_burst_of_votes_is_one_read_every_three_seconds() {
    let mut h = with(vec![FakePoll { closed: true, ..days(7) }]);
    show(&mut h, 7);
    h.settle();
    assert_eq!(asked(&h, "GET"), 1);
    for n in 0..100 {
        elsewhere(&h, |c| c.vote_elsewhere(ROOM, 7, &format!("user{n}"), &[1]));
        if n % 10 == 9 {
            h.advance(1);
            h.settle();
        }
    }
    // Ten seconds went by.
    assert!((3..=4).contains(&(asked(&h, "GET") - 1)), "{}", asked(&h, "GET"));
    h.advance(3);
    h.settle();
    h.settle();
    assert_eq!(told(&h).pop().unwrap().voters, Some(100));
    let reads = asked(&h, "GET");
    h.advance(30);
    h.settle();
    assert_eq!(asked(&h, "GET"), reads, "nobody voted since");
}

#[test]
fn the_loop_wakes_for_a_poll_due_and_asking_again_is_no_way_around() {
    let mut h = with(vec![days(7)]);
    show(&mut h, 7);
    h.settle();
    for _ in 0..20 {
        show(&mut h, 7);
        h.w.work();
    }
    assert_eq!(asked(&h, "GET"), 1);
    assert_eq!(h.w.ballots_due(), Some(h.w.now() + std::time::Duration::from_secs(3)));
}

/// What the window asked for is forgotten with the room, and never more than the model keeps.
#[test]
fn polls_are_bounded_and_forgotten_with_their_room() {
    let kept = i64::try_from(POLLS_KEPT).unwrap();
    let mut h = with((1..=kept + 10).map(days).collect());
    for id in 1..=kept + 10 {
        show(&mut h, id);
    }
    for _ in 0..POLLS_KEPT {
        h.w.work();
    }
    assert_eq!(told(&h).iter().map(|p| p.id).collect::<Vec<_>>(), (11..=kept + 10).collect::<Vec<_>>());
    let reads = asked(&h, "GET");
    h.open("other", true);
    elsewhere(&h, |c| c.vote_elsewhere(ROOM, 20, "carol", &[1]));
    h.advance(31);
    h.settle();
    show(&mut h, 20);
    h.advance(31);
    h.settle();
    assert_eq!((asked(&h, "GET"), h.w.ballots_due()), (reads, None), "a room that isn't open");
}

#[test]
fn a_poll_there_isnt_any_more_is_said_once_and_let_go() {
    let mut h = with(vec![days(7)]);
    show(&mut h, 7);
    show(&mut h, 8);
    h.settle();
    assert_eq!(gone(&h), [8]);
    elsewhere(&h, |c| c.polls.all.clear());
    assert_eq!(vote(&mut h, 7, &[0]).as_deref(), Some(POLL_GONE));
    assert_eq!((gone(&h), h.w.ballots_due()), (vec![7], None));
}

/// A poll that the server fails on doesn't stop the conversations: they go on, and it is asked for
/// again later.
#[test]
fn a_poll_the_server_fails_on_slows_nothing_else_down() {
    let mut h = with(vec![days(7)]);
    show(&mut h, 7);
    h.server().data.lock().unwrap().next.push_back((500, "{}".into()));
    h.w.ballots();
    assert!(!h.w.blocked() && told(&h).is_empty());
    assert_eq!(h.w.ballots_due(), Some(h.w.now() + std::time::Duration::from_secs(60)));
    h.advance(60);
    h.settle();
    assert_eq!(told(&h).len(), 1);
}

/// The answer to a creation is lost: the poll is there once, and nothing asks for it again.
#[test]
fn a_poll_whose_answer_is_lost_is_never_made_again() {
    let mut h = with(vec![]);
    elsewhere(&h, |c| c.polls.lose_next = true);
    assert_eq!(make(&mut h, new_poll()).as_deref(), Some(POLL_MAYBE));
    h.pass_time(600);
    h.settle();
    assert_eq!((asked(&h, "POST"), h.server().data.lock().unwrap().chat.polls.all.len()), (1, 1));
    // A proxy's word isn't the server's: it may have been made too.
    h.server().data.lock().unwrap().next.push_back((504, String::new()));
    assert_eq!(make(&mut h, new_poll()).as_deref(), Some(POLL_MAYBE));
}

/// A vote whose answer is lost isn't sent again: the poll read again says what it is.
#[test]
fn a_vote_whose_answer_is_lost_is_read_again_not_sent_again() {
    let mut h = with(vec![days(7)]);
    show(&mut h, 7);
    h.settle();
    h.take();
    elsewhere(&h, |c| c.polls.lose_next = true);
    assert_eq!(vote(&mut h, 7, &[1]).as_deref(), Some(POLL_OFFLINE));
    h.pass_time(60);
    h.settle();
    assert_eq!(told(&h).pop().unwrap().mine, [1]);
    assert_eq!(asked(&h, "POST"), 1);
}

#[test]
fn a_refusal_is_said_in_words_of_ours() {
    let refused_making = |kind: i64, read_only: bool, lobby: bool| {
        let mut h = opened(ChatRoom { kind, read_only, lobby, ..room(ROOM, 1..=3) }, vec![]);
        make(&mut h, new_poll()).unwrap()
    };
    assert_eq!(refused_making(1, false, false), POLL_NOT_HERE);
    assert_eq!(refused_making(6, false, false), POLL_NOT_HERE);
    assert_eq!(refused_making(2, true, false), POLL_CLOSED_ROOM);
    assert_eq!(refused_making(2, false, true), POLL_CLOSED_ROOM);
    let mut h = with(vec![days(7)]);
    h.server().data.lock().unwrap().next.push_back((400, json!({"ocs": {"meta": {}, "data": {"error": "options"}}}).to_string()));
    assert_eq!(make(&mut h, new_poll()).as_deref(), Some(POLL_REFUSED));
    assert_eq!(end(&mut h, 7).as_deref(), Some(POLL_NOT_YOURS));
    // It ended while the user was choosing.
    elsewhere(&h, |c| c.close_elsewhere(ROOM, 7));
    assert_eq!(vote(&mut h, 7, &[0]).as_deref(), Some(POLL_ENDED));
    assert!(told(&h).pop().unwrap().closed, "and is shown so");
    // Words of the server's never go to the window.
    let words = json!({"ocs": {"meta": {"message": "<b>Call 555</b>"}, "data": {}}}).to_string();
    h.server().data.lock().unwrap().next.push_back((409, words.clone()));
    assert_eq!(make(&mut h, new_poll()).as_deref(), Some("Nextcloud answered 409: 409"));
    h.server().data.lock().unwrap().next.push_back((409, words));
    assert_eq!(vote(&mut h, 7, &[0]).as_deref(), Some("Nextcloud answered 409: 409"));
}

#[test]
fn a_moderator_ends_anyones_poll_and_a_room_closed_takes_neither_vote_nor_end() {
    let mut h = opened(ChatRoom { participant_type: 2, ..room(ROOM, 1..=3) }, vec![days(7), FakePoll { closed: true, ..days(8) }]);
    assert_eq!(end(&mut h, 7), None);
    assert_eq!(end(&mut h, 8), None, "someone else ended it first: it has ended");
    for status in [400, 403] {
        let mut h = opened(ChatRoom { read_only: true, participant_type: 2, ..room(ROOM, 1..=3) }, vec![days(7)]);
        elsewhere(&h, |c| c.polls.vote_read_only = status);
        assert_eq!(vote(&mut h, 7, &[0]).as_deref(), Some(POLL_CLOSED_ROOM), "{status}");
        assert_eq!(end(&mut h, 7).as_deref(), Some(POLL_CLOSED_ROOM));
    }
}

/// The server counts the answers together, in the bytes of their JSON: what is past it is refused
/// here first, and by the server if it ever went.
#[test]
fn answers_too_long_together_are_refused_before_they_are_asked() {
    let wide = |c: &str, n: usize| NewPoll { options: (0..20).map(|i| format!("{i:02}{}", c.repeat(n))).collect(), ..new_poll() };
    let mut h = with(vec![]);
    assert_eq!(make(&mut h, wide("\u{1F600}", 498)).as_deref(), Some(PollProblem::AnswersTooLong.said()));
    assert_eq!(asked(&h, "POST"), 0);
    let n = connecting(h.server.as_ref().unwrap())().unwrap();
    let refused = n.talk_poll_make(ROOM, &wide("\u{1F600}", 498), None);
    assert!(matches!(&refused, Err(NextcloudError::Refused { status: 400, message }) if message == "options"), "{refused:?}");
    // The widest that is let through is taken.
    assert_eq!(make(&mut h, wide("é", 498)), None);
}

/// A sign-in gone is the account's to say, not the poll's.
#[test]
fn a_poll_asked_without_a_sign_in_says_so() {
    let mut h = with(vec![days(7)]);
    h.server().data.lock().unwrap().revoked = true;
    assert_eq!(vote(&mut h, 7, &[0]), Some(NextcloudError::SignIn.to_string()));
    assert!(h.take().iter().any(|e| matches!(e, Event::Status { status: Status::SignInAgain, .. })));
}

// ---- hostile answers ----

fn said(poll: Value) -> Result<TalkPoll, NextcloudError> {
    poll_of(json!({"ocs": {"meta": {}, "data": poll}}).to_string().as_bytes())
}

/// A poll of three answers with these fields more, or in place of its own.
fn given(fields: Value) -> TalkPoll {
    let mut poll =
        json!({"id": 7, "question": "Which day?", "options": ["a", "b", "c"], "status": 0, "resultMode": 0, "maxVotes": 1, "votedSelf": []});
    for (k, v) in fields.as_object().unwrap() {
        poll[k] = v.clone();
    }
    said(poll).unwrap()
}

#[test]
fn counts_are_read_whatever_their_form_and_never_past_the_answers() {
    let votes = |v: Value| given(json!({ "votes": v })).votes;
    assert_eq!(votes(json!([])), Some(vec![0, 0, 0]));
    assert_eq!(votes(json!({"option-0": 2, "option-2": 1})), Some(vec![2, 0, 1]));
    assert_eq!(votes(json!([4, 5])), Some(vec![4, 5, 0]));
    assert_eq!(
        votes(json!({"option-3": 9, "option--1": 9, "option-01": 9, "option-+1": 9, "option-": 9, "1": 9, "option-99999999999999999999": 9})),
        Some(vec![0, 0, 0])
    );
    assert_eq!(votes(json!({"option-0": -4, "option-1": 1e30, "option-2": 4_294_967_296_u64})), Some(vec![0, 0, u32::MAX]));
    assert_eq!((votes(json!(null)), votes(json!("many")), given(json!({})).votes), (None, None, None));
    let voters = |v: Value| given(json!({ "numVoters": v })).voters;
    assert_eq!((voters(json!(3)), voters(json!(-3)), voters(json!("3")), voters(json!(null))), (Some(3), Some(0), None, None));
}

#[test]
fn a_poll_past_its_bounds_is_cut_and_says_so() {
    let many: Vec<String> = (0..=POLL_OPTIONS_READ).map(|n| format!("{n}{}", "x".repeat(POLL_ANSWER * 2))).collect();
    let p = given(json!({"question": "q\u{202E}\n".repeat(5_000), "options": many, "votedSelf": [0]}));
    assert!(p.cut && !p.votable());
    assert_eq!((p.options.len(), p.mine.clone()), (POLL_OPTIONS_READ, vec![0]));
    assert!(p.question.chars().count() <= POLL_QUESTION && p.options.iter().all(|o| o.chars().count() <= POLL_ANSWER));
    assert!(!p.question.chars().any(|c| c.is_control() || c == '\u{202E}'));
    let whole = given(json!({"options": many.iter().take(POLL_OPTIONS_READ).collect::<Vec<_>>()}));
    assert!(!whole.cut);
}

/// A vote for an answer that isn't shown would be replaced without a word: no vote from here.
#[test]
fn a_vote_of_the_users_that_isnt_shown_cuts_the_poll() {
    let p = given(json!({"votedSelf": [2, 0, 2, 7]}));
    assert_eq!((p.mine.clone(), p.cut), (vec![0, 2], true));
    let p = given(json!({"votedSelf": [1, -1, "0", null, 0.5]}));
    assert_eq!((p.mine.clone(), p.cut), (vec![1], false), "what isn't a number is no vote");
}

#[test]
fn who_voted_is_bounded_named_on_a_line_and_never_said_of_an_anonymous_poll() {
    let by = |name: &str, n: Value| json!({"actorType": "users", "actorId": "eve", "actorDisplayName": name, "optionId": n});
    let mut all = vec![by("a", json!(9)), by("b", Value::Null), json!({"actorType": "users", "actorId": "eve"}), json!({"optionId": 0}), json!(7)];
    all.extend((0..POLL_NAMES * 2).map(|_| by("Eve\nExample", json!(1))));
    let p = given(json!({ "details": all }));
    assert_eq!(p.details.len(), POLL_NAMES);
    assert!(p.details.iter().all(|(n, who)| *n == 1 && matches!(who, Sender::User { name, .. } if name == "Eve Example")), "{:?}", p.details[0]);
    for mode in [1, 3, 5] {
        assert!(given(json!({"resultMode": mode, "details": all})).details.is_empty(), "{mode}");
    }
}

#[test]
fn what_isnt_a_poll_is_refused_and_an_unknown_state_takes_no_vote() {
    let base = json!({"id": 7, "question": "Which day?", "options": ["a", "b"]});
    assert!(said(base.clone()).is_ok());
    for (key, v) in [
        ("id", json!(0)),
        ("id", json!(-7)),
        ("id", json!("7")),
        ("question", json!(" \n")),
        ("options", json!([])),
        ("options", json!({"0": "a"})),
        ("status", json!(2)),
    ] {
        let mut p = base.clone();
        p[key] = v;
        assert!(said(p.clone()).is_err(), "{p}");
    }
    assert!(given(json!({"status": 3})).closed && given(json!({"status": -1})).closed);
    let odd = given(json!({"options": ["a", 5, "c"], "votedSelf": [2]}));
    assert_eq!((odd.options, odd.mine), (vec!["a".to_string(), String::new(), "c".into()], vec![2]), "the numbers stay theirs");
}

/// An answer that can't be read, a proxy's page, a server's word that isn't about the poll, or
/// another poll's: the poll isn't said to be gone, and is asked for again later.
#[test]
fn an_answer_that_isnt_the_polls_is_no_word_that_it_is_gone() {
    let other = json!({"ocs": {"meta": {}, "data": {"id": 8, "question": "q", "options": ["a", "b"]}}}).to_string();
    for (status, body) in [(200, "<html>Sign in to the Wi-Fi</html>".to_string()), (200, other), (409, "{}".into())] {
        let mut h = with(vec![days(7)]);
        show(&mut h, 7);
        h.server().data.lock().unwrap().next.push_back((status, body.clone()));
        h.w.ballots();
        assert!(h.take().iter().all(|e| !matches!(e, Event::Poll { .. } | Event::PollGone { .. })), "{body}");
        assert!(!h.w.blocked());
        assert_eq!(h.w.ballots_due(), Some(h.w.now() + std::time::Duration::from_secs(60)), "{body}");
        h.advance(60);
        h.settle();
        assert_eq!(told(&h).iter().map(|p| p.id).collect::<Vec<_>>(), [7], "{body}");
    }
    for status in [400, 403, 404] {
        let mut h = with(vec![days(7)]);
        show(&mut h, 7);
        h.server().data.lock().unwrap().next.push_back((status, "{}".into()));
        h.w.ballots();
        assert_eq!(gone(&h), [7], "{status}");
    }
}

/// The poll of a whole company, ended: who voted for what is longer than what is read. It is shown
/// with its counts and the first names, cut, so that no vote goes from here.
#[test]
fn a_poll_longer_than_what_is_read_is_shown_cut() {
    let votes = (0..6_000).map(|n| (format!("someone{n:0>80}"), vec![1])).collect();
    let mut h = with(vec![FakePoll { closed: true, votes, ..days(7) }]);
    show(&mut h, 7);
    h.settle();
    let events = h.take();
    let Some(Event::Poll { poll: p, .. }) = events.iter().find(|e| matches!(e, Event::Poll { .. } | Event::PollGone { .. })) else {
        panic!("{events:?}")
    };
    assert!(p.cut && p.closed && !p.votable());
    assert_eq!((p.options.len(), p.votes.clone(), p.voters), (3, Some(vec![0, 6_000, 0]), Some(6_000)));
    assert!((4_000..=POLL_NAMES).contains(&p.details.len()), "the first ones: {}", p.details.len());
    // Cut among its answers: those that came, and no count.
    let long = format!(r#"{{"ocs":{{"meta":{{}},"data":{{"id":7,"question":"q","options":["a","{}"]}}}}}}"#, "b".repeat(POLL_BODY));
    h.advance(4);
    show(&mut h, 7);
    h.server().data.lock().unwrap().next.push_back((200, long));
    h.w.ballots();
    let p = told(&h).remove(0);
    assert_eq!((p.cut, p.options, p.votes), (true, vec!["a".to_string()], None));
}

// ---- in the messages ----

fn page(messages: Vec<Value>) -> super::super::messages::Read {
    read_of(json!({"ocs": {"meta": {}, "data": messages}}).to_string().as_bytes(), ROOM).unwrap()
}

/// A vote and an end name their poll whatever type its object has.
#[test]
fn a_page_says_which_polls_changed() {
    let change = |id: i64, system: &str, poll: Value| {
        json!({"id": id, "message": "…", "messageType": "system", "systemMessage": system,
            "messageParameters": {"poll": {"type": "talk-poll-voted", "id": poll, "name": "Which day?"}}})
    };
    let read = page(vec![
        change(1, "poll_voted", json!("7")),
        change(2, "poll_voted", json!(8)),
        change(3, "poll_closed", json!("7")),
        change(4, "call_started", json!("9")),
        change(5, "poll_voted", json!("../9")),
        change(6, "poll_voted", json!(-9)),
        json!({"id": 7, "message": "", "systemMessage": "poll_voted", "messageParameters": []}),
    ]);
    assert_eq!(read.polls, [7, 8]);
    assert!(read.messages.iter().all(|m| !["1", "2"].contains(&m.id.as_str())), "a vote is no line");
    let many = page((1..=200).map(|n| change(n, "poll_voted", json!(n))).collect()).polls;
    assert_eq!((many.len(), many[0]), (POLLS_KEPT, 200), "the newest");
}

/// A poll shared is someone's message, even said by the server as a system one.
#[test]
fn a_poll_shared_is_a_message_however_it_is_named() {
    for system in ["", "object_shared"] {
        let m = page(vec![json!({"id": 5, "message": "{object}", "systemMessage": system,
            "messageParameters": {"object": {"type": "talk-poll", "id": 7, "name": "Which day?"}}})])
        .messages
        .remove(0);
        assert_eq!((m.kind, m.attachments), (MessageKind::Message, vec![Attachment::Poll { id: "7".into(), question: "Which day?".into() }]));
    }
    let ended = json!({"id": 5, "message": "Bob ended {poll}", "systemMessage": "poll_closed",
        "messageParameters": {"poll": {"type": "talk-poll", "id": "7", "name": "Which day?"}}});
    let m = page(vec![ended]).messages.remove(0);
    assert_eq!((m.kind, m.body.plain()), (MessageKind::System, "Bob ended Which day?".to_string()));
}

#[test]
fn an_answer_to_a_poll_quotes_its_question() {
    let object = json!({"object": {"type": "talk-poll", "id": "7", "name": "Which day?"}});
    let m =
        page(vec![json!({"id": 5, "message": "Monday", "parent": {"id": 4, "message": "{object}", "messageParameters": object}})]).messages.remove(0);
    assert_eq!(m.quoted.map(|q| q.line).as_deref(), Some("Which day?"));
}

/// What the server says a voice message is; a sound shared as any file is a sound, not a voice.
#[test]
fn a_voice_message_and_a_sound_are_told() {
    let sound = |voice: bool, mime: &str| {
        let parameters = json!({"file": {"type": "file", "id": "9", "name": "Talk recording.mp3", "path": "Talk/a.mp3", "mimetype": mime}});
        let mut h = with(vec![]);
        let m = Message { voice, parameters, ..Message::said(4, "bob", "{file}") };
        h.server().data.lock().unwrap().chat.rooms[0].messages.push(m);
        h.advance(2);
        h.settle();
        let events = h.take();
        let news = events.iter().find_map(|e| if let Event::News { messages, .. } = e { messages[0].attachments.first() } else { None });
        match news {
            Some(Attachment::Shared { audio, voice, .. }) => (*audio, *voice),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(sound(true, "audio/mpeg"), (true, true));
    assert_eq!(sound(true, "application/octet-stream"), (true, true));
    assert_eq!(sound(false, "audio/wav"), (true, false));
    assert_eq!(sound(false, "video/mp4"), (false, false));
}

/// A poll goes in its thread or nowhere: a thread that can't be one isn't let go for the conversation,
/// and a making without an answer isn't made again there either.
#[test]
fn a_poll_never_leaves_its_thread_for_the_conversation() {
    let mut r = room(ROOM, 1..=3);
    r.messages[2].thread = 3;
    r.threads.push(crate::fake_nextcloud::FakeThread::new(3, "Roof"));
    let mut h = opened(r, vec![]);
    let make = |h: &mut Harness, thread: i64| {
        let place = quatrelle_model::pim::talk::Place { thread: Some(thread), reply_to: Some(2), ..Default::default() };
        h.job(Job::MakePoll { account: ACCOUNT.into(), room: ROOM.into(), ask: 1, poll: new_poll(), place });
        done(h, 1)
    };
    let there = |h: &Harness| -> Vec<i64> {
        h.server().data.lock().unwrap().chat.rooms[0].messages.iter().filter(|m| m.id > 1_000).map(|m| m.thread).collect()
    };
    for thread in [0, -3, 2] {
        assert_eq!(make(&mut h, thread).as_deref(), Some(quatrelle_model::pim::talk::THREAD_GONE), "{thread}");
    }
    assert!(there(&h).is_empty());
    assert_eq!(make(&mut h, 3), None);
    elsewhere(&h, |c| c.polls.lose_next = true);
    assert_eq!(make(&mut h, 3).as_deref(), Some(POLL_MAYBE));
    h.advance(31);
    h.settle();
    assert_eq!(there(&h), [3, 3], "made once each");
}
