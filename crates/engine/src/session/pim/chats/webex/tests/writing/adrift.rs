// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: nothing written is lost without a word: what no row leads to is shown, what isn't sent is
//! counted where it is, what closing, signing out or another sign-in would lose is said.

use quatrelle_model::pim::webex::{DirectTo, First};

use super::*;
use crate::{AgentTalkDoes, AgentTalkSaid, WebexStarting};

/// The first message to Bruno, as the outbox lists it, in `state`.
fn first(state: OutState) -> Said {
    let o = Outgoing { seq: 3, local: "webex-9".into(), body: teams_text("On se voit demain ?"), state, ..Outgoing::default() };
    let whom = First { local: o.local.clone(), name: "Bruno\nExemple".into(), address: "bruno@studio.example".into() };
    Said::Outbox { outgoing: vec![o], firsts: vec![whom] }
}

fn notices(s: &Session) -> Vec<String> {
    s.notices.iter().map(|n| n.text.clone()).collect()
}

/// The first message of a conversation whose answer was lost, read back by the next start: it is shown,
/// with for whom it is, and can be sent again or let go.
#[test]
fn a_first_message_not_confirmed_is_shown_and_can_be_sent_again() {
    let mut s = writing("webex-adrift-first");
    says(&mut s, first(OutState::Sending));
    let c = &s.webex_chats;
    assert_eq!((c.adrift.len(), c.outgoing.len(), c.unsent, c.first("webex-9").unwrap().name.as_str()), (1, 0, 1, "Bruno Exemple"));
    assert!(matches!(run(&mut s, "webex.retry", json!({"local": "webex-9"})), Err(CmdError::Disabled(_))), "it is going");
    assert!(matches!(run(&mut s, "webex.discard", json!({"local": "webex-9"})), Err(CmdError::Disabled(_))), "it may be there");
    s.webex_chats.background = true;
    says(&mut s, first(not_sent(Unsent::Unconfirmed)));
    assert_eq!(notices(&s).last().unwrap(), "A message to Bruno Exemple isn't confirmed: it may be in Webex");
    run(&mut s, "webex.retry", json!({"local": "webex-9"})).unwrap();
    assert_eq!((asked(&mut s), s.webex_chats.adrift[0].state.clone()), (vec![Asked::Retry { local: "webex-9".into() }], OutState::Waiting));
    says(&mut s, first(not_sent(Unsent::Unconfirmed)));
    run(&mut s, "webex.discard", json!({"local": "webex-9"})).unwrap();
    assert_eq!((asked(&mut s), s.webex_chats.adrift.len(), s.webex_chats.unsent), (vec![Asked::Discard { local: "webex-9".into() }], 0, 0));
    done(s);
}

/// What an agent would do of it says for whom it is; for nobody known, it can't be allowed.
#[test]
fn an_agent_is_asked_for_whom_a_first_message_is() {
    let mut s = writing("webex-adrift-agent");
    says(&mut s, first(not_sent(Unsent::Unconfirmed)));
    let said = s.agent_talk("webex.retry", &json!({"local": "webex-9"})).unwrap().said;
    let whom = |a: &AgentTalkSaid| matches!(a, AgentTalkSaid::Who { name, id, .. } if name == "Bruno Exemple" && id == "bruno@studio.example");
    assert!(said.iter().any(whom) && said.contains(&AgentTalkSaid::Text("On se voit demain ?".into())), "{said:?}");
    assert!(said.contains(&AgentTalkSaid::Does(AgentTalkDoes::MayBeInWebex)) && !said.iter().any(|a| matches!(a, AgentTalkSaid::Unknown(_))));
    let Said::Outbox { outgoing, .. } = first(not_sent(Unsent::Unconfirmed)) else { return };
    says(&mut s, Said::Outbox { outgoing, firsts: vec![First { local: "webex-9".into(), ..First::default() }] });
    let said = s.agent_talk("webex.retry", &json!({"local": "webex-9"})).unwrap().said;
    assert!(said.iter().any(|a| matches!(a, AgentTalkSaid::Unknown(_))), "{said:?}");
    done(s);
}

/// A space is gone: what was written there stays, to be copied or let go, and isn't sent anywhere.
#[test]
fn what_was_written_in_a_space_gone_stays_to_be_read() {
    let mut s = writing("webex-adrift-gone");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Bonjour"})).unwrap();
    run(&mut s, "webex.edit", json!({"chat": ROOF, "message": MINE, "text": "Qui vient demain ?"})).unwrap();
    let going = s.webex_chats.outgoing[0].clone();
    asked(&mut s);
    says(&mut s, Said::Gone { chat: ROOF.into() });
    let words = |s: &Session| s.webex_chats.adrift.iter().map(|o| o.body.plain()).collect::<Vec<_>>();
    assert_eq!((words(&s), s.webex_chats.unsent, s.webex_chats.outgoing.len()), (vec!["Bonjour".to_string()], 1, 0), "the edit means nothing now");
    outbox(&mut s, vec![listed(&going, not_sent(Unsent::Left))]);
    assert_eq!(words(&s), ["Bonjour"]);
    assert_eq!(run(&mut s, "webex.retry", json!({"local": going.local})), disabled(crate::session::pim::chats::TEAMS_LEFT));
    // Listed again, it has its own back.
    says(&mut s, Said::Chats { rows: vec![row(ROOF, "Roof")], whole: false });
    assert_eq!((words(&s).len(), s.webex_not_sent_in().iter().map(|(r, n)| (r.id.as_str(), *n)).collect::<Vec<_>>()), (0, vec![(ROOF, 1)]));
    s.webex_show(Some(ROOF.into()));
    assert_eq!((s.webex_not_sent_in().len(), s.webex_chats.outgoing.len()), (0, 1), "the open one says it itself");
    run(&mut s, "webex.discard", json!({"local": going.local})).unwrap();
    assert_eq!((words(&s).len(), s.webex_chats.unsent), (0, 0));
    done(s);
}

/// How many messages wait is known while the chat is off, its copy kept: signing out says it then too.
#[test]
fn what_waits_is_counted_while_it_is_off() {
    let mut s = writing("webex-adrift-off");
    for words in ["un", "deux"] {
        run(&mut s, "webex.send", json!({"chat": ROOF, "text": words})).unwrap();
    }
    assert_eq!(s.webex_unsent(), 2);
    run(&mut s, "webex.chat", json!({"on": false})).unwrap();
    assert_eq!((s.webex_unsent(), s.prefs.webex_chat.waiting, s.webex_chats.unsent), (2, 2, 0));
    let said = s.agent_talk("webex.signOut", &json!({})).unwrap().said;
    assert!(said.contains(&AgentTalkSaid::Does(AgentTalkDoes::Loses(2))), "{said:?}");
    // On again, it is so until the worker says what there is.
    run(&mut s, "webex.chat", json!({"on": true})).unwrap();
    assert_eq!(s.webex_unsent(), 2);
    outbox(&mut s, vec![]);
    assert_eq!((s.webex_unsent(), s.prefs.webex_chat.waiting), (0, 0));
    // Nothing is left to count once the copy is gone.
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "trois"})).unwrap_err();
    says(&mut s, first(OutState::Waiting));
    run(&mut s, "webex.chat", json!({"on": false, "deleteCopy": true})).unwrap();
    assert_eq!((s.webex_unsent(), s.prefs.webex_chat.waiting), (0, 0));
    done(s);
}

/// A message to the roof's space, refused at the worker's door: in memory alone.
fn refused_there(s: &mut Session, words: &str) {
    run(s, "webex.send", json!({"chat": ROOF, "text": words})).unwrap();
    let going = s.webex_chats.writing.handed().last().unwrap().clone();
    let kept = s.webex_chats.reading.outbox.clone();
    outbox(s, kept.into_iter().chain([Outgoing { state: not_sent(Unsent::FileGone), ..going }]).collect());
}

/// What the worker never took isn't in the copy: the question says it apart, as lost whatever becomes of
/// the copy, and it isn't counted among what the copy keeps.
#[test]
fn what_isnt_in_the_copy_is_counted_apart() {
    let mut s = writing("webex-adrift-apart");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Gardé"})).unwrap();
    let going = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![listed(&going, OutState::Waiting)]);
    refused_there(&mut s, "Perdu");
    assert_eq!((s.webex_unsent(), s.webex_in_copy(), s.webex_not_taken()), (2, 1, 1));
    let said = |s: &Session, p: Value| s.agent_talk("webex.chat", &p).unwrap().said;
    let does = AgentTalkSaid::Does;
    let off = said(&s, json!({"on": false}));
    assert!(off.contains(&does(AgentTalkDoes::LosesNotKept(1))) && !off.contains(&does(AgentTalkDoes::CopyDeleted)), "{off:?}");
    let all = said(&s, json!({"on": false, "deleteCopy": true}));
    assert!(all.contains(&does(AgentTalkDoes::Loses(2))) && !all.contains(&does(AgentTalkDoes::LosesNotKept(1))), "once: {all:?}");
    assert!(!said(&s, json!({"on": true})).contains(&does(AgentTalkDoes::LosesNotKept(1))));
    run(&mut s, "webex.chat", json!({"on": false})).unwrap();
    assert_eq!((s.webex_unsent(), s.prefs.webex_chat.waiting, s.webex_not_taken()), (1, 1, 0), "the copy has one");
    done(s);
}

/// The same person signs in again and the messaging isn't allowed any more: what was in memory alone is
/// said before it is lost, and is still there when it is allowed again.
#[test]
fn a_sign_in_without_the_messaging_says_what_it_would_lose() {
    let mut s = writing("webex-adrift-rights");
    refused_there(&mut s, "Bonjour");
    let meetings = || Event::WebexSignedIn { user: Some(me().address), me: None, error: None };
    s.apply(meetings());
    let told = "Webex messaging is no longer allowed: 1 message not sent is held in memory only. Allow it again before closing Quatrelle, or it will be lost";
    assert_eq!(notices(&s).last().map(String::as_str), Some(told));
    assert_eq!((s.webex_not_taken(), s.webex_unsent(), s.prefs.webex_chat.waiting), (1, 1, 0), "closing asks still");
    let before = s.notices.len();
    s.apply(meetings());
    assert_eq!(s.notices.len(), before, "once");
    s.apply(signed_in(Some(me())));
    says(&mut s, Said::Chats { rows: vec![ChatRow { members: 3, ..row(ROOF, "Roof") }], whole: true });
    outbox(&mut s, vec![]);
    s.webex_show(Some(ROOF.into()));
    assert_eq!(s.webex_chats.outgoing.iter().map(|o| o.body.plain()).collect::<Vec<_>>(), ["Bonjour"]);
    let local = s.webex_chats.outgoing[0].local.clone();
    asked(&mut s);
    run(&mut s, "webex.retry", json!({"local": local})).unwrap();
    assert!(matches!(&asked(&mut s)[..], [Asked::Send { .. }]));
    // Switched off instead, by the user's word: they were told, it goes.
    refused_there(&mut s, "Encore");
    s.apply(meetings());
    run(&mut s, "webex.chat", json!({"on": false})).unwrap();
    assert_eq!(s.webex_not_taken(), 0);
    done(s);
}

/// Someone else signs in: what the one before hadn't sent goes with their copy, under nobody's name, and it
/// is said; the same person again loses nothing, and nothing is said.
#[test]
fn what_someone_else_signing_in_loses_is_said() {
    let mut s = writing("webex-adrift-person");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Bonjour"})).unwrap();
    let before = s.notices.len();
    s.apply(signed_in(Some(me())));
    assert_eq!((s.webex_unsent(), s.notices.len()), (1, before));
    asked(&mut s);
    s.apply(signed_in(Some(karim())));
    let jobs = asked(&mut s);
    assert!(
        matches!(&jobs[..], [Asked::Stop { forget: true, me: who }, Asked::Start { me: now, .. }] if *who == me() && *now == karim()),
        "{jobs:?}"
    );
    assert_eq!(notices(&s).last().unwrap(), "Someone else signed in to Webex: 1 message ana@studio.example hadn't sent yet is deleted");
    let c = &s.webex_chats;
    assert_eq!((s.webex_unsent(), c.rows.len(), c.outgoing.len(), c.adrift.len()), (0, 0, 0, 0));
    done(s);
}

/// The sign-in is made again while a conversation is being begun, and while a file is: what the worker
/// answers then is taken, though it was asked under the start before. Not across people.
#[test]
fn an_answer_given_under_the_start_before_is_taken() {
    let mut s = writing("webex-adrift-runs");
    let begin = |s: &mut Session| {
        let said = run(s, "webex.startWith", json!({"address": "bruno@studio.example", "text": "Bonjour"})).unwrap();
        (said["creating"].as_str().unwrap().to_string(), s.webex_chats.run)
    };
    let (local, before) = begin(&mut s);
    s.apply(signed_in(Some(me())));
    assert!(s.webex_chats.run != before);
    s.apply(Event::WebexChat { run: before, event: Said::Status { status: Status::Offline, again: None } });
    assert_eq!(s.webex_chats.status, Status::default(), "nothing else of it is");
    s.apply(Event::WebexChat { run: before, event: Said::Started { local, result: Ok("Uk9PTTk".into()) } });
    assert_eq!((s.take_webex_started().as_deref(), s.webex_chats.starting.clone()), (Some("Uk9PTTk"), None));
    let (local, before) = begin(&mut s);
    s.apply(signed_in(Some(karim())));
    s.apply(Event::WebexChat { run: before, event: Said::Started { local, result: Ok("Uk9PTTk".into()) } });
    assert_eq!((s.take_webex_started(), s.webex_chats.starting.clone()), (None, None));
    done(s);
}

/// Closing asks first while the worker hasn't said that it has what was just written, a conversation being
/// begun among it; and says what it couldn't keep.
#[test]
fn closing_too_soon_would_lose_what_isnt_kept_yet() {
    let mut s = writing("webex-adrift-closing");
    assert_eq!((s.still_sending(), s.webex_not_taken()), (0, 0));
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Bonjour"})).unwrap();
    assert_eq!(s.still_sending(), 1);
    let going = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![listed(&going, OutState::Waiting)]);
    assert_eq!(s.still_sending(), 0, "on the disk, it goes at the next start");
    outbox(&mut s, vec![]);
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Encore"})).unwrap();
    let going = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![Outgoing { state: not_sent(Unsent::NotKept), ..going }]);
    assert_eq!((s.still_sending(), s.webex_not_taken(), states(&s)), (0, 1, vec![not_sent(Unsent::NotKept)]));
    run(&mut s, "webex.startWith", json!({"address": "bruno@studio.example", "text": "Bonjour"})).unwrap();
    assert_eq!(s.still_sending(), 1);
    assert!(matches!(s.webex_chats.starting, Some(WebexStarting::Waiting { .. })));
    done(s);
}

/// Hostile, or an address given to a new colleague: a conversation with someone else at the same address
/// isn't theirs.
#[test]
fn a_conversation_is_with_the_person_not_with_their_address() {
    let mut s = writing("webex-adrift-address");
    run(&mut s, "webex.people", json!({"query": "kar"})).unwrap();
    let ask = s.webex_chats.found.as_ref().unwrap().ask;
    let new = Person { id: BRUNO.into(), name: "Karim Nouveau".into(), address: karim().address, guest: false, ..Default::default() };
    says(&mut s, Said::People { ask, people: vec![new], failed: false });
    asked(&mut s);
    run(&mut s, "webex.startWith", json!({"person": BRUNO, "text": "Bienvenue"})).unwrap();
    let jobs = asked(&mut s);
    assert!(matches!(&jobs[..], [Asked::StartDirect { to: DirectTo::Person(id), .. }] if id == BRUNO), "{jobs:?}");
    done(s);
}
