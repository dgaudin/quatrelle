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
use crate::exchange::kerberos::context::{KerberosContext, KerberosFailure, sign_in_wait};
use crate::exchange::kerberos::{self, CachedAp, KdcClient, guard};

/// Whether this account tries Kerberos on a `Negotiate` offer: it has settings, its security
/// choice is Négocier or Kerberos, and they are complete. An incomplete setting falls back to
/// NTLM in Négocier, and is an error in Kerberos only (said at the save, and again here).
pub(super) fn kerberos_wanted<'a>(kerberos: Option<&'a KerberosConfig>, user: &str) -> Option<&'a KerberosConfig> {
    let k = kerberos?;
    // This computer's session signs in by itself (requests/session.rs): no name, no password.
    if k.session {
        return None;
    }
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
    if kerberos.is_some_and(|k| k.session) {
        return Ok(Scheme::Kerberos);
    }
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
        // Noted by `first_token_held` before it let the lock go; noted again here, it would
        // also renew a note read after a wait.
        KerberosFailure::Unreachable | KerberosFailure::Problem(_) | KerberosFailure::Busy | KerberosFailure::AlreadyRefused => {}
    }
}

/// A Kerberos failure noted to the guard, as the error it becomes: the requests' and the
/// notifications' paths both go through here, so a refused password is never sent again.
pub(crate) fn note_and_error(name: &str, password: &str, f: KerberosFailure) -> NetError {
    note_failure(name, password, f);
    failure_error(f)
}

impl Client {
    /// [`note_and_error`] with this client's password, open only meanwhile.
    fn noted_error(&self, name: &str, f: KerberosFailure) -> NetError {
        self.password.open_str(|pw| note_and_error(name, pw, f)).unwrap_or_else(|| failure_error(f))
    }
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

/// The AP-REP's token of an answer (`WWW-Authenticate: Negotiate <token>`), when it carries one.
fn ap_rep_of_response(resp: &Response) -> Option<Vec<u8>> {
    Client::challenges_of(resp)
        .iter()
        .find(|c| c.scheme.eq_ignore_ascii_case("negotiate"))
        .and_then(|c| c.param("").map(str::to_string))
        .filter(|t| !t.is_empty())
        .and_then(|t| unb64(&t))
}

impl Client {
    /// The Kerberos sign-in: `req` is sent on the challenge's connection with the token. The
    /// token comes from the service ticket kept in memory when there is one for this account
    /// and host (no controller is asked); else from the KDC exchanges, on the confirmed
    /// controllers only ([`KdcClient`]), the [`Gate`]'s sign-in lock held (`signing`), and the
    /// ticket of an exchange the server accepted is kept for the next token. The TLS channel's
    /// binding goes into the authenticator. `Err((e, again))` like [`Client::send_on_conn`].
    pub(super) fn kerberos(
        &self,
        req: &Request,
        gate: &Gate,
        signing: &mut Option<SigningIn>,
    ) -> std::result::Result<(Response, Option<Verdict>), (NetError, bool)> {
        let Some(k) = self.kerberos.as_ref() else {
            return Err((NetError::Protocol("no Kerberos settings on this account".into()), false));
        };
        if k.session {
            return self.session(req, signing);
        }
        let name = kerberos_name(&self.user, &k.realm).map_err(|p| (NetError::Kerberos(p), false))?;
        let host = host_of(&self.url);
        if self.with_password(|pw| guard::refused(&name, pw)).map_err(|e| (e, false))? {
            return Err((NetError::Auth("the domain refused the user name or password".into()), false));
        }
        // The channel the 401 came on: its binding goes into the token.
        let binding = self.conn.borrow().as_ref().and_then(|k| k.conn.channel_binding());
        // The kept ticket first: a token without the controller.
        if let Some(done) = self.send_kept(req, gate, signing, &name, &k.realm, &host, binding.as_deref())? {
            return Ok(done);
        }
        // Read before the exchange begins: an erasure of this account's tickets (removal, new
        // password) while it runs keeps the ticket out of the cache.
        let stamp = kerberos::stamp(&name, &host);
        let kdcs = k.kdcs.iter().filter_map(|e| kdc_target(e)).collect::<Vec<_>>();
        let kdc = KdcClient::new(kdcs);
        let mut ctx = match self.with_password(|pw| KerberosContext::new(&name, pw, &host, &kdc)) {
            Ok(Ok(ctx)) => ctx,
            Ok(Err(e)) | Err(e) => return Err((e, false)),
        };
        let held = match ctx.sign_in(sign_in_wait()) {
            Ok(h) => h,
            Err(f) => return Err((failure_error(f), false)),
        };
        // Another client of the identity had the lock: what it got meanwhile (a service ticket
        // kept) serves before any controller is asked.
        if held.waited()
            && let Some(done) = self.send_kept(req, gate, signing, &name, &k.realm, &host, binding.as_deref())?
        {
            return Ok(done);
        }
        let token = match ctx.first_token_held(held, &kdc, binding.as_deref()) {
            Ok(t) => t,
            Err(f) => {
                kerberos::wipe(&kdc);
                self.noting(|pw| note_failure(&name, pw, f));
                return Err((failure_error(f), false));
            }
        };
        let answer = scheme_header("Negotiate", &token);
        let resp = match self.send_on_conn(&req.clone().header("Authorization", &answer), false) {
            Ok(r) => r,
            Err(e) => {
                kerberos::wipe(&kdc);
                return Err(e);
            }
        };
        if resp.status != 401 {
            // The answer's AP-REP, when the server sends one, is checked: a false one is a
            // refusal. The token itself is never logged.
            if let Some(t) = ap_rep_of_response(&resp)
                && let Err(f) = ctx.finish(&t, &kdc)
            {
                kerberos::wipe(&kdc);
                self.noting(|pw| note_failure(&name, pw, f));
                return Err((failure_error(f), false));
            }
            // The connection counts as signed in, and the gate told the server took the
            // password, only on a success status — never on a 401, a redirect or a 500.
            if (200..300).contains(&resp.status) {
                *signing = None;
                self.set_signed_in();
                self.noting(|pw| gate.took(&self.user, pw));
                // The server accepted this exchange: its service ticket is kept.
                self.noting(|pw| kerberos::keep(&kdc, &name, &k.realm, &host, pw, stamp));
                return Ok((resp, Some(Verdict::Took)));
            }
            kerberos::wipe(&kdc);
            return Ok((resp, None));
        }
        kerberos::wipe(&kdc);
        log::info!("ews: the server refused the Kerberos ticket (401)");
        Ok((resp, Some(Verdict::Refused)))
    }

    /// The request sent with the kept ticket's token, when there is one for this account and
    /// host: `Ok(Some(..))` when that settled it, `Ok(None)` when there is none (or the server
    /// refused it, the entry gone) and the full exchange is to follow.
    #[allow(clippy::too_many_arguments)]
    fn send_kept(
        &self,
        req: &Request,
        gate: &Gate,
        signing: &mut Option<SigningIn>,
        name: &str,
        realm: &str,
        host: &str,
        binding: Option<&[u8]>,
    ) -> std::result::Result<Option<(Response, Option<Verdict>)>, (NetError, bool)> {
        // Its 401 is not a refused password (the ticket may just have expired at the server, or
        // the server changed its key): the entry goes and the full exchange follows, once, on
        // the same connection.
        let Some((token, ap)) = self.kept_token(name, realm, host, binding) else {
            return Ok(None);
        };
        let resp = self.send_on_conn(&req.clone().header("Authorization", &scheme_header("Negotiate", &token)), false)?;
        if resp.status != 401 {
            if let Some(t) = ap_rep_of_response(&resp)
                && let Err(f) = kerberos::finish_cached(&ap, &t)
            {
                kerberos::forget(name, host);
                self.noting(|pw| note_failure(name, pw, f));
                return Err((failure_error(f), false));
            }
            if (200..300).contains(&resp.status) {
                *signing = None;
                self.set_signed_in();
                self.noting(|pw| gate.took(&self.user, pw));
                return Ok(Some((resp, Some(Verdict::Took))));
            }
            return Ok(Some((resp, None)));
        }
        kerberos::forget(name, host);
        log::info!("ews: the server refused the kept Kerberos ticket (401); signing in with the controller instead");
        // The connection the 401 came on carries the full exchange's token. One the server
        // closed with it is a kept connection that was cut: the request goes again on a new
        // one, and signs in there with the controller (the entry is gone).
        if !self.conn.borrow().as_ref().is_some_and(|k| k.conn.usable()) {
            return Err((NetError::Protocol("the server closed the connection with its 401".into()), true));
        }
        Ok(None)
    }

    /// A token from the kept ticket for this account and host, with what checks the AP-REP. A
    /// ticket that makes none is dropped (the controller is asked instead).
    fn kept_token(&self, name: &str, realm: &str, host: &str, binding: Option<&[u8]>) -> Option<(Vec<u8>, CachedAp)> {
        match self.password.open_str(|pw| kerberos::kept_token(name, realm, host, pw, binding)).flatten()? {
            Ok(t) => Some(t),
            Err(_) => {
                kerberos::forget(name, host);
                None
            }
        }
    }
}

/// What a streaming connection's Kerberos token needs to be checked once the head is read: the
/// full exchange's context and the controller client that holds its answers, or the kept
/// ticket's own.
pub(crate) enum KerberosPending {
    Full(Box<(KerberosContext, KdcClient, kerberos::Stamp)>),
    Kept(CachedAp),
    /// The sign-in with this computer's session.
    Session(Box<session::Session>),
}

/// The Kerberos handshake of a streaming connection (`open_stream`): Kerberos needs no server
/// challenge, so the token is made first and the request itself carries it. The token comes
/// from the kept service ticket when there is one (the TLS binding in the authenticator, no
/// controller asked); else from the KDC exchanges. The answer's AP-REP
/// (`WWW-Authenticate: Negotiate …`) is checked with the returned state once the stream's
/// head is read ([`stream_answered`]). The token is never logged.
pub(crate) fn stream_token(c: &Client, conn: &crate::http::Conn) -> Result<(Zeroizing<String>, KerberosPending)> {
    let Some(k) = c.kerberos.as_ref() else {
        return Err(NetError::Protocol("no Kerberos settings on this account".into()));
    };
    if k.session {
        return session::stream_token(c, conn);
    }
    let name = kerberos_name(&c.user, &k.realm).map_err(NetError::Kerberos)?;
    // The guard covers the notifications too (§4.4): a password the realm refused is not sent
    // to the KDC again on a new stream, and controllers that went unanswered lately are left
    // alone for a while.
    if let Some(e) = c.with_password(|pw| refused_auth(c.kerberos.as_ref(), &c.user, pw))? {
        return Err(e);
    }
    let host = host_of(&c.url);
    let binding = conn.channel_binding();
    // The kept ticket needs no controller: it serves even while they are left alone.
    if let Some((token, ap)) = c.kept_token(&name, &k.realm, &host, binding.as_deref()) {
        return Ok((scheme_header("Negotiate", &token), KerberosPending::Kept(ap)));
    }
    if guard::unreachable_lately(&name) {
        return Err(NetError::Kerberos(quatrelle_model::addr::kerberos::KerberosProblem::NoKdc));
    }
    // Read before the exchange begins, like the requests' (see `Client::kerberos`).
    let stamp = kerberos::stamp(&name, &host);
    let kdcs = k.kdcs.iter().filter_map(|e| kdc_target(e)).collect::<Vec<_>>();
    let kdc = KdcClient::new(kdcs);
    let mut ctx = c.with_password(|pw| KerberosContext::new(&name, pw, &host, &kdc))??;
    let held = ctx.sign_in(sign_in_wait()).map_err(failure_error)?;
    // Another client of the identity had the lock: the ticket it kept serves before any
    // controller is asked.
    if held.waited()
        && let Some((token, ap)) = c.kept_token(&name, &k.realm, &host, binding.as_deref())
    {
        return Ok((scheme_header("Negotiate", &token), KerberosPending::Kept(ap)));
    }
    let token = ctx.first_token_held(held, &kdc, binding.as_deref()).map_err(|f| {
        kerberos::wipe(&kdc);
        c.noted_error(&name, f)
    })?;
    Ok((scheme_header("Negotiate", &token), KerberosPending::Full(Box::new((ctx, kdc, stamp)))))
}

/// A stream's answer head read: its Kerberos token's AP-REP checked (a false one is a refusal,
/// noted to the guard like the requests' are), and the ticket of a full exchange the server
/// accepted kept. `Ok(true)` when the server refused a token made from the kept ticket (401):
/// the entry is gone, and the stream is to be opened again, which then asks the controller;
/// that 401 is not a refused password.
pub(crate) fn stream_answered(c: &Client, pending: KerberosPending, status: u16, headers: &[(String, String)]) -> Result<bool> {
    let name =
        quatrelle_model::addr::kerberos::kerberos_name(&c.user, c.kerberos.as_ref().map(|k| k.realm.as_str()).unwrap_or("")).unwrap_or_default();
    let host = host_of(&c.url);
    match pending {
        KerberosPending::Session(s) => session::stream_answered(*s, status, headers)?,
        KerberosPending::Kept(ap) => {
            if status == 401 {
                kerberos::forget(&name, &host);
                log::info!("ews: the server refused the kept Kerberos ticket (401); signing in with the controller instead");
                return Ok(true);
            }
            if status == 200
                && let Some(rep) = ap_rep_of(headers)
                && let Err(f) = kerberos::finish_cached(&ap, &rep)
            {
                kerberos::forget(&name, &host);
                return Err(c.noted_error(&name, f));
            }
        }
        KerberosPending::Full(full) => {
            let (mut ctx, kdc, stamp) = *full;
            if status == 200
                && let Some(rep) = ap_rep_of(headers)
                && let Err(f) = ctx.finish(&rep, &kdc)
            {
                kerberos::wipe(&kdc);
                // Noted to the guard too: a refused password is not sent again on another
                // stream (§4.4).
                return Err(c.noted_error(&name, f));
            }
            match c.kerberos.as_ref() {
                Some(k) if (200..300).contains(&status) => c.noting(|pw| kerberos::keep(&kdc, &name, &k.realm, &host, pw, stamp)),
                _ => kerberos::wipe(&kdc),
            }
        }
    }
    Ok(false)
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
        KerberosFailure::AlreadyRefused => NetError::Auth("the domain refused the user name or password".into()),
        // Another sign-in of this identity is under way: a passing condition, tried again later,
        // never the "no controller" that makes Négocier fall back to NTLM.
        KerberosFailure::Busy => NetError::Later("another sign-in of this account is under way".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// B1: a refusal the guard already knew (an NTLM one, which expires) is noted to nobody
    /// again: it never becomes the realm's, which holds for the whole run.
    #[test]
    fn a_refusal_the_guard_already_knew_is_not_noted_again() {
        let (name, pw) = ("known-2@EXAMPLE.ORG", "a fabricated test password");
        guard::refuse_ntlm(name, pw);
        let e = note_and_error(name, pw, KerberosFailure::AlreadyRefused);
        assert!(matches!(e, NetError::Auth(_)), "{e:?}");
        assert!(!guard::refused_at(name, pw, Instant::now() + guard::NTLM_REFUSAL_FOR + Duration::from_secs(60)));
    }

    /// M1: a wait that ran out is a passing error, not one of the fallback's.
    #[test]
    fn a_busy_sign_in_is_a_later_not_a_kerberos_problem() {
        assert!(matches!(failure_error(KerberosFailure::Busy), NetError::Later(_)));
    }
}
