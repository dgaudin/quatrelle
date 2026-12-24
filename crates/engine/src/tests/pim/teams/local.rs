// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a Teams chat's settings that Teams doesn't keep, kept on this computer only
//! (`teams.setFavorite`, `teams.setNotify`, `teams.mute`, `teams.setArchived`, `teams.remind`):
//! shown at once and handed to the worker, put back when it refuses; what they do to the news
//! announced, the list's order and filters; a message's reminder in the Reminders window, after
//! a restart too, rung once and snoozed here; every one of them asking an agent.

use quatrelle_model::pim::teams::{ChatSetting, LocalChat, News, NotifyLevel, SetReminder};

use super::*;
use crate::session::pim::chat_reminder_key;
use crate::{ActionGroup, ChatActionId, ChatService, DueReminder, TeamsAnnouncement};

use ChatActionId as A;

/// The clock at the start of each test, in seconds.
const T: i64 = 1_763_200_000;
const CHAT: &str = "19:chat1@thread.v2";
const OTHER: &str = "19:chat2@thread.v2";
const THIRD: &str = "19:chat3@thread.v2";

/// Teams on and signed in with chats 1 to 3 listed (chat 1 the newest), at [`T`].
fn local_session() -> Session {
    let mut s = signed_in(vec![row(1, 30), row(2, 20), row(3, 10)]);
    s.set_clock(T, 0);
    s
}

/// A new message `message` in `chat`, from someone of the organisation, in a group.
fn news(chat: &str, message: &str, mentions_me: bool) -> News {
    News {
        chat: chat.into(),
        message: message.into(),
        sender: "Marie Durand".into(),
        external: false,
        app: false,
        mentions_me,
        chat_name: Some("Support team".into()),
        direct: false,
        hidden: false,
        text: "Lunch at noon?".into(),
        at: T * 1_000,
        ..Default::default()
    }
}

/// The chats whose news were announced, at the session's clock.
fn announced(s: &mut Session, news: Vec<News>) -> Vec<String> {
    s.apply(teams_event(teams::Event::News { news }));
    s.take_teams_announcements().into_iter().map(|a: TeamsAnnouncement| a.chat).collect()
}

/// The settings kept on this computer as the worker says them, after a change or at start.
fn worker_says(s: &mut Session, chats: Vec<LocalChat>) {
    s.apply(teams_event(teams::Event::LocalSettings { chats, answered: true }));
}

/// The local settings the jobs taken hand to the worker.
fn local_jobs(s: &mut Session) -> Vec<(String, ChatSetting)> {
    teams_jobs(s)
        .into_iter()
        .filter_map(|j| match j {
            teams::Job::Local { chat, setting } => Some((chat, setting)),
            _ => None,
        })
        .collect()
}

fn listed(s: &Session) -> Vec<String> {
    s.teams_listed(false).iter().map(|r| r.id.clone()).collect()
}

fn local(chat: &str) -> LocalChat {
    LocalChat { chat: chat.into(), ..LocalChat::default() }
}

#[test]
fn never_and_mute_silence_teams_announcements() {
    let mut s = local_session();
    s.run("teams.setNotify", &json!({"chat": CHAT, "level": "never"})).unwrap();
    assert_eq!(local_jobs(&mut s), [(CHAT.to_string(), ChatSetting::Notify(NotifyLevel::Never))]);
    // Shown at once, before the worker's word: the row says it is muted.
    assert!(s.teams.row(CHAT).unwrap().muted);
    assert!(announced(&mut s, vec![news(CHAT, "m1", true)]).is_empty(), "Nothing: not even a mention");
    worker_says(&mut s, vec![LocalChat { level: NotifyLevel::Never, ..local(CHAT) }]);
    assert!(announced(&mut s, vec![news(CHAT, "m2", false)]).is_empty());
    assert_eq!(announced(&mut s, vec![news(OTHER, "m3", false)]), [OTHER], "the others' are");

    // Back to the default, then muted for an hour: nothing until it ends, then as before.
    s.run("teams.setNotify", &json!({"chat": CHAT, "level": "default"})).unwrap();
    s.run("teams.mute", &json!({"chat": CHAT, "until": T + 3_600})).unwrap();
    assert_eq!(
        local_jobs(&mut s),
        [(CHAT.to_string(), ChatSetting::Notify(NotifyLevel::Default)), (CHAT.to_string(), ChatSetting::MuteUntil(T + 3_600))]
    );
    worker_says(&mut s, vec![LocalChat { muted_until: T + 3_600, ..local(CHAT) }]);
    assert!(s.teams.row(CHAT).unwrap().muted);
    assert!(announced(&mut s, vec![news(CHAT, "m4", true)]).is_empty());
    s.set_clock(T + 3_601, 0);
    s.teams_focus(true);
    assert!(!s.teams.row(CHAT).unwrap().muted, "the mute ended");
    assert_eq!(announced(&mut s, vec![news(CHAT, "m5", false)]), [CHAT]);

    // A mute lifted at once; a time past or more than a year away is refused before any job.
    s.run("teams.mute", &json!({"chat": CHAT, "until": T + 7_200})).unwrap();
    s.run("teams.mute", &json!({"chat": CHAT, "until": 0})).unwrap();
    assert!(!s.teams.row(CHAT).unwrap().muted);
    assert_eq!(local_jobs(&mut s).last(), Some(&(CHAT.to_string(), ChatSetting::MuteUntil(0))));
    assert!(s.run("teams.mute", &json!({"chat": CHAT, "until": T - 1})).is_err());
    assert!(s.run("teams.mute", &json!({"chat": CHAT, "until": T + 400 * 86_400})).is_err());
    assert!(s.run("teams.setNotify", &json!({"chat": CHAT, "level": "loud"})).is_err());
    assert!(s.run("teams.setNotify", &json!({"chat": "19:unknown@thread.v2", "level": "never"})).is_err());
    assert!(local_jobs(&mut s).is_empty(), "nothing refused was handed over");
}

#[test]
fn mentions_only_announces_a_mention() {
    let mut s = local_session();
    s.run("teams.setNotify", &json!({"chat": CHAT, "level": "mentions"})).unwrap();
    assert!(announced(&mut s, vec![news(CHAT, "m1", false)]).is_empty());
    assert_eq!(announced(&mut s, vec![news(CHAT, "m2", true)]), [CHAT]);
    assert!(!s.teams.row(CHAT).unwrap().muted, "mentions still come");

    // "All messages" beats the account's rule of direct messages only; the default follows it.
    s.prefs.teams.notify_only_direct = true;
    s.run("teams.setNotify", &json!({"chat": OTHER, "level": "all"})).unwrap();
    s.set_clock(T + 600, 0);
    assert_eq!(announced(&mut s, vec![news(OTHER, "m3", false), news(THIRD, "m4", false)]), [OTHER]);
    // Notifications off for the account: nothing, whatever the chat says.
    s.prefs.teams.notify = false;
    assert!(announced(&mut s, vec![news(OTHER, "m5", true)]).is_empty());
}

#[test]
fn teams_favorites_come_first() {
    let mut s = local_session();
    assert_eq!(listed(&s), [CHAT, OTHER, THIRD], "by activity");
    s.run("teams.setFavorite", &json!({"chat": THIRD, "on": true})).unwrap();
    assert_eq!(local_jobs(&mut s), [(THIRD.to_string(), ChatSetting::Favorite(true))]);
    assert_eq!(listed(&s), [THIRD, CHAT, OTHER], "the favourite first, at once");
    assert!(s.teams.row(THIRD).unwrap().favorite);
    worker_says(&mut s, vec![LocalChat { favorite: true, ..local(THIRD) }]);
    // Graph's own row never says it: what is kept here stays on it.
    s.apply(teams_event(teams::Event::Chats { rows: vec![ChatRow { unread: 2, ..row(3, 15) }] }));
    assert_eq!(listed(&s), [THIRD, CHAT, OTHER]);
    assert!(s.teams.row(THIRD).unwrap().favorite);
    // The Favorites view shows them alone; the menu offers to remove it.
    s.run("teams.filter", &json!({"filter": "favorites"})).unwrap();
    assert_eq!(listed(&s), [THIRD]);
    let entries = s.chat_actions(ChatService::Teams, Some(THIRD));
    let un = entries.iter().find(|a| a.id == A::Unfavorite).unwrap();
    assert!(un.possible && un.local && un.group == ActionGroup::Local);
    assert_eq!(un.params, json!({"chat": THIRD, "on": false}));

    // Read back at the next start, as the worker reads its file.
    let mut again = local_session();
    assert_eq!(listed(&again), [CHAT, OTHER, THIRD], "nothing known yet");
    worker_says(&mut again, vec![LocalChat { favorite: true, ..local(THIRD) }]);
    assert_eq!(listed(&again), [THIRD, CHAT, OTHER]);

    // Signed out: nothing of them stays on screen.
    again.apply(teams_event(teams::Event::Status { status: Status::SignedOut }));
    assert!(again.teams.local.is_empty());
}

/// Archived, a chat leaves "All" for the Archived view; a new message leaves it there, as Talk
/// does by default; it keeps its notifications; Unarchive brings it back.
#[test]
fn an_archived_chat_leaves_the_main_list_and_comes_back_as_talk_does() {
    let mut s = local_session();
    s.run("teams.setArchived", &json!({"chat": OTHER, "on": true})).unwrap();
    assert_eq!(local_jobs(&mut s), [(OTHER.to_string(), ChatSetting::Archived(true))]);
    assert_eq!(listed(&s), [CHAT, THIRD]);
    worker_says(&mut s, vec![LocalChat { archived: true, ..local(OTHER) }]);
    s.run("teams.filter", &json!({"filter": "archived"})).unwrap();
    assert_eq!(listed(&s), [OTHER]);
    s.run("teams.filter", &json!({"filter": "all"})).unwrap();

    // A new message: it stays archived, its news announced as its notifications say.
    s.apply(teams_event(teams::Event::Chats { rows: vec![ChatRow { unread: 1, ..row(2, 99) }] }));
    assert_eq!(announced(&mut s, vec![news(OTHER, "m1", false)]), [OTHER]);
    assert_eq!(listed(&s), [CHAT, THIRD]);
    assert!(s.teams.row(OTHER).unwrap().archived);
    let entries = s.chat_actions(ChatService::Teams, Some(OTHER));
    let un = entries.iter().find(|a| a.id == A::Unarchive).unwrap();
    assert!(un.possible && un.local);

    s.run("teams.setArchived", &json!({"chat": OTHER, "on": false})).unwrap();
    assert_eq!(listed(&s), [OTHER, CHAT, THIRD], "back, by its activity");
    assert_eq!(local_jobs(&mut s), [(OTHER.to_string(), ChatSetting::Archived(false))]);
}

/// A message's reminder kept here comes due in the Reminders window at its time, also when
/// Quatrelle was closed then; dismissed, it never rings again, after a restart neither.
#[test]
fn a_local_reminder_comes_due_even_after_a_restart() {
    let mut s = local_session();
    open(&mut s, CHAT);
    s.apply(teams_event(teams::Event::Messages { chat: CHAT.into(), messages: vec![msg(CHAT, 1)], fresh: false, older: false }));
    s.take_jobs();
    let at = T + 600;
    s.run("teams.remind", &json!({"chat": CHAT, "message": "m1", "at": at})).unwrap();
    assert_eq!(local_jobs(&mut s), [(CHAT.to_string(), ChatSetting::Remind { message: "m1".into(), at })]);
    let kept = LocalChat { reminders: vec![SetReminder { room: CHAT.into(), message: "m1".into(), at }], ..local(CHAT) };
    worker_says(&mut s, vec![kept.clone()]);
    assert!(s.due_reminders(T).iter().all(|r| r.chat.is_none()), "not yet");
    let entries = s.message_actions(ChatService::Teams, CHAT, "m1");
    let un = entries.iter().find(|a| a.id == A::Unremind).unwrap();
    assert!(un.possible && un.local);
    assert_eq!(un.params, json!({"chat": CHAT, "message": "m1", "at": 0}));

    // Closed, then started after its time: due at once, from what the worker read back.
    let restart = |prefs: &crate::Prefs, now: i64| {
        let mut s = local_session();
        s.prefs = prefs.clone();
        s.set_clock(now, 0);
        worker_says(&mut s, vec![kept.clone()]);
        s
    };
    let mut s = restart(&s.prefs, at + 100);
    let due: Vec<DueReminder> = s.due_reminders(at + 100).into_iter().filter(|r| r.chat.is_some()).collect();
    let key = chat_reminder_key(ChatService::Teams, CHAT, "m1", at);
    assert_eq!(due.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), [key.as_str()]);
    let c = due[0].chat.as_ref().unwrap();
    assert_eq!((c.service, c.chat.as_str(), c.message.as_str(), c.conversation.as_str()), (ChatService::Teams, CHAT, "m1", "Chat 1"));
    assert_eq!(due[0].due, at);
    let listed = s.run("reminders.list", &json!({})).unwrap();
    assert_eq!(listed[0]["chat"]["service"], "teams");

    // Dismissed: its key answered, and the reminder taken off the file.
    s.run("reminders.dismiss", &json!({"key": key})).unwrap();
    assert!(s.due_reminders(at + 100).iter().all(|r| r.chat.is_none()));
    assert_eq!(local_jobs(&mut s), [(CHAT.to_string(), ChatSetting::Remind { message: "m1".into(), at: 0 })]);
    // Even when the file still has it (that change not made yet), it rings once.
    let s = restart(&s.prefs, at + 200);
    assert!(s.due_reminders(at + 200).iter().all(|r| r.chat.is_none()), "{:?}", s.prefs.reminders);
}

#[test]
fn snoozing_a_teams_reminder_changes_it_here() {
    let mut s = local_session();
    let at = T - 60;
    let kept = LocalChat { reminders: vec![SetReminder { room: CHAT.into(), message: "m1".into(), at }], ..local(CHAT) };
    worker_says(&mut s, vec![kept.clone()]);
    let key = chat_reminder_key(ChatService::Teams, CHAT, "m1", at);
    assert_eq!(s.due_reminders(T).into_iter().filter_map(|r| r.chat.map(|_| r.key)).collect::<Vec<_>>(), std::slice::from_ref(&key));

    // Five minutes: a new time here, at once; due again then, under its own key.
    s.run("reminders.snooze", &json!({"key": key, "minutes": 5})).unwrap();
    assert_eq!(local_jobs(&mut s), [(CHAT.to_string(), ChatSetting::Remind { message: "m1".into(), at: T + 300 })]);
    assert!(s.due_reminders(T).iter().all(|r| r.chat.is_none()));
    let later = chat_reminder_key(ChatService::Teams, CHAT, "m1", T + 300);
    assert_eq!(s.due_reminders(T + 301).into_iter().filter_map(|r| r.chat.map(|_| r.key)).collect::<Vec<_>>(), [later]);

    // The worker refused it: put back as it said, due again, and said.
    s.apply(teams_event(teams::Event::LocalRefused { chat: CHAT.into(), why: teams::LOCAL_UNWRITTEN.into() }));
    assert_eq!(s.due_reminders(T).into_iter().filter_map(|r| r.chat.map(|_| r.key)).collect::<Vec<_>>(), [key]);
    assert!(s.notices.iter().any(|n| n.text == teams::LOCAL_UNWRITTEN && n.error), "{:?}", s.notices);
}

/// A setting the worker refuses is put back as it last said them, with why; a why it doesn't
/// know is said as one it does.
#[test]
fn a_refused_local_setting_is_put_back_and_said() {
    let mut s = local_session();
    s.run("teams.setFavorite", &json!({"chat": OTHER, "on": true})).unwrap();
    assert_eq!(listed(&s), [OTHER, CHAT, THIRD]);
    s.apply(teams_event(teams::Event::LocalRefused { chat: OTHER.into(), why: teams::LOCAL_TOO_MANY_CHATS.into() }));
    assert_eq!(listed(&s), [CHAT, OTHER, THIRD]);
    assert!(!s.teams.row(OTHER).unwrap().favorite);
    assert!(s.notices.iter().any(|n| n.text == teams::LOCAL_TOO_MANY_CHATS));
    s.run("teams.setArchived", &json!({"chat": CHAT, "on": true})).unwrap();
    s.apply(teams_event(teams::Event::LocalRefused { chat: CHAT.into(), why: "<b>server text</b>".into() }));
    assert!(!s.teams.row(CHAT).unwrap().archived);
    assert!(s.notices.iter().all(|n| !n.text.contains("server text")));
    assert!(s.notices.iter().any(|n| n.text == teams::LOCAL_UNWRITTEN));
    // What the worker says is bounded again: an id too long, a reminder of another chat, passed
    // over; a chat past the list's rows keeps its settings.
    let long = "x".repeat(teams::MAX_ID + 1);
    let stray = SetReminder { room: OTHER.into(), message: "m1".into(), at: T + 60 };
    worker_says(
        &mut s,
        vec![
            LocalChat { favorite: true, ..local(&long) },
            LocalChat { favorite: true, ..local("19:far@thread.v2") },
            LocalChat { reminders: vec![stray], ..local(CHAT) },
        ],
    );
    assert!(!s.teams.local.contains_key(&long));
    assert!(!s.teams.local.contains_key(CHAT), "nothing of its own left");
    assert!(s.teams.local.contains_key("19:far@thread.v2"));
}

/// A chat left stays listed, read-only, with its settings kept here (they can still change); so
/// does one Teams doesn't let be read.
#[test]
fn a_left_or_unreadable_chat_keeps_what_is_kept_here() {
    let mut s = signed_in(vec![ChatRow { left: true, ..row(1, 30) }, ChatRow { unreadable: true, ..row(2, 20) }]);
    s.prefs.teams.show_unreadable = true;
    for chat in [CHAT, OTHER] {
        let local: Vec<ChatActionId> =
            s.chat_actions(ChatService::Teams, Some(chat)).into_iter().filter(|a| a.local && a.possible).map(|a| a.id).collect();
        assert_eq!(local, [A::Favorite, A::Notifications, A::Mute, A::Archive], "{chat}");
        s.run("teams.setFavorite", &json!({"chat": chat, "on": true})).unwrap();
    }
    assert_eq!(local_jobs(&mut s).len(), 2);
}

/// An agent never changes what is kept here without the window asking; every local entry of the
/// menus says it is local, and runs one of those.
#[test]
fn every_change_to_a_conversation_asks_an_agent() {
    let mut s = local_session();
    open(&mut s, CHAT);
    s.apply(teams_event(teams::Event::Messages { chat: CHAT.into(), messages: vec![msg(CHAT, 1)], fresh: false, older: false }));
    let registry = s.registry();
    let changes = [
        ("teams.setFavorite", json!({"on": true})),
        ("teams.setNotify", json!({"level": "never"})),
        ("teams.mute", json!({"until": T + 3_600})),
        ("teams.setArchived", json!({"on": true})),
        ("teams.remind", json!({"message": "m1", "at": T + 600})),
    ];
    for (id, params) in changes {
        let mut params = params;
        params["chat"] = json!(CHAT);
        let spec = registry.get(id).unwrap_or_else(|| panic!("no such command: {id}"));
        assert!(spec.asks.is_some_and(|f| f(&s, &params)), "{id} asks agents first");
    }
    let mut entries = s.chat_actions(ChatService::Teams, Some(CHAT));
    entries.extend(s.message_actions(ChatService::Teams, CHAT, "m1"));
    let local: Vec<ChatActionId> = entries.iter().filter(|e| e.local).map(|e| e.id).collect();
    assert_eq!(local, [A::Favorite, A::Notifications, A::Mute, A::Archive, A::Remind, A::Unremind]);
    for e in entries.iter().filter(|e| e.local) {
        let id = e.command.unwrap_or_else(|| panic!("{:?} runs no command", e.id));
        assert!(registry.get(id).and_then(|c| c.asks).is_some_and(|f| f(&s, &e.params)), "{id} asks agents first");
        assert!(e.group == ActionGroup::Local || e.group == ActionGroup::Message, "{:?}", e.id);
    }
}

/// The note that these settings stay on this computer is read once: the preference is set, it
/// asks nothing of an agent (it only quiets a note), and it is saved with the others.
#[test]
fn the_note_on_local_settings_is_read_once_and_kept() {
    let mut s = local_session();
    assert!(!s.prefs.teams_local_noted, "not read at first");
    let registry = s.registry();
    let spec = registry.get("teams.localNoted").expect("the command");
    assert!(spec.asks.is_none(), "it only quiets a note");
    s.run("teams.localNoted", &json!({"chat": ["junk"]})).unwrap();
    assert!(s.prefs.teams_local_noted);
    let back: crate::Prefs = serde_json::from_str(&serde_json::to_string(&s.prefs).unwrap()).unwrap();
    assert!(back.teams_local_noted, "kept with the preferences");
}

/// Found in the final review (M1): snoozing a conversation's reminder sets a new one (on Talk's
/// server, or kept here for Teams'), as `talk.remind` and `teams.remind` do, which ask: so does
/// the snooze, for an agent. A calendar's snooze runs as it did.
#[test]
fn snoozing_a_conversation_s_reminder_asks_an_agent() {
    let s = local_session();
    let registry = s.registry();
    let spec = registry.get("reminders.snooze").expect("the command");
    let asks = |key: &str| spec.asks.is_some_and(|f| f(&s, &json!({"key": key, "minutes": 5})));
    assert!(asks(&chat_reminder_key(ChatService::Teams, CHAT, "m1", T - 60)), "a Teams message's");
    let row = quatrelle_model::pim::talk::row_id("sample", "r1");
    assert!(asks(&chat_reminder_key(ChatService::Talk, &row, "17", T - 60)), "a Talk message's");
    assert!(!asks(&format!("sample|ev-1|{T}")), "a calendar's runs unasked");
    assert!(!spec.asks.is_some_and(|f| f(&s, &json!({"minutes": 5}))), "no key: refused, nothing to ask");
}

/// Found in the final review (B1): the worker also says the settings unasked (its file opened,
/// conversations forgotten): that word answers no change, and the changes still waiting stay
/// shown until their own answers come, in order.
#[test]
fn settings_said_unasked_answer_no_change() {
    let mut s = local_session();
    s.run("teams.setFavorite", &json!({"chat": OTHER, "on": true})).unwrap();
    s.run("teams.setArchived", &json!({"chat": THIRD, "on": true})).unwrap();
    // Said unasked before either change was made: both still show.
    s.apply(teams_event(teams::Event::LocalSettings { chats: Vec::new(), answered: false }));
    assert!(s.teams.row(OTHER).unwrap().favorite, "the favourite still waits");
    assert!(s.teams.row(THIRD).unwrap().archived, "the archive still waits");
    // The first one answered: the second still waits, shown.
    let fav = LocalChat { favorite: true, ..local(OTHER) };
    s.apply(teams_event(teams::Event::LocalSettings { chats: vec![fav], answered: true }));
    assert!(s.teams.row(OTHER).unwrap().favorite);
    assert!(s.teams.row(THIRD).unwrap().archived, "its own answer hasn't come");
    // The second refused: put back, the first stays.
    s.apply(teams_event(teams::Event::LocalRefused { chat: THIRD.into(), why: teams::LOCAL_UNWRITTEN.into() }));
    assert!(!s.teams.row(THIRD).unwrap().archived);
    assert!(s.teams.row(OTHER).unwrap().favorite);
}

/// Found in the final review (B2): a reminder past the time the window lists it (30 days, its
/// answer a day longer) is kept nowhere: the worker's word drops it, and it takes none of the
/// 500 places.
#[test]
fn a_reminder_past_its_time_in_the_window_takes_no_place() {
    let mut s = local_session();
    let old = T - teams::CHAT_REMINDER_KEPT - 2 * 86_400;
    let reminders: Vec<SetReminder> =
        (0..teams::MAX_LOCAL_REMINDERS).map(|i| SetReminder { room: CHAT.into(), message: format!("m-{i}"), at: old }).collect();
    worker_says(&mut s, vec![LocalChat { reminders, ..local(CHAT) }]);
    assert!(s.due_reminders(T).iter().all(|r| r.chat.is_none()), "not listed");
    s.run("teams.remind", &json!({"chat": OTHER, "message": "m1", "at": T + 600})).unwrap();
    assert_eq!(local_jobs(&mut s), [(OTHER.to_string(), ChatSetting::Remind { message: "m1".into(), at: T + 600 })]);
    assert!(s.teams.local.get(CHAT).is_none_or(|c| c.reminders.is_empty()), "dropped as it came in");
}

/// Found in the final review (B6): a reminder's key is `teams|<chat>|<message>|<time>`, taken
/// apart from the end: a message's id with a `|` would name another message and another chat.
/// Such a reminder is refused before any job, and one the worker says is passed over.
#[test]
fn a_reminder_on_a_message_id_with_a_bar_is_refused() {
    let mut s = local_session();
    let r = s.run("teams.remind", &json!({"chat": CHAT, "message": "a|b", "at": T + 600}));
    assert!(r.is_err(), "{r:?}");
    assert!(local_jobs(&mut s).is_empty(), "nothing handed over");
    let odd = SetReminder { room: CHAT.into(), message: "a|b".into(), at: T - 60 };
    worker_says(&mut s, vec![LocalChat { reminders: vec![odd], ..local(CHAT) }]);
    assert!(s.due_reminders(T).iter().all(|r| r.chat.is_none()), "passed over");
}
