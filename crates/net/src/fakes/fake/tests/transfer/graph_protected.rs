// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Signed and encrypted mail brought to Microsoft 365, kept there as Exchange keeps it: read
//! back as any of its messages is, its signature verifies and it still decrypts. And what else
//! of a message goes with it: its conversation.

use super::deposit::{Rig, kept};
use super::*;
use crate::fakes::fake_graph::Written;
use quatrelle_mime::{pgp, smime};
use quatrelle_model::job::transfer::TRANSFER_GRAPH_PROTECTED;

fn rng() -> rand_core::UnwrapErr<getrandom::SysRng> {
    rand_core::UnwrapErr(getrandom::SysRng)
}

fn riley() -> quatrelle_smime::Identity {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata/riley-aes.p12");
    quatrelle_smime::read_p12(&std::fs::read(path).unwrap(), "secret").unwrap()
}

/// A message with a file of `len` bytes.
fn plain(id: &str, len: usize) -> Vec<u8> {
    let file = quatrelle_mime::OutAttachment { name: "terms.pdf".into(), mime: "application/pdf".into(), data: vec![7; len], ..Default::default() };
    let d = quatrelle_mime::Draft {
        to: vec![quatrelle_model::EmailAddress::new("Ana", "ana@studio.example")],
        subject: id.into(),
        body: "Approved: été, with a file.".into(),
        attachments: vec![file],
        ..Default::default()
    };
    quatrelle_mime::build(&d, &quatrelle_model::EmailAddress::new("Riley", "riley@studio.example"), 1_790_000_000, &format!("{id}@studio.example"))
        .unwrap()
}

fn signed(id: &str, len: usize) -> Vec<u8> {
    let me = riley();
    let mut sign = |e: &[u8]| quatrelle_smime::sign(e, &me, 1_790_000_000, &mut rng()).map_err(|e| format!("{e:?}"));
    smime::protect(&plain(id, len), Some(&mut sign), None, false, false, "=_sig").unwrap()
}

fn encrypted(id: &str) -> Vec<u8> {
    let to = [riley().certificate().to_vec()];
    let mut encrypt = |e: &[u8]| quatrelle_smime::encrypt(e, &to, quatrelle_smime::Cipher::Aes256Cbc, &mut rng()).map_err(|e| format!("{e:?}"));
    smime::protect(&plain(id, 10), None, Some(&mut encrypt), false, false, "=_e").unwrap()
}

/// The messages in Work, as the account's reading of them gives it: listed by its sync, fetched
/// by its thread.
fn read_back(r: &mut Rig, how_many: usize) -> Vec<Vec<u8>> {
    eventually("listed", || r.store.load_folder("a2", "Work").is_ok_and(|f| f.messages.len() == how_many));
    let mut out = Vec::new();
    for key in keys(&r.store, "a2", "Work") {
        r.pool.submit(Job::FetchBody { key: key.clone() });
        let seen = until(&r.pool, "the message", |e| matches!(e, Event::Body { key: k, .. } if *k == key));
        let Some(Event::Body { raw, .. }) = seen.last() else { panic!("{seen:?}") };
        out.push(raw.to_vec());
    }
    out
}

fn of<'a>(all: &'a [Vec<u8>], subject: &str) -> &'a [u8] {
    all.iter().find(|raw| quatrelle_mime::parse(raw).unwrap().subject == subject).unwrap()
}

fn nothing_left(r: &Rig) -> bool {
    r.to.held(&r.store, "Deleted Items").is_empty()
}

/// Signed, brought to Microsoft 365, read there: the signature is good, a large one's too;
/// encrypted, it decrypts; and an opaque signature is the same.
#[test]
fn a_signature_still_verifies_once_there() {
    // A made-up opaque signature: its bytes come back, whatever they hold.
    let mut cms = vec![0x30, 0x80, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02, 0xA0, 0x80];
    cms.extend([0x5A; 40]);
    let outer = smime::outer_headers(&mail("opaque", "opaque"));
    let raws = [signed("signed", 10), signed("large", 4_000_000), encrypted("sealed"), smime::pkcs7_message(&outer, &cms, "signed-data")];
    let mut r = Rig::new("smime", Peer::new(Kind::Graph, "a2"), &raws);
    r.file_all();
    assert!(r.all_filed(), "{:?}", r.states());
    assert!(nothing_left(&r));
    if let Server::Graph(s) = &r.to.server {
        let mut classes: Vec<String> = s.data.lock().unwrap().messages.iter().filter_map(|m| m.class.clone()).collect();
        classes.sort();
        assert_eq!(classes, ["IPM.Note.SMIME", "IPM.Note.SMIME", "IPM.Note.SMIME.MultipartSigned", "IPM.Note.SMIME.MultipartSigned"]);
    }
    let there = read_back(&mut r, 4);
    for (subject, sent) in [("signed", &raws[0]), ("large", &raws[1])] {
        let smime::Protection::Signed { content, signature } = smime::protection(of(&there, subject)) else { panic!("{subject}: not signed there") };
        assert!(quatrelle_smime::verify(&signature, Some(&content)).is_ok(), "{subject}: the signature isn't good");
        assert_eq!(smime::protection(sent), smime::Protection::Signed { content, signature }, "{subject}");
    }
    let smime::Protection::Encrypted(sealed) = smime::protection(of(&there, "sealed")) else { panic!("not encrypted there") };
    let (entity, _) = quatrelle_smime::decrypt(&sealed, &riley(), &mut rng()).unwrap();
    assert!(String::from_utf8_lossy(&entity).contains("terms.pdf"));
    assert_eq!(smime::protection(of(&there, "opaque")), smime::Protection::Opaque(cms));
    r.end();
}

/// Signed with OpenPGP: as any clear-signed message ([MS-OXOSMIME] names no protocol), the
/// signature good once there; a text signed or encrypted in itself is that text. One encrypted
/// as PGP/MIME has no place in Exchange's fields: it stays, and nothing of it is made.
#[test]
fn openpgp_signatures_go_and_pgp_mime_encryption_stays() {
    let me = quatrelle_pgp::generate("Riley", "riley@studio.example", crate::worker::now() - 60, &mut rng()).unwrap();
    let now = crate::worker::now();
    let mut sign = |e: &[u8]| quatrelle_pgp::sign(e, &me.secret, now, &mut rng()).map(String::into_bytes).map_err(|e| format!("{e:?}"));
    let signed = pgp::protect(&plain("signed", 10), Some(&mut sign), None, false, "=_pgp").unwrap();
    let inline = [
        b"From: zoe@studio.example\r\nTo: me@studio.example\r\nSubject: inline\r\nMessage-ID: <inline@studio.example>\r\n\r\n".as_slice(),
        b"-----BEGIN PGP MESSAGE-----\r\n\r\nhQEMA7zq\r\n=aBcD\r\n-----END PGP MESSAGE-----\r\n",
    ]
    .concat();
    let sealed = pgp::encrypted_message(
        &smime::outer_headers(&mail("sealed", "sealed")),
        b"-----BEGIN PGP MESSAGE-----\r\n\r\nhQEMA7zq\r\n=aBcD\r\n-----END PGP MESSAGE-----\r\n",
        "=_e",
    );
    let mut r = Rig::new("pgp", Peer::new(Kind::Graph, "a2"), &[signed.clone(), inline.clone(), sealed]);
    r.file_all();
    assert_eq!(r.states()[2], kept(TRANSFER_GRAPH_PROTECTED));
    assert!(nothing_left(&r));
    if let Server::Graph(s) = &r.to.server {
        assert_eq!(s.data.lock().unwrap().messages.len(), 2);
    }
    let there = read_back(&mut r, 2);
    let pgp::Protection::Signed { content, signature } = pgp::protection(of(&there, "signed")) else { panic!("not signed there") };
    let check = quatrelle_pgp::verify(&content, &signature, &[&me.public]).unwrap();
    assert!(matches!(check, quatrelle_pgp::Check::Good { .. }), "{check:?}");
    let (pgp::Protection::Inline { body: a, .. }, pgp::Protection::Inline { body: b, .. }) =
        (pgp::protection(of(&there, "inline")), pgp::protection(&inline))
    else {
        panic!("not in its text")
    };
    let lines = |t: &[u8]| String::from_utf8_lossy(t).lines().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(lines(&a), lines(&b));
    r.end();
}

/// Mail whose header says it is signed or encrypted and that isn't read so (a part typed
/// otherwise, another protocol): made from its fields it would be no more than its files, so it
/// stays. A key it carries isn't that: such mail goes.
#[test]
fn what_says_it_is_protected_and_cant_be_kept_so_stays() {
    let other = |raw: &[u8], from: &str, to: &str| {
        let text = String::from_utf8(raw.to_vec()).unwrap();
        assert!(text.contains(from), "{text}");
        text.replacen(from, to, 1).into_bytes()
    };
    let armored = b"-----BEGIN PGP MESSAGE-----\r\n\r\nhQEMA7zq\r\n=aBcD\r\n-----END PGP MESSAGE-----\r\n";
    let sealed = pgp::encrypted_message(&smime::outer_headers(&mail("sealed", "sealed")), armored, "=_e");
    let keyed = [b"Autocrypt: addr=zoe@studio.example; keydata=bWFkZSB1cA==\r\n".as_slice(), &mail("autocrypt", "autocrypt")].concat();
    let with_key = b"From: zoe@studio.example\r\nTo: me@studio.example\r\nMessage-ID: <key@studio.example>\r\nSubject: key\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nMy key.\r\n--b\r\n\
        Content-Type: application/pgp-keys; name=\"key.asc\"\r\n\r\nmade up\r\n--b--\r\n";
    let raws = [
        other(&sealed, "Content-Type: application/octet-stream", "Content-Type: application/x-message"),
        other(&signed("typed", 10), "Content-Type: application/pkcs7-signature", "Content-Type: application/octet-stream"),
        other(&signed("protocol", 10), "protocol=\"application/pkcs7-signature\"", "protocol=\"application/x-seal\""),
        keyed,
        with_key.to_vec(),
    ];
    let mut r = Rig::new("says", Peer::new(Kind::Graph, "a2"), &raws);
    r.file_all();
    assert_eq!(r.states()[..3], [(); 3].map(|()| kept(TRANSFER_GRAPH_PROTECTED)));
    assert_eq!(subjects(&r.there()), ["autocrypt", "key"]);
    assert!(nothing_left(&r));
    r.end();
}

/// A server that writes a signed message as any other with a file: the signature wouldn't hold,
/// so the message stays where it is, and none is left in Microsoft 365.
#[test]
fn a_signature_that_wouldnt_hold_stays() {
    let mut r = Rig::new("unkept", Peer::new(Kind::Graph, "a2"), &[signed("signed", 10), encrypted("sealed"), mail("one", "one")]);
    if let Server::Graph(s) = &r.to.server {
        s.data.lock().unwrap().filing.plain_smime = true;
    }
    r.file_all();
    assert_eq!(r.states()[..2], [kept(TRANSFER_GRAPH_PROTECTED), kept(TRANSFER_GRAPH_PROTECTED)]);
    assert_eq!(subjects(&r.there()), ["one"]);
    assert!(nothing_left(&r));
    r.end();
}

/// The source a server gives of a signed message is its own writing: its header folded otherwise,
/// completed, or its lines ended otherwise, the signature holds and the message goes. What is
/// signed written otherwise, by as little, it doesn't, and the message stays.
#[test]
fn a_signed_message_written_otherwise_goes_while_its_signature_holds() {
    for written in [Written::Folded, Written::Completed, Written::LineFeeds, Written::FoldedWithin] {
        let raws = [signed("signed", 10), signed("large", 4_000_000)];
        let mut r = Rig::new(&format!("{written:?}"), Peer::new(Kind::Graph, "a2"), &raws);
        if let Server::Graph(s) = &r.to.server {
            s.data.lock().unwrap().filing.written = written;
        }
        r.file_all();
        assert!(nothing_left(&r), "{written:?}");
        if written == Written::FoldedWithin {
            assert_eq!(r.states(), [(); 2].map(|()| kept(TRANSFER_GRAPH_PROTECTED)));
            assert!(r.there().is_empty());
            r.end();
            continue;
        }
        assert!(r.all_filed(), "{written:?}: {:?}", r.states());
        let there = read_back(&mut r, 2);
        for (subject, sent) in [("signed", &raws[0]), ("large", &raws[1])] {
            assert!(of(&there, subject) != sent.as_slice(), "{written:?}: written as it was sent");
            let smime::Protection::Signed { content, signature } = smime::protection(of(&there, subject)) else {
                panic!("{written:?}, {subject}: not signed there")
            };
            assert!(quatrelle_smime::verify(&signature, Some(&content)).is_ok(), "{written:?}, {subject}: the signature isn't good");
        }
        r.end();
    }
}

/// What it answers and its conversation go with a message, as Exchange keeps them; a server that
/// refuses them has the message all the same.
#[test]
fn a_message_keeps_its_conversation() {
    let mut index = vec![1u8; 22];
    index.extend([2; 5]);
    let raw = |thread_index: &str| {
        format!(
            "In-Reply-To: <two@studio.example>\r\nReferences: <one@studio.example>\r\n <two@studio.example>\r\nThread-Index: {thread_index}\r\n{}",
            String::from_utf8(mail("three", "three")).unwrap()
        )
        .into_bytes()
    };
    let good = crate::imap::base64(&index);
    for (refused, thread_index, given) in [(false, good.as_str(), true), (false, "!! not one !!", false), (true, good.as_str(), false)] {
        let mut r = Rig::new("thread", Peer::new(Kind::Graph, "a2"), &[raw(thread_index)]);
        if let Server::Graph(s) = &r.to.server {
            s.data.lock().unwrap().filing.thread_refused = refused;
        }
        r.file_all();
        assert!(r.all_filed(), "{:?}", r.states());
        let there = String::from_utf8(r.there().remove(0).raw).unwrap();
        let p = quatrelle_mime::parse(there.as_bytes()).unwrap();
        if refused {
            assert!(p.in_reply_to.is_empty() && p.references.is_empty(), "{there}");
        } else {
            assert_eq!(p.in_reply_to, "two@studio.example");
            assert_eq!(p.references, ["one@studio.example", "two@studio.example"]);
        }
        assert_eq!(there.contains(&format!("Thread-Index: {good}\r\n")), given, "{there}");
        r.end();
    }
}
