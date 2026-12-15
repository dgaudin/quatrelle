// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One Kerberos sign-in's context, made by `sspi` with Quatrelle's own `NetworkClient` for the
//! KDC: the SPNEGO token with the AP-REQ is built here (`first_token`), and the server's AP-REP
//! checked (`finish`). The context is closed to NTLM (`kerberos,!ntlm`), so the fallback is
//! Quatrelle's, never `sspi`'s. Every call into `sspi` is behind a `catch_unwind`: a panic
//! becomes a connection error. Nothing here is ever logged: the `Debug` is redacted by hand.

use std::panic::{AssertUnwindSafe, catch_unwind};

use quatrelle_model::addr::kerberos::KerberosProblem;
use sspi::{
    AcquireCredentialsHandleResult, AuthIdentity, BufferType, ClientRequestFlags, CredentialUse, DataRepresentation, InitializeSecurityContextResult,
    Negotiate, NegotiateConfig, SecurityBuffer, SecurityStatus, Sspi, SspiImpl, Username,
};

use super::guard;
use super::kdc::{KdcClient, SEND_DEADLINE};
use crate::NetError;

/// The computer name given to `sspi`; fabricated, it is only in the AS-REQ's cname-adjacent fields.
const COMPUTER: &str = "QUATRELLE";

/// What Kerberos could not do for an account, drawn from what the KDC exchanges showed
/// ([`KdcSeen`]) and the error code Quatrelle read itself — never from an error's text. A refused
/// password is not here: it is [`KerberosFailure::PasswordRefused`], which the caller turns into
/// `NetError::Auth`, the way a refused NTLM password is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KerberosFailure {
    /// The KDC refused the password (one single sending of it).
    PasswordRefused,
    /// One of the [`KerberosProblem`]s.
    Problem(KerberosProblem),
    /// No confirmed controller answered.
    Unreachable,
}

/// The channel bindings as `sspi` reads them back (`SEC_CHANNEL_BINDINGS`): no addresses, the
/// application data at offset 32. Built here only, at the right sizes — `ChannelBindings::from_bytes`
/// has unwraps, so it is never given bytes Quatrelle didn't build. `app_data` is the TLS
/// `tls-server-end-point` of the connection ([`crate::stream::binding::end_point`]).
pub fn channel_bindings_bytes(app_data: &[u8]) -> Vec<u8> {
    let app = app_data.len().min(4096);
    let mut out = Vec::with_capacity(32 + app);
    out.extend_from_slice(&0u32.to_le_bytes()); // initiator address type
    out.extend_from_slice(&0u32.to_le_bytes()); // initiator length
    out.extend_from_slice(&32u32.to_le_bytes()); // initiator offset
    out.extend_from_slice(&0u32.to_le_bytes()); // acceptor address type
    out.extend_from_slice(&0u32.to_le_bytes()); // acceptor length
    out.extend_from_slice(&32u32.to_le_bytes()); // acceptor offset
    out.extend_from_slice(&u32::try_from(app).unwrap_or(u32::MAX).to_le_bytes()); // application data length
    out.extend_from_slice(&32u32.to_le_bytes()); // application data offset
    out.extend_from_slice(&app_data[..app]);
    out
}

/// One Kerberos sign-in towards `HTTP/<host>`: the `sspi` context and the identity it was given.
/// The password lives here in memory only, and never in a `Debug`.
pub struct KerberosContext {
    sspi: Negotiate,
    name: String,
    password: String,
    /// `HTTP/<host>`, the host in lower case, without a port.
    target: String,
}

impl std::fmt::Debug for KerberosContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KerberosContext").field("target", &self.target).finish_non_exhaustive()
    }
}

/// Run `f` behind a `catch_unwind`: a panic in `sspi` or `picky-krb` is a connection error.
fn guarded<T>(f: impl FnOnce() -> sspi::Result<T>) -> Result<T, NetError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r.map_err(|e| NetError::Protocol(format!("sspi: {e}"))),
        Err(_) => Err(NetError::Protocol("sspi panicked".into())),
    }
}

impl KerberosContext {
    /// `name` is the principal (`user@REALM`, from [`quatrelle_model::addr::kerberos::kerberos_name`]),
    /// `password` the one kept in the keychain, `host` the EWS address's host (lower case, no
    /// port), `kdc` the connection's KDC client — its first confirmed controller is given to
    /// `sspi` as the KDC URL, so it doesn't look for the realm itself.
    pub fn new(name: &str, password: &str, host: &str, kdc: &KdcClient) -> Result<Self, NetError> {
        // The host as given, whole: an IPv6 literal (`2001:db8::1`, brackets stripped by
        // `host_of`) is one name, not cut at its first `:` — the SPN of an address is
        // `HTTP/<the address>`, without a port.
        let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        let target = format!("HTTP/{host}");
        let kerberos = sspi::KerberosConfig::new_with_kdc_url(&kdc.kdc_url(), COMPUTER.to_string());
        let config = NegotiateConfig::new(Box::new(kerberos), Some("kerberos,!ntlm".to_string()), COMPUTER.to_string());
        let sspi = guarded(|| Negotiate::new_client(config))?;
        let _ = Username::parse(name).map_err(|e| NetError::Protocol(format!("the login name: {e}")))?;
        Ok(KerberosContext { sspi, name: name.to_string(), password: password.to_string(), target })
    }

    /// The credentials handle of one exchange.
    fn acquire(&mut self) -> Result<AcquireCredentialsHandleResult<<Negotiate as SspiImpl>::CredentialsHandle>, NetError> {
        let username = Username::parse(&self.name).map_err(|e| NetError::Protocol(format!("the login name: {e}")))?;
        let credentials: sspi::Credentials = AuthIdentity { username, password: self.password.clone().into() }.into();
        guarded(|| {
            self.sspi.acquire_credentials_handle().with_credential_use(CredentialUse::Outbound).with_auth_data(&credentials).execute(&mut self.sspi)
        })
    }

    /// One step of the SPNEGO exchange with the server: `input` tokens in, the output token out.
    /// The KDC exchanges happen here, through `kdc`.
    fn step(
        &mut self,
        kdc: &KdcClient,
        input: &mut Vec<SecurityBuffer>,
        bindings: Option<&[u8]>,
    ) -> Result<(InitializeSecurityContextResult, Vec<u8>), NetError> {
        let mut creds = self.acquire()?;
        if let Some(b) = bindings {
            input.push(SecurityBuffer::new(channel_bindings_bytes(b), BufferType::ChannelBindings));
        }
        let mut output = vec![SecurityBuffer::new(Vec::new(), BufferType::Token)];
        let target = self.target.clone();
        let sspi = &mut self.sspi;
        let result = guarded(|| {
            let mut builder = sspi
                .initialize_security_context()
                .with_credentials_handle(&mut creds.credentials_handle)
                .with_context_requirements(ClientRequestFlags::MUTUAL_AUTH)
                .with_target_data_representation(DataRepresentation::Native)
                .with_target_name(&target)
                .with_input(input.as_mut_slice())
                .with_output(&mut output);
            sspi.initialize_security_context_impl(&mut builder).map(|mut g| g.resolve_with_client(kdc))
        })
        .and_then(|r| r.map_err(|e| NetError::Protocol(format!("sspi: {e}"))))?;
        let token = SecurityBuffer::find_buffer(&output, BufferType::Token).map(|b| b.buffer.clone()).unwrap_or_default();
        Ok((result, token))
    }

    /// The first token: the SPNEGO `NegTokenInit` with the AP-REQ, mutual authentication asked,
    /// the TLS channel's `bindings` in the authenticator's checksum when there are any.
    fn exchange_first_token(&mut self, kdc: &KdcClient, bindings: Option<&[u8]>) -> Result<Vec<u8>, KerberosFailure> {
        let mut input = Vec::new();
        match self.step(kdc, &mut input, bindings) {
            Ok((result, token)) => match result.status {
                SecurityStatus::Ok | SecurityStatus::ContinueNeeded if !token.is_empty() => Ok(token),
                _ => Err(self.failure(kdc)),
            },
            Err(e) => Err(self.failure_with(kdc, e)),
        }
    }

    /// The first token without the sign-in lock or the guard: for the tests only, so that nothing
    /// in the product can go around [`KerberosContext::first_token_signed`].
    #[cfg(test)]
    pub fn first_token(&mut self, kdc: &KdcClient, bindings: Option<&[u8]>) -> Result<Vec<u8>, KerberosFailure> {
        self.exchange_first_token(kdc, bindings)
    }

    /// The first token as the account's clients make it: the identity's sign-in
    /// lock is held for the whole exchange ([`guard::sign_in`]), so two clients of the same name
    /// never send their AS-REQ at once. The second waits for the first (at most
    /// [`SEND_DEADLINE`]; past that, nothing is sent), then reads the guard before sending — and
    /// the first notes a refusal to the guard before letting go, so the second sees it.
    pub fn first_token_signed(&mut self, kdc: &KdcClient, bindings: Option<&[u8]>) -> Result<Vec<u8>, KerberosFailure> {
        let Some(_signing) = guard::sign_in(&self.name, SEND_DEADLINE) else {
            return Err(KerberosFailure::Problem(KerberosProblem::NoKdc));
        };
        if guard::refused(&self.name, &self.password) {
            return Err(KerberosFailure::PasswordRefused);
        }
        let outcome = self.exchange_first_token(kdc, bindings);
        if matches!(outcome, Err(KerberosFailure::PasswordRefused)) {
            guard::refuse(&self.name, &self.password);
        }
        outcome
    }

    /// The server's token (`WWW-Authenticate: Negotiate …` of the answer) checked: the AP-REP.
    /// A false one is a refusal.
    pub fn finish(&mut self, server_token: &[u8], kdc: &KdcClient) -> Result<(), KerberosFailure> {
        let mut input = vec![SecurityBuffer::new(server_token.to_vec(), BufferType::Token)];
        match self.step(kdc, &mut input, None) {
            Ok((result, _)) => match result.status {
                SecurityStatus::Ok => Ok(()),
                _ => Err(KerberosFailure::Problem(KerberosProblem::TicketRefused)),
            },
            // The AP-REP check's own failure only: a false AP-REP is a refused ticket. The
            // KDC's last seen code is not read here — it may be stale (a skew already
            // corrected), and must not turn this into a fallback that resends the request.
            Err(_) => Err(KerberosFailure::Problem(KerberosProblem::TicketRefused)),
        }
    }

    /// What the KDC exchanges showed, mapped to a failure ([`KdcSeen`]'s error code read by
    /// Quatrelle, never an error's text).
    fn failure(&self, kdc: &KdcClient) -> KerberosFailure {
        let seen = kdc.seen();
        if !seen.reached {
            return KerberosFailure::Unreachable;
        }
        match seen.error.map(|e| (e.code, e.from_tgs)) {
            Some((24, _)) | Some((31, _)) => KerberosFailure::PasswordRefused,
            Some((18, _)) | Some((23, _)) => KerberosFailure::Problem(KerberosProblem::AccountLocked),
            // `KDC_ERR_S_PRINCIPAL_UNKNOWN` in the AS: the user is unknown; in the TGS: the
            // service (`HTTP/<host>`) is — the realm has no Kerberos name for the server.
            Some((6, true)) | Some((7, _)) => KerberosFailure::Problem(KerberosProblem::NoServiceName),
            Some((6, false)) => KerberosFailure::Problem(KerberosProblem::UnknownUser),
            Some((14, _)) => KerberosFailure::Problem(KerberosProblem::Rc4Only),
            Some((37, _)) => KerberosFailure::Problem(KerberosProblem::Skew),
            Some((68, _)) => KerberosFailure::Problem(KerberosProblem::OtherRealm),
            _ => KerberosFailure::Problem(KerberosProblem::BadAnswer),
        }
    }

    /// [`KerberosContext::failure`], when the `sspi` call itself failed first.
    fn failure_with(&self, kdc: &KdcClient, _e: NetError) -> KerberosFailure {
        self.failure(kdc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::fake_ews::{FakeKdc, KdcMode, PASSWORD_STR};
    use picky_asn1::restricted_string::IA5String;
    use picky_asn1::wrapper::{Asn1SequenceOf, ExplicitContextTag0, ExplicitContextTag1, IntegerAsn1};
    use picky_krb::data_types::{KerberosStringAsn1, PrincipalName};
    use std::time::Duration;

    const HOST: &str = "mail.example.org";

    #[test]
    fn an_ipv6_host_is_one_spn_not_a_truncation() {
        let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
        let c = client(&kdc);
        // `host_of` strips the URL's brackets; the SPN is `HTTP/<the whole address>`.
        let ctx = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "2001:db8::1", &c).unwrap();
        assert_eq!(ctx.target, "HTTP/2001:db8::1");
        let ctx = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, "[2001:db8::1]", &c).unwrap();
        assert_eq!(ctx.target, "HTTP/2001:db8::1", "brackets are stripped too");
    }

    fn client(kdc: &FakeKdc) -> KdcClient {
        KdcClient::new(vec![("127.0.0.1".to_string(), kdc.port())]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800))
    }

    fn context(kdc: &FakeKdc, password: &str) -> (KdcClient, KerberosContext) {
        let c = client(kdc);
        let ctx = KerberosContext::new("ana@EXAMPLE.ORG", password, HOST, &c).expect("a context");
        (c, ctx)
    }

    /// The fake EWS's check: `sspi`'s server side, with the service's key, accepts the token and
    /// answers an AP-REP. Returns the AP-REP's token.
    fn server_accept(service_key: &[u8], token: &[u8]) -> Result<Vec<u8>, String> {
        use sspi::kerberos::ServerProperties;
        let props = ServerProperties {
            mech_types: picky_krb::gss_api::MechTypeList::from(Vec::new()),
            max_time_skew: Duration::from_secs(300),
            ticket_decryption_key: Some(service_key.to_vec().into()),
            service_name: PrincipalName {
                name_type: ExplicitContextTag0::from(IntegerAsn1::from(vec![2])),
                name_string: ExplicitContextTag1::from(Asn1SequenceOf::from(vec![
                    KerberosStringAsn1::from(IA5String::from_string("HTTP".into()).unwrap()),
                    KerberosStringAsn1::from(IA5String::from_string(HOST.into()).unwrap()),
                ])),
            },
            additional_service_keys: Vec::new(),
            user: None,
            client: None,
            authenticators_cache: Default::default(),
        };
        let config = sspi::KerberosConfig::new(sspi::KdcResolution::KdcUrl(None), COMPUTER.to_string());
        let server_config = sspi::KerberosServerConfig { kerberos_config: config, server_properties: props };
        let negotiate_config = NegotiateConfig::new(Box::new(server_config), Some("kerberos,!ntlm".to_string()), COMPUTER.to_string());
        let mut server = sspi::Negotiate::new_server_authorizing_externally(negotiate_config).map_err(|e| e.to_string())?;
        let mut creds =
            server.acquire_credentials_handle().with_credential_use(CredentialUse::Inbound).execute(&mut server).map_err(|e| e.to_string())?;
        let mut input = vec![SecurityBuffer::new(token.to_vec(), BufferType::Token)];
        let mut output = vec![SecurityBuffer::new(Vec::new(), BufferType::Token)];
        let result = catch_unwind(AssertUnwindSafe(|| {
            let builder = server
                .accept_security_context()
                .with_credentials_handle(&mut creds.credentials_handle)
                .with_context_requirements(sspi::ServerRequestFlags::MUTUAL_AUTH)
                .with_target_data_representation(DataRepresentation::Native)
                .with_input(&mut input)
                .with_output(&mut output);
            server.accept_security_context_impl(builder).map(|mut g| g.resolve_with_client(&refusing_client()))
        }));
        let result = match result {
            Ok(Ok(Ok(r))) => r,
            Ok(Ok(Err(e))) => return Err(e.to_string()),
            Ok(Err(_)) => return Err("panicked".to_string()),
            Err(_) => return Err("panicked".to_string()),
        };
        if result.status != SecurityStatus::Ok {
            return Err(format!("status {:?}", result.status));
        }
        Ok(output.remove(0).buffer)
    }

    /// A client that refuses everything (the acceptor needs none).
    fn refusing_client() -> KdcClient {
        KdcClient::new(vec![])
    }

    #[test]
    fn a_service_ticket_is_made_with_the_password() {
        let kdc = FakeKdc::start(KdcMode::Normal);
        let (c, mut ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
        let token = ctx.first_token(&c, None).expect("a token");
        assert_eq!(kdc.as_requests(), 2, "the AS in two steps");
        assert_eq!(kdc.tgs_requests(), 1);
        assert_eq!(kdc.tgs_snames(), vec!["HTTP/mail.example.org".to_string()]);
        let ap_rep = server_accept(&kdc.service_key(), &token).expect("the server side takes the token");
        ctx.finish(&ap_rep, &c).expect("the AP-REP checks");
    }

    #[test]
    fn aes_only() {
        let kdc = FakeKdc::start(KdcMode::Rc4Only);
        let (c, mut ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
        // The realm offers only RC4: the client never uses it.
        assert_eq!(ctx.first_token(&c, None), Err(KerberosFailure::Problem(KerberosProblem::Rc4Only)));
        // And the AS-REQ announced AES256 and AES128 only, never RC4 (23).
        let offered = kdc.offered_etypes();
        assert!(offered.contains(&18) && offered.contains(&17) && !offered.contains(&23), "{offered:?}");
    }

    #[test]
    fn each_refusal_mode_is_mapped() {
        for (mode, expected) in [
            (KdcMode::RefusePreauth, KerberosFailure::PasswordRefused),
            (KdcMode::Revoked, KerberosFailure::Problem(KerberosProblem::AccountLocked)),
            (KdcMode::KeyExpired, KerberosFailure::Problem(KerberosProblem::AccountLocked)),
            (KdcMode::UnknownClient, KerberosFailure::Problem(KerberosProblem::UnknownUser)),
            (KdcMode::UnknownService, KerberosFailure::Problem(KerberosProblem::NoServiceName)),
            (KdcMode::OtherRealm, KerberosFailure::Problem(KerberosProblem::OtherRealm)),
            (KdcMode::Skew, KerberosFailure::Problem(KerberosProblem::Skew)),
        ] {
            let kdc = FakeKdc::start(mode);
            let (c, mut ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
            assert_eq!(ctx.first_token(&c, None), Err(expected), "{mode:?}");
        }
        // A wrong password is refused, once: the AS asks, the second is refused.
        let kdc = FakeKdc::start(KdcMode::Normal);
        let (c, mut ctx) = context(&kdc, "not the password");
        assert_eq!(ctx.first_token(&c, None), Err(KerberosFailure::PasswordRefused));
        assert_eq!(kdc.as_requests(), 2, "no more than the two steps");
    }

    #[test]
    fn junk_huge_close_and_silent_are_errors_not_panics() {
        for mode in [KdcMode::Junk, KdcMode::HugeLength, KdcMode::Close, KdcMode::Silent] {
            let kdc = FakeKdc::start(mode);
            let (c, mut ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
            let r = ctx.first_token(&c, None);
            assert!(r.is_err(), "{mode:?}");
            assert!(matches!(r, Err(KerberosFailure::Unreachable) | Err(KerberosFailure::Problem(_))), "{mode:?}: {r:?}");
        }
    }

    #[test]
    fn the_wrong_ap_rep_is_refused() {
        let kdc = FakeKdc::start(KdcMode::Normal);
        let (c, mut ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
        let token = ctx.first_token(&c, None).expect("a token");
        // An AP-REP chiffré with another key: garbage to the context.
        let other = FakeKdc::start(KdcMode::Normal);
        let (c2, mut ctx2) = context(&other, crate::fakes::fake_ews::PASSWORD_STR);
        let token2 = ctx2.first_token(&c2, None).expect("a token");
        let ap_rep_other = server_accept(&other.service_key(), &token2).expect("an AP-REP");
        assert!(ctx.finish(&ap_rep_other, &c).is_err(), "another service's AP-REP is refused");
        let _ = token;
    }

    /// A TCP relay to `port` that holds each connection for `delay` before forwarding: a KDC
    /// that is slow to answer.
    fn slow_relay(port: u16, delay: Duration) -> u16 {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for client in l.incoming().flatten() {
                std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    let Ok(server) = std::net::TcpStream::connect(("127.0.0.1", port)) else { return };
                    let (mut c_in, mut s_in) = (client, server);
                    let (Ok(mut c_out), Ok(mut s_out)) = (c_in.try_clone(), s_in.try_clone()) else { return };
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = c_in.read(&mut buf) {
                            if n == 0 || s_out.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    });
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = s_in.read(&mut buf) {
                        if n == 0 || c_out.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        at
    }

    /// N3: two clients of the same identity, a wrong password, a slow KDC: the KDC sees the
    /// AS-REQs of one sign-in only, and both fail with a refusal (the second never sends).
    #[test]
    fn two_clients_of_one_identity_do_not_send_their_as_request_together() {
        let wrong = "a wrong password, fabricated for this test";
        let one = |password: &str| {
            let kdc = FakeKdc::start(KdcMode::Normal);
            let (c, mut ctx) = context(&kdc, password);
            let r = ctx.first_token_signed(&c, None);
            assert!(matches!(r, Err(KerberosFailure::PasswordRefused)), "{r:?}");
            kdc.as_requests()
        };
        // What one sign-in costs the KDC, alone (a password of its own, so the guard is clean).
        let alone = one("another wrong password, fabricated for this test");
        assert!(alone >= 1);
        let kdc = FakeKdc::start(KdcMode::Normal);
        let relay = slow_relay(kdc.port(), Duration::from_millis(400));
        let both: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(move || {
                    let c = KdcClient::new(vec![("127.0.0.1".to_string(), relay)]).with_timeouts(Duration::from_secs(3), Duration::from_secs(5));
                    let mut ctx = KerberosContext::new("ana@EXAMPLE.ORG", wrong, HOST, &c).expect("a context");
                    ctx.first_token_signed(&c, None)
                })
            })
            .collect();
        for t in both {
            let r = t.join().expect("no panic");
            assert!(matches!(r, Err(KerberosFailure::PasswordRefused)), "{r:?}");
        }
        assert_eq!(kdc.as_requests(), alone, "the KDC saw one sign-in's requests, not two");
    }

    #[test]
    fn no_secret_in_debug() {
        let kdc = FakeKdc::start(KdcMode::Normal);
        let (c, ctx) = context(&kdc, crate::fakes::fake_ews::PASSWORD_STR);
        let dbg = format!("{ctx:?}");
        assert!(!dbg.contains("ana@"), "{dbg}");
        assert!(!dbg.contains(crate::fakes::fake_ews::PASSWORD_STR), "{dbg}");
        drop(c);
    }
}
