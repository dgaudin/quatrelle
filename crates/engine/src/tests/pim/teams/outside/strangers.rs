// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Who writes for the first time from outside the organisation: what stays off until they are accepted, and how
//! they are announced.

use quatrelle_model::lookalike::SenderWarning;
use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, ChatRow, Member, News, Op, OutPart, OutState, Outgoing, Unsent};

use super::*;
use crate::{Announced, ChatActionId, ChatService, TEAMS_STRANGER};

const DESK: &str = "00000000-0000-4000-8000-0000000000f4";

/// A chat of two with someone outside, open, with a message of theirs that has a file.
fn with_desk(stranger: bool) -> (Session, String) {
    let asked = ChatRow {
        kind: ChatKind::OneOnOne,
        external: true,
        foreign: true,
        stranger,
        members_said: true,
        person: Some(DESK.into()),
        members: 2,
        ..row(1, 10)
    };
    let chat = asked.id.clone();
    let mut s = signed_in(vec![asked]);
    s.run("teams.open", &json!({"chat": chat})).unwrap();
    let file = Attachment::File { id: "f1".into(), name: "a.pdf".into(), url: "https://quillhelp-my.sharepoint.com/a.pdf".into(), size: None };
    let m = ChatMessage { id: "1".into(), chat: chat.clone(), created: 1, attachments: vec![file], ..ChatMessage::default() };
    s.apply(teams_event(teams::Event::Messages { chat: chat.clone(), messages: vec![m], fresh: true, older: false }));
    s.take_jobs();
    (s, chat)
}

/// Until they are accepted, nothing goes to a stranger and nothing of theirs is opened: by command too, the
/// window isn't the only guard.
#[test]
fn nothing_goes_to_a_stranger_nor_is_opened_of_theirs() {
    let asks = |chat: &str| {
        [
            ("teams.send", json!({"chat": chat, "text": "Hello"})),
            ("teams.react", json!({"chat": chat, "message": "1", "emoji": quatrelle_model::pim::teams::QUICK_REACTIONS[0]})),
            ("teams.call", json!({})),
            ("teams.openFile", json!({"chat": chat, "message": "1", "attachment": "f1"})),
            ("teams.picture", json!({"kind": "outside", "url": "https://quillhelp.example/seen.png"})),
            ("teams.pin", json!({"chat": chat, "message": "1", "on": true})),
        ]
    };
    let (mut s, chat) = with_desk(true);
    for (id, v) in asks(&chat) {
        assert!(matches!(s.run(id, &v), Err(CmdError::Disabled(why)) if why == TEAMS_STRANGER), "{id}: {:?}", s.run(id, &v));
    }
    assert!(teams_jobs(&mut s).is_empty() && s.teams.outgoing.is_empty() && s.take_teams_page().is_none());
    // Someone outside who isn't a stranger: all of it as with anyone (a call wants their address).
    let (mut s, chat) = with_desk(false);
    for (id, v) in asks(&chat).into_iter().filter(|(id, _)| *id != "teams.call") {
        assert!(s.run(id, &v).is_ok(), "{id}: {:?}", s.run(id, &v));
    }
    assert_eq!(teams_jobs(&mut s).len(), 5);
}

/// Accepted: at once and once, working offline too, the worker told; then it is a conversation as any other.
#[test]
fn a_stranger_accepted_is_one_no_more() {
    let (mut s, chat) = with_desk(true);
    s.apply(teams_event(teams::Event::Status { status: teams::Status::Offline }));
    s.run("teams.accept", &json!({"chat": chat})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Vet { chat: chat.clone() }]);
    assert!(!s.teams.rows[0].stranger);
    assert!(s.run("teams.send", &json!({"chat": chat, "text": "Hello"})).is_ok());
    s.take_jobs();
    assert!(matches!(s.run("teams.accept", &json!({"chat": chat})), Err(CmdError::Disabled(_))));
    assert!(teams_jobs(&mut s).is_empty());
}

/// Nobody is accepted before Teams said who they are, by whatever way it is asked, their conversation open or not.
/// Teams having answered, were it without naming anyone, it isn't waited for any more.
#[test]
fn nobody_is_accepted_before_teams_said_who_is_there() {
    for shown in [true, false] {
        let (mut s, chat) = with_desk(true);
        if !shown {
            s.run("teams.open", &json!({"chat": null})).unwrap();
        }
        let there = s.teams.rows[0].clone();
        let mut says = |members_said: bool| {
            let rows = vec![ChatRow { members_said, members: 0, person: None, ..there.clone() }];
            s.apply(teams_event(teams::Event::Chats { rows }));
            s.take_jobs();
            let ran = s.run("teams.accept", &json!({"chat": chat}));
            (ran.is_ok(), teams_jobs(&mut s).len(), s.teams.rows[0].stranger)
        };
        assert_eq!(says(false), (false, 0, true), "shown: {shown}");
        assert_eq!(says(true), (true, 1, false), "shown: {shown}");
    }
}

/// A message kept back stays "Not sent" until they are accepted, whoever asks for it again; then it goes, by its
/// number, its files with it.
#[test]
fn a_message_kept_back_is_sent_again_once_they_are_accepted() {
    let (mut s, chat) = with_desk(true);
    let state = OutState::NotSent { reason: Unsent::NotAccepted, code: None };
    let parts = vec![OutPart { name: "offer.pdf".into(), size: 48, picture: false, sent: 0 }];
    let o = Outgoing { seq: 7, local: "l-7".into(), chat: chat.clone(), state: state.clone(), parts, ..Outgoing::default() };
    s.apply(teams_event(teams::Event::Outbox { chat: chat.clone(), items: vec![o], took: None }));
    s.take_jobs();
    assert!(matches!(s.run("teams.retry", &json!({"seq": 7})), Err(CmdError::Disabled(why)) if why == TEAMS_STRANGER));
    assert_eq!((teams_jobs(&mut s), &s.teams.outgoing[0].state), (vec![], &state));
    s.run("teams.accept", &json!({"chat": chat})).unwrap();
    s.run("teams.retry", &json!({"seq": 7})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Vet { chat }, teams::Job::Retry { seq: 7 }]);
    assert_eq!(s.teams.outgoing[0].parts.len(), 1);
}

/// A picture from elsewhere says the conversation it is asked for in.
#[test]
fn a_picture_from_elsewhere_says_where_it_is_asked_for() {
    let (mut s, chat) = with_desk(false);
    let url = "https://quillhelp.example/seen.png";
    s.run("teams.picture", &json!({"kind": "outside", "url": url})).unwrap();
    s.run("teams.picture", &json!({"kind": "photo", "user": DESK})).unwrap();
    let asked = [
        teams::Job::Picture { picture: teams::Picture::Outside { url: url.into() }, chat: Some(chat) },
        teams::Job::Picture { picture: teams::Picture::Photo { user: DESK.into() }, chat: None },
    ];
    assert_eq!(teams_jobs(&mut s), asked);
}

/// Nothing is forwarded to them: their conversation isn't among those it can be, nor opened with it.
#[test]
fn nothing_is_forwarded_to_a_stranger() {
    for stranger in [true, false] {
        let (mut s, chat) = with_desk(stranger);
        s.apply(teams_event(teams::Event::Chats { rows: vec![row(2, 20)] }));
        open(&mut s, "19:chat2@thread.v2");
        let m = ChatMessage { body: quatrelle_mime::teams_text("The dates"), chat: "19:chat2@thread.v2".into(), id: "7".into(), ..msg("", 7) };
        s.apply(teams_event(teams::Event::Messages { chat: "19:chat2@thread.v2".into(), messages: vec![m], fresh: true, older: false }));
        assert_eq!(s.teams.forward_targets().any(|r| r.id == chat), !stranger);
        assert_eq!(s.run("teams.forward", &json!({"chat": "19:chat2@thread.v2", "message": "7", "to": chat})).is_ok(), !stranger);
    }
}

/// "Ignore" hides it, as any conversation: nothing else goes.
#[test]
fn a_stranger_ignored_is_hidden() {
    let (mut s, chat) = with_desk(true);
    s.run("teams.hide", &json!({"chat": chat, "on": true})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat, setting: teams::ChatSetting::Hidden(true) }]);
    assert!(s.teams.rows[0].hidden && s.teams.rows[0].stranger);
}

/// The menus offer nothing that would go to them.
#[test]
fn the_menus_offer_nothing_that_goes_to_a_stranger() {
    use ChatActionId as A;
    let goes = [A::React, A::Pin, A::Edit, A::Delete, A::Call, A::Rename];
    let offered = |stranger: bool| {
        let (s, chat) = with_desk(stranger);
        let all = s.chat_actions(ChatService::Teams, Some(&chat)).into_iter().chain(s.message_actions(ChatService::Teams, &chat, "1"));
        all.filter(|a| a.possible && goes.contains(&a.id)).map(|a| a.id).collect::<Vec<_>>()
    };
    assert_eq!(offered(true), []);
    assert_eq!(offered(false), [A::React, A::Pin]);
}

fn writes(s: &mut Session, news: News) -> Vec<crate::TeamsAnnouncement> {
    s.apply(teams_event(teams::Event::News { news: vec![news] }));
    s.take_teams_announcements()
}

/// Announced by who they are, their address and not a word of theirs, once; a colleague's message in the same
/// conversation is announced as any.
#[test]
fn a_stranger_is_announced_once_without_what_they_wrote() {
    let (mut s, chat) = with_desk(true);
    s.run("teams.open", &json!({"chat": null})).unwrap();
    let from_desk = |i: i64| News {
        chat: chat.clone(),
        message: i.to_string(),
        sender: "Support informatique".into(),
        external: true,
        direct: true,
        mentions_me: true,
        text: "Your password expires".into(),
        at: i,
        stranger: true,
        address: "support@quillhelp.onmicrosoft.com".into(),
        ..News::default()
    };
    s.set_clock(1_000, 0);
    let said = writes(&mut s, from_desk(1));
    let [a] = said.as_slice() else { panic!("{said:?}") };
    assert_eq!((a.kind, a.sender.as_str(), a.text.as_str()), (Announced::Stranger, "Support informatique", "support@quillhelp.onmicrosoft.com"));
    assert!(a.external && !a.mentioned && !format!("{said:?}").contains("password"));
    for (i, at) in [(2, 1_100), (3, 1_200)] {
        s.set_clock(at, 0);
        assert_eq!(writes(&mut s, from_desk(i)), []);
    }
    let zoe = News { sender: "Zoe Exemple".into(), stranger: false, external: false, address: String::new(), ..from_desk(4) };
    assert!(matches!(writes(&mut s, zoe).as_slice(), [a] if a.kind == Announced::Message && a.text == "Your password expires"));
}

/// On screen, it is marked read as any: the worker keeps it on this computer.
#[test]
fn a_strangers_conversation_on_screen_is_marked_read() {
    let (mut s, chat) = with_desk(true);
    s.module = Module::Conversations;
    s.teams_focus(true);
    s.take_jobs();
    let news = News { chat: chat.clone(), message: "2".into(), stranger: true, at: 2, ..News::default() };
    assert_eq!(writes(&mut s, news), []);
    assert_eq!(teams_jobs(&mut s), [teams::Job::Op { op: Op::MarkRead { chat } }]);
}

/// A member of the open conversation, as Graph describes someone of an organisation.
fn member(id: &str, name: &str, address: &str, tenant: &str) -> Member {
    Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: Some(tenant.into()),
        ..Member::default()
    }
}

/// Who they are: the address Graph gives them, never one that isn't; an organisation without a domain; a name
/// that is a colleague's, or that of someone in the contacts; a domain that imitates one, or is the user's.
#[test]
fn a_stranger_is_said_with_what_is_wrong_with_them() {
    let (mut s, chat) = with_desk(true);
    let colleague = ChatRow { name: "Zoe Exemple".into(), kind: ChatKind::OneOnOne, ..row(2, 5) };
    s.apply(teams_event(teams::Event::Chats { rows: vec![colleague] }));
    s.prefs.teams.address = "quixote@contoso.example".into();
    let mut one = |name: &str, address: &str| {
        let members = vec![member(DESK, name, address, "away")];
        s.apply(teams_event(teams::Event::Members { chat: chat.clone(), members, web_url: None, first: true }));
        s.module = Module::Conversations;
        s.teams_focus(false);
        s.teams_focus(true);
        s.teams_outsiders().people.pop().unwrap()
    };
    let desk = one("Support informatique", "support@quillhelp.onmicrosoft.com");
    assert!(desk.no_domain && !desk.colleagues_name && desk.address == "support@quillhelp.onmicrosoft.com", "{desk:?}");
    let zoe = one("zoe exemple", "zoe@quillworks.example");
    assert!(zoe.colleagues_name && !zoe.no_domain, "{zoe:?}");
    let bad = one("Otto\u{202E}\nQuill", "otto@quill works.example");
    assert_eq!((bad.name.as_str(), bad.address.as_str()), ("Otto Quill", ""));
    let shows = one("boss@contoso.example", "otto@quillworks.example");
    assert!(matches!(shows.warning, Some(SenderWarning::NameShowsOther { .. })), "{shows:?}");
    assert!(!shows.own_domain);
    let ours = one("Paul Exemple", "paul@Contoso.example");
    assert!(ours.own_domain && ours.address == "paul@Contoso.example", "{ours:?}");
}

/// Outside is whoever the worker says is, by the same rule: a guest of the organisation's directory, whose name
/// is as free as anyone's, is said with their address too. The user and their colleagues aren't.
#[test]
fn a_guest_who_writes_first_is_said_with_their_address() {
    let (mut s, chat) = with_desk(true);
    let (me, ours) = ("00000000-0000-4000-8000-0000000000e1", "00000000-0000-4000-8000-00000000c0c0");
    (s.prefs.teams.object_id, s.prefs.teams.tenant_id) = (me.into(), ours.into());
    let guest = Member { roles: vec!["guest".into()], ..member(DESK, "Support informatique", "desk@quillhelp.example", ours) };
    let members = vec![member(me, "Quixote", "quixote@contoso.example", ours), member("z", "Zoe", "zoe@contoso.example", ours), guest];
    s.apply(teams_event(teams::Event::Members { chat, members, web_url: None, first: true }));
    let there = s.teams_outsiders();
    assert_eq!(there.people.iter().map(|o| o.address.as_str()).collect::<Vec<_>>(), ["desk@quillhelp.example"]);
    assert_eq!((there.more, there.whole), (0, true));
}

/// Past the first five, how many more there are; and whether anyone else may be.
#[test]
fn those_past_the_first_are_counted() {
    let (mut s, chat) = with_desk(true);
    let many: Vec<Member> = (0..7).map(|i| member(&format!("d{i}"), "Help", &format!("d{i}@quillhelp.example"), "away")).collect();
    s.apply(teams_event(teams::Event::Members { chat, members: many, web_url: None, first: true }));
    let there = s.teams_outsiders();
    assert_eq!((there.people.len(), there.more, there.whole), (5, 2, false));
}

/// The names of the colleagues the user talks with are kept as the rows change: renamed, no longer a
/// colleague's, given by two rows.
#[test]
fn a_colleagues_name_is_known_by_the_rows_there_are() {
    let (mut s, _) = with_desk(true);
    let zoe = |i: usize, name: &str, external: bool| ChatRow { name: name.into(), kind: ChatKind::OneOnOne, external, ..row(i, 5) };
    let mut rows = |rows: Vec<ChatRow>| {
        s.apply(teams_event(teams::Event::Chats { rows }));
        s.teams_outsider("zoe exemple", "zoe@quillworks.example").colleagues_name
    };
    assert!(!rows(vec![]));
    assert!(rows(vec![zoe(2, "Zoe Exemple", false), zoe(3, "Zoe Exemple", false)]));
    assert!(rows(vec![zoe(2, "Zoe Marzipan", false)]), "the other one");
    assert!(!rows(vec![zoe(3, "Zoe Exemple", true)]), "outside by now");
    assert!(rows(vec![zoe(3, "Zoe Exemple", false)]));
}

/// Leaving their group stays the user's to choose, though Teams tells everyone in it.
#[test]
fn a_strangers_group_can_be_left() {
    let (mut s, _) = with_desk(true);
    let group = ChatRow { kind: ChatKind::Group, external: true, stranger: true, ..row(4, 20) };
    s.apply(teams_event(teams::Event::Chats { rows: vec![group.clone()] }));
    s.run("teams.leave", &json!({"chat": group.id})).unwrap();
    assert!(matches!(&teams_jobs(&mut s)[..], [teams::Job::Remove { .. }]));
}
