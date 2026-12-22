// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation's messages in the other folders cost on a very big mailbox: 550,000
//! messages in 110 folders of uneven sizes (one of 150,000, an Inbox of 60,000, Sent Items of
//! 40,000, the rest from tens of thousands down to a few hundred), made up, in a data file as the
//! app keeps it. Conversations of five messages lie across the folders; one in ten answers a
//! chain of twenty more; ids are as long as Exchange's. No copy of anyone's mail.
//!
//! The window is played: a frame each 50 ms while it looks (as `frame.rs` asks), the work done on
//! a thread, as its lane does it. Printed: the time until Sent Items' messages show and until
//! every folder's do, the longest the window's thread was held, what the index weighs, what
//! the process holds, and the data file's size. The mailbox is kept in `MC_CACHE` (made there the
//! first time, about a minute), so each step can be run again:
//!
//! ```text
//! MC_CACHE=/var/tmp/conv-gros cargo test -p quatrelle-engine --release --lib bench::conversations::half_a_million -- --ignored --nocapture
//! ```
//!
//! The cold runs have the file put out of the system's cache first (`dd oflag=nocache`, GNU's).

use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use crate::model::{EmailAddress, Event, Folder, FolderRole, MessageKey, Summary};
use crate::store::FolderState;

use super::*;

pub(super) const NOW: i64 = 1_800_000_000;
pub(super) const ACCOUNT: &str = "big";
pub(super) const TOTAL: u32 = 550_000;
const FOLDERS: u32 = 110;
/// Messages in a conversation.
const EACH: u32 = 5;

/// The folders, with how many messages each has.
fn folders() -> Vec<(String, FolderRole, u32)> {
    let mut out = vec![
        ("INBOX".to_string(), FolderRole::Inbox, 60_000),
        ("Sent".to_string(), FolderRole::Sent, 40_000),
        ("Projects".to_string(), FolderRole::Other, 150_000),
    ];
    let left = TOTAL - 250_000;
    let weight = |i: u32| 1.0 / f64::from(i + 4).powf(1.3);
    let whole: f64 = (3..FOLDERS).map(|i| weight(i - 3)).sum();
    for i in 3..FOLDERS {
        out.push((format!("Projects/Folder {i:03}"), FolderRole::Other, (f64::from(left) * weight(i - 3) / whole) as u32));
    }
    let short = TOTAL - out.iter().map(|(_, _, n)| n).sum::<u32>();
    out[3].2 += short;
    out
}

/// The id of message `at` of conversation `c`, as long as Exchange's.
fn id(c: u32, at: u32) -> String {
    let n = (u64::from(c) << 8 | u64::from(at)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    format!("<AM9PR04MB{:04}{n:016X}{:012X}@AM9PR04MB{:04}.prod.outlook.example>", c % 9973, n >> 13, c % 9973)
}

/// A text of its own for message `n`, as little alike as mail's (the file isn't smaller than a
/// real one's for it).
fn words(n: u32) -> String {
    let mut x = u64::from(n).wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = String::new();
    while out.len() < 180 {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let w = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
        (0..3).for_each(|i| {
            out.extend([char::from(b"bdfgklmnprstvzch"[(w >> (6 * i)) as usize & 15]), char::from(b"aeio"[(w >> (6 * i + 4)) as usize & 3])])
        });
        out.push(' ');
    }
    out
}

/// Message `n` of the mailbox: spread out, so a conversation's lie in different folders.
fn message(n: u32, folder: &str, uid: u32, count: u32) -> Summary {
    let g = (u64::from(n) * 214_741 % u64::from(TOTAL)) as u32;
    let (c, at) = (g / EACH, g % EACH);
    let long = if c.is_multiple_of(10) { 20 } else { 0 };
    let references: Vec<String> = if at == 0 { Vec::new() } else { (0..long).map(|i| id(c, 100 + i)).chain((0..at).map(|i| id(c, i))).collect() };
    let person =
        |i: u32| EmailAddress::new(format!("Person{} Surname{}", (c + i) % 900, (c + i) % 700), format!("person{}@studio.example", (c + i) % 900));
    Summary {
        key: MessageKey { account: ACCOUNT.into(), folder: folder.into(), validity: 1, uid },
        message_id: id(c, at),
        in_reply_to: references.last().cloned().unwrap_or_default(),
        references,
        subject: format!("{}Review of storyboard number {c} for the winter film", if at == 0 { "" } else { "Re: " }),
        from: person(at),
        to: (1..4).map(|i| person(at + i)).collect(),
        cc: (4..6).map(|i| person(at + i)).collect(),
        date: NOW - i64::from(count - uid) * 300 - 1_000,
        size: 40_000 + c % 30_000,
        preview: words(n),
        ..Default::default()
    }
}

/// The mailbox in `cache`, made when it isn't there.
fn mailbox(cache: &std::path::Path) -> Store {
    numbered(cache, false)
}

/// [`mailbox`], each folder's messages numbered from 1 (IMAP's way), or the account's all from one
/// numbering (`across`: Exchange's, Microsoft 365's and JMAP's).
pub(super) fn numbered(cache: &std::path::Path, across: bool) -> Store {
    let store = Store::open_packed(cache.join("root"), cache.join("files")).unwrap();
    if store.load_folders(ACCOUNT).unwrap().len() == FOLDERS as usize {
        return store;
    }
    let t = Instant::now();
    store
        .save_accounts(&[crate::model::AccountConfig { id: ACCOUNT.into(), name: "Me".into(), email: "me@big.example".into(), ..Default::default() }])
        .unwrap();
    let mut n = 0;
    let mut list = Vec::new();
    for (path, role, count) in folders() {
        let mut messages: Vec<Summary> = (1..=count).map(|uid| message(n + uid - 1, &path, uid, count)).collect();
        let first = if across { n } else { 0 };
        messages.iter_mut().for_each(|m| m.key.uid += first);
        n += count;
        messages.reverse();
        store.save_folder(ACCOUNT, &path, &FolderState { validity: 1, uid_next: first + count + 1, messages, ..Default::default() }).unwrap();
        list.push(Folder { account: ACCOUNT.into(), path, delimiter: Some('/'), role, selectable: true, total: count, ..Default::default() });
    }
    store.save_folders(ACCOUNT, &list).unwrap();
    println!("made {n} messages in {} folders in {:.0} s", list.len(), t.elapsed().as_secs_f64());
    store
}

/// The data file put out of the system's cache.
pub(super) fn chill(cache: &std::path::Path) {
    for f in std::fs::read_dir(cache.join("files")).unwrap().flatten() {
        std::fs::File::open(f.path()).unwrap().sync_all().unwrap();
        let of = format!("of={}", f.path().display());
        let done = std::process::Command::new("dd").args([&of, "oflag=nocache", "conv=notrunc,fdatasync", "count=0", "status=none"]).status();
        assert!(done.is_ok_and(|s| s.success()), "dd, to put the file out of the cache");
    }
}

/// The window, its finding lane a thread.
struct Window {
    s: Session,
    lane: Sender<crate::ElsewhereWork>,
    /// The longest a call held the window's thread.
    worst: Duration,
}

impl Window {
    fn open(cache: &std::path::Path) -> Window {
        let mut s = Session::open(Some(mailbox(cache)), Clock::new(NOW, 0));
        s.defer_index_reading(true);
        s.prefs.mark_read_on_open = false;
        s.run("view.conversations", &json!({"on": true})).unwrap();
        s.run("folder.open", &json!({"account": ACCOUNT, "folder": "INBOX"})).unwrap();
        let (lane, rx) = channel::<crate::ElsewhereWork>();
        std::thread::spawn(move || {
            while let Ok(w) = rx.recv() {
                w.run();
            }
        });
        Window { s, lane, worst: Duration::ZERO }
    }

    fn held<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
        let t = Instant::now();
        let r = f(&mut self.s);
        self.worst = self.worst.max(t.elapsed());
        r
    }

    fn frame(&mut self) {
        self.held(Session::tick);
        if let Some(work) = self.held(Session::take_elsewhere_work) {
            self.lane.send(work).unwrap();
        }
    }

    /// The `n`th message of the list opened.
    fn click(&mut self, n: usize) {
        let key = self.s.list[n].key.to_id();
        self.held(|s| s.run("list.open", &json!({"key": key})).unwrap());
        self.frame();
    }

    fn sent(&self) -> bool {
        self.s.reading.as_ref().is_some_and(|r| r.thread.iter().any(|k| k.folder == "Sent"))
    }

    /// Frames until every folder was looked in: when Sent Items' messages showed, and the end.
    fn wait(&mut self) -> (Option<Duration>, Duration) {
        let t = Instant::now();
        let mut sent = self.sent().then_some(Duration::ZERO);
        while self.s.looking_elsewhere() {
            std::thread::sleep(Duration::from_millis(50));
            self.frame();
            if sent.is_none() && self.sent() {
                sent = Some(t.elapsed());
            }
        }
        (sent, t.elapsed())
    }

    fn told(&mut self, what: &str) {
        let (sent, all) = self.wait();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!(
            "{what}: Sent Items after {}, every folder after {:.0} ms; {} messages shown; window held {:.1} ms at most; {}",
            sent.map_or("-".into(), |d| format!("{:.0} ms", ms(d))),
            ms(all),
            self.s.reading.as_ref().map_or(0, |r| r.thread.len()),
            ms(std::mem::take(&mut self.worst)),
            rss()
        );
        let (indexed, opened) = self.s.elsewhere.pages_read();
        println!("  index {:.1} MB; {indexed} pages indexed and {opened} opened so far", self.s.elsewhere.index_bytes() as f64 / 1e6);
    }
}

/// The first messages of the list whose conversation has one in Sent Items.
fn answered(s: &Session) -> Vec<usize> {
    let store = s.store.clone().unwrap();
    let sent = store.load_folder(ACCOUNT, "Sent").unwrap();
    let subjects: std::collections::HashSet<&str> = sent.messages.iter().map(|m| m.subject.trim_start_matches("Re: ")).collect();
    s.list.iter().enumerate().filter(|(_, m)| subjects.contains(m.subject.trim_start_matches("Re: "))).map(|(i, _)| i).take(40).collect()
}

#[test]
#[ignore]
fn half_a_million() {
    let cache = PathBuf::from(std::env::var("MC_CACHE").expect("MC_CACHE: a folder to keep the mailbox in"));
    std::fs::create_dir_all(&cache).unwrap();
    drop(mailbox(&cache));
    let bytes: u64 = std::fs::read_dir(cache.join("files")).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
    println!("data file: {:.0} MB", bytes as f64 / 1e6);
    let rows = answered(&Window::open(&cache).s);
    for (what, cold) in [("first look, cold disk", true), ("first look, warm", false)] {
        let mut w = Window::open(&cache);
        if cold {
            chill(&cache);
        }
        println!("inbox open: {}", rss());
        w.click(rows[0]);
        w.told(what);
        for &n in &rows[1..4] {
            w.click(n);
            w.told("  another conversation");
        }
        // One comes into Projects, as a sync files it.
        let mut st = w.s.store.clone().unwrap().load_folder(ACCOUNT, "Projects").unwrap();
        let mut m = Summary::clone(&st.messages[0]);
        (m.key.uid, m.message_id) = (st.uid_next, format!("<fresh{}@x.example>", st.uid_next));
        st.uid_next += 1;
        st.messages.insert(0, m);
        w.s.store.clone().unwrap().save_folder(ACCOUNT, "Projects", &st).unwrap();
        w.held(|s| s.apply(Event::FolderChanged { account: ACCOUNT.into(), folder: "Projects".into() }));
        w.worst = Duration::ZERO;
        w.frame();
        w.told("one message come into the folder of 150,000");
    }
    let mut w = Window::open(&cache);
    chill(&cache);
    for &n in &rows[10..20] {
        w.click(n);
        std::thread::sleep(Duration::from_millis(100));
        w.frame();
    }
    w.told("ten conversations opened in a second while it's made, cold disk (after the tenth)");
}
