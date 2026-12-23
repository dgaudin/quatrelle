// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Kerberos sign-in under `Negotiate` ([`Scheme::Kerberos`]), over the fake EWS
//! and the fake KDC. Everything here is fabricated: the realm `EXAMPLE.ORG`, the user `ana`,
//! the fake KDC's `PASSWORD_STR` ("a fabricated test password, not a secret"), the hosts
//! `127.0.0.1` and `mail.example.org`. No secret is written anywhere.

use super::*;
use crate::exchange::kerberos::{KdcClient, KerberosContext};
use crate::fakes::fake_ews::{Data, FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, accept, ap_options, binding_md5, serve, serve_on};
use quatrelle_model::addr::kerberos::{KerberosConfig, KerberosProblem, LogonSecurity};
use std::time::Duration;

mod session;
mod waits;

const REALM: &str = "EXAMPLE.ORG";
const GET_FOLDER: &str = "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>";

fn cfg(kdc: &FakeKdc, security: LogonSecurity) -> KerberosConfig {
    KerberosConfig { security, realm: REALM.into(), kdcs: vec![format!("127.0.0.1:{}", kdc.port())], session: false }
}

/// The fake EWS in « Kerberos only » mode, with `make` adjusting the mode before it starts.
fn kerberos_server(kdc: &FakeKdc, make: impl FnOnce(&mut KerberosOnly)) -> (crate::fakes::fake_ews::Server, KerberosOnly) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let mut k = KerberosOnly::new(kdc.service_key());
    make(&mut k);
    d.kerberos = Some(k.clone());
    (serve(d), k)
}

fn connect(server: &crate::fakes::fake_ews::Server, kdc: &FakeKdc, password: &str, security: LogonSecurity) -> Result<Client> {
    Client::connect_kerberos(&server.url, "ana", password, "ana@example.org", None, &cfg(kdc, security))
}

#[test]
fn kerberos_signs_in_and_the_ticket_names_the_saved_host() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c.call(GET_FOLDER).unwrap();
    // The AS in two steps (the preauth hint, then the answer), one TGS, one AP-REQ checked.
    assert_eq!(kdc.as_requests(), 2);
    assert_eq!(kdc.tgs_requests(), 1);
    assert_eq!(kdc.tgs_snames(), vec!["HTTP/127.0.0.1".to_string()], "the ticket is for the URL's own host, no port");
    let seen = k.seen();
    assert_eq!(seen.checked, 1);
    assert_eq!(seen.refused, 0);
    assert_eq!(server.data.lock().unwrap().handshakes, 1);
}

#[test]
fn a_kept_connection_doesnt_go_back_to_the_kdc() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c.call(GET_FOLDER).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 2, "the kept connection signs no more");
    assert_eq!(kdc.tgs_requests(), 1);
    // A new client (another connection) signs in again, from the service ticket kept in memory:
    // the controller isn't asked (tests/kerberos_cache.rs).
    let c2 = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c2.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 2);
    assert_eq!(kdc.tgs_requests(), 1);
    assert_eq!(server.data.lock().unwrap().handshakes, 2, "a token of its own, though");
}

#[test]
fn the_request_goes_whole_in_one_round_trip() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let _c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    let d = server.data.lock().unwrap();
    // Two requests on the wire — no header, then `Negotiate <token>` — where NTLM needs three;
    // the operation itself reached the server once, whole, with the token.
    assert_eq!(d.authorizations, vec![String::new(), "Negotiate".to_string()]);
    assert_eq!(d.calls, vec!["GetFolder".to_string()]);
}

#[test]
fn a_refused_password_is_an_auth_error() {
    let kdc = FakeKdc::start(KdcMode::RefusePreauth);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let e = connect(&server, &kdc, "not the password", LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert!(kdc.as_requests() <= 2, "the password was sent once at most: {}", kdc.as_requests());
}

#[test]
fn a_wrong_channel_binding_is_refused() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    // The fake is plain HTTP, so the client sends no binding; the server expects one.
    let (server, k) = kerberos_server(&kdc, |k| k.expected_binding = Some(binding_md5(b"another connection's end point")));
    let e = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::TicketRefused))), "{e:?}");
    assert_eq!(k.seen().refused, 1);
    assert_eq!(k.seen().checked, 0);
}

#[test]
fn the_right_channel_binding_is_accepted_and_a_wrong_one_is_not() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let c = KdcClient::new(vec![("127.0.0.1".to_string(), kdc.port())]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
    let app = b"tls-server-end-point: the connection's own".to_vec();
    let mut k = KerberosOnly::new(kdc.service_key());
    k.expected_binding = Some(binding_md5(&app));
    let mut ctx = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "mail.example.org", &c).unwrap();
    let token = ctx.first_token(&c, Some(&app)).unwrap();
    let ap_rep = accept(&k, &token).expect("the right binding is accepted");
    ctx.finish(&ap_rep, &c).unwrap();
    // Another binding in the token is refused by the same check.
    let mut ctx2 = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "mail.example.org", &c).unwrap();
    let token2 = ctx2.first_token(&c, Some(b"another connection's end point")).unwrap();
    assert!(accept(&k, &token2).is_err(), "the wrong binding is refused");
    assert_eq!(k.seen().checked, 1);
    assert_eq!(k.seen().refused, 1);
}

#[test]
fn a_token_with_a_binding_carries_its_ap_options_on_four_bytes_as_mit_reads_them() {
    // Beside a channel binding, `sspi` puts KERB_AP_OPTIONS_CBT in the authenticator. MIT krb5
    // (gromox, among others) refuses it on any length but four bytes (« Invalid message type »):
    // picky-krb 0.13.3 wrote two, and every such ticket was refused (vendor/picky-krb/PATCHES.md).
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let c = KdcClient::new(vec![("127.0.0.1".to_string(), kdc.port())]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
    let k = KerberosOnly::new(kdc.service_key());
    let mut ctx = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "mail.example.org", &c).unwrap();
    let token = ctx.first_token(&c, Some(b"tls-server-end-point: the connection's own")).unwrap();
    assert_eq!(ap_options(&k, &token), Ok(Some(0x4000)), "KERB_AP_OPTIONS_CBT, as a 32-bit little-endian integer");
    accept(&k, &token).expect("an MIT-like acceptor takes it");
    // Without a binding, no AP options at all.
    let mut ctx2 = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "mail.example.org", &c).unwrap();
    let token2 = ctx2.first_token(&c, None).unwrap();
    assert_eq!(ap_options(&k, &token2), Ok(None));
}

#[test]
fn a_wrong_ap_rep_is_refused() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| k.wrong_ap_rep = true);
    let e = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Kerberos(_))), "{e:?}");
    assert_eq!(k.seen().checked, 1, "the AP-REQ was checked; the AP-REP it made was false");
}

#[test]
fn a_ticket_the_server_refuses_is_a_refusal() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| k.refuse_ticket = true);
    let e = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::TicketRefused))), "{e:?}");
    assert_eq!(k.seen().refused, 1);
}

#[test]
fn a_redirect_gets_no_ticket() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.kerberos = Some(KerberosOnly::new(kdc.service_key()));
    d.redirect_302 = Some("http://elsewhere.example/EWS/Exchange.asmx".to_string());
    let server = serve(d);
    let e = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).err();
    assert!(e.is_some(), "a POST is not followed");
    assert_eq!(kdc.tgs_requests(), 0, "no ticket was made for anyone");
    assert!(kdc.tgs_snames().iter().all(|s| !s.contains("elsewhere")), "{:?}", kdc.tgs_snames());
    assert!(
        server.data.lock().unwrap().authorizations.iter().all(|a| a.is_empty()),
        "no token went out anywhere: {:?}",
        server.data.lock().unwrap().authorizations
    );
}

#[test]
fn an_ntlm_account_stays_ntlm_on_a_negotiate_offer() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    // The server offers NTLM too, but this account has no Kerberos settings.
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 0, "no KDC was contacted");
    assert_eq!(kdc.tgs_requests(), 0);
    assert_eq!(server.data.lock().unwrap().handshakes, 1);
}

#[test]
fn a_kerberos_only_account_without_complete_settings_is_refused_not_fallen_back() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    let incomplete = KerberosConfig { security: LogonSecurity::Kerberos, realm: String::new(), kdcs: Vec::new(), session: false };
    let e = Client::connect_kerberos(&server.url, "ana", PASSWORD_STR, "ana@example.org", None, &incomplete).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::Incomplete))), "{e:?}");
    assert_eq!(kdc.as_requests(), 0);
    // The same incomplete setting in Négocier falls back to NTLM under `Negotiate`.
    let fallback = KerberosConfig { security: LogonSecurity::Negotiate, ..incomplete };
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect_kerberos(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example", None, &fallback).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 0, "NTLM was used, not Kerberos");
    assert_eq!(server.data.lock().unwrap().handshakes, 1);
}

#[test]
fn no_secret_in_the_log() {
    let tap = crate::fakes::logs::tap(|line| line.contains("ews:") || line.contains("kerberos") || line.contains("Negotiate"));
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c.call(GET_FOLDER).unwrap();
    drop(c);
    // A refused password logs its refusal, not the password.
    let kdc2 = FakeKdc::start(KdcMode::RefusePreauth);
    let (server2, _k2) = kerberos_server(&kdc2, |_| {});
    let e = connect(&server2, &kdc2, "not the password", LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Auth(_))));
    // A refused ticket logs a line, so the tap is known to have listened.
    let kdc3 = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server3, k3) = kerberos_server(&kdc3, |k| k.refuse_ticket = true);
    let e = connect(&server3, &kdc3, PASSWORD_STR, LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::TicketRefused))));
    let mut tokens = k.seen().tokens;
    tokens.extend(k3.seen().tokens.iter().cloned());
    assert!(!tokens.is_empty(), "the fake saw the token");
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("refused the Kerberos ticket")), "the tap listened: {lines:?}");
    for line in &lines {
        assert!(!line.contains(PASSWORD_STR), "the password in a log: {line}");
        assert!(!line.contains("not the password"), "the refused password in a log: {line}");
        for t in &tokens {
            assert!(!line.contains(t), "a Negotiate token in a log: {line}");
        }
        assert!(!line.contains("Negotiate g"), "a token in a log: {line}");
    }
}

// ---- The guard (tâche 5): a refused password once per account, unanswered controllers left
// alone for ten minutes. Each test uses a principal name of its own, so the guard's entries of
// the other tests are never in the way.

/// A port nothing listens on: a controller that never answers.
fn dead_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = l.local_addr().unwrap().port();
    drop(l);
    p
}

fn cfg_dead(security: LogonSecurity) -> KerberosConfig {
    KerberosConfig { security, realm: REALM.into(), kdcs: vec![format!("127.0.0.1:{}", dead_port())], session: false }
}

#[test]
fn a_refused_password_goes_out_once_for_the_whole_account() {
    let kdc = FakeKdc::start(KdcMode::RefusePreauth);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let trust = trust_for(&server, "mia@example.org");
    let kcfg = cfg(&kdc, LogonSecurity::Kerberos);
    // The requests' client: the AS pair, the realm refuses, the guard is set.
    let e = Client::connect_kerberos(&server.url, "mia", PASSWORD_STR, "mia@example.org", None, &kcfg).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert_eq!(kdc.as_requests(), 2, "the AS pair of the first client only");
    // The Autodiscover client: an Auth without anything being sent.
    let e = super::super::autodiscover::autodiscover_kerberos("mia@example.org", "mia", PASSWORD_STR, Some(&server.url), None, &kcfg, &trust).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    // The notifications' client: the same, on a stream of its own.
    let c = Client::new(&server.url, "mia", PASSWORD_STR, "mia@example.org").unwrap().with_kerberos(&kcfg);
    let conn = crate::http::Conn::open(&server.url).unwrap();
    let e = super::super::requests::stream_token(&c, &conn).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert_eq!(kdc.as_requests(), 2, "the password went to the KDC once only, for the whole account");
    let d = server.data.lock().unwrap();
    assert_eq!(d.handshakes, 0, "no NTLM was tried with the refused password");
    assert!(d.authorizations.iter().all(|a| a.is_empty()), "no credential was sent to the server: {:?}", d.authorizations);
}

#[test]
fn an_ntlm_only_server_gets_no_password_the_domain_refused() {
    // §4.4: while the guard's flag is up, no request goes out with the refused password — not
    // to the KDC, not as NTLM. A server that offers NTLM alone must not get it either.
    let kdc = FakeKdc::start(KdcMode::RefusePreauth);
    let (kerb_server, _k) = kerberos_server(&kdc, |_| {});
    let e = Client::connect_kerberos(&kerb_server.url, "oli", PASSWORD_STR, "oli@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert_eq!(kdc.as_requests(), 2);
    // The same account on a server that offers only NTLM: an Auth, and no NTLM handshake.
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let ntlm_server = serve(d);
    let e = Client::connect_kerberos(&ntlm_server.url, "oli", PASSWORD_STR, "oli@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate)).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert_eq!(kdc.as_requests(), 2, "the KDC was not asked again");
    let nd = ntlm_server.data.lock().unwrap();
    assert_eq!(nd.handshakes, 0, "no NTLM was sent with the refused password");
    assert!(nd.authorizations.iter().all(|a| a.is_empty()), "{:?}", nd.authorizations);
}

#[test]
fn a_new_password_lifts_the_refusal() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let e = Client::connect_kerberos(&server.url, "leo", "a wrong password", "leo@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate)).err();
    assert!(matches!(e, Some(NetError::Auth(_))), "{e:?}");
    assert_eq!(kdc.as_requests(), 2);
    // The right password is another fingerprint: it is sent, and the sign-in works.
    let c = Client::connect_kerberos(&server.url, "leo", PASSWORD_STR, "leo@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate)).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 4);
    assert_eq!(kdc.tgs_requests(), 1);
}

#[test]
fn negotiate_without_a_kdc_falls_back_to_ntlm_and_the_next_sign_in_skips_the_kdc() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    let mut d = server.data.lock().unwrap();
    d.ntlm_as = Some(("EXAMPLE.ORG".to_string(), "uma".to_string()));
    d.ntlm_password = Some(PASSWORD_STR.to_string());
    drop(d);
    // First client: Kerberos is tried, no controller answers, NTLM under Negotiate takes it.
    let c = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\uma", PASSWORD_STR, "uma@example.org", None, &cfg_dead(LogonSecurity::Negotiate))
        .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(server.data.lock().unwrap().handshakes, 1);
    assert_eq!(kdc.as_requests(), 0, "the saved list had no live controller");
    // The guard keeps the next sign-in off the controllers for ten minutes: NTLM straight away.
    let c2 = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\uma", PASSWORD_STR, "uma@example.org", None, &cfg_dead(LogonSecurity::Negotiate))
        .unwrap();
    c2.call(GET_FOLDER).unwrap();
    assert_eq!(server.data.lock().unwrap().handshakes, 2);
    assert_eq!(kdc.as_requests(), 0);
    // Kerberos only: NoKdc, and again NoKdc without any wait.
    let e = Client::connect_kerberos(&server.url, "zoe", PASSWORD_STR, "zoe@example.org", None, &cfg_dead(LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::NoKdc))), "{e:?}");
    let e = Client::connect_kerberos(&server.url, "zoe", PASSWORD_STR, "zoe@example.org", None, &cfg_dead(LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::NoKdc))), "{e:?}");
}

#[test]
fn a_controller_not_in_the_saved_list_is_never_reached() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let e = Client::connect_kerberos(&server.url, "nia", PASSWORD_STR, "nia@example.org", None, &cfg_dead(LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::NoKdc))), "{e:?}");
    assert_eq!(kdc.as_requests(), 0, "the running but unsaved KDC was never contacted");
}

#[test]
fn a_refused_ticket_falls_back_to_ntlm_once_in_negocier_only() {
    let tap = crate::fakes::logs::tap(|l| l.contains("refused the Kerberos ticket"));
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| {
        k.refuse_ticket = true;
        k.offer_ntlm_too = true;
    });
    {
        let mut d = server.data.lock().unwrap();
        d.ntlm_as = Some(("EXAMPLE.ORG".to_string(), "tia".to_string()));
        d.ntlm_password = Some(PASSWORD_STR.to_string());
    }
    // Négocier: the ticket is refused, NTLM under Negotiate takes the sign-in, once.
    let c = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\tia", PASSWORD_STR, "tia@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
        .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(k.seen().refused, 1);
    assert_eq!(server.data.lock().unwrap().handshakes, 1, "NTLM took it");
    assert!(tap.lines().iter().any(|l| l.contains("NTLM under Negotiate")), "{:?}", tap.lines());
    // Kerberos only: no fallback, TicketRefused.
    let e = Client::connect_kerberos(&server.url, "vic", PASSWORD_STR, "vic@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::TicketRefused))), "{e:?}");
}

// ---- Tâche 6: the confirmation probe and Autodiscover in Kerberos.

fn trust_for(server: &crate::fakes::fake_ews::Server, email: &str) -> quatrelle_model::addr::trust::Trust {
    let acc = quatrelle_model::AccountConfig { email: email.into(), ..Default::default() };
    quatrelle_model::addr::trust::Trust::of(&acc, &[server.url.as_str()])
}

#[test]
fn adding_on_a_kerberos_only_server_stops_for_confirmation() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    crate::dns::TEST_SRVS
        .lock()
        .unwrap()
        .push(("_kerberos._tcp.example.org".to_string(), vec![("kdc1.example.org".to_string(), 88u16), ("kdc2.example.org".to_string(), 8800u16)]));
    let trust = trust_for(&server, "ana@example.org");
    let p = super::super::autodiscover::kerberos_proposal("ana@example.org", "ana", Some(&server.url), &trust);
    let p = p.expect("the server offers Negotiate");
    assert_eq!(p.realm, "EXAMPLE.ORG");
    assert_eq!(p.kdcs, vec!["kdc1.example.org".to_string(), "kdc2.example.org:8800".to_string()]);
    assert_eq!(kdc.as_requests(), 0, "nothing was sent to any KDC");
    assert!(
        server.data.lock().unwrap().authorizations.iter().all(|a| a.is_empty()),
        "no credential was sent: {:?}",
        server.data.lock().unwrap().authorizations
    );
    crate::dns::TEST_SRVS.lock().unwrap().pop();
}

#[test]
fn autodiscover_goes_on_in_kerberos_once_confirmed() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |_| {});
    let trust = trust_for(&server, "ana@example.org");
    let found = super::super::autodiscover::autodiscover_kerberos(
        "ana@example.org",
        "ana",
        PASSWORD_STR,
        Some(&server.url),
        None,
        &cfg(&kdc, LogonSecurity::Negotiate),
        &trust,
    )
    .unwrap();
    assert_eq!(found, server.url);
    assert_eq!(kdc.tgs_requests(), 1, "the Autodiscover sign-in was Kerberos");
    assert_eq!(k.seen().checked, 1);
}

#[test]
fn a_candidate_not_trusted_gets_no_ticket() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let acc = quatrelle_model::AccountConfig { email: "ana@example.org".into(), ..Default::default() };
    let trust = quatrelle_model::addr::trust::Trust::of(&acc, &[]);
    let p = super::super::autodiscover::kerberos_proposal("ana@example.org", "ana", Some(&server.url), &trust);
    assert!(p.is_none(), "127.0.0.1 is not a trusted site for example.org");
    assert!(server.data.lock().unwrap().authorizations.is_empty(), "the untrusted candidate was not asked at all");
    assert_eq!(kdc.as_requests(), 0);
}

#[test]
fn no_service_name_falls_back_to_ntlm_in_negocier() {
    // The realm doesn't know HTTP/<host>: in Négocier the sign-in falls back to NTLM.
    let kdc = FakeKdc::start(KdcMode::UnknownService);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    {
        let mut d = server.data.lock().unwrap();
        d.ntlm_as = Some(("EXAMPLE.ORG".to_string(), "sania".to_string()));
        d.ntlm_password = Some(PASSWORD_STR.to_string());
    }
    let c =
        Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\sania", PASSWORD_STR, "sania@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
            .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.tgs_requests(), 1, "the TGS was asked, and refused");
    assert_eq!(server.data.lock().unwrap().handshakes, 1, "NTLM took the sign-in");
    // Kerberos only: the same is a NoServiceName, never a fallback.
    let e = Client::connect_kerberos(&server.url, "sania", PASSWORD_STR, "sania@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::NoServiceName))), "{e:?}");
}

// ---- §4.4: the Négocier fallback also covers an unknown user and a clock skew.

#[test]
fn an_unknown_user_falls_back_to_ntlm_in_negocier() {
    let kdc = FakeKdc::start(KdcMode::UnknownClient);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    {
        let mut d = server.data.lock().unwrap();
        d.ntlm_as = Some(("EXAMPLE.ORG".to_string(), "paz".to_string()));
        d.ntlm_password = Some(PASSWORD_STR.to_string());
    }
    let c = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\paz", PASSWORD_STR, "paz@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
        .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(server.data.lock().unwrap().handshakes, 1, "NTLM took the sign-in");
    // Kerberos only: the same is an UnknownUser, never a fallback.
    let e = Client::connect_kerberos(&server.url, "quim", PASSWORD_STR, "quim@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::UnknownUser))), "{e:?}");
}

#[test]
fn a_clock_skew_falls_back_to_ntlm_in_negocier() {
    let kdc = FakeKdc::start(KdcMode::Skew);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    {
        let mut d = server.data.lock().unwrap();
        d.ntlm_as = Some(("EXAMPLE.ORG".to_string(), "rex".to_string()));
        d.ntlm_password = Some(PASSWORD_STR.to_string());
    }
    let c = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\rex", PASSWORD_STR, "rex@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
        .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(server.data.lock().unwrap().handshakes, 1, "NTLM took the sign-in");
    // Kerberos only: Skew, never a fallback.
    let e = Client::connect_kerberos(&server.url, "sol", PASSWORD_STR, "sol@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::Skew))), "{e:?}");
}

// ---- IPv6: a controller and a server on an IPv6 literal work end to end.

#[test]
fn an_ipv6_server_and_controller_sign_in_whole() {
    let kdc = FakeKdc::start_on_serving_any_service("[::1]:0", KdcMode::Normal);
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.kerberos = Some(KerberosOnly::new(kdc.service_key()));
    let server = serve_on(d, "[::1]:0");
    assert!(server.url.starts_with("http://[::1]:"), "the URL carries the brackets: {}", server.url);
    let kcfg =
        KerberosConfig { security: LogonSecurity::Negotiate, realm: REALM.into(), kdcs: vec![format!("[::1]:{}", kdc.port())], session: false };
    let c = Client::connect_kerberos(&server.url, "ana", PASSWORD_STR, "ana@example.org", None, &kcfg).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 2, "the AS pair went to the [::1] controller");
    assert_eq!(kdc.tgs_requests(), 1);
    assert_eq!(kdc.tgs_snames(), vec!["HTTP/::1".to_string()], "the SPN is the whole IPv6 address, no port, no truncation");
}

// ---- §4.5: an NTLM account on a server that offers only Negotiate is told it may want Kerberos.

#[test]
fn an_ntlm_account_on_a_negotiate_only_server_is_told_it_may_want_kerberos() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |k| k.refuse_ntlm = true);
    // No Kerberos settings on the account (NTLM): the server offers only Negotiate and refuses
    // NTLM even under the Negotiate name.
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let e = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "quinn@contoso.example").err();
    match e {
        Some(NetError::Auth(m)) => assert!(m.contains("may want Kerberos"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(kdc.as_requests(), 0, "no KDC was contacted");
}

// ---- Tour 3, H1: a « Kerberos only » account sends nothing to a server whose 401 offers no
// ---- Negotiate (no NTLM, no Basic); a Négocier account never gets Basic either.

#[test]
fn a_kerberos_only_account_sends_nothing_to_a_server_without_negotiate() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    // A server that offers only NTLM.
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.ntlm_only = true;
    let ntlm_server = serve(d);
    let e = Client::connect_kerberos(&ntlm_server.url, "ana", PASSWORD_STR, "ana@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    match &e {
        Some(NetError::Refused(m)) => assert!(m.contains("no Negotiate"), "{m}"),
        other => panic!("{other:?}"),
    }
    {
        let nd = ntlm_server.data.lock().unwrap();
        assert_eq!(nd.handshakes, 0, "no NTLM was sent");
        assert!(nd.authorizations.iter().all(|a| a.is_empty()), "no credential went out: {:?}", nd.authorizations);
    }
    assert_eq!(kdc.as_requests(), 0, "no KDC was contacted");
    // A server that offers only Basic.
    let mut d2 = Data::default();
    d2.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d2.basic = true;
    let basic_server = serve(d2);
    let e = Client::connect_kerberos(&basic_server.url, "ana", PASSWORD_STR, "ana@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(&e, Some(NetError::Refused(m)) if m.contains("no Negotiate")), "{e:?}");
    assert!(basic_server.data.lock().unwrap().authorizations.iter().all(|a| a.is_empty()), "no Basic password went out");
    assert_eq!(kdc.as_requests(), 0);
}

#[test]
fn a_negocier_account_never_gets_basic() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    // A Basic-only server: Négocier has no NTLM to fall back to, and never takes Basic.
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.basic = true;
    let server = serve(d);
    let e = Client::connect_kerberos(&server.url, "ana", PASSWORD_STR, "ana@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate)).err();
    assert!(matches!(&e, Some(NetError::Refused(m)) if m.contains("neither Negotiate nor NTLM")), "{e:?}");
    assert!(
        server.data.lock().unwrap().authorizations.iter().all(|a| a.is_empty()),
        "no Basic password went out: {:?}",
        server.data.lock().unwrap().authorizations
    );
    assert_eq!(kdc.as_requests(), 0);
    // The same account on an NTLM-only server still falls back to NTLM.
    let mut d2 = Data::default();
    d2.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d2.ntlm_only = true;
    let ntlm_server = serve(d2);
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect_kerberos(
        &ntlm_server.url,
        &user,
        crate::fakes::fake_ews::PASSWORD,
        "ned@contoso.example",
        None,
        &cfg(&kdc, LogonSecurity::Negotiate),
    )
    .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(ntlm_server.data.lock().unwrap().handshakes, 1, "NTLM took the sign-in");
    assert_eq!(kdc.as_requests(), 0, "no KDC was contacted");
}

// ---- Tour 3, M2: the kept connection is cut by the server; the next request of a Kerberos
// ---- account succeeds, and nothing goes to the KDC before the new connection's 401.

#[test]
fn a_kept_connection_cut_by_the_server_is_signed_in_again_after_the_new_401() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 2);
    // The server cuts the kept connection after answering.
    server.data.lock().unwrap().drop_kept = 1;
    c.call(GET_FOLDER).unwrap();
    // Per connection on the wire: no auth, then the token — the KDC was asked only after the
    // new connection's 401.
    let d = server.data.lock().unwrap();
    // On the new connection the requests went without auth before the token; the KDC was asked
    // only after its 401.
    assert_eq!(
        d.authorizations,
        vec![String::new(), "Negotiate".to_string(), String::new(), String::new(), "Negotiate".to_string()],
        "{:?}",
        d.authorizations
    );
    assert_eq!(kdc.as_requests(), 2, "the kept ticket made the token, after the new connection's 401 only");
    assert_eq!(kdc.tgs_requests(), 1);
}

// ---- Tour 4, M2: a learnt Kerberos scheme without a usable connection, and a 401 on a signed-in
// ---- connection, both redo the 401 -> token cycle; no token before the 401, no NTLM, no Basic.

#[test]
fn a_sibling_with_the_learnt_scheme_and_no_connection_signs_in_after_its_own_401() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 2);
    let s = c.sibling();
    s.call(GET_FOLDER).expect("the sibling signs in after its connection's 401, not TicketRefused");
    let d = server.data.lock().unwrap();
    // connect: no header, then the token; the kept connection's call: none (signed in); then the
    // case's own request without a header, and only after its 401 the token.
    assert_eq!(
        d.authorizations,
        vec![String::new(), "Negotiate".to_string(), String::new(), String::new(), "Negotiate".to_string()],
        "no token before the new connection's 401, and nothing but Negotiate: {:?}",
        d.authorizations
    );
    assert_eq!(d.handshakes, 2);
    assert_eq!(kdc.as_requests(), 2, "the kept ticket served, the KDC wasn't asked again");
}

#[test]
fn a_401_on_a_signed_in_kerberos_connection_signs_in_again_once() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).unwrap();
    c.call(GET_FOLDER).unwrap();
    // The server forgets the sign-in of the kept connection (the session expired).
    server.data.lock().unwrap().forget_sign_in = true;
    c.call(GET_FOLDER).expect("the connection signs in again after the 401, not TicketRefused");
    assert!(c.signed_in());
    let d = server.data.lock().unwrap();
    // connect: no header, then the token; the kept connection's call: none (signed in); then the
    // case's own request without a header, and only after its 401 the token.
    assert_eq!(
        d.authorizations,
        vec![String::new(), "Negotiate".to_string(), String::new(), String::new(), "Negotiate".to_string()],
        "{:?}",
        d.authorizations
    );
    assert_eq!(kdc.as_requests(), 2, "the kept ticket signed it in again");
}

// ---- Tour 3, M3: the shared.rs Autodiscover clients carry the account's Kerberos settings.

#[test]
fn shared_autodiscover_signs_in_with_kerberos_too() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |_| {});
    let c = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Kerberos).unwrap();
    assert_eq!(kdc.tgs_requests(), 1);
    // Autodiscover on the server's own origin, signed in the same way.
    let answer = c.ask_autodiscover("ana@example.org").unwrap();
    assert!(answer.contains("Autodiscover"), "{}", answer.chars().take(80).collect::<String>());
    assert_eq!(kdc.tgs_requests(), 1, "the Autodiscover client's sign-in was Kerberos too, from the kept ticket");
    assert_eq!(server.data.lock().unwrap().handshakes, 2);
}

// ---- Tour 3, B2: a non-success status after the ticket is not a signed-in connection.

#[test]
fn a_500_after_the_ticket_is_not_a_signed_in_connection() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| k.fail_after_ticket = true);
    let c = Client::new(&server.url, "ana", PASSWORD_STR, "ana@example.org").unwrap().with_kerberos(&cfg(&kdc, LogonSecurity::Kerberos));
    assert!(c.call(GET_FOLDER).is_err(), "the 500 is an error");
    assert_eq!(k.seen().checked, 1, "the AP-REQ was checked");
    assert!(!c.signed_in(), "a 500 does not sign the connection in, and the gate is not told the server took the password");
}

// ---- Tour 3, B3: a false AP-REP after a skew the client already corrected is a refused
// ---- ticket, not a stale KDC code — and the request is not resent in NTLM.

#[test]
fn a_false_ap_rep_after_a_skew_is_a_refused_ticket_not_a_resend() {
    // B3: a false AP-REP after the realm's answers is a refused ticket — never a fallback that
    // resends the request (which may already have been executed). Kerberos only, so no NTLM
    // is tried at all, and a user of its own so the guard is never in the way.
    let kdc = FakeKdc::start_serving_any_service(KdcMode::SkewOnce);
    let (server, k) = kerberos_server(&kdc, |k| {
        k.wrong_ap_rep = true;
        k.offer_ntlm_too = true;
    });
    let e = Client::connect_kerberos(&server.url, "skea", PASSWORD_STR, "skea@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).err();
    assert!(matches!(e, Some(NetError::Kerberos(_))), "{e:?}");
    assert_eq!(k.seen().checked, 1, "the AP-REQ was checked once");
    let d = server.data.lock().unwrap();
    assert_eq!(d.handshakes, 0, "no NTLM resend of the request");
    assert!(d.calls.len() <= 1, "the request was not resent: {:?}", d.calls);
}
