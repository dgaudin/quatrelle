// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Reading the service ticket and its session key from the raw answers of a full exchange the
//! server accepted: the password's key from the salt and etype (ETYPE-INFO2), the TGT's session
//! key from the AS-REP, then the service ticket's from the TGS-REP. Everything read here is
//! hostile: each answer is capped, the whole read is behind a `catch_unwind`, and anything that
//! doesn't fit gives `None` (never an error: the full exchange keeps working). The password's key,
//! the TGT's session key and the decrypted bodies are `Zeroizing`, wiped before this returns.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use picky_asn1::wrapper::Asn1SequenceOf;
use picky_krb::constants::key_usages::{AS_REP_ENC, TGS_REP_ENC_SESSION_KEY, TGS_REP_ENC_SUB_KEY};
use picky_krb::constants::types::PA_ETYPE_INFO2_TYPE;
use picky_krb::crypto::CipherSuite;
use picky_krb::data_types::{EncryptedData, EncryptionKey, EtypeInfo2, KerberosTime, PaData, PrincipalName};
use picky_krb::messages::{AsRep, EncAsRepPart, EncKdcRepPart, EncTgsRepPart, KrbError, TgsRep};
use zeroize::Zeroizing;

use super::{CachedTicket, SessionKey};
use crate::exchange::kerberos::replies::{Replies, unix_now};

/// An answer, or the ticket made of one, is at most this long (the KDC client's own cap).
pub(super) const MAX_BYTES: usize = 256 * 1024;

/// The service ticket and its key out of `replies`, for the principal `name` (`user@REALM`) in
/// `realm`, towards `HTTP/<host>` — or `None` when anything is missing or doesn't fit: not AES,
/// another service name, another realm, an expired ticket, unreadable DER. Behind a
/// `catch_unwind`.
pub(crate) fn extract(replies: &Replies, name: &str, realm: &str, host: &str, password: &str) -> Option<CachedTicket> {
    catch_unwind(AssertUnwindSafe(|| read(replies, name, realm, host, password))).ok().flatten()
}

/// Whether [`extract`] keeps a ticket from these three answers, for a fixed account and host
/// and the given password: what the fuzz target calls, to see that hostile bytes only ever give
/// `true` or `false`.
pub fn ticket_is_kept(password: &str, preauth_error: &[u8], as_rep: &[u8], tgs_rep: &[u8]) -> bool {
    let replies = Replies::from_bytes(preauth_error, as_rep, tgs_rep);
    extract(&replies, "ana@EXAMPLE.ORG", "EXAMPLE.ORG", "mail.example.org", password).is_some()
}

fn text(s: &picky_krb::data_types::KerberosStringAsn1) -> String {
    s.0.to_string()
}

/// The components of a principal name.
fn parts(p: &PrincipalName) -> Vec<String> {
    p.name_string.0.0.iter().map(text).collect()
}

/// Seconds since 1970 of a `KerberosTime` (a `GeneralizedTime` without fractions, in UTC).
pub(super) fn unix_of(t: &KerberosTime) -> Option<i64> {
    let d = &t.0;
    let (y, m, day) = (i64::from(d.year()), i64::from(d.month()), i64::from(d.day()));
    // Days since 1970-01-01 of a proleptic Gregorian date (Hinnant's algorithm).
    let y = if m <= 2 { y.checked_sub(1)? } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era.checked_mul(146_097)?.checked_add(doe)?.checked_sub(719_468)?;
    days.checked_mul(86_400)?.checked_add(i64::from(d.hour()) * 3600 + i64::from(d.minute()) * 60 + i64::from(d.second()))
}

fn is_aes(s: &CipherSuite) -> bool {
    matches!(s, CipherSuite::Aes128CtsHmacSha196 | CipherSuite::Aes256CtsHmacSha196)
}

/// The suite named by an encrypted part, if it is AES.
fn aes_suite(e: &EncryptedData) -> Option<CipherSuite> {
    CipherSuite::try_from(e.etype.0.0.as_slice()).ok().filter(is_aes)
}

/// The salt of the entry of `etype_info2` that names `suite`, from ETYPE-INFO2 in `pa_datas`.
fn salt_in(pa_datas: &Asn1SequenceOf<PaData>, suite: &CipherSuite) -> Option<String> {
    let pa = pa_datas.0.iter().find(|p| p.padata_type.0.0 == PA_ETYPE_INFO2_TYPE)?;
    let info: EtypeInfo2 = picky_asn1_der::from_bytes(&pa.padata_data.0.0).ok()?;
    let entry = info.0.iter().find(|e| CipherSuite::try_from(e.etype.0.0.as_slice()).ok().as_ref() == Some(suite))?;
    entry.salt.0.as_ref().map(|s| text(&s.0))
}

/// The salt the KDC announced in its pre-authentication `KRB-ERROR`, if it did.
fn salt_of_error(raw: &[u8], suite: &CipherSuite) -> Option<String> {
    let err: KrbError = picky_asn1_der::from_bytes(raw).ok()?;
    let e_data = err.0.e_data.0.as_ref()?;
    let pa_datas: Asn1SequenceOf<PaData> = picky_asn1_der::from_bytes(&e_data.0.0).ok()?;
    salt_in(&pa_datas, suite)
}

/// An `EncKDCRepPart` (tagged as an AS or a TGS one: both are accepted, as `sspi` does).
fn enc_part(body: &[u8]) -> Option<EncKdcRepPart> {
    match picky_asn1_der::from_bytes::<EncAsRepPart>(body) {
        Ok(p) => Some(p.0),
        Err(_) => picky_asn1_der::from_bytes::<EncTgsRepPart>(body).ok().map(|p| p.0),
    }
}

/// A key's bytes taken out of its decoded `EncryptionKey` at once, into a buffer wiped when it
/// drops, wherever the read leaves from after: the decoded part keeps none of them.
fn take_bytes(k: &mut EncryptionKey) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(std::mem::take(&mut k.key_value.0.0))
}

/// A service ticket's session key, sealed, from its `bytes` ([`take_bytes`]). The fixed-size
/// copies it goes through on the way are wiped.
fn session_key(k: &EncryptionKey, bytes: Zeroizing<Vec<u8>>) -> Option<(SessionKey, CipherSuite)> {
    let suite = CipherSuite::try_from(k.key_type.0.0.as_slice()).ok().filter(is_aes)?;
    match (&suite, bytes.len()) {
        (CipherSuite::Aes128CtsHmacSha196, 16) => {
            let mut a = Zeroizing::new([0u8; 16]);
            a.copy_from_slice(&bytes);
            Some((SessionKey::aes128(*a), suite))
        }
        (CipherSuite::Aes256CtsHmacSha196, 32) => {
            let mut a = Zeroizing::new([0u8; 32]);
            a.copy_from_slice(&bytes);
            Some((SessionKey::aes256(*a), suite))
        }
        _ => None,
    }
}

fn read(replies: &Replies, name: &str, realm: &str, host: &str, password: &str) -> Option<CachedTicket> {
    let as_raw = replies.as_rep.as_ref().filter(|b| b.len() <= MAX_BYTES)?;
    let tgs_raw = replies.tgs_rep.as_ref().filter(|b| b.len() <= MAX_BYTES)?;
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    // The account's realm is the one asked for; `name` is `user@REALM`.
    if let Some((_, r)) = name.rsplit_once('@')
        && !r.eq_ignore_ascii_case(realm)
    {
        return None;
    }

    // The AS-REP: the password's key from the salt and etype, then the TGT's session key.
    let as_rep: AsRep = picky_asn1_der::from_bytes(as_raw).ok()?;
    let kdc_rep = &as_rep.0;
    if !text(&kdc_rep.crealm.0).eq_ignore_ascii_case(realm) {
        return None;
    }
    let as_suite = aes_suite(&kdc_rep.enc_part.0)?;
    let salt = replies
        .preauth_error
        .as_ref()
        .filter(|b| b.len() <= MAX_BYTES)
        .and_then(|b| salt_of_error(b, &as_suite))
        .or_else(|| kdc_rep.padata.0.as_ref().and_then(|p| salt_in(&p.0, &as_suite)))
        // Without an ETYPE-INFO2: the realm and the name's parts, as RFC 4120 says.
        .unwrap_or_else(|| format!("{}{}", text(&kdc_rep.crealm.0), parts(&kdc_rep.cname.0).concat()));
    let cipher = as_suite.cipher();
    let password_key = Zeroizing::new(cipher.generate_key_from_password(password.as_bytes(), salt.as_bytes()).ok()?);
    let as_plain = Zeroizing::new(cipher.decrypt(&password_key, AS_REP_ENC, &kdc_rep.enc_part.0.cipher.0.0).ok()?);
    drop(password_key);
    let mut as_part = enc_part(&as_plain)?;
    drop(as_plain);
    let tgt_bytes = take_bytes(&mut as_part.key.0);
    let tgt_key = session_key_bytes(&as_part.key.0, tgt_bytes)?;
    let authtime = unix_of(&as_part.auth_time.0)?;
    let received = if replies.as_rep_at > 0 { replies.as_rep_at } else { unix_now() };
    let clock_offset = authtime.saturating_sub(received);

    // The TGS-REP: the service ticket's session key, with the TGT's.
    let tgs_rep: TgsRep = picky_asn1_der::from_bytes(tgs_raw).ok()?;
    let rep = &tgs_rep.0;
    let ticket = &rep.ticket.0.0;
    let service = format!("HTTP/{host}");
    let wanted = |p: &PrincipalName| {
        let v = parts(p);
        v.len() == 2 && v[0].eq_ignore_ascii_case("HTTP") && v[1].eq_ignore_ascii_case(&host)
    };
    if !wanted(&ticket.sname.0) || !text(&ticket.realm.0).eq_ignore_ascii_case(realm) {
        return None;
    }
    let tgs_suite = aes_suite(&rep.enc_part.0)?;
    let tgs_cipher = tgs_suite.cipher();
    let cipher_data = &rep.enc_part.0.cipher.0.0;
    let tgs_plain = Zeroizing::new(
        tgs_cipher
            .decrypt(&tgt_key, TGS_REP_ENC_SESSION_KEY, cipher_data)
            .or_else(|_| tgs_cipher.decrypt(&tgt_key, TGS_REP_ENC_SUB_KEY, cipher_data))
            .ok()?,
    );
    drop(tgt_key);
    let mut tgs_part = enc_part(&tgs_plain)?;
    drop(tgs_plain);
    // The service's key leaves the decoded part now: every return below wipes it.
    let service_bytes = take_bytes(&mut tgs_part.key.0);
    // The body names the same service and realm as the ticket, and the one asked for.
    if !wanted(&tgs_part.sname.0) || !text(&tgs_part.srealm.0).eq_ignore_ascii_case(realm) {
        return None;
    }
    let end_time = unix_of(&tgs_part.end_time.0)?;
    let now = unix_now();
    if end_time <= now.saturating_add(clock_offset) {
        return None;
    }
    let (key, _) = session_key(&tgs_part.key.0, service_bytes)?;
    // The client's name and realm as the TGS-REP gives them: the authenticator repeats them.
    if !text(&rep.crealm.0).eq_ignore_ascii_case(realm) {
        return None;
    }
    let client_name = picky_asn1_der::to_vec(&rep.cname.0).ok().filter(|v| v.len() <= MAX_BYTES)?;
    let der = picky_asn1_der::to_vec(&rep.ticket.0).ok().filter(|v| v.len() <= MAX_BYTES)?;
    Some(CachedTicket {
        ticket: Zeroizing::new(der),
        key,
        end_time,
        clock_offset,
        realm: text(&ticket.realm.0),
        client_realm: text(&rep.crealm.0),
        client_name,
        service,
        last_used: Instant::now(),
    })
}

/// The TGT's session key from its `bytes` ([`take_bytes`]): any AES type, 1 to 64 bytes.
fn session_key_bytes(k: &EncryptionKey, bytes: Zeroizing<Vec<u8>>) -> Option<Zeroizing<Vec<u8>>> {
    CipherSuite::try_from(k.key_type.0.0.as_slice()).ok().filter(is_aes)?;
    (!bytes.is_empty() && bytes.len() <= 64).then_some(bytes)
}
