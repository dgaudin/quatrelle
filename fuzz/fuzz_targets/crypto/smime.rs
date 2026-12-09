// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! S/MIME as it arrives: CMS read as a signature (its content carried, or detached over the
//! tests' text) whose signer is then checked against the test authorities, ML-DSA's among
//! them; as encrypted mail, the recipients it names and opened with an RSA, an EC and an ML-KEM
//! test key (KEMRecipientInfo, RFC 9629); as a certificate, an authority's on P-256 among them
//! (as a server's TLS chain is read); as a `.p12` file. The same bytes as the private key a
//! `.p12` pairs with Pat's ML-DSA certificate (it signs) or ML-KEM one (it opens mail sent to
//! it).
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_smime::{self as smime, Identity};

/// What the test signatures cover: the smime crate's tests' text.
const BODY: &[u8] = b"Content-Type: text/plain; charset=utf-8\r\n\r\nHello Riley, the proof is approved.\r\n";
/// Mail Quatrelle encrypted to Pat's ML-KEM certificate and to Riley's RSA one.
const TO_PAT: &[u8] = include_bytes!("../../seeds/smime/to-pat-kem.der");
/// A time Pat's certificates are valid.
const NOW: i64 = 1_797_000_000;

/// The smime crate's test identities (password `secret`), opened once.
struct Keys {
    riley: Identity,
    zoe: Identity,
    pat: Identity,
    pat_kem: Identity,
}

fn keys() -> Option<&'static Keys> {
    static KEYS: std::sync::OnceLock<Option<Keys>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| {
        let read = |p12: &[u8]| smime::read_p12(p12, "secret").ok();
        Some(Keys {
            riley: read(include_bytes!("../../../crates/smime/testdata/riley-aes.p12"))?,
            zoe: read(include_bytes!("../../../crates/smime/testdata/zoe-aes.p12"))?,
            pat: read(include_bytes!("../../../crates/smime/testdata/pq-pat.p12"))?,
            pat_kem: read(include_bytes!("../../../crates/smime/testdata/pq-pat-kem.p12"))?,
        })
    })
    .as_ref()
}

/// Numbers that only have to be numbers: nothing made here is kept.
struct Counter(u64);

impl Counter {
    fn step(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0
    }
}

impl rand_core::TryRng for Counter {
    type Error = std::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(self.step() as u32)
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok(self.step())
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Self::Error> {
        for b in dest {
            *b = (self.step() >> 56) as u8;
        }
        Ok(())
    }
}

impl rand_core::TryCryptoRng for Counter {}

fuzz_target!(|input: &[u8]| {
    let _ = smime::carried(input);
    let _ = smime::certificates(input);
    let _ = smime::cert::info(input);
    let _ = smime::cert::encrypts_to(input);
    let _ = smime::cert::signs(input);
    let _ = smime::cert::p256_authority(input);
    let _ = smime::read_p12(input, "secret");
    let Some(k) = keys() else { return };
    let roots: Vec<Vec<u8>> = [&k.riley, &k.pat].iter().filter_map(|id| id.chain.last().cloned()).collect();
    for detached in [None, Some(BODY)] {
        if let Ok((signed, _)) = smime::verify(input, detached) {
            let _ = smime::cert::check(&signed.signer, &signed.certs, &roots, NOW, "pat@example.org");
        }
    }
    let mut rng = Counter(input.len() as u64);
    for id in [&k.riley, &k.zoe, &k.pat_kem] {
        let _ = smime::addressed_to(input, id.certificate());
        let _ = smime::decrypt(input, id, &mut rng);
    }
    // The bytes as the private key a `.p12` file holds for Pat's certificates.
    let holding = |id: &Identity| Identity { key: input.to_vec(), chain: id.chain.clone() };
    let _ = smime::sign(BODY, &holding(&k.pat), NOW, &mut rng);
    let _ = smime::decrypt(TO_PAT, &holding(&k.pat_kem), &mut rng);
});
