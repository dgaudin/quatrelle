// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! From the server to what the window holds: the worker and the engine, each handed what the other asks
//! and says. Whatever becomes known of the threads, or no longer is, a message is in the conversation or
//! in a thread that can be opened.

use quatrelle_engine::{Module, Session};
use quatrelle_model::NextcloudCaps;
use quatrelle_model::dates::Clock;

use super::*;

/// The window's side and the worker's.
struct Both {
    s: Session,
    h: Harness,
    account: String,
}

impl Both {
    /// Signed in to a server with `rooms`, which has threads: known at once, or, `later`, once the test
    /// says so.
    fn of(rooms: Vec<ChatRoom>, later: bool) -> Both {
        Both::over(harness(rooms), later)
    }

    /// The window's side over a worker made already (its copy, its server).
    fn over(mut h: Harness, later: bool) -> Both {
        let mut s = Session::open(None, Clock::new(NOW, 0));
        let account = s.run("account.add", &json!({"email": "ana@studio.example", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
        h.w.account.clone_from(&account);
        s.run("nextcloud.settings", &json!({"account": account, "server": "https://cloud.studio.example"})).unwrap();
        let server = s.account(&account).unwrap().config.nextcloud.clone().unwrap();
        s.apply(quatrelle_model::Event::NextcloudSignedIn { account: account.clone(), server, user: Some(LOGIN.into()), error: None });
        let mut both = Both { s, h, account };
        both.threads(!later);
        both.s.module = Module::Talk;
        both.s.talk_focus(true);
        both.play();
        both
    }

    /// The server says whether it has threads.
    fn threads(&mut self, threads: bool) {
        let caps = NextcloudCaps { talk: true, chat: true, chat_context: true, threads, max_length: 32_000, ..NextcloudCaps::default() };
        let account = self.account.clone();
        self.s.apply(quatrelle_model::Event::NextcloudChecked { account, caps: Some(caps), error: None, token_user: None });
    }

    /// Both at work until neither has anything left to say.
    fn play(&mut self) {
        for _ in 0..50 {
            let jobs: Vec<Job> =
                self.s.take_jobs().into_iter().filter_map(|j| if let quatrelle_model::Job::Talk { job } = j { Some(job) } else { None }).collect();
            let quiet = jobs.is_empty();
            for job in jobs {
                self.h.job(job);
            }
            self.h.settle();
            let said = self.h.take();
            if quiet && said.is_empty() {
                return;
            }
            for event in said {
                self.s.apply(quatrelle_model::Event::Talk { event });
            }
        }
        panic!("the two never ended");
    }

    fn after(&mut self, secs: u64) {
        self.h.advance(secs);
        self.play();
    }

    fn run(&mut self, command: &str, params: Value) {
        self.s.run(command, &params).unwrap_or_else(|e| panic!("{command}: {e}"));
        self.play();
    }

    fn row(&self) -> String {
        quatrelle_model::pim::talk::row_id(&self.account, "abc123")
    }

    fn open(&mut self) {
        let row = self.row();
        self.run("talk.open", json!({"chat": row}));
    }

    /// The messages of the conversation, as the window holds them.
    fn shown(&self) -> Vec<i64> {
        self.s.talk_chats.window.iter().map(|m| m.id.parse().unwrap()).collect()
    }

    fn roots(&self) -> Vec<&str> {
        self.s.talk_chats.threads_of(&self.row()).iter().map(|t| t.root.as_str()).collect()
    }
}

/// The last page is a thread's replies, which nothing says to be: shown as they come, they leave the
/// window once their thread is known, and the line before them is there.
#[test]
fn a_conversation_whose_last_page_is_a_thread_isnt_left_empty() {
    let mut b = Both::of(vec![roof(6..=205)], false);
    with_chat(&b.h, |c| c.threads.refuse_next = Some((404, "thread")));
    b.open();
    assert_eq!((b.roots(), b.shown()), (vec![], (106..=205).collect()), "nothing says that they are a thread's");
    with_chat(&b.h, |c| c.rename_elsewhere("abc123", 5, "bob", "Roof and walls"));
    b.after(4);
    assert_eq!((b.roots(), b.shown()), (vec!["5"], vec![1, 2, 3, 4, 5]));
}

/// The same when the server says it has threads once the conversation is open, as it does at a start
/// without a network.
#[test]
fn threads_known_of_late_leave_the_conversation_its_lines() {
    let mut b = Both::of(vec![roof(6..=205)], true);
    b.open();
    assert_eq!(b.shown(), (106..=205).collect::<Vec<_>>(), "without threads they are messages like any other");
    b.threads(true);
    b.play();
    assert_eq!((b.roots(), b.shown()), (vec!["5"], vec![1, 2, 3, 4, 5]));
    // And no longer: they are all there.
    b.threads(false);
    b.play();
    assert_eq!(b.shown().last(), Some(&205));
    assert!(b.shown().contains(&106) && b.roots().is_empty());
}

/// A thread that is no longer there gives its replies back to its conversation, open meanwhile: as the
/// list leaves it out, and as it is opened.
#[test]
fn the_replies_of_a_thread_that_is_gone_come_back_where_they_were() {
    for opened in [false, true] {
        let mut r = roof(6..=7);
        r.messages[2].thread = 3;
        r.messages.push(said(8, "bob", 0));
        r.threads.push(FakeThread::new(3, "Tiles"));
        let mut b = Both::of(vec![r], false);
        b.open();
        assert_eq!((b.roots(), b.shown()), (vec!["5", "3"], vec![1, 2, 3, 4, 5, 8]));
        with_chat(&b.h, |c| c.rooms[0].threads.retain(|t| t.id == 3));
        let row = b.row();
        if opened {
            b.run("talk.openThread", json!({"chat": row, "thread": "5"}));
            assert!(b.s.talk_chats.thread.is_none());
        } else {
            b.run("talk.threads", json!({"chat": row}));
        }
        assert_eq!((b.roots(), b.shown()), (vec!["3"], (1..=8).collect()), "opened: {opened}");
    }
}

/// A server that gives no thread at all, though there were some, may only have failed: they stay, and
/// one that is really gone says so as it is opened.
#[test]
fn an_empty_list_takes_no_thread_away() {
    let mut b = Both::of(vec![roof(6..=7)], false);
    b.open();
    with_chat(&b.h, |c| c.rooms[0].threads.clear());
    let row = b.row();
    b.run("talk.threads", json!({"chat": row}));
    assert_eq!((b.roots(), b.shown()), (vec!["5"], vec![1, 2, 3, 4, 5]));
    b.run("talk.openThread", json!({"chat": row, "thread": "5"}));
    assert_eq!((b.roots(), b.shown()), (vec![], (1..=7).collect()));
}

/// While its thread is still open, a list that leaves it out takes nothing from the user's eyes; its
/// replies are the conversation's once it is closed.
#[test]
fn an_open_thread_left_out_of_the_list_gives_back_as_it_closes() {
    let mut r = roof(6..=7);
    r.messages[2].thread = 3;
    r.threads.push(FakeThread::new(3, "Tiles"));
    let mut b = Both::of(vec![r], false);
    b.open();
    let row = b.row();
    b.run("talk.openThread", json!({"chat": row, "thread": "5"}));
    with_chat(&b.h, |c| c.rooms[0].threads.retain(|t| t.id == 3));
    b.run("talk.threads", json!({"chat": row}));
    let there: Vec<&str> = b.s.talk_chats.thread.as_ref().unwrap().window.iter().map(|m| m.id.as_str()).collect();
    assert_eq!((b.roots(), there), (vec!["3"], vec!["6", "7"]));
    b.run("talk.closeThread", json!({"chat": row}));
    assert_eq!(b.shown(), (1..=7).collect::<Vec<_>>());
}

/// Who went up in the conversation is left there: what is given back comes among what they read.
#[test]
fn what_is_given_back_leaves_the_user_where_they_were() {
    let mut r = roof(6..=7);
    r.messages.extend((8..=250).map(|id| said(id, "bob", 0)));
    let mut b = Both::of(vec![r], false);
    b.open();
    b.run("talk.older", json!({}));
    b.run("talk.older", json!({}));
    assert_eq!(b.shown().first(), Some(&1));
    assert!(!b.shown().contains(&6));
    with_chat(&b.h, |c| c.rooms[0].threads.clear());
    let row = b.row();
    b.run("talk.openThread", json!({"chat": row, "thread": "5"}));
    assert_eq!(b.shown(), (1..=250).collect::<Vec<_>>());
    assert!(!b.s.talk_chats.more_before);
}

/// Stopped at an old message, the window stays there, with the replies that are its own again.
#[test]
fn what_is_given_back_is_there_too_when_the_window_stopped_at_a_message() {
    let mut r = roof(6..=7);
    r.messages.extend((8..=250).map(|id| said(id, "bob", 0)));
    let mut b = Both::of(vec![r], false);
    b.open();
    let row = b.row();
    b.run("talk.openAt", json!({"chat": row, "message": "4"}));
    assert!(b.shown().contains(&4) && !b.shown().contains(&6) && !b.shown().contains(&250));
    with_chat(&b.h, |c| c.rooms[0].threads.clear());
    b.run("talk.openThread", json!({"chat": row, "thread": "5"}));
    assert!([4, 6, 7].iter().all(|id| b.shown().contains(id)), "{:?}", b.shown());
    assert!(!b.shown().contains(&250) && b.s.talk_chats.newer_left_out);
}

/// A copy written before the messages said their threads: read again, it takes the place of what was
/// shown of it.
#[test]
fn a_copy_of_before_the_threads_read_again_leaves_no_reply_twice() {
    let h = opened(vec![roof(6..=7)]);
    let mut rec = h.w.copy.room("abc123").unwrap();
    let plain = kept(&h).into_iter().map(|m| ChatMessage { thread: None, ..m }).collect();
    h.w.copy.restart(&mut rec).unwrap();
    h.w.copy.append(&mut rec, plain).unwrap();
    rec.threaded = false;
    h.w.copy.put_rooms(&[rec]).unwrap();
    h.w.copy.put_threads("abc123", &[]).unwrap();
    let mut b = Both::over(next(&h, true), false);
    b.open();
    assert_eq!((b.roots(), b.shown()), (vec!["5"], vec![1, 2, 3, 4, 5]));
}

/// "Go to the newest messages" opens the conversation that is open: its worker says it again.
#[test]
fn a_conversation_opened_again_shows_its_last_messages() {
    let mut b = Both::of(vec![room("abc123", 1..=250)], false);
    b.open();
    let row = b.row();
    b.run("talk.openAt", json!({"chat": row, "message": "4"}));
    assert!(b.s.talk_chats.newer_left_out);
    b.open();
    assert_eq!(b.shown(), (151..=250).collect::<Vec<_>>());
    assert!(!b.s.talk_chats.newer_left_out);
}
