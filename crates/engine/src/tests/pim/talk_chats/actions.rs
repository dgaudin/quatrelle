// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a conversation offers ([`Session::chat_actions`]) for each kind of Talk room
//! and each role, with and without each capability of the server, and Teams'; the filters of the
//! list, favourites first; a link made from the checked token only, for a room that isn't open.

use quatrelle_model::pim::teams::{self, ChatFilter, ChatRow};

use super::*;
use crate::tests::pim::teams as teams_tests;
use crate::{ActionGroup, ChatAction, ChatActionId, ChatService};

use ChatActionId as A;

/// Every capability of a room's menu announced (`mute` too: Talk's mute is never offered).
pub(super) fn full_caps() -> NextcloudCaps {
    NextcloudCaps {
        favorites: true,
        notification_levels: true,
        notification_calls: true,
        archived: true,
        chat_unread: true,
        room_description: true,
        clear_history: true,
        remind_me_later: true,
        pinned_messages: true,
        mute: true,
        private_reply: true,
        ..caps(true)
    }
}

/// The sample account's server checked again, announcing `caps`.
pub(super) fn checked(s: &mut Session, caps: NextcloudCaps) {
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn listed(actions: &[ChatAction]) -> Vec<ChatActionId> {
    actions.iter().map(|a| a.id).collect()
}

/// What the menu shows: the entries possible.
fn offered(s: &Session, service: ChatService, chat: Option<&str>) -> Vec<ChatActionId> {
    s.chat_actions(service, chat).into_iter().filter(|a| a.possible).map(|a| a.id).collect()
}

fn entry(s: &Session, service: ChatService, chat: Option<&str>, id: ChatActionId) -> ChatAction {
    s.chat_actions(service, chat).into_iter().find(|a| a.id == id).unwrap_or_else(|| panic!("{id:?} listed"))
}

fn talk_ids(s: &Session) -> Vec<String> {
    s.talk_listed().iter().map(|r| r.id.clone()).collect()
}

fn ids(tokens: &[&str]) -> Vec<String> {
    tokens.iter().map(|t| row_id("sample", t)).collect()
}

fn teams_ids(s: &Session) -> Vec<String> {
    s.teams_listed(s.prefs.teams.show_unreadable).iter().map(|r| r.id.clone()).collect()
}

fn chat(i: usize) -> String {
    format!("19:chat{i}@thread.v2")
}

#[test]
fn every_entry_has_its_code_and_a_label() {
    let mut seen = std::collections::HashSet::new();
    for a in ChatActionId::ALL {
        assert!(seen.insert(a.code()), "{a:?} once");
        assert_eq!(serde_json::to_value(a).unwrap(), json!(a.code()), "the code is the name it's written by");
        assert!(!a.label().is_empty());
    }
    assert_eq!(seen.len(), 46);
}

#[test]
fn talk_actions_by_kind_and_role() {
    let mut s = started("talk-actions-kinds");
    checked(&mut s, full_caps());
    let kinds = [
        ("one", ChatKind::OneOnOne, false),
        ("grp", ChatKind::Group, false),
        ("pub", ChatKind::Public, false),
        ("fed", ChatKind::Group, true),
        ("me", ChatKind::NoteToSelf, false),
    ];
    for moderator in [false, true] {
        let list = kinds
            .iter()
            .map(|(token, kind, federated)| TalkRoom {
                kind: kind.clone(),
                federated: *federated,
                participant_type: if moderator { 2 } else { 3 },
                can_leave: true,
                can_delete: true,
                call: *token == "grp",
                ..room(token, token, 100)
            })
            .collect();
        rooms(&mut s, "sample", list);
        for (token, kind, federated) in &kinds {
            let id = row_id("sample", token);
            let on = offered(&s, ChatService::Talk, Some(&id));
            let why = format!("{token}, moderator: {moderator}: {on:?}");
            let renames = moderator && *kind != ChatKind::OneOnOne && !federated;
            assert_eq!(on.contains(&A::Rename), renames, "{why}");
            assert_eq!(on.contains(&A::Describe), renames, "{why}");
            // Its people are read by anyone in it.
            let people = matches!(kind, ChatKind::Group | ChatKind::Public) && !federated;
            assert_eq!(on.contains(&A::People), people, "{why}");
            // The settings are a moderator's, and a conversation of two has none on this server.
            assert_eq!(on.contains(&A::Settings), renames, "{why}");
            assert_eq!(on.contains(&A::ClearHistory), moderator && !federated, "{why}");
            assert_eq!(on.contains(&A::DeleteConversation), *kind != ChatKind::OneOnOne && !federated, "{why}");
            assert_eq!(on.contains(&A::MailLink), *kind == ChatKind::Public, "{why}");
            assert_eq!(on.contains(&A::JoinCall), *token == "grp", "{why}");
            for always in [A::MarkUnread, A::Favorite, A::Notifications, A::Calls, A::Archive, A::CopyLink, A::Leave, A::NewChat, A::Filter] {
                assert!(on.contains(&always), "{always:?}: {why}");
            }
            // Talk's mute isn't in any version published (C4), and Teams' own entries never show.
            let all = listed(&s.chat_actions(ChatService::Talk, Some(&id)));
            for never in [A::Mute, A::Unmute, A::Call, A::OpenInTeams, A::Hide, A::Unhide] {
                assert!(!all.contains(&never), "{never:?}: {why}");
            }
        }
    }
    // The order of the menu, groups as they come.
    let id = row_id("sample", "pub");
    let all = s.chat_actions(ChatService::Talk, Some(&id));
    assert_eq!(
        listed(&all),
        [
            A::NewChat,
            A::MarkUnread,
            A::Favorite,
            A::Notifications,
            A::Calls,
            A::Archive,
            A::Rename,
            A::Describe,
            A::People,
            A::Settings,
            A::CopyLink,
            A::MailLink,
            A::JoinCall,
            A::ClearHistory,
            A::Leave,
            A::DeleteConversation,
            A::Filter
        ]
    );
    assert!(all.iter().all(|a| !a.local), "nothing of Talk's is kept here alone");
    let rename = entry(&s, ChatService::Talk, Some(&id), A::Rename);
    assert_eq!((rename.command, rename.group), (Some("talk.rename"), ActionGroup::Manage));
    assert_eq!(rename.params, json!({"chat": id, "name": "pub"}), "the box starts with the name");
    done(s);
}

#[test]
fn each_talk_entry_follows_the_rooms_state() {
    let mut s = started("talk-actions-state");
    checked(&mut s, full_caps());
    let plain = TalkRoom { participant_type: 1, can_leave: true, ..room("r1", "Agenda", 100) };
    rooms(&mut s, "sample", vec![TalkRoom { unread: 3, favorite: true, archived: true, notify_calls: true, notification_level: 2, ..plain }]);
    let id = row_id("sample", "r1");
    let all = listed(&s.chat_actions(ChatService::Talk, Some(&id)));
    for (shown, not) in [(A::MarkRead, A::MarkUnread), (A::Unfavorite, A::Favorite), (A::Unarchive, A::Archive)] {
        assert!(all.contains(&shown) && !all.contains(&not), "{shown:?} and not {not:?}: {all:?}");
    }
    assert_eq!(entry(&s, ChatService::Talk, Some(&id), A::MarkRead).params, json!({"chat": id, "read": true}));
    assert_eq!(entry(&s, ChatService::Talk, Some(&id), A::Unfavorite).params, json!({"chat": id, "on": false}));
    assert_eq!(entry(&s, ChatService::Talk, Some(&id), A::Notifications).params, json!({"chat": id, "level": "mentions"}));
    assert_eq!(entry(&s, ChatService::Talk, Some(&id), A::Calls).params, json!({"chat": id, "on": false}), "a click turns them off");
    done(s);
}

#[test]
fn each_talk_entry_is_impossible_without_its_capability() {
    let mut s = started("talk-actions-caps");
    let base = TalkRoom { participant_type: 2, can_leave: true, can_delete: true, ..room("grp", "Planning", 100) };
    rooms(&mut s, "sample", vec![base.clone()]);
    let id = row_id("sample", "grp");
    checked(&mut s, full_caps());
    let on = offered(&s, ChatService::Talk, Some(&id));
    for want in [A::MarkUnread, A::Favorite, A::Notifications, A::Calls, A::Archive, A::Rename, A::Describe, A::CopyLink, A::ClearHistory, A::Leave] {
        assert!(on.contains(&want), "{want:?} with every capability: {on:?}");
    }
    type Off = fn(&mut NextcloudCaps);
    let each: [(Off, ChatActionId); 7] = [
        (|c| c.chat_unread = false, A::MarkUnread),
        (|c| c.favorites = false, A::Favorite),
        (|c| c.notification_levels = false, A::Notifications),
        (|c| c.notification_calls = false, A::Calls),
        (|c| c.archived = false, A::Archive),
        (|c| c.room_description = false, A::Describe),
        (|c| c.clear_history = false, A::ClearHistory),
    ];
    for (off, want) in each {
        let mut caps = full_caps();
        off(&mut caps);
        checked(&mut s, caps);
        assert!(listed(&s.chat_actions(ChatService::Talk, Some(&id))).contains(&want), "{want:?} still in its place");
        assert!(!offered(&s, ChatService::Talk, Some(&id)).contains(&want), "{want:?} without its capability");
    }
    // A bare server, the user no moderator: its people, the link, leaving, a new conversation, the filter.
    checked(&mut s, caps(true));
    rooms(&mut s, "sample", vec![TalkRoom { participant_type: 3, can_delete: false, ..base.clone() }]);
    assert_eq!(offered(&s, ChatService::Talk, Some(&id)), [A::NewChat, A::People, A::CopyLink, A::Leave, A::Filter]);
    rooms(&mut s, "sample", vec![TalkRoom { participant_type: 3, can_leave: false, can_delete: false, ..base }]);
    assert_eq!(offered(&s, ChatService::Talk, Some(&id)), [A::NewChat, A::People, A::CopyLink, A::Filter], "the server says it can't be left");
    done(s);
}

#[test]
fn teams_has_no_describe_nor_clear_history() {
    let mut s = teams_tests::signed_in(vec![teams_tests::row(1, 100), teams_tests::row(2, 200)]);
    teams_tests::open(&mut s, &chat(1));
    let all = s.chat_actions(ChatService::Teams, Some(&chat(1)));
    for never in [A::Describe, A::ClearHistory, A::MailLink, A::JoinCall, A::DeleteConversation, A::Calls] {
        assert!(!listed(&all).contains(&never), "{never:?}");
    }
    // Favourite, notifications, mute and archive kept on this computer only.
    let local = [A::Favorite, A::Notifications, A::Mute, A::Archive];
    assert_eq!(
        listed(&all),
        [&[A::NewChat, A::MarkUnread][..], &local, &[A::Rename, A::CopyLink, A::Call, A::OpenInTeams, A::Hide, A::Leave, A::Filter]].concat()
    );
    let settings = [&[A::NewChat, A::MarkUnread][..], &local, &[A::Rename, A::Hide, A::Leave, A::Filter]].concat();
    assert_eq!(offered(&s, ChatService::Teams, Some(&chat(1))), settings, "no link known, no member to call");
    // Its link said: copied (by the screen) and opened in Teams.
    let link = "https://teams.microsoft.com/l/chat/19%3Achat1%40thread.v2/0";
    s.apply(teams_tests::teams_event(teams::Event::Members { chat: chat(1), members: vec![], web_url: Some(link.into()), first: true }));
    assert_eq!(
        offered(&s, ChatService::Teams, Some(&chat(1))),
        [&[A::NewChat, A::MarkUnread][..], &local, &[A::Rename, A::CopyLink, A::OpenInTeams, A::Hide, A::Leave, A::Filter]].concat()
    );
    let copy = entry(&s, ChatService::Teams, Some(&chat(1)), A::CopyLink);
    assert_eq!((copy.command, copy.params), (Some("teams.link"), json!({"chat": chat(1), "link": link})));
    assert_eq!(entry(&s, ChatService::Teams, Some(&chat(1)), A::OpenInTeams).command, Some("teams.openInTeams"));
    // Another chat's link isn't known: nothing of it is offered but its settings.
    assert_eq!(offered(&s, ChatService::Teams, Some(&chat(2))), settings);
    assert!(s.run("teams.actions", &json!({"chat": "19:nope@thread.v2"})).is_err(), "only a listed chat");
}

#[test]
fn no_open_chat_still_lists_the_service_entries() {
    let mut s = started("talk-actions-none");
    let none = s.chat_actions(ChatService::Talk, None);
    assert_eq!(offered(&s, ChatService::Talk, None), [A::NewChat, A::Filter]);
    assert_eq!(listed(&none).len(), 17, "every place of the ribbon: {none:?}");
    assert_eq!(s.run("talk.actions", &json!({})).unwrap(), serde_json::to_value(&none).unwrap());
    // Without `chat`, the open conversation.
    open(&mut s, "r2");
    s.take_jobs();
    let r2 = row_id("sample", "r2");
    assert_eq!(s.run("talk.actions", &json!({})).unwrap(), serde_json::to_value(s.chat_actions(ChatService::Talk, Some(&r2))).unwrap());
    assert_eq!(
        s.run("talk.actions", &json!({"chat": row_id("sample", "r1")})).unwrap(),
        serde_json::to_value(s.chat_actions(ChatService::Talk, Some(&row_id("sample", "r1")))).unwrap()
    );
    assert!(s.run("talk.actions", &json!({"chat": "nope@sample"})).is_err(), "only a listed conversation");
    assert_eq!(talk_jobs(&mut s), [], "reading the list asks nothing");
    done(s);

    let t = teams_tests::signed_in(vec![teams_tests::row(1, 100)]);
    assert_eq!(
        listed(&t.chat_actions(ChatService::Teams, None)),
        [
            A::NewChat,
            A::MarkRead,
            A::Favorite,
            A::Notifications,
            A::Mute,
            A::Archive,
            A::Rename,
            A::CopyLink,
            A::Call,
            A::OpenInTeams,
            A::Hide,
            A::Leave,
            A::Filter
        ]
    );
    assert_eq!(offered(&t, ChatService::Teams, None), [A::NewChat, A::Filter]);

    // Signed out, or off: the places are there, none possible (the ribbon is never empty).
    let blank = Session::blank();
    for service in [ChatService::Talk, ChatService::Teams] {
        assert!(!blank.chat_actions(service, None).is_empty(), "{service:?}");
        assert_eq!(offered(&blank, service, None), [], "{service:?}");
    }
}

#[test]
fn a_link_is_built_from_the_checked_token_only() {
    let mut s = started("talk-actions-link");
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100), room("r2", "Budget", 200), room("../x", "Elsewhere", 300)]);
    let bad = row_id("sample", "../x");
    assert_eq!(s.talk_link_of(&bad), None);
    for id in ["talk.link", "talk.joinCall", "talk.mailLink"] {
        assert!(s.run(id, &json!({"chat": bad})).is_err(), "{id}");
    }
    assert!(s.open_urls.is_empty() && s.compose.is_none(), "nothing opened");
    let copy = entry(&s, ChatService::Talk, Some(&bad), A::CopyLink);
    assert!(!copy.possible, "{copy:?}");
    for id in ["r1@nobody", "r1/../x@sample", "@sample", "r1@", "r 1@sample", "r1%2F..@sample"] {
        assert_eq!(s.talk_link_of(id), None, "{id}");
    }
    assert_eq!(s.talk_link_of(&row_id("sample", "r1")).as_deref(), Some("https://cloud.example.org/call/r1"));
    done(s);
}

#[test]
fn favorites_come_first_then_activity() {
    let mut s = started("talk-actions-favorites");
    rooms(
        &mut s,
        "sample",
        vec![
            room("r1", "A", 100),
            TalkRoom { favorite: true, ..room("r2", "B", 50) },
            room("r3", "C", 300),
            TalkRoom { favorite: true, ..room("r4", "D", 200) },
        ],
    );
    assert_eq!(talk_ids(&s), ids(&["r4", "r2", "r3", "r1"]));
    let rows: Vec<String> = s.talk_chats.rows.iter().map(|r| r.id.clone()).collect();
    assert_eq!(rows, ids(&["r4", "r2", "r3", "r1"]), "the rows themselves");
    done(s);

    // Teams' favourites are kept on this computer only: Graph's rows never say them.
    let mut t = teams_tests::signed_in(vec![
        teams_tests::row(1, 100),
        ChatRow { favorite: true, ..teams_tests::row(2, 50) },
        teams_tests::row(3, 300),
        teams_tests::row(4, 200),
    ]);
    assert_eq!(teams_ids(&t), [chat(3), chat(4), chat(1), chat(2)]);
    let favourite = |i: usize| teams::LocalChat { chat: chat(i), favorite: true, ..Default::default() };
    t.apply(teams_tests::teams_event(teams::Event::LocalSettings { chats: vec![favourite(2), favourite(4)], answered: false }));
    assert_eq!(teams_ids(&t), [chat(4), chat(2), chat(3), chat(1)]);
    // No longer a favourite: back among the others, by activity.
    t.apply(teams_tests::teams_event(teams::Event::LocalSettings { chats: vec![favourite(2)], answered: false }));
    assert_eq!(teams_ids(&t), [chat(2), chat(3), chat(4), chat(1)]);
}

#[test]
fn the_filter_shows_unread_favorites_or_archived() {
    let mut s = started("talk-actions-filter");
    rooms(
        &mut s,
        "sample",
        vec![
            TalkRoom { unread: 2, ..room("r1", "Unread", 400) },
            TalkRoom { favorite: true, ..room("r2", "Favourite", 300) },
            TalkRoom { archived: true, unread: 1, favorite: true, ..room("r3", "Put away", 200) },
            room("r4", "Plain", 100),
        ],
    );
    assert_eq!(s.talk_chats.filter, ChatFilter::All);
    assert_eq!(talk_ids(&s), ids(&["r2", "r1", "r4"]), "All: without the archived");
    for (filter, want) in [("unread", vec!["r1"]), ("favorites", vec!["r2"]), ("archived", vec!["r3"]), ("all", vec!["r2", "r1", "r4"])] {
        s.run("talk.filter", &json!({"filter": filter})).unwrap();
        assert_eq!(talk_ids(&s), ids(&want), "{filter}");
    }
    s.run("talk.filter", &json!({"filter": "unread"})).unwrap();
    for junk in [json!({"filter": "hidden"}), json!({"filter": 3}), json!({}), json!({"filter": "Unread"})] {
        assert!(s.run("talk.filter", &junk).is_err(), "{junk}");
        assert_eq!(s.talk_chats.filter, ChatFilter::Unread, "{junk} changes nothing");
    }
    let filter = entry(&s, ChatService::Talk, None, A::Filter);
    assert_eq!((filter.command, filter.params, filter.group), (Some("talk.filter"), json!({"filter": "unread"}), ActionGroup::View));
    assert_eq!(talk_jobs(&mut s), [], "a filter asks nothing of the server");
    done(s);

    let mut t = teams_tests::signed_in(vec![
        ChatRow { unread: 3, ..teams_tests::row(1, 100) },
        teams_tests::row(2, 200),
        ChatRow { hidden: true, unread: 1, ..teams_tests::row(3, 300) },
    ]);
    assert_eq!(teams_ids(&t), [chat(2), chat(1)]);
    t.run("teams.filter", &json!({"filter": "unread"})).unwrap();
    assert_eq!(teams_ids(&t), [chat(1)], "a hidden chat stays out");
    for junk in ["starred", "HIDDEN"] {
        assert!(t.run("teams.filter", &json!({"filter": junk})).is_err(), "{junk}");
    }
    assert_eq!(t.teams.filter, ChatFilter::Unread);
    // Favourites and the archived, kept on this computer only: none set here.
    for kept_here in ["favorites", "archived"] {
        t.run("teams.filter", &json!({"filter": kept_here})).unwrap();
        assert!(teams_ids(&t).is_empty(), "{kept_here}");
    }
    t.run("teams.filter", &json!({"filter": "hidden"})).unwrap();
    assert_eq!(teams_ids(&t), [chat(3)], "the hidden alone");
    t.run("teams.filter", &json!({"filter": "all"})).unwrap();
    assert_eq!(teams_ids(&t), [chat(2), chat(1)]);
}

#[test]
fn talk_link_takes_a_chat_that_is_not_open() {
    let mut s = started("talk-actions-other");
    let (r1, r2) = (row_id("sample", "r1"), row_id("sample", "r2"));
    let link1 = "https://cloud.example.org/call/r1";
    assert_eq!(s.run("talk.link", &json!({"chat": r1})).unwrap(), json!({"link": link1}), "nothing open");
    open(&mut s, "r2");
    s.take_jobs();
    assert_eq!(s.run("talk.link", &json!({})).unwrap(), json!({"link": "https://cloud.example.org/call/r2"}));
    assert_eq!(s.run("talk.link", &json!({"chat": r1})).unwrap(), json!({"link": link1}));
    assert_eq!(s.run("talk.joinCall", &json!({"chat": r1})).unwrap(), json!({"url": link1}));
    assert_eq!(s.open_urls, [link1]);
    s.run("talk.mailLink", &json!({"chat": r1})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.starts_with(&format!("Let's continue this conversation on Talk:\n{link1}")), "{:?}", c.body);
    assert_eq!(c.subject, "Agenda");
    // The conversation open stays, and nothing was opened or marked read.
    assert_eq!(s.talk_chats.open.as_deref(), Some(r2.as_str()));
    assert_eq!(talk_jobs(&mut s), []);
    for id in ["talk.link", "talk.joinCall", "talk.mailLink"] {
        assert!(s.run(id, &json!({"chat": "nope@sample"})).is_err(), "{id}");
        assert!(s.run(id, &json!({"chat": 7})).is_err(), "{id}");
    }
    done(s);
}

/// New replies in a thread have no count at the server: "Mark as read" is there for them too. The one
/// mark there is is the conversation's, so nothing is marked unread from a reply its thread alone shows.
#[test]
fn what_threads_change_of_the_menus() {
    use quatrelle_model::pim::teams::{Fresh, ThreadMark, ThreadSummary};
    let mut s = started("talk-actions-threads");
    let r1 = row_id("sample", "r1");
    let caps = NextcloudCaps { threads: true, ..full_caps() };
    checked(&mut s, caps);
    s.talk_chats.threads.apart = true;
    let read =
        |s: &Session| offered(s, ChatService::Talk, Some(&r1)).into_iter().filter(|a| matches!(a, A::MarkRead | A::MarkUnread)).collect::<Vec<_>>();
    let said = |s: &mut Session, fresh| {
        let thread = ThreadSummary { root: "5".into(), title: Some("Roof".into()), fresh, ..Default::default() };
        s.apply(event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![thread], up_to: 6 }));
    };
    said(&mut s, Fresh::No);
    assert_eq!(read(&s), [A::MarkUnread]);
    said(&mut s, Fresh::Some);
    assert_eq!(read(&s), [A::MarkRead]);
    open(&mut s, "r1");
    let bob = |id: i64| ChatMessage { replyable: true, ..message("r1", id, user("bob", "Bob")) };
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages: vec![bob(5)], older: false, more_before: false }));
    let mut t = crate::OpenThread::default();
    t.root = 5;
    t.window = [ChatMessage { thread: Some(ThreadMark { root: "5".into(), ..Default::default() }), ..bob(6) }].into_iter().collect();
    s.talk_chats.thread = Some(t);
    let from = |s: &Session, m: &str| s.message_actions(ChatService::Talk, &r1, m).into_iter().find(|a| a.id == A::UnreadFrom).map(|a| a.possible);
    assert_eq!((from(&s, "5"), from(&s, "6")), (Some(true), Some(false)));
    done(s);
}
