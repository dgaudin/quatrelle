// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: messages sent, what is shown of them, sent again or let go, and what is refused.

use quatrelle_model::pim::teams::{OUTBOX_CHAT_MAX, Part};
use quatrelle_model::pim::webex::assumed;

use super::*;
use crate::{TEAMS_LEFT, TEAMS_TOO_MANY, WEBEX_MAY_BE_THERE, WEBEX_MODERATORS, WEBEX_TOO_LONG};

/// Three files and a text are three messages, the text with the last, each an answer to the same one.
#[test]
fn files_go_one_by_one_and_the_text_with_the_last() {
    let mut s = writing("webex-write-send-files");
    let files = json!(["/tmp/a.pdf", "/tmp/b.pdf"]);
    let said =
        run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Voici", "files": files, "pictures": ["/tmp/c.png"], "replyTo": THEIRS})).unwrap();
    let jobs = asked(&mut s);
    let sent: Vec<_> = jobs
        .iter()
        .map(|j| match j {
            Asked::Send { chat, local, text, reply_to, file } => {
                assert_eq!((chat.as_str(), reply_to.as_deref()), (ROOF, Some(THEIRS)));
                (local.clone(), text.body.plain(), file.clone())
            }
            other => panic!("{other:?}"),
        })
        .collect();
    let locals: Vec<String> = serde_json::from_value(said["locals"].clone()).unwrap();
    let file = |p: &str| Some(Part::File { path: p.into() });
    let expected = [("", file("/tmp/a.pdf")), ("", file("/tmp/b.pdf")), ("Voici", Some(Part::Picture { path: "/tmp/c.png".into() }))];
    assert_eq!(sent.len(), 3);
    for ((local, text, part), ((wanted, wanted_part), given)) in sent.iter().zip(expected.iter().zip(&locals)) {
        assert_eq!((text.as_str(), part, local), (*wanted, wanted_part, given));
    }
    // Shown at once, by the files' names.
    let shown: Vec<_> = s.webex_chats.outgoing.iter().map(|o| (o.seq, o.parts[0].name.as_str(), o.state.clone())).collect();
    assert_eq!(shown, [(0, "a.pdf", OutState::Waiting), (0, "b.pdf", OutState::Waiting), (0, "c.png", OutState::Waiting)]);
    assert_eq!(s.webex_chats.unsent, 3);
    done(s);
}

/// An answer to an answer goes under the first message of its thread, which the window needn't have.
#[test]
fn an_answer_goes_under_the_first_message() {
    let mut s = writing("webex-write-send-reply");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Parfait", "replyTo": REPLY})).unwrap();
    assert!(matches!(&asked(&mut s)[..], [Asked::Send { reply_to: Some(root), .. }] if root == "Um9vdA"));
    s.webex_chats.window[1].deleted = Some(9);
    for gone in [THEIRS, "TTk"] {
        assert!(matches!(run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x", "replyTo": gone})), Err(CmdError::Disabled(_))), "{gone}");
    }
    // Nor a message of a space that isn't open.
    assert!(run(&mut s, "webex.send", json!({"chat": GARDEN, "text": "x", "replyTo": MINE})).is_err());
    assert_eq!(asked(&mut s), []);
    done(s);
}

/// A space reserved to its moderators, one left, one unreadable: nothing goes, and it is said why.
#[test]
fn a_space_one_cant_write_in_is_refused() {
    let mut s = writing("webex-write-send-reserved");
    let send = |s: &mut Session, chat: &str| run(s, "webex.send", json!({"chat": chat, "text": "x"}));
    s.webex_chats.may_write = MayWrite::Moderators;
    assert_eq!(send(&mut s, ROOF), disabled(WEBEX_MODERATORS));
    for may in [MayWrite::ReadOnly, MayWrite::Unreadable] {
        s.webex_chats.may_write = may;
        assert!(matches!(send(&mut s, ROOF), Err(CmdError::Disabled(_))), "{may:?}");
    }
    s.webex_chats.rows.iter_mut().for_each(|r| r.unreadable = r.id == GARDEN);
    assert!(matches!(send(&mut s, GARDEN), Err(CmdError::Disabled(_))));
    s.webex_chats.rows.iter_mut().for_each(|r| r.left = true);
    assert_eq!(send(&mut s, GARDEN), disabled(TEAMS_LEFT));
    assert_eq!((asked(&mut s), s.webex_chats.outgoing.len()), (vec![], 0));
    done(s);
}

/// Only a member of the open space is mentioned, by their exact id, and everyone only in a group.
#[test]
fn only_a_member_is_mentioned() {
    let mut s = writing("webex-write-send-mentions");
    let send = |s: &mut Session, chat: &str, id: &str| run(s, "webex.send", json!({"chat": chat, "text": "Bruno vient", "mentions": [[0, 5, id]]}));
    let other_case = BRUNO.to_ascii_lowercase();
    for (chat, id) in [(ROOF, "S29tZW9uZQ"), (ROOF, other_case.as_str()), (GARDEN, BRUNO), (GARDEN, "all"), (DIRECT, "all")] {
        assert_eq!(send(&mut s, chat, id), refused("a mention names a member of the conversation"), "{chat} {id}");
    }
    assert!(run(&mut s, "webex.send", json!({"chat": ROOF, "text": "a\nb", "mentions": [[0, 3, BRUNO]]})).is_err(), "a name is on one line");
    assert_eq!(asked(&mut s), []);
    for id in [BRUNO, assumed::EVERYONE] {
        send(&mut s, ROOF, id).unwrap();
        let jobs = asked(&mut s);
        let [Asked::Send { text, .. }] = &jobs[..] else { panic!("{jobs:?}") };
        assert_eq!(text.mentions.iter().map(|m| (m.text.as_str(), m.user_id.as_deref())).collect::<Vec<_>>(), [("Bruno", Some(id))]);
    }
    s.webex_show(Some(DIRECT.into()));
    assert!(send(&mut s, DIRECT, "all").is_err(), "nobody is everyone in a conversation of two");
    done(s);
}

/// What is typed that looks like a mention tells nobody: it carries none.
#[test]
fn a_mention_typed_is_words() {
    let mut s = writing("webex-write-send-typed");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "<@all> *venez*"})).unwrap();
    let jobs = asked(&mut s);
    assert!(matches!(&jobs[..], [Asked::Send { text, .. }] if text.mentions.is_empty() && text.body.plain() == "<@all> *venez*"), "{jobs:?}");
    done(s);
}

/// Too long, nothing, too many files, a path that isn't one, too many waiting: all of it goes or none.
#[test]
fn what_cant_go_changes_nothing() {
    let mut s = writing("webex-write-send-caps");
    let long = "é".repeat(assumed::LONGEST);
    assert_eq!(run(&mut s, "webex.send", json!({"chat": ROOF, "text": long})), refused(WEBEX_TOO_LONG));
    let many: Vec<String> = (0..11).map(|n| format!("/tmp/{n}")).collect();
    for files in [json!(many), json!(["plan.pdf"]), json!(["/tmp/a\nb"]), json!(["/tmp/a", ".."])] {
        assert!(matches!(run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x", "files": files})), Err(CmdError::Params(_))), "{files}");
    }
    assert_eq!((asked(&mut s), s.webex_chats.outgoing.len()), (vec![], 0));
    for _ in 1..OUTBOX_CHAT_MAX {
        run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x"})).unwrap();
    }
    asked(&mut s);
    assert_eq!(run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x", "files": ["/tmp/a", "/tmp/b"]})), disabled(TEAMS_TOO_MANY));
    assert_eq!(asked(&mut s), [], "not even the first");
    run(&mut s, "webex.send", json!({"chat": GARDEN, "text": "x"})).unwrap();
    assert_eq!((s.webex_chats.outgoing.len(), s.webex_chats.unsent), (OUTBOX_CHAT_MAX - 1, 50));
    done(s);
}

/// What the worker lists takes the place of what was shown at once, and goes when it does.
#[test]
fn the_outbox_takes_over() {
    let mut s = writing("webex-write-send-outbox");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "un"})).unwrap();
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "deux"})).unwrap();
    let [one, two] = &s.webex_chats.outgoing.clone()[..] else { panic!() };
    // Said before the second was handed over: it stays shown.
    outbox(&mut s, vec![listed(one, OutState::Sending)]);
    assert_eq!((states(&s), s.webex_chats.unsent), (vec![OutState::Sending, OutState::Waiting], 2));
    outbox(&mut s, vec![listed(two, OutState::Waiting)]);
    assert_eq!(s.webex_chats.outgoing.iter().map(|o| (o.seq, o.body.plain())).collect::<Vec<_>>(), [(7, "deux".to_string())]);
    outbox(&mut s, vec![]);
    assert_eq!((states(&s), s.webex_chats.unsent), (vec![], 0));
    done(s);
}

/// What wasn't sent is sent again, or let go; what may be there is neither.
#[test]
fn sent_again_or_let_go() {
    let mut s = writing("webex-write-send-again");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "un"})).unwrap();
    let o = s.webex_chats.outgoing[0].clone();
    let local = json!({"local": o.local});
    assert_eq!(run(&mut s, "webex.discard", local.clone()), disabled(WEBEX_MAY_BE_THERE), "handed over, not listed yet");
    for state in [OutState::Sending, OutState::Uploading] {
        outbox(&mut s, vec![listed(&o, state)]);
        assert_eq!(run(&mut s, "webex.discard", local.clone()), disabled(WEBEX_MAY_BE_THERE));
        assert!(matches!(run(&mut s, "webex.retry", local.clone()), Err(CmdError::Disabled(_))));
    }
    asked(&mut s);
    outbox(&mut s, vec![listed(&o, not_sent(Unsent::Unconfirmed))]);
    run(&mut s, "webex.retry", local.clone()).unwrap();
    assert_eq!((asked(&mut s), states(&s)), (vec![Asked::Retry { local: o.local.clone() }], vec![OutState::Waiting]));
    assert!(run(&mut s, "webex.retry", local.clone()).is_err(), "once");
    run(&mut s, "webex.discard", local.clone()).unwrap();
    assert_eq!((asked(&mut s), states(&s), s.webex_chats.unsent), (vec![Asked::Discard { local: o.local.clone() }], vec![], 0));
    done(s);
}

/// Refused at the worker's door, a message stays, with its file, and the same one is handed over again.
#[test]
fn a_message_refused_at_the_door_is_kept() {
    let mut s = writing("webex-write-send-door");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "Le plan", "files": ["/tmp/plan.pdf"]})).unwrap();
    let job = asked(&mut s);
    let o = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![Outgoing { state: not_sent(Unsent::TooMany), parts: vec![], ..o.clone() }]);
    // It isn't in what the worker says next.
    outbox(&mut s, vec![]);
    assert_eq!((states(&s), s.webex_chats.outgoing[0].parts.clone()), (vec![not_sent(Unsent::TooMany)], o.parts.clone()));
    run(&mut s, "webex.retry", json!({"local": o.local})).unwrap();
    assert_eq!((asked(&mut s), states(&s)), (job, vec![OutState::Waiting]));
    outbox(&mut s, vec![Outgoing { state: not_sent(Unsent::TooMany), ..o.clone() }]);
    run(&mut s, "webex.discard", json!({"local": o.local})).unwrap();
    assert_eq!((asked(&mut s), states(&s)), (vec![Asked::Discard { local: o.local }], vec![]), "the worker holds it to be told");
    done(s);
}

/// What isn't sent in a space that isn't on screen is said, once.
#[test]
fn what_wasnt_sent_elsewhere_is_said_once() {
    let mut s = writing("webex-write-send-notice");
    s.module = Module::Webex;
    for chat in [ROOF, GARDEN] {
        run(&mut s, "webex.send", json!({"chat": chat, "text": "x"})).unwrap();
    }
    let failed: Vec<Outgoing> = s.webex_chats.writing.handed().map(|o| listed(o, not_sent(Unsent::Refused))).collect();
    let before = s.notices.len();
    outbox(&mut s, failed.clone());
    outbox(&mut s, failed);
    let said: Vec<&str> = s.notices.iter().skip(before).map(|n| n.text.as_str()).collect();
    assert_eq!(said, ["A message to Garden wasn't sent"], "the roof's is on screen");
    done(s);
}

/// A space gone takes the changes to its messages with it, and nothing of what was written there.
#[test]
fn a_space_gone_takes_the_changes_alone() {
    let mut s = writing("webex-write-send-gone");
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x"})).unwrap();
    run(&mut s, "webex.delete", json!({"chat": ROOF, "message": MINE})).unwrap();
    says(&mut s, Said::Gone { chat: ROOF.into() });
    assert_eq!((s.webex_chats.unsent, s.webex_chats.writing.handed().count()), (1, 1), "the message is counted still");
    done(s);
}

/// Sent from far back, the space is shown again at its newest.
#[test]
fn sending_comes_back_to_the_newest() {
    let mut s = writing("webex-write-send-newest");
    s.webex_chats.newer_left_out = true;
    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "x"})).unwrap();
    let jobs = asked(&mut s);
    assert!(matches!(&jobs[..], [Asked::Open { .. }, Asked::Send { .. }]), "{jobs:?}");
    assert_eq!(states(&s), [OutState::Waiting]);
    done(s);
}
