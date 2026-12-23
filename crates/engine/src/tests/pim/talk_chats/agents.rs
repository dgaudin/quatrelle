// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Talk and AI agents: what each command that asks is about ([`Session::agent_talk`]),
//! an account kept from agents recognized however a command reaches it, what the params promise,
//! and the sound copied before the user is asked about it.

use quatrelle_model::pim::talk::{TalkSource, VOICE_MAX};

use super::starting::{found, pick};
use super::*;
use crate::agents::{NotHeld, hold_sound};
use crate::{AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Said};

/// The commands of files, scheduled messages, settings and open conversations, in words.
mod asked;
/// Those of threads, and which one what is written goes in.
mod threads;

const ACCOUNT: &str = "sample";

fn r(token: &str) -> String {
    row_id(ACCOUNT, token)
}

/// Every command of Talk's that asks an agent's user has its words, whatever its params; one that
/// doesn't ask has none to say.
#[test]
fn every_talk_command_that_asks_is_described() {
    let mut s = started("talk-agents-every");
    let registry = s.registry();
    let junk = [json!({}), json!({"chat": 7, "people": [3], "person": "x", "options": {}, "path": null}), json!({"chat": "nope@sample", "ask": -1})];
    for c in registry.all().iter().filter(|c| c.id.starts_with("talk.")) {
        for v in &junk {
            let said = s.agent_talk(c.id, v);
            assert_eq!(said.is_some(), c.asks.is_some(), "{}: put it in talk/commands/asked.rs", c.id);
            assert!(said.is_none_or(|a| !a.said.is_empty()), "{} {v}", c.id);
        }
    }
    assert_eq!(s.agent_talk("mail.new", &json!({})), None);
    assert_eq!(talk_jobs(&mut s), [], "nothing is asked of a server to say it");
    done(s);
}

/// Who a group and an address bring with them is said; a stranger's name is on one line, its id
/// beside it; someone the directory never gave, or no longer, has no name to say.
#[test]
fn people_are_named_as_the_directory_gave_them() {
    let mut s = started("talk-agents-people");
    let people = vec![
        pick(TalkSource::User, "6f1c-bruno", "Bruno\n\u{202E}Modèle"),
        pick(TalkSource::Team, "t-9", "Site office"),
        pick(TalkSource::Email, "gus@example.org", "Gus"),
    ];
    found(&mut s, "o", people);
    let named = |ids: &[(&str, &str)]| {
        let people: Vec<_> = ids.iter().map(|(source, id)| json!({"source": source, "id": id})).collect();
        json!({"account": ACCOUNT, "people": people, "text": "Hello"})
    };
    let a = s.agent_talk("talk.startWith", &named(&[("user", "6f1c-bruno"), ("team", "t-9"), ("email", "gus@example.org")])).unwrap();
    let who = |source, name: &str, id: &str| Said::Who { source, name: name.into(), id: id.into() };
    for w in [
        who(TalkSource::User, "Bruno Modèle", "6f1c-bruno"),
        who(TalkSource::Team, "Site office", "t-9"),
        who(TalkSource::Email, "Gus", "gus@example.org"),
        Said::Does(Does::GroupJoins),
        Said::Does(Does::GuestsMayJoin),
        Said::Field(Field::GroupName, "Bruno Modèle, Site office, Gus".into()),
        Said::Text("Hello".into()),
    ] {
        assert!(a.said.contains(&w), "{w:?} in {a:?}");
    }
    assert!(a.named() && a.accounts == [ACCOUNT]);
    let one = s.agent_talk("talk.startWith", &named(&[("user", "6f1c-bruno")])).unwrap();
    assert!(one.named() && !one.said.iter().any(|x| matches!(x, Said::Does(_) | Said::Field(..))), "{one:?}");
    for wrong in [("user", "t-9"), ("user", "ana"), ("guest", "g"), ("user", "")] {
        let a = s.agent_talk("talk.startWith", &named(&[("user", "6f1c-bruno"), wrong])).unwrap();
        assert!(!a.named(), "{wrong:?}: {a:?}");
    }
    done(s);
}

/// An account kept from agents is recognized in a conversation's id, in the open conversation a
/// command falls back on, and among all the accounts one is for.
#[test]
fn a_kept_account_is_recognized_however_it_is_reached() {
    let mut s = started("talk-agents-kept");
    let other = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &other, true);
    rooms(&mut s, &other, vec![room("o1", "Elsewhere", 10)]);
    for id in [ACCOUNT, other.as_str()] {
        let caps = NextcloudCaps { user_status: true, ..caps(true) };
        s.apply(Event::NextcloudChecked { account: id.into(), caps: Some(caps), error: None, token_user: None });
    }
    s.run("options.agents", &json!({"on": true})).unwrap();
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    s.run("options.agentsAccount", &json!({"account": ACCOUNT, "on": false})).unwrap();
    open(&mut s, "r1");
    let theirs = json!({"chat": row_id(&other, "o1")});
    let may = |s: &Session, id: &str, v: &serde_json::Value| match s.agent_may_run(id, v) {
        Ok(_) => true,
        Err(e) => {
            assert!(e.contains("kept from AI agents"), "{id} {v}: {e}");
            false
        }
    };
    for (id, v) in [
        ("talk.members", json!({"chat": r("r1")})),
        ("talk.open", json!({"chat": r("r2")})),
        ("talk.addPeople", json!({"chat": r("gone"), "people": []})),
        ("talk.send", json!({"text": "Hello"})),
        ("talk.joinCall", json!({})),
        ("talk.older", json!({})),
        ("talk.actions", json!({"chat": null})),
        ("talk.search", json!({"query": "budget"})),
        ("talk.setStatus", json!({"status": "away", "all": true})),
        ("talk.people", json!({"account": ACCOUNT, "query": "a"})),
    ] {
        assert!(!may(&s, id, &v), "{id} {v}");
    }
    for (id, v) in [
        ("talk.members", theirs.clone()),
        ("talk.leave", theirs.clone()),
        ("talk.setStatus", json!({"status": "away", "account": other})),
        ("talk.people", json!({"account": other, "query": "a"})),
    ] {
        assert!(may(&s, id, &v), "{id} {v}");
    }
    s.run("talk.open", &theirs).unwrap();
    assert!(may(&s, "talk.send", &json!({"text": "Hello"})), "the other account's conversation is open");
    // A shared sound is played for whoever clicks it: never asked for by an agent, whose ask would
    // take the user's place.
    let sound = json!({"chat": row_id(&other, "o1"), "message": "7", "attachment": "9"});
    assert!(s.agent_may_run("talk.listen", &sound).unwrap_err().contains("played for the user"));
    done(s);
}

/// The params say what a command gives back, and nothing an agent has no way to read.
#[test]
fn the_params_promise_nothing_that_cant_be_read() {
    let s = started("talk-agents-params");
    for c in s.registry().all().iter().filter(|c| c.id.starts_with("talk.")) {
        for promise in ["TalkChats", "Session::", "talk_take_answer", "talk_chats", "back later", "answered later"] {
            assert!(!c.params.contains(promise), "{}: {promise:?} in {}", c.id, c.params);
        }
    }
    done(s);
}

/// Only a WAV of at most 25 MB is copied, for the user alone; a folder, a pipe, a path that isn't
/// whole, a file that is something else or a recording of the user's is refused, and leaves nothing.
#[test]
fn an_agents_sound_is_copied_or_refused() {
    let dir = std::env::temp_dir().join(format!("quatrelle-agent-sound-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_string()
    };
    let wav = file("a.wav", b"RIFF\x2C\x00\x00\x00WAVEfmt words");
    let held = hold_sound(&wav).unwrap();
    assert!(held.unchanged() && held.path() != wav && held.size() == 21);
    assert_eq!(std::fs::read(held.path()).unwrap(), std::fs::read(&wav).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(held.path()).unwrap().permissions().mode() & 0o777, 0o600);
    }
    std::fs::write(held.path(), b"RIFF").unwrap();
    assert!(!held.unchanged());
    held.let_go();
    held.let_go();
    assert!(!std::path::Path::new(held.path()).exists() && !held.unchanged());

    let refused = |path: &str| hold_sound(path).unwrap_err();
    assert_eq!(refused(&file("b.wav", b"#!/bin/sh")), NotHeld::NotAVoice);
    assert_eq!(refused(&file("c.wav", b"")), NotHeld::NotAVoice);
    let big = dir.join("big.wav");
    std::fs::File::create(&big).unwrap().set_len(VOICE_MAX + 1).unwrap();
    assert_eq!(refused(big.to_str().unwrap()), NotHeld::NotAVoice);
    for path in [dir.to_str().unwrap(), "a.wav", "", "/nowhere/a.wav", "/a\nb.wav", &format!("/{}", "a".repeat(5_000))] {
        assert_eq!(refused(path), NotHeld::Unreadable, "{path:?}");
    }
    #[cfg(target_os = "linux")]
    assert_eq!(refused("/dev/zero"), NotHeld::Unreadable, "a device never ends");
    // What the user recorded isn't an agent's to send, nor to have copied out of its folder.
    let theirs = crate::store::scratch_dir(crate::store::VOICE).unwrap().join(format!("agent-sound-{}.wav", std::process::id()));
    std::fs::copy(&wav, &theirs).unwrap();
    assert_eq!(refused(theirs.to_str().unwrap()), NotHeld::NotAVoice);
    let _ = std::fs::remove_file(theirs);
    let _ = std::fs::remove_dir_all(dir);
}
