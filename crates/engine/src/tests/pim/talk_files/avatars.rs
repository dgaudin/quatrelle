// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the conversations' avatars (`talk.avatar`): which can be asked for, and what is said
//! while they can't.

use quatrelle_model::pim::talk::NOT_YET;

use super::*;
use crate::CmdError;

#[test]
fn an_avatar_is_asked_for_a_listed_conversation_alone() {
    let mut s = started("talk-avatar-params");
    for bad in [json!({}), json!({"chat": 7}), json!({"chat": row_id("sample", "gone")}), json!({"chat": "../r1@sample"})] {
        assert!(matches!(s.run("talk.avatar", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    let chat = row_id("sample", "r1");
    let said = |s: &mut Session| s.run("talk.avatar", &json!({"chat": chat}));
    assert!(matches!(said(&mut s), Err(CmdError::Disabled(why)) if why != NOT_YET), "this server has none");
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, avatars: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(matches!(said(&mut s), Err(CmdError::Disabled(why)) if why != NOT_YET), "a group with the drawing of its kind");
    let room =
        TalkRoom { token: "r1".into(), name: "Agenda".into(), kind: ChatKind::Group, avatar: "v1".into(), custom_avatar: true, ..Default::default() };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![room], invitations: vec![], full: true }));
    assert_eq!(said(&mut s), Err(CmdError::Disabled(NOT_YET.into())));
    assert!(!s.talk_wants_avatar(&chat) && s.talk_chats.avatar(&chat).is_none() && s.talk_chats.take_avatars().is_empty());
    done(s);
}
