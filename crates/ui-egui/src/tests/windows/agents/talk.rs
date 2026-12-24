// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the question about an agent's Talk command says: the account, the conversation
//! and how many are in it, each person with what they are and their id, the words that go, whole.
//! Every command that asks is here, and one that isn't fails. What can't be named is said and
//! can't be allowed; what changed since it was asked is asked again; the sound sent is the one
//! that was there when it was asked.

use std::collections::BTreeSet;

use quatrelle_engine::model::pim::talk::{
    self, ClearAfter, ListedRoom, NoteActor, NoteKind, Noticed, Predefined, TalkInvitation, TalkLater, TalkMember, TalkNote, TalkNotice, TalkPick,
    TalkPoll, TalkRole, TalkRoom, TalkSource, row_id,
};
use quatrelle_engine::model::pim::teams::{
    Attachment, Block, ChatKind, ChatMessage, ChatText, OutKind, OutState, Outgoing, Run, Sender, Status, ThreadSummary,
};
use quatrelle_engine::model::{Job, NextcloudCaps, TalkFields};
use quatrelle_engine::{TalkListed, TalkMembers};

use super::sending::agents_in;
use super::*;

const SERVER: &str = "https://cloud.example";
/// Someone's id on a server whose ids say nothing.
const BRUNO: &str = "6f1c2a90-bruno";
const LINK: &str = "https://cloud.example/call/meet1";

fn event(e: talk::Event) -> MailEvent {
    MailEvent::Talk { event: e }
}

fn chat(token: &str) -> String {
    row_id("sample", token)
}

fn user(id: &str, name: &str) -> Sender {
    Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None }
}

fn text(words: &str) -> ChatText {
    ChatText { blocks: vec![Block { runs: vec![Run { text: words.into(), ..Run::default() }], ..Block::default() }] }
}

fn message(id: i64, sender: Sender, words: &str) -> ChatMessage {
    let at = (NOW - 600 + id) * 1000;
    ChatMessage {
        id: id.to_string(),
        chat: "r1".into(),
        sender,
        created: at,
        modified: at,
        body: text(words),
        replyable: true,
        ..ChatMessage::default()
    }
}

fn going_out(local: &str, what: OutKind, words: &str) -> Outgoing {
    let body = if words.is_empty() { ChatText::default() } else { text(words) };
    Outgoing {
        seq: 1,
        local: local.into(),
        chat: chat("r1"),
        body,
        mentions: vec![],
        what,
        parts: vec![],
        state: OutState::Waiting,
        thread: None,
        title: None,
        ..Default::default()
    }
}

fn pick(source: TalkSource, id: &str, name: &str) -> TalkPick {
    TalkPick { source, id: id.into(), name: name.into(), detail: String::new() }
}

/// The conversations: "Roof quote", which the user moderates, the open one; "Customers", anyone
/// with its link joining; one of two with Carl; one on another server.
fn listed() -> Vec<TalkRoom> {
    let room = |token: &str, name: &str, kind| TalkRoom {
        token: token.into(),
        name: name.into(),
        kind,
        participant_type: 1,
        can_leave: true,
        can_delete: true,
        last_activity: 100,
        ..TalkRoom::default()
    };
    vec![
        room("r1", "Roof quote", ChatKind::Group),
        room("pub", "Customers", ChatKind::Public),
        TalkRoom { peer: Some("carl-7".into()), ..room("two", "Carl Exemple", ChatKind::OneOnOne) },
        TalkRoom { federated: true, ..room("far", "Elsewhere", ChatKind::Group) },
    ]
}

fn list(a: &mut MailApp, rooms: Vec<TalkRoom>) {
    let invitation =
        TalkInvitation { id: 4, server: "other.example".into(), room: "Site visit".into(), inviter: "Remy".into(), remote_token: "far1".into() };
    a.session.apply(event(talk::Event::Rooms { account: "sample".into(), rooms, invitations: vec![invitation], full: true }));
}

fn members(a: &mut MailApp, people: Vec<TalkMember>) {
    a.session.talk_chats.groups.members = Some(TalkMembers { chat: chat("r1"), people, ..TalkMembers::default() });
    // Put there by hand: something moves all the same, as an event would tell it.
    let _ = a.session.run("nothing", &json!({}));
}

fn member(attendee: i64, source: TalkSource, id: &str, name: &str) -> TalkMember {
    TalkMember { attendee, source, id: id.into(), name: name.into(), role: Some(TalkRole::User), me: false }
}

fn poll() -> TalkPoll {
    TalkPoll { id: 7, question: "Which day for the roof?".into(), options: vec!["Monday".into(), "Tuesday".into()], ..TalkPoll::default() }
}

/// Agents let in over an account whose Talk has all this: conversations, people the directory gave
/// and those of "Roof quote", messages, a poll, one going out, an invitation, a call, a private
/// reply under way, ready-made status messages, a meeting and a mail open.
fn talking(name: &str) -> (MailApp, egui::Context) {
    let (mut a, ctx) = agents_in(name);
    let s = &mut a.session;
    let inbox = s.list.first().map(|m| m.key.to_id()).expect("a mail");
    s.run("list.open", &json!({"key": inbox})).unwrap();
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    let server = s.account("sample").unwrap().config.nextcloud.clone().unwrap();
    s.apply(MailEvent::NextcloudSignedIn { account: "sample".into(), server, user: Some("ana".into()), error: None });
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        max_length: 32_000,
        polls: true,
        voice: true,
        reactions: true,
        edit_messages: true,
        delete_messages: true,
        user_status: true,
        create_groups: true,
        note: true,
        threads: true,
        ..NextcloudCaps::default()
    };
    s.talk_chats.threads.apart = true;
    s.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    list(&mut a, listed());
    let s = &mut a.session;
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::UpToDate }));
    s.run("talk.open", &json!({"chat": chat("r1")})).unwrap();
    let plan = Attachment::Shared {
        id: "9".into(),
        name: "plan.pdf".into(),
        path: Some("/Talk/plan.pdf".into()),
        link: None,
        size: None,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    };
    let messages = vec![
        message(10, user(BRUNO, "Bruno Mod\u{202E}\nele"), "Lunch at noon?"),
        message(11, user("ana", "Ana Exemple"), "The quote is ready"),
        ChatMessage { attachments: vec![plan], ..message(12, Sender::Guest { id: "g1".into(), name: "Eve".into() }, "") },
    ];
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false }));
    s.apply(event(talk::Event::People { account: "sample".into(), room: "r1".into(), people: vec![], count: 12 }));
    let tiles = ThreadSummary { root: "10".into(), title: Some("The\u{202E} tiles".into()), replies: 4, ..ThreadSummary::default() };
    s.apply(event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![tiles], up_to: 12 }));
    s.talk_chats.polls.known.insert(7, poll());
    let delete = OutKind::Delete { message: "11".into(), created: 0 };
    let outgoing = vec![going_out("talk-1", OutKind::Send, "On my way"), going_out("talk-2", delete, "")];
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing }));
    s.run("talk.people", &json!({"account": "sample", "query": "o"})).unwrap();
    let ask = s.talk_chats.groups.found.as_ref().unwrap().ask;
    let people = vec![
        pick(TalkSource::User, BRUNO, "Bruno Modele"),
        pick(TalkSource::User, "carl-7", "Carl Exemple"),
        pick(TalkSource::Group, "gr-roofers", "Roofers"),
        pick(TalkSource::Email, "gus@example.org", "Gus"),
    ];
    s.apply(event(talk::Event::FoundPeople { account: "sample".into(), ask, people, failed: false }));
    let ask = s.run("talk.predefinedStatuses", &json!({"account": "sample"})).unwrap()["ask"].as_u64().unwrap();
    let ready = Predefined { id: "site".into(), icon: "\u{1F3D7}".into(), message: "On the site".into(), clear: ClearAfter::Minutes(240) };
    s.apply(event(talk::Event::Predefined { account: "sample".into(), ask, list: vec![ready] }));
    s.run("talk.replyPrivately", &json!({"chat": chat("r1"), "message": "10"})).unwrap();
    let note = TalkNote {
        id: 3,
        token: "two".into(),
        kind: NoteKind::Call,
        at: s.clock.now,
        actor: Some(NoteActor { id: "carl-7".into(), name: "Carl Exemple".into(), guest: false, federated: None }),
        should_notify: true,
        room_name: String::new(),
    };
    let notice = TalkNotice { note, what: Noticed::Ringing, fresh: true };
    s.apply(event(talk::Event::Notices { account: "sample".into(), notices: vec![notice], first: false }));
    let fields = TalkFields { title: "Roof review".into(), start: NOW, end: NOW + 3600, series: false };
    s.talk.sent.insert(LINK.into(), fields);
    let later = TalkLater { id: "12".into(), text: "See you at nine".into(), at: NOW + 3_600, ..TalkLater::default() };
    s.apply(event(talk::Event::LatersRead { account: "sample".into(), room: "pub".into(), ask: 0, result: Ok(vec![later]) }));
    let lunch = ListedRoom { token: "lunch".into(), name: "Office\u{202E} life".into(), ..ListedRoom::default() };
    s.talk_chats.entering.listed = Some(TalkListed { account: "sample".into(), rooms: vec![lunch], ..TalkListed::default() });
    members(&mut a, vec![member(118, TalkSource::User, BRUNO, "Bruno Modele"), member(5, TalkSource::Group, "gr-roofers", "Roofers")]);
    a.session.take_jobs();
    (a, ctx)
}

/// The question asked for `command` with `params`, still waiting.
pub(super) fn asks(a: &mut MailApp, command: &str, params: &serde_json::Value) -> u64 {
    match a.agent_request("engine.execute", &json!({"command": command, "params": params})) {
        AgentAnswer::Asking(t) => t,
        other => panic!("{command} with {params}: {other:?}"),
    }
}

pub(super) fn waiting(a: &MailApp, t: u64) -> &crate::app::AgentAsk {
    a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("asked")
}

/// What the question about `command` says: its lines, then the texts that go; and whether it can
/// be allowed.
pub(super) fn question(a: &mut MailApp, command: &str, params: &serde_json::Value) -> (Vec<String>, bool) {
    let t = asks(a, command, params);
    let ask = waiting(a, t);
    let said = (ask.about.iter().chain(&ask.texts).cloned().collect(), !ask.unnamed && !ask.waits);
    assert!(a.agent_withdraw(t));
    said
}

fn talk_jobs(a: &mut MailApp) -> Vec<talk::Job> {
    a.session.take_jobs().into_iter().filter_map(|j| if let Job::Talk { job } = j { Some(job) } else { None }).collect()
}

/// A sound an agent has at hand, in a folder of the test's.
fn sound(name: &str, more: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("quatrelle-agent-{name}-{}.wav", std::process::id()));
    let mut bytes = b"RIFF\x2C\x00\x00\x00WAVEfmt ".to_vec();
    bytes.extend_from_slice(more);
    std::fs::write(&path, bytes).unwrap();
    path
}

const ROOF: &str = "Conversation: “Roof quote” (r1) · Participants: 12";
const PERSON: &str = "Person: “Bruno Modele” (6f1c2a90-bruno)";
const GROUP: &str = "Group: “Roofers” (gr-roofers)";
const JOINS: &str = "Everyone in the group or team joins; people added to it later may join too";
const LUNCH: &str = "Message from “Bruno Mod ele” (6f1c2a90-bruno): “Lunch at noon?”";
const MINE: &str = "Message from “Ana Exemple” (ana): “The quote is ready”";
const LOST: &str = "It will be deleted for all its participants: its messages will be lost for everyone.";
const OPEN: &str = "Anyone with the link can join, with no account";

/// Every command of Talk's that asks: params that name what is there, and what the question says.
fn every_question(voice: &str) -> Vec<(&'static str, serde_json::Value, Vec<&'static str>)> {
    let (r1, group) = (chat("r1"), json!({"source": "group", "id": "gr-roofers"}));
    let bruno = json!({"source": "user", "id": BRUNO});
    vec![
        ("talk.createMeeting", json!({"summary": "Site visit", "start": "2026-12-10T12:00"}), vec!["Event: “Site visit”, "]),
        (
            "talk.updateMeeting",
            json!({"account": "sample", "link": LINK, "summary": "Moved", "start": "2026-12-10"}),
            vec!["Event: “Roof review”, ", "Event: “Moved”, "],
        ),
        ("talk.deleteMeeting", json!({"account": "sample", "link": LINK}), vec!["Event: “Roof review”, ", LOST]),
        (
            "talk.sendPrivately",
            json!({"chat": r1, "message": "10", "text": "Between us"}),
            vec!["Person: “Bruno Mod ele” (6f1c2a90-bruno)", "Between us"],
        ),
        ("talk.pin", json!({"chat": r1, "message": "10", "on": true}), vec![ROOF, LUNCH, "Pin"]),
        ("talk.remind", json!({"chat": r1, "message": "10", "at": NOW + 3600}), vec![ROOF, LUNCH, "Reminder: "]),
        ("talk.unreadFrom", json!({"chat": r1, "message": "10"}), vec![ROOF, LUNCH]),
        ("talk.setStatus", json!({"status": "dnd"}), vec!["Status: Do not disturb"]),
        (
            "talk.setStatusMessage",
            json!({"predefined": "site", "account": "sample"}),
            vec!["Status message: \u{1F3D7} On the site", "Clear after: 4 hours"],
        ),
        ("talk.clearStatusMessage", json!({"all": true}), vec![]),
        (
            "talk.startWith",
            json!({"account": "sample", "people": [bruno, group], "text": "Hello all"}),
            vec![PERSON, GROUP, "Group name: Bruno Modele, Roofers", JOINS, "Hello all"],
        ),
        (
            "talk.addPeople",
            json!({"chat": r1, "people": [bruno, group, {"source": "email", "id": "gus@example.org"}]}),
            vec![
                ROOF,
                PERSON,
                GROUP,
                "E-mail: “Gus” (gus@example.org)",
                JOINS,
                "The server sends them an invitation; guests may then join with the link",
            ],
        ),
        ("talk.removePerson", json!({"chat": r1, "person": 118}), vec![ROOF, PERSON, "They will no longer see its messages."]),
        ("talk.setModerator", json!({"chat": r1, "person": 118, "on": true}), vec![ROOF, PERSON, "Make a moderator"]),
        (
            "talk.createPoll",
            json!({"chat": r1, "question": "Which roof?", "options": ["Slate", "Tiles"], "anonymous": true}),
            vec![ROOF, "Question: Which roof?", "Answer 1: Slate", "Answer 2: Tiles", "Anonymous poll"],
        ),
        ("talk.vote", json!({"chat": r1, "poll": "7", "options": [1]}), vec![ROOF, "Question: Which day for the roof?", "Your vote: Tuesday"]),
        (
            "talk.closePoll",
            json!({"chat": r1, "poll": "7"}),
            vec![ROOF, "Question: Which day for the roof?", "End this poll? Nobody will be able to vote any more."],
        ),
        (
            "talk.sendVoice",
            json!({"chat": r1, "path": voice, "replyTo": "11"}),
            vec![ROOF, "File: ", "Size: ", "In answer to “Ana Exemple” (ana): “The quote is ready”"],
        ),
        ("talk.setRead", json!({"chat": chat("pub"), "read": false}), vec!["Conversation: “Customers” (pub)", OPEN, "Mark as unread"]),
        ("talk.setFavorite", json!({"chat": chat("two"), "on": false}), vec!["Conversation: “Carl Exemple” (carl-7)", "Remove from Favorites"]),
        ("talk.setNotify", json!({"chat": r1, "level": "mentions"}), vec![ROOF, "Notifications: Mentions only"]),
        ("talk.setCalls", json!({"chat": r1, "on": false}), vec![ROOF, "Notifications of calls: Off"]),
        (
            "talk.setArchived",
            json!({"chat": chat("far"), "on": true}),
            vec!["Conversation: “Elsewhere” (far)", "This conversation is on another Nextcloud server", "Archive"],
        ),
        ("talk.rename", json!({"chat": r1, "name": "Roof bill"}), vec![ROOF, "Name: Roof bill"]),
        ("talk.describe", json!({"chat": r1, "text": "Two lines\nof it"}), vec![ROOF, "Two lines\nof it"]),
        ("talk.clearHistory", json!({"chat": r1}), vec![ROOF, "Its messages will be deleted for all its participants."]),
        ("talk.leave", json!({"chat": r1}), vec![ROOF, "You will no longer receive its messages. To come back, you will have to be invited again."]),
        ("talk.deleteConversation", json!({"chat": r1}), vec![ROOF, LOST]),
        ("talk.send", json!({"text": "Hello @Bruno", "mentions": [[6, 12, "all"]]}), vec![ROOF, "Hello @\"all\""]),
        ("talk.react", json!({"chat": r1, "message": "10", "emoji": "\u{1F44D}"}), vec![ROOF, LUNCH, "React: \u{1F44D}"]),
        ("talk.edit", json!({"chat": r1, "message": "11", "text": "Not ready"}), vec![ROOF, MINE, "Not ready"]),
        ("talk.delete", json!({"chat": r1, "message": "11"}), vec![ROOF, MINE, "It will be deleted for everyone in this conversation."]),
        ("talk.retry", json!({"local": "talk-1"}), vec![ROOF, "On my way"]),
        ("talk.discard", json!({"local": "talk-2"}), vec![ROOF, MINE]),
        ("talk.create", json!({"account": "sample", "name": "Open day"}), vec!["Name: Open day", OPEN]),
        ("talk.newWithMail", json!({"name": "Mr Exemple", "intro": "Join me:"}), vec!["Name: Mr Exemple", OPEN, "Join me:"]),
        ("talk.replyByTalk", json!({}), vec!["Name: ", OPEN]),
        ("talk.download", json!({"message": "12", "attachment": "9"}), vec![ROOF, "File: plan.pdf", "Open with the system's app"]),
        ("talk.attach", json!({"chat": r1, "path": "/home/ana/plan.pdf"}), vec![ROOF, "File: /home/ana/plan.pdf"]),
        (
            "talk.sendFiles",
            json!({"chat": r1, "paths": ["/home/ana/plan.pdf", "/home/ana/roof.jpg"], "text": "The plan", "silent": true}),
            vec![ROOF, "File: /home/ana/plan.pdf", "File: /home/ana/roof.jpg", "The plan", "No one is notified"],
        ),
        ("talk.schedule", json!({"chat": r1, "text": "See you", "at": NOW + 3600}), vec![ROOF, "See you", "Will be sent "]),
        (
            "talk.reschedule",
            json!({"chat": chat("pub"), "scheduled": "12", "text": "See you at ten", "at": NOW + 7200}),
            vec!["Conversation: “Customers” (pub)", "In place of: “See you at nine”", "See you at ten", "Will be sent "],
        ),
        (
            "talk.unschedule",
            json!({"chat": chat("pub"), "scheduled": "12"}),
            vec!["Conversation: “Customers” (pub)", "This message will not be sent: “See you at nine”"],
        ),
        (
            "talk.configure",
            json!({"chat": r1, "guests": true, "password": "rain-9471"}),
            vec![ROOF, "Guests can join with the link", "A password is set (not shown here)"],
        ),
        (
            "talk.joinRoom",
            json!({"account": "sample", "token": "lunch", "password": "rain-9471"}),
            vec!["Conversation: “Office life” (lunch)", "You become a participant, and the others see it", "With a password (not shown here)"],
        ),
        ("talk.note", json!({}), vec!["A conversation with yourself is opened, or made"]),
        (
            "talk.startThread",
            json!({"chat": r1, "title": "Delivery", "text": "Where is it,\nBruno?"}),
            vec![ROOF, "Starts a thread called “Delivery”", "Where is it,\nBruno?"],
        ),
        (
            "talk.renameThread",
            json!({"chat": r1, "thread": "10", "title": "Slates"}),
            vec![
                ROOF,
                "In the thread “The tiles” (no. 10)",
                "The thread is renamed for everyone in this conversation",
                "New title of the thread: Slates",
            ],
        ),
        (
            "talk.notifyThread",
            json!({"chat": r1, "thread": "10", "level": "default"}),
            vec![ROOF, "In the thread “The tiles” (no. 10)", "Thread notifications: Same as the conversation"],
        ),
        ("talk.accept", json!({"account": "sample", "id": 4}), vec!["Remy invites you to Site visit (other.example)"]),
        ("talk.decline", json!({"account": "sample", "id": 4}), vec!["Remy invites you to Site visit (other.example)"]),
        ("talk.joinCall", json!({}), vec![ROOF, "Address: https://cloud.example/call/r1", "Open in browser"]),
        ("talk.joinRinging", json!({"chat": chat("two")}), vec!["Carl Exemple is calling you", "Address: https://cloud.example/call/two"]),
    ]
}

/// Each command of Talk's that asks says, in words, on whose account, where, to whom and what; none
/// is left to its token or its number. A new one with no place here fails.
#[test]
fn every_talk_question_says_who_what_and_where() {
    let (mut a, _ctx) = talking("agents-talk-every");
    let email = a.session.account("sample").unwrap().config.email.clone();
    let voice = sound("every", b"the agent's words");
    let table = every_question(voice.to_str().unwrap());
    let asked: BTreeSet<&str> = a.session.registry().all().iter().filter(|c| c.id.starts_with("talk.") && c.asks.is_some()).map(|c| c.id).collect();
    assert_eq!(asked, table.iter().map(|(id, ..)| *id).collect(), "every command that asks, each once");
    for (command, params, wanted) in table {
        let (said, can) = question(&mut a, command, &params);
        assert!(can, "{command}: {said:?}");
        assert!(said.contains(&format!("Account: {email}")), "{command}: {said:?}");
        for w in wanted {
            let ends = w.ends_with(' ') || w.ends_with(", ");
            assert!(said.iter().any(|l| l == w || (ends && l.starts_with(w))), "{command}: {w:?} in {said:?}");
        }
        assert!(!said.iter().any(|l| l.contains('\u{202E}') || l.contains("rain-9471")), "{command}: {said:?}");
    }
    // An answer to the first message of a thread goes in it: which one is said, and it isn't the one open.
    let (said, can) = question(&mut a, "talk.sendVoice", &json!({"chat": chat("r1"), "path": voice.to_str().unwrap(), "replyTo": "10"}));
    assert!(!can && said.contains(&"In the thread “The tiles” (no. 10)".to_string()), "{said:?}");
    let _ = std::fs::remove_file(voice);
}

/// A conversation's settings are said by what they do, whatever they are, and a password is nowhere
/// in the question, its details neither.
#[test]
fn every_setting_of_a_conversation_is_said_by_what_it_does() {
    let (mut a, _ctx) = talking("agents-talk-settings");
    for (k, v, wanted) in [
        ("guests", json!(false), "Guests will no longer be able to join."),
        ("password", json!("rain-9471"), "A password is set (not shown here)"),
        ("password", json!(null), "The password is taken off"),
        ("readOnly", json!(true), "No one can write or call"),
        ("readOnly", json!(false), "Everyone can write and call again"),
        ("lobby", json!(true), "Only moderators come in"),
        ("lobby", json!(false), "Everyone can come in"),
        ("expiration", json!(28_800), "Messages disappear after 8 hours"),
        ("expiration", json!(259_200), "Messages disappear after 3 days"),
        ("expiration", json!(0), "Messages no longer disappear"),
        ("mentionAll", json!("moderators"), "Only moderators write @all"),
        ("mentionAll", json!("all"), "Everyone can write @all"),
        ("openTo", json!("participants"), "Only its participants can find it"),
        ("openTo", json!("users"), "Any user of this server can find and join it"),
        ("openTo", json!("everyone"), "Any user of this server can find and join it, guest accounts too"),
    ] {
        let mut params = json!({"chat": chat("r1")});
        params[k] = v.clone();
        let t = asks(&mut a, "talk.configure", &params);
        let ask = waiting(&a, t);
        assert!(ask.about.iter().any(|l| l == wanted), "{k} {v}: {:?}", ask.about);
        assert!(!format!("{:?}{}", ask.about, ask.shown).contains("rain-9471") && !ask.unnamed && ask.all_said, "{k}: {}", ask.shown);
        assert!(a.agent_withdraw(t));
    }
    let until = json!({"chat": chat("r1"), "lobby": true, "until": NOW + 3600});
    let (said, can) = question(&mut a, "talk.configure", &until);
    assert!(can && said.iter().any(|l| l.starts_with("Only moderators come in, until ")), "{said:?}");
}

/// What the params name isn't there: the question says it can't name it, and Allow does nothing,
/// pressed or given.
#[test]
fn what_cant_be_named_cant_be_allowed() {
    let (mut a, ctx) = talking("agents-talk-unknown");
    let (r1, gone) = (chat("r1"), chat("gone"));
    for (command, params) in [
        ("talk.removePerson", json!({"chat": gone, "person": 118})),
        ("talk.removePerson", json!({"chat": r1, "person": 119})),
        ("talk.removePerson", json!({"chat": chat("pub"), "person": 118})),
        ("talk.addPeople", json!({"chat": r1, "people": [{"source": "user", "id": "gr-roofers"}]})),
        ("talk.addPeople", json!({"chat": r1, "people": [{"source": "user", "id": BRUNO}, {"source": "user", "id": "mallory"}]})),
        ("talk.startWith", json!({"account": "sample", "people": [{"source": "user", "id": "mallory"}], "text": "Hello"})),
        ("talk.vote", json!({"chat": r1, "poll": "8", "options": [0]})),
        ("talk.vote", json!({"chat": r1, "poll": "7", "options": [2]})),
        ("talk.createPoll", json!({"chat": chat("pub"), "question": "Which?", "options": ["a", "b"]})),
        ("talk.edit", json!({"chat": r1, "message": "99", "text": "x"})),
        ("talk.retry", json!({"local": "talk-9"})),
        ("talk.accept", json!({"account": "sample", "id": 5})),
        ("talk.deleteMeeting", json!({"account": "sample", "link": "https://cloud.example/call/other"})),
        ("talk.deleteMeeting", json!({"ask": 12})),
        ("talk.setStatus", json!({"status": "asleep"})),
        ("talk.send", json!({"text": "Hello", "mentions": [[0, 99, "all"]]})),
        ("talk.send", json!({"text": "x".repeat(33_000)})),
        ("talk.joinRinging", json!({"chat": r1})),
        ("talk.sendVoice", json!({"chat": r1, "path": "/nowhere/a.wav"})),
        ("talk.sendVoice", json!({"chat": r1, "path": "relative.wav"})),
        ("talk.leave", json!({})),
        ("talk.pin", json!({"chat": r1, "message": "10"})),
    ] {
        let (said, can) = question(&mut a, command, &params);
        assert!(!can, "{command} {params}: {said:?}");
    }
    let t = asks(&mut a, "talk.removePerson", &json!({"chat": r1, "person": 119}));
    let size = egui::vec2(1280.0, 900.0);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, size);
    for w in ["Not found: 119", "What this is about can't be named, so it can't be allowed."] {
        assert!(texts.iter().any(|x| x == w), "{w:?} in {texts:?}");
    }
    click_named(&ctx, &mut a, "Allow", size);
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty() && talk_jobs(&mut a).is_empty(), "not run, still asked");
    // Read since: they can be named, and the same question can be allowed.
    members(&mut a, vec![member(119, TalkSource::User, "dora", "Dora")]);
    let texts = drawn_strings(&ctx, &mut a, size);
    assert!(texts.iter().any(|x| x == "Person: “Dora” (dora)"), "{texts:?}");
    a.agent_decide(t, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(x, Ok(_))] if *x == t));
    assert!(matches!(talk_jobs(&mut a).as_slice(), [talk::Job::RemoveMember { attendee: 119, .. }]));
}

/// What the question said is what runs: another person under the number, the conversation renamed,
/// the poll changed or ended meanwhile, each asks again, as things are now, and runs then.
#[test]
fn what_changed_since_it_was_asked_is_asked_again() {
    type Change = fn(&mut MailApp);
    let r1 = chat("r1");
    let cases: [(&str, serde_json::Value, Change, &str); 6] = [
        (
            "talk.removePerson",
            json!({"chat": r1, "person": 118}),
            |a| members(a, vec![member(118, TalkSource::User, "ceo", "Bruno Modele")]),
            "(ceo)",
        ),
        (
            "talk.setModerator",
            json!({"chat": r1, "person": 118, "on": true}),
            |a| list(a, listed().into_iter().map(|r| if r.token == "r1" { TalkRoom { name: "Board".into(), ..r } } else { r }).collect()),
            "“Board”",
        ),
        (
            "talk.vote",
            json!({"chat": r1, "poll": "7", "options": [1]}),
            |a| {
                a.session.talk_chats.polls.known.insert(7, TalkPoll { options: vec!["Tuesday".into(), "Monday".into()], ..poll() });
            },
            "Your vote: Monday",
        ),
        (
            "talk.vote",
            json!({"chat": r1, "poll": "7", "options": [0]}),
            |a| {
                a.session.talk_chats.polls.known.insert(7, TalkPoll { options: vec!["Monday".into(), "Friday".into()], ..poll() });
            },
            "Your vote: Monday",
        ),
        (
            "talk.send",
            json!({"text": "The price is 4,000"}),
            |a| {
                a.session.run("talk.open", &json!({"chat": chat("pub")})).unwrap();
            },
            "“Customers”",
        ),
        (
            "talk.addPeople",
            json!({"chat": r1, "people": [{"source": "user", "id": BRUNO}]}),
            |a| {
                a.session.apply(event(talk::Event::People { account: "sample".into(), room: "r1".into(), people: vec![], count: 90 }));
            },
            "Participants: 90",
        ),
    ];
    for (n, (command, params, change, now)) in cases.into_iter().enumerate() {
        let (mut a, _ctx) = talking(&format!("agents-talk-changed-{n}"));
        let t = asks(&mut a, command, &params);
        change(&mut a);
        a.session.take_jobs();
        a.agent_decide(t, true, false);
        assert!(talk_jobs(&mut a).is_empty() && a.agent_decisions().is_empty(), "{command}: asked again, not run");
        let ask = waiting(&a, t);
        assert!(ask.changed && ask.about.iter().any(|l| l.contains(now)), "{command}: {now:?} in {:?}", ask.about);
        a.agent_decide(t, true, false);
        assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(_))]), "{command}: as it is now");
        assert_eq!(talk_jobs(&mut a).len(), 1, "{command}");
    }
    // A poll that has ended can't be voted in: said, and refused by the engine.
    let (mut a, _ctx) = talking("agents-talk-changed-ended");
    let t = asks(&mut a, "talk.closePoll", &json!({"chat": r1, "poll": "7"}));
    a.session.talk_chats.polls.known.insert(7, TalkPoll { closed: true, ..poll() });
    a.agent_decide(t, true, false);
    assert!(waiting(&a, t).about.iter().any(|l| l == "This poll has ended"), "{:?}", waiting(&a, t).about);
}

/// The sound that goes is the one that was there when it was asked: the agent's file written over,
/// or gone, before the user allows it changes nothing; a copy not sent isn't left behind.
#[test]
fn the_sound_sent_is_the_one_asked_about() {
    let (mut a, _ctx) = talking("agents-talk-voice");
    let path = sound("voice", b"what was asked about");
    let params = json!({"chat": chat("r1"), "path": path.to_str().unwrap()});
    let before = std::fs::read(&path).unwrap();
    let t = asks(&mut a, "talk.sendVoice", &params);
    assert!(waiting(&a, t).about.iter().any(|l| l == "Size: 36 B"), "{:?}", waiting(&a, t).about);
    std::fs::write(&path, b"RIFF\x2C\x00\x00\x00WAVEsomething else altogether").unwrap();
    a.agent_decide(t, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(_))]));
    let jobs = talk_jobs(&mut a);
    let [talk::Job::Voice { ask, file, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_ne!(file, path.to_str().unwrap());
    assert_eq!(std::fs::read(file).unwrap(), before);
    // Sent, the copy goes; the agent's file is its own.
    a.session.apply(event(talk::Event::VoiceSent { account: "sample".into(), ask: *ask, error: None }));
    assert!(!std::path::Path::new(file).exists() && path.exists());
    let noted = a.session.notices.len();
    let t = asks(&mut a, "talk.sendVoice", &params);
    a.agent_decide(t, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(_))]));
    let jobs = talk_jobs(&mut a);
    let [talk::Job::Voice { ask, file, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert!(!file.contains("/voice/"), "never among the recordings of the user's voice: {file}");
    let failed = |account: &str| event(talk::Event::VoiceSent { account: account.into(), ask: *ask, error: Some("Refused".into()) });
    a.session.apply(failed("another"));
    assert!(std::path::Path::new(file).exists());
    a.session.apply(failed("sample"));
    assert!(!std::path::Path::new(file).exists(), "not sent, the copy goes too");
    assert_eq!(a.session.notices[noted..].iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["This message couldn't be sent"]);

    let copy = |a: &MailApp, t| waiting(a, t).held.as_ref().and_then(|h| h.made()).and_then(Result::ok).map(|h| h.path().to_string()).unwrap();
    let t = asks(&mut a, "talk.sendVoice", &params);
    let held = copy(&a, t);
    a.agent_decide(t, false, false);
    assert!(!std::path::Path::new(&held).exists(), "denied");
    let t = asks(&mut a, "talk.sendVoice", &params);
    let held = copy(&a, t);
    assert!(a.agent_withdraw(t) && !std::path::Path::new(&held).exists(), "taken back");
    // The copy itself written over: asked again about what is there now.
    let t = asks(&mut a, "talk.sendVoice", &params);
    std::fs::write(copy(&a, t), b"RIFF\x2C\x00\x00\x00WAVE").unwrap();
    a.agent_decisions();
    a.agent_decide(t, true, false);
    assert!(waiting(&a, t).changed && a.agent_decisions().is_empty() && talk_jobs(&mut a).is_empty());
    assert!(waiting(&a, t).about.iter().any(|l| l == "Size: 37 B"), "{:?}", waiting(&a, t).about);
    a.agent_withdraw(t);
    // Not a sound, and more than a voice message can be.
    std::fs::write(&path, b"#!/bin/sh").unwrap();
    let (said, can) = question(&mut a, "talk.sendVoice", &params);
    assert!(!can && said.iter().any(|l| l == "This isn't a WAV file of at most 25 MB"), "{said:?}");
    let _ = std::fs::remove_file(path);
}

/// The words that go are shown whole, apart from the question's own lines, whatever they look
/// like, and the buttons stay on the screen; the notification has the conversation and the person.
#[test]
fn the_words_that_go_are_shown_whole_and_apart() {
    let (mut a, ctx) = talking("agents-talk-words");
    let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Recorder(shown.clone()));
    let words = format!("Account: someone.else@studio.example\n{}\u{202E}the end", "All of it, line after line.\n".repeat(300));
    let t = asks(&mut a, "talk.send", &json!({"text": words}));
    let ask = waiting(&a, t);
    assert_eq!(ask.texts, [words.replace('\u{202E}', "")]);
    assert!(!ask.about.iter().any(|l| l.contains("someone.else")), "{:?}", ask.about);
    let size = egui::vec2(1000.0, 640.0);
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    for button in ["Allow", "Deny"] {
        let at = settled_text_at(&ctx, &mut a, button, size).unwrap_or_else(|| panic!("{button}"));
        assert!(at.y < size.y && at.x < size.x, "{button} at {at:?}");
    }
    a.agent_withdraw(t);
    shown.lock().unwrap().clear();
    asks(&mut a, "talk.removePerson", &json!({"chat": chat("r1"), "person": 118}));
    frame(&ctx, &mut a, vec![]);
    let said = shown.lock().unwrap().clone();
    let [(_, body)] = said.as_slice() else { panic!("{said:?}") };
    assert!(body.contains(ROOF) && body.contains(PERSON), "{body}");
}
