// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the conversations a server opens (`talk.openRooms`), one joined
//! (`talk.joinRoom`), the note to oneself (`talk.note`): what the commands take, whose note it is,
//! and what is said while they can't be done.

use quatrelle_model::pim::talk::{ListedRoom, NOT_YET};

use super::*;
use crate::{CmdError, TalkListed};

fn opened() -> NextcloudCaps {
    NextcloudCaps { open_rooms: true, note: true, ..caps(true) }
}

#[test]
fn a_search_is_short_and_a_conversation_joined_one_that_was_found() {
    let mut s = started("talk-enter-params");
    checked(&mut s, opened());
    for bad in
        [json!({}), json!({"account": "nobody"}), json!({"account": ACCOUNT, "query": "a".repeat(65)}), json!({"account": ACCOUNT, "query": "a\nb"})]
    {
        assert!(matches!(s.run("talk.openRooms", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.run("talk.openRooms", &json!({"account": ACCOUNT})), Err(CmdError::Disabled(NOT_YET.into())));
    let join = json!({"account": ACCOUNT, "token": "lunch"});
    assert!(matches!(s.run("talk.joinRoom", &join), Err(CmdError::Params(_))), "no list has it");
    let rooms = vec![ListedRoom { token: "lunch".into(), name: "Office life".into(), ..Default::default() }];
    s.talk_chats.entering.agents = Some(TalkListed { account: ACCOUNT.into(), rooms, ..Default::default() });
    for bad in [json!({"account": ACCOUNT, "token": "../x"}), json!({"account": ACCOUNT, "token": "lunch", "password": ""})] {
        assert!(matches!(s.run("talk.joinRoom", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.run("talk.joinRoom", &join), Err(CmdError::Disabled(NOT_YET.into())));
    assert!(s.talk_open_rooms_on().is_empty() && !s.talk_can_note() && talk_jobs(&mut s).is_empty());
    done(s);
}

/// Without an account, the note is the current one's, else of the first whose server has it.
#[test]
fn the_note_is_of_a_server_that_has_it() {
    let mut s = started("talk-note-whose");
    assert!(matches!(s.run("talk.note", &json!({})), Err(CmdError::Disabled(why)) if why != NOT_YET), "no server has it");
    let other = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &other, true);
    s.apply(Event::NextcloudChecked { account: other.clone(), caps: Some(opened()), error: None, token_user: None });
    let whose = |s: &Session| s.agent_talk("talk.note", &json!({})).unwrap().accounts;
    assert_eq!(whose(&s), [other.as_str()]);
    checked(&mut s, opened());
    let current = s.current_account().unwrap().config.id.clone();
    assert_eq!(whose(&s), [current.as_str()]);
    assert_eq!(s.run("talk.note", &json!({"account": other})), Err(CmdError::Disabled(NOT_YET.into())));
    assert!(matches!(s.run("talk.note", &json!({"account": "nobody"})), Err(CmdError::Params(_))));
    done(s);
}
