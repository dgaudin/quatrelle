// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the threads of a Talk conversation: nothing of them before they are all written, on a
//! server that has them; one open beside its conversation, or in its place when there is no room; what
//! is written in its box goes in it, and comes back in it; one column at a time.

use quatrelle_engine::OpenThread;
use quatrelle_engine::model::pim::talk::ThreadPage;
use quatrelle_engine::model::pim::teams::{ThreadMark, ThreadSummary};

use super::*;
use crate::conversations::{draft, refused};
use crate::panes::conversations::{ChatView, takes_escape};
use crate::panes::talk::{Beside, threads, title_of};

/// The conversation's bar and the width of the column.
mod bar;
/// Those the user follows, and the rows of the list.
mod followed;
/// All of it painted, to be looked at.
mod looks;
/// What is done with one and in it.
mod tools;

const HEAD: &str = "Where is the March delivery?";

fn bob() -> Sender {
    Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None }
}

fn in_thread(id: i64, text: &str) -> ChatMessage {
    let thread = Some(ThreadMark { root: "5".into(), ..ThreadMark::default() });
    ChatMessage { thread, replyable: true, ..from("r1", id, bob(), text) }
}

/// `r1` open, on a server that has threads or hasn't, `apart` or not: message 5 begins "Delivery",
/// answered by 6 and 7; its list was told.
fn threaded(name: &str, has: bool, apart: bool) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = talk_app(name);
    a.session.talk_chats.threads.apart = apart;
    let caps = NextcloudCaps { talk: true, chat: true, threads: has, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    let delivery = ThreadSummary {
        root: "5".into(),
        title: Some("Delivery".into()),
        replies: 2,
        last_at: (NOW - 2990) * 1000,
        fresh: quatrelle_engine::model::pim::teams::Fresh::Some,
        ..ThreadSummary::default()
    };
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![delivery], up_to: 7 }));
    let mark = Some(ThreadMark { root: "5".into(), title: Some("Delivery".into()), replies: Some(2) });
    let head = ChatMessage { thread: mark, ..in_thread(5, HEAD) };
    let mut all = vec![from("r1", 4, bob(), "Good morning"), head];
    if !apart || !has {
        all.extend([in_thread(6, "It left yesterday"), in_thread(7, "Thanks")]);
    }
    messages(&mut a, "r1", all);
    (a, dir, jobs)
}

/// The thread opened beside it.
fn beside(a: &mut MailApp) {
    let mut t = OpenThread::default();
    t.root = 5;
    a.session.talk_chats.thread = Some(t);
    let page = ThreadPage {
        summary: ThreadSummary { root: "5".into(), title: Some("Delivery".into()), replies: 2, ..ThreadSummary::default() },
        head: Some(in_thread(5, HEAD)),
        messages: vec![in_thread(6, "It left yesterday"), in_thread(7, "Thanks")],
        ..ThreadPage::default()
    };
    a.session.apply(talk_event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Ok(Box::new(page)) }));
}

/// What a window `wide` points wide draws, once it has settled.
fn seen(ctx: &egui::Context, a: &mut MailApp, wide: f32) -> Vec<(String, egui::Rect)> {
    let size = egui::vec2(wide, SIZE.1 as f32);
    for _ in 0..6 {
        frame_shapes(ctx, a, vec![], size);
    }
    texts_of(&frame_shapes(ctx, a, vec![], size))
}

/// The same under the ribbon, which has some of the words too.
fn panes(ctx: &egui::Context, a: &mut MailApp, wide: f32) -> Vec<(String, egui::Rect)> {
    seen(ctx, a, wide).into_iter().filter(|(_, r)| r.top() > 170.0).collect()
}

fn where_is<'a>(texts: &'a [(String, egui::Rect)], text: &'a str) -> Vec<egui::Rect> {
    texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect()
}

/// The rule of the socle: a server that has threads draws, offers and is asked exactly what one that
/// hasn't is, until all of them is written; and so does one that hasn't, once they are.
#[test]
fn nothing_of_threads_shows_before_they_are_written() {
    let run = |name: &str, has: bool, apart: bool| {
        let (mut a, dir, jobs) = threaded(name, has, apart);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let drawn = seen(&ctx, &mut a, SIZE.0 as f32);
        let said: Vec<String> = labelled(&ctx, &mut a).into_iter().map(|(l, _)| l).collect();
        assert!(!menu(&a).contains(&ChatActionId::Threads));
        assert!(threads::toggle(&a.session, &mut a.ui.conversations, &r1()).is_none() && a.ui.conversations.threads.listed.is_none());
        // Asked to be shown all the same, they aren't, and Esc isn't taken for them.
        a.ui.conversations.threads.listed = Some(r1());
        assert!(threads::escape(&ctx, &a.session, &mut a.ui.conversations).is_none());
        assert_eq!(seen(&ctx, &mut a, SIZE.0 as f32), drawn);
        assert!(ChatView::of_talk(&a.session).threads.is_empty() && ChatView::of_thread(&a.session).is_none());
        let asked: Vec<String> = jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { .. })).map(|j| format!("{j:?}")).collect();
        let _ = std::fs::remove_dir_all(dir);
        (drawn, said, asked)
    };
    let without = run("talk-threads-without", false, false);
    let with = run("talk-threads-with", true, false);
    let later = run("talk-threads-later", false, true);
    assert!(where_is(&without.0, "It left yesterday").len() == 1 && where_is(&without.0, "Delivery").is_empty());
    assert_eq!(with, without);
    assert_eq!(later, without);
    assert!(!without.2.iter().any(|j| j.contains("Thread")), "{:?}", without.2);
}

/// Wide, the thread is beside its conversation, each with its messages and its box; narrow, it has the
/// conversation's place. The first message says its title and how many answered.
#[test]
fn a_thread_is_beside_its_conversation_or_in_its_place() {
    let (mut a, dir, _) = threaded("talk-threads-beside", true, true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let alone = seen(&ctx, &mut a, SIZE.0 as f32);
    assert_eq!((where_is(&alone, "Delivery").len(), where_is(&alone, HEAD).len()), (2, 1), "over its words, and in the band: {alone:?}");
    assert!(alone.iter().any(|(t, _)| t.starts_with("2 replies · last at")), "{alone:?}");
    assert!(where_is(&alone, "New replies:").len() == 1 && menu(&a).contains(&ChatActionId::Threads));
    beside(&mut a);
    let both = seen(&ctx, &mut a, 1600.0);
    assert_eq!(where_is(&both, "Write a message").len(), 1, "the conversation's box");
    assert_eq!(
        (where_is(&both, "Reply in the thread").len(), where_is(&both, HEAD).len(), where_is(&both, "It left yesterday").len()),
        (1, 2, 1),
        "{both:?}"
    );
    let reply = where_is(&both, "It left yesterday")[0];
    assert!(reply.left() > where_is(&both, "Good morning")[0].right(), "at its right");
    assert!(where_is(&both, "in Agenda").len() == 1 && where_is(&both, "2 replies").len() == 1);
    assert!(!both.iter().any(|(t, _)| t.contains(" use of ") && t.contains(" ID ")), "no id used twice");
    let narrow = seen(&ctx, &mut a, 900.0);
    assert_eq!((where_is(&narrow, "Reply in the thread").len(), where_is(&narrow, "Good morning").len()), (1, 0), "{narrow:?}");
    assert!(where_is(&narrow, "It left yesterday").len() == 1);
    // Another conversation has no thread beside it.
    open(&mut a, "r2");
    assert!(where_is(&seen(&ctx, &mut a, 1600.0), "Delivery").is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Both columns in both themes: the same texts in each.
#[test]
fn a_thread_is_drawn_in_both_themes() {
    let (mut a, dir, _) = threaded("talk-threads-looks", true, true);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    a.ui.conversations.threads.listed = Some(r1());
    let listed = drawn(&ctx, &mut a, &mut tex, "talk-threads-list");
    assert!(listed.iter().any(|t| t.starts_with("2 replies · ")), "{listed:?}");
    beside(&mut a);
    let open = drawn(&ctx, &mut a, &mut tex, "talk-threads-open");
    assert_eq!(open.iter().filter(|t| *t == HEAD).count(), 2, "{open:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What is written in the thread's box is sent in it, and comes back in it when it is refused; the
/// conversation's box has its own words all along.
#[test]
fn what_is_written_in_the_thread_stays_there() {
    let (mut a, dir, jobs) = threaded("talk-threads-box", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let both = seen(&ctx, &mut a, 1600.0);
    let its = where_is(&both, "Reply in the thread")[0].center();
    let size = egui::vec2(1600.0, SIZE.1 as f32);
    draft(&mut a.ui.conversations, &r1()).text = "for everyone".into();
    let press = |pressed| Event::PointerButton { pos: its, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(its)], vec![press(true)], vec![press(false)], vec![Event::Text("in it".into())], vec![]] {
        frame_shapes(&ctx, &mut a, events, size);
    }
    frame_shapes(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], size);
    frame_shapes(&ctx, &mut a, vec![], size);
    let sent: Vec<_> = jobs
        .borrow()
        .iter()
        .filter_map(|j| if let Job::Talk { job: talk::Job::Send { text, place, .. } } = j { Some((text.clone(), place.thread)) } else { None })
        .collect();
    assert_eq!(sent, [("in it".to_string(), Some(5))]);
    let its_key = crate::panes::conversations::thread_draft(&r1(), "5");
    let c = &mut a.ui.conversations;
    let written = |c: &mut crate::conversations::ConversationsUi| [draft(c, &r1()).text.clone(), draft(c, &its_key).text.clone()];
    assert_eq!(written(c), ["for everyone", ""]);
    let params = json!({"chat": r1(), "text": "in it", "thread": "5"});
    refused(c, Some(&r1()), "talk.send", &params, &quatrelle_engine::CmdError::Disabled("no".into()));
    assert_eq!(written(c), ["for everyone", "in it"]);
    // No recording there yet: it would go in the conversation.
    assert!(!takes_escape(&ctx, &a.ui.conversations, Some(&r1())));
    let _ = std::fs::remove_dir_all(dir);
}

/// Esc puts the list of threads away; the open thread is the engine's to close.
#[test]
fn escape_puts_the_threads_away() {
    let (mut a, dir, _) = threaded("talk-threads-escape", true, true);
    let ctx = egui::Context::default();
    let asked = threads::toggle(&a.session, &mut a.ui.conversations, &r1());
    assert!(matches!(asked, Some(Action::Run("talk.threads", p)) if p["chat"] == json!(r1())), "read again as it is shown");
    assert_eq!(a.ui.conversations.threads.listed.as_deref(), Some(r1().as_str()));
    let listed = seen(&ctx, &mut a, 1600.0);
    assert!(where_is(&listed, "Threads").len() == 2 && where_is(&listed, "Delivery").len() == 3, "in the ribbon and over their list: {listed:?}");
    let acts = threads::escape(&ctx, &a.session, &mut a.ui.conversations).expect("its own");
    assert!(acts.is_empty() && a.ui.conversations.threads.listed.is_none());
    beside(&mut a);
    let acts = threads::escape(&ctx, &a.session, &mut a.ui.conversations).expect("its own");
    assert!(matches!(&acts[..], [Action::Run("talk.closeThread", p)] if p["chat"] == json!(r1())));
    // From another conversation's menu, that one is opened first.
    let other = row_id("sample", "r2");
    let first = threads::toggle(&a.session, &mut a.ui.conversations, &other);
    assert!(matches!(first, Some(Action::Run("talk.open", _))));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn one_column_has_the_place_the_one_opened_last() {
    use Beside::*;
    for (was, shared, threads, now) in [
        (Nothing, false, false, Nothing),
        (Nothing, true, false, Shared),
        (Nothing, false, true, Threads),
        (Shared, true, true, Threads),
        (Threads, true, true, Shared),
        (Threads, false, false, Nothing),
        (Shared, false, true, Threads),
    ] {
        assert_eq!(was.next(shared, threads), now, "{was:?} {shared} {threads}");
    }
}

/// The column of what was shared goes when a thread is opened beside the conversation, and that of the
/// threads when what was shared is asked for.
#[test]
fn what_was_shared_and_the_threads_are_never_both_there() {
    let (mut a, dir, _) = threaded("talk-threads-column", true, true);
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, shared_items: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(a.session.talk_can_shared(&r1()) && a.session.talk_can_threads(&r1()));
    let ctx = egui::Context::default();
    a.ui.conversations.shared.chat = Some(r1());
    seen(&ctx, &mut a, 1600.0);
    assert_eq!(a.ui.conversations.beside, Beside::Shared);
    beside(&mut a);
    let both = seen(&ctx, &mut a, 1600.0);
    assert!(a.ui.conversations.shared.chat.is_none() && a.ui.conversations.beside == Beside::Threads);
    assert_eq!(where_is(&both, "It left yesterday").len(), 1);
    a.session.talk_chats.thread = None;
    a.ui.conversations.threads.listed = Some(r1());
    seen(&ctx, &mut a, 1600.0);
    a.ui.conversations.shared.chat = Some(r1());
    seen(&ctx, &mut a, 1600.0);
    let c = &a.ui.conversations;
    assert!(c.threads.listed.is_none() && c.shared.chat.as_deref() == Some(r1().as_str()) && c.beside == Beside::Shared);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_reply_in_a_thread_is_announced_with_its_thread() {
    let a = quatrelle_engine::TeamsAnnouncement {
        sender: "Ana Exemple".into(),
        chat_name: Some("Budget 2027".into()),
        thread: Some(("5".into(), "Delivery".into())),
        count: 1,
        chats: 1,
        ..Default::default()
    };
    assert_eq!(title_of(&a), "Ana Exemple in Budget 2027 › Delivery");
    let two = quatrelle_engine::TeamsAnnouncement { chat_name: None, mentioned: true, ..a.clone() };
    assert_eq!(title_of(&two), "Ana Exemple mentioned you in Delivery");
    assert_eq!(title_of(&quatrelle_engine::TeamsAnnouncement { thread: None, ..a }), "Ana Exemple in Budget 2027");
}
