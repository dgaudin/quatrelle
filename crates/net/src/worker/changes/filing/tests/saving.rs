// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages saved as `.msg` files by the pool: where they go, and what is said of those that don't.

use std::path::{Path, PathBuf};

use quatrelle_model::Summary;

use super::*;

const RAW: &[u8] = b"From: Ana <ana@studio.example>\r\nTo: ben@studio.example\r\nSubject: Plans\r\n\r\nHello\r\n";

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-save-msg-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

/// The message `uid`, kept in the cache or not, to be saved at `path`.
fn file(uid: u32, path: &Path, numbered: bool) -> MsgFile {
    let summary = Summary { key: key(uid), ..Default::default() };
    MsgFile { summary, role: Default::default(), raw: None, path: path.to_string_lossy().into_owned(), numbered }
}

/// What came of `files`, the first ten messages in the cache.
fn save(files: Vec<MsgFile>) -> (Vec<String>, Vec<String>) {
    let store = Store::memory();
    (1..=10).for_each(|uid| store.write_body(&key(uid), RAW).unwrap());
    let mut pool = Pool::new(store, Arc::new(MemoryCredentials::default()));
    pool.submit(Job::SaveMsg { ask: 7, files, marks: Default::default() });
    let Some(Event::MsgSaved { ask: 7, saved, failed }) = pool.wait(Duration::from_secs(60)) else { panic!("no answer") };
    assert!(pool.poll().is_empty(), "one answer");
    pool.shutdown_and_wait();
    (saved, failed)
}

fn subject(path: &Path) -> String {
    quatrelle_mime::parse(&read_message_file(&path.to_string_lossy()).unwrap()).unwrap().subject
}

/// One that can't be saved doesn't stop the others, and is said; a name taken gets a number; the
/// file the user named is written over, and stays who may read it.
#[test]
fn each_goes_where_it_was_asked_or_is_said() {
    let dir = scratch("where");
    let (plans, own) = (dir.join("Plans.msg"), dir.join("Own.msg"));
    std::fs::write(&plans, b"another file").unwrap();
    std::fs::write(&own, b"the file before, longer than nothing").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o664)).unwrap();
    let long = dir.join(format!("{}.msg", "予".repeat(80)));
    let long4 = dir.join(format!("{}.msg", "😀".repeat(80)));
    let files = vec![
        file(1, &plans, true),
        file(99, &dir.join("Gone.msg"), true),
        file(2, &plans, true),
        file(3, &own, false),
        file(4, &dir.join("no folder").join("a.msg"), true),
        file(5, &long, true),
        file(6, &long4, true),
    ];
    let (saved, failed) = save(files);
    let names: Vec<String> = saved.iter().map(|p| Path::new(p).file_name().unwrap().to_string_lossy().into_owned()).collect();
    let long4 = format!("{}.msg", "😀".repeat(60));
    assert_eq!(names, ["Plans (2).msg", "Plans (3).msg", "Own.msg", &format!("{}.msg", "予".repeat(80)), &long4]);
    assert_eq!((failed.len(), failed[0].as_str()), (2, "the message isn't downloaded"));
    assert!(failed[1].contains("no folder"), "{failed:?}");
    assert_eq!(std::fs::read(&plans).unwrap(), b"another file");
    assert!(saved.iter().all(|p| subject(Path::new(p)) == "Plans"));
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&own).unwrap().permissions()) & 0o777, 0o664);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 6, "nothing else is left there");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A read-only file isn't written over, and what couldn't be written is an error, never a file
/// said saved. (What a full disk leaves: `quatrelle_store::save_file`'s own tests.)
#[test]
#[cfg(target_os = "linux")]
fn what_cant_be_written_is_never_said_saved() {
    let dir = scratch("refused");
    let kept = dir.join("kept.msg");
    std::fs::write(&kept, b"mine").unwrap();
    std::fs::set_permissions(&kept, std::os::unix::fs::PermissionsExt::from_mode(0o444)).unwrap();
    // (Root may write anywhere: no refusal to see.)
    let root = std::fs::OpenOptions::new().write(true).open(&kept).is_ok();
    let (saved, failed) = save(vec![file(1, &kept, false), file(2, Path::new("/dev/full"), false)]);
    assert!(failed.last().is_some_and(|e| e.starts_with("/dev/full: ")), "{failed:?}");
    if !root {
        assert_eq!((saved.len(), failed.len(), std::fs::read(&kept).unwrap()), (0, 2, b"mine".to_vec()));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Closing lets the message being written end, and starts no other: the first, bigger than a pipe
/// takes at once, goes to one, which holds it until it's read, and Quatrelle closes meanwhile.
#[test]
#[cfg(unix)]
fn closing_stops_between_two_messages() {
    let dir = scratch("closing");
    let pipe = dir.join("pipe");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let store = Store::memory();
    store.write_body(&key(1), &[RAW, &b"More of it.\r\n".repeat(20_000)].concat()).unwrap();
    let mut pool = Pool::new(store, Arc::new(MemoryCredentials::default()));
    pool.submit(Job::SaveMsg {
        ask: 1,
        files: vec![file(1, &pipe, false), file(1, &dir.join("a.msg"), true), file(1, &dir.join("b.msg"), true)],
        marks: Default::default(),
    });
    // Open once the save has begun, and held until this is read.
    let mut reader = std::fs::File::open(&pipe).unwrap();
    pool.shutdown();
    let mut first = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut first).unwrap();
    assert!(first.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    let Some(Event::MsgSaved { saved, failed, .. }) = pool.wait(Duration::from_secs(60)) else { panic!("no answer") };
    assert_eq!((saved, failed.len()), (vec![pipe.to_string_lossy().into_owned()], 2));
    assert!(!dir.join("a.msg").exists() && !dir.join("b.msg").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
