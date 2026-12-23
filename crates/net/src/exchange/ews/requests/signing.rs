// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: a request's sign-in — NTLM on the connection it's sent on, Basic, a bearer token — made
//! from the sealed password or token, opened only while it's made.

use super::*;

impl Client {
    /// The server's challenges on a 401, read whole ([`crate::http::challenges`]).
    pub(in crate::exchange::ews) fn challenges_of(resp: &Response) -> Vec<Challenge> {
        let headers: Vec<String> =
            resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).map(|(_, v)| v.trim().to_string()).collect();
        crate::http::challenges(&headers)
    }

    /// Sign the connection in with NTLM, sending `req` as its last step: the server's answer to
    /// `req`, and what it made of the sign-in's answer to its challenge (`None`: none was sent,
    /// the server had the connection signed in already). The first step goes
    /// without the body (the server only answers it with its challenge): a message being sent
    /// went up three times. A challenge that came on a connection closing with it (a proxy that
    /// closes them after so many requests) isn't answered on another, where the server would
    /// refuse it as a wrong password: the sign-in starts again on a new connection, once.
    /// `signing`, the sign-in's hold on `gate`'s other requests, is let go once its answer to the
    /// challenge is sent (or there's none to send); the server's taking it is told to `gate`.
    pub(in crate::exchange::ews) fn ntlm(
        &self,
        req: &Request,
        name: &'static str,
        gate: &Gate,
        signing: &mut Option<SigningIn>,
    ) -> std::result::Result<(Response, Option<Verdict>), (NetError, bool)> {
        let negotiate =
            Request { body: Default::default(), ..req.clone() }.header("Authorization", &format!("{name} {}", b64(&crate::ntlm::negotiate())));
        let mut first = self.send_on_conn(&negotiate, true)?;
        let open = || self.conn.borrow().as_ref().is_some_and(|k| k.conn.usable());
        if first.status == 401 && !open() {
            log::info!("ews: the connection closed with its sign-in challenge; signing in again on a new one");
            *self.conn.borrow_mut() = None;
            first = self.send_on_conn(&negotiate, true)?;
        }
        if first.status != 401 {
            // Taken without a challenge (the server has the connection signed in already): the
            // request itself, on the same connection.
            *signing = None;
            self.set_signed_in();
            return self.send_on_conn(req, false).map(|r| (r, None));
        }
        // The channel the challenge came on, which the answer goes on too.
        let binding = self.conn.borrow().as_ref().and_then(|k| k.conn.channel_binding()).map(|b| crate::stream::binding::ntlm_hash(&b));
        let answer = self.ntlm_answer(&first, name, binding.as_ref()).map_err(|e| (e, false))?;
        // On the challenge's connection only: closed again, the sign-in fails without its answer.
        let mut answering = None;
        let resp = self.send_on_conn_then(&req.clone().header("Authorization", &answer), false, || {
            answering = signing.take().map(SigningIn::sent);
        })?;
        let verdict = if resp.status != 401 {
            self.set_signed_in();
            self.noting(|pw| gate.took(&self.user, pw));
            Verdict::Took
        } else {
            // Which of the server's machines gave the challenge and which refused its answer: a
            // proxy that passes the two to different ones shows in the log (issue #372).
            let anchored = req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("X-AnchorMailbox"));
            log::warn!("{}", refusal_note(&first.headers, &resp.headers, anchored));
            split_sign_in(&first.headers, &resp.headers).map_or(Verdict::Refused, Verdict::Split)
        };
        drop(answering);
        Ok((resp, Some(verdict)))
    }

    /// The server took this client's NTLM sign-in made elsewhere (the notifications' answer's):
    /// [`Gate::took`].
    pub(in crate::exchange::ews) fn took_sign_in(&self) {
        self.noting(|pw| self.gate.took(&self.user, pw));
    }

    /// Whether a sign-in of this client's refused elsewhere (the notifications' answer's) is done
    /// once more: [`Gate::retry`].
    pub(in crate::exchange::ews) fn retry_sign_in(&self) -> Option<Retry> {
        self.password.open_str(|pw| self.gate.retry(&self.user, pw)).flatten()
    }

    /// The password, lent to `f` in clear and wiped once it returns. A seal that can't be opened
    /// is an error: a password is never sent empty.
    pub(in crate::exchange::ews) fn with_password<R>(&self, f: impl FnOnce(&str) -> R) -> Result<R> {
        self.password.open_str(f).ok_or_else(|| NetError::No("the saved password couldn't be read".into()))
    }

    /// The password lent to `f` to tell the gate or the guard about it (they keep fingerprints):
    /// told nothing when the seal can't be opened, as nothing was sent with it then,
    /// nor for this computer's session, which has none.
    pub(in crate::exchange::ews) fn noting(&self, f: impl FnOnce(&str)) {
        if self.with_session() {
            return;
        }
        let _ = self.password.open_str(f);
    }

    /// The `Authorization` answering the NTLM challenge in `first` (the server's 401), carrying
    /// the TLS channel's `binding` of the connection it came on.
    pub(in crate::exchange::ews) fn ntlm_answer(&self, first: &Response, name: &str, binding: Option<&[u8; 16]>) -> Result<Zeroizing<String>> {
        let token = Client::challenges_of(first)
            .iter()
            .find(|c| c.scheme.eq_ignore_ascii_case(name))
            .and_then(|c| c.param("").map(str::to_string))
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                // §4.5: this account isn't set to Kerberos, and the server's 401 offers only
                // `Negotiate` — it refused NTLM without challenging it. It may want Kerberos.
                let cs = Client::challenges_of(first);
                let only_negotiate = cs.iter().any(|c| c.scheme.eq_ignore_ascii_case("negotiate"))
                    && !cs.iter().any(|c| c.scheme.eq_ignore_ascii_case("ntlm") || c.scheme.eq_ignore_ascii_case("basic"));
                if only_negotiate
                    && name.eq_ignore_ascii_case("negotiate")
                    && negotiate::kerberos_wanted(self.kerberos.as_ref(), &self.user).is_none()
                {
                    NetError::Auth("This server may want Kerberos: set the logon security in the account.".into())
                } else {
                    NetError::Auth("the server didn't answer the sign-in".into())
                }
            })?;
        let challenge = crate::ntlm::challenge(&unb64(&token).ok_or_else(|| NetError::Protocol("bad NTLM challenge".into()))?)?;
        let mut client_challenge = [0u8; 8];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut client_challenge)
            .map_err(|_| NetError::Protocol("no randomness".into()))?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let filetime = (now + 11_644_473_600) * 10_000_000;
        let answer =
            Zeroizing::new(self.with_password(|pw| crate::ntlm::authenticate(&challenge, &self.user, pw, filetime, client_challenge, binding))?);
        Ok(scheme_header(name, &answer))
    }

    /// The `Authorization` of Basic sign-in, the password open only while it's made, in buffers
    /// of exactly their size wiped when dropped.
    pub(in crate::exchange::ews) fn basic(&self) -> Result<Zeroizing<String>> {
        self.with_password(|pw| {
            let plain = Zeroizing::new([self.user.as_str(), ":", pw].concat());
            Zeroizing::new(["Basic ", &Zeroizing::new(b64(plain.as_bytes()))].concat())
        })
    }

    /// `req` with this session's `Authorization: Bearer <token>` (none when it has no token),
    /// the token open only while it's added. A seal that can't be opened fails the request.
    pub(in crate::exchange::ews) fn with_bearer(&self, req: Request) -> Result<Request> {
        let bearer = self.bearer.borrow();
        let Some(t) = bearer.as_ref() else { return Ok(req) };
        let header = t.open_str(|t| Zeroizing::new(["Bearer ", t].concat()));
        header.map(|h| req.header("Authorization", &h)).ok_or_else(|| NetError::No("the saved token couldn't be read".into()))
    }
}
