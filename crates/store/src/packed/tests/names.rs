// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Names: the fork's old notes and extension, each account's data file named after it and found again
//! by it, folders from before.

use super::*;

/// A data file keeps the notes it wrote in its own bytes, so the ones from before the rename
/// (the fork's name) are still what most of it carries: they're read, and mail, calendars and
/// settings come back whole rather than as "unreadable, starting fresh".
#[test]
fn values_written_before_the_rename_are_read() {
    use redb::ReadableTable;

    use super::super::{DEFLATED, FILES, PIECED, WHOLE_MAX};
    use crate::legacy::{OLD_DEFLATED, OLD_PIECED};
    let t = temp("old-markers");
    let (root, files) = (t.join("app"), t.join("Files"));
    let small = serde_json::json!({ "not_read": (0..200).map(|i| format!("cal{i}@example.org")).collect::<Vec<_>>() });
    // Random hex: compresses by about a half, so it still goes in pieces (a run of one letter
    // would go whole, it deflates so well).
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let big: String = (0..WHOLE_MAX * 4)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from_digit(((seed >> 33) % 16) as u32, 16).unwrap_or('0')
        })
        .collect();
    {
        let s = Store::open_packed(&root, &files).unwrap();
        s.save_account_doc("a1", "pim.json", &small).unwrap();
        s.save_account_doc("a1", "big.txt", &big).unwrap();
    }
    // Rewrite both values with the notes the fork used, as a data file from before has them.
    let db = redb::Database::open(files.join("a1.quatrelle")).unwrap();
    {
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx.open_table(FILES).unwrap();
            let kept = table.get("pim.json").unwrap().map(|v| v.value().to_vec()).unwrap();
            assert!(kept.starts_with(DEFLATED), "the test needs a compressed value");
            let mut old = OLD_DEFLATED.to_vec();
            old.extend_from_slice(&kept[DEFLATED.len()..]);
            table.insert("pim.json", old.as_slice()).unwrap();
            let note = table.get("big.txt").unwrap().map(|v| v.value().to_vec()).unwrap();
            assert!(note.starts_with(PIECED) && note.len() == PIECED.len() + 8, "the test needs a value in pieces");
            let mut old = OLD_PIECED.to_vec();
            old.extend_from_slice(&note[PIECED.len()..]);
            table.insert("big.txt", old.as_slice()).unwrap();
            // Its stream, read as its pieces are, starts with the old prefix too.
            let mut pieces = tx.open_table(super::super::PIECES).unwrap();
            let first = pieces.get(("big.txt", 0)).unwrap().map(|v| v.value().to_vec()).unwrap();
            assert!(first.starts_with(DEFLATED), "the test needs a value compressed in pieces");
            let mut old = OLD_DEFLATED.to_vec();
            old.extend_from_slice(&first[DEFLATED.len()..]);
            pieces.insert(("big.txt", 0), old.as_slice()).unwrap();
        }
        tx.commit().unwrap();
    }
    drop(db);

    let s = Store::open_packed(&root, &files).unwrap();
    assert_eq!(s.load_account_doc::<serde_json::Value>("a1", "pim.json").unwrap(), small, "a compressed value comes back");
    assert_eq!(s.load_account_doc::<String>("a1", "big.txt").unwrap(), big, "one kept in pieces comes back");
    let _ = std::fs::remove_dir_all(&t);
}

/// A data file written under the fork's old extension is renamed, once, and the names file
/// follows it: the account keeps its mail, its file and its place in the folder.
#[test]
fn an_old_extension_data_file_is_taken_over() {
    use super::super::{EXTENSION, NAMES};
    use quatrelle_model::{Folder, FolderRole};
    let t = temp("old-extension");
    let root = t.join("root");
    let files = t.join("Files");
    {
        let store = Store::open_packed(&root, &files).unwrap();
        store.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
        store.save_folders("a1", &[Folder { path: "INBOX".into(), role: FolderRole::Inbox, ..Default::default() }]).unwrap();
        let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
        store.write_body(&k, b"Subject: hi\r\n\r\nhello").unwrap();
    }
    let made = std::fs::read_dir(&files).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == EXTENSION)).unwrap();
    let old_name = format!("{}.{}", made.file_stem().unwrap().to_string_lossy(), crate::legacy::OLD_EXTENSION);
    std::fs::rename(&made, files.join(&old_name)).unwrap();
    // The names file still points at the old name, as it did before the rename.
    let names = std::fs::read_to_string(root.join(NAMES)).unwrap();
    std::fs::write(root.join(NAMES), names.replace(&*made.file_name().unwrap().to_string_lossy(), &old_name)).unwrap();

    let store = Store::open_packed(&root, &files).unwrap();
    let taken = store.data_file("a1").unwrap();
    assert_eq!(taken.extension().unwrap(), EXTENSION);
    assert!(taken.exists(), "{} is there", taken.display());
    assert!(!files.join(&old_name).exists(), "the old file is gone, renamed");
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    assert_eq!(store.read_body(&k).unwrap(), b"Subject: hi\r\n\r\nhello", "its mail came along");
    assert!(store.load_folders("a1").unwrap().iter().any(|f| f.path == "INBOX"), "its folders too");
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn each_account_is_one_data_file_named_after_it() {
    let t = temp("one-file");
    let s = Store::open_packed(t.join("app"), t.join("Quatrelle Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example"), account("a2", "old.pst")]).unwrap();
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    s.write_body(&k, b"Subject: hi\r\n\r\nhello").unwrap();
    let mut st = s.load_folder("a1", "INBOX").unwrap();
    st.validity = 1;
    st.messages.push(Summary { key: k.clone(), subject: "hi".into(), flags: Flags::default(), ..Default::default() });
    s.save_folder("a1", "INBOX", &st).unwrap();
    s.save_account_doc("a2", "pim.json", &serde_json::json!({"x": 1})).unwrap();
    // One file per account, named as Outlook names a .pst; nothing loose in the app folder.
    let mut files: Vec<String> =
        std::fs::read_dir(t.join("Quatrelle Files")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, ["old.quatrelle", "zoe@studio.example.quatrelle"]);
    assert!(!t.join("app").join("a1").exists());
    assert_eq!(s.data_file("a1"), Some(t.join("Quatrelle Files").join("zoe@studio.example.quatrelle")));
    // Read back, also after opening again.
    drop(s);
    let s = Store::open_packed(t.join("app"), t.join("Quatrelle Files")).unwrap();
    assert_eq!(s.read_body(&k).unwrap(), b"Subject: hi\r\n\r\nhello");
    assert_eq!(s.load_folder("a1", "INBOX").unwrap().messages.len(), 1);
    assert!(s.account_size("a1") > 0);
    // Folder renames move inside the file; the account going takes its file.
    s.save_folders("a1", &[quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() }]).unwrap();
    s.apply_op("a1", &quatrelle_model::Op::RenameFolder { from: "INBOX".into(), to: "Kept".into() }).unwrap();
    assert_eq!(s.load_folder("a1", "Kept").unwrap().messages.len(), 1);
    assert!(s.read_body(&MessageKey { folder: "Kept".into(), ..k.clone() }).is_some(), "its messages moved too");
    // Removing the account keeps its file, as Outlook keeps a .pst: closed, and no one's.
    let kept = t.join("Quatrelle Files").join("zoe@studio.example.quatrelle");
    assert_eq!(s.remove_account("a1").unwrap(), Some(kept.clone()));
    assert!(kept.exists() && s.data_file("a1").is_none());
    // It still reads (as a file opened from Open & Export).
    let mut keys = Vec::new();
    super::super::read_data_file(&kept, &t.join("read.tmp"), &mut |batch| {
        keys.extend(batch.into_iter().map(|(k, _)| k));
        Ok(())
    })
    .unwrap();
    assert!(keys.iter().any(|k| k.ends_with(".eml")) && keys.iter().any(|k| k == "folders.json"), "{keys:?}");
    // The same address added again: a file of its own beside the kept one, which stays as it was.
    let before = std::fs::read(&kept).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.save_folder("a1", "INBOX", &st).unwrap();
    assert_eq!(s.data_file("a1"), Some(t.join("Quatrelle Files").join("zoe@studio.example (2).quatrelle")));
    assert_eq!(std::fs::read(&kept).unwrap(), before);
    // Deleting (what never held anyone's mail) takes the file.
    s.delete_account("a1").unwrap();
    assert!(!t.join("Quatrelle Files").join("zoe@studio.example (2).quatrelle").exists() && kept.exists());
    let _ = std::fs::remove_dir_all(t);
}

#[test]
fn folders_from_before_come_into_the_data_file() {
    let t = temp("bring-in");
    let app = t.join("app");
    let old = Store::open(&app).unwrap();
    old.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 3, uid: 1 };
    old.write_body(&k, b"Subject: kept\r\n\r\nbody").unwrap();
    old.save_account_doc("a1", "pop-seen.json", &vec!["u1".to_string()]).unwrap();
    assert!(app.join("a1").is_dir());
    let s = Store::open_packed(&app, t.join("Files")).unwrap();
    assert!(!app.join("a1").exists(), "the folder went once it was in");
    assert_eq!(s.read_body(&k).unwrap(), b"Subject: kept\r\n\r\nbody");
    assert_eq!(s.load_account_doc::<Vec<String>>("a1", "pop-seen.json").unwrap(), vec!["u1".to_string()]);
    assert!(t.join("Files").join("zoe@studio.example.quatrelle").is_file());
    let _ = std::fs::remove_dir_all(t);
}

/// With the list damaged, an account's data file is found again by its name as the disk has it,
/// in whatever case: the name the account would be given now names no file on a disk that tells
/// cases apart, and its mail read as gone.
#[test]
fn a_damaged_list_finds_a_file_by_its_name_as_the_disk_has_it() {
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let t = temp("names-case");
    let (app, files) = (t.join("app"), t.join("Files"));
    let s = Store::open_packed(&app, &files).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.write_body(&k, b"Subject: kept\r\n\r\nkept").unwrap();
    let made = s.data_file("a1").unwrap();
    drop(s);
    let cased = files.join("Zoe@Studio.example.quatrelle");
    std::fs::rename(&made, &cased).unwrap();
    std::fs::write(app.join(super::super::NAMES), b"{\"a1\": ").unwrap();
    let s = Store::open_packed(&app, &files).unwrap();
    assert_eq!(s.data_file("a1"), Some(cased));
    assert_eq!(s.read_body(&k).unwrap(), b"Subject: kept\r\n\r\nkept");
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// What finding data files again looks at is bounded in data files, not in the folder's other
/// entries: a file is found among more of those than the bound, and among as many data files as
/// the bound; past it, none is guessed (one of an account's name could be among those not looked
/// at).
#[test]
fn a_damaged_list_looks_at_so_many_data_files() {
    use super::super::names::FILES_MAX;
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let t = temp("names-many");
    let (app, files) = (t.join("app"), t.join("Files"));
    let s = Store::open_packed(&app, &files).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.write_body(&k, b"Subject: kept\r\n\r\nkept").unwrap();
    let file = s.data_file("a1").unwrap();
    drop(s);
    let damaged_then_opened = || {
        std::fs::write(app.join(super::super::NAMES), b"{\"a1\": ").unwrap();
        Store::open_packed(&app, &files).unwrap().data_file("a1")
    };
    for i in 0..=FILES_MAX {
        std::fs::write(files.join(format!("note {i}.txt")), b"").unwrap();
    }
    assert_eq!(damaged_then_opened(), Some(file.clone()), "other entries aren't counted");
    for i in 1..FILES_MAX {
        std::fs::write(files.join(format!("other {i}.quatrelle")), b"").unwrap();
    }
    assert_eq!(damaged_then_opened(), Some(file.clone()), "as many data files as the bound");
    std::fs::write(files.join(format!("other {FILES_MAX}.quatrelle")), b"").unwrap();
    assert_eq!(damaged_then_opened(), None, "past the bound none is guessed");
    assert!(file.is_file());
    let _ = std::fs::remove_dir_all(t);
}

/// Damaged lists are kept nine at most (`.bad`, `.bad.2`… `.bad.9`): one more replaces the one
/// kept longest, never another.
#[test]
fn a_damaged_list_kept_with_nine_others_replaces_the_oldest() {
    let t = temp("names-aside");
    let (app, files) = (t.join("app"), t.join("Files"));
    let s = Store::open_packed(&app, &files).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.save_account_doc("a1", "pim.json", &serde_json::json!({"notes": []})).unwrap();
    drop(s);
    let slot = |i: u64| app.join(if i == 1 { "datafiles.json.bad".to_string() } else { format!("datafiles.json.bad.{i}") });
    let now = std::time::SystemTime::now();
    for i in 1..=9 {
        std::fs::write(slot(i), format!("kept {i}")).unwrap();
        // The fourth is the one kept longest.
        let age = if i == 4 { 86_400 } else { 60 * i };
        std::fs::File::options().write(true).open(slot(i)).unwrap().set_modified(now - std::time::Duration::from_secs(age)).unwrap();
    }
    std::fs::write(app.join(super::super::NAMES), b"{\"a1\": ").unwrap();
    drop(Store::open_packed(&app, &files).unwrap());
    for i in 1..=9 {
        let kept = std::fs::read(slot(i)).unwrap();
        let want = if i == 4 { b"{\"a1\": ".to_vec() } else { format!("kept {i}").into_bytes() };
        assert_eq!(kept, want, "{}", slot(i).display());
    }
    assert!(!app.join("datafiles.json.bad.10").exists());
    let _ = std::fs::remove_dir_all(t);
}

/// An account kept online only has no data file: none is made for it beside an old file of its
/// name, and none is found again for it when the list is damaged. Given the old file, it held its
/// mail in memory as it opened and removed it: a removed account's kept file gone.
#[test]
fn an_online_only_account_is_given_no_data_file_of_its_name() {
    let k = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let t = temp("names-online-only");
    let (app, files) = (t.join("app"), t.join("Files"));
    let s = Store::open_packed(&app, &files).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.write_body(&k, b"Subject: removed\r\n\r\nold").unwrap();
    let old = s.remove_account("a1").unwrap().unwrap();
    let imap = quatrelle_model::ServerConfig { host: "imap.studio.example".into(), ..Default::default() };
    let online = AccountConfig { online_only: true, imap, ..account("a1", "zoe@studio.example") };
    assert!(online.keeps_online());
    s.set_online_only("a1", true).unwrap();
    s.save_accounts(std::slice::from_ref(&online)).unwrap();
    let data_files = std::fs::read_dir(&files).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == super::super::EXTENSION));
    assert_eq!(data_files.count(), 1, "none made beside the old one");
    drop(s);
    let before = std::fs::read(&old).unwrap();
    std::fs::write(app.join(super::super::NAMES), b"{\"a1\": ").unwrap();
    let s = Store::open_packed(&app, &files).unwrap();
    assert_eq!(s.data_file("a1"), None, "none found again for it");
    s.set_online_only("a1", true).unwrap();
    drop(s);
    assert_eq!(std::fs::read(&old).unwrap(), before, "the old file stays as it was");
    let _ = std::fs::remove_dir_all(t);
}

/// A damaged list that can't be kept aside (every place for it taken by a folder) is left as it
/// was, and the opening stops: nothing is written in its place.
#[test]
fn a_damaged_list_that_cant_be_kept_aside_is_left_as_it_was() {
    let t = temp("names-not-aside");
    let (app, files) = (t.join("app"), t.join("Files"));
    let s = Store::open_packed(&app, &files).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.save_account_doc("a1", "pim.json", &serde_json::json!({"notes": []})).unwrap();
    drop(s);
    std::fs::create_dir(app.join("datafiles.json.bad")).unwrap();
    for i in 2..=9 {
        std::fs::create_dir(app.join(format!("datafiles.json.bad.{i}"))).unwrap();
    }
    std::fs::write(app.join(super::super::NAMES), b"{\"a1\": ").unwrap();
    let opened = Store::open_packed(&app, &files);
    assert_eq!(std::fs::read(app.join(super::super::NAMES)).unwrap(), b"{\"a1\": ", "the list is left as it was");
    let list = app.join(super::super::NAMES).display().to_string();
    assert!(matches!(&opened, Err(crate::StoreError::NamesUnreadable { path, .. }) if *path == list), "{:?}", opened.map(drop));
    let _ = std::fs::remove_dir_all(t);
}

/// A new data file where the user chose it (upstream issue #360) is made there once, as it's
/// named: empty, readable by its owner only, and the account's data file from then on (no file
/// made, taken away, then made again later, leaving a moment for another to be put in its
/// place). Named again, or where a file is already, it's refused and nothing is made.
#[test]
fn a_new_data_file_is_made_once_where_it_was_asked_for() {
    let t = temp("new-in-place");
    let s = Store::open_packed(t.join("app"), t.join("Quatrelle Files")).unwrap();
    std::fs::create_dir_all(t.join("Archives")).unwrap();
    let file = t.join("Archives").join("Old mail.quatrelle");
    assert_eq!(s.new_in_place("old", &file).unwrap(), file);
    let m = std::fs::symlink_metadata(&file).expect("made as it's named");
    assert!(m.is_file() && m.len() == 0, "{m:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(m.permissions().mode() & 0o777, 0o600, "its owner's only");
    }
    // Taken on: the same file is the account's data file, written to where it is.
    s.take_on_in_place("old").unwrap();
    assert_eq!(s.data_file("old").as_deref(), Some(file.as_path()));
    assert!(std::fs::metadata(&file).unwrap().len() > 0, "written where it is");
    // Named again, or a file there already: refused, nothing else made.
    assert!(s.new_in_place("old", &t.join("Archives").join("Other.quatrelle")).is_err());
    assert!(!t.join("Archives").join("Other.quatrelle").exists());
    assert!(s.new_in_place("new", &file).unwrap_err().contains("there already"));
    let _ = std::fs::remove_dir_all(&t);
}
