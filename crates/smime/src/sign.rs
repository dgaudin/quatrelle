// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Signatures: `SignedData` (RFC 5652 §5) as S/MIME uses it (RFC 8551 §2.5, §3.5).
//!
//! What's signed is the DER of the signed attributes, never the content directly: the content's
//! digest is one of them. A signature without signed attributes is refused, and so is one whose
//! content-type attribute doesn't match the content, since a signature over attributes could
//! otherwise be passed off as one over some other content (Kopp et al. 2023).
//!
//! ML-DSA signs the attributes as they are, without a digest of its own (RFC 9882 §3.3): the
//! content's digest is one it's strong enough for (SHA-2 or SHAKE256), and an
//! algorithm-protection attribute, when there's one, names the algorithms the signer did use.

use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{CertificateSet, DigestAlgorithmIdentifiers, EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos};
use der::asn1::{ObjectIdentifier, OctetString, SetOfVec};
use der::{Any, Decode, DerOrd as _, Encode, Reader as _, Tag, TagNumber};
use spki::AlgorithmIdentifierOwned;
use std::cmp::Ordering;
use x509_cert::Certificate;
use x509_cert::attr::Attribute;

use crate::cert::{self, Hash};
use crate::mldsa;
use crate::{Error, Identity, der_of, oids};

/// The most signers a signature may name (mail has one, seldom two), and the most certificates
/// read from one (a chain is a few long).
pub const SIGNERS_MAX: usize = 8;
pub const CERTS_MAX: usize = 64;

/// A signature that holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signed {
    /// The signer's certificate, as the signature carried it.
    pub signer: Vec<u8>,
    /// Every certificate the signature carried (the signer's among them), as it carried them:
    /// the chain to check it with, and what to encrypt to the signer with.
    pub certs: Vec<Vec<u8>>,
    /// When the signer's program says it signed (Unix seconds).
    pub signed_at: Option<i64>,
    /// The content encryption the signer says it reads (SMIMECapabilities), in its order.
    pub reads: Vec<ObjectIdentifier>,
    /// Why it no longer proves much, though it holds (empty: it does).
    pub weak: Vec<Weakness>,
}

/// Why a signature that holds no longer proves much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weakness {
    /// Its digest is SHA-1: the content's, or the one the signature is made over.
    Sha1,
    /// It was made with an RSA key of this many bits, under [`cert::RSA_MIN_BITS`].
    ShortKey(usize),
}

impl Signed {
    /// Whether the signer reads AES-GCM (so mail to them can be authenticated).
    pub fn reads_gcm(&self) -> bool {
        self.reads.iter().any(|o| *o == oids::AES256_GCM || *o == oids::AES128_GCM)
    }
}

/// What a signer's content is hashed with: SHA-1 to SHA-512, or SHAKE256 (512 bits) under
/// ML-DSA (RFC 8702 §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Digest {
    Sha(Hash),
    Shake256,
}

impl Digest {
    /// The digest `oid` names, for a signer whose key is ML-DSA of `level` (`None`: RSA or EC):
    /// one strong enough for it.
    fn of(oid: &ObjectIdentifier, level: Option<mldsa::Level>) -> Option<Digest> {
        match level {
            None => Hash::from_oid(oid).map(Digest::Sha),
            Some(l) if !l.suits(oid) => None,
            Some(_) if *oid == oids::SHAKE256 => Some(Digest::Shake256),
            Some(_) => Hash::from_oid(oid).map(Digest::Sha),
        }
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        use shake::{ExtendableOutput as _, Update as _, XofReader as _};
        match self {
            Digest::Sha(h) => h.digest(data),
            Digest::Shake256 => {
                let mut h = shake::Shake256::default();
                h.update(data);
                let mut out = vec![0u8; 64];
                h.finalize_xof().read(&mut out);
                out
            }
        }
    }

    /// The digest an RSA or ECDSA signature names (they're never over SHAKE256 here).
    fn sha(self) -> Option<Hash> {
        match self {
            Digest::Sha(h) => Some(h),
            Digest::Shake256 => None,
        }
    }
}

/// RFC 6211 §2: the algorithms a signer used, among the attributes it signs.
#[derive(Clone, Debug, Eq, PartialEq, der::Sequence)]
struct AlgorithmProtection {
    digest_algorithm: AlgorithmIdentifierOwned,
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    signature_algorithm: Option<AlgorithmIdentifierOwned>,
    #[asn1(context_specific = "2", tag_mode = "IMPLICIT", optional = "true")]
    mac_algorithm: Option<AlgorithmIdentifierOwned>,
}

/// Whether `si`'s algorithms are those its signed attributes `attrs` name, when they name them
/// (RFC 6211 §3.1): one attribute, one value, the same digest and signature algorithms.
fn protected(attrs: &SetOfVec<Attribute>, si: &SignerInfo) -> bool {
    if !attrs.iter().any(|a| a.oid == oids::CMS_ALGORITHM_PROTECTION) {
        return true;
    }
    let Some(p) = single(attrs, oids::CMS_ALGORITHM_PROTECTION).and_then(|v| v.decode_as::<AlgorithmProtection>().ok()) else { return false };
    p.mac_algorithm.is_none()
        && p.digest_algorithm.oid == si.digest_alg.oid
        && p.signature_algorithm.is_some_and(|a| a.oid == si.signature_algorithm.oid)
}

fn any(v: &impl Encode) -> Result<Any, Error> {
    let der = v.to_der().map_err(|_| Error::Malformed("can't be written"))?;
    Any::from_der(&der).map_err(|_| Error::Malformed("can't be written"))
}

fn attribute(oid: ObjectIdentifier, value: Any) -> Result<Attribute, Error> {
    let mut values = SetOfVec::new();
    values.insert(value).map_err(|_| Error::Malformed("can't be written"))?;
    Ok(Attribute { oid, values })
}

fn algorithm(oid: ObjectIdentifier) -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned { oid, parameters: None }
}

/// What Quatrelle reads, best first, as SMIMECapabilities says it (RFC 8551 §2.5.2).
fn capabilities() -> Vec<AlgorithmIdentifierOwned> {
    [oids::AES256_GCM, oids::AES128_GCM, oids::AES256_CBC, oids::AES128_CBC].into_iter().map(algorithm).collect()
}

/// A time as a signing-time attribute: UTCTime through 2049, GeneralizedTime after (RFC 5652
/// §11.3).
fn signing_time(unix: i64) -> Result<Any, Error> {
    let secs = u64::try_from(unix.max(0)).unwrap_or(0);
    let dt = der::DateTime::from_unix_duration(std::time::Duration::from_secs(secs)).map_err(|_| Error::Malformed("the time can't be written"))?;
    let t = if dt.year() < 2050 {
        x509_cert::time::Time::UtcTime(der::asn1::UtcTime::from_date_time(dt).map_err(|_| Error::Malformed("the time can't be written"))?)
    } else {
        x509_cert::time::Time::GeneralTime(der::asn1::GeneralizedTime::from_date_time(dt))
    };
    any(&t)
}

/// A detached signature (`ContentInfo` of `SignedData`, DER) over `content` (the MIME part
/// exactly as it will be sent) by `id`, signed at `now`. The chain goes with it, its root left
/// out, so a reader can check it and later encrypt to the signer.
pub fn sign(content: &[u8], id: &Identity, now: i64, rng: &mut impl rand_core::CryptoRng) -> Result<Vec<u8>, Error> {
    sign_with(content, &id.chain, &mut crate::key::Software { key: &id.key, rng }, now)
}

/// [`sign`] with a key held elsewhere (a smart card, the system's keychain): `chain` is its
/// certificate first, then the ones that issued it.
pub fn sign_with(content: &[u8], chain: &[Vec<u8>], key: &mut dyn crate::PrivateKey, now: i64) -> Result<Vec<u8>, Error> {
    let leaf = cert::parse(chain.first().map(Vec::as_slice).unwrap_or_default())?;
    let spki = leaf.tbs_certificate().subject_public_key_info();
    let kind = spki.algorithm.oid;
    // ML-DSA: SHA-512, which every parameter set takes and every reader has (RFC 9882 §3.3).
    let level = mldsa::Level::of(&kind);
    let (hash, digest_oid) = if level.is_some() { (Hash::Sha512, oids::SHA512) } else { (Hash::Sha256, oids::SHA256) };
    let digest = hash.digest(content);
    let mut attrs = SetOfVec::new();
    let put = |set: &mut SetOfVec<Attribute>, a: Attribute| set.insert(a).map_err(|_| Error::Malformed("can't be written"));
    put(&mut attrs, attribute(oids::CONTENT_TYPE, any(&oids::DATA)?)?)?;
    put(&mut attrs, attribute(oids::SIGNING_TIME, signing_time(now)?)?)?;
    put(&mut attrs, attribute(oids::MESSAGE_DIGEST, any(&OctetString::new(digest).map_err(|_| Error::Malformed("can't be written"))?)?)?)?;
    put(&mut attrs, attribute(oids::SMIME_CAPABILITIES, any(&capabilities())?)?)?;
    if let Some(level) = level {
        // What was used, signed with it (RFC 9882 §4: SHOULD, RFC 6211).
        let named =
            AlgorithmProtection { digest_algorithm: algorithm(digest_oid), signature_algorithm: Some(algorithm(level.oid())), mac_algorithm: None };
        put(&mut attrs, attribute(oids::CMS_ALGORITHM_PROTECTION, any(&named)?)?)?;
    }
    let signed_bytes = attrs.to_der().map_err(|_| Error::Malformed("can't be written"))?;
    let (signature_alg, signature) = if let Some(level) = level {
        // Over the signed attributes themselves, and checked before it goes: a key that isn't
        // the certificate's signs nothing anyone could check.
        let alg = algorithm(level.oid());
        let signature = key.sign_message(&signed_bytes)?;
        if !mldsa::holds(spki, &alg, &signed_bytes, &signature) {
            return Err(Error::Malformed("the private key doesn't go with the certificate"));
        }
        (alg, signature)
    } else {
        let to_sign = Hash::Sha256.digest(&signed_bytes);
        let alg = if kind == oids::RSA_ENCRYPTION {
            // `rsaEncryption` with NULL parameters: what every reader expects in CMS.
            AlgorithmIdentifierOwned { oid: oids::RSA_ENCRYPTION, parameters: Some(Any::null()) }
        } else if kind == oids::EC_PUBLIC_KEY {
            algorithm(oids::ECDSA_WITH_SHA256)
        } else {
            return Err(Error::Unsupported("signing with this kind of key".into()));
        };
        (alg, key.sign_sha256(&to_sign)?)
    };
    let signer = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: leaf.tbs_certificate().issuer().clone(),
            serial_number: leaf.tbs_certificate().serial_number().clone(),
        }),
        digest_alg: algorithm(digest_oid),
        signed_attrs: Some(attrs),
        signature_algorithm: signature_alg,
        signature: OctetString::new(signature).map_err(|_| Error::Malformed("can't be written"))?,
        unsigned_attrs: None,
    };
    let mut digests = SetOfVec::new();
    digests.insert(algorithm(digest_oid)).map_err(|_| Error::Malformed("can't be written"))?;
    // Each certificate as it was kept, the bytes its issuer signed: decoded and written again,
    // some aren't those ([`carried_certs`]).
    let mut certs: Vec<&[u8]> = Vec::new();
    for d in chain {
        let c = Certificate::from_der(d).map_err(|_| Error::Malformed("a certificate can't be read"))?;
        // The root is the reader's to have; sending it proves nothing.
        if c.tbs_certificate().subject() == c.tbs_certificate().issuer() && chain.len() > 1 {
            continue;
        }
        certs.push(d);
    }
    // A SET OF in DER: its elements in the order of their bytes, none twice.
    certs.sort_unstable();
    if certs.windows(2).any(|w| w.first() == w.get(1)) {
        return Err(Error::Malformed("can't be written"));
    }
    let mut signers = SetOfVec::new();
    signers.insert(signer).map_err(|_| Error::Malformed("can't be written"))?;
    let sd = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: DigestAlgorithmIdentifiers::from(digests),
        encap_content_info: EncapsulatedContentInfo { econtent_type: oids::DATA, econtent: None },
        certificates: None,
        crls: None,
        signer_infos: SignerInfos(signers),
    };
    let ci = ContentInfo { content_type: oids::SIGNED_DATA, content: carrying(&sd, &certs)? };
    ci.to_der().map_err(|_| Error::Malformed("can't be written"))
}

/// `sd` (its certificates and CRLs left out) carrying `certs` (DER, in order) in its
/// `[0] IMPLICIT CertificateSet`, written as they are.
fn carrying(sd: &SignedData, certs: &[&[u8]]) -> Result<Any, Error> {
    let written = |r: der::Result<Vec<u8>>| r.map_err(|_| Error::Malformed("can't be written"));
    let set = Any::new(Tag::ContextSpecific { constructed: true, number: TagNumber(0) }, certs.concat())
        .map_err(|_| Error::Malformed("can't be written"))?;
    let inner = [
        written(sd.version.to_der())?,
        written(sd.digest_algorithms.to_der())?,
        written(sd.encap_content_info.to_der())?,
        written(set.to_der())?,
        written(sd.signer_infos.to_der())?,
    ]
    .concat();
    Any::new(Tag::Sequence, inner).map_err(|_| Error::Malformed("can't be written"))
}

/// The value of the attribute `oid` among `attrs`, when it has exactly one.
fn single(attrs: &SetOfVec<Attribute>, oid: ObjectIdentifier) -> Option<&Any> {
    let a = attrs.iter().find(|a| a.oid == oid)?;
    (a.values.len() == 1).then(|| a.values.iter().next()).flatten()
}

/// The certificates a CMS SignedData carries, whatever it signs: also the bundle a directory
/// keeps someone's certificates in (Active Directory's `userSMIMECertificate`), which signs
/// nothing. Each as it came ([`carried_certs`]).
pub fn certificates(cms: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    let der_bytes = der_of(cms)?;
    let ci = ContentInfo::from_der(&der_bytes).map_err(|_| Error::Malformed("not a signature"))?;
    if ci.content_type != oids::SIGNED_DATA {
        return Err(Error::Malformed("not a signature"));
    }
    let sd: SignedData = ci.content.decode_as().map_err(|_| Error::Malformed("the signature can't be read"))?;
    Ok(carried_certs(&ci.content, sd.certificates.as_ref())?.into_iter().map(|(d, _)| d).collect())
}

/// Checks the signature `cms` (BER or DER `ContentInfo` of `SignedData`). `detached` is the
/// content for a detached signature (the first part of a `multipart/signed`, as received); for
/// one that carries its content (`application/pkcs7-mime; smime-type=signed-data`), it's `None`
/// and the content comes back. The first signer whose signature holds is the one returned; none
/// holding is [`Error::BadSignature`], or [`Error::ShortSignature`] when a signer's RSA key is under
/// [`cert::RSA_BROKEN_BELOW_BITS`]. One that holds with a key under [`cert::RSA_MIN_BITS`], or
/// over SHA-1, is weak ([`Signed::weak`]).
///
/// The content is hashed once for each digest algorithm, whatever the number of signers, and a
/// signature naming more than [`SIGNERS_MAX`] of them isn't read: each could otherwise be a
/// reason to hash the whole message again.
pub fn verify(cms: &[u8], detached: Option<&[u8]>) -> Result<(Signed, Vec<u8>), Error> {
    let der_bytes = der_of(cms)?;
    let ci = ContentInfo::from_der(&der_bytes).map_err(|_| Error::Malformed("not a signature"))?;
    if ci.content_type != oids::SIGNED_DATA {
        return Err(Error::Malformed("not a signature"));
    }
    let sd: SignedData = ci.content.decode_as().map_err(|_| Error::Malformed("the signature can't be read"))?;
    let carried = sd.encap_content_info.econtent.as_ref().map(|c| c.value().to_vec());
    let content: Vec<u8> = match (detached, carried) {
        (Some(d), _) => d.to_vec(),
        (None, Some(c)) => c,
        (None, None) => return Err(Error::Malformed("the signed content is missing")),
    };
    if sd.signer_infos.0.len() > SIGNERS_MAX {
        return Err(Error::Malformed("the signature names too many signers"));
    }
    let certs = carried_certs(&ci.content, sd.certificates.as_ref())?;
    let mut seen_signer = false;
    // A signer whose RSA key is too short to prove anything.
    let mut too_short = false;
    // The content's digest, made once for each algorithm the signers name.
    let mut digests: Vec<(Digest, Vec<u8>)> = Vec::new();
    for si in sd.signer_infos.0.iter() {
        let Some((signer_der, signer)) = certs.iter().find(|(_, c)| identifies(&si.sid, c)) else { continue };
        seen_signer = true;
        let bits = cert::rsa_bits(signer.tbs_certificate().subject_public_key_info());
        if bits.is_some_and(|b| b < cert::RSA_BROKEN_BELOW_BITS) {
            too_short = true;
            continue;
        }
        let Some(attrs) = &si.signed_attrs else { continue };
        let level = mldsa::Level::of(&signer.tbs_certificate().subject_public_key_info().algorithm.oid);
        let Some(hash) = Digest::of(&si.digest_alg.oid, level) else { continue };
        if level.is_some() && !protected(attrs, si) {
            continue;
        }
        let type_ok =
            single(attrs, oids::CONTENT_TYPE).and_then(|v| v.decode_as::<ObjectIdentifier>().ok()) == Some(sd.encap_content_info.econtent_type);
        if !digests.iter().any(|(h, _)| *h == hash) {
            digests.push((hash, hash.digest(&content)));
        }
        let digest = digests.iter().find(|(h, _)| *h == hash).map(|(_, d)| d.as_slice()).unwrap_or_default();
        let digest_ok = single(attrs, oids::MESSAGE_DIGEST).and_then(|v| v.decode_as::<OctetString>().ok()).is_some_and(|d| d.as_bytes() == digest);
        if !type_ok || !digest_ok {
            continue;
        }
        let Ok(signed_bytes) = attrs.to_der() else { continue };
        if !cert::signature_holds(
            signer.tbs_certificate().subject_public_key_info(),
            &si.signature_algorithm,
            hash.sha(),
            &signed_bytes,
            si.signature.as_bytes(),
        ) {
            continue;
        }
        let signed_at = single(attrs, oids::SIGNING_TIME)
            .and_then(|v| v.to_der().ok())
            .and_then(|d| x509_cert::time::Time::from_der(&d).ok())
            .and_then(|t| i64::try_from(t.to_unix_duration().as_secs()).ok());
        let reads = single(attrs, oids::SMIME_CAPABILITIES)
            .and_then(|v| v.decode_as::<Vec<AlgorithmIdentifierOwned>>().ok())
            .map(|v| v.into_iter().map(|a| a.oid).collect())
            .unwrap_or_default();
        let mut weak = Vec::new();
        // The content's digest, or the one the signature itself is made over (the signed
        // attributes'): either SHA-1, the signature proves little.
        if hash == Digest::Sha(Hash::Sha1) || cert::signature_hash(&si.signature_algorithm, hash.sha()) == Some(Hash::Sha1) {
            weak.push(Weakness::Sha1);
        }
        if let Some(b) = bits.filter(|b| *b < cert::RSA_MIN_BITS) {
            weak.push(Weakness::ShortKey(b));
        }
        let signed = Signed { signer: signer_der.clone(), certs: certs.iter().map(|(d, _)| d.clone()).collect(), signed_at, reads, weak };
        return Ok((signed, content));
    }
    if !seen_signer {
        return Err(Error::Malformed("the signer's certificate isn't with the signature"));
    }
    Err(if too_short { Error::ShortSignature } else { Error::BadSignature })
}

/// The certificates a `SignedData` (`signed_data`, as read) carries, each with its bytes as they
/// came: its issuer signed those, and its fingerprint is theirs, but `der` reads some that DER
/// doesn't allow (a `critical FALSE` written out, a SET out of order) and would write the
/// certificate again otherwise. In the order `set` (the same certificates, decoded) has them;
/// other kinds of certificate left out; at most [`CERTS_MAX`] read.
fn carried_certs(signed_data: &Any, set: Option<&CertificateSet>) -> Result<Vec<(Vec<u8>, Certificate)>, Error> {
    let Some(set) = set else { return Ok(Vec::new()) };
    let unreadable = || Error::Malformed("the signature can't be read");
    let raw = cert_set_bytes(signed_data.value()).ok_or_else(unreadable)?;
    // Mostly each came as DER writes it, in DER's order: written again, each is what came.
    let read: Vec<(&[u8], CertificateChoices)> =
        if raw.len() == set.0.len() && raw.iter().zip(set.0.iter()).all(|(d, c)| c.to_der().is_ok_and(|again| again == *d)) {
            raw.into_iter().zip(set.0.iter().cloned()).collect()
        } else {
            let mut read: Vec<(&[u8], CertificateChoices)> =
                raw.into_iter().map(|d| CertificateChoices::from_der(d).map(|c| (d, c))).collect::<Result<_, _>>().map_err(|_| unreadable())?;
            // `der` sorts a SET OF as it reads it (refusing two the same): the order they're
            // tried in is that one, whatever order they came in.
            let as_set = |read: &[(&[u8], CertificateChoices)]| read.len() == set.0.len() && read.iter().zip(set.0.iter()).all(|((_, a), b)| a == b);
            if !as_set(&read) {
                read.sort_by(|(_, a), (_, b)| a.der_cmp(b).unwrap_or(Ordering::Equal));
                if !as_set(&read) {
                    return Err(unreadable());
                }
            }
            read
        };
    Ok(read
        .into_iter()
        .take(CERTS_MAX)
        .filter_map(|(d, c)| match c {
            CertificateChoices::Certificate(c) => Some((d.to_vec(), c)),
            CertificateChoices::Other(_) => None,
        })
        .collect())
}

/// The elements of a `SignedData`'s `certificates` (`[0] IMPLICIT CertificateSet`, after its
/// version, digest algorithms and content), each as written. `signed_data` is the SEQUENCE's
/// contents (DER).
fn cert_set_bytes(signed_data: &[u8]) -> Option<Vec<&[u8]>> {
    let mut r = der::SliceReader::new(signed_data).ok()?;
    for _ in 0..3 {
        r.tlv_bytes().ok()?;
    }
    let header = der::Header::decode(&mut r).ok()?;
    if header.tag() != (Tag::ContextSpecific { constructed: true, number: TagNumber(0) }) {
        return None;
    }
    let mut set = der::SliceReader::new(r.read_slice(header.length()).ok()?).ok()?;
    let mut out = Vec::new();
    while !set.is_finished() {
        out.push(set.tlv_bytes().ok()?);
    }
    Some(out)
}

/// The content a signature carries (`smime-type=signed-data`), whether or not the signature holds:
/// a message whose signature is broken is still shown, saying so.
pub fn carried(cms: &[u8]) -> Result<Vec<u8>, Error> {
    let der_bytes = der_of(cms)?;
    let ci = ContentInfo::from_der(&der_bytes).map_err(|_| Error::Malformed("not a signature"))?;
    if ci.content_type != oids::SIGNED_DATA {
        return Err(Error::Malformed("not a signature"));
    }
    let sd: SignedData = ci.content.decode_as().map_err(|_| Error::Malformed("the signature can't be read"))?;
    sd.encap_content_info.econtent.map(|c| c.value().to_vec()).ok_or(Error::Malformed("the signed content is missing"))
}

/// Whether `sid` names `c` (by issuer and serial number, or by subject key identifier).
pub(crate) fn identifies(sid: &SignerIdentifier, c: &Certificate) -> bool {
    match sid {
        SignerIdentifier::IssuerAndSerialNumber(i) => {
            i.issuer == *c.tbs_certificate().issuer() && i.serial_number == *c.tbs_certificate().serial_number()
        }
        SignerIdentifier::SubjectKeyIdentifier(k) => key_id(c).is_some_and(|id| id == k.0.as_bytes()),
    }
}

/// A certificate's subject key identifier.
pub(crate) fn key_id(c: &Certificate) -> Option<Vec<u8>> {
    let e = c.tbs_certificate().extensions()?.iter().find(|e| e.extn_id == oids::SUBJECT_KEY_ID)?;
    OctetString::from_der(e.extn_value.as_bytes()).ok().map(|o| o.as_bytes().to_vec())
}
