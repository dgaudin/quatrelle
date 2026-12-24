// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What File › Info is told of an account's connections, made to test servers here: each
//! listens on a port of its own, and each test watches it for an account of its own, so tests
//! running at once don't see each other's.

use std::io::Read as _;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;

use rustls::crypto::ring::kx_group::{SECP256R1, X25519};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::CertificateDer;
use rustls::{ServerConfig, ServerConnection};

use super::test_chains::{self, HOST};
use super::*;
use crate::stream::kx::X25519MLKEM768;
use crate::stream::trust::test_certs::server_key;

/// A port the system gives again was another test's server's: what that one showed, and whose it was,
/// say nothing of the next.
fn forget_port(port: u16) {
    let mut s = seen();
    s.shown.remove(&(HOST.to_string(), port));
    s.servers.values_mut().for_each(|of| of.retain(|(_, host, at)| host != HOST || *at != port));
}

/// A server for [`HOST`] on 127.0.0.1, sending `chain` and taking only `groups`, for one
/// connection; its port.
fn serve(chain: Vec<CertificateDer<'static>>, groups: Vec<&'static dyn SupportedKxGroup>) -> (u16, JoinHandle<()>) {
    // *ring*'s (deprecated since rustls 0.23.48 for lacking a post-quantum key exchange).
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    let provider = Arc::new(CryptoProvider { kx_groups: groups, ..ring });
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, server_key())
        .unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    forget_port(port);
    let h = std::thread::spawn(move || {
        let (mut sock, _) = l.accept().unwrap();
        let mut conn = ServerConnection::new(Arc::new(config)).unwrap();
        while conn.is_handshaking() {
            if conn.complete_io(&mut sock).is_err() {
                return;
            }
        }
        // Until the client hangs up.
        let _ = conn.complete_io(&mut sock);
        let _ = sock.read(&mut [0; 64]);
    });
    (port, h)
}

/// A connection to [`HOST`] at `port`, as an account's server is reached; trusted through the
/// tests' root ([`test_chains::root`]).
fn connect(port: u16) -> crate::Result<crate::stream::Stream> {
    if let Ok(mut hosts) = crate::stream::TEST_CA_FOR.lock()
        && !hosts.iter().any(|h| h == HOST)
    {
        hosts.push(HOST.to_string());
    }
    let sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    crate::stream::tls(sock, HOST)
}

/// `account` reaches [`HOST`] at the port of a server sending `chain` and taking `groups`:
/// what it's told afterwards, the connection having been made.
fn joined(account: &str, chain: Vec<CertificateDer<'static>>, groups: Vec<&'static dyn SupportedKxGroup>) -> (u16, Vec<ServerTls>) {
    let (port, h) = serve(chain, groups);
    watch(account, ServerRole::Imap, HOST, port);
    let made = connect(port);
    assert!(made.is_ok(), "{:?}", made.err());
    drop(made);
    h.join().unwrap();
    (port, news(account).unwrap_or_default())
}

fn one(port: u16, exchange: &str, post_quantum: bool, p256_authority: bool) -> Vec<ServerTls> {
    vec![ServerTls { role: ServerRole::Imap, host: HOST.into(), port, exchange: exchange.into(), post_quantum, p256_authority }]
}

/// A server that takes the hybrid: told as post-quantum, by name.
#[test]
fn the_hybrid_is_told_post_quantum() {
    let (port, told) = joined("seen-hybrid", test_chains::under_p384(), vec![X25519MLKEM768, X25519]);
    assert_eq!(told, one(port, "X25519MLKEM768", true, false));
}

/// A server that takes only X25519 (the half sent beside the hybrid), or only P-256 (asked for
/// again): told as classic, by name.
#[test]
fn a_classic_exchange_is_told_classic() {
    let (port, told) = joined("seen-x25519", test_chains::under_p384(), vec![X25519]);
    assert_eq!(told, one(port, "X25519", false, false));
    let (port, told) = joined("seen-p256-kx", test_chains::under_rsa(), vec![SECP256R1]);
    assert_eq!(told, one(port, "P-256", false, false));
}

/// An authority on P-256 in the chain is told, and the connection is made all the same.
#[test]
fn an_authority_on_p256_is_told_and_the_connection_made() {
    let (port, told) = joined("seen-p256-ca", test_chains::under_p256(), vec![X25519MLKEM768]);
    assert_eq!(told, one(port, "X25519MLKEM768", true, true));
}

/// Authorities on P-384 or RSA say nothing.
#[test]
fn authorities_on_p384_or_rsa_say_nothing() {
    let (port, told) = joined("seen-p384-ca", test_chains::under_p384(), vec![X25519MLKEM768]);
    assert_eq!(told, one(port, "X25519MLKEM768", true, false));
    let (port, told) = joined("seen-rsa-ca", test_chains::under_rsa(), vec![X25519MLKEM768]);
    assert_eq!(told, one(port, "X25519MLKEM768", true, false));
}

/// A certificate in the chain that can't be read says nothing, and breaks nothing: the server's
/// authority comes after it, and the connection is made.
#[test]
fn a_certificate_that_cant_be_read_says_nothing() {
    let mut chain = test_chains::under_p384();
    chain.insert(1, CertificateDer::from(vec![0x30, 0x82, 0xFF, 0xFF, 1, 2, 3]));
    let (port, told) = joined("seen-unreadable", chain, vec![X25519MLKEM768]);
    assert_eq!(told, one(port, "X25519MLKEM768", true, false));
    // Read as they come: nothing, or nothing whole.
    for junk in [vec![], vec![0u8; 3], vec![0x30, 0x80], vec![0xFF; 40_000]] {
        assert!(!shown(None, vec![junk.clone()]).p256_authority, "{} bytes", junk.len());
    }
}

/// A connection to a host no account names (a picture's) isn't kept, and tells no account
/// anything; one an account names is told once, then again only when it changed.
#[test]
fn only_an_accounts_own_servers_are_told_once() {
    let (port, h) = serve(test_chains::under_p384(), vec![X25519MLKEM768]);
    assert!(connect(port).is_ok());
    h.join().unwrap();
    assert!(!seen().shown.contains_key(&(HOST.to_string(), port)), "not one of an account's servers");
    // Named now, and joined: told once.
    let (port, h) = serve(test_chains::under_p384(), vec![X25519]);
    watch("seen-once", ServerRole::Smtp, HOST, port);
    assert_eq!(news("seen-once"), None, "nothing joined yet: nothing to tell");
    assert!(connect(port).is_ok());
    h.join().unwrap();
    assert_eq!(news("seen-once").map(|t| t.len()), Some(1));
    assert_eq!(news("seen-once"), None, "told already");
    // The same server, now showing something else: told again.
    keep((HOST.to_string(), port), shown(Some(NamedGroup::X25519MLKEM768), Vec::new()));
    assert_eq!(news("seen-once").map(|t| t.iter().map(|s| s.post_quantum).collect::<Vec<_>>()), Some(vec![true]));
    // Forgotten with the account.
    forget("seen-once");
    assert_eq!(news("seen-once"), None);
}

/// The servers an account's settings name: IMAP, ManageSieve beside it and SMTP; POP and SMTP;
/// the web address of an API account, not `autodiscover` (what it finds is watched as it's
/// found), nor one in the clear.
#[test]
fn the_servers_an_account_names() {
    use quatrelle_model::{Security, ServerConfig};
    let server = |host: &str, port| ServerConfig { host: host.into(), port, security: Security::Tls };
    let imap = AccountConfig { imap: server("Imap.Example.org.", 993), smtp: server("smtp.example.org", 465), ..Default::default() };
    assert_eq!(
        named(&imap, 4190).into_iter().map(|(r, h, p)| (r, name(&h), p)).collect::<Vec<_>>(),
        vec![
            (ServerRole::Imap, "imap.example.org".into(), 993),
            (ServerRole::Sieve, "imap.example.org".into(), 4190),
            (ServerRole::Smtp, "smtp.example.org".into(), 465)
        ]
    );
    let pop = AccountConfig { pop: Some(server("pop.example.org", 995)), ..imap.clone() };
    assert_eq!(named(&pop, 4190).into_iter().map(|(r, _, p)| (r, p)).collect::<Vec<_>>(), vec![(ServerRole::Pop, 995), (ServerRole::Smtp, 465)]);
    let ews = AccountConfig { ews: Some(quatrelle_model::EWS_AUTODISCOVER.into()), ..imap.clone() };
    assert_eq!(named(&ews, 4190), Vec::new());
    let ews = AccountConfig { ews: Some("https://ews.example.org/EWS/Exchange.asmx".into()), ..imap.clone() };
    assert_eq!(named(&ews, 4190), vec![(ServerRole::Ews, "ews.example.org".into(), 443)]);
    let jmap = AccountConfig { jmap: Some("http://jmap.example.org/".into()), ..imap };
    assert_eq!(named(&jmap, 4190), Vec::new(), "in the clear");
}

/// So many servers an account, so many accounts, at most; names kept short.
#[test]
fn what_is_kept_is_bounded() {
    for port in 0..(SERVERS_TOLD_MAX as u16 + 5) {
        watch("seen-many", ServerRole::Dav, "dav.example.org", port);
    }
    assert_eq!(seen().servers.get("seen-many").map(BTreeSet::len), Some(SERVERS_TOLD_MAX));
    forget("seen-many");
    assert_eq!(name(&"a".repeat(1000)).len(), HOST_MAX);
    watch("seen-empty", ServerRole::Imap, " . ", 993);
    assert!(!seen().servers.contains_key("seen-empty"), "no name, nothing watched");
}
