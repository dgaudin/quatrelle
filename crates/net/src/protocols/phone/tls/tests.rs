// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of whom a connection is made with: the certificate given and no other, an authority's for
//! its own names, and nothing that only looks like either.

use super::*;
use crate::phones::cucm::{self, Cucm, HOST, Manners};
use crate::stream::trust::test_certs;

fn go(server: &Cucm, host: &str, trust: &Trust, own: Option<&Own>) -> (Shown, Result<Connection, Lost>) {
    let sock = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    open(sock, host, trust, own, Instant::now() + Duration::from_secs(20))
}

fn pinned(der: &[u8]) -> Trust {
    Trust::Given(vec![CertificateDer::from(der.to_vec())])
}

fn made(name: &str, days: u32, now: i64) -> quatrelle_smime::Identity {
    quatrelle_smime::made::self_signed(name, days, now, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap()
}

fn with(id: &quatrelle_smime::Identity) -> Cucm {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(id.key.clone()));
    cucm::serve_as(Manners::default(), vec![CertificateDer::from(id.certificate().to_vec())], key)
}

#[test]
fn the_certificate_given_is_recognised_whatever_the_name() {
    for tls12 in [true, false] {
        let server = cucm::serve(Manners { tls12, ..Manners::default() });
        let (shown, conn) = go(&server, HOST, &pinned(&server.certificate), None);
        assert!(conn.is_ok() && shown.recognised() && shown.verdict == Verdict::Same { named: true });
        assert_eq!(shown.version, Some(if tls12 { "TLS 1.2" } else { "TLS 1.3" }));
        assert!(shown.cipher.unwrap().starts_with("TLS_") && shown.chain == [server.certificate.clone()] && !shown.asks);
        for other in ["other.example", "127.0.0.1"] {
            let (shown, conn) = go(&server, other, &pinned(&server.certificate), None);
            assert!(conn.is_ok() && shown.verdict == Verdict::Same { named: false }, "{other}");
        }
    }
}

#[test]
fn a_certificate_nobody_gave_is_refused_and_still_shown() {
    let server = cucm::serve(Manners::default());
    // Same name, same usages, another key.
    let twin = made(HOST, 30, crate::worker::now());
    for trust in [Trust::Usual, pinned(twin.certificate())] {
        let (shown, conn) = go(&server, HOST, &trust, None);
        assert_eq!(conn.err(), Some(Lost::Certificate));
        assert!(matches!(shown.verdict, Verdict::Refused(_)), "{:?}", shown.verdict);
        assert_eq!(shown.chain.as_slice(), std::slice::from_ref(&server.certificate));
        assert_eq!(shown.version, Some("TLS 1.2"));
    }
    assert!(server.told.lock().unwrap().bytes.is_empty());
}

/// Whoever holds a copy of the certificate, but not its key.
#[test]
fn a_copy_of_the_certificate_isnt_enough() {
    #[derive(Debug)]
    struct Copied(Arc<CertifiedKey>);
    impl rustls::server::ResolvesServerCert for Copied {
        fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
            Some(self.0.clone())
        }
    }
    let real = made(HOST, 30, crate::worker::now());
    let thief = made(HOST, 30, crate::worker::now());
    let key = kx::provider().key_provider.load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(thief.key.clone()))).unwrap();
    let copied = Arc::new(CertifiedKey::new(vec![CertificateDer::from(real.certificate().to_vec())], key));
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let config = rustls::ServerConfig::builder_with_provider(kx::provider())
            .with_protocol_versions(&[version])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Copied(copied.clone())));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            while tls.is_handshaking() {
                if tls.complete_io(&mut sock).is_err() {
                    return false;
                }
            }
            true
        });
        let sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (shown, conn) = open(sock, HOST, &pinned(real.certificate()), None, Instant::now() + Duration::from_secs(20));
        assert!(conn.is_err() && shown.verdict == Verdict::Same { named: true } && !shown.recognised());
        drop(conn);
        let _ = server.join().unwrap();
    }
}

#[test]
fn the_certificate_given_is_refused_out_of_date() {
    let now = crate::worker::now();
    for (from, days, problem) in [(now - 40 * 86_400, 30, Problem::Expired), (now + 10 * 86_400, 30, Problem::NotYet)] {
        let id = made(HOST, days, from);
        let server = with(&id);
        let (shown, conn) = go(&server, HOST, &pinned(id.certificate()), None);
        assert_eq!((shown.verdict, conn.err()), (Verdict::Refused(problem), Some(Lost::Certificate)));
    }
}

#[test]
fn an_authority_given_vouches_for_the_names_it_signed() {
    let server = cucm::serve_as(Manners::default(), vec![test_certs::server()], test_certs::server_key());
    let authority = Trust::Given(vec![test_certs::internal_ca()]);
    let (shown, conn) = go(&server, "mail.corp.test", &authority, None);
    assert!(conn.is_ok() && shown.verdict == Verdict::Vouched);
    let (shown, conn) = go(&server, HOST, &authority, None);
    assert_eq!((shown.verdict, conn.err()), (Verdict::Refused(Problem::Name), Some(Lost::Certificate)));
    let (shown, _) = go(&server, "mail.corp.test", &Trust::Usual, None);
    assert_eq!(shown.verdict, Verdict::Refused(Problem::Unknown));
    // The usual roots aren't trusted besides what is given, nor the other way round.
    let (shown, _) = go(&server, "mail.corp.test", &pinned(made(HOST, 30, crate::worker::now()).certificate()), None);
    assert_eq!(shown.verdict, Verdict::Refused(Problem::Unknown));
}

#[test]
fn our_certificate_is_shown_only_when_asked_and_its_refusal_told() {
    let ours = made("quatrelle-phone.example", 30, crate::worker::now());
    let own = Own::new(ours.certificate().to_vec(), &ours.key).unwrap();
    for tls12 in [true, false] {
        let end = |server: &Cucm, own: Option<&Own>| {
            let (shown, conn) = go(server, HOST, &pinned(&server.certificate), own);
            assert!(shown.asks);
            match conn {
                Err(l) => Some(l),
                // TLS 1.3 says it after the handshake.
                Ok(mut c) => (0..10).find_map(|_| match c.wait() {
                    Came::End(l) => Some(l),
                    _ => None,
                }),
            }
        };
        let knows = cucm::serve(Manners { tls12, knows: Some(ours.certificate().to_vec()), ..Manners::default() });
        assert_eq!(end(&knows, Some(&own)), None);
        assert!(matches!(end(&knows, None), Some(Lost::Alert(_))), "none given");
        let other =
            cucm::serve(Manners { tls12, knows: Some(made("x.example", 30, crate::worker::now()).certificate().to_vec()), ..Manners::default() });
        assert_eq!(end(&other, Some(&own)), Some(Lost::Alert(AlertDescription::UnknownCA)));
    }
}

/// It refuses our certificate and leaves while the rest is still being sent.
#[test]
fn why_a_server_hangs_up_is_read_when_it_no_longer_listens() {
    struct Gone(&'static [u8]);
    impl Read for Gone {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            self.0.read(to)
        }
    }
    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for (said, why) in
        [(&[21, 3, 3, 0, 2, 2, 48][..], Lost::Alert(AlertDescription::UnknownCA)), (&[21, 3][..], Lost::Closed), (&[][..], Lost::Closed)]
    {
        let mut tls = client(HOST, &Trust::Usual, None, &Arc::default()).unwrap();
        assert_eq!(lost(&handshake(&mut tls, &mut Gone(said)).unwrap_err()), why);
    }
}

#[test]
fn a_file_of_certificates_is_read_in_pem_or_der() {
    let id = made(HOST, 30, crate::worker::now());
    let pem = quatrelle_smime::made::pem(id.certificate()).unwrap();
    let count = |f: &[u8]| Trust::given(f).map(|t| if let Trust::Given(c) = t { c.len() } else { 0 });
    assert_eq!(count(id.certificate()), Ok(1));
    assert_eq!(count(pem.as_bytes()), Ok(1));
    assert_eq!(count(format!("a note before\r\n{pem}{pem}").as_bytes()), Ok(2));
    for bad in
        [&b""[..], b"zq", b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n", quatrelle_smime::made::key_pem(&id.key).as_bytes()]
    {
        assert!(count(bad).is_err());
    }
    assert!(count(&vec![b'x'; TRUST_MAX + 1]).unwrap_err().contains("too large"));
}

#[test]
fn a_server_that_says_nothing_or_no_tls_ends_in_time() {
    for says in [&b""[..], b"SIP/2.0 400 Bad Request\r\n\r\n"] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let sock = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut theirs, _) = listener.accept().unwrap();
        theirs.write_all(says).unwrap();
        let start = Instant::now();
        let (shown, conn) = open(sock, HOST, &Trust::Usual, None, start + Duration::from_secs(1));
        assert_eq!(conn.err(), Some(if says.is_empty() { Lost::Late } else { Lost::NotTls }));
        assert!(shown.verdict == Verdict::None && start.elapsed() < Duration::from_secs(10));
    }
}
