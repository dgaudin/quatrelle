// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The ticket cache and the extraction of the ticket, against the fake KDC's real answers.

use super::*;
use crate::exchange::kerberos::{KdcClient, KerberosContext, replies::Replies};
use crate::fakes::fake_ews::{FakeKdc, KdcMode, PASSWORD_STR};
use extract::MAX_BYTES;

mod generations;
use picky_krb::constants::key_usages::TICKET_REP;
use picky_krb::crypto::CipherSuite;
use picky_krb::data_types::{EncTicketPart, Ticket};

const NAME: &str = "ana@EXAMPLE.ORG";
const REALM: &str = "EXAMPLE.ORG";
const HOST: &str = "mail.example.org";

fn kept(preauth: &[u8], as_rep: &[u8], tgs_rep: &[u8]) -> bool {
    ticket_is_kept(PASSWORD_STR, preauth, as_rep, tgs_rep)
}

fn client(kdc: &FakeKdc) -> KdcClient {
    KdcClient::new(vec![("127.0.0.1".to_string(), kdc.port())]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800))
}

/// A complete exchange with the fake KDC, towards `host`; the answers it noted, and the KDC's
/// service key.
fn exchange(mode: KdcMode, password: &str, host: &str) -> (Replies, Vec<u8>) {
    let kdc = FakeKdc::start_serving_any_service(mode);
    let c = client(&kdc);
    let mut ctx = KerberosContext::new(NAME, password, host, &c).expect("a context");
    let _ = ctx.first_token(&c, None);
    (c.take_replies(), kdc.service_key())
}

fn good() -> (Replies, Vec<u8>) {
    exchange(KdcMode::Normal, PASSWORD_STR, HOST)
}

/// A ticket of the tests' own, ending `lives` seconds from now on the controller's clock.
fn ticket(lives: i64) -> CachedTicket {
    CachedTicket {
        ticket: Zeroizing::new(vec![1, 2, 3]),
        key: SessionKey::aes256([7; 32]),
        end_time: unix_now() + lives,
        clock_offset: 0,
        realm: REALM.to_string(),
        client_realm: REALM.to_string(),
        client_name: Vec::new(),
        service: format!("HTTP/{HOST}"),
        last_used: Instant::now(),
    }
}

fn later(now: Now, secs: u64) -> Now {
    Now { at: now.at + Duration::from_secs(secs), unix: now.unix + i64::try_from(secs).unwrap() }
}

#[test]
fn the_ticket_and_its_key_come_out_of_a_real_exchange() {
    let (replies, service_key) = good();
    assert!(replies.preauth_error.is_some() && replies.as_rep.is_some() && replies.tgs_rep.is_some(), "{replies:?}");
    let t = extract(&replies, NAME, REALM, HOST, PASSWORD_STR).expect("a ticket");
    assert_eq!(t.realm, REALM);
    assert_eq!(t.service, "HTTP/mail.example.org");
    assert_eq!(t.key.suite(), CipherSuite::Aes256CtsHmacSha196);
    assert!(t.end_time > unix_now() + 23 * 3600, "the fake's tickets live a day");
    assert!(t.clock_offset.abs() <= 2, "the fake's clock is the local one: {}", t.clock_offset);
    // The ticket is the TGS-REP's, and its session key the one the service would read in it.
    let der: Ticket = picky_asn1_der::from_bytes(&t.ticket).expect("a DER ticket");
    let plain = CipherSuite::Aes256CtsHmacSha196
        .cipher()
        .decrypt(&service_key, TICKET_REP, &der.0.enc_part.0.cipher.0.0)
        .expect("the service's key opens it");
    let inner: EncTicketPart = picky_asn1_der::from_bytes(&plain).unwrap();
    assert_eq!(inner.0.key.0.key_value.0.0, t.key.open(<[u8]>::to_vec));
}

#[test]
fn the_default_salt_serves_when_there_is_no_etype_info() {
    let (mut replies, _) = good();
    replies.preauth_error = None;
    // The AS-REP carries its own ETYPE-INFO2 too.
    assert!(extract(&replies, NAME, REALM, HOST, PASSWORD_STR).is_some());
}

#[test]
fn what_does_not_fit_is_not_kept() {
    let (replies, _) = good();
    assert!(extract(&replies, NAME, REALM, "other.example.org", PASSWORD_STR).is_none(), "another host");
    assert!(extract(&replies, NAME, "OTHER.ORG", HOST, PASSWORD_STR).is_none(), "another realm");
    assert!(extract(&replies, "ana@OTHER.ORG", REALM, HOST, PASSWORD_STR).is_none(), "a name of another realm");
    assert!(extract(&replies, NAME, REALM, HOST, "not the password").is_none(), "another password does not open the AS-REP");
    // The ticket names another service than the one asked: the KDC was asked for `other`.
    let (other, _) = exchange(KdcMode::Normal, PASSWORD_STR, "other.example.org");
    assert!(extract(&other, NAME, REALM, HOST, PASSWORD_STR).is_none(), "an unexpected service name");
    assert!(extract(&other, NAME, REALM, "other.example.org", PASSWORD_STR).is_some(), "the one it was for");
    // Host case and IPv6 brackets do not matter.
    assert!(extract(&replies, NAME, REALM, "MAIL.Example.org", PASSWORD_STR).is_some());
}

#[test]
fn a_refused_exchange_keeps_nothing() {
    let (replies, _) = exchange(KdcMode::RefusePreauth, PASSWORD_STR, HOST);
    assert!(replies.as_rep.is_none() && replies.tgs_rep.is_none());
    assert!(extract(&replies, NAME, REALM, HOST, PASSWORD_STR).is_none());
}

#[test]
fn hostile_answers_keep_nothing_and_do_not_panic() {
    let (replies, _) = good();
    let (e, a, t) = (replies.preauth_error.as_ref().unwrap(), replies.as_rep.as_ref().unwrap(), replies.tgs_rep.as_ref().unwrap());
    assert!(kept(e, a, t), "the whole answers are kept");
    assert!(!kept(&[], &[], &[]), "empty");
    assert!(!kept(e, &[], t));
    for junk in [&[0x6b][..], &[0x6b, 0x82, 0xff, 0xff][..], &[0x30, 0x82, 0xff, 0xff, 0xa0, 0x03, 0x02, 0x01, 0x05][..], &[0xff; 300][..]] {
        assert!(!kept(junk, junk, junk));
        assert!(!kept(e, junk, t));
        assert!(!kept(e, a, junk));
    }
    // Truncated at every length, and one byte flipped everywhere: never a panic, never kept.
    for n in 0..a.len() {
        assert!(!kept(e, &a[..n], t), "AS-REP cut at {n}");
    }
    for n in 0..t.len() {
        assert!(!kept(e, a, &t[..n]), "TGS-REP cut at {n}");
    }
    for i in 0..t.len() {
        let mut flipped = t.to_vec();
        flipped[i] ^= 0x55;
        let _ = kept(e, a, &flipped);
    }
    for i in 0..e.len() {
        let mut flipped = e.to_vec();
        flipped[i] ^= 0x55;
        let _ = kept(&flipped, a, t);
    }
    // Answers over the cap are not read.
    let big = vec![0u8; MAX_BYTES + 1];
    assert!(!kept(e, &big, t));
    assert!(kept(&big, a, t), "an oversized error is ignored: the default salt serves");
}

#[test]
fn the_debug_shows_no_key_and_no_ticket() {
    let t = ticket(3600);
    let shown = format!("{t:?}");
    assert!(!shown.contains("7, 7") && !shown.contains("[1, 2, 3]") && !shown.contains("Aes256"), "{shown}");
    let (replies, _) = good();
    let real = extract(&replies, NAME, REALM, HOST, PASSWORD_STR).unwrap();
    let shown = format!("{real:?} {replies:?}");
    let key = real.key.open(|k| format!("{k:?}"));
    assert!(!shown.contains(&key[..12]), "no key bytes: {shown}");
    assert!(shown.contains(HOST) && shown.contains(REALM));
}

#[test]
fn take_replies_empties_the_state_after_a_success_and_after_a_failure() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let c = client(&kdc);
    let mut ctx = KerberosContext::new(NAME, PASSWORD_STR, HOST, &c).unwrap();
    ctx.first_token(&c, None).expect("a token");
    assert!(!c.take_replies().is_empty());
    assert!(c.take_replies().is_empty(), "taken once, gone");
    let bad = FakeKdc::start_serving_any_service(KdcMode::RefusePreauth);
    let c = client(&bad);
    let mut ctx = KerberosContext::new(NAME, PASSWORD_STR, HOST, &c).unwrap();
    assert!(ctx.first_token(&c, None).is_err());
    let failed = c.take_replies();
    assert!(failed.as_rep.is_none() && failed.tgs_rep.is_none());
    assert!(c.take_replies().is_empty(), "and after a failure too");
}

fn put(c: &mut Cache, now: Now, name: &str, fp: u64, t: CachedTicket) {
    c.store(now, name, HOST, fp, t);
}

fn get(c: &mut Cache, now: Now, name: &str, fp: u64) -> Option<usize> {
    c.with_ticket(now, name, HOST, fp, |t| t.key.len())
}

#[test]
fn an_entry_not_used_for_an_hour_goes() {
    let now = Now::real();
    let mut c = Cache::new();
    put(&mut c, now, "a", 1, ticket(8 * 3600));
    assert_eq!(get(&mut c, later(now, 59 * 60), "a", 1), Some(32), "used at 59 min, which renews it");
    assert_eq!(get(&mut c, later(now, 59 * 60 + 3599), "a", 1), Some(32), "an hour after the last use, not yet");
    assert_eq!(get(&mut c, later(now, 59 * 60 + 3599 + 3600), "a", 1), None, "an hour without use");
    assert!(c.entries.is_empty(), "and it is wiped, not only skipped");
}

#[test]
fn a_ticket_near_its_end_is_not_used() {
    let now = Now::real();
    let mut c = Cache::new();
    put(&mut c, now, "a", 1, ticket(4 * 60));
    assert!(c.entries.is_empty(), "a ticket of 4 minutes is not kept");
    put(&mut c, now, "a", 1, ticket(6 * 60));
    assert_eq!(get(&mut c, later(now, 30), "a", 1), Some(32));
    assert_eq!(get(&mut c, later(now, 61), "a", 1), None, "under 5 minutes from its end now");
    assert!(c.entries.is_empty());
}

#[test]
fn the_clock_offset_of_the_controller_counts() {
    let now = Now::real();
    let mut c = Cache::new();
    // The controller's clock is 10 minutes ahead: a ticket that ends in 12 minutes of the
    // controller's clock has 2 left of ours... it is under the 5 minutes.
    let mut t = ticket(12 * 60);
    t.clock_offset = 10 * 60;
    put(&mut c, now, "a", 1, t);
    assert!(c.entries.is_empty());
    let mut t = ticket(12 * 60);
    t.clock_offset = -10 * 60;
    put(&mut c, now, "a", 1, t);
    assert_eq!(get(&mut c, now, "a", 1), Some(32), "the controller's clock is behind: 22 minutes left");
}

#[test]
fn another_password_finds_nothing_and_wipes_the_old_entry() {
    let now = Now::real();
    let mut c = Cache::new();
    put(&mut c, now, "a", 1, ticket(3600));
    put(&mut c, now, "b", 1, ticket(3600));
    assert_eq!(get(&mut c, now, "a", 2), None);
    assert_eq!(c.entries.len(), 1, "a's entry is gone, b's stays");
    assert_eq!(get(&mut c, now, "a", 1), None, "and the old password does not bring it back");
    assert_eq!(c.with_ticket(now, "b", "other.example.org", 1, |_| ()), None, "another host never serves");
    assert_eq!(get(&mut c, now, "b", 1), Some(32));
}

#[test]
fn forget_and_clear() {
    let now = Now::real();
    let mut c = Cache::new();
    put(&mut c, now, "a", 1, ticket(3600));
    put(&mut c, now, "b", 1, ticket(3600));
    c.forget("a", "MAIL.example.org");
    assert_eq!(c.entries.len(), 1);
    assert_eq!(get(&mut c, now, "b", 1), Some(32));
    // The same name and host stored again replaces the entry, never doubles it.
    put(&mut c, now, "b", 2, ticket(3600));
    assert_eq!(c.entries.len(), 1);
    assert_eq!(get(&mut c, now, "b", 1), None);
}

#[test]
fn the_sixty_fifth_entry_drops_the_least_recently_used() {
    let now = Now::real();
    let mut c = Cache::new();
    for i in 0..MAX_ENTRIES {
        put(&mut c, later(now, u64::try_from(i).unwrap()), &format!("user{i}"), 1, ticket(8 * 3600));
    }
    assert_eq!(c.entries.len(), MAX_ENTRIES);
    // user0 is the oldest, but it serves now: user1 becomes the least recently used.
    assert_eq!(get(&mut c, later(now, 100), "user0", 1), Some(32));
    put(&mut c, later(now, 101), "newcomer", 1, ticket(8 * 3600));
    assert_eq!(c.entries.len(), MAX_ENTRIES);
    assert_eq!(get(&mut c, later(now, 102), "user1", 1), None, "the least recently used went");
    assert_eq!(get(&mut c, later(now, 102), "user0", 1), Some(32));
    assert_eq!(get(&mut c, later(now, 102), "newcomer", 1), Some(32));
}

#[test]
fn the_global_cache_keys_by_name_host_and_password() {
    let name = "global-test@EXAMPLE.ORG";
    assert!(store(name, HOST, "pw one", stamp(name, HOST), ticket(3600)));
    assert_eq!(with_ticket(name, "MAIL.example.org", "pw one", |t| t.service.clone()).as_deref(), Some("HTTP/mail.example.org"));
    assert_eq!(with_ticket(name, "other.example.org", "pw one", |_| ()), None);
    assert_eq!(with_ticket(name, HOST, "pw two", |_| ()), None, "another password");
    assert_eq!(with_ticket(name, HOST, "pw one", |_| ()), None, "which wiped the entry");
    assert!(store(name, HOST, "pw one", stamp(name, HOST), ticket(3600)));
    forget(name, HOST);
    assert_eq!(with_ticket(name, HOST, "pw one", |_| ()), None);
    assert!(store(name, HOST, "pw one", stamp(name, HOST), ticket(3600)));
    clear();
    assert_eq!(with_ticket(name, HOST, "pw one", |_| ()), None);
}

#[test]
fn a_poisoned_lock_is_taken_back() {
    let name = "poison-test@EXAMPLE.ORG";
    // The thread's own cache in the tests: poisoned here, on the same thread.
    let poisoned = std::panic::catch_unwind(|| {
        let _g = locked();
        panic!("poisons the cache's lock");
    });
    assert!(poisoned.is_err());
    assert!(store(name, HOST, "pw", stamp(name, HOST), ticket(3600)));
    assert_eq!(with_ticket(name, HOST, "pw", |t| t.key.len()), Some(32));
}

/// The session key is sealed: it opens to its bytes, of its suite, and no `Debug` shows them,
/// neither its own nor its ticket's.
#[test]
fn session_key_is_sealed() {
    let k = SessionKey::aes256([7; 32]);
    assert_eq!((k.len(), k.open(<[u8]>::to_vec)), (32, vec![7; 32]));
    assert_eq!(k.suite(), CipherSuite::Aes256CtsHmacSha196);
    let small = SessionKey::aes128([9; 16]);
    assert_eq!((small.len(), small.open(<[u8]>::to_vec), small.suite()), (16, vec![9; 16], CipherSuite::Aes128CtsHmacSha196));
    let shown = format!("{k:?} {small:?} {:?}", ticket(3600));
    assert!(!shown.contains("7, 7") && !shown.contains("9, 9"), "{shown}");
}
