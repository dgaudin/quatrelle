// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Store tests: mail on its way to another account, and what is set aside for it.

use quatrelle_model::job::transfer::*;

use super::*;

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

fn lot(n: u64, uids: std::ops::Range<u32>) -> TransferLot {
    let entries = uids.map(|uid| TransferEntry::waiting(&Summary { key: key(uid), size: 10, ..Default::default() })).collect();
    TransferLot {
        lot: n,
        source: "a1".into(),
        to_account: "a2".into(),
        to_folder: "INBOX".into(),
        target_server: "local".into(),
        entries,
        ..Default::default()
    }
}

fn sources(s: &Store) -> Vec<String> {
    s.files.list(&s.transfers_dir("a1").join("src")).into_iter().map(|(n, _)| n).collect()
}

fn on_disk(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("quatrelle-transfers-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let s = Store::open(&dir).unwrap();
    (dir, s)
}

#[test]
fn a_lot_survives_a_round_trip_on_disk() {
    let (dir, s) = on_disk("round");
    let (a, b) = (lot(10, 0..3), lot(9, 3..5));
    s.add_transfer_lot(&a).unwrap();
    s.add_transfer_lot(&b).unwrap();
    assert!(s.add_transfer_lot(&lot(9, 7..8)).is_err(), "never written over");
    let again = Store::open(&dir).unwrap();
    assert_eq!(again.transfer_lots("a1").unwrap(), (vec![b, a], 0));
    assert_eq!(again.transfer_lots("a2").unwrap(), (vec![], 0));
    fs::write(again.lot_path("a1", 9), b"noise").unwrap();
    assert_eq!(again.transfer_lots("a1").unwrap().1, 1);
    assert_eq!(fs::read(again.account_dir("a1").join("transfers-aside/9.json")).unwrap(), b"noise");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_lot_is_set_aside_and_the_others_are_read() {
    let s = Store::memory();
    s.add_transfer_lot(&lot(8, 0..1)).unwrap();
    let dir = s.transfers_dir("a1");
    s.files.write(&dir.join("7.json"), b"noise").unwrap();
    // Another account's, and one under another's number: copied here, not written here.
    s.files.write(&dir.join("6.json"), &TransferLot { source: "a3".into(), ..lot(6, 0..0) }.to_json()).unwrap();
    s.files.write(&dir.join("5.json"), &lot(4, 0..1).to_json()).unwrap();
    assert_eq!(s.transfer_lots("a1").unwrap(), (vec![lot(8, 0..1)], 3));
    let aside = s.account_dir("a1").join("transfers-aside");
    assert_eq!(s.files.read(&aside.join("7.json")).unwrap(), b"noise");
    assert_eq!(s.transfer_lots("a1").unwrap().1, 0, "said once");
    // A second one of that number keeps the first.
    s.files.write(&dir.join("7.json"), b"more noise").unwrap();
    assert_eq!(s.transfer_lots("a1").unwrap().1, 1);
    assert_eq!(s.files.read(&aside.join("7.json")).unwrap(), b"noise");
}

#[test]
fn a_lot_too_large_is_set_aside_unread() {
    let s = Store::memory();
    let mut bytes = lot(3, 0..1).to_json();
    bytes.resize(TRANSFER_LOT_MAX_BYTES + 1, b' ');
    s.files.write(&s.lot_path("a1", 3), &bytes).unwrap();
    assert_eq!(s.update_transfer_lot("a1", 3, |_| panic!("not read")).unwrap(), None);
    assert!(s.files.exists(&s.account_dir("a1").join("transfers-aside/3.json")));
}

#[test]
fn an_update_that_empties_a_lot_removes_it() {
    let s = Store::memory();
    s.add_transfer_lot(&lot(1, 0..2)).unwrap();
    assert_eq!(s.update_transfer_lot("a1", 1, |l| l.entries.pop().map(|e| e.key)).unwrap(), Some(Some(key(1))));
    assert_eq!(s.transfer_lot("a1", 1).unwrap(), Some(lot(1, 0..1)));
    s.update_transfer_lot("a1", 1, |l| l.entries.clear()).unwrap();
    assert!(!s.files.exists(&s.lot_path("a1", 1)));
    assert_eq!(s.update_transfer_lot("a1", 1, |_| ()).unwrap(), None);
}

#[test]
fn an_update_refused_by_check_writes_nothing() {
    let s = Store::memory();
    s.add_transfer_lot(&lot(1, 0..2)).unwrap();
    let r = s.update_transfer_lot("a1", 1, |l| {
        for e in &mut l.entries {
            e.state = TransferState::Kept { why: "x".repeat(501) };
        }
    });
    assert!(r.is_err());
    assert_eq!(s.transfer_lot("a1", 1).unwrap(), Some(lot(1, 0..2)));
}

#[test]
fn a_source_is_kept_by_its_content() {
    let s = Store::memory();
    s.add_transfer_lot(&lot(1, 0..3)).unwrap();
    assert!(s.stage_transfer("a1", 1, &key(0), b"same", Some("m@example.org".into())).unwrap());
    assert!(s.stage_transfer("a1", 1, &key(1), b"same", None).unwrap());
    assert!(!s.stage_transfer("a1", 1, &key(1), b"other", None).unwrap(), "no longer waiting");
    let names = sources(&s);
    assert_eq!(names.len(), 1);
    let l = s.transfer_lot("a1", 1).unwrap().unwrap();
    let sha = l.entries[0].sha256.clone().unwrap();
    assert_eq!(
        (l.entries[0].size, l.entries[0].message_id.as_deref(), &l.entries[0].state),
        (Some(4), Some("m@example.org"), &TransferState::Staged)
    );
    assert_eq!(s.staged_source("a1", 1, &sha).unwrap().as_deref(), Some(&b"same"[..]));
    // One of the two done: the other still needs it. Both: it goes.
    let filed = |k: u32| s.update_transfer_lot("a1", 1, |l| l.entry_mut(&key(k)).unwrap().state = TransferState::Filed { id: "9".into() }).unwrap();
    filed(0);
    assert_eq!(sources(&s), names);
    filed(1);
    assert!(sources(&s).is_empty());
    // Changed on the disk: not given, and gone.
    s.stage_transfer("a1", 1, &key(2), b"third", None).unwrap();
    let sha = s.transfer_lot("a1", 1).unwrap().unwrap().entries[2].sha256.clone().unwrap();
    s.files.write(&s.source_path("a1", 1, &sha).unwrap(), b"thirD").unwrap();
    assert_eq!(s.staged_source("a1", 1, &sha).unwrap(), None);
    assert!(sources(&s).is_empty());
}

#[test]
fn a_hostile_sha_names_no_file() {
    let s = Store::memory();
    for bad in ["../x", &"a".repeat(63), &"A".repeat(64), "", &format!("{}/../../x", "a".repeat(55))] {
        assert_eq!(s.source_path("a1", 1, bad), None, "{bad}");
        assert_eq!(s.staged_source("a1", 1, bad).unwrap(), None);
    }
}

#[test]
fn sources_no_lot_names_are_dropped() {
    let s = Store::memory();
    s.add_transfer_lot(&lot(1, 0..1)).unwrap();
    s.stage_transfer("a1", 1, &key(0), b"needed", None).unwrap();
    s.files.write(&s.source_path("a1", 1, &"a".repeat(64)).unwrap(), b"left").unwrap();
    s.files.write(&s.source_path("a1", 2, &sha256(b"needed")).unwrap(), b"needed").unwrap();
    assert_eq!(s.drop_unused_sources("a1").unwrap(), 2);
    assert_eq!(sources(&s).len(), 1);
}

fn sha256(raw: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(raw).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_full_disk_leaves_the_lot_as_it_was() {
    let s = Store::failing();
    s.add_transfer_lot(&lot(1, 0..2)).unwrap();
    s.fail(None, Some(".json"));
    assert!(s.update_transfer_lot("a1", 1, |l| l.entries.truncate(1)).is_err());
    assert!(s.stage_transfer("a1", 1, &key(0), b"raw", None).is_err());
    s.fail(None, None);
    assert_eq!(s.transfer_lot("a1", 1).unwrap(), Some(lot(1, 0..2)));
}

#[cfg(unix)]
#[test]
fn carnet_and_sources_are_for_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, s) = on_disk("private");
    s.add_transfer_lot(&lot(1, 0..1)).unwrap();
    s.stage_transfer("a1", 1, &key(0), b"raw", None).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let at = s.transfers_dir("a1");
    assert_eq!((mode(&at), mode(&at.join("src"))), (0o700, 0o700));
    assert_eq!((mode(&at.join("1.json")), mode(&s.source_path("a1", 1, &sha256(b"raw")).unwrap())), (0o600, 0o600));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn replace_op_changes_one_op_in_place() {
    let s = Store::memory();
    let copy = |ahead| Op::Copy { keys: vec![key(1)], to: "Work".into(), ahead };
    let other = Op::Expunge { keys: vec![key(2)], tidy: false };
    for op in [copy(None), other.clone(), copy(None)] {
        s.add_op("a1", op).unwrap();
    }
    let now = copy(Some(quatrelle_model::CopyAhead { uid_next: Some(5), ..Default::default() }));
    assert!(s.replace_op("a1", &copy(None), &now).unwrap());
    assert_eq!(s.load_ops("a1").unwrap(), [now, other.clone(), copy(None)]);
    assert!(!s.replace_op("a1", &Op::CreateFolder { path: "x".into() }, &other).unwrap());
}

/// A data file from elsewhere must not start a transfer here: its mail would go to an account
/// nobody chose, and be deleted after.
#[test]
fn a_data_file_brings_no_transfer() {
    let (dir, _) = on_disk("import");
    let s = Store::open_packed(dir.join("cache"), dir.join("files")).unwrap();
    s.save_folders("a1", &[Folder { account: "a1".into(), path: "INBOX".into(), ..Default::default() }]).unwrap();
    s.add_transfer_lot(&lot(1, 0..1)).unwrap();
    let file = s.data_file("a1").unwrap();
    drop(s);
    let s = Store::open_packed(dir.join("cache2"), dir.join("files2")).unwrap();
    s.import_data_file("a1", &file).unwrap();
    assert_eq!(s.load_folders("a1").unwrap().len(), 1, "the file was read");
    assert_eq!(s.transfer_lots("a1").unwrap(), (vec![], 0));
    let _ = fs::remove_dir_all(&dir);
}
