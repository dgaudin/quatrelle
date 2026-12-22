// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use std::cell::Cell;
use std::sync::Arc;

use rustls::crypto::ring::kx_group::SECP256R1;
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::ServerName;
use rustls::version::{TLS12, TLS13};
use rustls::{ClientConfig, ClientConnection, ServerConfig, ServerConnection, SupportedProtocolVersion};

use super::*;
use crate::stream::trust::test_certs::{internal_ca, server, server_key};
use crate::stream::trust::{self, Distrusted};

/// *ring*'s provider with only `groups`.
fn ring_with(groups: Vec<&'static dyn SupportedKxGroup>) -> Arc<CryptoProvider> {
    // *ring*'s (deprecated since rustls 0.23.48 for lacking a post-quantum key exchange).
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    Arc::new(CryptoProvider { kx_groups: groups, ..ring })
}

/// `mail.corp.test` (signed by the internal CA), speaking `versions` and taking only `groups`.
fn server_taking(groups: Vec<&'static dyn SupportedKxGroup>, versions: &[&'static SupportedProtocolVersion]) -> Arc<ServerConfig> {
    let config = ServerConfig::builder_with_provider(ring_with(groups))
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![server()], server_key())
        .unwrap();
    Arc::new(config)
}

/// The configuration every connection takes ([`trust::client_config`]), the internal CA
/// trusted as if the system trusted it.
fn client() -> Arc<ClientConfig> {
    let none = Distrusted::new();
    trust::client_config(trust::root_store(&[internal_ca()], &none), Arc::new(none)).unwrap()
}

/// A handshake played in memory, flight by flight.
struct Played {
    client: ClientConnection,
    server: ServerConnection,
    /// How many times the client sent something: twice (its hello, then its Finished) when the
    /// server took a share it sent, three times when it asked for another (HelloRetryRequest).
    client_flights: usize,
    /// The server's first answer, as sent.
    first_answer: Vec<u8>,
}

/// `client` and `server` shake hands; `tamper` may change the server's first answer on its way.
/// The side that gave up, and why.
fn play(client: Arc<ClientConfig>, server: Arc<ServerConfig>, tamper: impl Fn(&mut Vec<u8>)) -> Result<Played, String> {
    let mut c = ClientConnection::new(client, ServerName::try_from("mail.corp.test").unwrap()).unwrap();
    let mut s = ServerConnection::new(server).unwrap();
    let (mut client_flights, mut first_answer) = (0, Vec::new());
    for _ in 0..8 {
        let mut wire = Vec::new();
        while c.wants_write() {
            c.write_tls(&mut wire).unwrap();
        }
        client_flights += usize::from(!wire.is_empty());
        let mut read = &wire[..];
        while !read.is_empty() {
            s.read_tls(&mut read).unwrap();
        }
        s.process_new_packets().map_err(|e| format!("server: {e}"))?;
        let mut wire = Vec::new();
        while s.wants_write() {
            s.write_tls(&mut wire).unwrap();
        }
        if first_answer.is_empty() && !wire.is_empty() {
            tamper(&mut wire);
            first_answer = wire.clone();
        }
        let mut read = &wire[..];
        while !read.is_empty() {
            c.read_tls(&mut read).unwrap();
        }
        c.process_new_packets().map_err(|e| format!("client: {e}"))?;
        if !c.is_handshaking() && !s.is_handshaking() {
            return Ok(Played { client: c, server: s, client_flights, first_answer });
        }
    }
    Err("the handshake didn't finish".into())
}

/// The random a HelloRetryRequest carries where a ServerHello's would be (RFC 8446 §4.1.3).
const RETRY_RANDOM: [u8; 32] = [
    0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91, 0xC2, 0xA2, 0x11, 0x16, 0x7A, 0xBB, 0x8C, 0x5E,
    0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C,
];

/// Whether the server's first answer asked for another share: a handshake record (22) whose
/// ServerHello (2) has [`RETRY_RANDOM`] for its random (after the record's 5 bytes, the
/// message's 4 and the version's 2).
fn asked_again(answer: &[u8]) -> bool {
    answer.first() == Some(&22) && answer.get(5) == Some(&2) && answer.get(11..43) == Some(&RETRY_RANDOM[..])
}

fn group(conn: &rustls::CommonState) -> Option<NamedGroup> {
    conn.negotiated_key_exchange_group().map(|g| g.name())
}

/// The client's share is ML-KEM's encapsulation key then its X25519 key, the X25519 key offered
/// alone too; the secret, against a server made of the two algorithms themselves, is ML-KEM's
/// then X25519's.
#[test]
fn the_shares_and_the_secret_are_laid_out_as_the_draft_says() {
    let client = X25519MLKEM768.start().unwrap();
    let share = client.pub_key().to_vec();
    assert_eq!((client.group(), share.len()), (NamedGroup::X25519MLKEM768, CLIENT_SHARE_LEN));
    assert_eq!(client.hybrid_component(), Some((NamedGroup::X25519, &share[MLKEM768_KEY_LEN..])));
    let key = EncapsulationKey::new_from_slice(&share[..MLKEM768_KEY_LEN]).unwrap();
    let (ciphertext, mlkem) = key.encapsulate_with_rng(&mut rand_core::UnwrapErr(getrandom::SysRng));
    let x25519 = X25519.start_and_complete(&share[MLKEM768_KEY_LEN..]).unwrap();
    let answer = [ciphertext.as_slice(), &x25519.pub_key].concat();
    assert_eq!(answer.len(), SERVER_SHARE_LEN);
    let secret = client.complete(&answer).unwrap();
    assert_eq!(secret.secret_bytes(), [mlkem.as_slice(), x25519.secret.secret_bytes()].concat());
}

/// The server's side agrees with the client's, for the hybrid and for X25519 alone.
#[test]
fn both_sides_agree_on_the_secret() {
    let client = X25519MLKEM768.start().unwrap();
    let server = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap();
    assert_eq!((server.group, server.pub_key.len()), (NamedGroup::X25519MLKEM768, SERVER_SHARE_LEN));
    let secret = client.complete(&server.pub_key).unwrap();
    assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
    assert_eq!(secret.secret_bytes().len(), 64);

    let client = X25519MLKEM768.start().unwrap();
    let (_, alone) = client.hybrid_component().unwrap();
    let server = X25519.start_and_complete(alone).unwrap();
    assert_eq!(client.complete_hybrid_component(&server.pub_key).unwrap().secret_bytes(), server.secret.secret_bytes());
}

/// A server's share one byte short or long, or of any other length, is refused as invalid.
#[test]
fn a_server_share_of_another_length_is_refused() {
    let client = X25519MLKEM768.start().unwrap();
    let good = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap().pub_key;
    let lengths =
        [0, 1, X25519_LEN, MLKEM768_CIPHERTEXT_LEN, SERVER_SHARE_LEN - 1, SERVER_SHARE_LEN + 1, CLIENT_SHARE_LEN, 2 * SERVER_SHARE_LEN, 65_535];
    for len in lengths {
        let share: Vec<u8> = good.iter().copied().cycle().take(len).collect();
        let got = X25519MLKEM768.start().unwrap().complete(&share).map(|_| ());
        assert_eq!(got, Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare)), "{len} bytes");
    }
}

/// The same for the client's share, on the server's side.
#[test]
fn a_client_share_of_another_length_is_refused() {
    let good = X25519MLKEM768.start().unwrap().pub_key().to_vec();
    for len in [0, 1, X25519_LEN, MLKEM768_KEY_LEN, CLIENT_SHARE_LEN - 1, CLIENT_SHARE_LEN + 1, SERVER_SHARE_LEN, 65_535] {
        let share: Vec<u8> = good.iter().copied().cycle().take(len).collect();
        let got = X25519MLKEM768.start_and_complete(&share).map(|_| ());
        assert_eq!(got, Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare)), "{len} bytes");
    }
}

/// A ciphertext changed on its way, or made of one byte over and over, decapsulates to another
/// secret (ML-KEM's implicit rejection): the handshake goes on to fail at the server's
/// Finished, never a panic. X25519's half still agrees. An X25519 key of zeros is refused.
#[test]
fn an_altered_ciphertext_gives_another_secret_and_never_a_panic() {
    let changes: [&dyn Fn(&mut [u8]); 6] = [
        &|s| s[0] ^= 1,
        &|s| s[1] ^= 0x80,
        &|s| s[MLKEM768_CIPHERTEXT_LEN / 2] ^= 1,
        &|s| s[MLKEM768_CIPHERTEXT_LEN - 1] ^= 1,
        &|s| s[..MLKEM768_CIPHERTEXT_LEN].fill(0),
        &|s| s[..MLKEM768_CIPHERTEXT_LEN].fill(0xFF),
    ];
    for (i, change) in changes.iter().enumerate() {
        let client = X25519MLKEM768.start().unwrap();
        let server = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap();
        let mut share = server.pub_key.clone();
        change(&mut share);
        let secret = client.complete(&share).unwrap();
        assert_ne!(secret.secret_bytes()[..32], server.secret.secret_bytes()[..32], "change {i}");
        assert_eq!(secret.secret_bytes()[32..], server.secret.secret_bytes()[32..], "change {i}");
    }
    let client = X25519MLKEM768.start().unwrap();
    let mut share = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap().pub_key;
    share[MLKEM768_CIPHERTEXT_LEN..].fill(0);
    assert!(client.complete(&share).is_err());
}

/// TLS 1.3 only.
#[test]
fn the_hybrid_is_for_tls_1_3_only() {
    assert!(X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_3));
    assert!(!X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_2));
}

/// Every connection's provider offers the hybrid first, then *ring*'s X25519, P-256 and P-384,
/// and it is the process's default, which lettre takes for SMTP.
#[test]
fn connections_offer_the_hybrid_first() {
    let names = |p: &CryptoProvider| p.kx_groups.iter().map(|g| g.name()).collect::<Vec<_>>();
    let ours = [NamedGroup::X25519MLKEM768, NamedGroup::X25519, NamedGroup::secp256r1, NamedGroup::secp384r1];
    assert_eq!(names(&provider()), ours);
    assert_eq!(names(&super::super::tls_config().unwrap().crypto_provider().clone()), ours);
    assert_eq!(CryptoProvider::get_default().map(|p| names(p)), Some(ours.to_vec()));
}

/// A server that takes only the hybrid gets it, in one round trip.
#[test]
fn a_server_taking_only_the_hybrid_gets_it() {
    let played = play(client(), server_taking(vec![X25519MLKEM768], &[&TLS13]), |_| {}).unwrap();
    assert_eq!(group(&played.client), Some(NamedGroup::X25519MLKEM768));
    assert_eq!(group(&played.server), Some(NamedGroup::X25519MLKEM768));
    assert_eq!(negotiated(&played.client), "TLS 1.3, X25519MLKEM768");
    assert!(!asked_again(&played.first_answer));
    assert_eq!(played.client_flights, 2);
}

/// A server that doesn't know the hybrid takes the X25519 key sent beside it, without asking
/// for another share: TLS 1.3 as TLS 1.2.
#[test]
fn a_server_without_the_hybrid_takes_x25519_without_asking_again() {
    let played = play(client(), server_taking(vec![X25519], &[&TLS13]), |_| {}).unwrap();
    assert_eq!(group(&played.client), Some(NamedGroup::X25519));
    assert_eq!(group(&played.server), Some(NamedGroup::X25519));
    assert_eq!(negotiated(&played.client), "TLS 1.3, X25519");
    assert!(!asked_again(&played.first_answer));
    assert_eq!(played.client_flights, 2);

    let played = play(client(), server_taking(vec![X25519], &[&TLS12]), |_| {}).unwrap();
    assert_eq!(negotiated(&played.client), "TLS 1.2, X25519");
}

/// A server known to take the hybrid is still sent the X25519 key beside it: behind a name that
/// several machines answer, one without the hybrid takes that key, with no other round trip.
#[test]
fn a_server_that_took_the_hybrid_is_still_offered_x25519() {
    let client = client();
    let first = play(client.clone(), server_taking(vec![X25519MLKEM768], &[&TLS13]), |_| {}).unwrap();
    assert_eq!(group(&first.client), Some(NamedGroup::X25519MLKEM768));
    let again = play(client, server_taking(vec![X25519], &[&TLS13]), |_| {}).unwrap();
    assert_eq!(group(&again.client), Some(NamedGroup::X25519));
    assert!(!asked_again(&again.first_answer), "asked for another share");
    assert_eq!(again.client_flights, 2);
}

/// The log names each server and what it negotiated once, and at most so many servers: a
/// message naming thousands of picture hosts doesn't grow the list.
#[test]
fn each_server_is_logged_once_and_only_so_many() {
    let mut noted = std::collections::BTreeSet::new();
    assert!(first_time(&mut noted, "mail.corp.test", "TLS 1.3, X25519MLKEM768"));
    assert!(!first_time(&mut noted, "mail.corp.test", "TLS 1.3, X25519MLKEM768"));
    assert!(first_time(&mut noted, "mail.corp.test", "TLS 1.3, X25519"));
    assert!(first_time(&mut noted, "ews.corp.test", "TLS 1.3, X25519"));
    for i in 0..1000 {
        first_time(&mut noted, &format!("picture-{i}.example"), "TLS 1.3, X25519");
    }
    assert_eq!(noted.len(), NOTED_MAX);
    assert!(!first_time(&mut noted, "late.example", "TLS 1.3, X25519"));
}

/// What the two tests above rule out, seen: a server that takes neither share asks for another
/// (HelloRetryRequest), and the client sends three times.
#[test]
fn a_server_wanting_another_group_asks_again() {
    let played = play(client(), server_taking(vec![SECP256R1], &[&TLS13]), |_| {}).unwrap();
    assert_eq!(group(&played.client), Some(NamedGroup::secp256r1));
    assert!(asked_again(&played.first_answer));
    assert_eq!(played.client_flights, 3);
}

/// A byte of the server's ciphertext changed on the wire: the handshake fails, on the client's
/// side, without a panic.
#[test]
fn a_handshake_whose_key_share_was_changed_fails() {
    let changed = Cell::new(false);
    let change = |wire: &mut Vec<u8>| {
        // The key share: its group (0x11EC) and its length (1120), then the ciphertext.
        if let Some(at) = wire.windows(4).position(|w| w == [0x11, 0xEC, 0x04, 0x60]) {
            wire[at + 4 + 10] ^= 1;
            changed.set(true);
        }
    };
    let refused = play(client(), server_taking(vec![X25519MLKEM768], &[&TLS13]), change).err().unwrap();
    assert!(changed.get());
    assert!(refused.starts_with("client: "), "{refused}");
}
