// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what an agent's user is asked of files sent together, messages sent later, a
//! conversation's settings, one joined and the note to oneself: what happens, in words that need no
//! param to be read; whoever isn't told of it; and what changed since, which asks again.

use quatrelle_model::pim::talk::{ListedRoom, MentionAll, OpenTo, TalkLater};

use super::super::later;
use super::super::settings::r;
use super::*;
use crate::{AgentTalk, TalkListed};

fn asked(s: &Session, id: &str, v: serde_json::Value) -> AgentTalk {
    s.agent_talk(id, &v).unwrap_or_else(|| panic!("{id} has no words"))
}

fn says(a: &AgentTalk, what: &Said) -> bool {
    a.said.contains(what)
}

/// `r1` open with a message of Bob's that can be answered.
fn answering(name: &str) -> Session {
    let mut s = started(name);
    open(&mut s, "r1");
    let m = ChatMessage { replyable: true, ..message("r1", 5, user("bob", "Bob")) };
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages: vec![m], older: false, more_before: false }));
    s
}

#[test]
fn files_are_said_by_their_whole_paths_with_every_word_that_goes() {
    let s = answering("talk-asked-files");
    let long = format!("/home/ana/{}/plan.pdf", "a".repeat(900));
    let words = format!("The plan {}", "é".repeat(5_000));
    let params =
        json!({"chat": r("r1"), "paths": [long, "/home/ana/roof.jpg"], "text": words, "mentions": [[4, 8, "bob"]], "replyTo": "5", "silent": true});
    let a = asked(&s, "talk.sendFiles", params.clone());
    let files: Vec<&Said> = a.said.iter().filter(|x| matches!(x, Said::Field(Field::File, _))).collect();
    assert_eq!(files, [&Said::Field(Field::File, long.clone()), &Said::Field(Field::File, "/home/ana/roof.jpg".into())]);
    assert!(says(&a, &Said::Text(words.replacen("plan", "@\"bob\"", 1))), "whole, a mention by its id");
    assert!(says(&a, &Said::Does(Does::Silent)) && a.said.iter().any(|x| matches!(x, Said::Message { answered: true, .. })));
    assert!(a.named() && a.accounts == [ACCOUNT]);
    for k in params.as_object().unwrap().keys() {
        assert!(a.params.contains(&k.as_str()), "{k} is said");
    }
    // Without words nor silence, neither is said.
    let bare = asked(&s, "talk.sendFiles", json!({"chat": r("r1"), "paths": ["/home/ana/roof.jpg"]}));
    assert!(bare.named() && !bare.said.iter().any(|x| matches!(x, Said::Text(_) | Said::Does(_))), "{bare:?}");
    for bad in [
        json!({"chat": r("r1")}),
        json!({"chat": r("r1"), "paths": []}),
        json!({"chat": r("r1"), "paths": ["/a", 7]}),
        json!({"chat": r("r1"), "paths": ["/a"], "text": 7}),
        json!({"chat": r("r1"), "paths": ["/a"], "silent": "yes"}),
        json!({"chat": r("r2"), "paths": ["/a"]}),
    ] {
        assert!(!asked(&s, "talk.sendFiles", bad.clone()).named(), "{bad}");
    }
    done(s);
}

/// Whatever is sent without a word to anyone says so.
#[test]
fn whoever_isnt_told_is_said() {
    let s = answering("talk-asked-silent");
    for (id, v) in [
        ("talk.send", json!({"text": "Hello"})),
        ("talk.attach", json!({"chat": r("r1"), "path": "/home/ana/a"})),
        ("talk.sendVoice", json!({"chat": r("r1"), "path": "/home/ana/a.wav"})),
        ("talk.schedule", json!({"chat": r("r1"), "text": "Hello", "at": NOW + 60})),
    ] {
        assert!(!says(&asked(&s, id, v.clone()), &Said::Does(Does::Silent)), "{id}");
        let mut silent = v;
        silent["silent"] = json!(true);
        let a = asked(&s, id, silent);
        assert!(says(&a, &Said::Does(Does::Silent)) && a.params.contains(&"silent") && a.named(), "{id}: {a:?}");
    }
    done(s);
}

#[test]
fn a_message_sent_later_is_said_with_its_time_and_what_it_was() {
    let mut s = answering("talk-asked-later");
    let a = asked(&s, "talk.schedule", json!({"chat": r("r1"), "text": "Hello Bob", "mentions": [[6, 9, "bob"]], "at": NOW + 60, "replyTo": "5"}));
    assert!(a.named() && says(&a, &Said::SentAt(NOW + 60)) && says(&a, &Said::Text("Hello @\"bob\"".into())));
    assert!(a.said.iter().any(|x| matches!(x, Said::Message { answered: true, .. })));

    let one = |silent, at| TalkLater { id: "12".into(), text: format!("Good morning {}", "a".repeat(400)), at, silent, ..Default::default() };
    let change = json!({"chat": r("r2"), "scheduled": "12", "text": "Good evening", "at": NOW + 90});
    assert!(!asked(&s, "talk.reschedule", change.clone()).named(), "its list wasn't read");
    later::read(&mut s, "r2", Ok(vec![one(true, NOW + 30)]));
    let a = asked(&s, "talk.reschedule", change.clone());
    let begins = |x: &Said| matches!(x, Said::Was(t) if t.starts_with("Good morning a") && t.chars().count() <= 201);
    assert!(a.named() && a.said.iter().any(begins) && says(&a, &Said::SentAt(NOW + 90)) && says(&a, &Said::Text("Good evening".into())), "{a:?}");
    assert!(says(&a, &Said::Does(Does::Silent)), "it is silent already");
    let mut loud = change.clone();
    loud["silent"] = json!(false);
    let a = asked(&s, "talk.reschedule", loud.clone());
    assert!(!says(&a, &Said::Does(Does::Silent)) && says(&a, &Said::Does(Does::NotifiesAgain)), "{a:?}");
    assert!(!a.said.iter().any(|x| matches!(x, Said::InAnswer(_))), "it answers nothing");
    // One that notifies already, and answers a message.
    later::read(&mut s, "r2", Ok(vec![TalkLater { answers: Some("Is it\nready?".into()), ..one(false, NOW + 30) }]));
    let a = asked(&s, "talk.reschedule", loud);
    assert!(!says(&a, &Said::Does(Does::NotifiesAgain)) && says(&a, &Said::InAnswer("Is it ready?".into())), "{a:?}");
    later::read(&mut s, "r2", Ok(vec![one(true, NOW + 30)]));

    let drop = json!({"chat": r("r2"), "scheduled": "12"});
    let before = asked(&s, "talk.unschedule", drop.clone());
    assert!(before.named() && before.said.iter().any(|x| matches!(x, Said::NotSent(t) if t.starts_with("Good morning"))));
    // Its time changed elsewhere: what is said is the same, and it is asked again.
    later::read(&mut s, "r2", Ok(vec![one(true, NOW + 45)]));
    let after = asked(&s, "talk.unschedule", drop.clone());
    assert!(before.said == after.said && before.stamp != after.stamp);
    later::read(&mut s, "r2", Ok(vec![TalkLater { failed: true, ..one(true, NOW) }]));
    assert!(says(&asked(&s, "talk.unschedule", drop), &Said::Does(Does::MayHaveGone)));
    done(s);
}

/// The effect is said, never the setting's name; a password never is.
#[test]
fn a_setting_is_said_by_what_it_does() {
    let mut s = started("talk-asked-configure");
    let does = |s: &Session, k: &str, v: serde_json::Value| {
        let mut p = json!({"chat": r("r1")});
        p[k] = v;
        let a = asked(s, "talk.configure", p);
        assert!(a.named() && a.params.contains(&"password") && a.accounts == [ACCOUNT], "{k}: {a:?}");
        a.said
    };
    for (k, v, what) in [
        ("guests", json!(true), Said::Does(Does::Guests(true))),
        ("guests", json!(false), Said::Does(Does::Guests(false))),
        ("password", json!("rain"), Said::Does(Does::PasswordSet(true))),
        ("password", json!(null), Said::Does(Does::PasswordSet(false))),
        ("readOnly", json!(true), Said::Does(Does::ReadOnly(true))),
        ("lobby", json!(true), Said::Does(Does::Lobby(true))),
        ("lobby", json!(false), Said::Does(Does::Lobby(false))),
        ("expiration", json!(3_600), Said::Does(Does::Expire(3_600))),
        ("mentionAll", json!("moderators"), Said::Does(Does::MentionAll(MentionAll::Moderators))),
        ("openTo", json!("users"), Said::Does(Does::OpenTo(OpenTo::Users))),
    ] {
        assert!(does(&s, k, v.clone()).contains(&what), "{k} {v}: {what:?}");
    }
    let until = asked(&s, "talk.configure", json!({"chat": r("r1"), "lobby": true, "until": NOW + 60}));
    assert!(says(&until, &Said::LobbyUntil(NOW + 60)) && !says(&until, &Said::Does(Does::Lobby(true))));
    let opened = asked(&s, "talk.configure", json!({"chat": r("r1"), "guests": true, "password": "rain-9471"}));
    assert!(says(&opened, &Said::Does(Does::Guests(true))) && says(&opened, &Said::Does(Does::PasswordSet(true))));
    assert!(!format!("{opened:?}").contains("rain-9471"), "never said, nor in the stamp");
    assert!(!asked(&s, "talk.configure", json!({"chat": r("r1")})).named() && !asked(&s, "talk.configure", json!({"readOnly": true})).named());

    // Open to guests, that it is isn't said beside its closing; and settings changed since ask again.
    let close = json!({"chat": r("r1"), "guests": false});
    let before = asked(&s, "talk.configure", close.clone());
    let public = TalkRoom { kind: ChatKind::Public, has_password: true, ..room("r1", "Agenda", 100) };
    rooms(&mut s, ACCOUNT, vec![public, room("r2", "Budget", 200)]);
    let after = asked(&s, "talk.configure", close);
    assert!(!says(&after, &Said::Does(Does::OpenByLink)) && before.said == after.said && before.stamp != after.stamp);
    assert!(says(&asked(&s, "talk.configure", json!({"chat": r("r1"), "readOnly": true})), &Said::Does(Does::OpenByLink)));
    done(s);
}

#[test]
fn a_conversation_joined_is_named_and_the_note_said_for_what_it_is() {
    let mut s = started("talk-asked-join");
    let join = json!({"account": ACCOUNT, "token": "lunch", "password": "rain-9471"});
    assert!(!asked(&s, "talk.joinRoom", join.clone()).named(), "no list has it");
    let lunch = ListedRoom { token: "lunch".into(), name: "Office life".into(), public: true, password: true, ..Default::default() };
    s.talk_chats.entering.agents = Some(TalkListed { account: ACCOUNT.into(), rooms: vec![lunch], ..Default::default() });
    let a = asked(&s, "talk.joinRoom", join.clone());
    assert!(a.named() && a.accounts == [ACCOUNT] && says(&a, &Said::Room { name: "Office life".into(), id: "lunch".into(), people: None }));
    for what in [Does::Joins, Does::WithPassword, Does::OpenByLink] {
        assert!(says(&a, &Said::Does(what)), "{what:?}");
    }
    assert!(!format!("{a:?}").contains("rain-9471"));
    assert!(!asked(&s, "talk.joinRoom", json!({"account": "other", "token": "lunch"})).named(), "another server's");
    assert!(!asked(&s, "talk.note", json!({})).named(), "no server has it");
    s.apply(Event::NextcloudChecked {
        account: ACCOUNT.into(),
        caps: Some(NextcloudCaps { note: true, ..caps(true) }),
        error: None,
        token_user: None,
    });
    let note = asked(&s, "talk.note", json!({}));
    assert!(note.named() && says(&note, &Said::Does(Does::OpensNote)) && note.accounts == [ACCOUNT]);
    done(s);
}

/// The account of a listed conversation, of an open one to join and of the note is seen before
/// anything is asked; and the user's own recording is never one of the files.
#[test]
fn what_is_kept_from_agents_stays_so() {
    let mut s = answering("talk-asked-kept");
    s.run("options.agents", &json!({"on": true})).unwrap();
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    let recorded = crate::store::scratch_dir(crate::store::VOICE).unwrap().join(format!("asked-{}.wav", std::process::id()));
    std::fs::write(&recorded, b"RIFF").unwrap();
    let files = json!({"chat": r("r1"), "paths": ["/home/ana/a.pdf", recorded.to_str().unwrap()]});
    assert!(s.agent_may_run("talk.sendFiles", &files).unwrap_err().contains("recording"));
    let _ = std::fs::remove_file(recorded);
    s.apply(Event::NextcloudChecked {
        account: ACCOUNT.into(),
        caps: Some(NextcloudCaps { note: true, ..caps(true) }),
        error: None,
        token_user: None,
    });
    assert!(s.agent_may_run("talk.note", &json!({})).is_ok());
    s.run("options.agentsAccount", &json!({"account": ACCOUNT, "on": false})).unwrap();
    for (id, v) in [
        ("talk.sendFiles", json!({"chat": r("r1"), "paths": ["/home/ana/a.pdf"]})),
        ("talk.shared", json!({"chat": r("r1")})),
        ("talk.scheduled", json!({"chat": r("r2")})),
        ("talk.schedule", json!({"chat": r("r2"), "text": "Hello", "at": NOW + 60})),
        ("talk.configure", json!({"chat": r("r2"), "readOnly": true})),
        ("talk.openRooms", json!({"account": ACCOUNT})),
        ("talk.joinRoom", json!({"account": ACCOUNT, "token": "lunch"})),
        ("talk.note", json!({})),
        ("talk.avatar", json!({"chat": r("r1")})),
    ] {
        let said = s.agent_may_run(id, &v);
        assert!(matches!(&said, Err(e) if e.contains("kept from AI agents")), "{id}: {said:?}");
    }
    done(s);
}

/// Every param these commands read is one they say they take: an agent's with another is refused.
#[test]
fn every_param_they_read_is_said() {
    let s = started("talk-asked-params");
    let registry = s.registry();
    for (id, read) in [
        ("talk.send", &["text", "mentions", "replyTo", "silent", "chat"][..]),
        ("talk.attach", &["chat", "path", "silent"]),
        ("talk.sendVoice", &["chat", "path", "replyTo", "silent"]),
        ("talk.sendFiles", &["chat", "paths", "text", "mentions", "replyTo", "silent", "again"]),
        ("talk.shared", &["chat", "kind", "more"]),
        ("talk.scheduled", &["chat"]),
        ("talk.schedule", &["chat", "text", "mentions", "at", "replyTo", "silent"]),
        ("talk.reschedule", &["chat", "scheduled", "text", "at", "silent"]),
        ("talk.unschedule", &["chat", "scheduled"]),
        ("talk.configure", &["chat", "guests", "password", "readOnly", "lobby", "until", "expiration", "mentionAll", "openTo"]),
        ("talk.openRooms", &["account", "query"]),
        ("talk.joinRoom", &["account", "token", "password"]),
        ("talk.note", &["account"]),
        ("talk.avatar", &["chat"]),
    ] {
        let taken = registry.params_of(id);
        for k in read {
            assert!(taken.contains(k), "{id}: `{k}` isn't in {taken:?}");
        }
    }
    done(s);
}
