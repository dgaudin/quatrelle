// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;

const NOW: i64 = 1_800_000_000;

/// A server that can change everything.
fn caps() -> NextcloudCaps {
    NextcloudCaps {
        talk: true,
        room_description: true,
        read_only_rooms: true,
        lobby: true,
        expiration: true,
        mention_rules: true,
        open_rooms: true,
        room_password: true,
        ..NextcloudCaps::default()
    }
}

fn room(kind: ChatKind) -> TalkRoom {
    TalkRoom { token: "k9z".into(), kind, participant_type: 1, ..TalkRoom::default() }
}

/// The settings that can be changed, by key.
fn possible(room: &TalkRoom, caps: &NextcloudCaps) -> Vec<RuleKey> {
    let rules = rules_of(room, caps);
    RuleKey::ALL.into_iter().filter(|k| rules.of(*k) == RuleState::Possible).collect()
}

/// The settings shown and not to be changed, with what keeps each.
fn fixed(room: &TalkRoom, caps: &NextcloudCaps) -> Vec<(RuleKey, FixedBy)> {
    let rules = rules_of(room, caps);
    let by = |k| match rules.of(k) {
        RuleState::Fixed(by) => Some((k, by)),
        RuleState::Absent | RuleState::Possible => None,
    };
    RuleKey::ALL.into_iter().filter_map(by).collect()
}

use RuleKey as K;

const ALL_BUT_PASSWORD: [RuleKey; 8] = [K::Name, K::Description, K::Guests, K::OpenTo, K::ReadOnly, K::Lobby, K::Expire, K::MentionAll];

#[test]
fn each_kind_of_conversation_has_its_own_settings() {
    assert_eq!(possible(&room(ChatKind::Group), &caps()), ALL_BUT_PASSWORD);
    assert_eq!(possible(&room(ChatKind::Public), &caps()), K::ALL);
    assert_eq!(possible(&room(ChatKind::OneOnOne), &caps()), [K::Expire]);
    assert_eq!(possible(&room(ChatKind::NoteToSelf), &caps()), [K::Name, K::Description, K::Expire]);
    for kind in [ChatKind::Meeting, ChatKind::Other { name: "unknown".into() }] {
        assert_eq!(rules_of(&room(kind.clone()), &caps()), Rules::default(), "{kind:?}");
    }
    for kind in [ChatKind::Group, ChatKind::Public, ChatKind::OneOnOne, ChatKind::NoteToSelf] {
        assert!(fixed(&room(kind.clone()), &caps()).is_empty());
        // A conversation of two whose other person left, and any of another server: nothing.
        let left = TalkRoom { former: true, ..room(kind.clone()) };
        let away = TalkRoom { federated: true, ..room(kind) };
        assert_eq!((rules_of(&left, &caps()), rules_of(&away, &caps())), (Rules::default(), Rules::default()));
    }
    assert!(!Rules::default().any() && rules_of(&room(ChatKind::OneOnOne), &caps()).any());
}

#[test]
fn only_who_moderates_changes_anything() {
    for (role, moderates) in [(1, true), (2, true), (6, true), (0, false), (3, false), (4, false), (5, false), (7, false), (255, false)] {
        let r = TalkRoom { participant_type: role, ..room(ChatKind::Public) };
        assert_eq!(possible(&r, &caps()).is_empty(), !moderates, "{role}");
        assert_eq!(rules_of(&r, &caps()).any(), moderates, "{role}");
        if !moderates {
            // What the conversation has is shown all the same, and says why it stays.
            assert_eq!(fixed(&r, &caps()), K::ALL.map(|k| (k, FixedBy::NotModerator)), "{role}");
            // Even one that is protected: they couldn't change it anyway.
            let kept = TalkRoom { attributes: PRESERVED, ..r };
            assert_eq!(rules_of(&kept, &caps()).guests, RuleState::Fixed(FixedBy::NotModerator));
        }
    }
}

#[test]
fn what_a_server_lacks_is_absent() {
    let without = |off: fn(&mut NextcloudCaps)| {
        let mut c = caps();
        off(&mut c);
        let still = possible(&room(ChatKind::Public), &c);
        K::ALL.into_iter().filter(|k| !still.contains(k)).collect::<Vec<_>>()
    };
    assert_eq!(without(|c| c.room_description = false), [K::Description]);
    assert_eq!(without(|c| c.read_only_rooms = false), [K::ReadOnly]);
    assert_eq!(without(|c| c.lobby = false), [K::Lobby]);
    assert_eq!(without(|c| c.expiration = false), [K::Expire]);
    assert_eq!(without(|c| c.mention_rules = false), [K::MentionAll]);
    assert_eq!(without(|c| c.open_rooms = false), [K::OpenTo]);
    // Without a password at the opening, guests are let in all the same, in two calls.
    assert!(without(|c| c.room_password = false).is_empty());
    // The oldest Talk there is: a name, guests and their password.
    assert_eq!(possible(&room(ChatKind::Public), &NextcloudCaps::default()), [K::Name, K::Guests, K::Password]);
    assert!(possible(&room(ChatKind::OneOnOne), &NextcloudCaps::default()).is_empty());
}

#[test]
fn a_protected_conversation_keeps_its_guests_and_whom_it_is_open_to() {
    let with = |attributes| TalkRoom { attributes, ..room(ChatKind::Public) };
    let kept = [(K::Guests, FixedBy::Protected), (K::OpenTo, FixedBy::Protected)];
    for attributes in [PRESERVED, CLASSIFIED, PRESERVED | CLASSIFIED, PRESERVED | 1, u32::MAX] {
        assert_eq!(fixed(&with(attributes), &caps()), kept, "{attributes}");
    }
    // An announcement (always a channel too) isn't opened; a channel or a voice room is free.
    assert_eq!(fixed(&with(8 | ANNOUNCEMENT), &caps()), [(K::OpenTo, FixedBy::Protected)]);
    for attributes in [0, 1, 8, 32, 1 << 31] {
        assert!(fixed(&with(attributes), &caps()).is_empty(), "{attributes}");
    }
}

#[test]
fn what_a_conversation_belongs_to_holds_some_of_its_settings() {
    let of = |object: &str| TalkRoom { bound: Bound::of(object), ..room(ChatKind::Public) };
    assert_eq!(fixed(&of("event"), &caps()), [(K::Name, FixedBy::Calendar), (K::Description, FixedBy::Calendar)]);
    assert_eq!(possible(&of("event"), &caps()).len(), K::ALL.len() - 2);
    let breakout = possible(&of("room"), &caps());
    assert!(!breakout.contains(&K::Guests) && !breakout.contains(&K::Lobby), "{breakout:?}");
    assert_eq!(breakout.len(), K::ALL.len() - 2);
    for free in ["", "file", "extended_conversation", "../x"] {
        assert_eq!(possible(&of(free), &caps()), K::ALL, "{free:?}");
    }
    assert_eq!((Bound::of(""), Bound::of("file"), Bound::of("phone")), (None, Some(Bound::File), Some(Bound::Other)));
    assert_eq!(FixedBy::Calendar.said(K::Name), RULE_NAME_FOLLOWS);
    assert_eq!(FixedBy::Calendar.said(K::Description), RULE_TEXT_FOLLOWS);
}

fn check(room: &TalkRoom, caps: &NextcloudCaps, rule: RoomRule) -> Result<(), RuleError> {
    rules_of(room, caps).check(&rule, NOW)
}

#[test]
fn a_change_the_window_wouldnt_offer_isnt_asked_either() {
    let user = TalkRoom { participant_type: 3, ..room(ChatKind::Public) };
    assert_eq!(check(&user, &caps(), RoomRule::ReadOnly(true)), Err(RuleError::NotModerator));
    let kept = TalkRoom { attributes: PRESERVED, ..room(ChatKind::Public) };
    assert_eq!(check(&kept, &caps(), RoomRule::Guests { on: false, password: None }), Err(RuleError::Preserved));
    assert_eq!(check(&kept, &caps(), RoomRule::OpenTo(OpenTo::Users)), Err(RuleError::Preserved));
    assert_eq!(check(&kept, &caps(), RoomRule::ReadOnly(true)), Ok(()));
    assert_eq!(check(&room(ChatKind::Group), &caps(), RoomRule::Password(None)), Err(RuleError::Kind), "no guests, no password");
    assert_eq!(check(&room(ChatKind::OneOnOne), &caps(), RoomRule::MentionAll(MentionAll::Moderators)), Err(RuleError::Kind));
    let away = TalkRoom { federated: true, ..room(ChatKind::Group) };
    assert_eq!(check(&away, &caps(), RoomRule::Expire(3_600)), Err(RuleError::Kind));
}

#[test]
fn a_password_is_asked_for_where_the_server_wants_one() {
    let group = room(ChatKind::Group);
    let open = |p: Option<&str>| RoomRule::Guests { on: true, password: p.map(Secret::from) };
    assert_eq!(check(&group, &caps(), open(None)), Ok(()));
    assert_eq!(check(&group, &caps(), open(Some("s3same!"))), Ok(()));
    assert_eq!(check(&group, &caps(), open(Some(""))), Err(RuleError::Refused { status: 0 }), "an empty one isn't none");
    assert_eq!(check(&group, &caps(), open(Some(&"é".repeat(ROOM_PASSWORD)))), Ok(()));
    assert_eq!(check(&group, &caps(), open(Some(&"é".repeat(ROOM_PASSWORD + 1)))), Err(RuleError::Refused { status: 0 }));
    let strict = NextcloudCaps { force_passwords: true, ..caps() };
    let public = room(ChatKind::Public);
    for none in [None, Some("")] {
        assert_eq!(check(&group, &strict, open(none)), Err(RuleError::PasswordNeeded));
        assert_eq!(check(&public, &strict, RoomRule::Password(none.map(Secret::from))), Err(RuleError::PasswordNeeded));
    }
    assert_eq!(check(&public, &strict, RoomRule::Password(Some("s3same!".into()))), Ok(()));
    assert_eq!(check(&public, &caps(), RoomRule::Password(None)), Ok(()));
    // Closing asks for none, and takes none.
    assert_eq!(check(&public, &strict, RoomRule::Guests { on: false, password: None }), Ok(()));
    assert_eq!(check(&public, &strict, RoomRule::Guests { on: false, password: Some("x".into()) }), Err(RuleError::Refused { status: 0 }));
}

#[test]
fn times_and_lengths_are_checked_before_they_are_asked() {
    let group = room(ChatKind::Group);
    let lobby = |on, until| check(&group, &caps(), RoomRule::Lobby { on, until });
    assert_eq!((lobby(true, 0), lobby(false, 0), lobby(true, NOW + 60)), (Ok(()), Ok(()), Ok(())));
    for bad in [NOW, 1, -1, i64::MIN, i64::MAX] {
        assert_eq!(lobby(true, bad), Err(RuleError::Time), "{bad}");
    }
    assert_eq!(lobby(false, 1), Ok(()), "taken off, its time says nothing");
    for secs in EXPIRE_CHOICES {
        assert_eq!(check(&group, &caps(), RoomRule::Expire(secs)), Ok(()));
    }
    assert_eq!(check(&group, &caps(), RoomRule::Expire(EXPIRE_MAX + 1)), Err(RuleError::Refused { status: 0 }));
}

/// The right to write is a bit of what a room says, counted only where the server has that right.
#[test]
fn who_has_no_right_to_write_cant() {
    let with = |permissions| TalkRoom { permissions, ..room(ChatKind::Group) };
    for may in [0, 128, 129, 255, 1 | 128 | 256, u32::MAX] {
        assert!(with(may).can_write(true), "{may}");
    }
    for not in [1, 2, 127, 256, 1 | 2 | 4] {
        assert!(!with(not).can_write(true), "{not}");
        assert!(with(not).can_write(false), "a server without `chat-permission` says nothing by it: {not}");
    }
    let shut = TalkRoom { read_only: true, ..with(255) };
    assert!(!shut.can_write(true) && !shut.can_write(false));
}

#[test]
fn each_choice_reads_back_from_its_word_and_its_number() {
    for o in OpenTo::ALL {
        assert_eq!((OpenTo::of_code(o.code()), OpenTo::of_scope(i64::from(o.scope()))), (Some(o), o));
    }
    for odd in [-1, 3, i64::MAX, i64::MIN] {
        assert_eq!(OpenTo::of_scope(odd), OpenTo::Participants, "never more open than it says: {odd}");
    }
    for m in MentionAll::ALL {
        assert_eq!(MentionAll::of_code(m.code()), Some(m));
        assert_eq!(MentionAll::of_room(&TalkRoom { mentions_moderators: m.number() == 1, ..TalkRoom::default() }), m);
    }
    assert_eq!((OpenTo::of_code("Users"), MentionAll::of_code("everyone")), (None, None));
}

/// Neither a log nor a file ever has a password, and a server's words can't turn the line over.
#[test]
fn a_password_is_never_written_and_the_servers_words_are_cleaned() {
    for rule in [RoomRule::Guests { on: true, password: Some("s3same!".into()) }, RoomRule::Password(Some("s3same!".into()))] {
        let written = format!("{rule:?} {}", serde_json::to_string(&rule).unwrap());
        assert!(!written.contains("s3same!"), "{written}");
    }
    assert_eq!(refused_words(" Too short:\n\u{202E}10\u{0} characters  "), "Too short: 10 characters");
    assert_eq!(refused_words(&"é".repeat(900)).chars().count(), PASSWORD_WORDS);
}

#[test]
fn a_refusal_of_the_server_is_read_by_its_word_then_its_status() {
    let refused = |words: &str| RuleError::PasswordRefused { words: words.into() };
    for (key, status, word, read) in [
        (K::Expire, 400, "forced", RuleError::Forced),
        (K::Guests, 403, "preserved", RuleError::Preserved),
        (K::OpenTo, 400, "classified", RuleError::Preserved),
        (K::Guests, 400, "password", refused("Too short")),
        (K::Password, 400, "value", refused("Too short")),
        (K::Lobby, 400, "value", RuleError::Refused { status: 400 }),
        (K::Lobby, 400, "object", RuleError::Kind),
        (K::Guests, 400, "breakout-room", RuleError::Kind),
        (K::Name, 400, "event", RuleError::Kind),
        (K::ReadOnly, 400, "type", RuleError::Kind),
        (K::ReadOnly, 403, "", RuleError::NotModerator),
        (K::ReadOnly, 404, "", RuleError::Gone),
        (K::ReadOnly, 500, "", RuleError::Refused { status: 500 }),
        // The server's words are for a password only.
        (K::ReadOnly, 400, "password", RuleError::Refused { status: 400 }),
    ] {
        assert_eq!(RuleError::of_refusal(key, status, word, "Too\nshort"), read, "{key:?} {status} {word:?}");
    }
}

#[test]
fn every_refusal_has_its_sentence() {
    let words = |w: &str| RuleError::PasswordRefused { words: w.into() };
    let all = [
        RuleError::NotModerator,
        RuleError::Forced,
        RuleError::Preserved,
        RuleError::Kind,
        RuleError::Time,
        RuleError::PasswordNeeded,
        words("Too short"),
        words(""),
        RuleError::Offline,
        RuleError::Gone,
        RuleError::Refused { status: 403 },
    ];
    for e in all {
        assert!(RULE_SAID.contains(&e.said()), "{e:?}");
        assert_eq!(serde_json::from_str::<RuleError>(&serde_json::to_string(&e).unwrap()).unwrap(), e);
    }
    assert_eq!((words("Too short").said(), words("").said()), (RULE_PASSWORD_REFUSED, RULE_NOT_TAKEN));
    for by in [FixedBy::NotModerator, FixedBy::Protected, FixedBy::Calendar] {
        assert!(RuleKey::ALL.iter().all(|k| RULE_SAID.contains(&by.said(*k))));
    }
}
