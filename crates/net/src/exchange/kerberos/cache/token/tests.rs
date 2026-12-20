// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The token made from a kept ticket against the fake KDC's real tickets and the fake EWS's
//! acceptor (`sspi`'s server side, the MIT-like check of the AP options): it must be the same
//! as the one `sspi` makes itself.

use super::super::extract::unix_of;
use super::*;
use crate::exchange::kerberos::{KdcClient, KerberosContext};
use crate::fakes::fake_ews::{FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, accept, ap_options, authenticator_in, binding_md5};
use std::time::Duration;

#[cfg(target_os = "linux")]
mod secrets;

const NAME: &str = "ana@EXAMPLE.ORG";
const REALM: &str = "EXAMPLE.ORG";
const HOST: &str = "mail.example.org";

fn client(kdc: &FakeKdc) -> KdcClient {
    KdcClient::new(vec![("127.0.0.1".to_string(), kdc.port())]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800))
}

/// A full exchange with a fake KDC, and the token `sspi` made in it; the ticket kept from it.
fn exchanged(kdc: &FakeKdc, binding: Option<&[u8]>) -> (Vec<u8>, CachedTicket) {
    let c = client(kdc);
    let mut ctx = KerberosContext::new(NAME, PASSWORD_STR, HOST, &c).expect("a context");
    let token = ctx.first_token(&c, binding).expect("a token");
    let ticket = super::super::extract(&c.take_replies(), NAME, REALM, HOST, PASSWORD_STR).expect("a ticket");
    (token, ticket)
}

fn exchanged_fresh(binding: Option<&[u8]>) -> (FakeKdc, Vec<u8>, CachedTicket) {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (token, ticket) = exchanged(&kdc, binding);
    (kdc, token, ticket)
}

/// The SPNEGO token's outer shape: its OIDs, its mechanisms, and the GSS token inside.
fn shape(token: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let init: ApplicationTag0<GssApiNegInit> = picky_asn1_der::from_bytes(token).expect("a NegTokenInit");
    let init = init.0;
    let spnego = picky_asn1_der::to_vec(&init.oid).unwrap();
    let mechs = picky_asn1_der::to_vec(init.neg_token_init.0.mech_types.0.as_ref().expect("mechanisms")).unwrap();
    let gss = init.neg_token_init.0.mech_token.0.expect("a mechToken").0.0;
    let krb: ApplicationTag0<KrbMessage<Asn1RawDer>> = KrbMessage::decode_application_krb_message(&gss).expect("a GSS token");
    (spnego, mechs, picky_asn1_der::to_vec(&krb.0.krb5_oid).unwrap(), krb.0.krb5_token_id.to_vec())
}

#[test]
fn a_kept_token_has_the_shape_of_the_one_sspi_makes() {
    let (kdc, sspi_token, ticket) = exchanged_fresh(None);
    let k = KerberosOnly::new(kdc.service_key());
    let (mine, _) = cached_token(&ticket, REALM, None).expect("a token");
    assert_eq!(shape(&mine), shape(&sspi_token), "the same OIDs, mechanisms and token id");
    // Both are taken by the acceptor (sspi's server side), the AP-REP comes back.
    accept(&k, &sspi_token).expect("sspi's own token");
    accept(&k, &mine).expect("the kept ticket's token");
    assert_eq!(kdc.as_requests(), 2, "the kept token asked the controller for nothing");
    assert_eq!(kdc.tgs_requests(), 1);
}

#[test]
fn the_authenticator_is_the_same_as_sspis_with_a_sub_key_a_sequence_and_the_time() {
    let binding = b"tls-server-end-point: the connection's own";
    let (kdc, sspi_token, ticket) = exchanged_fresh(Some(binding));
    let k = KerberosOnly::new(kdc.service_key());
    let theirs = authenticator_in(&k, &sspi_token).expect("sspi's authenticator");
    let (token, _) = cached_token(&ticket, REALM, Some(binding)).expect("a token");
    let mine = authenticator_in(&k, &token).expect("the kept token's authenticator");
    // The GSS checksum 0x8003: its length, the binding's MD5 and the flags, byte for byte.
    let cks = |a: &picky_krb::data_types::Authenticator| a.0.cksum.0.as_ref().map(|c| (c.0.cksumtype.0.0.clone(), c.0.checksum.0.0.clone()));
    assert_eq!(cks(&mine), cks(&theirs));
    assert_eq!(cks(&mine).map(|c| c.1.get(4..20).map(<[u8]>::to_vec)), Some(Some(binding_md5(binding).to_vec())));
    // The client's name and realm, the AP options beside the binding.
    assert_eq!(picky_asn1_der::to_vec(&mine.0.cname).unwrap(), picky_asn1_der::to_vec(&theirs.0.cname).unwrap());
    assert_eq!(picky_asn1_der::to_vec(&mine.0.crealm).unwrap(), picky_asn1_der::to_vec(&theirs.0.crealm).unwrap());
    assert_eq!(ap_options(&k, &token), Ok(Some(0x4000)), "four bytes, as MIT reads them");
    assert_eq!(ap_options(&k, &sspi_token), Ok(Some(0x4000)));
    // A sub-key of the session key's type, a sequence number.
    let sub = |a: &picky_krb::data_types::Authenticator| a.0.subkey.0.as_ref().map(|s| (s.0.key_type.0.0.clone(), s.0.key_value.0.0.len()));
    assert_eq!(sub(&mine), sub(&theirs));
    assert!(sub(&mine).is_some());
    assert!(mine.0.seq_number.0.is_some());
}

#[test]
fn every_token_has_its_own_sub_key_sequence_and_microseconds() {
    let (kdc, _, ticket) = exchanged_fresh(None);
    let k = KerberosOnly::new(kdc.service_key());
    let a = cached_token(&ticket, REALM, None).unwrap().0;
    let b = cached_token(&ticket, REALM, None).unwrap().0;
    let (a, b) = (authenticator_in(&k, &a).unwrap(), authenticator_in(&k, &b).unwrap());
    assert_ne!(a.0.subkey.0.as_ref().map(|s| s.0.key_value.0.0.clone()), b.0.subkey.0.as_ref().map(|s| s.0.key_value.0.0.clone()));
    assert_ne!(
        a.0.seq_number.0.as_ref().map(|s| s.0.as_unsigned_bytes_be().to_vec()),
        b.0.seq_number.0.as_ref().map(|s| s.0.as_unsigned_bytes_be().to_vec())
    );
}

#[test]
fn the_binding_of_the_connection_is_the_one_in_the_token() {
    let a = b"tls-server-end-point: connection A";
    let b = b"tls-server-end-point: connection B";
    let (kdc, _, ticket) = exchanged_fresh(None);
    let mut expects_b = KerberosOnly::new(kdc.service_key());
    expects_b.expected_binding = Some(binding_md5(b));
    let (with_a, _) = cached_token(&ticket, REALM, Some(a)).unwrap();
    let (with_b, _) = cached_token(&ticket, REALM, Some(b)).unwrap();
    assert!(accept(&expects_b, &with_a).is_err(), "another connection's binding is refused");
    accept(&expects_b, &with_b).expect("its own is taken");
    assert_eq!(ap_options(&expects_b, &with_b), Ok(Some(0x4000)));
}

#[test]
fn the_time_is_the_controllers_clock_and_the_microseconds_are_fresh() {
    let (kdc, _, mut ticket) = exchanged_fresh(None);
    let k = KerberosOnly::new(kdc.service_key());
    for offset in [0i64, 90, -90] {
        ticket.clock_offset = offset;
        let (token, ap) = cached_token(&ticket, REALM, None).unwrap();
        let a = authenticator_in(&k, &token).unwrap();
        let said = unix_of(&a.0.ctime.0).expect("a time");
        let here = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap();
        assert!((said - (here + offset)).abs() <= 2, "{said} for {here} + {offset}");
        assert_eq!(a.0.cusec.0.as_unsigned_bytes_be().iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)), ap.cusec);
        assert!(ap.cusec <= MAX_MICROSECONDS);
    }
}

#[test]
fn a_kerberos_time_round_trips_the_calendar() {
    for unix in [-1i64, 0, 86_399, 951_782_400, 1_709_251_199, 1_709_251_200, 1_781_000_000, 4_102_444_799, 253_402_300_799] {
        let t = kerberos_time(unix).expect("a time");
        assert_eq!(unix_of(&t), Some(unix), "{unix}");
    }
    assert_eq!(kerberos_time(253_402_300_800), None, "the year 10000");
    assert_eq!(kerberos_time(i64::MAX), None);
    assert_eq!(kerberos_time(i64::MIN), None);
}

#[test]
fn a_ticket_of_another_realm_or_damaged_makes_no_token() {
    let (_kdc, _, mut ticket) = exchanged_fresh(None);
    assert!(cached_token(&ticket, "OTHER.ORG", None).is_err());
    ticket.client_name = vec![0xff, 0x01];
    assert!(cached_token(&ticket, REALM, None).is_err());
    ticket.client_name = Vec::new();
    ticket.ticket = zeroize::Zeroizing::new(vec![0x30, 0x80, 0xff]);
    assert!(cached_token(&ticket, REALM, None).is_err());
}

/// The server's answer to `token`: the AP-REP of the fake EWS's acceptor.
fn ap_rep_for(kdc: &FakeKdc, token: &[u8]) -> Vec<u8> {
    accept(&KerberosOnly::new(kdc.service_key()), token).expect("the acceptor takes it")
}

#[test]
fn the_ap_rep_of_the_server_is_checked_against_the_token_sent() {
    let (kdc, _, ticket) = exchanged_fresh(None);
    let (token, ap) = cached_token(&ticket, REALM, None).unwrap();
    let rep = ap_rep_for(&kdc, &token);
    assert_eq!(finish_cached(&ap, &rep), Ok(()));
    // The AP-REP of another token (another `ctime`/`cusec`, though the same key) is false.
    std::thread::sleep(Duration::from_millis(5));
    let (other, _) = cached_token(&ticket, REALM, None).unwrap();
    let other_rep = ap_rep_for(&kdc, &other);
    assert!(finish_cached(&ap, &other_rep).is_err(), "it answers another authenticator");
    // The AP-REP of another service ticket (another session key) is false.
    let (kdc2, _, ticket2) = exchanged_fresh(None);
    let (t2, _) = cached_token(&ticket2, REALM, None).unwrap();
    assert!(finish_cached(&ap, &ap_rep_for(&kdc2, &t2)).is_err(), "encrypted with another session key");
}

#[test]
fn hostile_answers_are_refused_without_a_panic() {
    let (kdc, _, ticket) = exchanged_fresh(None);
    let (token, ap) = cached_token(&ticket, REALM, None).unwrap();
    let rep = ap_rep_for(&kdc, &token);
    for n in 0..rep.len() {
        let _ = finish_cached(&ap, &rep[..n]);
        let mut bent = rep.clone();
        bent[n] ^= 0x55;
        let _ = finish_cached(&ap, &bent);
    }
    for junk in
        [&[][..], &[0xa1][..], &[0x60, 0x80][..], &[0xa1, 0x84, 0xff, 0xff, 0xff, 0xff][..], &[0x60, 0x03, 0x06, 0x01, 0x00][..], &[0; 64][..]]
    {
        assert!(finish_cached(&ap, junk).is_err(), "{junk:?}");
    }
    // `negResult` reject is a refusal.
    assert!(finish_cached(&ap, &[0xa1, 0x07, 0x30, 0x05, 0xa0, 0x03, 0x0a, 0x01, 0x02][..]).is_err());
}

#[test]
fn an_answer_without_an_ap_rep_is_not_checked() {
    let (_kdc, _, ticket) = exchanged_fresh(None);
    let (_, ap) = cached_token(&ticket, REALM, None).unwrap();
    // `NegTokenTarg { negResult: accept-completed }`, no response token (what a server that
    // sends no AP-REP might still say).
    assert_eq!(finish_cached(&ap, &[0xa1, 0x07, 0x30, 0x05, 0xa0, 0x03, 0x0a, 0x01, 0x00]), Ok(()));
}

#[test]
fn no_debug_shows_a_key() {
    let (_kdc, _, ticket) = exchanged_fresh(None);
    let (token, ap) = cached_token(&ticket, REALM, None).unwrap();
    let said = format!("{ap:?}");
    assert!(!said.contains("session_key") && !said.contains("params") && !said.contains("Secret"), "{said}");
    assert!(!token.is_empty());
}
