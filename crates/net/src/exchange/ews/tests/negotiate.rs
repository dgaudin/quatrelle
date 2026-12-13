// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Kerberos sign-in under `Negotiate` ([`Scheme::Kerberos`]), over the fake EWS
//! and the fake KDC. Everything here is fabricated: the realm `EXAMPLE.ORG`, the user `ana`,
//! the fake KDC's `PASSWORD_STR` ("a fabricated test password, not a secret"), the hosts
//! `127.0.0.1` and `mail.example.org`. No secret is written anywhere.

use super::*;
use crate::exchange::kerberos::{KdcClient, KerberosContext};
use crate::fakes::fake_ews::{Data, FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, accept, binding_md5, serve};
use quatrelle_model::addr::kerberos::{KerberosConfig, KerberosProblem, LogonSecurity};
use std::time::Duration;

const REALM: &str = "EXAMPLE.ORG";
const GET_FOLDER: &str = "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>";

fn cfg(kdc: &FakeKdc, security: LogonSecurity) -> KerberosConfig {
    KerberosConfig { security, realm: REALM.into(), kdcs: vec![format!("127.0.0.1:{}", kdc.port())] }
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
    // A new client (another connection) signs in again, through the KDC.
    let c2 = connect(&server, &kdc, PASSWORD_STR, LogonSecurity::Negotiate).unwrap();
    c2.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.as_requests(), 4);
    assert_eq!(kdc.tgs_requests(), 2);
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
    let incomplete = KerberosConfig { security: LogonSecurity::Kerberos, realm: String::new(), kdcs: Vec::new() };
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
