// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A certificate made here, with its key, for either end of a TLS connection: self-signed, for one
//! name, to be given by hand to whoever is to recognise it (a telephone exchange that knows its
//! telephones by their certificates).

use std::time::Duration;

use der::asn1::{GeneralizedTime, Ia5String, ObjectIdentifier, SetOfVec};
use der::{Decode, Encode, EncodePem, pem::LineEnding};
use pkcs8::{EncodePrivateKey, EncodePublicKey};
use rsa::pkcs1v15::SigningKey;
use sha2::Sha256;
use x509_cert::attr::AttributeTypeAndValue;
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder, CertificateBuilder};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, SubjectAltName};
use x509_cert::ext::{Extension, ToExtension};
use x509_cert::name::{Name, RdnSequence, RelativeDistinguishedName};
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::{Time, Validity};
use x509_cert::{TbsCertificate, builder};

use crate::{Error, Identity, oids};

/// The key's length, in bits.
const BITS: usize = 2048;
/// The clocks of two computers are never quite the same: valid from this long ago, in seconds.
const BEFORE: i64 = 3600;
/// The longest name a certificate's common name holds (RFC 5280, ub-common-name).
const NAME_MAX: usize = 64;

/// Whether `name` can be a certificate's: a host's name (letters, digits, hyphens, dots), as an
/// alternative name of the DNS type has it, and short enough for the subject.
pub fn is_name(name: &str) -> bool {
    let label = |l: &str| {
        !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    name.len() <= NAME_MAX && name.split('.').all(label) && !name.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// An RSA key of 2048 bits and its self-signed certificate (SHA-256) for `name`, as common name and
/// as DNS alternative name, for both ends of a TLS connection, valid for `days` from `now` (Unix
/// seconds).
pub fn self_signed(name: &str, days: u32, now: i64, rng: &mut impl rand_core::CryptoRng) -> Result<Identity, Error> {
    if !is_name(name) {
        return Err(Error::Unsupported("a name that isn't a host's".into()));
    }
    let failed = || Error::Malformed("the certificate couldn't be made");
    let key = rsa::PrivateKey::new(rng, BITS).map_err(|_| failed())?;
    let public = key.to_public_key().to_public_key_der().map_err(|_| failed())?;
    let public = SubjectPublicKeyInfoOwned::try_from(public.as_bytes()).map_err(|_| failed())?;
    let at = |secs: i64| -> Result<Time, Error> {
        let secs = u64::try_from(secs).map_err(|_| failed())?;
        GeneralizedTime::from_unix_duration(Duration::from_secs(secs)).map(Time::GeneralTime).map_err(|_| failed())
    };
    let until = now.saturating_add(i64::from(days).saturating_mul(86_400));
    let validity = Validity::new(at(now.saturating_sub(BEFORE))?, at(until)?);
    let profile = Profile { subject: subject(name).map_err(|_| failed())?, name: Ia5String::new(name).map_err(|_| failed())? };
    let made = CertificateBuilder::new(profile, SerialNumber::generate(rng), validity, public).map_err(|_| failed())?;
    let secret = key.to_pkcs8_der().map_err(|_| failed())?;
    let certificate = made.build::<_, rsa::pkcs1v15::Signature>(&SigningKey::<Sha256>::new(key)).map_err(|_| failed())?;
    Ok(Identity { key: secret.as_bytes().to_vec(), chain: vec![certificate.to_der().map_err(|_| failed())?] })
}

/// A certificate (DER) as PEM text.
pub fn pem(certificate: &[u8]) -> Result<String, Error> {
    crate::cert::parse(certificate)?.to_pem(LineEnding::LF).map_err(|_| Error::Malformed("a certificate can't be read"))
}

/// A PKCS #8 key (DER) as PEM text, a secret the caller wipes.
pub fn key_pem(key: &[u8]) -> String {
    use der::pem;
    let len = pem::encapsulated_len(KEY_LABEL, LineEnding::LF, key.len()).unwrap_or_default();
    let mut out = vec![0; len];
    let written = pem::encode(KEY_LABEL, LineEnding::LF, key, &mut out).map(str::len).unwrap_or_default();
    out.truncate(written);
    String::from_utf8(out).unwrap_or_default()
}

const KEY_LABEL: &str = "PRIVATE KEY";

fn subject(name: &str) -> der::Result<Name> {
    let value = der::Any::new(der::Tag::Utf8String, name.as_bytes())?;
    let mut one = SetOfVec::new();
    one.insert(AttributeTypeAndValue { oid: oids::COMMON_NAME, value })?;
    Name::from_der(&RdnSequence::from(vec![RelativeDistinguishedName::from(one)]).to_der()?)
}

/// What the certificate says.
struct Profile {
    subject: Name,
    name: Ia5String,
}

/// Either end of a TLS connection. The certificate is loaded among those a server trusts, where one
/// that could sign others would be an authority for every name: it says it isn't one (critical), and
/// says nothing of its key's usages. One that says some without `keyCertSign` isn't taken for
/// self-signed by OpenSSL; with it, and without these limits, OpenSSL 3.5 takes what its key signed.
const ENDS: [ObjectIdentifier; 2] = [oids::CLIENT_AUTH, oids::SERVER_AUTH];

impl BuilderProfile for Profile {
    fn get_issuer(&self, subject: &Name) -> Name {
        subject.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(
        &self,
        _own: SubjectPublicKeyInfoRef<'_>,
        _issuer: SubjectPublicKeyInfoRef<'_>,
        tbs: &TbsCertificate,
    ) -> builder::Result<Vec<Extension>> {
        let names = SubjectAltName(vec![GeneralName::DnsName(self.name.clone())]);
        Ok(vec![
            BasicConstraints { ca: false, path_len_constraint: None }.to_extension(tbs.subject(), &[])?,
            ExtendedKeyUsage(ENDS.to_vec()).to_extension(tbs.subject(), &[])?,
            names.to_extension(tbs.subject(), &[])?,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_hosts() {
        for good in ["quatrelle-phone", "phone.studio.example", "a", "x1-2.example"] {
            assert!(is_name(good), "{good}");
        }
        for bad in ["", ".", "a..b", "-a", "a-", "a b", "é.example", "a/b", "a\nb", "192.0.2.1", "a,O=b", "*.example", &"a".repeat(64)] {
            assert!(!is_name(bad), "{bad:?}");
        }
        assert!(!is_name(&[&"a".repeat(40)[..], &"b".repeat(40)].join(".")), "too long for a subject");
    }

    #[test]
    fn a_certificate_made_here_is_for_its_name_and_signed_by_itself() {
        let now = 1_798_100_000;
        let id = self_signed("phone.studio.example", 730, now, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
        let info = crate::cert::info(id.certificate()).unwrap();
        assert_eq!((info.name.as_str(), info.issuer.as_str(), info.key.as_str()), ("phone.studio.example", "phone.studio.example", "RSA 2048"));
        assert_eq!((info.not_before, info.not_after), (now - 3600, now + 730 * 86_400));
        assert_eq!(crate::cert::names(id.certificate()).unwrap(), ["phone.studio.example"]);
        // RFC 5280, 4.1.2.5: a date before 2050 is a `UTCTime`, and nothing else.
        let dates = *crate::cert::parse(id.certificate()).unwrap().tbs_certificate().validity();
        assert!(matches!((dates.not_before, dates.not_after), (Time::UtcTime(_), Time::UtcTime(_))));
        assert!(crate::cert::issued_by(id.certificate(), id.certificate()), "its own signature holds");
        assert!(crate::p12::matches_key(id.certificate(), &id.key), "the key is its own");
        // It is nobody's authority, and says so: loaded among those a server trusts, its key vouches for
        // no other certificate.
        let c = crate::cert::parse(id.certificate()).unwrap();
        let said = |oid| c.tbs_certificate().extensions().unwrap().iter().find(|e| e.extn_id == oid);
        assert!(said(oids::KEY_USAGE).is_none(), "`keyCertSign` above all");
        let limits = said(oids::BASIC_CONSTRAINTS).unwrap();
        assert!(limits.critical && !BasicConstraints::from_der(limits.extn_value.as_bytes()).unwrap().ca);
        let ends = ExtendedKeyUsage::from_der(said(oids::EXT_KEY_USAGE).unwrap().extn_value.as_bytes()).unwrap();
        assert_eq!(ends.0, [oids::CLIENT_AUTH, oids::SERVER_AUTH]);
        let text = pem(id.certificate()).unwrap();
        assert!(text.starts_with("-----BEGIN CERTIFICATE-----\n") && !text.contains("PRIVATE"));
        assert!(self_signed("not a name", 730, now, &mut rand_core::UnwrapErr(getrandom::SysRng)).is_err());
    }
}
