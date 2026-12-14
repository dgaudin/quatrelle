// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the Kerberos sign-in under `Negotiate` for an account whose « logon security » is
//! Négocier or Kerberos. The server's 401 has said it wants `Negotiate`; the connection it came
//! on is kept open while the KDC exchanges run (holding the [`Gate`]'s sign-in lock, so only one
//! KDC access at a time per server), then the request goes out whole, with its body, carrying
//! `Authorization: Negotiate <the SPNEGO token with the AP-REQ>` — one round trip where NTLM
//! needs three. The answer's `WWW-Authenticate: Negotiate` (the AP-REP) is checked when present.
//! The ticket is only ever made for the host of this client's own address: the client follows no
//! redirection.

use quatrelle_model::addr::kerberos::{KerberosConfig, LogonSecurity, kdc_target, kerberos_name};

use super::*;
use crate::exchange::kerberos::KdcClient;
use crate::exchange::kerberos::context::{KerberosContext, KerberosFailure};
use crate::exchange::kerberos::guard;

/// Whether this account tries Kerberos on a `Negotiate` offer: it has settings, its security
/// choice is Négocier or Kerberos, and they are complete. An incomplete setting falls back to
/// NTLM in Négocier, and is an error in Kerberos only (said at the save, and again here).
pub(super) fn kerberos_wanted<'a>(kerberos: Option<&'a KerberosConfig>, user: &str) -> Option<&'a KerberosConfig> {
    let k = kerberos?;
    match k.security {
        LogonSecurity::Negotiate | LogonSecurity::Kerberos if !k.incomplete() => {
            kerberos_name(user, &k.realm).ok()?;
            Some(k)
        }
        _ => None,
    }
}

/// The scheme a `Negotiate` challenge gives this account: Kerberos when the settings are
/// complete and the login name is of the realm; in « Kerberos only » ([`LogonSecurity::Kerberos`])
/// anything less is an error now, never a fallback; in Négocier, NTLM under `Negotiate`. The
/// guard decides before: a password the realm refused is an `Auth` without anything being sent,
/// and controllers that went unanswered lately are left alone for
/// [`guard::UNREACHABLE_FOR`] — NTLM in Négocier, `NoKdc` in Kerberos only.
/// The guard's answer when the realm refused this name with this password earlier in the run:
/// an `Auth`, and nothing is sent with it — not to the KDC, not to the server as NTLM (§4.4).
/// Every client of the account (the requests', Autodiscover's, the notifications') asks first.
pub(super) fn refused_auth(kerberos: Option<&KerberosConfig>, user: &str, password: &str) -> Option<NetError> {
    let k = kerberos_wanted(kerberos, user)?;
    let name = kerberos_name(user, &k.realm).ok()?;
    guard::refused(&name, password).then(|| NetError::Auth("the domain refused the user name or password".into()))
}

pub(super) fn scheme_on_negotiate(kerberos: Option<&KerberosConfig>, user: &str, password: &str) -> std::result::Result<Scheme, NetError> {
    if let Some(k) = kerberos_wanted(kerberos, user) {
        let name = kerberos_name(user, &k.realm).unwrap_or_default();
        if let Some(e) = refused_auth(kerberos, user, password) {
            return Err(e);
        }
        if guard::unreachable_lately(&name) {
            return match k.security {
                LogonSecurity::Kerberos => Err(NetError::Kerberos(quatrelle_model::addr::kerberos::KerberosProblem::NoKdc)),
                _ => Ok(Scheme::Ntlm("Negotiate")),
            };
        }
        return Ok(Scheme::Kerberos);
    }
    if let Some(k) = kerberos
        && k.security == LogonSecurity::Kerberos
    {
        let problem = if k.incomplete() {
            quatrelle_model::addr::kerberos::KerberosProblem::Incomplete
        } else {
            kerberos_name(user, &k.realm).err().unwrap_or(quatrelle_model::addr::kerberos::KerberosProblem::Incomplete)
        };
        return Err(NetError::Kerberos(problem));
    }
    Ok(Scheme::Ntlm("Negotiate"))
}

/// What a failed Kerberos attempt says to the guard: a refused password is not sent again, and
/// no controller is tried again for a while. Only fingerprints are kept, never the password.
fn note_failure(name: &str, password: &str, f: KerberosFailure) {
    match f {
        KerberosFailure::PasswordRefused => guard::refuse(name, password),
        KerberosFailure::Unreachable => guard::unreachable(name),
        KerberosFailure::Problem(_) => {}
    }
}

/// A Kerberos failure noted to the guard, as the error it becomes: the requests' and the
/// notifications' paths both go through here, so a refused password is never sent again.
pub(crate) fn note_and_error(name: &str, password: &str, f: KerberosFailure) -> NetError {
    note_failure(name, password, f);
    failure_error(f)
}

/// An NTLM sign-in of an account with Kerberos settings was refused: the password is not sent
/// to the KDC either then.
pub(crate) fn note_ntlm_refusal(kerberos: Option<&KerberosConfig>, user: &str, password: &str) {
    if let Some(k) = kerberos_wanted(kerberos, user)
        && let Ok(name) = kerberos_name(user, &k.realm)
    {
        // An NTLM refusal comes from the server, not the realm: it expires
        // ([`guard::NTLM_REFUSAL_FOR`]), unlike a KRB-ERROR's.
        guard::refuse_ntlm(&name, password);
    }
}

/// The host of `url`, in lower case, without a port or brackets: the `HTTP/<host>` of the
/// service ticket. An IPv6 literal stays whole (`2001:db8::1`, not `2001`) — `Url::host` is
/// already the authority's host alone, brackets stripped.
pub(super) fn host_of(url: &str) -> String {
    crate::http::Url::parse(url).map(|u| u.host).unwrap_or_default()
}

impl Client {
    /// The Kerberos sign-in: `req` is sent on the challenge's connection with the token. The
    /// KDC exchanges happen first, on the confirmed controllers only ([`KdcClient`]), the
    /// [`Gate`]'s sign-in lock held (`signing`); the TLS channel's binding goes into the
    /// authenticator. `Err((e, again))` like [`Client::send_on_conn`].
    pub(super) fn kerberos(
        &self,
        req: &Request,
        gate: &Gate,
        signing: &mut Option<SigningIn>,
    ) -> std::result::Result<(Response, Option<Verdict>), (NetError, bool)> {
        let Some(k) = self.kerberos.as_ref() else {
            return Err((NetError::Protocol("no Kerberos settings on this account".into()), false));
        };
        let name = kerberos_name(&self.user, &k.realm).map_err(|p| (NetError::Kerberos(p), false))?;
        let kdcs = k.kdcs.iter().filter_map(|e| kdc_target(e)).collect::<Vec<_>>();
        let kdc = KdcClient::new(kdcs);
        let host = host_of(&self.url);
        if guard::refused(&name, &self.password) {
            return Err((NetError::Auth("the domain refused the user name or password".into()), false));
        }
        let mut ctx = KerberosContext::new(&name, &self.password, &host, &kdc).map_err(|e| (e, false))?;
        // The channel the 401 came on: its binding goes into the token; the exchanges with the
        // KDC run while the connection is held open.
        let binding = self.conn.borrow().as_ref().and_then(|k| k.conn.channel_binding());
        let token = match ctx.first_token(&kdc, binding.as_deref()) {
            Ok(t) => t,
            Err(f) => {
                note_failure(&name, &self.password, f);
                return Err((failure_error(f), false));
            }
        };
        let answer = format!("Negotiate {}", b64(&token));
        let resp = self.send_on_conn(&req.clone().header("Authorization", &answer), false)?;
        if resp.status != 401 {
            // The answer's AP-REP, when the server sends one, is checked: a false one is a
            // refusal. The token itself is never logged.
            if let Some(t) = Client::challenges_of(&resp)
                .iter()
                .find(|c| c.scheme.eq_ignore_ascii_case("negotiate"))
                .and_then(|c| c.param("").map(str::to_string))
                .filter(|t| !t.is_empty())
                .and_then(|t| unb64(&t))
                && let Err(f) = ctx.finish(&t, &kdc)
            {
                note_failure(&name, &self.password, f);
                return Err((failure_error(f), false));
            }
            // The connection counts as signed in, and the gate told the server took the
            // password, only on a success status — never on a 401, a redirect or a 500.
            if (200..300).contains(&resp.status) {
                *signing = None;
                self.set_signed_in();
                gate.took(&self.user, &self.password);
                return Ok((resp, Some(Verdict::Took)));
            }
            return Ok((resp, None));
        }
        log::info!("ews: the server refused the Kerberos ticket (401)");
        Ok((resp, Some(Verdict::Refused)))
    }
}

/// The Kerberos handshake of a streaming connection (`open_stream`): Kerberos needs no server
/// challenge, so the token is made first — the KDC exchanges, the connection's TLS binding in
/// the authenticator — and the request itself carries it. The answer's AP-REP
/// (`WWW-Authenticate: Negotiate …`) is checked with the returned context once the stream's
/// head is read. The token is never logged.
pub(crate) fn stream_token(c: &Client, conn: &crate::http::Conn) -> Result<(String, (KerberosContext, KdcClient))> {
    let Some(k) = c.kerberos.as_ref() else {
        return Err(NetError::Protocol("no Kerberos settings on this account".into()));
    };
    let name = kerberos_name(&c.user, &k.realm).map_err(NetError::Kerberos)?;
    // The guard covers the notifications too (§4.4): a password the realm refused is not sent
    // to the KDC again on a new stream, and controllers that went unanswered lately are left
    // alone for a while.
    if let Some(e) = refused_auth(c.kerberos.as_ref(), &c.user, &c.password) {
        return Err(e);
    }
    if guard::unreachable_lately(&name) {
        return Err(NetError::Kerberos(quatrelle_model::addr::kerberos::KerberosProblem::NoKdc));
    }
    let kdcs = k.kdcs.iter().filter_map(|e| kdc_target(e)).collect::<Vec<_>>();
    let kdc = KdcClient::new(kdcs);
    let host = host_of(&c.url);
    let mut ctx = KerberosContext::new(&name, &c.password, &host, &kdc)?;
    let binding = conn.channel_binding();
    let token = ctx.first_token(&kdc, binding.as_deref()).map_err(|f| note_and_error(&name, &c.password, f))?;
    Ok((format!("Negotiate {}", b64(&token)), (ctx, kdc)))
}

/// The AP-REP token out of answer headers (`WWW-Authenticate: Negotiate <token>`), when there
/// is one.
pub(crate) fn ap_rep_of(headers: &[(String, String)]) -> Option<Vec<u8>> {
    headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate")).find_map(|(_, v)| {
        v.split_once(' ').filter(|(s, _)| s.eq_ignore_ascii_case("negotiate")).and_then(|(_, t)| unb64(t.trim())).filter(|t| !t.is_empty())
    })
}

/// The error a [`KerberosFailure`] becomes: a refused password is an `Auth` (the account asks
/// for it again, and nothing is sent with it meanwhile — the guard sees to that); anything else
/// carries its [`KerberosProblem`].
pub(crate) fn failure_error(f: KerberosFailure) -> NetError {
    match f {
        KerberosFailure::PasswordRefused => NetError::Auth("the domain refused the user name or password".into()),
        KerberosFailure::Problem(p) => NetError::Kerberos(p),
        KerberosFailure::Unreachable => NetError::Kerberos(quatrelle_model::addr::kerberos::KerberosProblem::NoKdc),
    }
}
