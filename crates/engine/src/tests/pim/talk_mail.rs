// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Talk and mail. A conversation made for a customer opens a mail with its link,
//! a mail received is answered by Talk (the room takes the subject's name, the link goes above
//! the quote), the open conversation's link goes in a new mail, and nothing is ever sent.

use quatrelle_model::pim::talk::{self, TalkCreated};

use super::talk_chats::{event, nextcloud, started, talk_jobs};
use super::*;
use crate::Module;

const LINK: &str = "https://cloud.example.org/call/pl4ns";

fn created(s: &mut Session, ask: u64, result: Result<TalkCreated, String>) {
    s.apply(event(talk::Event::Created { account: "sample".into(), ask, created: result }));
}

fn made(token: &str, name: &str) -> Result<TalkCreated, String> {
    Ok(TalkCreated { token: token.into(), name: name.into(), link: String::new() })
}

fn sent_nothing(s: &mut Session) {
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })), "nothing is sent");
}

#[test]
fn a_new_conversation_opens_a_new_mail_with_its_link() {
    let mut s = started("talk-mail-new");
    let ask = s.run("talk.newWithMail", &json!({"name": "Roof quote"})).unwrap()["ask"].as_u64().unwrap();
    assert!(s.compose.is_none(), "the mail waits for the room");
    let jobs = talk_jobs(&mut s);
    assert_eq!(jobs, [talk::Job::Create { account: "sample".into(), ask, name: "Roof quote".into() }]);
    created(&mut s, ask, made("pl4ns", "Roof quote"));
    let c = s.compose.clone().expect("a mail opens");
    assert!(c.body.starts_with(&format!("Let's continue this conversation on Talk:\n{LINK}")), "{:?}", c.body);
    assert_eq!(c.subject, "Roof quote");
    assert!(c.mode.is_none(), "a new mail");
    assert_eq!(s.module, Module::Mail, "the module stays");
    assert!(s.take_talk_created().is_none());
    assert!(s.talk_chats.open.is_none());
    sent_nothing(&mut s);
    done(s);
}

#[test]
fn the_sentence_is_the_one_given() {
    let mut s = started("talk-mail-intro");
    let ask = s.run("talk.newWithMail", &json!({"name": "Plans", "intro": "Reprenons ici :\nsur Talk"})).unwrap()["ask"].as_u64().unwrap();
    created(&mut s, ask, made("pl4ns", "Plans"));
    assert!(s.compose.as_ref().unwrap().body.starts_with(&format!("Reprenons ici : sur Talk\n{LINK}")));
    done(s);
}

#[test]
fn a_failed_creation_opens_no_mail() {
    let mut s = started("talk-mail-fail");
    let ask = s.run("talk.newWithMail", &json!({"name": "Plans"})).unwrap()["ask"].as_u64().unwrap();
    created(&mut s, ask, Err("The server refused".into()));
    assert!(s.compose.is_none());
    assert_eq!(s.take_talk_error().as_deref(), Some("The server refused"));
    // The answer of an ask that was dropped is ignored; a second answer opens nothing.
    created(&mut s, ask, made("pl4ns", "Plans"));
    assert!(s.compose.is_none());
    done(s);
}

#[test]
fn reply_by_talk_names_the_room_after_the_subject() {
    let mut s = started("talk-mail-name");
    let k = key_of(&s, "Your proof for the festival poster is ready");
    s.run("list.open", &k).unwrap();
    s.run("mail.editSubject", &json!({"subject": "RE: AW: Roof quote"})).unwrap();
    s.take_jobs();
    s.run("talk.replyByTalk", &json!({})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::Create { name, .. }] if name == "Roof quote"), "{jobs:?}");
    // A long subject (the edit itself keeps it short) never gives a name past a room's longest.
    let long = format!("Re: {}", "x".repeat(400));
    s.run("mail.editSubject", &json!({"subject": long})).unwrap();
    s.run("talk.replyByTalk", &json!({})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [talk::Job::Create { name, .. }] if (1..=talk::MAX_NAME).contains(&name.chars().count()) && !name.starts_with("Re")),
        "{:?}",
        jobs.iter()
            .map(|j| match j {
                talk::Job::Create { name, .. } => name.chars().count(),
                _ => 0,
            })
            .collect::<Vec<_>>()
    );
    // No subject: the name given for it.
    s.run("mail.editSubject", &json!({"subject": "Re:"})).unwrap();
    s.run("talk.replyByTalk", &json!({"untitled": "Untitled"})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::Create { name, .. }] if name == "Untitled"), "{jobs:?}");
    done(s);
}

#[test]
fn reply_by_talk_opens_the_reply_with_the_link_on_top() {
    let mut s = started("talk-mail-reply");
    let k = key_of(&s, "Your proof for the festival poster is ready");
    s.run("list.open", &k).unwrap();
    let ask = s.run("talk.replyByTalk", &json!({})).unwrap()["ask"].as_u64().unwrap();
    assert!(s.compose.is_none());
    // Another message read while the room is being made: the reply is still to the first.
    let other = key_of(&s, &s.list.iter().find(|m| m.subject != "Your proof for the festival poster is ready").unwrap().subject.clone());
    let _ = s.run("list.open", &other);
    s.compose = None;
    created(&mut s, ask, made("pl4ns", "Your proof for the festival poster is ready"));
    let c = s.compose.clone().expect("the reply opens");
    assert_eq!(c.subject, "Re: Your proof for the festival poster is ready");
    assert!(c.mode.is_some() && c.source.is_some(), "a reply to that message");
    assert!(c.to.contains("orders@printshop.example"));
    let top = format!("Let's continue this conversation on Talk:\n{LINK}\n");
    assert!(c.body.starts_with(&top), "{:?}", c.body);
    let at = c.body.find("From: Print Shop").expect("the quote");
    assert!(c.body.find(LINK).unwrap() < at, "above the quote");
    assert!(c.quote.is_some() || c.body.contains("The proof for order 4471"));
    sent_nothing(&mut s);
    done(s);
}

#[test]
fn the_open_conversation_is_sent_by_mail() {
    let mut s = started("talk-mail-link");
    assert!(s.run("talk.mailLink", &json!({})).is_err(), "no room open");
    s.run("talk.open", &json!({"chat": talk::row_id("sample", "r2")})).unwrap();
    s.run("talk.mailLink", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.starts_with("Let's continue this conversation on Talk:\nhttps://cloud.example.org/call/r2"), "{:?}", c.body);
    assert_eq!(c.subject, "Budget");
    sent_nothing(&mut s);
    done(s);
}

#[test]
fn without_talk_the_commands_are_not_available() {
    let mut s = sample_session("talk-mail-none");
    for id in ["talk.newWithMail", "talk.replyByTalk", "talk.mailLink"] {
        let r = s.run(id, &json!({"name": "x"}));
        assert!(matches!(&r, Err(CmdError::Disabled(why)) if !why.is_empty()), "{id} says why: {r:?}");
    }
    // A server that doesn't chat: the same.
    nextcloud(&mut s, "sample", false);
    assert!(s.run("talk.newWithMail", &json!({"name": "x"})).is_err());
    done(s);
}

#[test]
fn junk_params_do_not_panic() {
    let mut s = started("talk-mail-junk");
    for params in
        [json!({}), json!({"name": 3}), json!({"name": "\u{7}"}), json!({"name": "a", "account": "nobody"}), json!({"intro": [1], "name": "a"})]
    {
        let _ = s.run("talk.newWithMail", &params);
        let _ = s.run("talk.replyByTalk", &params);
        let _ = s.run("talk.mailLink", &params);
    }
    done(s);
}
