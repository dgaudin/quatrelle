// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sample's Webex: what its spaces show, that whatever is done in them is answered at once and goes
//! nowhere (neither to Webex, nor to the keychain, the settings or the store), and that a real sign-in
//! takes its place.

use quatrelle_model::pim::teams::{BlockKind, ChatMessage, NotCreated, NotifyLevel};
use quatrelle_model::pim::webex::{Job as Asked, WebexChatSettings, WebexMe};

use super::super::webex::story::{BAKERY, BOOTH, MOVING, ROOMS};
use super::*;
use crate::{Module, Prefs, WebexStarting};

fn open(s: &mut Session, chat: &str) {
    run(s, "webex.open", json!({"chat": chat}));
}

/// The last message of the open space.
fn newest(s: &Session) -> ChatMessage {
    s.webex_chats.window.back().cloned().unwrap()
}

fn of_two(s: &Session, who: &cast::Who) -> String {
    s.webex_chats.rows.iter().find(|r| r.person.as_deref() == Some(who.webex)).map(|r| r.id.clone()).unwrap()
}

/// Someone who signed in to a Webex of their own.
fn someone() -> WebexMe {
    WebexMe { id: "UEVPUExFL2FuYQ".into(), name: "Ana Exemple".into(), address: "ana@soundlab.example".into(), org: "T1JH".into() }
}

/// What the settings say of Webex.
fn of_webex(p: &Prefs) -> (String, String, String, bool, WebexChatSettings) {
    (p.webex_site.clone(), p.webex_client_id.clone(), p.webex_user.clone(), p.webex_signed_in, p.webex_chat.clone())
}

#[test]
fn the_sample_has_its_webex_at_once() {
    let mut s = sample();
    assert!(s.sample_webex() && s.webex_chats.status == Status::UpToDate && s.webex_unavailable().is_none());
    let names: Vec<&str> = s.webex_listed().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Old bakery", "Moving day", "Back room", "Sam Okafor", "Zoe Park", "Deliveries"]);
    let row = |id: &str| s.webex_chats.row(id).cloned().unwrap();
    assert!(row(BAKERY).favorite && !row(BAKERY).external && row(BAKERY).unread == 0);
    assert_eq!((row(BOOTH).external, row(BOOTH).last_external, row(BOOTH).members), (true, true, 3));
    assert_eq!((row(MOVING).unread, row(MOVING).last_line.as_str()), (2, "Jun: I have labels, two trolleys and a lemon cake."));
    assert_eq!(s.webex_badge().as_deref(), Some("2"));
    assert!(s.webex_chats.rows.iter().any(|r| r.muted) && s.webex_chats.rows.iter().all(|r| !r.unchecked && !r.unreadable));
    run(&mut s, "view.module", json!({"name": "webex"}));
    assert_eq!(s.module, Module::Webex);
    assert!(s.take_webex_announcements().is_empty(), "nothing is announced as it opens");
}

#[test]
fn the_bakery_shows_what_webex_has() {
    let mut s = sample();
    open(&mut s, BAKERY);
    let window: Vec<ChatMessage> = s.webex_chats.window.iter().cloned().collect();
    assert_eq!((window.len(), s.webex_chats.members.len()), (9, 4));
    let named = window.iter().find(|m| m.mentions.iter().any(|x| x.user_id.as_deref() == Some(cast::RILEY.webex))).unwrap();
    assert!(named.body.plain().starts_with("Riley Moreno, does a trolley"), "{}", named.body.plain());
    let answer = window.iter().rfind(|m| m.quoted.is_some()).unwrap();
    assert_eq!(answer.quoted.as_ref().map(|q| (q.id.as_str(), q.line.is_empty())), Some((named.id.as_str(), false)));
    assert!(answer.edited.is_some_and(|at| at > answer.created) && s.webex_editable(answer), "the user's own, edited");
    let looks = window.iter().find(|m| m.body.blocks.iter().any(|b| matches!(b.kind, BlockKind::Item { .. }))).unwrap();
    assert!(looks.body.blocks.iter().flat_map(|b| &b.runs).any(|r| r.bold) && looks.body.blocks.iter().flat_map(|b| &b.runs).any(|r| r.italic));
    assert!(window.iter().flat_map(|m| &m.attachments).any(|a| matches!(a, Attachment::Shared { name, .. } if name == "room-schedule.csv")));
    assert!(window.iter().all(|m| s.webex_outsider(m) == Some(false) && !m.unshowable));
    // Someone of another organisation is one in their messages, and nobody else.
    open(&mut s, BOOTH);
    for m in &s.webex_chats.window {
        assert_eq!(s.webex_outsider(m), Some(matches!(&m.sender, quatrelle_model::pim::teams::Sender::User { id, .. } if id == cast::ANA.webex)));
    }
    // Everyone is told, by whom Webex says it.
    open(&mut s, MOVING);
    let everyone = |m: &ChatMessage| m.mentions.iter().any(|x| x.user_id.as_deref() == Some("all") && x.text == "@all");
    assert!(s.webex_chats.window.iter().any(everyone));
}

#[test]
fn what_is_written_in_webex_is_there_and_stays_here() {
    let mut s = sample();
    open(&mut s, BAKERY);
    let (before, to) = (s.webex_chats.window.len(), newest(&s).id);
    run(&mut s, "webex.send", json!({"chat": BAKERY, "text": "Ask Jun about the shelves", "mentions": [[4, 7, cast::JUN.webex]], "replyTo": to}));
    let said = newest(&s);
    assert_eq!((s.webex_chats.window.len(), said.body.plain().as_str()), (before + 1, "Ask Jun about the shelves"));
    assert_eq!((said.quoted.as_ref().map(|q| q.id.clone()), said.mentions.len()), (Some(to), 1));
    assert!(s.webex_chats.outgoing.is_empty() && s.webex_chats.unsent == 0 && s.webex_on_the_way() == 0, "nothing waits to go");
    assert_eq!(s.webex_chats.row(BAKERY).map(|r| r.last_line.as_str()), Some("Ask Jun about the shelves"));
    // Answered, then changed: the answer quotes what it says now; then deleted.
    run(&mut s, "webex.send", json!({"chat": BAKERY, "text": "Or not", "replyTo": said.id}));
    run(&mut s, "webex.edit", json!({"chat": BAKERY, "message": said.id, "text": "Ask Jun about the lamps"}));
    let now = s.webex_chats.message(&said.id).cloned().unwrap();
    assert!(now.edited.is_some() && now.body.plain() == "Ask Jun about the lamps");
    run(&mut s, "webex.delete", json!({"chat": BAKERY, "message": said.id}));
    open(&mut s, BOOTH);
    open(&mut s, BAKERY);
    let now = s.webex_chats.message(&said.id).cloned().unwrap();
    assert!(now.deleted.is_some() && now.body.blocks.is_empty() && now.sender == said.sender);
    // Answers to an answer are of the same thread: its first message is the one quoted.
    let root = newest(&s).quoted.unwrap();
    assert!(!root.id.is_empty() && s.webex_chats.outgoing.is_empty() && s.webex_chats.unsent == 0);
    // Several files make as many messages, by their names alone, the words with the last.
    let file = |name: &str| std::env::temp_dir().join(name).to_string_lossy().into_owned();
    run(&mut s, "webex.send", json!({"chat": BAKERY, "text": "Both doors", "files": [file("door-a.pdf"), file("door-b.pdf")]}));
    let [.., a, b] = s.webex_chats.window.make_contiguous() else { panic!("two messages") };
    let name = |m: &ChatMessage| match m.attachments.as_slice() {
        [Attachment::Shared { name, path: None, .. }] => name.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((name(a), name(b), b.body.plain()), ("door-a.pdf".into(), "door-b.pdf".into(), "Both doors".to_string()));
    assert!(s.notices.iter().all(|n| !n.error), "{:?}", s.notices);
}

#[test]
fn a_space_is_marked_kept_and_filtered() {
    let mut s = sample();
    // On screen to its end, it is read.
    s.module = Module::Webex;
    open(&mut s, MOVING);
    s.chat_end_shown(ChatService::Webex, Some(MOVING));
    s.webex_focus(true);
    s.take_jobs();
    assert_eq!((s.webex_chats.row(MOVING).unwrap().unread, s.webex_badge()), (0, None));
    run(&mut s, "webex.setRead", json!({"chat": MOVING, "read": false}));
    assert_eq!(s.webex_chats.row(MOVING).unwrap().unread, 1);
    run(&mut s, "webex.setRead", json!({"chat": BOOTH, "read": false}));
    run(&mut s, "webex.filter", json!({"filter": "unread"}));
    assert_eq!(s.webex_listed().len(), 2);
    run(&mut s, "webex.setRead", json!({"chat": BOOTH, "read": true}));
    assert_eq!(s.webex_listed().len(), 1);
    run(&mut s, "webex.filter", json!({"filter": "all"}));
    run(&mut s, "webex.setFavorite", json!({"chat": BAKERY, "on": false}));
    run(&mut s, "webex.setFavorite", json!({"chat": BOOTH, "on": true}));
    run(&mut s, "webex.setNotify", json!({"chat": BOOTH, "level": "mentions"}));
    run(&mut s, "webex.mute", json!({"chat": BAKERY, "until": NOW + 3_600}));
    // Switched off and on again, it is as it was left.
    run(&mut s, "webex.chat", json!({"on": false}));
    assert!(s.webex_chats.rows.is_empty() && s.module == Module::Mail);
    run(&mut s, "webex.chat", json!({"on": true}));
    assert_eq!(s.webex_listed().first().map(|r| r.id.as_str()), Some(BOOTH));
    assert_eq!(s.webex_chats.local(BOOTH).map(|l| (l.favorite, l.level)), Some((true, NotifyLevel::Mentions)));
    assert!(s.webex_chats.row(BAKERY).is_some_and(|r| r.muted && !r.favorite));
}

#[test]
fn a_conversation_is_begun_in_the_sample_s_webex() {
    let mut s = sample();
    run(&mut s, "webex.people", json!({"query": "a"}));
    let found = s.webex_chats.found.clone().unwrap();
    assert!(!found.waiting && !found.failed && found.people.iter().all(|p| p.id != cast::RILEY.webex));
    assert_eq!(found.people.iter().filter(|p| p.guest).map(|p| p.name.as_str()).collect::<Vec<_>>(), [cast::ANA.name]);
    // With Zoe, there is one already.
    let zoe = of_two(&s, &cast::ZOE);
    let there = run(&mut s, "webex.startWith", json!({"person": cast::ZOE.webex, "text": "The grey one it is"}));
    assert_eq!((there["chat"].as_str(), s.webex_chats.open.as_deref()), (Some(zoe.as_str()), Some(zoe.as_str())));
    assert_eq!(newest(&s).body.plain(), "The grey one it is");
    // With Jun, by their address, it is made with its first message.
    run(&mut s, "webex.startWith", json!({"address": "Jun@studio.example", "text": "Is there cake left?"}));
    let made = s.take_webex_started().unwrap();
    let row = s.webex_chats.row(&made).unwrap();
    assert_eq!((row.name.as_str(), row.last_line.as_str(), row.unread), ("Jun Watanabe", "Is there cake left?", 0));
    assert!(s.webex_chats.starting.is_none());
    // Someone the studio doesn't know is nobody there.
    run(&mut s, "webex.startWith", json!({"address": "someone@elsewhere.example", "text": "Hello"}));
    assert_eq!(s.webex_chats.starting, Some(WebexStarting::Failed { why: NotCreated::Refused }));
}

/// The picture of the bakery's space is shown with its message, and nothing else of it is.
#[test]
fn the_view_from_the_roof_is_shown() {
    let mut s = sample();
    open(&mut s, BAKERY);
    let shown = |a: &Attachment| match a {
        Attachment::Shared { id, .. } if quatrelle_model::pim::webex::shows_picture(a) => Some(id.clone()),
        _ => None,
    };
    let files: Vec<String> = s.webex_chats.window.iter().flat_map(|m| m.attachments.iter().filter_map(shown)).collect();
    let [file] = &files[..] else { panic!("{files:?}") };
    run(&mut s, "webex.preview", json!({ "file": file }));
    let taken = s.webex_chats.take_previews();
    assert!(matches!(&taken[..], [(_, png)] if png.starts_with(b"\x89PNG")), "{} taken", taken.len());
}

#[test]
fn the_room_schedule_is_handed_over_or_saved() {
    // On a busy Windows, an antivirus can hold a file just written for longer than the window waits.
    crate::store::patient();
    let mut s = sample();
    open(&mut s, BAKERY);
    let (message, id) = s
        .webex_chats
        .window
        .iter()
        .find_map(|m| {
            m.attachments.iter().find_map(|a| match a {
                Attachment::Shared { id, name, .. } if name.ends_with(".csv") => Some((m.id.clone(), id.clone())),
                _ => None,
            })
        })
        .unwrap();
    run(&mut s, "webex.download", json!({"message": message, "attachment": id}));
    let saved = s.take_webex_saved().unwrap();
    assert_eq!(std::fs::read_to_string(&saved.path).unwrap(), ROOMS);
    let _ = std::fs::remove_file(&saved.path);
    let to = std::env::temp_dir().join(format!("quatrelle-sample-rooms-{}.csv", std::process::id()));
    run(&mut s, "webex.download", json!({"message": message, "attachment": id, "to": to}));
    let how = s.webex_file_state(&message, &id);
    assert_eq!(s.take_webex_saved().map(|f| f.path), Some(to.to_string_lossy().into_owned()), "{how:?}");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), ROOMS);
    let _ = std::fs::remove_file(&to);
}

/// The real Webex is never opened, nor its site asked for a meeting, nor a secret kept: what would do it
/// isn't offered, and says that there is no server.
#[test]
fn nothing_of_it_reaches_the_real_webex() {
    let mut s = sample();
    let refused = |s: &mut Session, id: &str, params: Value| {
        let said = s.run(id, &params);
        assert!(matches!(&said, Err(crate::CmdError::Disabled(why)) if why == SAMPLE_NO_SERVER), "{id}: {said:?}");
    };
    let chats: Vec<String> = s.webex_chats.rows.iter().map(|r| r.id.clone()).collect();
    for chat in chats {
        open(&mut s, &chat);
        let offered: Vec<_> = s.chat_actions(ChatService::Webex, Some(&chat)).into_iter().filter(|a| a.possible).map(|a| a.id).collect();
        assert!(offered.contains(&ChatActionId::Notifications), "{chat}: {offered:?}");
        assert!(!offered.iter().any(|a| matches!(a, ChatActionId::OpenInWebex | ChatActionId::CallInWebex)), "{chat}: {offered:?}");
        refused(&mut s, "webex.openInWebex", json!({"chat": chat}));
        refused(&mut s, "webex.call", json!({"chat": chat}));
    }
    assert!(s.take_webex_app_link().is_none() && s.open_urls.is_empty());
    refused(&mut s, "webex.settings", json!({"clientId": "C1", "secret": "not kept"}));
    // The sign-in there is stands; no browser is asked for.
    run(&mut s, "webex.signIn", json!({}));
    assert!(s.sample_webex() && !s.webex.signing_in && s.webex_chats.status == Status::UpToDate);
    let meeting = json!({"summary": "Plans", "start": "2026-10-20T10:00", "end": "2026-10-20T11:00"});
    let ask = run(&mut s, "webex.createMeeting", meeting)["ask"].as_u64().unwrap();
    assert_eq!(s.webex_take_answer(ask), Some(Err(quatrelle_model::WebexError::Failed(SAMPLE_NO_SERVER.into()))));
    run(&mut s, "webex.deleteMeeting", json!({"id": "a1b2"}));
    assert!(!s.webex_deleting(), "closing waits for nothing");
    // Whatever asks it, no secret goes to the keychain.
    s.push_job(Job::SetWebexSecret { secret: quatrelle_model::job::Secret::from("not kept") });
    assert!(!s.take_jobs().iter().any(of_the_chats));
}

/// Neither the settings nor the store have anything of it, and what the user had set stays as it was.
#[test]
fn nothing_of_the_sample_s_webex_is_saved() {
    let store = Store::memory();
    let mut s = sample_on(&store);
    let on_disk = |store: &Store| store.snapshot(|_| true);
    let before = on_disk(&store);
    s.module = Module::Webex;
    open(&mut s, BAKERY);
    run(&mut s, "webex.send", json!({"chat": BAKERY, "text": "Only here"}));
    run(&mut s, "webex.setFavorite", json!({"chat": BOOTH, "on": true}));
    run(&mut s, "webex.chat", json!({"on": false, "deleteCopy": true}));
    run(&mut s, "webex.chat", json!({"on": true}));
    assert_eq!(on_disk(&store), before);
    assert_eq!(of_webex(&s.settings_to_save()), of_webex(&Prefs::default()));
    // What was set before it, read as the window opens: kept as it is, the sample's in its place.
    let mut own = Prefs { webex_site: "lab.example.org".into(), webex_client_id: "C1".into(), ..Prefs::default() };
    own.webex_chat.on = true;
    s.prefs = own.clone();
    s.webex_start();
    assert!(!s.take_jobs().iter().any(of_the_chats) && s.sample_webex());
    assert!(s.webex_chats.status == Status::UpToDate && !s.webex_chats.rows.is_empty());
    assert_eq!(of_webex(&s.settings_to_save()), of_webex(&own));
}

/// A real sign-in found in the settings, whichever it is, takes its place at once: nothing of the studio
/// stays among the real conversations, and what was asked of the sample's goes nowhere.
#[test]
fn a_real_sign_in_takes_its_place() {
    let chat = |allowed: bool| WebexChatSettings { on: true, allowed, me: someone(), ..WebexChatSettings::default() };
    let signed_in = |webex_signed_in: bool, webex_chat: WebexChatSettings| Prefs {
        webex_client_id: "C1".into(),
        webex_site: "lab.example.org".into(),
        webex_signed_in,
        webex_chat,
        ..Prefs::default()
    };
    // With its messages; lapsed, its copy still there; for the meetings alone.
    for (real, starts) in
        [(signed_in(true, chat(true)), true), (signed_in(false, chat(true)), true), (signed_in(true, WebexChatSettings::default()), false)]
    {
        let mut s = sample();
        open(&mut s, BAKERY);
        s.run("webex.send", &json!({"chat": BAKERY, "text": "Said to the studio"})).unwrap();
        s.prefs = real.clone();
        s.webex_start();
        assert!(!s.sample_webex() && s.webex_chats.rows.is_empty() && s.webex_chats.open.is_none() && s.webex_chats.window.is_empty());
        let asked: Vec<Job> = s.take_jobs().into_iter().filter(webex::is_webex).collect();
        match asked.as_slice() {
            [Job::WebexChat { job: Asked::Start { client_id, me, .. } }] => assert!(starts && client_id == "C1" && *me == someone()),
            [] => assert!(!starts),
            other => panic!("{other:?}"),
        }
        assert_eq!((of_webex(&s.prefs), of_webex(&s.settings_to_save())), (of_webex(&real), of_webex(&real)));
        // It is the user's own from then on: signed out, the keychain is told.
        s.run("webex.signOut", &json!({})).unwrap();
        assert!(s.take_jobs().contains(&Job::WebexSignOut));
    }
}

/// Signed out of the sample's, the user's own integration signs in at the real Webex.
#[test]
fn signed_out_of_the_sample_s_a_sign_in_is_webex_s() {
    let mut s = sample();
    s.module = Module::Webex;
    open(&mut s, BAKERY);
    s.run("webex.signOut", &json!({})).unwrap();
    // Closed at that moment, the settings are the user's.
    assert_eq!(of_webex(&s.settings_to_save()), of_webex(&Prefs::default()));
    assert!(!s.take_jobs().iter().any(of_the_chats), "no real sign-in is forgotten");
    assert!(!s.sample_webex() && s.webex_chats.rows.is_empty() && s.module == Module::Mail);
    assert_eq!(of_webex(&s.prefs), of_webex(&Prefs::default()));
    assert!(s.run("webex.signIn", &json!({})).is_err(), "no integration is left to sign in with");
    s.run("webex.chat", &json!({"on": true})).unwrap();
    s.run("webex.settings", &json!({"clientId": "C1"})).unwrap();
    s.run("webex.signIn", &json!({})).unwrap();
    assert_eq!(s.take_jobs(), [Job::WebexSignIn { client_id: "C1".into(), chat: true }]);
    s.apply(Event::WebexSignedIn { user: Some(someone().address), me: Some(someone()), error: None });
    assert!(matches!(s.take_jobs().as_slice(), [Job::WebexChat { job: Asked::Start { me, .. } }] if *me == someone()));
    assert_eq!(s.settings_to_save().webex_chat.me, someone());
}
