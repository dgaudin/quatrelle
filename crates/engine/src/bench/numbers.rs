// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the numbering of a very big mailbox costs as an account starts: the mailbox of
//! `conversations.rs` (550,000 messages in 110 folders), its messages numbered across the account
//! as Exchange's, Microsoft 365's and JMAP's are, by a version from before numbers were set aside.
//! Printed: the first start (every list read, what each number was listed as written), the next
//! ones, what confirming messages costs, and how long the window was held meanwhile (a frame each
//! 50 ms, a message or a folder opened each half second), beside the same with nothing going on.
//! The mailbox is kept in `MC_CACHE`, made there the first time:
//!
//! ```text
//! MC_CACHE=/var/tmp/numbers-big cargo test -p quatrelle-engine --release --lib bench::numbers -- --ignored --nocapture
//! ```

use quatrelle_jmap::{Said, State};

use super::conversations::{ACCOUNT, NOW, TOTAL, chill, numbered};
use super::*;
use crate::model::MessageKey;

/// A message's id on the server, as long as Exchange's.
fn server_id(n: u32) -> String {
    let x = u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    format!("AAMkAGI2TG93AAA{:0>100}{x:016x}{:08x}AAA=", "BGAAAAAADUuTJK", n)
}

/// The bytes this process gave the system to write so far.
fn written() -> u64 {
    let io = std::fs::read_to_string("/proc/self/io").unwrap_or_default();
    io.lines().find_map(|l| l.strip_prefix("wchar: ")?.parse().ok()).unwrap_or(0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The account's numbering as the earlier version left it.
fn as_before(store: &Store) {
    let mut st = State::on_its_own();
    (1..=TOTAL).for_each(|n| st.set_number(&server_id(n), n));
    st.save(store, ACCOUNT).unwrap();
    let mut kept: serde_json::Value = serde_json::from_slice(&store.account_file(ACCOUNT, "jmap.json").unwrap().unwrap()).unwrap();
    kept.as_object_mut().unwrap().remove("counted");
    let files = [("jmap.json".to_string(), serde_json::to_vec(&kept).unwrap()), ("numbers.json".to_string(), br#"{"upto":0}"#.to_vec())];
    store.write_account_files(ACCOUNT, &files).unwrap();
    store.remove_account_files(ACCOUNT, "numbers-right").unwrap();
}

/// The window used until `done`: each frame's and each click's longest, and how many went by.
fn used(s: &mut Session, done: impl Fn() -> bool) -> (Duration, Duration, usize) {
    let (mut frame, mut click, mut frames) = (Duration::ZERO, Duration::ZERO, 0usize);
    while !done() {
        let t = Instant::now();
        s.tick();
        frame = frame.max(t.elapsed());
        if frames.is_multiple_of(10) {
            let t = Instant::now();
            if frames.is_multiple_of(40) {
                let folder = format!("Projects/Folder {:03}", 10 + frames / 40 % 90);
                s.run("folder.open", &json!({"account": ACCOUNT, "folder": folder})).unwrap();
            } else {
                let key = s.list[frames / 10].key.to_id();
                s.run("list.open", &json!({"key": key})).unwrap();
            }
            click = click.max(t.elapsed());
        }
        frames += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
    (frame, click, frames)
}

#[test]
#[ignore]
fn half_a_million_numbers() {
    let cache = PathBuf::from(std::env::var("MC_CACHE").expect("MC_CACHE: a folder to keep the mailbox in"));
    std::fs::create_dir_all(&cache).unwrap();
    let store = numbered(&cache, true);
    let mut s = Session::open(Some(store.clone()), Clock::new(NOW, 0));
    s.prefs.mark_read_on_open = false;
    let until = Instant::now() + Duration::from_secs(5);
    let (frame, click, frames) = used(&mut s, || Instant::now() >= until);
    println!("nothing going on: a frame {:.1} ms at most, a click {:.1} ms ({frames} frames)", ms(frame), ms(click));

    for cold in [true, false] {
        as_before(&store);
        if cold {
            chill(&cache);
        }
        let (at, from) = (written(), Instant::now());
        let theirs = store.clone();
        let account = std::thread::spawn(move || {
            let st = State::load(&theirs, ACCOUNT).unwrap();
            (st.old_up_to(), from.elapsed())
        });
        let (frame, click, frames) = used(&mut s, || account.is_finished());
        let (up_to, took) = account.join().unwrap();
        assert_eq!(up_to, TOTAL);
        println!(
            "first start, {}: {:.0} ms on the account's thread, {:.1} MB written; the window: a frame {:.1} ms at most, a click {:.1} ms ({frames} frames); {}",
            if cold { "cold disk" } else { "warm" },
            ms(took),
            (written() - at) as f64 / 1e6,
            ms(frame),
            ms(click),
            rss()
        );
    }
    let old = store.account_file(ACCOUNT, "numbers-old.bin").unwrap().unwrap();
    let numbering = store.account_file(ACCOUNT, "jmap.json").unwrap().unwrap();
    println!("numbers-old.bin {:.1} MB; jmap.json {:.1} MB", old.len() as f64 / 1e6, numbering.len() as f64 / 1e6);

    // What a start read and wrote before: the numbering alone.
    let t = Instant::now();
    let read: serde_json::Value = serde_json::from_slice(&store.account_file(ACCOUNT, "jmap.json").unwrap().unwrap()).unwrap();
    println!("jmap.json read alone: {:.0} ms", ms(t.elapsed()));
    drop(read);
    let paths: Vec<String> = store.load_folders(ACCOUNT).unwrap().into_iter().map(|f| f.path).collect();
    for what in ["a start after it", "another"] {
        let (at, t) = (written(), Instant::now());
        State::load(&store, ACCOUNT).unwrap();
        println!("{what}: {:.0} ms, {} bytes written", ms(t.elapsed()), written() - at);
    }
    let t = Instant::now();
    let known = paths.iter().filter(|p| store.folder_next(ACCOUNT, p).unwrap().1 > 0).count();
    assert_eq!(known, paths.len());
    println!("  of which every folder's next number: {:.1} ms", ms(t.elapsed()));

    let mut st = State::load(&store, ACCOUNT).unwrap();
    let projects = store.load_folder(ACCOUNT, "Projects").unwrap();
    let step = projects.messages.len() / 100;
    let some: Vec<(MessageKey, u64)> =
        projects.messages.iter().step_by(step).take(100).map(|m| (m.key.clone(), quatrelle_jmap::mark_of(m))).collect();
    let (at, t) = (written(), Instant::now());
    for (key, mark) in &some {
        let asked = st.to_check(std::slice::from_ref(key));
        let said: Said = asked.iter().map(|(_, id)| (id.clone(), Some(*mark))).collect();
        let found = st.checked(&store, ACCOUNT, &asked, &said).unwrap();
        assert!(asked.len() == 1 && found.wrong.is_empty() && !found.unsaid);
        assert!(st.to_check(std::slice::from_ref(key)).is_empty());
    }
    println!("{} messages confirmed one at a time: {:.1} ms and {} bytes written each", some.len(), ms(t.elapsed()) / 100.0, (written() - at) / 100);
    // What that's made of: the page of the list the message is in, read; and any small write.
    let t = Instant::now();
    some.iter().for_each(|(k, _)| drop(store.load_page_of(ACCOUNT, "Projects", k.uid).unwrap()));
    println!("  of which the list's page read: {:.1} ms", ms(t.elapsed()) / 100.0);
    let (at, t) = (written(), Instant::now());
    for i in 0..100u8 {
        store.write_account_files(ACCOUNT, &[("bench.bin".to_string(), vec![i; 1024])]).unwrap();
    }
    println!("  any write of a kilobyte: {:.1} ms and {} bytes", ms(t.elapsed()) / 100.0, (written() - at) / 100);
    let keys: Vec<MessageKey> = projects.messages.iter().map(|m| m.key.clone()).collect();
    let mut asked = st.to_check(&keys);
    asked.truncate(5_000);
    let by_number: std::collections::HashMap<u32, u64> = projects.messages.iter().map(|m| (m.key.uid, quatrelle_jmap::mark_of(m))).collect();
    let (at, t) = (written(), Instant::now());
    for few in asked.chunks(50) {
        let said: Said = few.iter().map(|(k, id)| (id.clone(), Some(by_number[&k.uid]))).collect();
        st.checked(&store, ACCOUNT, few, &said).unwrap();
    }
    println!(
        "{} confirmed 50 at a time: {:.0} ms and {:.0} KB written each time",
        asked.len(),
        ms(t.elapsed()) * 50.0 / asked.len() as f64,
        (written() - at) as f64 * 50.0 / asked.len() as f64 / 1e3
    );
    let again = State::load(&store, ACCOUNT).unwrap();
    let done: Vec<MessageKey> = asked.into_iter().map(|(k, _)| k).collect();
    assert!(again.to_check(&done).is_empty(), "asked again at the next start");
}
