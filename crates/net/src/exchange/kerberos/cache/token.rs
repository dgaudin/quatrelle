// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Negotiate token made from a kept service ticket, without the controller: what `sspi`
//! sends for its first token, step for step. The authenticator (the GSS checksum 0x8003 with
//! the `MUTUAL_AUTH` flag, the channel binding, the AP options beside it, a sub-key of the
//! session key's type, a sequence number) and the AP-REQ are made by `sspi`'s own generators;
//! only the GSS framing (krb5 OID, token id 01 00) and SPNEGO's `NegTokenInit` (the mechanisms
//! MS-KRB5 then KRB5) are redone here, with picky-krb's public types. Each token has a fresh
//! sub-key, sequence number, `ctime` and `cusec`; the time is the local clock moved by the
//! controller's offset seen at the AS-REP, as a Windows client's would be.
//!
//! The server's AP-REP is read here too ([`finish_cached`]): hostile bytes, every decode behind
//! a `catch_unwind`. Nothing here is ever logged, and no key leaves a `SecretSlice`/`Zeroizing`
//! other than into `sspi`'s own generators and the encrypted authenticator.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{SystemTime, UNIX_EPOCH};

use picky_asn1::date::GeneralizedTime;
use picky_asn1::restricted_string::IA5String;
use picky_asn1::wrapper::{
    ExplicitContextTag0, ExplicitContextTag1, ExplicitContextTag2, ExplicitContextTag3, ExplicitContextTag4, ExplicitContextTag5,
    ExplicitContextTag6, IntegerAsn1, ObjectIdentifierAsn1, OctetStringAsn1, Optional,
};
use picky_asn1_der::Asn1RawDer;
use picky_krb::constants::gss_api::{AP_REP_TOKEN_ID, AP_REQ_TOKEN_ID, AUTHENTICATOR_CHECKSUM_TYPE};
use picky_krb::data_types::{EncryptedData, KerberosStringAsn1, KerberosTime, PrincipalName, Ticket};
use picky_krb::gss_api::{ApplicationTag0, GssApiNegInit, KrbMessage, NegTokenInit, NegTokenTarg1};
use picky_krb::messages::{ApRep, KdcRep};
use quatrelle_model::addr::kerberos::KerberosProblem;
use sspi::ClientRequestFlags;
use sspi::channel_bindings::ChannelBindings;
use sspi::kerberos::EncryptionParams;
use sspi::kerberos::client::extractors::decrypt_ap_rep;
use sspi::kerberos::client::generators::{
    AUTHENTICATOR_DEFAULT_CHECKSUM, ChecksumOptions, ChecksumValues, EncKey, GenerateAuthenticatorOptions, MAX_MICROSECONDS, generate_ap_req,
    generate_authenticator, get_mech_list,
};
use sspi::kerberos::flags::ApOptions;

use super::{CachedTicket, SessionKey};
use crate::NetError;
use crate::exchange::kerberos::KerberosFailure;

/// The TLS binding's application data is at most this long (as in `channel_bindings_bytes`).
const MAX_BINDING: usize = 4096;
/// `GSS_C_MUTUAL_FLAG` of the authenticator's checksum (RFC 4121 §4.1.1.1): what `sspi` sets
/// for `MUTUAL_AUTH`, which this account's context asks for.
const GSS_C_MUTUAL_FLAG: u32 = 2;
/// The DER of the OID of Kerberos 5, `1.2.840.113554.1.2.2`, and of SPNEGO, `1.3.6.1.5.5.2`.
const KRB5_OID: [u8; 11] = [0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02];
const SPNEGO_OID: [u8; 8] = [0x06, 0x06, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x02];
/// `negResult` reject (RFC 4178): a server that says it in its answer refuses the token.
const NEG_REJECT: [u8; 3] = [0x0a, 0x01, 0x02];

/// What a token made from the kept ticket needs to check the server's AP-REP: the session key
/// (kept sealed: open only while the AP-REP is checked, in [`finish_cached`]) and the
/// authenticator's time, which the AP-REP must repeat. No `Debug` shows a byte.
pub(crate) struct CachedAp {
    key: SessionKey,
    ctime: KerberosTime,
    cusec: u32,
}

impl std::fmt::Debug for CachedAp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedAp").finish_non_exhaustive()
    }
}

fn problem(what: &str) -> NetError {
    NetError::Protocol(format!("the kept Kerberos ticket made no token: {what}"))
}

/// `n` random bytes from the system's generator, in a buffer wiped when dropped.
fn random(n: usize) -> Result<zeroize::Zeroizing<Vec<u8>>, NetError> {
    let mut b = zeroize::Zeroizing::new(vec![0u8; n]);
    getrandom::fill(&mut b).map_err(|_| problem("no randomness"))?;
    Ok(b)
}

/// The local clock: whole seconds since 1970, and the microseconds past them.
fn local_now() -> (i64, u32) {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => (i64::try_from(d.as_secs()).unwrap_or(0), d.subsec_micros().min(MAX_MICROSECONDS)),
        Err(_) => (0, 0),
    }
}

/// A `KerberosTime` from seconds since 1970 (UTC): Hinnant's days-to-civil algorithm, the
/// inverse of `extract`'s. `None` outside the years 1 to 9999.
pub(super) fn kerberos_time(unix: i64) -> Option<KerberosTime> {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era.checked_mul(400)? + i64::from(month <= 2);
    if !(1..=9999).contains(&year) {
        return None;
    }
    let date = GeneralizedTime::new(
        u16::try_from(year).ok()?,
        u8::try_from(month).ok()?,
        u8::try_from(day).ok()?,
        u8::try_from(secs / 3600).ok()?,
        u8::try_from(secs % 3600 / 60).ok()?,
        u8::try_from(secs % 60).ok()?,
    )?;
    Some(KerberosTime::from(date))
}

fn u32_asn1(v: u32) -> IntegerAsn1 {
    IntegerAsn1::from_bytes_be_unsigned(v.to_be_bytes().to_vec())
}

/// The `KdcRep` `sspi`'s authenticator reads (`crealm` and `cname` only), made of what the
/// TGS-REP said: its ticket, its client realm and name, and an empty `enc-part` as filler.
fn kdc_rep_of(t: &CachedTicket) -> Result<KdcRep, NetError> {
    let ticket: Ticket = picky_asn1_der::from_bytes(&t.ticket).map_err(|_| problem("the ticket"))?;
    let cname: PrincipalName = picky_asn1_der::from_bytes(&t.client_name).map_err(|_| problem("the client name"))?;
    let crealm = KerberosStringAsn1::from(IA5String::from_string(t.client_realm.clone()).map_err(|_| problem("the client realm"))?);
    Ok(KdcRep {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![13])),
        padata: Optional::from(None),
        crealm: ExplicitContextTag3::from(crealm),
        cname: ExplicitContextTag4::from(cname),
        ticket: ExplicitContextTag5::from(ticket),
        enc_part: ExplicitContextTag6::from(EncryptedData {
            etype: ExplicitContextTag0::from(IntegerAsn1::from(vec![18])),
            kvno: Optional::from(None),
            cipher: ExplicitContextTag2::from(OctetStringAsn1::from(Vec::new())),
        }),
    })
}

fn oid(der: &[u8]) -> Result<ObjectIdentifierAsn1, NetError> {
    picky_asn1_der::from_bytes(der).map_err(|_| problem("an OID"))
}

/// A Negotiate token (the bytes behind `Negotiate `, before base64) for the service `t` is the
/// ticket of, and what checks its AP-REP. `realm` is the account's: a ticket of another realm
/// makes none. The TLS channel's `bindings` go into the authenticator when there are any.
/// Behind a `catch_unwind`: `sspi` and picky-krb run on the ticket's bytes.
pub(crate) fn cached_token(t: &CachedTicket, realm: &str, bindings: Option<&[u8]>) -> Result<(Vec<u8>, CachedAp), NetError> {
    catch_unwind(AssertUnwindSafe(|| build(t, realm, bindings))).unwrap_or_else(|_| Err(problem("a panic")))
}

/// The whole token is made while the session key is open, in one [`SessionKey::open`]: its copy
/// in clear goes only into `sspi`'s `SecretSlice` (wiped when dropped), which is let go with the
/// token. The returned [`CachedAp`] keeps the key sealed. A key that can't be opened makes no token.
fn build(t: &CachedTicket, realm: &str, bindings: Option<&[u8]>) -> Result<(Vec<u8>, CachedAp), NetError> {
    if !t.realm.eq_ignore_ascii_case(realm) {
        return Err(problem("another realm"));
    }
    t.key.open(|key| if key.is_empty() || key.len() != t.key.len() { Err(problem("the session key")) } else { build_with(t, key, bindings) })
}

/// [`build`], the session key open.
fn build_with(t: &CachedTicket, key: &[u8], bindings: Option<&[u8]>) -> Result<(Vec<u8>, CachedAp), NetError> {
    let suite = t.key.suite();
    let kdc_rep = kdc_rep_of(t)?;
    let mut params = EncryptionParams::default_for_client();
    params.encryption_type = Some(suite.clone());
    params.session_key = Some(key.to_vec().into());

    // The authenticator, as `sspi` makes it: a sub-key of the session key's type, a sequence
    // number, the checksum with the flags of `MUTUAL_AUTH`, the channel binding.
    let sub_key = random(key.len())?;
    let seq = random(4)?;
    let seq_num = seq.as_slice().try_into().map(u32::from_le_bytes).map_err(|_| problem("the sequence number"))? & 0x7fff_ffff;
    let mut sum = AUTHENTICATOR_DEFAULT_CHECKSUM;
    sum.get_mut(20..24).ok_or_else(|| problem("the checksum"))?.copy_from_slice(&GSS_C_MUTUAL_FLAG.to_le_bytes());
    let channel = bindings.map(|b| ChannelBindings {
        initiator_addr_type: 0,
        initiator: Vec::new(),
        acceptor_addr_type: 0,
        acceptor: Vec::new(),
        application_data: b.get(..b.len().min(MAX_BINDING)).unwrap_or_default().to_vec(),
    });
    let mut authenticator = generate_authenticator(GenerateAuthenticatorOptions {
        kdc_rep: &kdc_rep,
        seq_num: Some(seq_num),
        sub_key: Some(EncKey { key_type: suite, key_value: sub_key.to_vec().into() }),
        checksum: Some(ChecksumOptions { checksum_type: AUTHENTICATOR_CHECKSUM_TYPE.to_vec(), checksum_value: ChecksumValues::from(sum) }),
        channel_bindings: channel.as_ref(),
        extensions: Vec::new(),
    })
    .map_err(|_| problem("the authenticator"))?;
    drop(sub_key);

    // Its time is the controller's clock (the local one and the offset seen at the AS-REP), with
    // a fresh `cusec`: what a server with a replay cache and a skew limit expects.
    let (secs, cusec) = local_now();
    let ctime = kerberos_time(secs.saturating_add(t.clock_offset)).ok_or_else(|| problem("the time"))?;
    authenticator.0.ctime = ExplicitContextTag5::from(ctime.clone());
    authenticator.0.cusec = ExplicitContextTag4::from(u32_asn1(cusec));

    let session_key = params.session_key.as_ref().ok_or_else(|| problem("the session key"))?;
    let ap_req = generate_ap_req(kdc_rep.ticket.0.clone(), session_key, &authenticator, &params, ApOptions::from(ClientRequestFlags::MUTUAL_AUTH))
        .map_err(|_| problem("the AP-REQ"))?;

    // GSS framing, then SPNEGO's NegTokenInit with the mechanisms `sspi` offers.
    let gss = picky_asn1_der::to_vec(&ApplicationTag0(KrbMessage { krb5_oid: oid(&KRB5_OID)?, krb5_token_id: AP_REQ_TOKEN_ID, krb_msg: ap_req }))
        .map_err(|_| problem("the GSS token"))?;
    let init = ApplicationTag0(GssApiNegInit {
        oid: oid(&SPNEGO_OID)?,
        neg_token_init: ExplicitContextTag0::from(NegTokenInit {
            mech_types: Optional::from(Some(ExplicitContextTag0::from(get_mech_list()))),
            req_flags: Optional::from(None),
            mech_token: Optional::from(Some(ExplicitContextTag2::from(OctetStringAsn1::from(gss)))),
            mech_list_mic: Optional::from(None),
        }),
    });
    let token = picky_asn1_der::to_vec(&init).map_err(|_| problem("the SPNEGO token"))?;
    Ok((token, CachedAp { key: t.key.clone(), ctime, cusec }))
}

/// The AP-REP out of the server's `Negotiate` answer: SPNEGO's `NegTokenTarg` (its response
/// token) or a bare GSS token. `Ok(None)` for a `NegTokenTarg` carrying none. Hostile bytes:
/// call behind a `catch_unwind`.
fn ap_rep_in(token: &[u8]) -> Result<Option<ApRep>, ()> {
    let gss: Vec<u8> = if token.first() == Some(&0xa1) {
        let targ: NegTokenTarg1 = picky_asn1_der::from_bytes(token).map_err(|_| ())?;
        if targ.0.neg_result.0.as_ref().is_some_and(|r| r.0.0 == NEG_REJECT) {
            return Err(());
        }
        match targ.0.response_token.0 {
            Some(r) => r.0.0,
            None => return Ok(None),
        }
    } else {
        token.to_vec()
    };
    let msg = KrbMessage::<Asn1RawDer>::decode_application_krb_message(&gss).map_err(|_| ())?.0;
    if msg.krb5_token_id != AP_REP_TOKEN_ID {
        return Err(());
    }
    picky_asn1_der::from_bytes(&msg.krb_msg.0).map(Some).map_err(|_| ())
}

/// The server's AP-REP checked against the token that was sent: it must decrypt with the
/// ticket's session key, and repeat the authenticator's `ctime` and `cusec`. A false one is a
/// refused ticket, like the one `sspi` would refuse; an answer with no AP-REP in it is not
/// checked (some servers send none).
pub(crate) fn finish_cached(ap: &CachedAp, server_token: &[u8]) -> Result<(), KerberosFailure> {
    let refused = KerberosFailure::Problem(KerberosProblem::TicketRefused);
    let checked = catch_unwind(AssertUnwindSafe(|| -> Result<(), ()> {
        let Some(ap_rep) = ap_rep_in(server_token)? else { return Ok(()) };
        // The key is open only here, for the check: its copy in clear is sspi's `SecretSlice`.
        let part = ap.key.open(|bytes| {
            if bytes.is_empty() || bytes.len() != ap.key.len() {
                return Err(());
            }
            let mut params = EncryptionParams::default_for_client();
            params.encryption_type = Some(ap.key.suite());
            params.session_key = Some(bytes.to_vec().into());
            let key = params.session_key.as_ref().ok_or(())?;
            decrypt_ap_rep(&ap_rep, key, &params).map_err(|_| ())
        })?;
        // By value: a server that writes the INTEGER with a redundant leading zero is read the same.
        let trimmed = |b: &[u8]| b.iter().skip_while(|x| **x == 0).copied().collect::<Vec<u8>>();
        let same_usec = trimmed(part.0.cusec.0.as_unsigned_bytes_be()) == trimmed(&ap.cusec.to_be_bytes());
        (part.0.ctime.0 == ap.ctime && same_usec).then_some(()).ok_or(())
    }));
    match checked {
        Ok(Ok(())) => Ok(()),
        _ => Err(refused),
    }
}

/// Whether [`finish_cached`] accepts these bytes as a server's answer to a token of a fixed
/// kept ticket (a session key and an authenticator time of its own): what the fuzz target
/// calls, to see that hostile bytes only ever give `true` or `false`.
pub fn server_answer_is_accepted(server_token: &[u8]) -> bool {
    let Some(ctime) = kerberos_time(1_800_000_000) else { return false };
    finish_cached(&CachedAp { key: SessionKey::aes256([0x5a; 32]), ctime, cusec: 123_456 }, server_token).is_ok()
}

#[cfg(test)]
mod tests;
