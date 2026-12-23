// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the settings a conversation's moderators change (`talk.configure`): one at a time,
//! each with a value it can have, and what is said while they can't be changed.

use quatrelle_model::pim::talk::{MentionAll, NOT_YET, OpenTo, RoomRule, Rules};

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

#[test]
fn nothing_is_offered_nor_asked_before_it_can_be_done() {
    let mut s = menu_started("talk-rules-not-yet");
    let said = s.run("talk.configure", &json!({"chat": r("r1"), "readOnly": true}));
    assert_eq!(said, Err(CmdError::Disabled(NOT_YET.into())));
    assert!(matches!(s.run("talk.configure", &json!({"chat": r("gone"), "readOnly": true})), Err(CmdError::Params(_))));
    assert_eq!((s.talk_rules(&r("r1")), s.talk_rule_going(&r("r1")), s.talk_rule_refused(&r("r1"))), (Rules::default(), None, None));
    assert!(talk_jobs(&mut s).is_empty());
    assert!(!s.chat_actions(ChatService::Talk, Some(&r("r1"))).iter().any(|a| a.id == ChatActionId::Settings));
    done(s);
}
