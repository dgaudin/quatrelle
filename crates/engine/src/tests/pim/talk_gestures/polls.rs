// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: polls in the open Talk conversation (`talk.poll`, `talk.createPoll`, `talk.vote`,
//! `talk.closePoll`): what is asked of the worker, what is refused before anything is, and what
//! is taken of its answers.

use quatrelle_model::pim::talk::{
    NewPoll, POLL_CLOSED_ROOM, POLL_CUT, POLL_ENDED, POLL_GONE, POLL_MAYBE, POLL_NO_VOTE, POLL_NOT_HERE, POLL_NOT_YOURS, POLL_OFFLINE,
    POLL_OPTIONS_READ, POLLS_KEPT, TalkPoll,
};
use quatrelle_model::pim::teams::{Attachment, ChatKind, Status};

use super::*;
use crate::PollMaking;

/// The server's Talk with polls or without.
fn with_polls(s: &mut Session, polls: bool) {
    let c = NextcloudCaps { polls, ..caps(true, true, true) };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(c), error: None, token_user: None });
    s.take_jobs();
}

/// `r1` as the server lists it now, a group's.
fn listed(s: &mut Session, room: TalkRoom) {
    let room = TalkRoom { token: "r1".into(), name: "Agenda".into(), ..room };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![room], invitations: vec![], full: false }));
    s.take_jobs();
}

fn group() -> TalkRoom {
    TalkRoom { kind: ChatKind::Group, participant_type: 3, ..TalkRoom::default() }
}

/// A message that shows poll `poll`.
fn asking(id: i64, poll: i64) -> ChatMessage {
    ChatMessage { attachments: vec![Attachment::Poll { id: poll.to_string(), question: "Which day?".into() }], ..said(id, "bob", 1) }
}

/// Poll `id` of `by`, one answer of three.
fn poll(id: i64, by: &str) -> TalkPoll {
    TalkPoll {
        id,
        question: "Which day?".into(),
        options: vec!["Monday".into(), "Tuesday".into(), "Friday".into()],
        author: from(by),
        max_votes: 1,
        ..TalkPoll::default()
    }
}

fn says(s: &mut Session, poll: TalkPoll) {
    s.apply(event(talk::Event::Poll { account: "sample".into(), room: "r1".into(), poll }));
}

fn answers(s: &mut Session, ask: u64, error: Option<&str>) {
    s.apply(event(talk::Event::PollDone { account: "sample".into(), ask, error: error.map(str::to_string) }));
}

fn offline(s: &mut Session, off: bool) {
    let status = if off { Status::Offline } else { Status::UpToDate };
    s.apply(event(talk::Event::Status { account: "sample".into(), status }));
}

/// `r1` open, a group's on a server with polls, showing polls 7 and 8.
fn ready(name: &str) -> Session {
    let mut s = started(name);
    with_polls(&mut s, true);
    listed(&mut s, group());
    show(&mut s, vec![asking(1, 7), asking(2, 8)]);
    s
}

/// [`ready`], poll 7 (of `by`) read.
fn read(name: &str, by: &str) -> Session {
    let mut s = ready(name);
    s.run("talk.poll", &json!({"chat": chat(), "poll": "7"})).unwrap();
    says(&mut s, poll(7, by));
    s.take_jobs();
    s
}

fn vote(s: &mut Session, options: &[u32]) -> crate::CmdResult {
    s.run("talk.vote", &json!({"chat": chat(), "poll": "7", "options": options}))
}

fn end(s: &mut Session) -> crate::CmdResult {
    s.run("talk.closePoll", &json!({"chat": chat(), "poll": "7"}))
}

fn make(s: &mut Session) -> crate::CmdResult {
    s.run("talk.createPoll", &json!({"chat": chat(), "question": " Which day? ", "options": ["Monday", " Tuesday "], "anonymous": true}))
}

fn ask_poll(s: &mut Session, id: &str) -> crate::CmdResult {
    s.run("talk.poll", &json!({"chat": chat(), "poll": id}))
}

/// It was refused, `why` among what is said, and nothing was asked of the worker.
fn refused(s: &mut Session, r: crate::CmdResult, why: &str) {
    let said = r.expect_err(why).to_string();
    assert!(said.contains(why), "{said:?} doesn't say {why:?}");
    assert_eq!(talk_jobs(s), [], "{why}");
}

fn number(r: crate::CmdResult) -> u64 {
    r.unwrap()["ask"].as_u64().unwrap()
}

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nothing_is_asked_of_the_worker_for_junk() {
    let mut s = started("talk-polls-junk");
    s.run("talk.open", &json!({"chat": chat()})).unwrap();
    s.take_jobs();
    let many: Vec<String> = (0..21).map(|i| i.to_string()).collect();
    for (id, params) in [
        ("talk.poll", json!({"chat": chat(), "poll": "../7"})),
        ("talk.poll", json!({"chat": "r2@sample", "poll": "7"})),
        ("talk.createPoll", json!({"chat": chat(), "question": "Which day?", "options": ["Monday"]})),
        ("talk.createPoll", json!({"chat": chat(), "question": " ", "options": ["Monday", "Tuesday"]})),
        ("talk.createPoll", json!({"chat": chat(), "question": "Which day?", "options": many})),
        ("talk.vote", json!({"chat": chat(), "poll": "7", "options": [-1]})),
        ("talk.vote", json!({"chat": chat(), "poll": "7", "options": "0"})),
        ("talk.closePoll", json!({"chat": chat()})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

#[test]
fn a_poll_is_asked_once_and_taken_as_the_server_says_it() {
    let mut s = ready("talk-polls-read");
    assert_eq!(ask_poll(&mut s, "7").unwrap()["asked"], true);
    assert_eq!(talk_jobs(&mut s), [talk::Job::Poll { account: "sample".into(), room: "r1".into(), poll: 7 }]);
    assert_eq!(ask_poll(&mut s, "7").unwrap()["asked"], false, "its answer is waited for");
    assert_eq!(talk_jobs(&mut s), []);
    says(&mut s, poll(7, "bob"));
    let p = &s.talk_chats.polls;
    assert_eq!((p.known.get(&7), p.asked.is_empty(), p.asked_at.is_empty()), (Some(&poll(7, "bob")), true, true));
    // Someone voted: the worker says it again, nobody asked.
    says(&mut s, TalkPoll { voters: Some(4), ..poll(7, "bob") });
    assert_eq!(s.talk_chats.polls.known[&7].voters, Some(4));
    // An answer that never came is asked for again, a minute later.
    ask_poll(&mut s, "8").unwrap();
    s.set_clock(NOW + 59, 0);
    assert_eq!(ask_poll(&mut s, "8").unwrap()["asked"], false);
    s.set_clock(NOW + 60, 0);
    assert_eq!(ask_poll(&mut s, "8").unwrap()["asked"], true);
    done(s);
}

/// A poll nobody asked for, or of another conversation or account, isn't taken; nor is one read
/// that the window doesn't show.
#[test]
fn only_polls_the_window_shows_and_asked_for_are_taken() {
    let mut s = ready("talk-polls-foreign");
    let r = ask_poll(&mut s, "9");
    refused(&mut s, r, "isn't in the open conversation");
    says(&mut s, poll(8, "bob"));
    s.apply(event(talk::Event::PollGone { account: "sample".into(), room: "r1".into(), poll: 8 }));
    ask_poll(&mut s, "7").unwrap();
    for (account, room) in [("sample", "r2"), ("other", "r1")] {
        s.apply(event(talk::Event::Poll { account: account.into(), room: room.into(), poll: poll(7, "bob") }));
        s.apply(event(talk::Event::PollGone { account: account.into(), room: room.into(), poll: 7 }));
    }
    let p = &s.talk_chats.polls;
    assert!(p.known.is_empty() && p.gone.is_empty() && p.asked.contains(&7), "{p:?}");
    done(s);
}

/// What a poll holds past the model's bounds is let go, and one that isn't shown whole takes no
/// vote: it would replace a choice nobody sees.
#[test]
fn a_poll_past_the_bounds_is_cut_and_takes_no_vote() {
    let mut s = read("talk-polls-cut", "bob");
    let many: Vec<String> = (0..=POLL_OPTIONS_READ).map(|i| i.to_string()).collect();
    says(&mut s, TalkPoll { options: many, votes: Some(vec![1; 300]), details: vec![(0, from("eve")), (100, from("eve"))], ..poll(7, "bob") });
    let p = s.talk_chats.polls.known[&7].clone();
    assert_eq!((p.options.len(), p.votes.as_ref().map(Vec::len), p.details.len(), p.cut), (100, Some(100), 1, true));
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, POLL_CUT);
    says(&mut s, TalkPoll { mine: vec![1, 40], ..poll(7, "bob") });
    let p = s.talk_chats.polls.known[&7].clone();
    assert_eq!((p.mine, p.cut), (vec![1], true), "a vote of the user's for an answer that isn't there");
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, POLL_CUT);
    says(&mut s, TalkPoll { question: "a\n\u{202E}b".into(), ..poll(7, "bob") });
    assert_eq!(s.talk_chats.polls.known[&7].question, "a b");
    done(s);
}

/// A window that shows more polls than are kept settles on its newest: no two of them are asked
/// for in turns, whatever the order the window asks in.
#[test]
fn a_flood_of_polls_settles_on_the_newest() {
    let mut s = started("talk-polls-flood");
    with_polls(&mut s, true);
    listed(&mut s, group());
    let most = i64::try_from(POLLS_KEPT).unwrap();
    show(&mut s, (1..=most + 10).map(|i| asking(i, i)).collect());
    let mut asked = Vec::new();
    for _ in 0..3 {
        let mut n = 0;
        for i in 1..=most + 10 {
            if s.talk_chats.polls.known.contains_key(&i) {
                continue;
            }
            if ask_poll(&mut s, &i.to_string()).unwrap()["asked"] == true {
                n += 1;
                says(&mut s, poll(i, "bob"));
            }
            assert!(s.talk_chats.polls.known.len() <= POLLS_KEPT);
        }
        asked.push(n);
    }
    assert_eq!(asked, [most + 10, 0, 0]);
    assert_eq!(s.talk_chats.polls.known.keys().min(), Some(&11));
    // One the window no longer shows leaves its place, even a newer one.
    show(&mut s, vec![asking(1, 1)]);
    s.talk_chats.polls.known = (100..100 + most).map(|i| (i, poll(i, "bob"))).collect();
    assert_eq!(ask_poll(&mut s, "1").unwrap()["asked"], true);
    assert_eq!(s.talk_chats.polls.known.keys().min(), Some(&101));
    done(s);
}

#[test]
fn a_poll_is_made_once_and_how_it_went_is_said() {
    let mut s = ready("talk-polls-make");
    let ask = number(make(&mut s));
    let new = NewPoll { question: "Which day?".into(), options: vec!["Monday".into(), "Tuesday".into()], anonymous: true, multiple: false };
    assert_eq!(talk_jobs(&mut s), [talk::Job::MakePoll { account: "sample".into(), room: "r1".into(), ask, poll: new, place: Default::default() }]);
    assert_eq!(s.talk_chats.polls.making, Some(PollMaking::Waiting { ask }));
    answers(&mut s, ask + 1000, None);
    assert_eq!(s.talk_chats.polls.making, Some(PollMaking::Waiting { ask }), "another's answer");
    answers(&mut s, ask, None);
    assert_eq!(s.talk_chats.polls.making, Some(PollMaking::Made));
    // Its answer lost: said, and never asked again on its own.
    let ask = number(make(&mut s));
    talk_jobs(&mut s);
    answers(&mut s, ask, Some(POLL_MAYBE));
    assert_eq!(s.talk_chats.polls.making, Some(PollMaking::Failed { why: POLL_MAYBE.into() }));
    offline(&mut s, true);
    offline(&mut s, false);
    assert_eq!(talk_jobs(&mut s), []);
    // One refused before it goes says nothing of the one before.
    offline(&mut s, true);
    let r = make(&mut s);
    refused(&mut s, r, POLL_OFFLINE);
    assert_eq!(s.talk_chats.polls.making, None);
    done(s);
}

#[test]
fn a_poll_is_offered_only_where_one_can_be_made() {
    let mut s = ready("talk-polls-where");
    assert!(s.talk_can_poll(&chat()));
    assert!(!s.talk_can_poll(&row_id("sample", "nope")) && !s.talk_can_poll("junk"));
    offline(&mut s, true);
    assert!(s.talk_can_poll(&chat()), "offline, the making says why, the offer stays");
    offline(&mut s, false);
    for (room, why) in [
        (TalkRoom { kind: ChatKind::OneOnOne, ..group() }, POLL_NOT_HERE),
        (TalkRoom { kind: ChatKind::NoteToSelf, ..group() }, POLL_NOT_HERE),
        (TalkRoom { read_only: true, ..group() }, POLL_CLOSED_ROOM),
        (TalkRoom { lobby: true, ..group() }, POLL_CLOSED_ROOM),
    ] {
        listed(&mut s, room);
        assert!(!s.talk_can_poll(&chat()), "{why}");
        let r = make(&mut s);
        refused(&mut s, r, why);
    }
    // A waiting room doesn't hold its moderators.
    listed(&mut s, TalkRoom { lobby: true, participant_type: 2, ..group() });
    assert!(s.talk_can_poll(&chat()));
    listed(&mut s, group());
    with_polls(&mut s, false);
    assert!(!s.talk_can_poll(&chat()));
    let r = make(&mut s);
    refused(&mut s, r, "has no polls");
    let r = ask_poll(&mut s, "7");
    refused(&mut s, r, "has no polls");
    done(s);
}

#[test]
fn a_vote_goes_once_then_is_as_the_server_says() {
    let mut s = read("talk-polls-vote", "bob");
    let ask = number(vote(&mut s, &[2]));
    assert_eq!(talk_jobs(&mut s), [talk::Job::Vote { account: "sample".into(), room: "r1".into(), ask, poll: 7, options: vec![2] }]);
    assert_eq!(s.talk_chats.polls.changing.get(&7), Some(&ask));
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, "on its way");
    let r = end(&mut s);
    refused(&mut s, r, "on its way");
    // Someone else's vote seen meanwhile: this one is still waited for.
    says(&mut s, poll(7, "bob"));
    assert_eq!(s.talk_chats.polls.changing.get(&7), Some(&ask));
    answers(&mut s, ask, None);
    says(&mut s, TalkPoll { mine: vec![2], ..poll(7, "bob") });
    let p = &s.talk_chats.polls;
    assert!(p.changing.is_empty() && p.refused.is_empty() && p.known[&7].mine == [2]);
    // Taken back: a vote for nothing.
    let ask = number(vote(&mut s, &[]));
    assert!(matches!(talk_jobs(&mut s).as_slice(), [talk::Job::Vote { options, .. }] if options.is_empty()));
    // Refused: said until it is asked again.
    answers(&mut s, ask, Some(POLL_NO_VOTE));
    assert_eq!(s.talk_chats.polls.refused.get(&7).map(String::as_str), Some(POLL_NO_VOTE));
    vote(&mut s, &[1]).unwrap();
    assert!(s.talk_chats.polls.refused.is_empty());
    done(s);
}

#[test]
fn a_vote_is_refused_before_it_is_asked() {
    let mut s = read("talk-polls-vote-no", "bob");
    for junk in [&[3][..], &[0, 1], &[1, 1]] {
        let r = vote(&mut s, junk);
        refused(&mut s, r, "answers of the poll");
    }
    says(&mut s, TalkPoll { max_votes: 0, ..poll(7, "bob") });
    let ask = number(vote(&mut s, &[2, 0]));
    assert!(matches!(talk_jobs(&mut s).as_slice(), [talk::Job::Vote { options, .. }] if *options == [0, 2]), "several, where it takes them");
    answers(&mut s, ask, None);
    let r = s.run("talk.vote", &json!({"chat": chat(), "poll": "8", "options": [0]}));
    refused(&mut s, r, "read that poll first");
    offline(&mut s, true);
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, POLL_OFFLINE);
    assert_eq!(s.talk_chats.polls.refused.get(&7).map(String::as_str), Some(POLL_OFFLINE), "the poll says it");
    assert_eq!(ask_poll(&mut s, "8").unwrap()["asked"], false, "asked once the network is back");
    offline(&mut s, false);
    assert_eq!(ask_poll(&mut s, "8").unwrap()["asked"], true);
    s.take_jobs();
    for room in [TalkRoom { read_only: true, ..group() }, TalkRoom { lobby: true, ..group() }] {
        listed(&mut s, room);
        let r = vote(&mut s, &[0]);
        refused(&mut s, r, POLL_CLOSED_ROOM);
    }
    listed(&mut s, group());
    says(&mut s, TalkPoll { closed: true, ..poll(7, "bob") });
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, POLL_ENDED);
    done(s);
}

#[test]
fn only_its_author_or_a_moderator_ends_a_poll() {
    let mut s = read("talk-polls-end", "bob");
    assert!(!s.talk_can_end_poll(&chat(), &poll(7, "bob")));
    let r = end(&mut s);
    refused(&mut s, r, POLL_NOT_YOURS);
    // A guest who goes by the user's id isn't the user.
    let guest = TalkPoll { author: Sender::Guest { id: "ana".into(), name: "ana".into() }, ..poll(7, "bob") };
    assert!(!s.talk_can_end_poll(&chat(), &guest));
    // The user's own.
    assert!(s.talk_can_end_poll(&chat(), &poll(7, "ana")));
    says(&mut s, poll(7, "ana"));
    let ask = number(end(&mut s));
    assert_eq!(talk_jobs(&mut s), [talk::Job::ClosePoll { account: "sample".into(), room: "r1".into(), ask, poll: 7 }]);
    answers(&mut s, ask, Some(POLL_ENDED));
    assert_eq!(s.talk_chats.polls.refused.get(&7).map(String::as_str), Some(POLL_ENDED));
    // Another's, for a moderator; never in a read-only conversation, nor twice.
    says(&mut s, poll(7, "bob"));
    listed(&mut s, TalkRoom { participant_type: 2, read_only: true, ..group() });
    assert!(!s.talk_can_end_poll(&chat(), &poll(7, "bob")));
    let r = end(&mut s);
    refused(&mut s, r, POLL_CLOSED_ROOM);
    listed(&mut s, TalkRoom { participant_type: 2, ..group() });
    assert!(s.talk_can_end_poll(&chat(), &poll(7, "bob")));
    let ask = number(end(&mut s));
    talk_jobs(&mut s);
    answers(&mut s, ask, None);
    let ended = TalkPoll { closed: true, ..poll(7, "bob") };
    says(&mut s, ended.clone());
    assert!(!s.talk_can_end_poll(&chat(), &ended));
    let r = end(&mut s);
    refused(&mut s, r, POLL_ENDED);
    done(s);
}

#[test]
fn a_poll_gone_goes_back_to_its_question() {
    let mut s = read("talk-polls-gone", "bob");
    vote(&mut s, &[0]).unwrap();
    s.take_jobs();
    s.apply(event(talk::Event::PollGone { account: "sample".into(), room: "r1".into(), poll: 7 }));
    let p = &s.talk_chats.polls;
    assert!(p.known.is_empty() && p.changing.is_empty() && p.gone.contains(&7));
    assert_eq!(ask_poll(&mut s, "7").unwrap()["asked"], false);
    let r = vote(&mut s, &[0]);
    refused(&mut s, r, POLL_GONE);
    done(s);
}

/// Another conversation opened: nothing of the one left is kept, taken, or voted in.
#[test]
fn the_polls_go_with_their_conversation() {
    let mut s = read("talk-polls-left", "bob");
    let ask = number(vote(&mut s, &[0]));
    make(&mut s).unwrap();
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    s.take_jobs();
    answers(&mut s, ask, Some(POLL_NO_VOTE));
    says(&mut s, poll(7, "bob"));
    let p = &s.talk_chats.polls;
    assert!(p.known.is_empty() && p.changing.is_empty() && p.refused.is_empty() && p.making.is_none(), "{p:?}");
    for r in [vote(&mut s, &[0]), end(&mut s), make(&mut s), ask_poll(&mut s, "7")] {
        refused(&mut s, r, "isn't the open conversation");
    }
    done(s);
}
