// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP's format: what Quatrelle writes read back by the fake server's own reader, and
//! the fake's answers read by Quatrelle (`fakes/fake_ews/route/mapi.rs`, written apart from the
//! same specifications); then each bound of what a hostile server says. The whole way, against
//! the fake server, is in `worker/tests/delayed/mapi.rs`.

use proptest::prelude::*;

use super::ids::{EntryId, LongTermId, server_id};
use super::rops::{Mailbox, Submitted};
use super::{Fail, bodies, discover, rops, wire};
use crate::fakes::fake_ews::mapi as fake;

const DN: &str = "/o=Contoso/ou=Exchange Administrative Group/cn=Recipients/cn=riley";

fn head(code: &str) -> Vec<(String, String)> {
    vec![("X-ResponseCode".into(), code.into())]
}

/// The four answers of a submission that goes well, as the fake writes them: what's in
/// `Execute`'s buffer.
fn good() -> [Vec<u8>; 4] {
    let mut folders = [[0u8; 8]; 13];
    for (n, f) in folders.iter_mut().enumerate() {
        *f = [1, 0, 0, 0, 0, 0, 0, n as u8];
    }
    let mut saved = vec![1];
    saved.extend([1, 0, 0, 0, 0, 0, 0, 40]);
    [
        fake::rops::answered(&[fake::rops::answer(0xFE, 0, 0, &fake::rops::logon_answer(&folders, fake::MAILBOX_GUID))], &[7]),
        fake::rops::answered(
            &[fake::rops::answer(0x44, 0, 0, &[1, 0, 0, 0, 0, 0, 0, 5]), fake::rops::answer(0x44, 0, 0, &[1, 0, 0, 0, 0, 0, 0, 40])],
            &[7],
        ),
        fake::rops::answered(&[fake::rops::answer(0x03, 1, 0, b"\x00\x01\x00\x00\x00\x00\x00\x00")], &[7, 8]),
        fake::rops::answered(
            &[fake::rops::answer(0x0A, 1, 0, &[0, 0]), fake::rops::answer(0x0C, 1, 0, &saved), fake::rops::answer(0x32, 1, 0, &[])],
            &[7, 8],
        ),
    ]
}

/// Each of the four answers, read as what it answers.
fn read(which: usize, held: &[u8]) -> Result<(), Fail> {
    match which {
        0 => rops::logged_on(held).map(drop),
        1 => rops::short_ids_read(held).map(drop),
        2 => rops::opened(held).map(drop),
        _ => match rops::submitted(held) {
            Submitted::Taken => Ok(()),
            Submitted::Refused(e) | Submitted::Unclear(e) => Err(e),
        },
    }
}

#[test]
fn the_four_answers_are_read() {
    let good = good();
    let m = rops::logged_on(&good[0]).unwrap();
    assert_eq!((m.handle, m.guid, m.outbox, m.sent), (7, fake::MAILBOX_GUID, [1, 0, 0, 0, 0, 0, 0, 5], [1, 0, 0, 0, 0, 0, 0, 6]));
    assert_eq!(rops::short_ids_read(&good[1]).unwrap(), ([1, 0, 0, 0, 0, 0, 0, 5], [1, 0, 0, 0, 0, 0, 0, 40]));
    assert_eq!(rops::opened(&good[2]).unwrap(), 8);
    assert!(matches!(rops::submitted(&good[3]), Submitted::Taken));
    // Cut anywhere, one byte more, another's: never taken for it.
    for (n, whole) in good.iter().enumerate() {
        for cut in 0..whole.len() {
            assert!(read(n, &whole[..cut]).is_err(), "answer {n} cut at {cut}");
        }
        for (m, other) in good.iter().enumerate().filter(|(m, _)| *m != n) {
            assert!(read(n, other).is_err(), "answer {m} read as {n}");
        }
        let mut more = whole.clone();
        more.extend([0; 4]);
        assert!(read(n, &more).is_err(), "answer {n}: a handle too many");
    }
}

/// `RopSubmitMessage`'s own word tells whether it went; anything that doesn't say so plainly is
/// left to the message on the server.
#[test]
fn only_the_servers_own_word_says_it_was_submitted() {
    let set = |v: u32, more: &[u8]| fake::rops::answer(0x0A, 1, v, more);
    let saved = |v: u32| fake::rops::answer(0x0C, 1, v, if v == 0 { &[1, 1, 0, 0, 0, 0, 0, 0, 40] } else { &[] });
    let sent = |v: u32| fake::rops::answer(0x32, 1, v, &[]);
    let read = |ops: &[Vec<u8>]| rops::submitted(&fake::rops::answered(ops, &[7, 8]));
    let problem = [1, 0, 0, 0, 0xFB, 0, 0x40, 0x67, 5, 0, 7, 0x80];
    assert!(matches!(read(&[set(0, &[0, 0]), saved(0), sent(0)]), Submitted::Taken));
    assert!(matches!(read(&[set(0, &[0, 0]), saved(0), sent(0x8004_0102)]), Submitted::Refused(Fail::Rop { rop: 0x32, value: 0x8004_0102 })));
    // Something before failed, and it says it was submitted all the same.
    assert!(matches!(read(&[set(0, &problem), saved(0), sent(0)]), Submitted::Unclear(Fail::Rop { rop: 0x0A, value: 0x8007_0005 })));
    assert!(matches!(read(&[set(0, &[0, 0]), saved(9), sent(0)]), Submitted::Unclear(Fail::Rop { rop: 0x0C, value: 9 })));
    assert!(matches!(read(&[set(5, &[]), saved(0), sent(0)]), Submitted::Unclear(Fail::Rop { rop: 0x0A, value: 5 })));
    // Both failed: the first says why.
    assert!(matches!(read(&[set(0, &[0, 0]), saved(9), sent(8)]), Submitted::Refused(Fail::Rop { rop: 0x0C, value: 9 })));
    // `RopBackoff`, `RopBufferTooSmall`, an answer missing, one too many.
    assert!(matches!(read(&[vec![0xF9, 0, 1, 0, 0, 0, 0, 0, 0]]), Submitted::Unclear(_)));
    assert!(matches!(read(&[set(0, &[0, 0]), saved(0), vec![0xFF, 0, 0]]), Submitted::Unclear(_)));
    assert!(matches!(read(&[set(0, &[0, 0]), saved(0)]), Submitted::Unclear(_)));
    assert!(matches!(read(&[set(0, &[0, 0]), saved(0), sent(0), sent(0)]), Submitted::Unclear(_)));
    // Property problems without end.
    assert!(matches!(read(&[set(0, &[17, 0]), saved(0), sent(0)]), Submitted::Unclear(Fail::Unreadable(_))));
}

/// `RopAbortSubmit`, asked as the fake server reads it; called off, or not waiting to be sent, the
/// message won't go; any other word, or none, says nothing of the kind.
#[test]
fn only_the_servers_own_word_says_it_was_called_off() {
    let mailbox = Mailbox { handle: 7, guid: fake::MAILBOX_GUID, outbox: [1; 8], sent: [2; 8] };
    let (ops, handles) = fake::rops::split(&rops::abort(&mailbox, [3; 8], [4; 8]).unwrap()).unwrap();
    assert_eq!((ops, handles), ([[0x34, 0, 0].as_slice(), &[3; 8], &[4; 8]].concat(), vec![7]));
    let read = |rop: u8, value: u32| rops::aborted(&fake::rops::answered(&[fake::rops::answer(rop, 0, value, &[])], &[7]));
    assert!(read(0x34, 0).is_ok() && read(0x34, 0x8004_0601).is_ok());
    for refused in [0x8004_0114, 0x8004_0102, 0x8004_010F] {
        assert!(matches!(read(0x34, refused), Err(Fail::Rop { rop: 0x34, value }) if value == refused));
    }
    assert!(read(0x32, 0).is_err());
    let good = fake::rops::answered(&[fake::rops::answer(0x34, 0, 0, &[])], &[7]);
    for cut in 0..good.len() {
        assert!(rops::aborted(&good[..cut]).is_err(), "cut at {cut}");
    }
    assert!(rops::aborted(&fake::rops::answered(&[fake::rops::answer(0x34, 0, 0, &[]), fake::rops::answer(0x34, 0, 0, &[])], &[7])).is_err());
}

#[test]
fn connects_answer_is_read_within_its_bounds() {
    assert!(bodies::connected(&fake::connect_answer(0)).is_ok());
    assert!(matches!(bodies::connected(&fake::connect_answer(0x3EB)), Err(Fail::Error(0x3EB))));
    assert!(matches!(bodies::connected(&[5, 0, 0, 0]), Err(Fail::Status(5))));
    let good = fake::connect_answer(0);
    for cut in 0..good.len() {
        assert!(bodies::connected(&good[..cut]).is_err(), "cut at {cut}");
    }
    // Names that never end.
    let mut endless = good[..20].to_vec();
    endless.resize(20 + 4096, b'a');
    assert!(bodies::connected(&endless).is_err());
    assert!(bodies::disconnected(&[0; 12]).is_ok() && bodies::disconnected(&[0; 11]).is_err());
}

#[test]
fn an_extended_buffer_is_one_plain_block() {
    let held = good()[3].clone();
    assert_eq!(bodies::executed(&fake::execute_answer(&held, false, false)).unwrap(), held);
    // Masked though asked not to: unmasked. Compressed: refused.
    assert_eq!(bodies::executed(&fake::execute_answer(&held, false, true)).unwrap(), held);
    assert!(matches!(bodies::executed(&fake::execute_answer(&held, true, false)), Err(Fail::Unreadable("a compressed buffer"))));
    // The first `RopBufferSize` byte, the version, `Last`, each of the two sizes.
    for at in [12, 16, 18, 20, 22] {
        let mut bad = fake::execute_answer(&held, false, false);
        bad[at] ^= 4;
        assert!(bodies::executed(&bad).is_err(), "byte {at}");
    }
    let mut long = fake::execute_answer(&held, false, false);
    long[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(bodies::executed(&long).is_err());
}

#[test]
fn the_progress_lines_are_read_within_their_bounds() {
    let ok = |body: &[u8]| wire::payload(200, &head("0"), body).map(<[u8]>::to_vec);
    assert_eq!(ok(&fake::framed(0, 0, b"abc")).unwrap(), b"abc");
    assert_eq!(ok(&fake::framed(wire::MAX_PENDING, 0, b"abc")).unwrap(), b"abc");
    assert!(ok(&fake::framed(wire::MAX_PENDING + 1, 0, b"abc")).is_err());
    assert!(matches!(ok(&fake::framed(1, 16, b"abc")), Err(Fail::Code(16))));
    assert!(ok(b"DONE\r\n\r\nabc").is_ok(), "no PROCESSING");
    for bad in [
        &b""[..],
        b"DONE",
        b"DONE\r\n",
        b"PENDING\r\nPROCESSING\r\nDONE\r\n\r\n",
        b"done\r\n\r\n",
        b"HELLO\r\nDONE\r\n\r\n",
        b"DONE\r\nno colon\r\n\r\n",
    ] {
        assert!(ok(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
    }
    let many = [b"DONE\r\n".to_vec(), b"X-A: 1\r\n".repeat(40), b"\r\nabc".to_vec()].concat();
    assert!(ok(&many).is_err());
    let long = [b"DONE\r\nX-A: ".to_vec(), vec![b'a'; 9 << 10], b"\r\n\r\nabc".to_vec()].concat();
    assert!(ok(&long).is_err());
    // Well formed, a byte too long.
    let frame = fake::framed(0, 0, b"").len();
    assert!(ok(&fake::framed(0, 0, &vec![b'a'; wire::MAX_BODY - frame])).is_ok());
    assert!(ok(&fake::framed(0, 0, &vec![b'a'; wire::MAX_BODY - frame + 1])).is_err());
    // The header fields' own code, and the status.
    let body = fake::framed(0, 0, b"abc");
    assert!(matches!(wire::payload(404, &head("0"), &body), Err(Fail::Http(404))));
    assert!(matches!(wire::payload(200, &head("10"), &body), Err(Fail::Code(10))));
    assert!(wire::payload(200, &[], &body).is_err() && wire::payload(200, &head("none"), &body).is_err());
}

#[test]
fn the_cookies_are_kept_within_their_bounds() {
    let set = |v: &str| ("Set-Cookie".to_string(), v.to_string());
    let mut jar = wire::Jar::default();
    assert!(jar.header().is_none());
    jar.take(&[set("sid=abc; path=/; HttpOnly"), set("sequence=1")]).unwrap();
    jar.take(&[set("sequence=2; Domain=elsewhere.example.org")]).unwrap();
    assert_eq!(jar.header().unwrap().as_str(), "sid=abc; sequence=2");
    assert!(!format!("{jar:?}").contains("abc"));
    jar.take(&[set("sid=; Max-Age=0")]).unwrap();
    assert_eq!(jar.header().unwrap().as_str(), "sequence=2");
    for bad in ["nothing", "=x", "a b=x", "a=x\u{1}y", "a=\u{e9}"] {
        assert!(wire::Jar::default().take(&[set(bad)]).is_err(), "{bad:?}");
    }
    let many: Vec<_> = (0..=wire::MAX_COOKIES).map(|n| set(&format!("c{n}=x"))).collect();
    assert!(wire::Jar::default().take(&many[1..]).is_ok() && wire::Jar::default().take(&many).is_err());
    assert!(wire::Jar::default().take(&[set(&format!("a={}", "x".repeat(4 << 10)))]).is_err());
    let big: Vec<_> = (0..3).map(|n| set(&format!("c{n}={}", "x".repeat(3000)))).collect();
    assert!(wire::Jar::default().take(&big).is_err());
}

/// Autodiscover's answer with one `mapiHttp` address.
fn said(kind: &str, version: &str, url: &str) -> String {
    format!(
        "<Autodiscover><Response><User><LegacyDN>{DN}</LegacyDN></User><Account><Protocol Type=\"{kind}\" Version=\"{version}\"><MailStore>\
         <ExternalUrl>{url}</ExternalUrl></MailStore></Protocol></Account></Response></Autodiscover>"
    )
}

/// Only the mailbox is kept of the address said: the requests go where EWS is.
#[test]
fn mapi_is_reached_where_ews_is_only() {
    let ews = "https://mail.example.com/EWS/Exchange.asmx";
    let id = "9c2f7c1e-5a0e-4a52-9d6b-0d8b1c0f7a11@example.com";
    let want = format!("https://mail.example.com/mapi/emsmdb/?MailboxId={id}");
    for host in ["mail.example.com", "elsewhere.example.org", "mail.example.com:8443", "u:p@elsewhere.example.org"] {
        let got = discover::endpoint(ews, &said("mapiHttp", "1", &format!("https://{host}/mapi/emsmdb/?MailboxId={id}")));
        if let Ok(end) = &got {
            assert_eq!((end.url.as_str(), end.dn.as_str()), (want.as_str(), DN), "{host}");
            assert!(!format!("{end:?}").contains("9c2f") && !format!("{end:?}").contains("riley"));
        }
        assert!(got.is_ok() || host.contains('@'), "{host}: {got:?}");
    }
    let end =
        discover::endpoint(ews, &said("mapiHttp", "1", &format!("https://mail.example.com/MAPI/emsmdb/?a=b&amp;mailboxid={id}&amp;c=d"))).unwrap();
    assert_eq!(end.url, want);
    for bad in [
        format!("http://mail.example.com/mapi/emsmdb/?MailboxId={id}"),
        format!("https://mail.example.com/mapi/nspi/?MailboxId={id}"),
        format!("https://mail.example.com/mapi/emsmdb/../x/?MailboxId={id}"),
        "https://mail.example.com/mapi/emsmdb/".into(),
        "https://mail.example.com/mapi/emsmdb/?MailboxId=".into(),
        "https://mail.example.com/mapi/emsmdb/?MailboxId=a%0D%0Ab".into(),
        "https://mail.example.com/mapi/emsmdb/?MailboxId=a b".into(),
        format!("https://mail.example.com/mapi/emsmdb/?MailboxId={}", "a".repeat(300)),
    ] {
        assert!(discover::endpoint(ews, &said("mapiHttp", "1", &bad)).is_err(), "{bad}");
    }
    let good = format!("https://mail.example.com/mapi/emsmdb/?MailboxId={id}");
    assert!(discover::endpoint(ews, &said("mapiHttp", "2", &good)).is_err() && discover::endpoint(ews, &said("EXCH", "1", &good)).is_err());
}

/// What a refusal says in the log holds nothing the server wrote.
#[test]
fn a_refusal_never_repeats_the_servers_words() {
    for e in [crate::NetError::Auth("secret".into()), crate::NetError::Protocol("secret".into()), crate::NetError::Later("secret".into())] {
        assert!(!Fail::Net(e).to_string().contains("secret"));
    }
}

/// A long-term id: a database, a counter, two bytes of nothing.
fn long_term() -> impl Strategy<Value = LongTermId> {
    (any::<[u8; 16]>(), any::<[u8; 6]>()).prop_map(|(db, count)| {
        let mut id = [0; 24];
        id[..16].copy_from_slice(&db);
        id[16..22].copy_from_slice(&count);
        id
    })
}

proptest! {
    /// What Quatrelle asks, read by the fake server's reader: the same operations and handles.
    #[test]
    fn what_is_asked_is_what_the_server_reads(handle in any::<u32>(), message in any::<u32>(), guid in any::<[u8; 16]>(), outbox in any::<[u8; 8]>(), sent in any::<[u8; 8]>(), mid in any::<[u8; 8]>(), folder in long_term(), item in long_term(), dn in "[ -~]{0,300}") {
        let mailbox = Mailbox { handle, guid, outbox, sent };
        let asked = |held: Option<Vec<u8>>| fake::rops::split(&fake::execute_request(&bodies::execute(&held.unwrap()).unwrap()).unwrap()).unwrap();
        let (ops, handles) = asked(rops::logon(&dn));
        prop_assert_eq!(&ops[14..], [dn.as_bytes(), &[0]].concat());
        prop_assert_eq!(usize::from(u16::from_le_bytes([ops[12], ops[13]])), dn.len() + 1);
        prop_assert_eq!(handles, [u32::MAX]);
        let (ops, handles) = asked(rops::short_ids(&mailbox, &folder, &item));
        prop_assert_eq!(ops, [&[0x44, 0, 0][..], &folder, &[0x44, 0, 0], &item].concat());
        prop_assert_eq!(handles, [handle]);
        let (ops, handles) = asked(rops::open(&mailbox, outbox, mid));
        prop_assert_eq!(ops, [&[0x03, 0, 0, 1, 0xFF, 0x0F][..], &outbox, &[1], &mid].concat());
        prop_assert_eq!(handles, [handle, u32::MAX]);
        let (ops, handles) = asked(rops::submit(&mailbox, message));
        let set = [&[0x0A, 0, 1, 29, 0, 1, 0, 0xFB, 0, 0x40, 0x67, 21, 0, 1][..], &sent, &[0; 12]].concat();
        prop_assert_eq!(ops, [&set[..], &[0x0C, 0, 1, 1, 2, 0x32, 0, 1, 0, 0x01, 0, 1]].concat());
        prop_assert_eq!(handles, [handle, message]);
    }

    /// Any buffer the server answers with comes out the same, masked or not.
    #[test]
    fn what_is_answered_is_what_quatrelle_reads(held in prop::collection::vec(any::<u8>(), 0..2000), masked: bool, pending in 0usize..20) {
        let body = fake::framed(pending, 0, &fake::execute_answer(&held, false, masked));
        let got = wire::payload(200, &head("0"), &body).and_then(bodies::executed);
        prop_assert_eq!(got.unwrap(), held);
    }

    #[test]
    fn masking_twice_changes_nothing(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let mut b = bytes.clone();
        bodies::mask(&mut b);
        prop_assert!(bytes.iter().zip(&b).all(|(a, b)| a != b));
        bodies::mask(&mut b);
        prop_assert_eq!(b, bytes);
    }

    /// An EntryID and the long-term ids in it; one byte more or less isn't one.
    #[test]
    fn an_entry_id_is_its_long_term_ids(mailbox: [u8; 16], folder in long_term(), message in long_term()) {
        let bytes = [&[0; 4][..], &mailbox, &[7, 0], &folder, &message].concat();
        prop_assert_eq!(EntryId::read(&bytes), Some(EntryId { mailbox, folder, message }));
        prop_assert_eq!(EntryId::read(&bytes[..69]), None);
        prop_assert_eq!(EntryId::read(&[&bytes[..], &[0]].concat()), None);
    }

    #[test]
    fn a_folder_is_named_by_its_id(fid: [u8; 8]) {
        let id = server_id(fid);
        prop_assert_eq!(id.to_vec(), [&[1][..], &fid, &[0; 12]].concat());
    }

    /// Anything at all, or a good answer with bytes changed: never a panic.
    #[test]
    fn hostile_answers_never_panic(junk in prop::collection::vec(any::<u8>(), 0..400), at in prop::collection::vec((any::<usize>(), any::<u8>()), 1..4)) {
        let _ = (bodies::connected(&junk), bodies::executed(&junk), bodies::extended(&junk), bodies::disconnected(&junk));
        let _ = (wire::payload(200, &head("0"), &junk).is_ok(), EntryId::read(&junk));
        for (n, whole) in good().into_iter().enumerate() {
            let _ = read(n, &junk);
            let mut bad = whole;
            for (i, b) in &at {
                let i = i % bad.len();
                bad[i] = *b;
            }
            let _ = read(n, &bad);
        }
    }
}

/// The fuzz target's seeds (`fuzz/seeds/mapi_http`): the fake server's answers, each after the
/// byte that says what it's read as. Written again: `cargo test -p quatrelle-net
/// write_mapi_http_fuzz_seeds -- --ignored`.
#[test]
#[ignore]
fn write_mapi_http_fuzz_seeds() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/mapi_http");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, kind: u8, body: &[u8]| std::fs::write(dir.join(name), [&[kind], body].concat()).unwrap();
    write("framed", 0, &fake::framed(2, 0, &fake::connect_answer(0)));
    write("connect", 1, &fake::connect_answer(0));
    write("disconnect", 2, &[0; 12]);
    let [logon, ids, open, submit] = good();
    for (n, (name, held)) in [("logon", logon), ("ids", ids), ("open", open), ("submit", submit)].into_iter().enumerate() {
        write(name, 3 + n as u8, &fake::execute_answer(&held, false, n == 1));
    }
    write("autodiscover", 7, said("mapiHttp", "1", "https://mail.example.com/mapi/emsmdb/?MailboxId=a1@example.com").as_bytes());
    write("cookies", 8, b"sid=abc; path=/\nsequence=1; HttpOnly\nsid=");
    write("entry_id", 9, &fake::entry_id("F5", "I40"));
}
