// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake KDC of the tests: TCP on the loopback, speaking Kerberos to `sspi`'s client over
//! `picky-krb`, for the realm `EXAMPLE.ORG`, the user `ana` and the service
//! `HTTP/mail.example.org`. Test code only: this Kerberos is never in the product. Every value
//! here is fabricated for the tests — no real password, key or ticket.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use picky_asn1::date::GeneralizedTime;
use picky_asn1::restricted_string::IA5String;
use picky_asn1::wrapper::{
    Asn1SequenceOf, ExplicitContextTag0, ExplicitContextTag1, ExplicitContextTag2, ExplicitContextTag3, ExplicitContextTag4, ExplicitContextTag5,
    ExplicitContextTag6, ExplicitContextTag7, ExplicitContextTag9, ExplicitContextTag10, ExplicitContextTag12, IntegerAsn1, OctetStringAsn1,
    Optional,
};
use picky_krb::constants::error_codes::{
    KDC_ERR_C_PRINCIPAL_UNKNOWN, KDC_ERR_CLIENT_REVOKED, KDC_ERR_ETYPE_NOSUPP, KDC_ERR_KEY_EXPIRED, KDC_ERR_PREAUTH_FAILED, KDC_ERR_PREAUTH_REQUIRED,
    KDC_ERR_S_PRINCIPAL_UNKNOWN, KDC_ERR_WRONG_REALM, KRB_AP_ERR_SKEW,
};
use picky_krb::constants::etypes::AES256_CTS_HMAC_SHA1_96;
use picky_krb::constants::key_usages::{AS_REP_ENC, TGS_REP_ENC_SESSION_KEY, TGS_REP_ENC_SUB_KEY, TGS_REQ_PA_DATA_AP_REQ_AUTHENTICATOR, TICKET_REP};
use picky_krb::constants::types::{
    AS_REP_MSG_TYPE, KRB_ERROR_MSG_TYPE, PA_ENC_TIMESTAMP, PA_ENC_TIMESTAMP_KEY_USAGE, PA_ETYPE_INFO2_TYPE, PA_TGS_REQ_TYPE, TGS_REP_MSG_TYPE,
};
use picky_krb::crypto::CipherSuite;
use picky_krb::data_types::{
    Authenticator, EncTicketPart, EncTicketPartInner, EncryptedData, EncryptionKey, EtypeInfo2Entry, KerberosFlags, KerberosStringAsn1, KerberosTime,
    LastReq, LastReqInner, Microseconds, PaData, PaEncTsEnc, PrincipalName, Realm, Ticket, TicketInner, TransitedEncoding,
};
use picky_krb::messages::{
    ApReq, ApReqInner, AsRep, AsReq, EncAsRepPart, EncKdcRepPart, EncTgsRepPart, KdcRep, KdcReq, KdcReqBody, KrbError, KrbErrorInner, TgsRep, TgsReq,
};
use rand_core::{Rng as _, UnwrapErr};

/// The realm of the fake.
pub const REALM: &str = "EXAMPLE.ORG";
/// The user the fake knows.
pub const USER: &str = "ana";
/// The user's password — fabricated for the tests, not a secret.
pub const PASSWORD_STR: &str = "a fabricated test password, not a secret";
/// The same, as bytes.
pub const PASSWORD: &[u8] = PASSWORD_STR.as_bytes();
/// The salt the fake advertises (`REALM` + user name, as a KDC does).
pub const SALT: &str = "EXAMPLE.ORGana";
/// The service the fake issues tickets for.
pub const SERVICE: &str = "HTTP/mail.example.org";

/// How the fake answers: `Normal`, or one refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KdcMode {
    Normal,
    /// Every pre-authentication is refused (a wrong password): `KDC_ERR_PREAUTH_FAILED`.
    RefusePreauth,
    /// The clock differs: `KRB_AP_ERR_SKEW`.
    Skew,
    /// The clock differs once: the first pre-authentication gets `KRB_AP_ERR_SKEW`, the client
    /// retries with the corrected time and the rest succeeds (sspi's `retried_skew`).
    SkewOnce,
    /// Only RC4 is offered: `KDC_ERR_ETYPE_NOSUPP` (the client never uses RC4).
    Rc4Only,
    /// The service is unknown: `KDC_ERR_S_PRINCIPAL_UNKNOWN` in the TGS.
    UnknownService,
    /// The user is unknown: `KDC_ERR_S_PRINCIPAL_UNKNOWN` in the AS.
    UnknownClient,
    /// The account is revoked: `KDC_ERR_CLIENT_REVOKED`.
    Revoked,
    /// The key expired: `KDC_ERR_KEY_EXPIRED`.
    KeyExpired,
    /// A referral to another realm: `KDC_ERR_WRONG_REALM`.
    OtherRealm,
    /// Nonsense bytes.
    Junk,
    /// A length prefix of 2 Gio.
    HugeLength,
    /// The connection is closed at once.
    Close,
    /// Nothing is ever written.
    Silent,
}

/// The fake KDC: its port, what it was asked, and the service's key for the fake EWS.
pub struct FakeKdc {
    port: u16,
    as_requests: Arc<Mutex<usize>>,
    tgs_requests: Arc<Mutex<usize>>,
    tgs_snames: Arc<Mutex<Vec<String>>>,
    offered_etypes: Arc<Mutex<Vec<u8>>>,
    service_key: Vec<u8>,
    /// How long the service tickets it issues live, in seconds (the TGT's stays a day).
    ticket_secs: Arc<AtomicU64>,
}

impl FakeKdc {
    /// Start the fake on a loopback port; it runs until the test process ends.
    pub fn start(mode: KdcMode) -> FakeKdc {
        Self::start_serving(mode, false)
    }

    /// Start the fake, issuing a ticket for any service name asked (the EWS tests sign in to
    /// `HTTP/127.0.0.1`, not to `mail.example.org`): the ticket is always chiffré with the one
    /// service key the fake EWS checks with.
    pub fn start_serving_any_service(mode: KdcMode) -> FakeKdc {
        Self::start_serving(mode, true)
    }

    /// Start the fake on an address of its own (an IPv6 loopback for the IPv6 tests), issuing a
    /// ticket for any service name asked.
    pub fn start_on_serving_any_service(at: &str, mode: KdcMode) -> FakeKdc {
        Self::start_serving_on(at, mode, true)
    }

    fn start_serving(mode: KdcMode, any_service: bool) -> FakeKdc {
        Self::start_serving_on("127.0.0.1:0", mode, any_service)
    }

    fn start_serving_on(at: &str, mode: KdcMode, any_service: bool) -> FakeKdc {
        let l = TcpListener::bind(at).unwrap();
        let port = l.local_addr().unwrap().port();
        let kdc = FakeKdc {
            port,
            as_requests: Arc::new(Mutex::new(0)),
            tgs_requests: Arc::new(Mutex::new(0)),
            tgs_snames: Arc::new(Mutex::new(Vec::new())),
            offered_etypes: Arc::new(Mutex::new(Vec::new())),
            service_key: random_key(),
            ticket_secs: Arc::new(AtomicU64::new(DAY_SECS)),
        };
        let state = Arc::new(Mutex::new(KdcState {
            mode,
            any_service,
            krbtgt_key: random_key(),
            user_key: user_key(),
            as_requests: kdc.as_requests.clone(),
            tgs_requests: kdc.tgs_requests.clone(),
            tgs_snames: kdc.tgs_snames.clone(),
            offered_etypes: kdc.offered_etypes.clone(),
            service_key: kdc.service_key.clone(),
            ticket_secs: kdc.ticket_secs.clone(),
            skew_done: std::sync::atomic::AtomicBool::new(false),
        }));
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(s) = conn else { continue };
                let state = state.clone();
                std::thread::spawn(move || serve_connection(s, state));
            }
        });
        kdc
    }

    /// The service tickets it issues from now on live this long (a day by default).
    pub fn with_ticket_lifetime(self, lives: std::time::Duration) -> FakeKdc {
        self.ticket_secs.store(lives.as_secs(), Ordering::SeqCst);
        self
    }

    /// Its port (the account's confirmed controller is `127.0.0.1:<port>`).
    pub fn port(&self) -> u16 {
        self.port
    }

    /// AS-REQs seen.
    pub fn as_requests(&self) -> usize {
        *self.as_requests.lock().unwrap()
    }

    /// TGS-REQs seen.
    pub fn tgs_requests(&self) -> usize {
        *self.tgs_requests.lock().unwrap()
    }

    /// The etypes each AS-REQ announced, in order (the client's own list).
    pub fn offered_etypes(&self) -> Vec<u8> {
        self.offered_etypes.lock().unwrap().clone()
    }

    /// The service names asked for in the TGS-REQs, in order.
    pub fn tgs_snames(&self) -> Vec<String> {
        self.tgs_snames.lock().unwrap().clone()
    }

    /// The key of `HTTP/mail.example.org`, for the fake EWS to check the AP-REQ with.
    pub fn service_key(&self) -> Vec<u8> {
        self.service_key.clone()
    }
}

struct KdcState {
    mode: KdcMode,
    any_service: bool,
    krbtgt_key: Vec<u8>,
    user_key: Vec<u8>,
    as_requests: Arc<Mutex<usize>>,
    tgs_requests: Arc<Mutex<usize>>,
    tgs_snames: Arc<Mutex<Vec<String>>>,
    offered_etypes: Arc<Mutex<Vec<u8>>>,
    service_key: Vec<u8>,
    ticket_secs: Arc<AtomicU64>,
    /// `SkewOnce`: the skew was already answered once.
    skew_done: std::sync::atomic::AtomicBool,
}

fn user_key() -> Vec<u8> {
    CipherSuite::Aes256CtsHmacSha196.cipher().generate_key_from_password(PASSWORD, SALT.as_bytes()).unwrap()
}

fn random_key() -> Vec<u8> {
    let mut key = vec![0u8; 32];
    UnwrapErr(getrandom::SysRng).fill_bytes(&mut key);
    key
}

/// One principal name.
fn principal(name_type: u8, parts: &[&str]) -> PrincipalName {
    PrincipalName {
        name_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![name_type])),
        name_string: ExplicitContextTag1::from(Asn1SequenceOf::from(
            parts.iter().map(|p| KerberosStringAsn1::from(IA5String::from_string(p.to_string()).unwrap())).collect::<Vec<_>>(),
        )),
    }
}

fn realm() -> Realm {
    Realm::from(IA5String::from_string(REALM.to_string()).unwrap())
}

/// A day, in seconds: how long a ticket lives unless a test says otherwise.
const DAY_SECS: u64 = 86_400;

fn lives_for(secs: u64) -> time::Duration {
    time::Duration::seconds(i64::try_from(secs).unwrap_or(i64::MAX))
}

fn now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

fn kerberos_time(t: time::OffsetDateTime) -> KerberosTime {
    KerberosTime::from(GeneralizedTime::from(t))
}

/// One `KRB-ERROR` with this code and no e-data.
fn krb_error(code: u32) -> Vec<u8> {
    let t = now();
    let e = KrbError::from(KrbErrorInner {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![KRB_ERROR_MSG_TYPE])),
        ctime: Optional::from(None),
        cusec: Optional::from(None),
        stime: ExplicitContextTag4::from(kerberos_time(t)),
        susec: ExplicitContextTag5::from(Microseconds::from(t.microsecond().to_be_bytes().to_vec())),
        error_code: ExplicitContextTag6::from(code),
        crealm: Optional::from(None),
        cname: Optional::from(None),
        realm: ExplicitContextTag9::from(realm()),
        sname: ExplicitContextTag10::from(principal(2, &["krbtgt", REALM])),
        e_text: Optional::from(None),
        e_data: Optional::from(None),
    });
    picky_asn1_der::to_vec(&e).unwrap()
}

/// The ETYPE-INFO2 the pre-authentication error carries: the etypes offered and the salt.
fn etype_info2(etypes: &[usize]) -> Vec<u8> {
    let entries = etypes
        .iter()
        .map(|e| EtypeInfo2Entry {
            etype: ExplicitContextTag0::from(IntegerAsn1::from(vec![u8::try_from(*e).unwrap()])),
            salt: Optional::from(Some(ExplicitContextTag1::from(KerberosStringAsn1::from(IA5String::from_string(SALT.to_string()).unwrap())))),
            s2kparams: Optional::from(None),
        })
        .collect::<Vec<_>>();
    picky_asn1_der::to_vec(&Asn1SequenceOf::from(entries)).unwrap()
}

/// A `KRB-ERROR` with e-data (the ETYPE-INFO2, and an empty PA-ENC-TIMESTAMP, as a KDC sends).
fn krb_error_preauth(code: u32, etypes: &[usize]) -> Vec<u8> {
    let t = now();
    let mut padata = vec![PaData {
        padata_type: ExplicitContextTag1::from(IntegerAsn1::from(PA_ETYPE_INFO2_TYPE.to_vec())),
        padata_data: ExplicitContextTag2::from(OctetStringAsn1::from(etype_info2(etypes))),
    }];
    if code == KDC_ERR_PREAUTH_REQUIRED {
        padata.push(PaData {
            padata_type: ExplicitContextTag1::from(IntegerAsn1::from(PA_ENC_TIMESTAMP.to_vec())),
            padata_data: ExplicitContextTag2::from(OctetStringAsn1::from(Vec::new())),
        });
    }
    let e = KrbError::from(KrbErrorInner {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![KRB_ERROR_MSG_TYPE])),
        ctime: Optional::from(None),
        cusec: Optional::from(None),
        stime: ExplicitContextTag4::from(kerberos_time(t)),
        susec: ExplicitContextTag5::from(Microseconds::from(t.microsecond().to_be_bytes().to_vec())),
        error_code: ExplicitContextTag6::from(code),
        crealm: Optional::from(None),
        cname: Optional::from(None),
        realm: ExplicitContextTag9::from(realm()),
        sname: ExplicitContextTag10::from(principal(2, &["krbtgt", REALM])),
        e_text: Optional::from(None),
        e_data: Optional::from(Some(ExplicitContextTag12::from(OctetStringAsn1::from(
            picky_asn1_der::to_vec(&Asn1SequenceOf::from(padata)).unwrap(),
        )))),
    });
    picky_asn1_der::to_vec(&e).unwrap()
}

/// A ticket for `sname`, its enc-part chiffré with `service_key`, holding `session_key` for `cname`.
fn make_ticket(
    session_key: Vec<u8>,
    service_key: &[u8],
    kdc_options: KerberosFlags,
    sname: PrincipalName,
    cname: PrincipalName,
    lives: u64,
) -> Ticket {
    let auth_time = now();
    let end_time = auth_time + lives_for(lives);
    let enc_part = EncTicketPart::from(EncTicketPartInner {
        flags: ExplicitContextTag0::from(kdc_options),
        key: ExplicitContextTag1::from(EncryptionKey {
            key_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![AES256_CTS_HMAC_SHA1_96 as u8])),
            key_value: ExplicitContextTag1::from(OctetStringAsn1::from(session_key)),
        }),
        crealm: ExplicitContextTag2::from(realm()),
        cname: ExplicitContextTag3::from(cname),
        transited: ExplicitContextTag4::from(TransitedEncoding {
            tr_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![0])),
            contents: ExplicitContextTag1::from(OctetStringAsn1::from(vec![1])),
        }),
        auth_time: ExplicitContextTag5::from(kerberos_time(auth_time)),
        starttime: Optional::from(None),
        endtime: ExplicitContextTag7::from(kerberos_time(end_time)),
        renew_till: Optional::from(None),
        caddr: Optional::from(None),
        authorization_data: Optional::from(None),
    });
    let cipher = CipherSuite::Aes256CtsHmacSha196.cipher();
    let enc = cipher.encrypt(service_key, TICKET_REP, &picky_asn1_der::to_vec(&enc_part).unwrap()).unwrap();
    Ticket::from(TicketInner {
        tkt_vno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        realm: ExplicitContextTag1::from(realm()),
        sname: ExplicitContextTag2::from(sname),
        enc_part: ExplicitContextTag3::from(EncryptedData {
            etype: ExplicitContextTag0::from(IntegerAsn1::from(vec![AES256_CTS_HMAC_SHA1_96 as u8])),
            kvno: Optional::from(None),
            cipher: ExplicitContextTag2::from(OctetStringAsn1::from(enc)),
        }),
    })
}

/// The enc-part of an AS-REP or TGS-REP, encrypted with `key`.
#[allow(clippy::too_many_arguments)] // a test double's one-off builder, each argument a field of the part
fn enc_kdc_rep_part(
    session_key: Vec<u8>,
    nonce: IntegerAsn1,
    kdc_options: KerberosFlags,
    sname: PrincipalName,
    key: &[u8],
    usage: i32,
    as_rep: bool,
    lives: u64,
) -> EncryptedData {
    let auth_time = now();
    let end_time = auth_time + lives_for(lives);
    let part = EncKdcRepPart {
        key: ExplicitContextTag0::from(EncryptionKey {
            key_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![AES256_CTS_HMAC_SHA1_96 as u8])),
            key_value: ExplicitContextTag1::from(OctetStringAsn1::from(session_key)),
        }),
        last_req: ExplicitContextTag1::from(LastReq::from(vec![LastReqInner {
            lr_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![0])),
            lr_value: ExplicitContextTag1::from(kerberos_time(auth_time - time::Duration::hours(1))),
        }])),
        nonce: ExplicitContextTag2::from(nonce),
        key_expiration: Optional::from(None),
        flags: ExplicitContextTag4::from(kdc_options),
        auth_time: ExplicitContextTag5::from(kerberos_time(auth_time)),
        start_time: Optional::from(None),
        end_time: ExplicitContextTag7::from(kerberos_time(end_time)),
        renew_till: Optional::from(None),
        srealm: ExplicitContextTag9::from(realm()),
        sname: ExplicitContextTag10::from(sname),
        caddr: Optional::from(None),
        encrypted_pa_data: Optional::from(None),
    };
    let bytes =
        if as_rep { picky_asn1_der::to_vec(&EncAsRepPart::from(part)).unwrap() } else { picky_asn1_der::to_vec(&EncTgsRepPart::from(part)).unwrap() };
    let cipher = CipherSuite::Aes256CtsHmacSha196.cipher();
    let enc = cipher.encrypt(key, usage, &bytes).unwrap();
    EncryptedData {
        etype: ExplicitContextTag0::from(IntegerAsn1::from(vec![AES256_CTS_HMAC_SHA1_96 as u8])),
        kvno: Optional::from(None),
        cipher: ExplicitContextTag2::from(OctetStringAsn1::from(enc)),
    }
}

/// The AS exchange: pre-authentication in two steps, then the AS-REP with a TGT.
fn as_exchange(st: &KdcState, req: AsReq) -> Vec<u8> {
    *st.as_requests.lock().unwrap() += 1;
    let KdcReq { padata, req_body, .. } = req.0;
    let KdcReqBody { kdc_options, cname, sname, nonce, etype, .. } = req_body.0;
    let cname = cname.0.clone().map(|t| t.0).unwrap_or_else(|| principal(1, &[USER]));
    let sname = sname.0.clone().map(|t| t.0).unwrap_or_else(|| principal(2, &["krbtgt", REALM]));
    // The etypes the client announced: AES256 and AES128 only, never RC4.
    let offered = etype.0.0.iter().map(|e| e.0.first().copied().unwrap_or(0)).collect::<Vec<u8>>();
    st.offered_etypes.lock().unwrap().extend_from_slice(&offered);
    match st.mode {
        KdcMode::UnknownClient => return krb_error(KDC_ERR_C_PRINCIPAL_UNKNOWN),
        KdcMode::Revoked => return krb_error(KDC_ERR_CLIENT_REVOKED),
        KdcMode::KeyExpired => return krb_error(KDC_ERR_KEY_EXPIRED),
        KdcMode::OtherRealm => return krb_error(KDC_ERR_WRONG_REALM),
        KdcMode::Rc4Only => return krb_error(KDC_ERR_ETYPE_NOSUPP),
        _ => {}
    }
    let padata = padata.0.clone().unwrap_or_default();
    let timestamp = padata.0.iter().find(|p| p.padata_type.0.0 == PA_ENC_TIMESTAMP);
    let Some(timestamp) = timestamp else {
        // No pre-authentication: ask for it, with the etypes and the salt.
        return krb_error_preauth(KDC_ERR_PREAUTH_REQUIRED, &[AES256_CTS_HMAC_SHA1_96]);
    };
    let enc: EncryptedData = picky_asn1_der::from_bytes(&timestamp.padata_data.0.0).unwrap();
    let cipher = CipherSuite::try_from(enc.etype.0.0.as_slice()).unwrap().cipher();
    let decrypted = cipher.decrypt(&st.user_key, PA_ENC_TIMESTAMP_KEY_USAGE, &enc.cipher.0.0);
    let Ok(decrypted) = decrypted else {
        return krb_error(KDC_ERR_PREAUTH_FAILED);
    };
    let Ok(ts) = picky_asn1_der::from_bytes::<PaEncTsEnc>(&decrypted) else {
        return krb_error(KDC_ERR_PREAUTH_FAILED);
    };
    let client_time = time::OffsetDateTime::try_from(ts.patimestamp.0.0.clone()).unwrap();
    let skew = (client_time - now()).abs() > time::Duration::minutes(5) || st.mode == KdcMode::Skew;
    let skew_once = st.mode == KdcMode::SkewOnce && !st.skew_done.load(std::sync::atomic::Ordering::Relaxed);
    if skew || skew_once {
        if skew_once {
            st.skew_done.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        return krb_error(KRB_AP_ERR_SKEW);
    }
    if st.mode == KdcMode::RefusePreauth {
        return krb_error(KDC_ERR_PREAUTH_FAILED);
    }
    // A TGT: a random session key, in a ticket chiffré with the krbtgt key.
    let session_key = random_key();
    let krbtgt = principal(2, &["krbtgt", REALM]);
    let ticket = make_ticket(session_key.clone(), &st.krbtgt_key, kdc_options.0.clone(), krbtgt, cname.clone(), DAY_SECS);
    let enc_part = enc_kdc_rep_part(session_key, nonce.0, kdc_options.0, sname, &st.user_key, AS_REP_ENC, true, DAY_SECS);
    let rep = AsRep::from(KdcRep {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![AS_REP_MSG_TYPE])),
        padata: Optional::from(Some(ExplicitContextTag2::from(Asn1SequenceOf::from(vec![PaData {
            padata_type: ExplicitContextTag1::from(IntegerAsn1::from(PA_ETYPE_INFO2_TYPE.to_vec())),
            padata_data: ExplicitContextTag2::from(OctetStringAsn1::from(etype_info2(&[AES256_CTS_HMAC_SHA1_96]))),
        }])))),
        crealm: ExplicitContextTag3::from(realm()),
        cname: ExplicitContextTag4::from(cname),
        ticket: ExplicitContextTag5::from(ticket),
        enc_part: ExplicitContextTag6::from(enc_part),
    });
    picky_asn1_der::to_vec(&rep).unwrap()
}

/// The TGS exchange: the AP-REQ with the TGT checked, then the TGS-REP with the service ticket.
fn tgs_exchange(st: &KdcState, req: TgsReq) -> Vec<u8> {
    *st.tgs_requests.lock().unwrap() += 1;
    let KdcReq { padata, req_body, .. } = req.0;
    let KdcReqBody { kdc_options, sname, nonce, .. } = req_body.0;
    let sname = sname.0.clone().map(|t| t.0).unwrap_or_else(|| principal(2, &["krbtgt", REALM]));
    let sname_said = sname.name_string.0.0.iter().map(|s| s.0.to_string()).collect::<Vec<_>>().join("/");
    st.tgs_snames.lock().unwrap().push(sname_said.clone());
    if st.mode == KdcMode::UnknownService || (!st.any_service && sname_said != SERVICE) {
        return krb_error(KDC_ERR_S_PRINCIPAL_UNKNOWN);
    }
    let padata = padata.0.clone().ok_or_else(|| krb_error(KDC_ERR_PREAUTH_REQUIRED)).unwrap_or_default();
    let ap_req_pa = padata.0.iter().find(|p| p.padata_type.0.0 == PA_TGS_REQ_TYPE).unwrap();
    let ap_req: ApReq = picky_asn1_der::from_bytes(&ap_req_pa.padata_data.0.0).unwrap();
    let ApReqInner { ticket, authenticator, .. } = ap_req.0;
    let cipher = CipherSuite::Aes256CtsHmacSha196.cipher();
    // The TGT: its enc-part with the krbtgt key gives the session key and the client.
    let tgt_enc: EncTicketPart =
        picky_asn1_der::from_bytes(&cipher.decrypt(&st.krbtgt_key, TICKET_REP, &ticket.0.0.enc_part.0.cipher.0.0).unwrap()).unwrap();
    let session_key = tgt_enc.0.key.0.key_value.0.0.clone();
    // The authenticator, with the TGT's session key (or its subkey).
    let auth_enc = authenticator.0;
    let auth_cipher = CipherSuite::try_from(auth_enc.etype.0.0.as_slice()).unwrap().cipher();
    let authenticator: Authenticator =
        picky_asn1_der::from_bytes(&auth_cipher.decrypt(&session_key, TGS_REQ_PA_DATA_AP_REQ_AUTHENTICATOR, &auth_enc.cipher.0.0).unwrap()).unwrap();
    let (reply_key, usage) = if let Some(subkey) = authenticator.0.subkey.0.clone() {
        (subkey.0.key_value.0.0.clone(), TGS_REP_ENC_SUB_KEY)
    } else {
        (session_key.clone(), TGS_REP_ENC_SESSION_KEY)
    };
    // The service ticket, chiffré with the service's key; it names the client as the
    // authenticator does (the server checks the two match).
    let cname = authenticator.0.cname.0.clone();
    let session_key = random_key();
    let lives = st.ticket_secs.load(Ordering::SeqCst);
    let ticket = make_ticket(session_key.clone(), &st.service_key, kdc_options.0.clone(), sname.clone(), cname.clone(), lives);
    let enc_part = enc_kdc_rep_part(session_key, nonce.0, kdc_options.0, sname, &reply_key, usage, false, lives);
    let rep = TgsRep::from(KdcRep {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![TGS_REP_MSG_TYPE])),
        padata: Optional::from(None),
        crealm: ExplicitContextTag3::from(realm()),
        cname: ExplicitContextTag4::from(cname),
        ticket: ExplicitContextTag5::from(ticket),
        enc_part: ExplicitContextTag6::from(enc_part),
    });
    picky_asn1_der::to_vec(&rep).unwrap()
}

/// One connection: framed messages (4-byte big-endian length), one answer each.
fn serve_connection(mut s: TcpStream, st: Arc<Mutex<KdcState>>) {
    loop {
        let mut prefix = [0u8; 4];
        if s.read_exact(&mut prefix).is_err() {
            return;
        }
        let n = u32::from_be_bytes(prefix) as usize;
        if n > 256 * 1024 {
            return;
        }
        let mut msg = vec![0u8; n];
        if s.read_exact(&mut msg).is_err() {
            return;
        }
        let st = st.lock().unwrap();
        let answer = match st.mode {
            KdcMode::Close => return,
            KdcMode::Silent => {
                std::thread::sleep(Duration::from_secs(60));
                return;
            }
            KdcMode::HugeLength => {
                let _ = s.write_all(&0x7fff_ffffu32.to_be_bytes());
                return;
            }
            KdcMode::Junk => vec![0x6a, 0xff, 0xff, 0xff, 0x00, 0x01, 0x02],
            _ => match msg.first() {
                Some(0x6a) => match picky_asn1_der::from_bytes::<AsReq>(&msg) {
                    Ok(req) => as_exchange(&st, req),
                    Err(_) => krb_error(KDC_ERR_PREAUTH_FAILED),
                },
                Some(0x6c) => match picky_asn1_der::from_bytes::<TgsReq>(&msg) {
                    Ok(req) => tgs_exchange(&st, req),
                    Err(_) => krb_error(KDC_ERR_PREAUTH_FAILED),
                },
                _ => krb_error(KDC_ERR_PREAUTH_FAILED),
            },
        };
        let n = u32::try_from(answer.len()).unwrap();
        if s.write_all(&n.to_be_bytes()).and_then(|_| s.write_all(&answer)).is_err() {
            return;
        }
    }
}
