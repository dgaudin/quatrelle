// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk's list with threads: those the user follows at its head and in the conversations'
//! place, the icon of a last message written in one, the dot of new replies no count says; and "Mark
//! as read", which puts it out.

use quatrelle_engine::model::pim::talk::written;
use quatrelle_engine::model::pim::teams::Fresh;

use super::*;
use crate::panes::talk::threads::followed;

fn thread(root: &str, title: &str, replies: u32, fresh: Fresh) -> ThreadSummary {
    ThreadSummary {
        root: root.into(),
        title: Some(title.into()),
        replies,
        last_at: (NOW - 600) * 1000,
        fresh,
        followed: true,
        ..ThreadSummary::default()
    }
}

/// `r1` and `r2` have a thread each that the user follows, and there is one in a conversation that
/// isn't listed any more.
fn following(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = threaded(name, true, true);
    let other = row_id("sample", "r2");
    a.session.talk_chats.followed.list = vec![
        (r1(), thread("5", "Delivery", 2, Fresh::No)),
        (other, thread("9", "Prices\u{202E} of the year, and of all those that come after it", 1, Fresh::No)),
        (row_id("sample", "gone"), thread("3", "Nowhere", 1, Fresh::Some)),
    ];
    (a, dir, jobs)
}

/// The line is there while a server gives some, with a dot when one has something new, as the
/// conversation says it; clicked, they take the conversations' place, and a click on one opens it.
#[test]
fn the_threads_followed_take_the_conversations_place() {
    let (mut a, dir, jobs) = following("talk-threads-followed");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let entry = |ctx: &egui::Context, a: &mut MailApp| {
        seen(ctx, a, 1280.0);
        labelled(ctx, a).into_iter().map(|(l, _)| l).filter(|l| l.starts_with("Followed threads")).collect::<Vec<_>>()
    };
    assert_eq!(entry(&ctx, &mut a), ["Followed threads, New replies"], "the conversation said it of its own");
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![], up_to: 7 }));
    assert_eq!(entry(&ctx, &mut a), ["Followed threads"], "one of a conversation that is gone isn't told of");
    let rooms = panes(&ctx, &mut a, 1280.0);
    assert!(where_is(&rooms, "Budget").len() == 1 && where_is(&rooms, "Filter").len() == 1);
    // In their place.
    a.session.talk_chats.followed.shown = true;
    let shown = panes(&ctx, &mut a, 1280.0);
    assert!(where_is(&shown, "Filter").is_empty() && where_is(&shown, "Nowhere").is_empty(), "{shown:?}");
    for wanted in ["Followed threads", "Agenda · 2 replies", "Budget · 1 reply"] {
        assert_eq!(where_is(&shown, wanted).len(), 1, "{wanted:?} in {shown:?}");
    }
    let said: Vec<String> = labelled(&ctx, &mut a).into_iter().map(|(l, _)| l).collect();
    let row = said.iter().find(|l| l.starts_with("Thread: Delivery, in Agenda, 2 replies")).unwrap_or_else(|| panic!("{said:?}"));
    assert!(!row.contains("New replies") && said.iter().any(|l| l == "Back"));
    // Esc, then the arrow, ask for the conversations again.
    assert!(matches!(followed::escape(&a.session), Some(Action::Run("talk.followedThreads", p)) if p == json!({"show": false})));
    if written::OPENED {
        a.run("talk.followedThreads", json!({"show": true}));
        jobs.borrow_mut().clear();
        let at = where_is(&panes(&ctx, &mut a, 1280.0), "Budget · 1 reply")[0].center();
        click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, SIZE.1 as f32));
        let chats = &a.session.talk_chats;
        assert_eq!((chats.open.clone(), chats.thread.as_ref().map(|t| t.root)), (Some(row_id("sample", "r2")), Some(9)));
        assert!(chats.followed.shown, "they stay, to go to another");
        frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
        frame(&ctx, &mut a, vec![]);
        frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!a.session.talk_chats.followed.shown);
    }
    // No thread is followed any more: it is said, and the line goes with the last.
    a.session.talk_chats.followed.list.clear();
    a.session.talk_chats.followed.shown = true;
    assert_eq!(where_is(&panes(&ctx, &mut a, 1280.0), "You don't follow any thread").len(), 1);
    a.session.talk_chats.followed.shown = false;
    assert!(entry(&ctx, &mut a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The account of each is said when there are several, and why one couldn't be read; a server that has
/// no threads any more leaves nothing of them.
#[test]
fn the_threads_followed_say_whose_they_are() {
    let (mut a, dir, _) = following("talk-threads-followed-two");
    a.session.talk_chats.followed.shown = true;
    let b = a.session.run("account.add", &json!({"email": "b@studio.example", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    signed_in(&mut a, &b);
    rooms(&mut a, &b, vec![room("r9", "Roof", 400)], vec![]);
    a.session.talk_chats.followed.list.push((row_id(&b, "r9"), thread("7", "Tiles", 4, Fresh::Some)));
    a.session.talk_chats.followed.error = Some("Nextcloud answered 500: <b>a stranger's words</b>".into());
    let ctx = egui::Context::default();
    let shown = panes(&ctx, &mut a, 1280.0);
    assert_eq!(where_is(&shown, "b@studio.example").len(), 1, "{shown:?}");
    assert_eq!(where_is(&shown, "Nextcloud answered with an error (500)").len(), 1, "{shown:?}");
    assert!(where_is(&shown, "Roof · 4 replies").len() == 1);
    a.session.talk_chats.threads.apart = false;
    let without = panes(&ctx, &mut a, 1280.0);
    assert!(where_is(&without, "Followed threads").is_empty() && where_is(&without, "Budget").len() == 1, "{without:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation whose last message was written in a thread says so; one with nothing unread and new
/// replies has a dot, and "Mark as read".
#[test]
fn a_row_says_what_came_in_a_thread() {
    let (mut a, dir, _) = threaded("talk-threads-rows", true, true);
    let last = |thread| Preview { sender: bob(), text: "It left yesterday".into(), thread, at: 0, expires: None };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let row = |ctx: &egui::Context, a: &mut MailApp, first: TalkRoom| {
        rooms(a, "sample", vec![first, room("r2", "Budget", 200)], vec![]);
        for _ in 0..3 {
            frame(ctx, a, vec![]);
        }
        labelled(ctx, a).into_iter().map(|(l, _)| l).find(|l| l.starts_with("Agenda, ")).unwrap()
    };
    let there = |thread, unread| TalkRoom { preview: Some(last(thread)), unread, ..room("r1", "Agenda", 300) };
    let said = row(&ctx, &mut a, there(true, 0));
    assert!(said.contains("In a thread, ") && said.contains("New replies"), "{said}");
    let marks = |a: &MailApp| menu(a).contains(&ChatActionId::MarkRead);
    assert!(marks(&a), "nothing is unread by the server's count, and yet");
    let said = row(&ctx, &mut a, there(false, 3));
    assert!(!said.contains("In a thread") && !said.contains("New replies") && said.contains("Unread: 3"), "{said}");
    // Seen: neither.
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![], up_to: 7 }));
    let said = row(&ctx, &mut a, there(false, 0));
    assert!(!said.contains("New replies") && !marks(&a), "{said}");
    // On a server without threads the same word is nothing.
    a.session.talk_chats.threads.apart = false;
    assert!(!row(&ctx, &mut a, there(true, 0)).contains("In a thread"));
    let _ = std::fs::remove_dir_all(dir);
}
