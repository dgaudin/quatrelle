// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS's « Kerberos only » mode: it answers 401 with `WWW-Authenticate: Negotiate`
//! (and `NTLM` too when asked), checks the AP-REQ with the service's key through `sspi`'s
//! server side, and checks the TLS channel binding itself with `picky-krb` (`sspi`'s acceptor
//! does not): the MD5 of the channel bindings sits at bytes 4..20 of the authenticator's
//! checksum (RFC 4121 §4.1.1.1). Like MIT krb5, it refuses AP options that aren't four bytes.
//! Test double only — this Kerberos is never in the product.
//! Nothing secret is kept: the tokens are counted, not stored.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use picky_asn1::restricted_string::IA5String;
use picky_asn1::wrapper::{Asn1SequenceOf, ExplicitContextTag0, ExplicitContextTag1, IntegerAsn1};
use picky_krb::constants::key_usages::{AP_REQ_AUTHENTICATOR, TICKET_REP};
use picky_krb::crypto::CipherSuite;
use picky_krb::data_types::{Authenticator, EncTicketPart, KerberosStringAsn1, PrincipalName};
use picky_krb::gss_api::{ApplicationTag0, GssApiNegInit, KrbMessage};
use picky_krb::messages::ApReq;
use sspi::kerberos::ServerProperties;
use sspi::{
    BufferType, CredentialUse, DataRepresentation, Negotiate, NegotiateConfig, SecurityBuffer, SecurityStatus, ServerRequestFlags, Sspi, SspiImpl,
};

use crate::exchange::kerberos::KdcClient;

/// What the fake EWS was asked of its Kerberos sign-in: AP-REQs checked, and how many refused.
#[derive(Clone, Default)]
pub struct KerbSeen {
    pub checked: usize,
    pub refused: usize,
    /// The base64 of each `Negotiate` token received, in order (test memory only, so a test
    /// can check none of them reached a log).
    pub tokens: Vec<String>,
}

/// The fake's « Kerberos only » mode.
#[derive(Clone)]
pub struct KerberosOnly {
    /// The service's AES256 key, the same one the fake KDC encrypts the tickets with.
    pub service_key: Vec<u8>,
    /// Every AP-REQ is refused (401 again).
    pub refuse_ticket: bool,
    /// The AP-REP sent back is made with another key: the client must refuse it.
    pub wrong_ap_rep: bool,
    /// The AP-REP sent back is the one of the token accepted before (a replayed answer, for
    /// another authenticator): the client must refuse it. The first token gets its own.
    pub replay_ap_rep: bool,
    /// The AP-REP of the last token accepted (what `replay_ap_rep` sends back).
    last_ap_rep: Arc<Mutex<Option<Vec<u8>>>>,
    /// The 401 also offers `NTLM`, so a Négocier account may fall back to it.
    pub offer_ntlm_too: bool,
    /// NTLM is refused even under the `Negotiate` name (a server that wants Kerberos only):
    /// 401 again, offering `Negotiate` alone.
    pub refuse_ntlm: bool,
    /// The AP-REQ is accepted (counted), but the answer is a 500, not the operation's.
    pub fail_after_ticket: bool,
    /// The channel binding the server expects (the MD5 of the `SEC_CHANNEL_BINDINGS` whose
    /// application data is the TLS `tls-server-end-point`), when there is one: plain HTTP
    /// has none.
    pub expected_binding: Option<[u8; 16]>,
    /// A gateway that forgets the sign-in after every request (nginx in front of gromox): each
    /// request on a connection is told 401 again, and wants a new token.
    pub forget_each: bool,
    /// The next this-many tokens are refused (401 again), whatever they hold: a server that
    /// no longer takes a ticket the client kept. Shared by every clone, so a test sets it after
    /// the server started ([`KerberosOnly::refuse_next`]).
    pub refuse_tokens: Arc<AtomicUsize>,
    /// The next this-many good tokens are answered 401 with a token of the server's: it wants
    /// another before it lets the client in (the clocks apart, say).
    pub ask_again: Arc<AtomicUsize>,
    /// What a success says after `Negotiate`, instead of the AP-REP.
    pub says_instead: Option<String>,
    /// What was checked.
    pub seen: Arc<Mutex<KerbSeen>>,
}

impl KerberosOnly {
    pub fn new(service_key: Vec<u8>) -> Self {
        KerberosOnly {
            service_key,
            refuse_ticket: false,
            wrong_ap_rep: false,
            replay_ap_rep: false,
            last_ap_rep: Arc::new(Mutex::new(None)),
            offer_ntlm_too: false,
            refuse_ntlm: false,
            fail_after_ticket: false,
            expected_binding: None,
            forget_each: false,
            refuse_tokens: Arc::new(AtomicUsize::new(0)),
            ask_again: Arc::new(AtomicUsize::new(0)),
            says_instead: None,
            seen: Arc::new(Mutex::new(KerbSeen::default())),
        }
    }

    /// The challenges its 401 offers.
    pub fn challenges(&self) -> Vec<String> {
        let mut v = vec!["Negotiate".to_string()];
        if self.offer_ntlm_too {
            v.push("NTLM".to_string());
        }
        v
    }

    /// Refuse the next `n` tokens.
    pub fn refuse_next(&self, n: usize) {
        self.refuse_tokens.store(n, Ordering::SeqCst);
    }

    /// Whether this token, a good one, is to be followed by another.
    pub fn wants_another(&self) -> bool {
        let left = self.ask_again.load(Ordering::SeqCst);
        self.ask_again.store(left.saturating_sub(1), Ordering::SeqCst);
        left > 0
    }

    /// What was checked so far.
    pub fn seen(&self) -> KerbSeen {
        self.seen.lock().unwrap().clone()
    }
}

/// The AP-REQ out of a `Negotiate` token — raw GSS token or SPNEGO-wrapped — with the service
/// name the ticket names.
fn ap_req_of(token: &[u8]) -> Result<(ApReq, PrincipalName), String> {
    let krb: ApplicationTag0<KrbMessage<ApReq>> = match KrbMessage::decode_application_krb_message(token) {
        Ok(k) => k,
        Err(_) => {
            let init: ApplicationTag0<GssApiNegInit> = picky_asn1_der::from_bytes(token).map_err(|e| format!("not a SPNEGO NegTokenInit: {e}"))?;
            let mech = init.0.neg_token_init.0.mech_token.0.map(|t| t.0.0).ok_or("no mechToken in the NegTokenInit")?;
            KrbMessage::decode_application_krb_message(&mech).map_err(|e| format!("not an AP-REQ: {e}"))?
        }
    };
    let ap_req = krb.0.krb_msg;
    let sname = ap_req.0.ticket.0.0.sname.0.clone();
    Ok((ap_req, sname))
}

/// AD-AUTH-DATA-AP-OPTIONS (MS-KILE 3.2.5.8): the authorization data `sspi` puts beside a
/// channel binding, with `KERB_AP_OPTIONS_CBT`.
const AD_AP_OPTIONS: u8 = 143;

/// The authenticator, decrypted with the session key of the ticket it comes with.
fn authenticator_of(ap_req: &ApReq, service_key: &[u8]) -> Result<Authenticator, String> {
    let ticket_enc = &ap_req.0.ticket.0.0.enc_part.0;
    let cipher = CipherSuite::try_from(ticket_enc.etype.0.0.as_slice()).map_err(|e| e.to_string())?.cipher();
    let encoded = cipher.decrypt(service_key, TICKET_REP, &ticket_enc.cipher.0.0).map_err(|e| format!("ticket: {e}"))?;
    let enc_part: EncTicketPart = picky_asn1_der::from_bytes(&encoded).map_err(|e| format!("ticket enc-part: {e}"))?;
    let session_key = enc_part.0.key.0.key_value.0.0;
    let auth_enc = &ap_req.0.authenticator.0;
    let cipher = CipherSuite::try_from(auth_enc.etype.0.0.as_slice()).map_err(|e| e.to_string())?.cipher();
    let encoded = cipher.decrypt(&session_key, AP_REQ_AUTHENTICATOR, &auth_enc.cipher.0.0).map_err(|e| format!("authenticator: {e}"))?;
    picky_asn1_der::from_bytes(&encoded).map_err(|e| format!("authenticator: {e}"))
}

/// The channel binding the authenticator carries, if any: bytes 4..20 of its checksum.
fn binding_of(authenticator: &Authenticator) -> Option<[u8; 16]> {
    let cksum = authenticator.0.cksum.0.as_ref().map(|c| &c.0.checksum.0.0)?;
    <[u8; 16]>::try_from(cksum.get(4..20)?).ok()
}

/// The authenticator's AP options as MIT krb5 reads them (`check_cbt`): an
/// AD-AUTH-DATA-AP-OPTIONS element is one 32-bit little-endian integer, and any other length
/// is refused (`KRB5KRB_AP_ERR_MSG_TYPE`, « Invalid message type »). `None` without one.
fn ap_options_of(authenticator: &Authenticator) -> Result<Option<u32>, String> {
    let Some(data) = authenticator.0.authorization_data.0.as_ref() else { return Ok(None) };
    // The type is a DER integer: 143 is `00 8f`.
    let is_ap_options = |ty: &[u8]| ty.iter().skip_while(|b| **b == 0).eq([AD_AP_OPTIONS].iter());
    let found: Vec<&Vec<u8>> = data.0.0.iter().filter(|ad| is_ap_options(&ad.ad_type.0.0)).map(|ad| &ad.ad_data.0.0).collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => <[u8; 4]>::try_from(one.as_slice())
            .map(|b| Some(u32::from_le_bytes(b)))
            .map_err(|_| format!("Invalid message type: AD-AUTH-DATA-AP-OPTIONS on {} bytes, not 4", one.len())),
        _ => Err("Invalid message type: more than one AD-AUTH-DATA-AP-OPTIONS".to_string()),
    }
}

/// The authenticator a `Negotiate` token carries, decrypted with the service's key (for the
/// tests: its checksum, its time, its sub-key and sequence number).
pub fn authenticator_in(k: &KerberosOnly, token: &[u8]) -> Result<Authenticator, String> {
    let (ap_req, _) = ap_req_of(token)?;
    authenticator_of(&ap_req, &k.service_key)
}

/// The AP options a `Negotiate` token's authenticator carries, read as MIT krb5 reads them.
pub fn ap_options(k: &KerberosOnly, token: &[u8]) -> Result<Option<u32>, String> {
    let (ap_req, _) = ap_req_of(token)?;
    ap_options_of(&authenticator_of(&ap_req, &k.service_key)?)
}

fn principal(name_type: u8, parts: &[String]) -> Result<PrincipalName, String> {
    let strings = parts
        .iter()
        .map(|p| IA5String::from_string(p.clone()).map(KerberosStringAsn1::from).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PrincipalName {
        name_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![name_type])),
        name_string: ExplicitContextTag1::from(Asn1SequenceOf::from(strings)),
    })
}

/// Check one `Negotiate` token: the binding when one is expected, then the AP-REQ through
/// `sspi`'s server side (which makes the AP-REP). Returns the AP-REP's token to send back,
/// or the refusal.
pub fn accept(k: &KerberosOnly, token: &[u8]) -> Result<Vec<u8>, String> {
    k.seen.lock().unwrap().tokens.push(crate::imap::base64(token));
    // A compare-and-swap loop: `fetch_update` is deprecated in newer toolchains.
    let mut left = k.refuse_tokens.load(Ordering::SeqCst);
    let once = loop {
        let Some(less) = left.checked_sub(1) else { break false };
        match k.refuse_tokens.compare_exchange_weak(left, less, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break true,
            Err(now) => left = now,
        }
    };
    if k.refuse_ticket || once {
        k.seen.lock().unwrap().refused += 1;
        return Err("the server refuses the ticket".to_string());
    }
    let (ap_req, sname) = ap_req_of(token)?;
    // MIT's acceptor refuses AP options it can't read, whether or not it checks the binding.
    // An authenticator that doesn't decrypt is left to `sspi`'s acceptor below, as before.
    let authenticator = authenticator_of(&ap_req, &k.service_key);
    if let Ok(a) = &authenticator
        && let Err(e) = ap_options_of(a)
    {
        k.seen.lock().unwrap().refused += 1;
        return Err(e);
    }
    if let Some(expected) = k.expected_binding {
        let got = binding_of(&authenticator?);
        if got != Some(expected) {
            k.seen.lock().unwrap().refused += 1;
            return Err("the channel binding is wrong".to_string());
        }
    }
    k.seen.lock().unwrap().checked += 1;
    // sspi's acceptor, with the service key and the ticket's own service name.
    let key = if k.wrong_ap_rep { vec![0x5au8; 32] } else { k.service_key.clone() };
    let parts = sname.name_string.0.0.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let name_type = sname.name_type.0.0.first().copied().unwrap_or(2);
    let props = ServerProperties {
        mech_types: picky_krb::gss_api::MechTypeList::from(Vec::new()),
        max_time_skew: Duration::from_secs(300),
        ticket_decryption_key: Some(key.into()),
        service_name: principal(name_type, &parts)?,
        additional_service_keys: Vec::new(),
        user: None,
        client: None,
        authenticators_cache: Default::default(),
    };
    let config = sspi::KerberosConfig::new(sspi::KdcResolution::KdcUrl(None), "FAKE-EWS".to_string());
    let server_config = sspi::KerberosServerConfig { kerberos_config: config, server_properties: props };
    let negotiate_config = NegotiateConfig::new(Box::new(server_config), Some("kerberos,!ntlm".to_string()), "FAKE-EWS".to_string());
    let mut server = Negotiate::new_server_authorizing_externally(negotiate_config).map_err(|e| e.to_string())?;
    let mut creds =
        server.acquire_credentials_handle().with_credential_use(CredentialUse::Inbound).execute(&mut server).map_err(|e| e.to_string())?;
    let mut input = vec![SecurityBuffer::new(token.to_vec(), BufferType::Token)];
    let mut output = vec![SecurityBuffer::new(Vec::new(), BufferType::Token)];
    let no_kdc = KdcClient::new(vec![]);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let builder = server
            .accept_security_context()
            .with_credentials_handle(&mut creds.credentials_handle)
            .with_context_requirements(ServerRequestFlags::MUTUAL_AUTH)
            .with_target_data_representation(DataRepresentation::Native)
            .with_input(&mut input)
            .with_output(&mut output);
        server.accept_security_context_impl(builder).map(|mut g| g.resolve_with_client(&no_kdc))
    }));
    let result = match result {
        Ok(Ok(Ok(r))) => r,
        Ok(Ok(Err(e))) => return Err(format!("sspi accept: {e}")),
        _ => return Err("sspi accept panicked".to_string()),
    };
    if result.status != SecurityStatus::Ok {
        return Err(format!("the acceptor's status: {:?}", result.status));
    }
    let own = output.remove(0).buffer;
    let mut last = k.last_ap_rep.lock().unwrap();
    let answer = if k.replay_ap_rep { last.clone().unwrap_or_else(|| own.clone()) } else { own.clone() };
    *last = Some(own);
    Ok(answer)
}

/// The MD5 of the channel bindings with `app_data` as application data and no addresses —
/// what the client put at bytes 4..20 of the authenticator's checksum (the same sum `sspi`
/// makes: type+length+value for each of the three parts).
pub fn binding_md5(app_data: &[u8]) -> [u8; 16] {
    crate::stream::binding::ntlm_hash(app_data)
}
