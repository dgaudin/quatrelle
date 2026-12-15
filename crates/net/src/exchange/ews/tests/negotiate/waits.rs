// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Kerberos sign-in lock seen from the clients: a wait that runs out is not a missing
//! controller (no NTLM fallback), and Autodiscover for another domain's address sends nothing
//! to that domain. Fabricated names only (`example.org`, `.invalid`).

use super::*;
use crate::exchange::kerberos::context::{hold_for_test, wait_for_test};
use std::io::{Read, Write};

/// M1: in Négocier, a client that waited for another of its identity's sign-ins and ran out of
/// time asks again later: no NTLM is sent (no password goes to the server), no controller asked.
#[test]
fn a_wait_that_runs_out_does_not_fall_back_to_ntlm() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    {
        let mut d = server.data.lock().unwrap();
        d.ntlm_as = Some((REALM.to_string(), "wex".to_string()));
        d.ntlm_password = Some(PASSWORD_STR.to_string());
    }
    let held = hold_for_test("wex@EXAMPLE.ORG").expect("another client of the identity holds the lock");
    wait_for_test(Duration::from_millis(150));
    let r = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\wex", PASSWORD_STR, "wex@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
        .and_then(|c| c.call(GET_FOLDER).map(|_| ()));
    assert!(matches!(r, Err(NetError::Later(_))), "{r:?}");
    assert_eq!(server.data.lock().unwrap().handshakes, 0, "the password went nowhere as NTLM");
    assert_eq!(kdc.as_requests(), 0, "no controller was asked");
    drop(held);
    // And once the other is done, the sign-in goes through Kerberos as usual.
    wait_for_test(Duration::from_secs(5));
    let c = Client::connect_kerberos(&server.url, "EXAMPLE.ORG\\wex", PASSWORD_STR, "wex@example.org", None, &cfg(&kdc, LogonSecurity::Negotiate))
        .unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(kdc.tgs_requests(), 1);
}

/// A server that answers every request `404` and counts the connections it takes.
fn refusing_origin() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/EWS/Exchange.asmx", l.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    (url, seen)
}

/// The Autodiscover question about an address of another domain goes to the server's own
/// origin only: nothing is dialled toward the other domain (it would carry the account's
/// credentials). The last error names where the last try went — the control, an address of the
/// account's own domain, shows the sensor sees a try elsewhere.
#[test]
fn autodiscover_for_another_domain_dials_nothing_there() {
    let (url, seen) = refusing_origin();
    let c = Client::new(&url, "ana", "a fabricated test password", "ana@corp.invalid").unwrap();
    // Control: the account's own domain is tried after the origin.
    let e = c.ask_autodiscover("bob@corp.invalid").unwrap_err().to_string();
    assert!(e.contains("corp.invalid"), "the domain's own addresses are tried: {e}");
    let tried = seen.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(tried, 1, "the origin, once");
    // Another domain: the origin only, and the error says so.
    let e = c.ask_autodiscover("bob@other.invalid").unwrap_err().to_string();
    assert!(!e.contains("other.invalid"), "nothing was dialled toward the other domain: {e}");
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), tried + 1, "the origin, once more");
}
