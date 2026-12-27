// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How a file is kept: in pieces, compressed when that helps.

use super::*;

/// Thousands of messages deleted for good take a transaction for hundreds of them, never some for
/// each: whoever closed Quatrelle after emptying Deleted Items waited for them all (47 s for 4,190).
#[test]
fn many_messages_go_in_a_few_transactions() {
    let t = temp("many-gone");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "Trash".into(), validity: 1, uid };
    let big = noise(300_000, 1);
    let bodies: Vec<(MessageKey, Vec<u8>)> =
        (1..=2_500u32).map(|n| (key(n), if n % 500 == 0 { big.clone() } else { format!("Subject: {n}\r\n\r\nx").into_bytes() })).collect();
    s.write_bodies(&bodies).unwrap();
    s.save_files_text(&key(7), &crate::KeptFiles::default()).unwrap();
    let list = |uids: std::ops::RangeInclusive<u32>| uids.map(|n| Summary { key: key(n), ..Default::default() }).collect::<Vec<_>>();
    s.save_folder("a1", "Trash", &crate::FolderState { validity: 1, messages: list(1..=2_500), ..Default::default() }).unwrap();
    let writes = || {
        let crate::files::Files::Packed(x) = &s.files.main else { panic!("in data files") };
        x.writes.count()
    };
    let before = writes();
    s.apply_op("a1", &quatrelle_model::Op::Expunge { keys: (1..=2_499).map(key).collect(), tidy: false }).unwrap();
    let took = writes() - before;
    assert!(took <= 8, "{took} transactions for 2,499 messages");
    assert_eq!(s.load_folder("a1", "Trash").unwrap().messages.len(), 1);
    assert!((1..=2_499).all(|n| !s.has_body(&key(n))), "their sources are gone");
    let crate::files::Files::Packed(x) = &s.files.main else { panic!("in data files") };
    let mut whose = x.pieces_of("a1");
    whose.dedup();
    assert_eq!(whose.len(), 1, "and the pieces of the big ones, but for the one kept: {whose:?}");
    assert_eq!(s.read_body(&key(2_500)).unwrap(), big, "the one kept keeps its source, pieces and all");
    assert!(s.load_files_text(&key(7)).is_none(), "what its files said too");
    // Nothing there: nothing written.
    let before = writes();
    s.remove_bodies(&(1..=2_499).map(key).collect::<Vec<_>>());
    assert_eq!(writes(), before);
}

/// Big files go in pieces that fill their pages (a whole value took the next power of two
/// of pages: imported mail came to more than twice its size), and come back whole, through
/// renames, removals, overwrites and copies into another data file.
#[test]
fn big_files_are_kept_in_pieces_and_come_back_whole() {
    let t = temp("pieces");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    // Bytes that don't compress, so they're kept in pieces as they are.
    let big = noise(1_234_567, 1);
    let edge = noise(super::super::WHOLE_MAX + 1, 2);
    let small = b"Subject: small

x"
    .to_vec();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
    s.write_bodies(&[(key(1), big.clone()), (key(2), edge.clone()), (key(3), small.clone())]).unwrap();
    assert_eq!(s.read_body(&key(1)).unwrap(), big);
    assert_eq!(s.read_body(&key(2)).unwrap(), edge);
    assert_eq!(s.read_body(&key(3)).unwrap(), small);
    assert!(s.has_body(&key(1)));
    let dir = s.body_path(&key(1)).parent().unwrap().to_path_buf();
    // Sizes are what the files take (compressed: this test's bytes repeat), not the notes'.
    let kept = s.files.size(&dir);
    assert!(kept > 1_000 && kept <= (big.len() + edge.len() + super::super::pack(&small).len()) as u64, "{kept}");
    // Overwritten smaller: no pieces left behind; and bigger again.
    s.write_body(&key(1), &small).unwrap();
    assert_eq!(s.read_body(&key(1)).unwrap(), small);
    s.write_body(&key(1), &big).unwrap();
    assert_eq!(s.read_body(&key(1)).unwrap(), big);
    // A folder renamed takes its pieces.
    s.save_folders("a1", &[quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() }]).unwrap();
    s.apply_op("a1", &quatrelle_model::Op::RenameFolder { from: "INBOX".into(), to: "Kept".into() }).unwrap();
    let kept = |uid: u32| MessageKey { folder: "Kept".into(), ..key(uid) };
    assert_eq!(s.read_body(&kept(1)).unwrap(), big);
    assert!(s.read_body(&key(1)).is_none());
    // Removed: gone, pieces and all.
    s.remove_body(&kept(2));
    assert!(s.read_body(&kept(2)).is_none() && !s.has_body(&kept(2)));
    // Copied into another account's data file: whole.
    let file = s.data_file("a1").unwrap();
    drop(s);
    let other = Store::open_packed(t.join("app2"), t.join("Files2")).unwrap();
    other.save_accounts(&[account("b1", "ana@example.org")]).unwrap();
    other.import_data_file("b1", &file).unwrap();
    assert_eq!(other.read_body(&MessageKey { account: "b1".into(), ..kept(1) }).unwrap(), big);
    // The pieces fill their pages: many messages of awkward sizes leave little unused (a whole
    // value each left 40% of the file unused).
    let t2 = temp("pieces-waste");
    let s = Store::open_packed(t2.join("app"), t2.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let bodies: Vec<(MessageKey, Vec<u8>)> =
        (0..120u32).map(|i| (key(i), noise(70_000 + (i as usize * 2_731) % 200_000, u64::from(i) + 9))).collect();
    let stored: usize = bodies.iter().map(|(_, b)| b.len()).sum();
    s.write_bodies(&bodies).unwrap();
    let file2 = s.data_file("a1").unwrap();
    drop(s);
    let pages = |path: &std::path::Path| {
        let db = redb::Database::open(path).unwrap();
        let st = db.begin_write().unwrap().stats().unwrap();
        st.allocated_pages() * st.page_size() as u64
    };
    let pieced = pages(&file2);
    // The same bodies as whole values, for comparison.
    let whole_file = t2.join("whole.redb");
    {
        let db = redb::Database::create(&whole_file).unwrap();
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx.open_table(super::super::FILES).unwrap();
            for (k, b) in &bodies {
                table.insert(format!("m{}", k.uid).as_str(), b.as_slice()).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let whole = pages(&whole_file);
    assert!(pieced < stored as u64 * 112 / 100, "pieces took {pieced} for {stored}");
    assert!(pieced * 100 < whole * 85, "pieces {pieced}, whole values {whole}");
    let _ = std::fs::remove_dir_all(t2);
    let sizes = super::super::piece_sizes(big.len());
    assert_eq!(sizes.iter().sum::<usize>(), big.len());
    assert!(sizes.iter().all(|n| *n <= 16 * super::super::PAGE - super::super::PAGE_SLACK));
    assert!(super::super::piece_sizes(0).is_empty() && super::super::piece_sizes(1) == [1]);
    let _ = std::fs::remove_dir_all(t);
}

/// A file in pieces is read back as written whether it's kept compressed (uncompressed as its
/// pieces are read) or not, and every byte of a compressed one comes from its pieces in order;
/// one with a piece gone, at its start, in its middle or at its end, is told as damaged (taken
/// as missing), never handed back short.
#[test]
fn a_file_in_pieces_reads_back_compressed_or_not() {
    let t = temp("pieces-read");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
    // An attachment's base64 (kept compressed, in about 40 pieces) and noise (kept as it is).
    let attached: Vec<u8> = b"Subject: sheet\r\n\r\n".iter().copied().chain(base64(&noise(2_000_000, 5))).collect();
    let raw = noise(1_500_000, 6);
    assert!(super::super::pack(&attached).starts_with(super::super::DEFLATED) && super::super::pack(&attached).len() > 16 * super::super::PAGE * 4);
    let crate::Files::Packed(packs) = &s.files.main else { panic!("packed") };
    let pieces_of = |uid: u32| -> (String, usize) {
        let inside = s.body_path(&key(uid)).strip_prefix(t.join("app").join("a1")).unwrap().to_str().unwrap().replace('\\', "/");
        let db = packs.db("a1", false).unwrap().unwrap();
        let tx = redb::ReadableDatabase::begin_read(&*db).unwrap();
        let n = tx.open_table(super::super::PIECES).unwrap().range((inside.as_str(), 0)..=(inside.as_str(), u32::MAX)).unwrap().count();
        (inside, n)
    };
    for (uid, bytes) in [(1, &attached), (2, &raw)] {
        s.write_body(&key(uid), bytes).unwrap();
        assert_eq!(s.read_body(&key(uid)).as_ref(), Some(bytes));
        let (_, n) = pieces_of(uid);
        assert!(n > 3, "{n} pieces");
        // A piece gone: the first, one in the middle, the last.
        for (i, gone) in [0, n / 2, n - 1].into_iter().enumerate() {
            let uid2 = uid * 10 + i as u32;
            s.write_body(&key(uid2), bytes).unwrap();
            let (inside, _) = pieces_of(uid2);
            let db = packs.db("a1", false).unwrap().unwrap();
            let tx = db.begin_write().unwrap();
            tx.open_table(super::super::PIECES).unwrap().remove((inside.as_str(), gone as u32)).unwrap();
            tx.commit().unwrap();
            assert_eq!(s.load_body(&key(uid2)).unwrap(), None, "uid {uid}: piece {gone} of {n} gone");
            let e = packs.read(&s.body_path(&key(uid2))).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "uid {uid}: piece {gone} of {n} gone: {e}");
        }
    }
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Text (mail, folder lists) is kept compressed and reads back as written; what doesn't
/// compress is kept as it is; files from before compression still read; and a crafted
/// compressed value that would come to more than the cap is refused, not inflated.
#[test]
fn text_is_kept_compressed() {
    let t = temp("deflate");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
    let text: Vec<u8> = "Subject: report

"
    .bytes()
    .chain("The figures for October are in the attached sheet. ".repeat(4000).bytes())
    .collect();
    s.write_body(&key(1), &text).unwrap();
    assert_eq!(s.read_body(&key(1)).unwrap(), text);
    let dir = s.body_path(&key(1)).parent().unwrap().to_path_buf();
    assert!(s.files.size(&dir) * 20 < text.len() as u64, "kept in {} bytes", s.files.size(&dir));
    let random = noise(5000, 3);
    assert_eq!(super::super::pack(&random).as_ref(), random.as_slice(), "not compressed when it doesn't help");
    assert!(super::super::pack(b"short").starts_with(super::super::DEFLATED), "a small file isn't kept as it came");
    assert_eq!(super::super::unpack(super::super::pack(b"short").into_owned()).unwrap(), b"short");
    assert_eq!(super::super::unpack(b"plain old bytes".to_vec()).unwrap(), b"plain old bytes", "from before compression");
    // A crafted value: a deflate stream of more than the cap.
    let bomb = {
        use std::io::Write;
        let mut z = flate2::write::DeflateEncoder::new(super::super::DEFLATED.to_vec(), flate2::Compression::best());
        let zeros = vec![0u8; 1 << 20];
        for _ in 0..(super::super::INFLATE_MAX >> 20) + 2 {
            z.write_all(&zeros).unwrap();
        }
        z.finish().unwrap()
    };
    assert!(super::super::unpack(bomb).is_err());
    let _ = std::fs::remove_dir_all(t);
}

/// An attachment's base64 is kept compressed, at most 0.80 of its size: base64 carries six bits
/// in eight, so even random bytes shrink by about a quarter. (The fast level of flate2's zlib-rs
/// backend, which the app's build turned on, kept it at 0.995, so it was stored raw.)
#[test]
fn base64_attachments_are_kept_compressed() {
    let text = base64(&noise(1 << 20, 7));
    let kept = super::super::pack(&text);
    assert!(kept.starts_with(super::super::DEFLATED), "stored raw");
    assert!(kept.len() * 100 <= text.len() * 80, "kept {} of {} bytes", kept.len(), text.len());
    assert_eq!(super::super::unpack(kept.into_owned()).unwrap(), text);
}

/// `pack` keeps exactly what compressing the whole file and then applying the tenth rule would
/// have kept, right up to the line, from text that compresses well to noise that doesn't.
#[test]
fn packing_keeps_what_the_tenth_rule_would() {
    let (mut raw, mut deflated) = (0, 0);
    for noisy in (0..=100).step_by(2) {
        let len = 40_000;
        let noisy_len = len * noisy / 100;
        let mut bytes = noise(noisy_len, noisy as u64 + 1);
        bytes.extend("The figures for October are in the attached sheet. ".bytes().cycle().take(len - noisy_len));
        let stream = miniz_oxide::deflate::compress_to_vec(&bytes, 1);
        let expected = if super::super::DEFLATED.len() + stream.len() >= len - len / 10 {
            raw += 1;
            bytes.clone()
        } else {
            deflated += 1;
            [super::super::DEFLATED, &stream].concat()
        };
        assert_eq!(super::super::pack(&bytes).as_ref(), expected.as_slice(), "{noisy}% noise");
    }
    assert!(raw > 0 && deflated > 0, "both sides of the line: {raw} raw, {deflated} compressed");
}

/// A packed attachment holds no more memory than eight tenths of its source, and a file that
/// comes to between eight and nine tenths is still kept compressed, in no more than nine.
#[test]
fn packing_reserves_what_an_attachment_comes_to() {
    let text = base64(&noise(1 << 20, 11));
    let kept = super::super::pack(&text).into_owned();
    assert!(kept.starts_with(super::super::DEFLATED), "stored raw");
    assert!(kept.capacity() * 10 <= text.len() * 8, "{} held for {} bytes", kept.capacity(), text.len());
    let mut grown = 0;
    for noisy in (0..=100).step_by(2) {
        let len = 40_000;
        let mut bytes = noise(len * noisy / 100, noisy as u64 + 1);
        bytes.extend("The figures for October are in the attached sheet. ".bytes().cycle().take(len - bytes.len()));
        let kept = super::super::pack(&bytes).into_owned();
        if kept.starts_with(super::super::DEFLATED) && kept.len() * 10 > len * 8 {
            grown += 1;
            assert!(kept.capacity() * 10 <= len * 9, "{} held for {len} bytes", kept.capacity());
            assert_eq!(super::super::unpack(kept).unwrap(), bytes, "{noisy}% noise");
        }
    }
    assert!(grown > 0, "no file came to between eight and nine tenths");
}

/// A file read within a cap (`account_file_within`: the Teams copy's records, its search index) is
/// refused as it is read, never held past its cap and a byte: a crafted copy's record of 65 MiB of
/// zeros, kept compressed in a few KiB, isn't inflated whole to be found too big after. Within its
/// cap it reads whole; and so does a file that isn't compressed, refused before its pieces are read.
#[test]
fn a_record_past_its_cap_is_not_inflated() {
    let t = temp("within");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    let cap = 64 << 20;
    s.write_account_files("Teams", &[("chats/1f0c.json".into(), vec![0u8; 65 << 20])]).unwrap();
    super::super::MOST_READ.with(|m| m.set(0));
    let e = s.account_file_within("Teams", "chats/1f0c.json", cap).unwrap_err();
    assert!(e.too_large(), "{e}");
    let most = super::super::MOST_READ.with(std::cell::Cell::get);
    assert!(most <= cap + 1, "{most} bytes inflated for a cap of {cap}");
    let whole = s.account_file_within("Teams", "chats/1f0c.json", 65 << 20).unwrap();
    assert_eq!(whole.map(|b| b.len()), Some(65 << 20));
    // Bytes that don't compress, kept as they are in pieces.
    let raw = noise(300_000, 5);
    s.write_account_files("Teams", &[("msgs/1f0c/1.json".into(), raw.clone())]).unwrap();
    assert!(s.account_file_within("Teams", "msgs/1f0c/1.json", 299_999).unwrap_err().too_large());
    assert_eq!(s.account_file_within("Teams", "msgs/1f0c/1.json", 300_000).unwrap(), Some(raw));
    assert_eq!(s.account_file_within("Teams", "msgs/1f0c/none.json", 10).unwrap(), None);
    // A small one, kept whole, and a store in memory, the same.
    s.write_account_files("Teams", &[("listed".into(), b"true".to_vec())]).unwrap();
    assert!(s.account_file_within("Teams", "listed", 3).unwrap_err().too_large());
    assert_eq!(s.account_file_within("Teams", "listed", 4).unwrap().as_deref(), Some(&b"true"[..]));
    let m = Store::memory();
    m.write_account_files("Teams", &[("listed".into(), b"true".to_vec())]).unwrap();
    assert!(m.account_file_within("Teams", "listed", 3).unwrap_err().too_large());
    assert_eq!(m.account_file_within("Teams", "listed", 4).unwrap().as_deref(), Some(&b"true"[..]));
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Review 1.5, tour 1 (new 2): a value kept whole past a read's cap (a crafted data file: Quatrelle
/// keeps a big file in pieces) is refused before it is copied out of the data file, never held.
/// Without a cap, it reads as it is.
#[test]
fn a_whole_value_past_its_cap_is_refused_before_it_is_copied() {
    let t = temp("whole");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.write_account_files("Teams", &[("listed".into(), b"true".to_vec())]).unwrap();
    let raw = noise(200_000, 9);
    let crate::files::Files::Packed(x) = &s.files.main else { panic!("not a store of data files") };
    x.change("Teams", |t| t.files.insert("chats/big.json", raw.as_slice()).map(drop).map_err(super::super::other)).unwrap();
    super::super::MOST_READ.with(|m| m.set(0));
    assert!(s.account_file_within("Teams", "chats/big.json", 1_000).unwrap_err().too_large());
    let most = super::super::MOST_READ.with(std::cell::Cell::get);
    assert!(most <= 1_001, "{most} bytes copied for a cap of 1000");
    assert_eq!(s.account_file("Teams", "chats/big.json").unwrap(), Some(raw));
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Review 1.5, tour 1 (new 1): a cap is only for the reads that ask for one (the Teams copy's).
/// Without one, a file past any cap reads whole as it always did, kept as it is in pieces or
/// compressed, whole or not: the mail's sources, which may come to more than a gigabyte.
#[test]
fn a_read_without_a_cap_reads_past_any_cap() {
    let t = temp("uncapped");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    let text: Vec<u8> = "The figures for October are in the attached sheet. ".bytes().cycle().take(300_000).collect();
    let files = [("msgs/raw.bin", noise(300_000, 4)), ("msgs/text.txt", text), ("msgs/small.txt", b"Subject: hi".to_vec())];
    for (rel, bytes) in &files {
        s.write_account_files("a1", &[(rel.to_string(), bytes.clone())]).unwrap();
        let cap = bytes.len() - 1;
        assert!(s.account_file_within("a1", rel, cap).unwrap_err().too_large(), "{rel}");
        assert_eq!(s.account_file("a1", rel).unwrap().as_ref(), Some(bytes), "{rel}");
    }
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Messages (hostile: a server sends what it likes) that start with the data file's own markers,
/// short and long, compressible or not, whole and big enough for pieces.
fn marked() -> Vec<Vec<u8>> {
    use super::super::{DEFLATED, PIECED};
    let big = super::super::WHOLE_MAX * 3;
    let note = |len: u64, rest: &[u8]| [PIECED, &len.to_le_bytes(), rest].concat();
    vec![
        DEFLATED.to_vec(),
        PIECED.to_vec(),
        [DEFLATED, b"hello"].concat(),
        [DEFLATED, &noise(5_000, 1)].concat(),
        [DEFLATED, "Subject: a\r\n\r\nwords words words ".repeat(200).as_bytes()].concat(),
        [DEFLATED, &noise(big, 2)].concat(),
        note(0, b"read as nothing at all"),
        note(5_000, b"read as a file whose pieces are gone"),
        note(7, &noise(5_000, 3)),
        [PIECED, &noise(big, 4)].concat(),
        [PIECED, "Subject: b\r\n\r\nwords words words ".repeat(20_000).as_bytes()].concat(),
        b"\0".to_vec(),
        b"\0Quatrelle:pie".to_vec(),
    ]
}

/// Every such message reads back as it came, written one at a time or in a batch; and the data
/// file still compacts, and they still read back.
#[test]
fn a_message_starting_with_the_data_files_markers_reads_back_as_it_came() {
    use std::sync::atomic::AtomicBool;
    let t = temp("kept-marked");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
    let sources = marked();
    for (i, src) in sources.iter().enumerate() {
        s.write_body(&key(i as u32 + 1), src).unwrap();
    }
    s.write_bodies(&sources.iter().enumerate().map(|(i, src)| (key(i as u32 + 101), src.clone())).collect::<Vec<_>>()).unwrap();
    let check = |s: &Store, when: &str| {
        for (i, src) in sources.iter().enumerate() {
            for uid in [i as u32 + 1, i as u32 + 101] {
                assert_eq!(s.load_body(&key(uid)).unwrap().as_ref(), Some(src), "{when}: source {i}, uid {uid}");
            }
        }
    };
    check(&s, "written");
    s.recompress_data_file("a1", &AtomicBool::new(false), &mut |_| {}).unwrap().unwrap();
    check(&s, "compressed again");
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// A message too short to be worth compressing isn't kept as its own bytes either: mail kept on
/// disk isn't there to be read as it came by any program that reads the file, a scanner taking
/// a script in one message for the whole data file's. It's kept as a deflate stream of fixed
/// codes, which every build reads back as it reads a compressed file.
#[test]
fn a_small_message_is_not_kept_as_its_own_bytes() {
    use redb::ReadableTable;
    use std::io::Read;
    let html = b"Subject: hi\r\nContent-Type: text/html\r\n\r\n<html><script>document.write('hi')</script></html>\r\n".to_vec();
    let seen = |kept: &[u8], what: &[u8]| kept.windows(what.len()).any(|w| w == what);
    let all: Vec<u8> = (0..=255u8).collect();
    for file in [html.clone(), all, Vec::new(), b"a".to_vec(), vec![b'x'; super::super::DEFLATE_MIN - 1]] {
        let kept = super::super::pack(&file).into_owned();
        assert!(kept.starts_with(super::super::DEFLATED), "{} bytes kept as they came", file.len());
        // As any build reads a compressed file: a raw deflate stream after the marker.
        let mut back = Vec::new();
        flate2::read::DeflateDecoder::new(kept.get(super::super::DEFLATED.len()..).unwrap()).read_to_end(&mut back).unwrap();
        assert_eq!(back, file);
        assert_eq!(super::super::unpack(kept).unwrap(), file);
    }
    let kept = super::super::pack(&html).into_owned();
    for what in [&b"<script"[..], b"document.write", b"Subject: hi"] {
        assert!(!seen(&kept, what), "{}", String::from_utf8_lossy(what));
    }
    // Written through the store too: nothing in the data file holds it as it came.
    let t = temp("kept-small");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    s.write_body(&key, &html).unwrap();
    assert_eq!(s.read_body(&key).unwrap(), html);
    let file = s.data_file("a1").unwrap();
    drop(s);
    {
        let db = redb::Database::open(file).unwrap();
        let tx = redb::ReadableDatabase::begin_read(&db).unwrap();
        let files = tx.open_table(super::super::FILES).unwrap();
        for entry in files.iter().unwrap() {
            let (k, v) = entry.unwrap();
            assert!(!seen(v.value(), b"<script"), "{} holds it as it came", k.value());
        }
    }
    let _ = std::fs::remove_dir_all(t);
}

/// A data file copied into an account: its calendar and contacts go in the import's document, with what an import
/// cut short had left there, never over the account's own, which the session alone writes.
#[test]
fn a_data_files_contacts_go_in_the_imports_document() {
    use quatrelle_model::IMPORT_PIM_DOC;
    use quatrelle_model::pim::{LOCAL, PIM_DOC, Pim, StoredCard};
    let card = |uid: &str| {
        let card = quatrelle_model::vcard::Card { uid: uid.into(), ..Default::default() };
        Pim { cards: vec![StoredCard { book: LOCAL.into(), card, ..Default::default() }], ..Default::default() }
    };
    let t = temp("copied-contacts");
    let s = Store::open_packed(t.join("app"), t.join("Files")).unwrap();
    s.save_accounts(&[account("a1", "zoe@studio.example")]).unwrap();
    s.save_account_doc("a1", PIM_DOC, &card("in the file")).unwrap();
    s.save_account_doc("a1", IMPORT_PIM_DOC, &card("left by an import")).unwrap();
    let file = s.data_file("a1").unwrap();
    drop(s);
    let other = Store::open_packed(t.join("app2"), t.join("Files2")).unwrap();
    other.save_accounts(&[account("b1", "ana@example.org")]).unwrap();
    other.save_account_doc("b1", PIM_DOC, &card("added meanwhile")).unwrap();
    other.import_data_file("b1", &file).unwrap();
    let uids = |doc: &str| {
        let mut uids: Vec<String> = other.load_account_doc::<Pim>("b1", doc).unwrap().cards.into_iter().map(|c| c.card.uid).collect();
        uids.sort();
        uids
    };
    assert_eq!((uids(PIM_DOC), uids(IMPORT_PIM_DOC)), (vec!["added meanwhile".to_string()], vec!["in the file".into(), "left by an import".into()]));
    let _ = std::fs::remove_dir_all(&t);
}
