// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the chats another organisation made, and who writes for the first time from outside.

use quatrelle_model::pim::teams::{ChatKind, ChatSetting, FileOutcome, Member, OutState, Picture, ROW_PEOPLE, Unsent};

use super::*;
use crate::fake_graph::outside::{DESK, DESK_ID, HOME, ME_ID, OTTO, THEIR_GROUP, ZOE_ID, with_clients};

/// What waits to go where someone outside comes in meanwhile.
mod waiting;

const ZOE: &str = "19:zoe-and-me@unq.gbl.spaces";

/// A row says that another organisation made the chat, and the link its meeting is joined by: one of
/// Teams' own, or none.
#[test]
fn a_row_says_whose_chat_it_is_and_its_meetings_link() {
    const LINK: &str = "https://teams.microsoft.com/l/meetup-join/marzipan";
    let mut r = run_as(with_clients(), HOME, |_| {});
    let (theirs, zoe) = (r.row(THEIR_GROUP), r.row(ZOE));
    assert!(theirs.foreign && theirs.join_url.as_deref() == Some(LINK), "{theirs:?}");
    assert!(!zoe.foreign && zoe.join_url.is_none(), "{zoe:?}");
    // Said no more: the one known stays. Another, elsewhere: it isn't taken.
    r.fake(|t| t.outside.meetings.clear());
    r.turns(Duration::from_secs(11));
    assert_eq!(r.record(THEIR_GROUP).chat.join_url.as_deref(), Some(LINK));
    for bad in ["https://teams.microsoft.com.evil.example/l/meetup-join/x", "http://teams.microsoft.com/l/meetup-join/x", "javascript:alert(1)"] {
        let mut t = with_clients();
        t.outside.meetings.insert(ZOE.into(), bad.into());
        assert_eq!(run_as(t, HOME, |_| {}).row(ZOE).join_url, None, "{bad}");
    }
}

/// Read from Graph, before the copy has its say: a link that isn't one of Teams' own is none.
#[test]
fn a_join_link_is_read_from_graph_only_when_it_is_teams_own() {
    let read = |link: serde_json::Value| {
        let v = serde_json::json!({"id": ZOE, "chatType": "meeting", "onlineMeetingInfo": {"joinWebUrl": link}});
        crate::teams::chat_of(&v).unwrap().join_url
    };
    let ours = "https://teams.microsoft.com/l/meetup-join/x";
    assert_eq!(read(ours.into()).as_deref(), Some(ours));
    for bad in ["https://evil.example/l/meetup-join/x", "https://teams.microsoft.com@evil.example/l/meetup-join/x", ""] {
        assert_eq!(read(bad.into()), None, "{bad}");
    }
    assert_eq!((read(3.into()), read(serde_json::Value::Null)), (None, None));
}

/// The copy is a file: a link forged in it isn't a meeting's either.
#[test]
fn a_join_link_forged_in_the_copy_is_let_go() {
    let r = run_as(with_clients(), HOME, |_| {});
    let copy = r.w.copy.as_ref().unwrap();
    let mut forged = r.record(ZOE);
    forged.chat.join_url = Some("https://evil.example/l/meetup-join/x".into());
    copy.put_chat(&forged).unwrap();
    assert_eq!(copy.chat(ZOE).unwrap().chat.join_url, None);
}

/// The news said from event number `from` on.
fn news(r: &Run, from: usize) -> Vec<model::News> {
    r.events().into_iter().skip(from).flat_map(|e| if let model::Event::News { news } = e { news } else { Vec::new() }).collect()
}

/// Someone of [`with_clients`] writes at `at`, the fake's clock moved past it: the chat's id.
fn writes(r: &Run, address: &str, at: i64, html: &str) -> String {
    r.fake(|t| {
        t.clock = Some(t.clock.unwrap_or(NOW).max(at + 1000));
        t.writes_from_outside(address, html, &rfc3339(at))
    })
}

/// The user, their list read, and someone they never met who has just written.
fn a_stranger_writes(teams: FakeTeams) -> (Run, String, usize) {
    let mut r = run_as(teams, HOME, |_| {});
    let from = r.events().len();
    let chat = writes(&r, DESK, NOW + MINUTE, "<p>Your password expires</p>");
    r.turns(Duration::from_secs(11));
    (r, chat, from)
}

/// Someone outside whom the user never wrote to is a stranger, said with the address Graph gives them,
/// until the user accepts: which is kept, asks nothing of Teams, and is the user's alone to say.
#[test]
fn someone_new_from_outside_is_a_stranger_until_accepted() {
    let (mut r, chat, from) = a_stranger_writes(with_clients());
    let row = r.row(&chat);
    assert!(row.stranger && row.external && row.foreign, "{row:?}");
    let said = news(&r, from);
    let [n] = said.as_slice() else { panic!("{said:?}") };
    assert!(n.stranger && n.external && n.address == DESK && n.sender == "Support informatique", "{n:?}");
    // More messages of theirs, their edits, the hour's refresh: a stranger still.
    writes(&r, DESK, NOW + 2 * MINUTE, "<p>Hurry</p>");
    r.turns(Duration::from_secs(11));
    assert!(r.row(&chat).stranger && news(&r, from).iter().all(|n| n.stranger));

    let asked = r.all_hits();
    r.w.job(Job::Vet { chat: chat.clone() });
    assert!(!r.row(&chat).stranger, "at once, without a request");
    assert_eq!(r.all_hits(), asked);
    assert_eq!(r.record(&chat).vetted, Some(true));
    // Again, or one that isn't there: nothing.
    let events = r.events().len();
    r.w.job(Job::Vet { chat: chat.clone() });
    r.w.job(Job::Vet { chat: "19:unknown@thread.v2".into() });
    r.w.job(Job::Vet { chat: ZOE.into() });
    assert_eq!((r.events().len(), r.all_hits(), r.record(ZOE).vetted), (events, asked, None));
    // What they write then is news as anyone's.
    let from = r.events().len();
    writes(&r, DESK, NOW + 3 * MINUTE, "<p>Thanks</p>");
    r.turns(Duration::from_secs(11));
    let said = news(&r, from);
    assert!(matches!(said.as_slice(), [n] if !n.stranger && n.external && n.text == "Thanks"), "{said:?}");
}

/// A colleague's new chat isn't a stranger's, and nothing says an address for them.
#[test]
fn a_colleague_is_never_a_stranger() {
    let mut r = run_as(with_clients(), HOME, |_| {});
    let from = r.events().len();
    r.fake(|t| {
        let mut c = FakeChat::new(OTHER, "oneOnOne", None, vec![t.me.clone(), t.directory[0].clone()]);
        let who = t.directory[0].id.clone();
        c.messages.push(FakeMessage::new("1", Some(&who), &rfc3339(NOW + MINUTE), "<p>Hello</p>"));
        t.clock = Some(NOW + 2 * MINUTE);
        t.chats.push(c);
    });
    r.turns(Duration::from_secs(11));
    let row = r.row(OTHER);
    assert!(!row.stranger && !row.external, "{row:?}");
    let said = news(&r, from);
    assert!(matches!(said.as_slice(), [n] if !n.stranger && n.address.is_empty()), "{said:?}");
}

/// The user wrote, here or in Teams: nobody there is a stranger any more.
#[test]
fn a_message_of_the_users_vets_the_chat() {
    let (mut r, chat, _) = a_stranger_writes(with_clients());
    assert!(r.row(&chat).stranger);
    let me = r.fake(|t| t.me.id.clone());
    r.post(&chat, &me, NOW + 2 * MINUTE, "Who are you?");
    r.turns(Duration::from_secs(11));
    assert!(!r.row(&chat).stranger);
    // A chat the user began in Teams, met with their message already in it.
    let mut r = run_as(with_clients(), HOME, |_| {});
    let chat = r.fake(|t| t.writes_from_outside(OTTO, "<p>Hello back</p>", &rfc3339(NOW + 2 * MINUTE)));
    r.fake(|t| {
        t.clock = Some(NOW + 3 * MINUTE);
        let first = FakeMessage::new("1", Some(&me), &rfc3339(NOW + MINUTE), "<p>Hello</p>");
        t.chat_mut(&chat).unwrap().messages.insert(0, first);
    });
    r.turns(Duration::from_secs(20));
    assert!(!r.row(&chat).stranger, "{:?}", r.row(&chat));
}

/// At the first copy, only a chat of two whose last message is someone else's and less than thirty days
/// old may be a stranger's, until the history shows a message of the user's. An older record of the copy
/// says nothing: its chat is known.
#[test]
fn the_first_copy_asks_about_the_last_month_only() {
    let first = |at: i64, mine: bool, kind: &'static str| {
        let mut t = with_clients();
        let me = t.me.id.clone();
        let chat = t.writes_from_outside(DESK, "<p>Hello</p>", &rfc3339(at));
        let c = t.chat_mut(&chat).unwrap();
        c.kind = kind;
        if mine {
            c.messages.insert(0, FakeMessage::new("1", Some(&me), &rfc3339(at - 60 * DAY), "<p>I asked you</p>"));
        }
        let mut r = run_as(t, HOME, |_| {});
        r.turns(Duration::from_secs(30));
        let said = news(&r, 0);
        assert!(said.is_empty(), "{said:?}");
        (r.row(&chat).stranger, chat, r)
    };
    let (stranger, chat, r) = first(NOW - MINUTE, false, "oneOnOne");
    assert!(stranger);
    let old = serde_json::to_value(ChatRecord { vetted: None, ..r.record(&chat) }).unwrap();
    assert!(old.get("vetted").is_none(), "nothing written where nothing is known");
    assert!(!first(NOW - 31 * DAY, false, "oneOnOne").0, "an old chat");
    assert!(!first(NOW - MINUTE, true, "oneOnOne").0, "the history has the user's word");
    assert!(!first(NOW - MINUTE, false, "group").0, "a group there was");
    // The list alone, its history not read yet: the user's own last message is their word too.
    let mut t = with_clients();
    let me = t.me.id.clone();
    let chat = t.writes_from_outside(DESK, "<p>Hello</p>", &rfc3339(NOW - 2 * MINUTE));
    t.chat_mut(&chat).unwrap().messages.push(FakeMessage::new("2", Some(&me), &rfc3339(NOW - MINUTE), "<p>No</p>"));
    t.forbid_reads.push(chat.clone());
    assert!(!run_as(t, HOME, |_| {}).row(&chat).stranger);
}

/// A group: a stranger's while the user wrote nothing in it, but what a colleague writes there is the
/// colleague's. A meeting's never is.
#[test]
fn a_group_with_someone_outside_is_a_strangers_a_meeting_is_not() {
    let mut r = run_as(with_clients(), HOME, |_| {});
    let from = r.events().len();
    let zoe = r.fake(|t| {
        let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap();
        let desk = t.outside.people.iter().find(|o| o.user.mail == DESK).map(|o| o.user.clone()).unwrap();
        for (id, kind) in [(GROUP, "group"), (OTHER, "meeting")] {
            let mut c = FakeChat::new(id, kind, Some("Help"), vec![t.me.clone(), zoe.clone(), desk.clone()]);
            c.messages.push(FakeMessage::new("1", Some(&desk.id), &rfc3339(NOW + MINUTE), "<p>Hello all</p>"));
            t.chats.push(c);
        }
        t.clock = Some(NOW + 2 * MINUTE);
        zoe.id
    });
    r.turns(Duration::from_secs(20));
    assert!(r.row(GROUP).stranger && !r.row(OTHER).stranger);
    let stranger = |chat: &str| news(&r, from).into_iter().filter(|n| n.chat == chat).map(|n| n.stranger).collect::<Vec<_>>();
    assert_eq!((stranger(GROUP), stranger(OTHER)), (vec![true], vec![false]));
    let from = r.events().len();
    r.post(GROUP, &zoe, NOW + 3 * MINUTE, "I invited them");
    r.turns(Duration::from_secs(11));
    assert!(matches!(news(&r, from).as_slice(), [n] if !n.stranger && !n.external), "{:?}", news(&r, from));
}

/// An address Graph gives that isn't one is never said.
#[test]
fn an_address_that_is_not_one_is_not_said() {
    let mut t = with_clients();
    for o in &mut t.outside.people {
        if o.user.mail == DESK {
            o.user.mail = "me@contoso.example\u{202E} <b>".into();
        }
    }
    let mut r = run_as(t, HOME, |_| {});
    let from = r.events().len();
    r.fake(|t| {
        t.clock = Some(NOW + 2 * MINUTE);
        let desk = t.outside.people.iter().find(|o| o.user.id == DESK_ID).map(|o| o.user.clone()).unwrap();
        let mut c = FakeChat::new(OTHER, "oneOnOne", None, vec![t.me.clone(), desk]);
        c.messages.push(FakeMessage::new("1", Some(DESK_ID), &rfc3339(NOW + MINUTE), "<p>Hello</p>"));
        t.chats.push(c);
    });
    r.turns(Duration::from_secs(11));
    assert!(matches!(news(&r, from).as_slice(), [n] if n.stranger && n.address.is_empty()), "{:?}", news(&r, from));
}

/// A chat Graph won't let be read: its stranger is announced by the list alone, all the same.
#[test]
fn a_stranger_in_a_chat_not_served_is_one() {
    let mut r = run_as(with_clients(), HOME, |_| {});
    let chat = writes(&r, DESK, NOW + MINUTE, "<p>One</p>");
    r.fake(|t| t.forbid_reads.push(chat.clone()));
    r.turns(Duration::from_secs(11));
    let from = r.events().len();
    assert!(r.row(&chat).stranger && r.row(&chat).unreadable);
    writes(&r, DESK, NOW + 2 * MINUTE, "<p>Two</p>");
    r.turns(Duration::from_secs(11));
    assert!(matches!(news(&r, from).as_slice(), [n] if n.stranger && n.address == DESK), "{:?}", news(&r, from));
}

/// The members of a chat another organisation made, which `/members` refuses: they come with the chat
/// itself, asked once; that refused too, the people are those who wrote, by name and id, without an
/// address; both are tried again when the chat moves.
#[test]
fn members_refused_come_with_the_chat_or_from_its_messages() {
    let outside = with_clients().outside.clone().least_kind();
    let (r, chat, from) = a_stranger_writes(FakeTeams { outside: outside.clone(), ..with_clients() });
    let desk = |r: &Run| r.record(&chat).chat.members.iter().find(|m| m.user_id == DESK_ID).cloned().unwrap();
    assert_eq!((desk(&r).address.as_str(), r.record(&chat).chat.members.len()), (DESK, 2));
    // The meeting another organisation made was refused too.
    assert_eq!(r.hits("chat"), 2, "each asked once");
    assert!(matches!(news(&r, from).as_slice(), [n] if n.stranger && n.address == DESK));

    let outside = crate::fake_graph::outside::FakeOutside { no_expand: true, ..outside };
    let (mut r, _, from) = a_stranger_writes(FakeTeams { outside, ..with_clients() });
    assert_eq!((desk(&r).name.as_str(), desk(&r).address.as_str(), r.record(&chat).chat.members.len()), ("Support informatique", "", 1));
    let row = r.row(&chat);
    assert!(row.stranger && row.external && row.name == "Support informatique" && row.person.as_deref() == Some(DESK_ID), "{row:?}");
    assert!(matches!(news(&r, from).as_slice(), [n] if n.stranger && n.address.is_empty()));
    let (members, whole) = (r.hits("members"), r.hits("chat"));
    r.turns(Duration::from_secs(30));
    assert_eq!((r.hits("members"), r.hits("chat")), (members, whole), "not asked again for nothing");
    // The chat moved, and Graph says it now.
    r.fake(|t| {
        t.outside.no_expand = false;
        t.chat_mut(&chat).unwrap().updated = Some(rfc3339(NOW + 5 * MINUTE));
    });
    r.turns(Duration::from_secs(11));
    assert_eq!((r.hits("members"), r.hits("chat")), (members + 1, whole + 1));
    assert_eq!(desk(&r).address, DESK);
}

/// Who waits can be accepted once Graph said who it is, or that it won't, were it by naming nobody or by failing time
/// after time; and it is known when Quatrelle starts again.
#[test]
fn a_row_says_once_graph_was_asked_who_is_there() {
    let silent = || {
        let mut t = with_clients();
        (t.outside.no_members, t.outside.no_expand) = (true, true);
        t
    };
    for how in ["refused", "failing", "named"] {
        let mut r = run_as(if how == "refused" { silent() } else { with_clients() }, HOME, |_| {});
        r.fake(|t| t.fail_next.insert("members".into(), if how == "named" { 1 } else { 0 }));
        let chat = writes(&r, DESK, NOW + MINUTE, "<p>Hello</p>");
        r.fake(|t| {
            // Listed without what tells who wrote.
            let c = t.chat_mut(&chat).unwrap();
            c.made = Some(rfc3339(NOW + MINUTE));
            c.messages.clear();
            if how == "failing" {
                t.fail_next.insert("members".into(), u32::MAX);
            }
        });
        let said = |r: &Run| r.rows().get(&chat).is_some_and(|row| row.members_said);
        let first = |r: &Run| r.rows().get(&chat).cloned();
        while first(&r).is_none() && r.at < Duration::from_secs(60) {
            r.turns(STEP);
        }
        assert_eq!(said(&r), how == "refused", "{how}: {:?}", first(&r));
        r.turns(Duration::from_secs(if how == "failing" { 600 } else { 60 }));
        let row = r.row(&chat);
        assert!(row.stranger && row.members_said, "{how}: {row:?}");
        assert_eq!(row.members, if how == "named" { 2 } else { 0 }, "{how}");
        let who = model::TeamsSettings { object_id: ME_ID.into(), tenant_id: HOME.into(), ..super::super::worker::settings(ME_ID) };
        r.w.job(Job::Stop);
        r.w.job(Job::Start { settings: who });
        assert!(r.record(&chat).asked, "{how}: kept");
    }
}

/// A row says who is in the chat besides the user, those outside first, by a sound address or, for a colleague
/// without one, by their id; past what a row says, no more; and nobody when the list isn't all of them.
#[test]
fn a_row_says_who_is_in_the_chat() {
    const GROUP: &str = "19:offer@thread.v2";
    let mut t = with_clients();
    let of = |t: &FakeTeams, a: &str| t.outside.people.iter().find(|o| o.user.mail == a).unwrap().user.clone();
    let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).unwrap().clone();
    let nameless = crate::fake_graph::FakeUser { mail: "otto@quill works.example".into(), ..of(&t, OTTO) };
    let desk = of(&t, DESK);
    t.chats.push(FakeChat::new(GROUP, "group", Some("Offer"), vec![t.me.clone(), zoe.clone(), nameless, desk]));
    let mut r = run_as(t, HOME, |_| {});
    r.turns(Duration::from_secs(30));
    let said = |r: &Run| r.row(GROUP).people.into_iter().map(|p| (p.known_by, p.outside)).collect::<Vec<_>>();
    let ours = if zoe.mail.is_empty() { ZOE_ID.to_string() } else { zoe.mail.clone() };
    assert_eq!(said(&r), [(String::new(), true), (DESK.to_string(), true), (ours, false)]);

    // The list as the copy has it, made long, then without the user.
    let mut chat = r.record(GROUP);
    let colleague = chat.chat.members.iter().find(|m| m.user_id == ZOE_ID).unwrap().clone();
    let many = (0..40).map(|i| Member { user_id: format!("00000000-0000-4000-8000-{i:012x}"), address: String::new(), ..colleague.clone() });
    chat.chat.members.extend(many);
    let resaid = |r: &mut Run, chat: &crate::teams::store::ChatRecord| {
        r.w.copy.as_ref().unwrap().put_chat(chat).unwrap();
        crate::teams::sync::dirty(&mut r.w, GROUP);
        crate::teams::sync::flush(&mut r.w);
    };
    resaid(&mut r, &chat);
    let people = said(&r);
    assert_eq!((people.len(), people[1].0.as_str(), people[3].0.as_str()), (ROW_PEOPLE, DESK, "00000000-0000-4000-8000-000000000000"));
    let me = r.w.settings.object_id.clone();
    chat.chat.members.retain(|m| m.user_id != me);
    resaid(&mut r, &chat);
    assert_eq!(said(&r), []);
}

/// The chat itself says some of its members only, and where the rest is: those are known, with whoever wrote,
/// and the user isn't among them, which is how a list that isn't all of them is told. None said at all, they
/// are those who wrote.
#[test]
fn members_cut_short_are_never_taken_for_all_of_them() {
    for most in [1, 0] {
        let outside = with_clients().outside.clone().least_kind();
        let outside = crate::fake_graph::outside::FakeOutside { expand_most: Some(most), ..outside };
        let (r, chat, _) = a_stranger_writes(FakeTeams { outside, ..with_clients() });
        let members = r.record(&chat).chat.members;
        assert_eq!(members.iter().map(|m| (m.user_id.as_str(), m.address.as_str())).collect::<Vec<_>>(), [(DESK_ID, "")], "{most}");
        assert!(r.row(&chat).external && r.row(&chat).stranger);
    }
}

/// Everyone in a chat known, and the chat then described with nobody in it: they stay known.
#[test]
fn members_known_arent_forgotten_for_a_chat_said_empty() {
    let outside = with_clients().outside.clone().least_kind();
    let (mut r, chat, _) = a_stranger_writes(FakeTeams { outside, ..with_clients() });
    let before = r.record(&chat).chat.members;
    assert_eq!(before.len(), 2);
    let asked = r.hits("chat");
    r.fake(|t| {
        t.outside.expand_most = Some(0);
        t.chat_mut(&chat).unwrap().updated = Some(rfc3339(NOW + 5 * MINUTE));
    });
    r.turns(Duration::from_secs(11));
    assert_eq!((r.hits("chat"), r.record(&chat).chat.members), (asked + 1, before));
}

/// What a stranger wrote, read here, is read here alone: Teams would tell them. So is what is marked read
/// or unread from the list; and a pin or a name, which they'd see, isn't sent. Accepted, it is read in
/// Teams.
#[test]
fn a_strangers_messages_are_read_here_alone_until_accepted() {
    let marks = |r: &Run| r.hits("markChatReadForUser") + r.hits("markChatUnreadForUser");
    let (mut r, chat, _) = a_stranger_writes(with_clients());
    assert_eq!(r.row(&chat).unread, 1);
    let read = Job::Op { op: model::Op::MarkRead { chat: chat.clone() } };
    r.w.job(read.clone());
    assert_eq!(r.row(&chat).unread, 0, "here");
    writes(&r, DESK, NOW + 2 * MINUTE, "<p>Hurry</p>");
    r.turns(Duration::from_secs(70));
    assert_eq!(r.row(&chat).unread, 1, "the next one is unread");
    let set = |s: ChatSetting| Job::Setting { chat: chat.clone(), setting: s };
    for (s, unread) in [(ChatSetting::Read, 0), (ChatSetting::Unread, 1), (ChatSetting::Read, 0)] {
        r.w.job(set(s));
        assert_eq!(r.row(&chat).unread, unread);
    }
    let from = r.events().len();
    r.w.job(set(ChatSetting::Name("Mine".into())));
    r.w.job(set(ChatSetting::Pin { message: "1".into(), on: true }));
    let refused = |e: &model::Event| matches!(e, model::Event::SettingDone { outcome: model::Outcome::Refused { .. }, .. });
    assert_eq!(r.events().iter().skip(from).filter(|e| refused(e)).count(), 2);
    r.turns(Duration::from_secs(10));
    assert_eq!((marks(&r), r.row(&chat).unread), (0, 0), "nothing said to Teams");
    // Kept with the copy, as anything read.
    let kept = serde_json::to_value(r.record(&chat)).unwrap();
    assert!(serde_json::from_value::<ChatRecord>(kept).unwrap().read_here.is_some());

    // Ignored: hidden in Teams as any chat is, which doesn't tell them; not marked read either.
    r.w.job(set(ChatSetting::Hidden(true)));
    r.turns(Duration::from_secs(5));
    assert!(r.row(&chat).hidden && marks(&r) == 0);

    r.w.job(Job::Vet { chat: chat.clone() });
    r.turns(Duration::from_secs(5));
    assert_eq!((marks(&r), r.row(&chat).unread), (1, 0), "accepted: read in Teams too");
    // Accepted with something not read yet: it stays unread, there and here.
    let (mut r, chat, _) = a_stranger_writes(with_clients());
    r.w.job(Job::Vet { chat: chat.clone() });
    r.turns(Duration::from_secs(5));
    assert_eq!((marks(&r), r.row(&chat).unread), (0, 1));
}

/// A stranger is announced once: neither their next messages nor another start of Quatrelle does it again.
#[test]
fn a_stranger_is_news_once() {
    let (mut r, chat, from) = a_stranger_writes(with_clients());
    for i in 2..5 {
        writes(&r, DESK, NOW + i * MINUTE, "<p>Hurry</p>");
        r.turns(Duration::from_secs(11));
    }
    assert_eq!(news(&r, from).len(), 1, "{:?}", news(&r, from));
    assert_eq!(r.row(&chat).unread, 4);
    // It is in the copy that they were.
    assert!(r.record(&chat).announced);
}

/// `/members` says the user alone, of a group another organisation made: that isn't nobody from outside. The chat
/// itself is asked; it won't say either, whoever wrote is known by that, and the group is a stranger's.
#[test]
fn the_user_alone_in_a_chat_made_elsewhere_isnt_nobody_from_outside() {
    const THEIRS: &str = "19:their-group@thread.v2";
    for told in [true, false] {
        let mut t = with_clients();
        (t.outside.members_most, t.outside.no_expand) = (Some(1), !told);
        let mut r = run_as(t, HOME, |_| {});
        let from = r.events().len();
        r.fake(|t| {
            t.clock = Some(NOW + 2 * MINUTE);
            let desk = t.outside.people.iter().find(|o| o.user.id == DESK_ID).cloned().unwrap();
            let mut c = FakeChat::new(THEIRS, "group", Some("Help"), vec![t.me.clone(), desk.user]);
            c.tenant = Some(desk.tenant);
            c.messages.push(FakeMessage::new("1", Some(DESK_ID), &rfc3339(NOW + MINUTE), "<p>Your password expires</p>"));
            t.chats.push(c);
        });
        r.turns(Duration::from_secs(20));
        let row = r.row(THEIRS);
        assert!(row.stranger && row.external, "{told}: {row:?}");
        let known = r.record(THEIRS).chat.members;
        let addresses: Vec<&str> = known.iter().filter(|m| m.user_id == DESK_ID).map(|m| m.address.as_str()).collect();
        assert_eq!((known.len(), addresses, row.people.len()), if told { (2, vec![DESK], 1) } else { (1, vec![""], 0) });
        assert!(matches!(news(&r, from).as_slice(), [n] if n.stranger), "{:?}", news(&r, from));
        r.w.job(Job::Setting { chat: THEIRS.into(), setting: ChatSetting::Read });
        r.turns(Duration::from_secs(5));
        assert_eq!(r.hits("markChatReadForUser"), 0);
    }
}

/// Someone in a chat whom nothing names (no id Graph's readers know): the others aren't all of it, whoever made
/// it. A chat of the organisation's own where the user is alone, a meeting nobody was asked to, has nobody from
/// outside.
#[test]
fn someone_who_cant_be_read_is_someone_all_the_same() {
    const PLANNED: &str = "19:planned@thread.v2";
    let mut r = run_as(with_clients(), HOME, |_| {});
    r.fake(|t| {
        t.clock = Some(NOW + 2 * MINUTE);
        let nobody = FakeUser { id: String::new(), ..t.directory[0].clone() };
        let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap();
        for (id, kind, with) in [(OTHER, "oneOnOne", vec![nobody.clone()]), (GROUP, "group", vec![zoe, nobody]), (PLANNED, "meeting", vec![])] {
            let made = Some(rfc3339(NOW + MINUTE));
            t.chats.push(FakeChat { made: made.clone(), updated: made, ..FakeChat::new(id, kind, None, [vec![t.me.clone()], with].concat()) });
        }
    });
    r.turns(Duration::from_secs(40));
    for (chat, outside) in [(OTHER, true), (GROUP, true), (PLANNED, false)] {
        assert_eq!(r.row(chat).external, outside, "{chat}: {:?}", r.record(chat).chat.members);
    }
    assert!(r.row(OTHER).people.is_empty() && r.row(GROUP).people.is_empty());
    assert_eq!(r.row(PLANNED).kind, ChatKind::Meeting);
}

/// The second lock, whatever the engine let by: nothing goes to a stranger's chat, nor is a file or a picture
/// from elsewhere fetched for it, until they are accepted; and it is said that this is why. A message stays in the
/// outbox, to be sent again then; a change of one doesn't.
#[test]
fn nothing_goes_to_a_stranger_whoever_asks() {
    let (mut r, chat, _) = a_stranger_writes(with_clients());
    r.w.job(Job::Open { chat: Some(chat.clone()) });
    let (c, message) = (|| chat.clone(), || "1".to_string());
    let words = || quatrelle_mime::teams_text("Hello");
    let ops = |n: usize| {
        let local = |i: usize| format!("{n}-{i}");
        [
            model::Op::Send { chat: c(), local: local(1), body: words(), mentions: vec![], parts: vec![] },
            model::Op::Edit { chat: c(), local: local(2), message: message(), created: 1, body: words(), mentions: vec![] },
            model::Op::Delete { chat: c(), local: local(3), message: message(), created: 1 },
            model::Op::React { chat: c(), local: local(4), message: message(), created: 1, emoji: "👍".into(), on: true },
            model::Op::Undelete { chat: c(), local: local(5), message: message(), created: 1 },
        ]
    };
    let file = Job::File { chat: c(), message: message(), created: 1, attachment: "f1".into() };
    let picture = Picture::Outside { url: "https://pictures.example/pixel.gif".into() };
    // Fetched, it would come.
    r.w.hooks.outside = Some(|_, _, _| Ok(crate::http::Response { status: 200, body: b"GIF89a".to_vec(), ..Default::default() }));
    let (hits, from) = (r.all_hits(), r.events().len());
    ops(1).into_iter().for_each(|op| r.w.job(Job::Op { op }));
    r.w.job(file.clone());
    r.w.job(Job::Picture { picture: picture.clone(), chat: Some(chat.clone()) });
    let kept = r.w.copy.as_ref().unwrap().ops();
    assert_eq!((r.all_hits(), kept.iter().map(|o| o.local.as_str()).collect::<Vec<_>>()), (hits, vec!["1-1"]));
    let said: Vec<model::Event> = r.events().into_iter().skip(from).collect();
    let refused = |e: &model::Event| match e {
        model::Event::Outbox { items, took: Some(_), .. } => {
            items.iter().all(|o| o.state == OutState::NotSent { reason: Unsent::NotAccepted, code: None } && (o.seq != 0) == (o.local == "1-1"))
        }
        model::Event::File { outcome, .. } => matches!(outcome, FileOutcome::Failed { why: model::FileWhy::Refused, .. }),
        model::Event::NoPicture { picture: p } => *p == picture,
        _ => false,
    };
    assert_eq!(said.iter().filter(|e| refused(e)).count(), 7, "{said:?}");
    // A chat of a colleague's, or theirs once accepted: taken.
    r.w.job(Job::Op { op: model::Op::Send { chat: ZOE.into(), local: "2-1".into(), body: words(), mentions: vec![], parts: vec![] } });
    r.w.job(Job::Vet { chat: chat.clone() });
    r.w.job(Job::Op { op: ops(3)[0].clone() });
    r.turns(Duration::from_secs(10));
    assert_eq!(r.hits("post"), 2);
    r.w.job(Job::Retry { seq: kept[0].seq });
    r.turns(Duration::from_secs(10));
    assert_eq!((r.hits("post"), r.w.copy.as_ref().unwrap().ops().len()), (3, 0));
}

/// Nor is the image of a file they shared fetched, though it is on the organisation's own drive, until they are
/// accepted.
#[test]
fn a_files_image_isnt_fetched_for_a_stranger() {
    const ROOF: &str = "https://contoso-my.sharepoint.com/personal/quixote_contoso_example/Documents/roof.png";
    let mut r = run_as(with_clients(), HOME, |_| {});
    let chat = writes(&r, DESK, NOW + MINUTE, "<p>Look</p>");
    let message = r.fake(|t| {
        t.shares.insert(ROOF.into(), b"PNG".to_vec());
        let m = t.chats.iter_mut().find(|c| c.id == chat).and_then(|c| c.messages.last_mut()).unwrap();
        m.files.push(("f1".into(), "roof.png".into(), ROOF.into()));
        m.id.clone()
    });
    r.turns(Duration::from_secs(11));
    r.w.job(Job::Open { chat: Some(chat.clone()) });
    r.turns(Duration::from_secs(4));
    assert!(r.row(&chat).stranger);
    let picture = Picture::File { chat: chat.clone(), message, attachment: "f1".into() };
    let ask = Job::Picture { picture: picture.clone(), chat: None };
    r.w.job(ask.clone());
    r.turns(Duration::from_secs(5));
    assert!(r.events().iter().any(|e| matches!(e, model::Event::NoPicture { picture: p } if *p == picture)));
    assert_eq!((r.hits("thumbnail"), r.hits("shares")), (0, 0));
    r.w.job(Job::Vet { chat });
    r.w.job(ask);
    let until = Instant::now() + Duration::from_secs(20);
    while !r.events().iter().any(|e| matches!(e, model::Event::Picture { picture: p, .. } if *p == picture)) {
        assert!(Instant::now() < until, "{:?}", r.events());
        r.turns(STEP);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.hits("thumbnail"), 1);
}

/// A picture from elsewhere is judged by the chat it is asked for in, whichever the worker has open by then.
#[test]
fn a_picture_from_elsewhere_is_judged_by_the_chat_it_is_asked_for_in() {
    let (mut r, theirs, _) = a_stranger_writes(with_clients());
    r.w.hooks.outside = Some(|_, _, _| Ok(crate::http::Response { status: 200, body: b"GIF89a".to_vec(), ..Default::default() }));
    let picture = |n: usize| Picture::Outside { url: format!("https://pictures.example/{n}.gif") };
    let refused = |r: &Run, n: usize| r.events().iter().any(|e| matches!(e, model::Event::NoPicture { picture: p } if *p == picture(n)));
    for (n, (open, asked)) in
        [(Some(ZOE.to_string()), theirs.clone()), (None, theirs.clone()), (Some(theirs), ZOE.to_string())].into_iter().enumerate()
    {
        r.w.job(Job::Open { chat: open });
        let theirs = asked != ZOE;
        r.w.job(Job::Picture { picture: picture(n), chat: Some(asked) });
        assert_eq!(refused(&r, n), theirs, "{n}");
    }
}

/// One that wasn't sent, in a chat that is a stranger's by now (deleted, then listed again as new), isn't sent
/// again before they are accepted. (Those that wait to go: `waiting.rs`.)
#[test]
fn nothing_is_sent_again_to_a_stranger() {
    let (mut r, chat, _) = a_stranger_writes(with_clients());
    r.w.job(Job::Vet { chat: chat.clone() });
    r.fake(|t| t.forbid_post.push(chat.clone()));
    let send =
        model::Op::Send { chat: chat.clone(), local: "1-1".into(), body: quatrelle_mime::teams_text("Hello"), mentions: vec![], parts: vec![] };
    r.w.job(Job::Op { op: send });
    r.turns(Duration::from_secs(10));
    let seq = r.w.copy.as_ref().unwrap().ops()[0].seq;
    assert_eq!(r.hits("post"), 1);
    let copy = r.w.copy.as_ref().unwrap();
    copy.put_chat(&ChatRecord { vetted: Some(false), ..r.record(&chat) }).unwrap();
    r.fake(|t| t.forbid_post.clear());
    let from = r.events().len();
    r.w.job(Job::Retry { seq });
    // Said as it is: the window had it waiting.
    let said = r.events().into_iter().skip(from).any(|e| {
        matches!(e, model::Event::Outbox { items, .. } if matches!(items.as_slice(), [o] if o.seq == seq && matches!(o.state, OutState::NotSent { .. })))
    });
    assert!(said, "{:?}", r.events());
    r.turns(Duration::from_secs(10));
    assert_eq!(r.hits("post"), 1);
}
