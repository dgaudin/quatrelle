// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! TLS 1.3's hybrid key exchange X25519MLKEM768 (group `0x11EC`,
//! draft-ietf-tls-ecdhe-mlkem): ML-KEM-768 (FIPS 203, RustCrypto's `ml-kem`, pure Rust) beside
//! *ring*'s X25519, so a connection recorded today can't be read once quantum computers break
//! X25519, and is never weaker than X25519 alone. The certificates and their checks don't change
//! ([`super::trust`]).
//!
//! The layout is the draft's, as rustls lays it out in its own aws-lc-rs provider: ML-KEM first,
//! X25519 second, in both shares and in the secret. The client's share is ML-KEM's encapsulation
//! key (1184 bytes) then its X25519 key (32); the server's is ML-KEM's ciphertext (1088) then its
//! X25519 key (32); the secret is ML-KEM's (32) then X25519's (32). The X25519 key is also offered
//! on its own in the first ClientHello ([`ActiveKeyExchange::hybrid_component`]), so a server
//! that doesn't know the hybrid picks X25519 without another round trip.
//!
//! Hostile here: the server's share. It has an exact length, or the handshake fails; a
//! ciphertext that doesn't decapsulate gives ML-KEM's implicit rejection (a secret the server
//! can't know, so the handshake fails at its Finished message), never a panic; an X25519 key of
//! low order is refused by *ring*. The ephemeral ML-KEM key is wiped when dropped, and the
//! secrets handed on are wiped by rustls.
//!
//! Every connection takes [`provider`]: IMAP, POP, ManageSieve and HTTPS (Exchange, Graph,
//! JMAP, DAV) through [`super::trust::client_config`], SMTP through lettre, which takes the
//! process's default provider, this one. The hybrid is offered first and never required.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ml_kem::{Ciphertext, Decapsulate, Encapsulate, Generate, KeyExport, MlKem768, TryKeyInit};
use rand_core::{TryCryptoRng, TryRng};
use rustls::client::{KeyShareSelection, KeyShareSelector, PostQuantumAndClassical};
use rustls::crypto::ring::kx_group::{SECP256R1, SECP384R1, X25519};
use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{CommonState, Error, NamedGroup, PeerMisbehaved, ProtocolVersion};
use zeroize::Zeroize;

type DecapsulationKey = ml_kem::DecapsulationKey<MlKem768>;
type EncapsulationKey = ml_kem::EncapsulationKey<MlKem768>;

/// ML-KEM-768's encapsulation key: the client's share starts with it.
pub const MLKEM768_KEY_LEN: usize = 1184;
/// ML-KEM-768's ciphertext: the server's share starts with it.
pub const MLKEM768_CIPHERTEXT_LEN: usize = 1088;
/// An X25519 key: both shares end with one.
pub const X25519_LEN: usize = 32;
/// The client's share, exactly.
pub const CLIENT_SHARE_LEN: usize = MLKEM768_KEY_LEN + X25519_LEN;
/// The server's share, exactly.
pub const SERVER_SHARE_LEN: usize = MLKEM768_CIPHERTEXT_LEN + X25519_LEN;

/// X25519MLKEM768, for TLS 1.3 only.
pub static X25519MLKEM768: &dyn SupportedKxGroup = &Hybrid;

/// Quatrelle's TLS provider: *ring*'s cipher suites, signatures and randomness, and the key
/// exchanges [`X25519MLKEM768`], X25519, P-256 and P-384, in that order (*ring*'s own list
/// puts P-384 first since rustls 0.23.48; X25519 comes right after the hybrid here, being its
/// half and the share sent beside it). The first ClientHello carries the hybrid's share and
/// X25519's: a server that takes neither (P-256 or P-384 only) asks for another share, one
/// round trip more. Made once, and made the process's default for lettre:
/// should another default have been set first, SMTP goes on without the hybrid, which the log
/// says.
pub fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| {
        // *ring*'s, deprecated since rustls 0.23.48 for lacking a post-quantum key exchange:
        // the one added here.
        #[allow(deprecated)]
        let ring = rustls::crypto::ring::default_provider();
        let ours = CryptoProvider { kx_groups: vec![X25519MLKEM768, X25519, SECP256R1, SECP384R1], ..ring };
        if let Err(other) = ours.clone().install_default()
            && other.kx_groups.first().map(|g| g.name()) != Some(NamedGroup::X25519MLKEM768)
        {
            log::warn!("TLS: another provider is the process's default; SMTP connections won't offer X25519MLKEM768");
        }
        Arc::new(ours)
    }))
}

/// The key shares a first ClientHello carries: rustls's choice (the hybrid and X25519, or only
/// the group the server took last time), with X25519 beside the hybrid each time. rustls 0.23.49
/// sends the hybrid alone to a server that took it before; one without it that answers for the
/// same name would then ask for another share, one round trip more, for a key that is the
/// hybrid's own half and costs nothing to send.
#[derive(Debug)]
pub(crate) struct WithX25519;

impl KeyShareSelector for WithX25519 {
    fn select_key_shares(&self, hint: Option<usize>, supported: &[&'static dyn SupportedKxGroup]) -> KeyShareSelection {
        let chosen = PostQuantumAndClassical.select_key_shares(hint, supported);
        let at = |name| supported.iter().position(|g| g.name() == name);
        match at(NamedGroup::X25519) {
            Some(x25519) if hint.is_some() && hint == at(NamedGroup::X25519MLKEM768) => chosen.with(x25519),
            _ => chosen,
        }
    }
}

/// What a connection negotiated, for the log: its version and its key exchange, such as
/// `TLS 1.3, X25519MLKEM768` (or `TLS 1.3, X25519` with a server without the hybrid).
pub fn negotiated(conn: &CommonState) -> String {
    let version = match conn.protocol_version() {
        Some(ProtocolVersion::TLSv1_3) => "TLS 1.3".to_string(),
        Some(ProtocolVersion::TLSv1_2) => "TLS 1.2".to_string(),
        Some(other) => format!("{other:?}"),
        None => "TLS".to_string(),
    };
    match conn.negotiated_key_exchange_group() {
        Some(group) => format!("{version}, {:?}", group.name()),
        None => version,
    }
}

/// How many servers' connections [`note`] logs at the Info level in a run: past that (picture
/// hosts a message names), Debug.
const NOTED_MAX: usize = 256;

/// Logs what the connection to `host` negotiated ([`negotiated`]): each server and outcome once
/// a run at the Info level, so the log says which servers took the hybrid without a line for
/// each of Exchange's or Graph's requests; the rest at the Debug level.
pub(crate) fn note(host: &str, conn: &CommonState) {
    static NOTED: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());
    let what = negotiated(conn);
    if first_time(&mut NOTED.lock().unwrap_or_else(PoisonError::into_inner), host, &what) {
        log::info!("{host}: {what}");
    } else {
        log::debug!("{host}: {what}");
    }
}

/// Whether `host` and `what` are new to `noted`, which keeps them, up to [`NOTED_MAX`].
fn first_time(noted: &mut BTreeSet<(String, String)>, host: &str, what: &str) -> bool {
    noted.len() < NOTED_MAX && noted.insert((host.to_string(), what.to_string()))
}

thread_local! {
    /// What the last hybrid offer made on this thread became: the hybrid, or X25519 alone.
    static TAKEN: Cell<Option<NamedGroup>> = const { Cell::new(None) };
}

/// Forgets what this thread's last hybrid offer became ([`taken`]), before a connection whose
/// handshake runs here and whose key exchange can't be asked otherwise: SMTP's, which lettre
/// keeps to itself.
pub(crate) fn forget_taken() {
    TAKEN.with(|t| t.set(None));
}

/// What the hybrid offered by this thread's last handshake became since [`forget_taken`]:
/// `X25519MLKEM768`, `X25519` (the server took the half sent beside it), or `None` (another
/// group, asked for by the server, or TLS 1.2's).
pub(crate) fn taken() -> Option<NamedGroup> {
    TAKEN.with(Cell::get)
}

/// The hybrid group.
#[derive(Debug)]
struct Hybrid;

impl SupportedKxGroup for Hybrid {
    /// The client's side: a fresh ML-KEM-768 key pair and a fresh X25519 one.
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let x25519 = X25519.start()?;
        let mlkem = <DecapsulationKey as Generate>::try_generate_from_rng(&mut getrandom::SysRng).map_err(|_| Error::FailedToGetRandomBytes)?;
        let share = [mlkem.encapsulation_key().to_bytes().as_slice(), x25519.pub_key()].concat();
        Ok(Box::new(Started { mlkem, x25519, share }))
    }

    /// The server's side (a test's server: Quatrelle is only ever the client), from the
    /// client's share: an ML-KEM encapsulation to its key and an X25519 exchange with its key.
    fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        let (key, x25519) = split(client_share, MLKEM768_KEY_LEN)?;
        let key = EncapsulationKey::new_from_slice(key).map_err(|_| invalid_share())?;
        let classical = X25519.start_and_complete(x25519)?;
        let mut rng = Noted::default();
        let (ciphertext, mut secret) = key.encapsulate_with_rng(&mut rng);
        if rng.failed {
            secret.zeroize();
            return Err(Error::FailedToGetRandomBytes);
        }
        let combined = [secret.as_slice(), classical.secret.secret_bytes()].concat();
        secret.zeroize();
        Ok(CompletedKeyExchange {
            group: NamedGroup::X25519MLKEM768,
            pub_key: [ciphertext.as_slice(), &classical.pub_key].concat(),
            secret: SharedSecret::from(combined),
        })
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    /// TLS 1.3 only: TLS 1.2's key exchange has no room for a KEM.
    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

/// The client's exchange, its share sent and the server's awaited.
struct Started {
    mlkem: DecapsulationKey,
    x25519: Box<dyn ActiveKeyExchange>,
    /// What was sent: ML-KEM's encapsulation key, then the X25519 key.
    share: Vec<u8>,
}

impl ActiveKeyExchange for Started {
    /// The server took the hybrid: its share is ML-KEM's ciphertext and its X25519 key.
    fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
        let (ciphertext, x25519) = split(peer_pub_key, MLKEM768_CIPHERTEXT_LEN)?;
        let ciphertext = Ciphertext::<MlKem768>::try_from(ciphertext).map_err(|_| invalid_share())?;
        let Started { mlkem, x25519: classical, .. } = *self;
        let classical = classical.complete(x25519)?;
        // Never an error: a ciphertext that isn't the server's honest one gives a secret derived
        // from it and the key's own random value instead (FIPS 203's implicit rejection).
        let mut secret = mlkem.decapsulate(&ciphertext);
        let combined = [secret.as_slice(), classical.secret_bytes()].concat();
        secret.zeroize();
        TAKEN.with(|t| t.set(Some(NamedGroup::X25519MLKEM768)));
        Ok(SharedSecret::from(combined))
    }

    /// The X25519 key, offered on its own as well.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((X25519.name(), self.x25519.pub_key()))
    }

    /// The server took X25519 alone: the ML-KEM key goes unused (and is wiped).
    fn complete_hybrid_component(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
        TAKEN.with(|t| t.set(Some(NamedGroup::X25519)));
        self.x25519.complete(peer_pub_key)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

/// A share's ML-KEM part (its first `mlkem_len` bytes) and its X25519 part, refused unless it
/// has exactly their length.
fn split(share: &[u8], mlkem_len: usize) -> Result<(&[u8], &[u8]), Error> {
    if share.len() != mlkem_len.saturating_add(X25519_LEN) {
        return Err(invalid_share());
    }
    share.split_at_checked(mlkem_len).ok_or_else(invalid_share)
}

fn invalid_share() -> Error {
    Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare)
}

/// The system's randomness for ML-KEM's encapsulation, whose interface takes no failure: a
/// failure is noted (the bytes asked for left zero), and the caller throws the result away.
#[derive(Default)]
struct Noted {
    failed: bool,
}

impl TryRng for Noted {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut b = [0u8; 4];
        self.try_fill_bytes(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut b = [0u8; 8];
        self.try_fill_bytes(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        if getrandom::fill(dst).is_err() {
            dst.fill(0);
            self.failed = true;
        }
        Ok(())
    }
}

impl TryCryptoRng for Noted {}

#[cfg(test)]
mod tests;
