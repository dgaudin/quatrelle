// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages saved as `.msg` files by the pool: where they go, and what is said of those that don't.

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

/// A read-only file isn't written over, and a full disk is an error, never a file said saved.
#[test]
#[cfg(target_os = "linux")]
fn a_read_only_file_and_a_full_disk_are_errors() {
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

/// Closing doesn't wait for a long save: it stops between two messages.
#[test]
fn closing_stops_between_two_messages() {
    let dir = scratch("closing");
    let store = Store::memory();
    store.write_body(&key(1), RAW).unwrap();
    let mut pool = Pool::new(store, Arc::new(MemoryCredentials::default()));
    pool.shutdown();
    pool.save_msg(1, (0..3).map(|_| file(1, &dir.join("a.msg"), true)).collect(), Default::default());
    let Some(Event::MsgSaved { saved, failed, .. }) = pool.wait(Duration::from_secs(60)) else { panic!("no answer") };
    assert_eq!((saved.len(), failed.len()), (0, 3));
    std::fs::remove_dir_all(&dir).unwrap();
}
