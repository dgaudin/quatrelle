// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a Talk room's settings and removals asked from its menu: a setting shown at once
//! and handed to the worker once, put back when the server refuses it whatever the rights said;
//! a name past its bound and a setting the server can't take refused before any job; a removal
//! refused offline, said done only once the server answered, the open room's thread closed; the
//! open room marked unread kept unread; the open room archived kept open; the rule of an
//! announcement; and every change asking an agent first.

use quatrelle_model::pim::teams::{ChatRow, ChatSetting, MAX_CHAT_NAME, MAX_DESCRIPTION, NotifyLevel, Outcome, Removal};

use super::actions::{checked, full_caps};
use super::*;
use crate::{ActionGroup, ChatActionId, ChatService};

/// The conversations a server opens to its users, one joined, the note to oneself.
mod entering;
/// The settings its moderators change.
mod rules;

const ACCOUNT: &str = "sample";

pub(super) fn r(token: &str) -> String {
    row_id(ACCOUNT, token)
}

/// What a room's menu needs: every capability, `r1` moderated by the user (who may leave and
/// delete it), `r2` a group the user is only in.
fn menu_started(name: &str) -> Session {
    let mut s = started(name);
    checked(&mut s, full_caps());
    rooms(
        &mut s,
        ACCOUNT,
        vec![
            TalkRoom { participant_type: 1, can_leave: true, can_delete: true, notify_calls: true, ..room("r1", "Agenda", 100) },
            TalkRoom { participant_type: 3, can_leave: true, ..room("r2", "Budget", 200) },
        ],
    );
    s.take_jobs();
    s
}

fn setting_done(s: &mut Session, token: &str, setting: ChatSetting, outcome: Outcome) {
    s.apply(event(talk::Event::SettingDone { account: ACCOUNT.into(), room: token.into(), setting, outcome }));
}

fn removal_done(s: &mut Session, token: &str, what: Removal, outcome: Outcome) {
    s.apply(event(talk::Event::RemovalDone { account: ACCOUNT.into(), room: token.into(), what, outcome }));
}

fn row(s: &Session, token: &str) -> ChatRow {
    s.talk_chats.row(&r(token)).cloned().unwrap_or_else(|| panic!("{token} listed"))
}

fn notes(s: &Session) -> Vec<String> {
    s.notices.iter().map(|n| n.text.clone()).collect()
}

fn listed_ids(s: &Session) -> Vec<String> {
    s.talk_listed().iter().map(|r| r.id.clone()).collect()
}

/// The jobs naming room `token`, of any kind.
fn jobs_for(jobs: &[talk::Job], token: &str) -> usize {
    jobs.iter().filter(|j| format!("{j:?}").contains(&format!("\"{token}\""))).count()
}

#[test]
fn a_setting_shows_at_once_and_queues_one_job() {
    let mut s = menu_started("talk-set-shows");
    s.run("talk.setFavorite", &json!({"chat": r("r1"), "on": true})).unwrap();
    assert!(row(&s, "r1").favorite, "shown at once");
    assert_eq!(s.talk_chats.rows[0].id, r("r1"), "a favourite goes first");
    assert_eq!(talk_jobs(&mut s), [talk::Job::Setting { account: ACCOUNT.into(), room: "r1".into(), setting: ChatSetting::Favorite(true) }]);
    assert_eq!(s.talk_chats.settling.get(&r("r1")).map(|x| (x.waiting, x.before.favorite)), Some((1, false)), "the room before it is kept");

    // Each command its setting, one job each, shown at once.
    let asked = [
        ("talk.setRead", json!({"read": false}), ChatSetting::Unread),
        ("talk.setNotify", json!({"level": "mentions"}), ChatSetting::Notify(NotifyLevel::Mentions)),
        ("talk.setCalls", json!({"on": false}), ChatSetting::Calls(false)),
        ("talk.setArchived", json!({"on": true}), ChatSetting::Archived(true)),
        ("talk.rename", json!({"name": "  Plans  "}), ChatSetting::Name("Plans".into())),
        ("talk.describe", json!({"text": "What we plan\nand when"}), ChatSetting::Description("What we plan\nand when".into())),
        ("talk.setRead", json!({"read": true}), ChatSetting::Read),
    ];
    for (id, params, setting) in asked {
        let mut params = params;
        params["chat"] = json!(r("r1"));
        s.run(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(talk_jobs(&mut s), [talk::Job::Setting { account: ACCOUNT.into(), room: "r1".into(), setting }], "{id}");
    }
    let shown = s.talk_chats.room(&r("r1")).unwrap().clone();
    assert_eq!(shown.level(), NotifyLevel::Mentions);
    assert!(!shown.notify_calls && shown.archived && shown.name == "Plans" && shown.description == "What we plan\nand when" && shown.unread == 0);
    assert_eq!(row(&s, "r1").name, "Plans");
    // One value waits per setting (read and unread share theirs).
    assert_eq!(s.talk_chats.settling.get(&r("r1")).map(|x| x.waiting), Some(7));

    // The server's word: each done, nothing waits, the room stays as wanted.
    for setting in [
        ChatSetting::Favorite(true),
        ChatSetting::Read,
        ChatSetting::Notify(NotifyLevel::Mentions),
        ChatSetting::Calls(false),
        ChatSetting::Archived(true),
        ChatSetting::Name("Plans".into()),
        ChatSetting::Description("What we plan\nand when".into()),
    ] {
        setting_done(&mut s, "r1", setting, Outcome::Done);
    }
    assert!(s.talk_chats.settling.is_empty(), "{:?}", s.talk_chats.settling.keys().collect::<Vec<_>>());
    assert_eq!(row(&s, "r1").name, "Plans");
    assert!(s.notices.is_empty() || notes(&s).iter().all(|n| !n.contains("refused")), "{:?}", notes(&s));
    assert!(talk_jobs(&mut s).is_empty(), "the server's word asks nothing more");
    done(s);
}

/// The rights the server announces are hints: a refusal stands, the row goes back as it was, and
/// it is said once; a removal isn't said done before the server's answer.
#[test]
fn a_refusal_despite_announced_rights_puts_the_row_back() {
    let mut s = menu_started("talk-set-refused");
    open(&mut s, "r1");
    s.take_jobs();
    let before = s.notices.len();
    s.run("talk.rename", &json!({"chat": r("r1"), "name": "Plans"})).unwrap();
    s.run("talk.setFavorite", &json!({"chat": r("r1"), "on": true})).unwrap();
    assert_eq!(row(&s, "r1").name, "Plans");
    setting_done(&mut s, "r1", ChatSetting::Name("Plans".into()), Outcome::Refused { code: 403 });
    assert_eq!(row(&s, "r1").name, "Agenda", "the name before it, back");
    assert!(row(&s, "r1").favorite, "another setting still waiting stays as wanted");
    let said: Vec<&crate::Notice> = s.notices[before..].iter().collect();
    assert_eq!(said.len(), 1, "said once: {said:?}");
    assert_eq!(said[0].template, "This change was refused by the server: {name}");
    assert_eq!(said[0].text, "This change was refused by the server: Agenda");
    setting_done(&mut s, "r1", ChatSetting::Favorite(true), Outcome::Done);
    assert!(s.talk_chats.settling.is_empty());
    s.take_jobs();

    // `canDeleteConversation` said yes; the server says no.
    let before = s.notices.len();
    assert!(s.talk_chats.room(&r("r1")).unwrap().can_delete);
    s.run("talk.deleteConversation", &json!({"chat": r("r1")})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Remove { account: ACCOUNT.into(), room: "r1".into(), what: Removal::Delete }]);
    assert!(s.talk_chats.row(&r("r1")).is_some(), "nothing is said done before the server's answer");
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()));
    removal_done(&mut s, "r1", Removal::Delete, Outcome::Refused { code: 403 });
    assert!(s.talk_chats.row(&r("r1")).is_some(), "the room stays");
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()), "and stays open");
    assert_eq!(s.notices.len() - before, 1, "said once: {:?}", notes(&s));
    assert_eq!(s.notices.last().map(|n| n.text.as_str()), Some("This change was refused by the server: Agenda"));
    assert!(talk_jobs(&mut s).is_empty(), "no new try");
    done(s);
}

#[test]
fn a_name_past_255_characters_is_refused_before_any_job() {
    let mut s = menu_started("talk-set-bounds");
    let refused = [
        ("talk.rename", json!({"chat": r("r1"), "name": "é".repeat(MAX_CHAT_NAME + 1)})),
        ("talk.rename", json!({"chat": r("r1"), "name": "Pla\u{202E}ns"})),
        ("talk.rename", json!({"chat": r("r1"), "name": "Two\nlines"})),
        ("talk.rename", json!({"chat": r("r1"), "name": "   "})),
        ("talk.describe", json!({"chat": r("r1"), "text": "d".repeat(MAX_DESCRIPTION + 1)})),
        ("talk.describe", json!({"chat": r("r1"), "text": "a\u{7}b"})),
    ];
    for (id, params) in refused {
        let e = s.run(id, &params).expect_err(id);
        assert!(matches!(e, CmdError::Params(_)), "{id}: {e}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "no job");
    assert_eq!(row(&s, "r1").name, "Agenda", "nothing shown");
    assert!(s.talk_chats.settling.is_empty(), "nothing kept");
    // At the bound, it goes.
    s.run("talk.rename", &json!({"chat": r("r1"), "name": "é".repeat(MAX_CHAT_NAME)})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 1);
    done(s);
}

#[test]
fn a_setting_without_its_capability_is_refused_and_kept_nowhere() {
    // The server announces none of the menu's capabilities.
    let mut s = started("talk-set-caps");
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 1, can_leave: true, can_delete: true, ..room("r1", "Agenda", 100) }]);
    s.take_jobs();
    let refused = [
        ("talk.setRead", json!({"read": false})),
        ("talk.setFavorite", json!({"on": true})),
        ("talk.setNotify", json!({"level": "all"})),
        ("talk.setCalls", json!({"on": false})),
        ("talk.setArchived", json!({"on": true})),
        ("talk.describe", json!({"text": "Plans"})),
        ("talk.clearHistory", json!({})),
    ];
    for (id, params) in refused {
        let mut params = params;
        params["chat"] = json!(r("r1"));
        assert!(s.run(id, &params).is_err(), "{id}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing for the worker to keep");
    assert!(s.talk_chats.settling.is_empty(), "nothing kept here");
    let kept = s.talk_chats.room(&r("r1")).unwrap();
    assert!(!kept.favorite && !kept.archived && kept.description.is_empty() && kept.notification_level == 0);
    // What Talk has always had needs nothing announced.
    s.run("talk.setRead", &json!({"chat": r("r1"), "read": true})).unwrap();
    s.run("talk.rename", &json!({"chat": r("r1"), "name": "Plans"})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 2);
    setting_done(&mut s, "r1", ChatSetting::Read, Outcome::Done);
    setting_done(&mut s, "r1", ChatSetting::Name("Plans".into()), Outcome::Done);

    // With the capabilities: Talk writes no default level, has no mute in a published version,
    // and hides nothing (Teams does).
    checked(&mut s, full_caps());
    s.take_jobs();
    assert!(matches!(s.run("talk.setNotify", &json!({"chat": r("r1"), "level": "default"})), Err(CmdError::Params(_))));
    assert!(s.run("talk.setNotify", &json!({"chat": r("r1"), "level": "loud"})).is_err());
    for setting in [ChatSetting::MuteUntil(NOW + 3600), ChatSetting::Hidden(true)] {
        assert!(s.talk_set(&r("r1"), setting.clone()).is_err(), "{setting:?}");
    }
    assert!(s.registry().get("talk.mute").is_none(), "Talk's mute isn't offered (C4)");
    // A user, not a moderator: no name, no description, no history cleared.
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 3, ..room("r1", "Agenda", 100) }]);
    for (id, params) in [("talk.rename", json!({"name": "Plans"})), ("talk.describe", json!({"text": "x"})), ("talk.clearHistory", json!({}))] {
        let mut params = params;
        params["chat"] = json!(r("r1"));
        assert!(s.run(id, &params).is_err(), "{id}");
    }
    // A room that isn't listed.
    assert!(s.run("talk.setFavorite", &json!({"chat": r("nope"), "on": true})).is_err());
    assert!(s.run("talk.setFavorite", &json!({"chat": "../x@sample", "on": true})).is_err());
    assert!(s.run("talk.setFavorite", &json!({"on": true})).is_err(), "`chat` is required");
    assert!(talk_jobs(&mut s).is_empty());
    assert!(s.talk_chats.settling.is_empty());
    done(s);
}

#[test]
fn a_removal_offline_is_refused_and_nothing_moves() {
    let mut s = menu_started("talk-remove-offline");
    open(&mut s, "r1");
    s.take_jobs();
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    for id in ["talk.leave", "talk.deleteConversation", "talk.clearHistory"] {
        match s.run(id, &json!({"chat": r("r1")})) {
            Err(CmdError::Failed(why)) => assert_eq!(why, "Offline: nothing was done", "{id}"),
            other => panic!("{id}: {other:?}"),
        }
    }
    assert!(talk_jobs(&mut s).is_empty(), "never kept waiting");
    assert!(s.talk_chats.row(&r("r1")).is_some());
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()));
    // A setting, though, waits for the network: shown at once, handed to the worker.
    s.run("talk.setFavorite", &json!({"chat": r("r1"), "on": true})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 1);

    // Back online, the network lost during the request: said, and nothing moves.
    up_to_date(&mut s, ACCOUNT);
    s.run("talk.leave", &json!({"chat": r("r1")})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Remove { account: ACCOUNT.into(), room: "r1".into(), what: Removal::Leave }]);
    let before = s.notices.len();
    removal_done(&mut s, "r1", Removal::Leave, Outcome::Offline);
    assert_eq!(s.notices.len() - before, 1);
    assert_eq!(s.notices.last().map(|n| n.text.as_str()), Some("Offline: nothing was done"));
    assert!(s.talk_chats.row(&r("r1")).is_some());
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()));
    // A user can't delete what the server says they can't, nor leave what they can't.
    assert!(s.run("talk.deleteConversation", &json!({"chat": r("r2")})).is_err());
    rooms(&mut s, ACCOUNT, vec![TalkRoom { can_leave: false, ..room("r2", "Budget", 200) }]);
    assert!(s.run("talk.leave", &json!({"chat": r("r2")})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

/// Review focus 3: the open room left (or deleted) closes its thread, takes what waited for it
/// along, and nothing more is asked for it.
#[test]
fn a_room_left_closes_its_thread() {
    let mut s = menu_started("talk-remove-left");
    s.module = Module::Talk;
    open(&mut s, "r1");
    let msgs = vec![message("r1", 6, user("bob", "Bob")), message("r1", 7, user("bob", "Bob"))];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages: msgs, older: false, more_before: false }));
    s.run("talk.setRead", &json!({"chat": r("r1"), "read": false})).unwrap();
    s.run("talk.setFavorite", &json!({"chat": r("r1"), "on": true})).unwrap();
    s.take_jobs();
    s.run("talk.leave", &json!({"chat": r("r1")})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Remove { account: ACCOUNT.into(), room: "r1".into(), what: Removal::Leave }]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()), "open until the server says it's done");
    removal_done(&mut s, "r1", Removal::Leave, Outcome::Done);
    assert_eq!(s.talk_chats.open, None, "the thread is closed");
    assert!(s.talk_chats.window.is_empty());
    assert!(s.talk_chats.row(&r("r1")).is_none(), "the room goes from the list");
    assert!(!s.talk_chats.settling.contains_key(&r("r1")), "what waited for it goes");
    assert_eq!(s.talk_chats.unread_kept, None);
    // The worker's word that it's gone changes nothing more, and nothing is asked for it.
    s.apply(event(talk::Event::Gone { account: ACCOUNT.into(), room: "r1".into() }));
    s.apply(event(talk::Event::News { account: ACCOUNT.into(), room: "r1".into(), messages: vec![message("r1", 8, user("bob", "Bob"))] }));
    setting_done(&mut s, "r1", ChatSetting::Favorite(true), Outcome::Done);
    s.talk_focus(false);
    s.talk_focus(true);
    let jobs = talk_jobs(&mut s);
    assert_eq!(jobs_for(&jobs, "r1"), 0, "{jobs:?}");
    assert!(s.run("talk.setFavorite", &json!({"chat": r("r1"), "on": false})).is_err(), "not listed any more");
    assert!(s.talk_chats.window.is_empty());

    // Deleted: the same.
    open(&mut s, "r2");
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 1, can_delete: true, ..room("r2", "Budget", 200) }]);
    s.take_jobs();
    s.run("talk.deleteConversation", &json!({"chat": r("r2")})).unwrap();
    removal_done(&mut s, "r2", Removal::Delete, Outcome::Done);
    assert_eq!(s.talk_chats.open, None);
    assert!(s.talk_chats.row(&r("r2")).is_none());

    // Gone already on the server: closed too, and said.
    let mut s2 = menu_started("talk-remove-gone");
    open(&mut s2, "r2");
    s2.run("talk.leave", &json!({"chat": r("r2")})).unwrap();
    let before = s2.notices.len();
    removal_done(&mut s2, "r2", Removal::Leave, Outcome::Gone);
    assert_eq!(s2.talk_chats.open, None);
    assert!(s2.talk_chats.row(&r("r2")).is_none());
    assert_eq!(s2.notices.len() - before, 1);
    assert_eq!(s2.notices.last().map(|n| n.text.as_str()), Some("This conversation is gone"));
    // A setting answered gone: the same.
    s2.run("talk.setFavorite", &json!({"chat": r("r1"), "on": true})).unwrap();
    setting_done(&mut s2, "r1", ChatSetting::Favorite(true), Outcome::Gone);
    assert!(s2.talk_chats.row(&r("r1")).is_none());
    assert!(s2.talk_chats.settling.is_empty());
    assert_eq!(s2.notices.last().map(|n| n.text.as_str()), Some("This conversation is gone"));
    done(s2);
    done(s);
}

/// A history cleared empties the open room's window: what the worker reads again fills it.
#[test]
fn a_history_cleared_empties_the_open_window() {
    let mut s = menu_started("talk-remove-cleared");
    open(&mut s, "r1");
    let msgs = vec![message("r1", 6, user("bob", "Bob")), message("r1", 7, user("bob", "Bob"))];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages: msgs, older: false, more_before: true }));
    s.take_jobs();
    s.run("talk.clearHistory", &json!({"chat": r("r1")})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Remove { account: ACCOUNT.into(), room: "r1".into(), what: Removal::ClearHistory }]);
    assert_eq!(s.talk_chats.window.len(), 2, "nothing before the server's answer");
    removal_done(&mut s, "r1", Removal::ClearHistory, Outcome::Done);
    assert!(s.talk_chats.window.is_empty());
    assert!(!s.talk_chats.more_before);
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()), "the room stays open");
    assert!(s.talk_chats.row(&r("r1")).is_some());
    done(s);
}

/// Review focus 2: the open room marked unread stays unread while news come on screen, until it
/// is opened again.
#[test]
fn the_open_room_marked_unread_stays_unread_when_news_comes() {
    let mut s = menu_started("talk-unread-kept");
    s.module = Module::Talk;
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 3, last_read: 7, ..room("r2", "Budget", 200) }, room("r1", "Agenda", 100)]);
    open(&mut s, "r2");
    let msgs = vec![message("r2", 6, user("bob", "Bob")), message("r2", 7, user("bob", "Bob"))];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r2".into(), messages: msgs, older: false, more_before: false }));
    s.take_jobs();
    s.run("talk.setRead", &json!({"chat": r("r2"), "read": false})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Setting { account: ACCOUNT.into(), room: "r2".into(), setting: ChatSetting::Unread }]);
    assert!(row(&s, "r2").unread >= 1);
    assert_eq!(s.talk_chats.unread_kept.as_deref(), Some(r("r2").as_str()));
    // A message comes on screen: shown, not marked read.
    news(&mut s, "r2", message("r2", 8, user("bob", "Bob")));
    assert!(s.talk_chats.window.iter().any(|m| m.id == "8"));
    // The focus going and coming back, a listing, the server's word: still nothing marked.
    s.talk_focus(false);
    s.talk_focus(true);
    s.apply(event(talk::Event::Rooms {
        account: ACCOUNT.into(),
        rooms: vec![TalkRoom { participant_type: 3, last_read: 7, unread: 1, ..room("r2", "Budget", 200) }],
        invitations: vec![],
        full: false,
    }));
    setting_done(&mut s, "r2", ChatSetting::Unread, Outcome::Done);
    news(&mut s, "r2", message("r2", 9, user("bob", "Bob")));
    let jobs = talk_jobs(&mut s);
    assert!(!jobs.iter().any(|j| matches!(j, talk::Job::MarkRead { .. } | talk::Job::Setting { setting: ChatSetting::Read, .. })), "{jobs:?}");
    assert!(row(&s, "r2").unread >= 1, "still unread");
    assert!(announced(&mut s).is_empty(), "on screen: not announced");
    // Opened again: read as before.
    open(&mut s, "r1");
    open(&mut s, "r2");
    assert_eq!(s.talk_chats.unread_kept, None);
    let msgs = vec![message("r2", 8, user("bob", "Bob")), message("r2", 9, user("bob", "Bob"))];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r2".into(), messages: msgs, older: false, more_before: false }));
    assert!(talk_jobs(&mut s).contains(&talk::Job::MarkRead { account: ACCOUNT.into(), room: "r2".into(), last: 9 }));
    // Marked read from the menu: the same.
    s.run("talk.setRead", &json!({"chat": r("r2"), "read": false})).unwrap();
    s.run("talk.setRead", &json!({"chat": r("r2"), "read": true})).unwrap();
    assert_eq!(s.talk_chats.unread_kept, None);
    done(s);
}

/// Review focus 4: the open room archived from the ribbon stays open, out of "All", and the
/// ribbon still acts on it.
#[test]
fn archiving_the_open_room_keeps_it_open_out_of_the_list() {
    let mut s = menu_started("talk-archive-open");
    open(&mut s, "r1");
    s.take_jobs();
    // The ribbon reads the open room's entries, then runs the one clicked.
    let open_one = s.talk_chats.open.clone();
    let archive = s.chat_actions(ChatService::Talk, open_one.as_deref()).into_iter().find(|a| a.id == ChatActionId::Archive).unwrap();
    assert!(archive.possible);
    s.run(archive.command.unwrap(), &archive.params).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Setting { account: ACCOUNT.into(), room: "r1".into(), setting: ChatSetting::Archived(true) }]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()), "it stays open");
    assert!(!listed_ids(&s).contains(&r("r1")), "out of All");
    s.run("talk.filter", &json!({"filter": "archived"})).unwrap();
    assert_eq!(listed_ids(&s), [r("r1")]);
    s.run("talk.filter", &json!({"filter": "all"})).unwrap();
    // The server's word, then a listing with it: still open.
    setting_done(&mut s, "r1", ChatSetting::Archived(true), Outcome::Done);
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 1, archived: true, ..room("r1", "Agenda", 100) }, room("r2", "Budget", 200)]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()));
    // The ribbon still acts on it.
    let entries = s.chat_actions(ChatService::Talk, open_one.as_deref());
    let unarchive = entries.iter().find(|a| a.id == ChatActionId::Unarchive).unwrap();
    assert!(unarchive.possible);
    assert!(entries.iter().find(|a| a.id == ChatActionId::Rename).is_some_and(|a| a.possible));
    let (id, params) = (unarchive.command.unwrap(), unarchive.params.clone());
    s.run(id, &params).unwrap();
    assert!(listed_ids(&s).contains(&r("r1")), "back in All");
    assert_eq!(s.talk_chats.open.as_deref(), Some(r("r1").as_str()));
    done(s);
}

#[test]
fn a_right_click_list_read_marks_nothing_by_itself() {
    let mut s = menu_started("talk-actions-read");
    rooms(&mut s, ACCOUNT, vec![TalkRoom { unread: 3, last_read: 2, ..room("r2", "Budget", 200) }]);
    s.take_jobs();
    let entries = s.run("talk.actions", &json!({"chat": r("r2")})).unwrap();
    assert!(entries.as_array().is_some_and(|a| a.iter().any(|e| e["id"] == "markRead" && e["possible"] == true)));
    s.run("talk.actions", &json!({})).unwrap();
    assert!(s.take_jobs().is_empty(), "reading the menu asks nothing");
    assert_eq!(row(&s, "r2").unread, 3, "nothing marked");
    assert!(s.talk_chats.settling.is_empty());
    done(s);
}

/// The rule of an announcement (C3): "All messages" beats the account's direct-only rule,
/// "Nothing" silences even a mention, "Mentions only" takes a mention, the default follows the
/// account's rule (a mention counts as said to the user).
#[test]
fn level_all_beats_only_direct_and_never_silences() {
    let mut s = menu_started("talk-announce-levels");
    s.prefs.teams.notify_only_direct = true;
    rooms(
        &mut s,
        ACCOUNT,
        vec![
            TalkRoom { notification_level: 1, ..room("all", "All", 100) },
            TalkRoom { notification_level: 0, ..room("dflt", "Default", 100) },
            TalkRoom { notification_level: 2, ..room("ment", "Mentions", 100) },
            TalkRoom { notification_level: 3, ..room("never", "Never", 100) },
            TalkRoom { kind: ChatKind::OneOnOne, ..room("one", "Bob", 100) },
        ],
    );
    let naming = |token: &str, id: i64| ChatMessage {
        mentions: vec![Mention { id: 0, text: "@ana".into(), user_id: Some("ana".into()) }],
        ..message(token, id, user("bob", "Bob"))
    };
    let mut clock = NOW;
    let mut said = |s: &mut Session, token: &str, m: ChatMessage| {
        news(s, token, m);
        clock += 60;
        s.set_clock(clock, 0);
        announced(s).len()
    };
    assert_eq!(said(&mut s, "all", message("all", 1, user("bob", "Bob"))), 1, "All beats only-direct");
    assert_eq!(said(&mut s, "dflt", message("dflt", 2, user("bob", "Bob"))), 0, "the default follows only-direct");
    assert_eq!(said(&mut s, "dflt", naming("dflt", 3)), 1, "a mention is said to the user");
    assert_eq!(said(&mut s, "one", message("one", 4, user("bob", "Bob"))), 1, "a conversation of two is direct");
    assert_eq!(said(&mut s, "ment", message("ment", 5, user("bob", "Bob"))), 0);
    assert_eq!(said(&mut s, "ment", naming("ment", 6)), 1);
    assert_eq!(said(&mut s, "never", naming("never", 7)), 0, "Nothing silences even a mention");
    // A level chosen from the menu counts at once.
    s.run("talk.setNotify", &json!({"chat": r("dflt"), "level": "all"})).unwrap();
    assert_eq!(said(&mut s, "dflt", message("dflt", 8, user("bob", "Bob"))), 1);
    s.run("talk.setNotify", &json!({"chat": r("all"), "level": "never"})).unwrap();
    assert_eq!(said(&mut s, "all", naming("all", 9)), 0);
    // Notifications off beat everything.
    s.prefs.teams.notify = false;
    assert_eq!(said(&mut s, "one", message("one", 10, user("bob", "Bob"))), 0);
    done(s);
}

/// An agent never changes or takes away a conversation without the window asking; reading the
/// menu, filtering and copying a link run.
#[test]
fn every_change_to_a_conversation_asks_an_agent() {
    let s = menu_started("talk-set-asks");
    let registry = s.registry();
    let changes = [
        ("talk.setRead", json!({"read": true})),
        ("talk.setFavorite", json!({"on": true})),
        ("talk.setNotify", json!({"level": "all"})),
        ("talk.setCalls", json!({"on": true})),
        ("talk.setArchived", json!({"on": true})),
        ("talk.rename", json!({"name": "Plans"})),
        ("talk.describe", json!({"text": "Plans"})),
        ("talk.clearHistory", json!({})),
        ("talk.leave", json!({})),
        ("talk.deleteConversation", json!({})),
    ];
    for (id, params) in changes {
        let mut params = params;
        params["chat"] = json!(r("r1"));
        let spec = registry.get(id).unwrap_or_else(|| panic!("no such command: {id}"));
        assert!(spec.asks.is_some_and(|f| f(&s, &params)), "{id} asks agents first");
    }
    for id in ["talk.actions", "talk.filter", "talk.link"] {
        assert!(registry.get(id).unwrap().asks.is_none(), "{id} runs");
    }
    // Every command of the menu that changes a room is one of these.
    let entries = s.chat_actions(ChatService::Talk, Some(&r("r1")));
    for e in entries.iter().filter(|e| e.group != ActionGroup::View && e.group != ActionGroup::Share) {
        let Some(id) = e.command else { continue };
        assert!(registry.get(id).and_then(|c| c.asks).is_some_and(|f| f(&s, &e.params)), "{id} asks agents first");
    }
    done(s);
}
