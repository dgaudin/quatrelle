// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk's list with threads: those the user follows at its head and in the conversations'
//! place, the icon of a last message written in one, the dot of new replies no count says; and "Mark
//! as read", which puts it out.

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

/// `account` says the threads its user follows: their conversations' tokens, and each.
fn follows(a: &mut MailApp, account: &str, threads: Vec<(&str, ThreadSummary)>, error: Option<&str>) {
    let threads = threads.into_iter().map(|(token, t)| (token.to_string(), t)).collect();
    a.session.apply(talk_event(talk::Event::Followed { account: account.into(), threads, more: false, error: error.map(Into::into) }));
}

/// What `r1` says of its thread "Delivery".
fn says(a: &mut MailApp, fresh: Fresh) {
    let threads = vec![thread("5", "Delivery", 2, fresh)];
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads, up_to: 7 }));
}

/// `r1` and `r2` have a thread each that the user follows.
fn following(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = threaded(name, true, true);
    let prices = thread("9", "Prices\u{202E} of the year, and of all those that come after it", 1, Fresh::No);
    follows(&mut a, "sample", vec![("r1", thread("5", "Delivery", 2, Fresh::No)), ("r2", prices)], None);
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
    assert_eq!(entry(&ctx, &mut a), ["Followed threads"]);
    says(&mut a, Fresh::Some);
    assert_eq!(entry(&ctx, &mut a), ["Followed threads, New replies"], "the conversation says it of its own");
    says(&mut a, Fresh::No);
    let rooms = panes(&ctx, &mut a, 1280.0);
    assert!(where_is(&rooms, "Budget").len() == 1 && where_is(&rooms, "Filter").len() == 1);
    // In their place.
    a.session.talk_chats.followed.shown = true;
    let shown = panes(&ctx, &mut a, 1280.0);
    assert!(where_is(&shown, "Filter").is_empty(), "{shown:?}");
    // Its conversation in place of its last words; the open one's name is over its messages too.
    for (wanted, times) in [("Followed threads", 1), ("Agenda", 2), ("Budget", 1), ("1 reply", 1)] {
        assert_eq!(where_is(&shown, wanted).len(), times, "{wanted:?} in {shown:?}");
    }
    let said: Vec<String> = labelled(&ctx, &mut a).into_iter().map(|(l, _)| l).collect();
    let row = said.iter().find(|l| l.starts_with("Thread: Delivery, in Agenda, ") && l.contains("2 replies")).unwrap_or_else(|| panic!("{said:?}"));
    assert!(!row.contains("New replies") && said.iter().any(|l| l == "Back"));
    // Esc, then the arrow, ask for the conversations again.
    assert!(matches!(followed::escape(&a.session), Some(Action::Run("talk.followedThreads", p)) if p == json!({"show": false})));
    let asks = |jobs: &Shared<Job>| jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::Followed { .. } })).count();
    let before = asks(&jobs);
    a.run("talk.followedThreads", json!({"show": true}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(asks(&jobs), before + 1, "read again as they are shown");
    let at = where_is(&panes(&ctx, &mut a, 1280.0), "Budget")[0].center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, SIZE.1 as f32));
    let chats = &a.session.talk_chats;
    assert_eq!((chats.open.clone(), chats.thread.as_ref().map(|t| t.root)), (Some(row_id("sample", "r2")), Some(9)));
    assert!(chats.followed.shown, "they stay, to go to another");
    for _ in 0..2 {
        assert!(a.session.talk_chats.followed.shown);
        frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
        frame(&ctx, &mut a, vec![]);
    }
    assert!(!a.session.talk_chats.followed.shown && a.session.talk_chats.thread.is_none(), "the column first, then they");
    // No thread is followed any more: it is said, and the line goes with the last.
    a.session.talk_chats.followed.shown = true;
    follows(&mut a, "sample", vec![], None);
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
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: b.clone(), caps: Some(caps), error: None, token_user: None });
    follows(&mut a, &b, vec![("r9", thread("7", "Tiles", 4, Fresh::Some))], None);
    follows(&mut a, "sample", vec![], Some("Nextcloud answered 500: <b>a stranger's words</b>"));
    let ctx = egui::Context::default();
    let shown = panes(&ctx, &mut a, 1280.0);
    assert_eq!(where_is(&shown, "Roof · b@studio.example").len(), 1, "{shown:?}");
    assert_eq!(where_is(&shown, "Nextcloud answered with an error (500)").len(), 1, "{shown:?}");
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
