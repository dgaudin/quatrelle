// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the settings a conversation's moderators change (`talk.configure`): one at a time,
//! each with a value it can have, asked now or never, nothing shown before the server's answer, a
//! refusal said where it is looked at, and a password in nothing that is kept or written.

use quatrelle_model::pim::talk::{MentionAll, OpenTo, RoomRule, RuleError, RuleKey, Rules, TALK_AWAY};

use super::*;
use crate::CmdError;
use crate::cmd::rule_given;

#[test]
fn one_setting_at_a_time_with_a_value_it_can_have() {
    let read = |v: serde_json::Value| rule_given(&v);
    for (v, rule) in [
        (json!({"guests": true}), RoomRule::Guests { on: true, password: None }),
        (json!({"guests": true, "password": "rain"}), RoomRule::Guests { on: true, password: Some("rain".into()) }),
        (json!({"guests": false}), RoomRule::Guests { on: false, password: None }),
        (json!({"password": "rain"}), RoomRule::Password(Some("rain".into()))),
        (json!({"password": null}), RoomRule::Password(None)),
        (json!({"readOnly": true}), RoomRule::ReadOnly(true)),
        (json!({"lobby": true}), RoomRule::Lobby { on: true, until: 0 }),
        (json!({"lobby": true, "until": NOW}), RoomRule::Lobby { on: true, until: NOW }),
        (json!({"lobby": false, "until": null}), RoomRule::Lobby { on: false, until: 0 }),
        (json!({"expiration": 3_600}), RoomRule::Expire(3_600)),
        (json!({"expiration": 0}), RoomRule::Expire(0)),
        (json!({"mentionAll": "moderators"}), RoomRule::MentionAll(MentionAll::Moderators)),
        (json!({"openTo": "users"}), RoomRule::OpenTo(OpenTo::Users)),
    ] {
        assert_eq!(read(v.clone()), Ok(rule), "{v}");
    }
    for bad in [
        json!({}),
        json!({"guests": true, "readOnly": true}),
        json!({"readOnly": true, "password": "rain"}),
        json!({"guests": false, "password": "rain"}),
        json!({"guests": "yes"}),
        json!({"password": ""}),
        json!({"password": "a".repeat(256)}),
        json!({"password": 12}),
        json!({"readOnly": true, "until": NOW}),
        json!({"lobby": false, "until": NOW}),
        json!({"lobby": true, "until": -1}),
        json!({"expiration": -1}),
        json!({"expiration": 40_000_000}),
        json!({"mentionAll": "nobody"}),
        json!({"openTo": 2}),
    ] {
        assert!(matches!(read(bad.clone()), Err(CmdError::Params(_))), "{bad}");
    }
}

/// [`menu_started`], on a server that has every setting.
fn configurable(name: &str) -> Session {
    let mut s = menu_started(name);
    checked(&mut s, every_setting());
    s.take_jobs();
    s
}

fn every_setting() -> quatrelle_model::NextcloudCaps {
    quatrelle_model::NextcloudCaps { read_only_rooms: true, lobby: true, expiration: true, mention_rules: true, open_rooms: true, ..full_caps() }
}

/// `params` asked for `r1`: its ask.
fn configure(s: &mut Session, mut params: serde_json::Value) -> Result<u64, CmdError> {
    params["chat"] = json!(r("r1"));
    s.run("talk.configure", &params).map(|v| v["ask"].as_u64().expect("an ask"))
}

fn answered(s: &mut Session, ask: u64, result: Result<TalkRoom, RuleError>) {
    s.apply(event(talk::Event::RuleDone { account: ACCOUNT.into(), room: "r1".into(), ask, result: result.map(Box::new) }));
}

fn agenda(s: &Session) -> TalkRoom {
    s.talk_chats.room(&r("r1")).cloned().expect("listed")
}

#[test]
fn a_setting_shows_once_the_server_agrees() {
    let mut s = configurable("talk-rules-agreed");
    assert!(s.chat_actions(ChatService::Talk, Some(&r("r1"))).iter().any(|a| a.id == ChatActionId::Settings && a.possible));
    assert!(!s.chat_actions(ChatService::Talk, Some(&r("r2"))).iter().any(|a| a.id == ChatActionId::Settings && a.possible), "not a moderator's");
    let before = agenda(&s);
    let ask = configure(&mut s, json!({"expiration": 86_400})).unwrap();
    let job = talk::Job::Rule { account: ACCOUNT.into(), room: "r1".into(), ask, rule: RoomRule::Expire(86_400) };
    assert_eq!(talk_jobs(&mut s), [job]);
    assert_eq!((agenda(&s), s.talk_rule_going(&r("r1"))), (before.clone(), Some(RuleKey::Expire)), "nothing is shown yet");
    // One at a time: another waits for nothing, it is refused.
    assert!(matches!(configure(&mut s, json!({"readOnly": true})), Err(CmdError::Disabled(_))));
    assert!(talk_jobs(&mut s).is_empty());
    // An answer to something else changes nothing.
    answered(&mut s, ask + 1, Ok(TalkRoom { read_only: true, ..before.clone() }));
    assert_eq!((agenda(&s), s.talk_rule_going(&r("r1"))), (before.clone(), Some(RuleKey::Expire)));
    // The conversation given back takes the place of ours, its name bounded, whatever is in it.
    answered(&mut s, ask, Ok(TalkRoom { expire_after: 86_400, name: "Agenda\n2027".into(), ..before.clone() }));
    let now = agenda(&s);
    assert_eq!((now.expire_after, s.talk_rule_going(&r("r1"))), (86_400, None));
    assert!(!now.name.contains('\n') && row(&s, "r1").name == now.name);
    // One that says it is another is left aside.
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    answered(&mut s, ask, Ok(TalkRoom { read_only: true, token: "r2".into(), ..before }));
    assert_eq!((agenda(&s).read_only, agenda(&s).token.as_str(), s.talk_rule_going(&r("r1"))), (false, "r1", None));
    assert!(s.notices.is_empty(), "{:?}", notes(&s));
    done(s);
}

/// Refused before anything is asked: what the conversation or its server hasn't, a right the user
/// hasn't, a time that is past, a password the server wants, no network.
#[test]
fn what_cannot_be_done_is_refused_at_once() {
    let mut s = configurable("talk-rules-refused-here");
    let disabled = |r: Result<u64, CmdError>| matches!(r, Err(CmdError::Disabled(_)));
    assert!(disabled(configure(&mut s, json!({"password": "rain-9471"}))), "guests can't join it");
    assert_eq!(configure(&mut s, json!({"lobby": true, "until": NOW - 60})), Err(CmdError::Params("Pick a time in the future.".into())));
    let theirs = s.run("talk.configure", &json!({"chat": r("r2"), "readOnly": true}));
    assert_eq!(theirs, Err(CmdError::Disabled("Only a moderator can change this".into())));
    assert!(matches!(s.run("talk.configure", &json!({"chat": r("gone"), "readOnly": true})), Err(CmdError::Params(_))));
    checked(&mut s, quatrelle_model::NextcloudCaps { force_passwords: true, expiration: false, ..every_setting() });
    s.take_jobs();
    assert_eq!(configure(&mut s, json!({"guests": true})), Err(CmdError::Params("This server wants a password here".into())));
    assert!(disabled(configure(&mut s, json!({"expiration": 3_600}))), "this server can't");
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    s.take_jobs();
    assert_eq!(configure(&mut s, json!({"readOnly": true})), Err(CmdError::Failed(TALK_AWAY.into())));
    // The network back, nothing goes by itself.
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::UpToDate }));
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Rule { .. })));
    assert_eq!((s.talk_rule_going(&r("r1")), s.talk_rule_refused(&r("r1"))), (None, None));
    assert_eq!(s.talk_rules(&r("gone")), Rules::default());
    done(s);
}

/// The window shows a refusal on its line; closed, it is said as a notice; what was said goes with it.
#[test]
fn a_refusal_is_said_where_it_is_looked_at() {
    let mut s = configurable("talk-rules-refused");
    let before = agenda(&s);
    s.talk_rules_window(Some(&r("r1")));
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    answered(&mut s, ask, Err(RuleError::Forced));
    assert_eq!(s.talk_rule_refused(&r("r1")), Some((RuleKey::ReadOnly, &RuleError::Forced)));
    assert!(agenda(&s) == before && s.notices.is_empty());
    // Asked again, the refusal before goes; closed meanwhile, this one is a notice.
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    assert_eq!(s.talk_rule_refused(&r("r1")), None);
    s.talk_rules_window(None);
    answered(&mut s, ask, Err(RuleError::NotModerator));
    assert_eq!(notes(&s), ["This change was refused by the server: Agenda"]);
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    answered(&mut s, ask, Err(RuleError::Offline));
    assert_eq!(notes(&s).last().map(String::as_str), Some(TALK_AWAY));
    assert_eq!(s.talk_rule_refused(&r("r1")), None);
    // Said in the window, then closed and opened again: nothing is left of it.
    s.talk_rules_window(Some(&r("r1")));
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    answered(&mut s, ask, Err(RuleError::Kind));
    assert!(s.talk_rule_refused(&r("r1")).is_some());
    s.talk_rules_window(None);
    s.talk_rules_window(Some(&r("r1")));
    assert_eq!(s.talk_rule_refused(&r("r1")), None);
    // Gone: off the list, and said once.
    let ask = configure(&mut s, json!({"readOnly": true})).unwrap();
    answered(&mut s, ask, Err(RuleError::Gone));
    assert!(s.talk_chats.row(&r("r1")).is_none() && s.talk_rule_going(&r("r1")).is_none());
    done(s);
}

/// The password goes with its job, and is in nothing that is shown, noted or written.
#[test]
fn the_password_is_nowhere_else() {
    let mut s = configurable("talk-rules-password");
    let secret = "rain-9471-roof";
    s.talk_rules_window(Some(&r("r1")));
    let ask = configure(&mut s, json!({"guests": true, "password": secret})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::Rule { rule: RoomRule::Guests { on: true, password: Some(p) }, .. }] if p.0.as_str() == secret));
    assert!(!format!("{jobs:?}").contains(secret) && !serde_json::to_string(&jobs).unwrap().contains(secret));
    answered(&mut s, ask, Err(RuleError::PasswordRefused { words: "Ten characters at least".into() }));
    assert!(!format!("{:?} {:?}", s.talk_rule_refused(&r("r1")), notes(&s)).contains(secret));
    // The question to an agent's user says that there is one, not which.
    let asked = s.agent_talk("talk.configure", &json!({"chat": r("r1"), "guests": true, "password": secret})).unwrap();
    assert!(asked.named() && !format!("{asked:?}").contains(secret));
    done(s);
}
