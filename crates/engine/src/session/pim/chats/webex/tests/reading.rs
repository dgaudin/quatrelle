// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the list, the space opened, how far it is read, what is announced and kept on this computer:
//! the worker's events are written by hand. Here, what they share and the list; the rest by topic.

use quatrelle_model::pim::teams::{LocalChat, News, OutKind, Person};
use quatrelle_model::pim::webex::{AppLink, MAX_SPACES, app_link};

use super::*;

mod announcing;
mod marking;
mod menus;
mod window;

const ROOF: &str = "Uk9PTTE";
const GARDEN: &str = "Uk9PTTI";
/// When the first message was made (ms).
const AT: i64 = 1_793_000_000_000;

/// A session with two spaces listed, Roof the most recent, in the Webex module, its jobs taken.
fn listed(name: &str) -> Session {
    let mut s = running(name);
    s.module = Module::Webex;
    says(&mut s, Said::Chats { rows: vec![at(ROOF, "Roof", 2, 0), at(GARDEN, "Garden", 1, 0)], whole: true });
    asked(&mut s);
    s
}

/// A row last active at `at`, with `unread` messages.
fn at(id: &str, name: &str, at: i64, unread: u32) -> ChatRow {
    ChatRow { at: Some(at), unread, ..row(id, name) }
}

fn ids(s: &Session) -> Vec<&str> {
    s.webex_listed().iter().map(|r| r.id.as_str()).collect()
}

/// Message `n` of `chat`, from Karim.
fn message(chat: &str, n: i64) -> ChatMessage {
    ChatMessage {
        id: format!("TQ{n:05}"),
        chat: chat.into(),
        sender: Sender::User { id: karim().id, name: karim().name, identity_type: None, tenant_id: None },
        created: AT + n,
        body: quatrelle_mime::teams_text(&format!("message {n}")),
        ..ChatMessage::default()
    }
}

fn messages(chat: &str, of: std::ops::Range<i64>, fresh: bool, older: bool) -> Said {
    Said::Messages { chat: chat.into(), messages: of.map(|n| message(chat, n)).collect(), fresh, older }
}

/// The first and the last message of the window, and how many it has.
fn shown(s: &Session) -> (i64, i64, usize) {
    let w = &s.webex_chats.window;
    (w.front().map_or(0, |m| m.created - AT), w.back().map_or(0, |m| m.created - AT), w.len())
}

fn up_to(chat: &str, n: i64) -> Asked {
    Asked::Mark { chat: chat.into(), mark: Mark::UpTo(format!("TQ{n:05}")) }
}

fn opens(chat: Option<&str>, focused: bool) -> Asked {
    Asked::Open { chat: chat.map(str::to_string), focused }
}

/// Favourites first, then the most recent; a filter keeps the order; a row said again takes its place.
#[test]
fn the_list_is_in_order() {
    let mut s = running("webex-list-order");
    let favorite = ChatRow { favorite: true, ..at("Uk9PTTM", "Terrace", 1, 0) };
    says(&mut s, Said::Chats { rows: vec![at(GARDEN, "Garden", 3, 2), favorite, at(ROOF, "Roof", 5, 0)], whole: true });
    assert_eq!(ids(&s), ["Uk9PTTM", ROOF, GARDEN]);
    says(&mut s, Said::Chats { rows: vec![at(GARDEN, "Garden", 9, 3)], whole: false });
    assert_eq!((ids(&s), s.webex_badge()), (vec!["Uk9PTTM", GARDEN, ROOF], Some("3".into())));
    s.run("webex.filter", &json!({"filter": "unread"})).unwrap();
    assert_eq!(ids(&s), [GARDEN]);
    s.run("webex.filter", &json!({"filter": "favorites"})).unwrap();
    assert_eq!(ids(&s), ["Uk9PTTM"]);
    done(s);
}

/// Hostile: a listing cut short or empty takes no space away; a whole one does, and closes the open one.
#[test]
fn only_a_whole_list_takes_spaces_away() {
    let mut s = listed("webex-list-whole");
    s.webex_show(Some(GARDEN.into()));
    says(&mut s, Said::Chats { rows: vec![], whole: true });
    says(&mut s, Said::Chats { rows: vec![at(ROOF, "Roof", 2, 0)], whole: false });
    assert_eq!((ids(&s).len(), s.webex_chats.open.as_deref()), (2, Some(GARDEN)));
    asked(&mut s);
    says(&mut s, Said::Chats { rows: vec![at(ROOF, "Roof", 2, 0)], whole: true });
    assert_eq!((ids(&s), s.webex_chats.open.as_deref()), (vec![ROOF], None));
    assert_eq!(asked(&mut s), [opens(None, true)]);
    done(s);
}

/// The rows on screen are told to the worker when they change, and to the next one; ids that can't be are
/// refused, and so are too many.
#[test]
fn the_rows_on_screen_are_told_once() {
    let mut s = listed("webex-list-shown");
    asked(&mut s);
    let shows = |chats: &[&str]| Asked::Shown { chats: chats.iter().map(|c| c.to_string()).collect() };
    for (chats, told) in [(vec![ROOF, GARDEN], true), (vec![ROOF, GARDEN], false), (vec![GARDEN], true)] {
        assert_eq!(s.run("webex.visible", &json!({"chats": chats})).unwrap(), json!({"asked": told}));
        assert_eq!(asked(&mut s), if told { vec![shows(&chats)] } else { vec![] });
    }
    for bad in [json!({}), json!({"chats": "x"}), json!({"chats": ["../x"]}), json!({"chats": [3]}), json!({"chats": vec![ROOF; 101]})] {
        assert!(s.run("webex.visible", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.webex_rows_shown(), [GARDEN]);
    assert_eq!(asked(&mut s), []);
    // Another integration: the worker that takes over is told.
    s.prefs.webex_client_id = "C2".into();
    s.webex_start();
    assert!(asked(&mut s).contains(&shows(&[GARDEN])));
    done(s);
}

/// A space the user is no longer in goes, with its settings; the open one is closed, another isn't.
#[test]
fn a_space_gone_is_closed() {
    let mut s = listed("webex-list-gone");
    says(&mut s, Said::Kept { chats: vec![LocalChat { chat: GARDEN.into(), favorite: true, ..LocalChat::default() }] });
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..4, true, false));
    asked(&mut s);
    says(&mut s, Said::Gone { chat: GARDEN.into() });
    assert_eq!((ids(&s), s.webex_chats.open.as_deref(), s.webex_chats.local(GARDEN)), (vec![ROOF], Some(ROOF), None));
    assert_eq!(asked(&mut s), []);
    says(&mut s, Said::Gone { chat: ROOF.into() });
    assert_eq!((ids(&s).len(), s.webex_chats.open.clone(), s.webex_chats.window.len()), (0, None, 0));
    assert_eq!(asked(&mut s), [opens(None, true)]);
    done(s);
}

/// Hostile: what a row carries is bounded again: its id, its words on one line, the link it opens.
#[test]
fn rows_are_bounded() {
    let mut s = running("webex-list-bounds");
    let hostile = ChatRow {
        name: format!("Ana\u{202E}\n{}", "x".repeat(500)),
        last_line: "a\nb".into(),
        person: Some("../x".into()),
        link: Some("webexteams://im?email=a@b&sip=c".into()),
        hidden: true,
        archived: true,
        ..at(ROOF, "", 1, 0)
    };
    let mut rows = vec![hostile, at("a/b", "Slash", 1, 0), at("", "Empty", 1, 0)];
    says(&mut s, Said::Chats { rows: rows.clone(), whole: true });
    assert_eq!(ids(&s), [ROOF], "shown, whatever it says of itself");
    let r = &s.webex_chats.rows[0];
    assert!(r.name.starts_with("Ana x") && r.name.chars().count() == 80, "{}", r.name);
    assert_eq!((r.last_line.as_str(), r.person.clone(), r.link.clone()), ("a b", None, None));
    rows.extend((0..10_000).map(|n| at(&format!("Uk{n}"), "Many", n, 0)));
    says(&mut s, Said::Chats { rows, whole: true });
    assert_eq!((s.webex_chats.rows.len(), ids(&s)[0]), (MAX_SPACES, "Uk9999"), "the most recent stay");
    done(s);
}

/// The members and the right to write are the open space's; an unusable member is left out.
#[test]
fn members_are_the_open_spaces() {
    let mut s = listed("webex-opened");
    s.webex_show(Some(ROOF.into()));
    let member = |id: &str| Member { user_id: id.into(), name: "Ana\nExemple".into(), tenant_id: Some(me().org), ..Member::default() };
    let opened = |chat: &str, may_write| Said::Opened { chat: chat.into(), members: vec![member(&me().id), member("a b")], may_write };
    says(&mut s, opened(GARDEN, MayWrite::ReadOnly));
    let from_ana =
        ChatMessage { sender: Sender::User { id: me().id, name: String::new(), identity_type: None, tenant_id: None }, ..ChatMessage::default() };
    assert_eq!((s.webex_chats.members.len(), s.webex_chats.may_write, s.webex_outsider(&from_ana)), (0, MayWrite::Yes, None));
    says(&mut s, opened(ROOF, MayWrite::Moderators));
    assert_eq!((s.webex_chats.members.len(), s.webex_chats.may_write), (1, MayWrite::Moderators));
    assert_eq!((s.webex_chats.members.as_slice()[0].name.as_str(), s.webex_outsider(&from_ana)), ("Ana Exemple", Some(false)));
    s.webex_show(Some(GARDEN.into()));
    assert_eq!((s.webex_chats.members.len(), s.webex_outsider(&from_ana)), (0, None), "another's aren't its own");
    done(s);
}

/// The open space shows what goes out of it; the messages of every space are counted, not the changes.
#[test]
fn what_goes_out_is_the_open_spaces() {
    let mut s = listed("webex-outbox");
    let out = |local: &str, chat: &str, what: OutKind| Outgoing { local: local.into(), chat: chat.into(), what, ..Outgoing::default() };
    let edit = OutKind::Edit { message: "TQ00001".into(), created: AT };
    let outgoing = vec![out("a", ROOF, OutKind::Send), out("b", GARDEN, OutKind::Send), out("c", ROOF, edit), out("", ROOF, OutKind::Send)];
    says(&mut s, Said::Outbox { outgoing, firsts: vec![] });
    let locals = |s: &Session| s.webex_chats.outgoing.iter().map(|o| o.local.clone()).collect::<Vec<_>>();
    assert_eq!((locals(&s).len(), s.webex_chats.unsent), (0, 2));
    s.webex_show(Some(ROOF.into()));
    assert_eq!(locals(&s), ["a", "c"], "said before it was opened");
    s.webex_show(Some(GARDEN.into()));
    assert_eq!(locals(&s), ["b"]);
    says(&mut s, Said::Outbox { outgoing: vec![], firsts: vec![] });
    assert_eq!((locals(&s).len(), s.webex_chats.unsent), (0, 0));
    done(s);
}

/// Only the answers waited for are taken: what the directory found, and where a new conversation is.
#[test]
fn only_what_was_asked_is_answered() {
    let mut s = running("webex-answers");
    let person = |id: &str| Person {
        id: id.into(),
        name: "Bruno\nLemaire".into(),
        address: "bruno@studio.example".into(),
        guest: false,
        ..Default::default()
    };
    let found = |ask| Said::People { ask, people: vec![person("UEI"), person("a/b"), person(&me().id)], failed: false };
    says(&mut s, found(7));
    assert_eq!(s.webex_chats.found, None);
    s.webex_chats.found = Some(WebexFound { ask: 8, query: "bru".into(), waiting: true, ..WebexFound::default() });
    says(&mut s, found(7));
    assert!(s.webex_chats.found.as_ref().is_some_and(|f| f.waiting && f.people.is_empty()));
    says(&mut s, found(8));
    let f = s.webex_chats.found.clone().unwrap();
    assert_eq!((f.waiting, f.people.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect::<Vec<_>>()), (false, vec![("UEI", "Bruno Lemaire")]));

    let started = |local: &str, chat: &str| Said::Started { local: local.into(), result: Ok(chat.into()) };
    says(&mut s, started("l1", ROOF));
    assert_eq!(s.take_webex_started(), None);
    s.webex_chats.starting = Some(WebexStarting::Waiting { local: "l1".into() });
    says(&mut s, started("l0", GARDEN));
    assert!(s.webex_chats.starting.is_some());
    says(&mut s, started("l1", ROOF));
    assert_eq!((s.webex_chats.starting.clone(), s.take_webex_started(), s.take_webex_started()), (None, Some(ROOF.into()), None));
    done(s);
}

/// Switched off, or the sign-in gone: the module is left and nothing of it stays in memory.
#[test]
fn switched_off_the_module_is_left() {
    let mut s = listed("webex-left");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..4, true, false));
    s.run("webex.chat", &json!({"on": false})).unwrap();
    let c = &s.webex_chats;
    assert_eq!((s.module, c.rows.len(), c.window.len(), c.open.clone()), (Module::Mail, 0, 0, None));
    assert_eq!((s.webex_badge(), s.webex_next_announcement()), (None, None));
    done(s);
}

/// Started again (another integration), the worker is told what is open: it may be a new one.
#[test]
fn a_worker_started_again_knows_what_is_open() {
    let mut s = listed("webex-restarted");
    s.webex_show(Some(ROOF.into()));
    asked(&mut s);
    s.run("webex.settings", &json!({"clientId": "C2"})).unwrap();
    assert_eq!(asked(&mut s), [start(run_of(&s), "C2", me()), opens(Some(ROOF), true)]);
    done(s);
}
