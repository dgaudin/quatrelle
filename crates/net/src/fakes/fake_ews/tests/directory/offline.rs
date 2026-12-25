// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests over the fake EWS server: a copy of the address book taken to this computer, not taken
//! again while the server's is the same, read back without the server, and gone with the account.

use quatrelle_model::addr::directory::{Colleague, DirectoryAsk, DirectoryNo, DirectorySaid};

use super::browsing::{running, say};
use super::*;
use crate::exchange::oab::tests::{details, packed};

fn offered(seq: u32, people: u32) -> Vec<(String, Vec<u8>)> {
    let people: Vec<Colleague> = (0..people)
        .map(|i| Colleague {
            name: format!("Person {i:05}"),
            address: format!("p{i}@contoso.example"),
            title: "Engineer".into(),
            ..Default::default()
        })
        .collect();
    let file = packed(&details(&people), 0x4_0000);
    let list = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><OAB><OAL id=\"x\" dn=\"/\" name=\"\\Default Offline Address Book\">\
         <Full seq=\"{seq}\" ver=\"32\" size=\"{}\" uncompressedsize=\"1000\" SHA=\"00\">book-{seq}.lzx</Full></OAL></OAB>",
        file.len()
    );
    vec![("oab.xml".into(), list.into_bytes()), (format!("book-{seq}.lzx"), file)]
}

#[test]
fn a_copy_of_the_address_book_is_taken_once_and_read_offline() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.offline_book = offered(6, 20_000);
    let server = serve(d);
    let (mut pool, dir) = running(&server, "oab");
    assert_eq!(say(&mut pool, DirectoryAsk::Open), Ok(DirectorySaid::NoBook));
    let Ok(DirectorySaid::Book { book, fresh: true }) = say(&mut pool, DirectoryAsk::Copy { known: None }) else { panic!("no copy") };
    assert_eq!((book.len(), book.seq(), book.find("person 19999", 5).0.len()), (20_000, 6, 1));
    assert_eq!(server.data.lock().unwrap().offline_asked, ["oab.xml", "book-6.lzx"], "at the account's own server, though it names another");
    assert_eq!(say(&mut pool, DirectoryAsk::Copy { known: Some(6) }), Ok(DirectorySaid::SameBook));
    assert_eq!(server.data.lock().unwrap().offline_asked.len(), 3, "the list alone");
    // Its file is the person's alone.
    let file = find(&dir).expect("the copy's file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // The server gone, it's still there.
    drop(server);
    assert!(matches!(say(&mut pool, DirectoryAsk::Open), Ok(DirectorySaid::Book { book: again, fresh: false }) if again == book));
    // The account removed, it isn't.
    Store::open(&dir).unwrap().remove_account("a1").unwrap();
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn find(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find_map(|p| if p.is_dir() { find(&p) } else { p.ends_with("directory.json").then_some(p) })
}

/// A server that offers none says so; a file that lies about itself isn't kept.
#[test]
fn a_copy_that_is_not_whole_is_not_kept() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let (mut pool, dir) = running(&server, "oab-none");
    assert_eq!(say(&mut pool, DirectoryAsk::Copy { known: None }), Err(DirectoryNo::NoCopy));
    let _ = std::fs::remove_dir_all(&dir);

    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.offline_book = offered(6, 100);
    d.offline_book[1].1.pop();
    let server = serve(d);
    let (mut pool, dir) = running(&server, "oab-short");
    assert!(matches!(say(&mut pool, DirectoryAsk::Copy { known: None }), Err(DirectoryNo::Failed { .. })));
    assert_eq!(find(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);

    // A whole file, another than the one the list tells of.
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.offline_book = offered(6, 100);
    let size = d.offline_book[1].1.len();
    let list = String::from_utf8(d.offline_book[0].1.clone()).unwrap();
    d.offline_book[0].1 = list.replace(&format!(" size=\"{size}\""), &format!(" size=\"{}\"", size + 1)).into_bytes();
    let server = serve(d);
    let (mut pool, dir) = running(&server, "oab-other");
    assert!(matches!(say(&mut pool, DirectoryAsk::Copy { known: None }), Err(DirectoryNo::Failed { why }) if why.contains("another length")));
    let _ = std::fs::remove_dir_all(&dir);
}
