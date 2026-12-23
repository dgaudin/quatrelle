// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a room says of its settings, of the user's rights in it and of its avatar, read as hostile
//! JSON: what isn't as it should be is read as what says the least.

use quatrelle_model::pim::talk::{Bound, OpenTo, TalkRoom};

use super::*;

/// A group of the user's, with these fields besides.
fn said(fields: Value) -> TalkRoom {
    let mut room = json!({"token": "abc123", "type": 2, "name": "Budget", "participantType": 1});
    if let (Some(room), Value::Object(fields)) = (room.as_object_mut(), fields) {
        room.extend(fields);
    }
    rooms_of(&wire(json!([room]))).unwrap().remove(0)
}

fn bare() -> TalkRoom {
    said(json!({}))
}

#[test]
fn each_setting_of_a_room_is_read_from_its_field() {
    let room = said(json!({
        "hasPassword": true, "lobbyState": 1, "lobbyTimer": 1_800_000_000, "messageExpiration": 604_800, "mentionPermissions": 1,
        "listable": 1, "attributes": 24, "objectType": "event", "objectId": "1#2", "permissions": 254, "hasScheduledMessages": 3,
        "avatarVersion": "d1f0a2", "isCustomAvatar": true, "readOnly": 0,
    }));
    let read = TalkRoom {
        has_password: true,
        lobby: true,
        lobby_until: 1_800_000_000,
        expire_after: 604_800,
        mentions_moderators: true,
        open_to: OpenTo::Users,
        attributes: 24,
        bound: Some(Bound::Event),
        permissions: 254,
        scheduled: 3,
        avatar: "d1f0a2".into(),
        custom_avatar: true,
        ..bare()
    };
    assert_eq!(room, read);
    assert!(room.announcement() && !room.preserved() && !room.classified());
    // A conversation of two whose other person left: a group's to look at, and said to be one.
    let left = said(json!({"type": 5}));
    assert_eq!((left.kind.clone(), left.former, bare().former), (ChatKind::Group, true, false));
    // Whether there are scheduled messages, on a server that says no more.
    assert_eq!((said(json!({"hasScheduledMessages": true})).scheduled, said(json!({"hasScheduledMessages": false})).scheduled), (1, 0));
}

#[test]
fn what_a_room_says_out_of_bounds_says_nothing() {
    for (field, odd) in [
        ("lobbyTimer", json!(-5)),
        ("lobbyTimer", json!("1800000000")),
        ("lobbyTimer", Value::Null),
        ("messageExpiration", json!(-3_600)),
        ("mentionPermissions", json!(2)),
        ("mentionPermissions", json!(true)),
        ("listable", json!(3)),
        ("listable", json!(-1)),
        ("listable", json!("2")),
        ("attributes", json!(-1)),
        ("attributes", json!([2])),
        ("permissions", json!(-1)),
        ("permissions", json!("1")),
        ("hasScheduledMessages", json!(-1)),
        ("hasScheduledMessages", json!("3")),
        ("hasPassword", json!("yes")),
        ("isCustomAvatar", json!("yes")),
        ("avatarVersion", json!("../../x")),
        ("avatarVersion", json!("v 1\n")),
        ("avatarVersion", json!("a".repeat(65))),
        ("avatarVersion", json!(7)),
        ("objectType", json!(5)),
        ("objectType", json!("")),
    ] {
        assert_eq!(said(json!({field: odd.clone()})), bare(), "{field}: {odd}");
    }
    // Past every number: held, never wrapped into another.
    assert_eq!(said(json!({"lobbyTimer": i64::MAX})).lobby_until, 253_402_300_799);
    assert_eq!(said(json!({"messageExpiration": u64::MAX})).expire_after, u32::MAX);
    assert_eq!(said(json!({"hasScheduledMessages": u64::MAX})).scheduled, u32::MAX);
    assert_eq!(said(json!({"objectType": "\u{202E}sample"})).bound, Some(Bound::Other));
}

/// The seeds of the fuzz target `talk_rooms` that say settings hold what they were written for.
#[test]
fn the_fuzz_seeds_of_the_settings_are_read() {
    let rooms = rooms_of(&seed("every_setting")).unwrap();
    assert_eq!(rooms.iter().map(|r| r.token.as_str()).collect::<Vec<_>>(), ["site1234", "news1234", "left1234"]);
    assert_eq!((rooms[0].scheduled, rooms[0].bound, rooms[0].open_to), (2, Some(Bound::Event), OpenTo::Users));
    assert!(rooms[1].announcement() && !rooms[1].can_write(true) && rooms[2].former);
    let odd = rooms_of(&seed("settings_out_of_bounds")).unwrap().remove(0);
    assert_eq!((odd.lobby_until, odd.attributes, odd.permissions, odd.scheduled, odd.avatar.as_str()), (0, 0, 0, 1, ""));
    assert_eq!(rooms_of(&seed("open_conversations")).unwrap().len(), 3);
}
