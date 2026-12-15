// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: SOAP requests on a kept connection, signed in with NTLM or Basic, and their answers.

use super::*;
use crate::http::Challenge;

mod gate;
mod learnt;
mod negotiate;
mod refusals;
mod split;
pub(super) use gate::{Gate, Retry, SigningIn};
pub(super) use learnt::Learnt;
pub(super) use negotiate::{KerberosPending, stream_answered, stream_token};
pub(super) use refusals::Busy;
use refusals::{TRANSIENT, busy, not_offered};
pub use refusals::{check_message, messages};
pub(crate) use refusals::{masked, plain_words, without_secret, without_secret_parsed};
pub(crate) use refusals::{operation, property_refused};
pub(super) use split::{SPLIT_TRIES, refusal_note, split_sign_in};

/// What the server made of an NTLM sign-in's answer to its challenge.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Took,
    Refused,
    /// Refused by another of the server's machines than the one that gave the challenge, which a
    /// proxy passed it to ([`split_sign_in`]): what the account says.
    Split(String),
}

impl Client {
    /// Connect and check the password (asks for the Inbox).
    pub fn connect(url: &str, user: &str, password: &str, email: &str) -> Result<Client> {
        Client::connect_as(url, user, password, email, None)
    }

    /// [`Client::connect`], naming itself `agent` to the server.
    pub fn connect_as(url: &str, user: &str, password: &str, email: &str, agent: Option<&str>) -> Result<Client> {
        let c = Client::new(url, user, password, email)?.with_agent(agent);
        c.call("<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>")?;
        Ok(c)
    }

    /// A session signed in with a bearer token (an OpenID Connect account): every request
    /// carries `Authorization: Bearer <token>`, no handshake, and Basic or NTLM is never tried.
    /// Checked with the Inbox, like [`Client::connect`].
    pub fn connect_bearer(url: &str, user: &str, token: &str, email: &str, agent: Option<&str>) -> Result<Client> {
        let c = Self::bearer_client(url, user, token, email)?.with_agent(agent);
        c.call("<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>")?;
        Ok(c)
    }

    /// A session that signs in by Kerberos (`Negotiate`) with the account's realm and confirmed
    /// domain controllers: checked with the Inbox, like [`Client::connect`].
    pub fn connect_kerberos(
        url: &str,
        user: &str,
        password: &str,
        email: &str,
        agent: Option<&str>,
        kerberos: &quatrelle_model::addr::kerberos::KerberosConfig,
    ) -> Result<Client> {
        let c = Client::new(url, user, password, email)?.with_agent(agent).with_kerberos(kerberos);
        c.call("<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>")?;
        Ok(c)
    }

    /// A session that signs every request with `token` ([`Scheme::Bearer`]), unchecked: for the
    /// requests of its own that carry the token to one address only (Autodiscover's).
    pub fn bearer_client(url: &str, user: &str, token: &str, email: &str) -> Result<Client> {
        let c = Client::new(url, user, "", email)?;
        c.use_token(token);
        *c.scheme.borrow_mut() = Scheme::Bearer;
        Ok(c)
    }

    /// Send on the kept connection, a new one opened when there's none (or it can't be used).
    /// `fresh` false: only on the connection there is (an NTLM answer must go on the connection
    /// that was challenged). `Err((e, again))`: `again` when the request failed on a connection
    /// the server had already closed, before reading it — it can be sent again (never one that
    /// carried a message whole: that fails as an answer lost on the way does).
    pub(super) fn send_on_conn(&self, req: &Request, fresh: bool) -> std::result::Result<Response, (NetError, bool)> {
        self.send_on_conn_then(req, fresh, || {})
    }

    /// [`Client::send_on_conn`], doing `sent` once the request is written whole.
    fn send_on_conn_then(&self, req: &Request, fresh: bool, sent: impl FnOnce()) -> std::result::Result<Response, (NetError, bool)> {
        self.lost.set(false);
        let message = self.once.get() && !req.body.is_empty();
        let mut slot = self.conn.borrow_mut();
        if slot.as_ref().is_none_or(|k| !k.conn.usable()) {
            *slot = None;
            if !fresh {
                return Err((NetError::Closed("the server dropped the connection while signing in".into()), false));
            }
            *slot = Some(Kept { conn: Conn::open(&self.url).map_err(|e| (e, false))?, signed_in: false });
        }
        let Some(kept) = slot.as_mut() else { return Err((NetError::Closed("no connection".into()), false)) };
        match kept.conn.send_then(req, sent) {
            Ok(r) => {
                self.lost.set(message && crate::http::gateway_lost(r.status));
                Ok(r)
            }
            Err(e) => {
                let lost = message && kept.conn.answer_lost();
                self.lost.set(lost);
                let again = kept.conn.failed_unanswered() && !lost;
                *slot = None;
                Err((e, again))
            }
        }
    }

    /// Whether the kept connection is signed in (NTLM) and still usable.
    pub(super) fn signed_in(&self) -> bool {
        self.conn.borrow().as_ref().is_some_and(|k| k.signed_in && k.conn.usable())
    }

    /// The kept connection is no longer signed in (it was told 401): its next request begins
    /// the sign-in again, on that connection.
    pub(super) fn set_signed_out(&self) {
        if let Some(k) = self.conn.borrow_mut().as_mut() {
            k.signed_in = false;
        }
    }

    pub(super) fn set_signed_in(&self) {
        if let Some(k) = self.conn.borrow_mut().as_mut() {
            k.signed_in = true;
        }
    }

    /// The server's challenges on a 401, read whole ([`crate::http::challenges`]).
    pub(super) fn challenges_of(resp: &Response) -> Vec<Challenge> {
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
    pub(super) fn ntlm(
        &self,
        req: &Request,
        name: &'static str,
        gate: &Gate,
        signing: &mut Option<SigningIn>,
    ) -> std::result::Result<(Response, Option<Verdict>), (NetError, bool)> {
        let negotiate = Request { body: Vec::new(), ..req.clone() }.header("Authorization", &format!("{name} {}", b64(&crate::ntlm::negotiate())));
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
            gate.took(&self.user, &self.password);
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
    pub(super) fn took_sign_in(&self) {
        self.gate.took(&self.user, &self.password);
    }

    /// Whether a sign-in of this client's refused elsewhere (the notifications' answer's) is done
    /// once more: [`Gate::retry`].
    pub(super) fn retry_sign_in(&self) -> Option<Retry> {
        self.gate.retry(&self.user, &self.password)
    }

    /// The `Authorization` answering the NTLM challenge in `first` (the server's 401), carrying
    /// the TLS channel's `binding` of the connection it came on.
    pub(super) fn ntlm_answer(&self, first: &Response, name: &str, binding: Option<&[u8; 16]>) -> Result<String> {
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
        let answer = crate::ntlm::authenticate(&challenge, &self.user, &self.password, filetime, client_challenge, binding);
        Ok(format!("{name} {}", b64(&answer)))
    }

    /// The `Authorization` of Basic sign-in.
    pub(super) fn basic(&self) -> String {
        format!("Basic {}", b64(format!("{}:{}", self.user, self.password).as_bytes()))
    }

    /// Send a request signed in the way the server wants.
    pub(crate) fn post(&self, body: Vec<u8>) -> Result<Response> {
        self.post_with(body, &[])
    }

    /// [`Client::post`] with headers of its own (where a subscription is to live).
    pub(super) fn post_with(&self, body: Vec<u8>, extra: &[(&str, &str)]) -> Result<Response> {
        let mut base = Request::post(&self.url, "text/xml; charset=utf-8", body, MAX_ANSWER).header("Accept", "text/xml");
        if let Some(agent) = &self.user_agent {
            base = base.header("User-Agent", agent);
        }
        for (k, v) in extra {
            base = base.header(k, v);
        }
        if let Some(mailbox) = self.route.borrow().as_ref() {
            base = base.header("X-AnchorMailbox", mailbox).header("X-PublicFolderMailbox", mailbox);
        } else if let Some(mailbox) = self.anchor.borrow().as_ref() {
            base = base.header("X-AnchorMailbox", mailbox);
        }
        // A bearer session carries its token on every request, from the first.
        if *self.scheme.borrow() == Scheme::Bearer
            && let Some(t) = self.bearer.borrow().as_ref()
        {
            base = base.header("Authorization", &format!("Bearer {t}"));
        }
        // An NTLM sign-in begins with no other request of this program's to the server begun
        // meanwhile, from any of its connections ([`Gate`]), until its answer to the challenge is
        // sent; the first request of a connection that doesn't know how to sign in yet (the
        // server's 401 says) too: its answer would free one of the proxy's connections during
        // another's sign-in.
        let gate = self.gate.clone();
        let mut signing = None;
        // A connection kept open that the server had closed (idle too long) fails the request
        // before it's read: it goes again on a new connection, once.
        let mut resent = false;
        // A signed-in connection told 401 is signed in again, once, before it's a refusal.
        let mut signed_again = false;
        // A sign-in refused with the password the server took before in this run is done again,
        // once ([`Gate::retry`]); held until this returns, when its verdict is known to the
        // others refused meanwhile, who wait for it.
        let mut again: Option<Retry> = None;
        // The sign-ins a proxy split between two of the server's machines, done again
        // ([`SPLIT_TRIES`]); not counted among the attempts, which keep the three rounds the
        // other ways in have.
        let mut splits = 0;
        // Whether Kerberos already fell back to NTLM in this post (a refused ticket, or no
        // controller answering): once.
        let mut kerberos_fell_back = false;
        // Whether a learnt Kerberos scheme's request that went without a token (a new connection)
        // had its 401 taken as the challenge: once.
        let mut challenged = false;
        let mut attempt = 0;
        while attempt < 3 {
            let scheme = *self.scheme.borrow();
            let was_signed_in = matches!(scheme, Scheme::Ntlm(_) | Scheme::Kerberos) && self.signed_in();
            // A Kerberos sign-in's token goes back on the connection that was challenged
            // (`fresh` false), so it only begins on a usable one: on a kept connection the
            // server cut, the request goes again on a new connection first, and no KDC
            // exchange nor token happens before that new connection's 401. NTLM opens its own
            // connection for the challenge, so it may begin anywhere.
            let signing_in = matches!(scheme, Scheme::Ntlm(_) | Scheme::Kerberos)
                && !was_signed_in
                && (matches!(scheme, Scheme::Ntlm(_)) || self.conn.borrow().as_ref().is_some_and(|k| k.conn.usable()));
            // Out until this try's answer is read (dropped with the loop's turn): a sign-in waits
            // for it (issue #372).
            let _out = if !signing_in && !matches!(scheme, Scheme::Unknown | Scheme::Bearer) {
                signing = None;
                Some(gate.request())
            } else {
                if signing.is_none() {
                    signing = Some(gate.sign_in());
                }
                None
            };
            // What the server made of this sign-in's answer to its challenge, when one was sent.
            let mut answered = None;
            let sent = match scheme {
                Scheme::Bearer => self.send_on_conn(&base, true),
                Scheme::Basic => self.send_on_conn(&base.clone().header("Authorization", &self.basic()), true),
                Scheme::Ntlm(name) if signing_in => self.ntlm(&base, name, &gate, &mut signing).map(|(resp, verdict)| {
                    answered = verdict;
                    resp
                }),
                Scheme::Kerberos if signing_in => self.kerberos(&base, &gate, &mut signing).map(|(resp, verdict)| {
                    answered = verdict;
                    resp
                }),
                Scheme::Ntlm(_) | Scheme::Kerberos | Scheme::Unknown => self.send_on_conn(&base, true),
            };
            let resp = match sent {
                Ok(resp) => resp,
                // No controller answered, or the server has no Kerberos name, in Négocier:
                // NTLM under `Negotiate`, once (the guard keeps the next sign-ins off the
                // controllers for a while meanwhile).
                Err((e @ NetError::Kerberos(_), _))
                    if matches!(scheme, Scheme::Kerberos)
                        && !kerberos_fell_back
                        && matches!(
                            e,
                            NetError::Kerberos(
                                quatrelle_model::addr::kerberos::KerberosProblem::NoKdc
                                    | quatrelle_model::addr::kerberos::KerberosProblem::NoServiceName
                                    | quatrelle_model::addr::kerberos::KerberosProblem::UnknownUser
                                    | quatrelle_model::addr::kerberos::KerberosProblem::Skew
                            )
                        )
                        && self.kerberos.as_ref().is_some_and(|k| k.security == quatrelle_model::addr::kerberos::LogonSecurity::Negotiate) =>
                {
                    kerberos_fell_back = true;
                    log::info!(
                        "ews: Kerberos could not be tried (no controller, no service name, unknown user, clock skew); signing in with NTLM under Negotiate instead"
                    );
                    *self.scheme.borrow_mut() = Scheme::Ntlm("Negotiate");
                    continue;
                }
                Err((e, true)) if !resent => {
                    log::info!("ews: a kept connection was closed by the server ({e}); sent again on a new one");
                    resent = true;
                    continue;
                }
                Err((e, _)) => return Err(e),
            };
            // The proxy passed the answer to another of the server's machines than its
            // challenge's, which can't check it (issue #372): not the password's fault, and asking
            // for it again wouldn't help. Signed in again on a new connection, which a proxy
            // balancing each request may keep on one machine; then said to be the proxy's doing.
            // Neither a sign-in done again for a password taken ([`Gate::retry`]) nor a proxy seen
            // pooling its connections ([`Gate::pooling`]): the password the server took stays
            // taken, one held for a sign-in done again too ([`Retry::spare`]).
            if let Some(Verdict::Split(said)) = &answered {
                if splits < SPLIT_TRIES {
                    splits += 1;
                    log::info!(
                        "ews: a proxy passed the sign-in's answer to another server than its challenge's; signing in again on a new connection"
                    );
                    *self.conn.borrow_mut() = None;
                    continue;
                }
                if let Some(retry) = again.take() {
                    retry.spare();
                }
                return Err(NetError::Split(said.clone()));
            }
            attempt += 1;
            if resp.status != 401 {
                return Ok(resp);
            }
            // A bearer client: no handshake, no Basic, no NTLM, ever. A 401 with a Bearer
            // challenge is a token refused (the worker refreshes it and replays once); a 401
            // without one says the server no longer takes this organisation's sign-in, and is
            // not retried ([`crate::worker`'s `token_retried`] sees to it).
            if scheme == Scheme::Bearer {
                let cs = Client::challenges_of(&resp);
                for c in &cs {
                    if c.scheme.eq_ignore_ascii_case("bearer") && c.param("authorization_uri").is_some() {
                        // Never followed; said without its parameters.
                        log::info!("ews: the server's Bearer challenge carries an authorization_uri; it is never followed");
                    }
                }
                return if cs.iter().any(|c| c.scheme.eq_ignore_ascii_case("bearer")) {
                    Err(NetError::Auth("the server refused the bearer token (401)".into()))
                } else {
                    let offers = cs.iter().map(|c| c.scheme.clone()).collect::<Vec<_>>().join(", ");
                    Err(NetError::Auth(format!("{EWS_NO_BEARER} (its 401 offers: {offers})")))
                };
            }
            // Not signed in: learn how, once.
            let offered = Client::challenges_of(&resp);
            let starts = |p: &str| offered.iter().any(|c| c.scheme.eq_ignore_ascii_case(p));
            // A password client whose 401 offers only Bearer: the server wants the
            // organisation's sign-in page; nothing else is tried.
            if starts("Bearer") && !starts("NTLM") && !starts("Negotiate") && !starts("Basic") {
                return Err(NetError::Auth("this server wants your organisation's sign-in page (its 401 offers only Bearer)".into()));
            }
            // An account set to Négocier or Kerberos tries Kerberos first when the server
            // offers `Negotiate`, even beside `NTLM` (Exchange offers both): Kerberos when its
            // settings are complete and the login name is of the realm; « Kerberos only »
            // refuses anything less here; Négocier falls back to NTLM under `Negotiate`.
            let kerberos_account = self.kerberos.as_ref().is_some_and(|k| {
                matches!(
                    k.security,
                    quatrelle_model::addr::kerberos::LogonSecurity::Negotiate | quatrelle_model::addr::kerberos::LogonSecurity::Kerberos
                )
            });
            let kerberos_only = self.kerberos.as_ref().is_some_and(|k| k.security == quatrelle_model::addr::kerberos::LogonSecurity::Kerberos);
            // A « Kerberos only » account sends nothing to a server whose 401 offers no
            // `Negotiate` — neither NTLM nor Basic; a Négocier account never falls back to
            // Basic either. The error says the server doesn't offer what the account is set to.
            if kerberos_only && !starts("Negotiate") {
                return Err(NetError::Refused("the server's 401 offers no Negotiate: it doesn't take Kerberos sign-in".into()));
            }
            if kerberos_account && !starts("Negotiate") && !starts("NTLM") {
                return Err(NetError::Refused("the server's 401 offers neither Negotiate nor NTLM: this account can't sign in to it as set".into()));
            }
            let next = if starts("Negotiate") && kerberos_account {
                negotiate::scheme_on_negotiate(self.kerberos.as_ref(), &self.user, &self.password)?
            } else if starts("NTLM") {
                // An offer of NTLM alone: a password the realm refused is not sent as NTLM
                // either (§4.4) — the guard is asked before, as on a Negotiate offer.
                if let Some(e) = negotiate::refused_auth(self.kerberos.as_ref(), &self.user, &self.password) {
                    return Err(e);
                }
                Scheme::Ntlm("NTLM")
            } else if starts("Negotiate") {
                Scheme::Ntlm("Negotiate")
            } else if starts("Basic") {
                Scheme::Basic
            } else {
                return Err(NetError::Auth("the server offers no sign-in Quatrelle knows".into()));
            };
            // A connection that was signed in and is told 401 (the server recycled it, or the
            // session expired) isn't a wrong password: sign in once more, on a new connection,
            // before telling the account to ask for it.
            // `resent` too: the request went again on a new connection (the kept one was cut),
            // and the server's 401 there isn't a refusal — the sign-in is made again on that
            // connection before anything is concluded.
            if (was_signed_in || resent) && next == scheme && !signed_again {
                // Behind a proxy that pools its connections, the request reached one of the
                // server's this connection didn't sign in.
                gate.pooling();
                signed_again = true;
                // NTLM's answer must go on the connection that was challenged, so the sign-in
                // begins again on a new one. Kerberos keeps the challenged connection: its
                // token goes back on it, and no KDC exchange happens before that 401.
                if matches!(scheme, Scheme::Kerberos) {
                    self.set_signed_out();
                } else {
                    *self.conn.borrow_mut() = None;
                }
                continue;
            }
            // A learnt Kerberos scheme on a connection that wasn't signed in nor usable (a
            // sibling's, or a kept one the server cut): the request went without a token on a
            // new connection, and this 401 is the challenge. The token follows on that
            // connection, once — never before the 401.
            if matches!(scheme, Scheme::Kerberos) && !was_signed_in && !signing_in && !challenged && next == scheme {
                challenged = true;
                continue;
            }
            // A sign-in refused with the password the server took before, in this run: its answer
            // may have reached another of the server's connections than its challenge's (a proxy
            // that closed its connection to the server between them, or let another request come
            // between them). Signed in again once, on a new connection. A wrong password was never
            // taken, and is sent once; a password changed on the server since costs this one more
            // refusal in the whole run ([`Gate::retry`]).
            if answered == Some(Verdict::Refused)
                && again.is_none()
                && next == scheme
                && !matches!(scheme, Scheme::Kerberos)
                && let Some(retry) = gate.retry(&self.user, &self.password)
            {
                gate.pooling();
                again = Some(retry);
                log::info!("ews: a sign-in with the password the server took earlier was refused; signing in again once, on a new connection");
                *self.conn.borrow_mut() = None;
                continue;
            }
            if scheme == next || attempt >= 3 {
                // A Kerberos ticket refused once in Négocier: NTLM under `Negotiate`, once.
                if matches!(scheme, Scheme::Kerberos)
                    && !kerberos_fell_back
                    && answered == Some(Verdict::Refused)
                    && self.kerberos.as_ref().is_some_and(|k| k.security == quatrelle_model::addr::kerberos::LogonSecurity::Negotiate)
                {
                    kerberos_fell_back = true;
                    log::info!("ews: the server refused the Kerberos ticket; signing in with NTLM under Negotiate instead");
                    *self.scheme.borrow_mut() = Scheme::Ntlm("Negotiate");
                    continue;
                }
                if !matches!(scheme, Scheme::Kerberos) {
                    negotiate::note_ntlm_refusal(self.kerberos.as_ref(), &self.user, &self.password);
                }
                if matches!(scheme, Scheme::Kerberos) {
                    return Err(NetError::Kerberos(quatrelle_model::addr::kerberos::KerberosProblem::TicketRefused));
                }
                // §4.5: an account not set to Kerberos, on a server that offers only
                // `Negotiate` and refuses NTLM, is told the server may want Kerberos.
                let cs = Client::challenges_of(&resp);
                let only_negotiate = cs.iter().any(|c| c.scheme.eq_ignore_ascii_case("negotiate"))
                    && !cs.iter().any(|c| c.scheme.eq_ignore_ascii_case("ntlm") || c.scheme.eq_ignore_ascii_case("basic"));
                if only_negotiate && !kerberos_account {
                    return Err(NetError::Auth("This server may want Kerberos: set the logon security in the account.".into()));
                }
                return Err(NetError::Auth("the server refused the user name or password".into()));
            }
            *self.scheme.borrow_mut() = next;
        }
        Err(NetError::Auth("the server refused the user name or password".into()))
    }

    /// Run one operation; the answer's elements (a SOAP fault is an error). Something not found
    /// while the account has public folders is asked for again in the public folder mailboxes
    /// holding their content (Exchange 2013 and later answer only there).
    pub fn call(&self, body: &str) -> Result<El> {
        let doc = self.call_here(body)?;
        let missing = |doc: &El| messages(doc).iter().any(|m| matches!(m.text_of("ResponseCode"), Some("ErrorFolderNotFound" | "ErrorItemNotFound")));
        if self.route.borrow().is_some() || self.anchor.borrow().is_some() || !missing(&doc) {
            return Ok(doc);
        }
        for mailbox in self.shared_open.borrow().clone() {
            if let Ok(there) = self.anchored_to(&mailbox, || self.call_here(body))
                && !missing(&there)
            {
                return Ok(there);
            }
        }
        let guids = self.pf_replicas.borrow().clone();
        for guid in guids {
            let Ok(mailbox) = self.public_folder_mailbox(&guid) else { continue };
            if let Ok(there) = self.routed_to(&mailbox, || self.call_here(body))
                && !missing(&there)
            {
                return Ok(there);
            }
        }
        Ok(doc)
    }

    /// [`Client::call`] where the request is sent, without looking elsewhere. A server that's
    /// busy (`ErrorServerBusy`, HTTP 503) is left alone for as long as it asks, then asked again;
    /// still busy, it's for later.
    pub(super) fn call_here(&self, body: &str) -> Result<El> {
        let mut waited = 0;
        loop {
            match self.call_once(body) {
                Err(Busy::Wait(wait)) if waited < 2 && wait <= MAX_BACK_OFF => {
                    waited += 1;
                    log::info!("ews: the server is busy; asked again in {} s", wait.as_secs());
                    std::thread::sleep(wait);
                }
                Err(Busy::Wait(_)) => return Err(NetError::Later("Exchange is busy and asked to be left alone for a while".into())),
                Err(Busy::Failed(e) | Busy::Unknown(e)) => return Err(e),
                Ok(doc) => return Ok(doc),
            }
        }
    }

    pub(super) fn call_once(&self, body: &str) -> std::result::Result<El, Busy> {
        self.call_once_in(envelope(body))
    }

    /// One request, its envelope made: the answer's elements, and the server's version noted.
    pub(super) fn call_once_in(&self, envelope: String) -> std::result::Result<El, Busy> {
        let asked = std::time::Instant::now();
        let resp = self.post(envelope.into_bytes()).map_err(Busy::Failed)?;
        let received = std::time::Instant::now();
        if self.clock.get().is_none()
            && let (Some(there), Ok(here)) = (resp.date(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        {
            self.clock.set(Some(there.saturating_sub(i64::try_from(here.as_secs()).unwrap_or(i64::MAX))));
        }
        let answer = self.answer(&resp);
        if let Ok(doc) = &answer {
            self.note_version(doc);
        }
        let head = resp.head_at.unwrap_or(received);
        self.count_spent(Timing {
            requests: 1,
            server: head.saturating_duration_since(asked),
            receiving: received.saturating_duration_since(head),
            reading: received.elapsed(),
            bytes: resp.body.len(),
        });
        answer
    }

    /// This session's sign-in secrets, cut out in this order: the whole `Basic` header (so it
    /// reads as one `<redacted>`), its base64 payload alone, then the `Bearer` token. A session
    /// without a password (signed in by a token) has no `Basic` secret: it would be the base64 of
    /// the user's name and a colon, which anyone can write, and cutting it would cut a sender's
    /// words out of the mail.
    fn secrets(&self) -> Vec<String> {
        let mut secrets = Vec::new();
        if !self.password.is_empty() && *self.scheme.borrow() != Scheme::Bearer {
            let basic = self.basic();
            if let Some(payload) = basic.strip_prefix("Basic ") {
                let payload = payload.to_string();
                secrets.push(basic);
                secrets.push(payload);
            }
        }
        if let Some(bearer) = self.bearer.borrow().clone() {
            secrets.push(bearer);
        }
        secrets.retain(|s| !s.is_empty());
        secrets
    }

    /// The server's text with this session's own sign-in secrets cut out wherever they sit
    /// ([`without_secret`]), before it is parsed: whatever their shape, no heuristic has to
    /// recognise them. [`Client::scrub`] does the same once parsed. The text is copied only
    /// where a secret is found in it (an answer may be tens of megabytes).
    pub(super) fn redact(&self, text: &str) -> String {
        let mut out: Option<String> = None;
        for secret in self.secrets() {
            let now = out.as_deref().unwrap_or(text);
            if now.contains(secret.as_str()) {
                out = Some(without_secret(now, Some(&secret)));
            }
        }
        out.unwrap_or_else(|| text.to_string())
    }

    /// Cuts this session's sign-in secrets out of an answer's elements, after parsing: a server
    /// can write a character of a secret as an XML reference (`+` as `&#43;`), so the raw text
    /// doesn't match, while the parser gives the secret back. The walk is explicit (an answer's
    /// elements are capped in number and depth, but recursion on a tree from the network is
    /// avoided all the same).
    pub(super) fn scrub(&self, doc: &mut El) {
        let secrets = self.secrets();
        if secrets.is_empty() {
            return;
        }
        let mut stack = vec![doc];
        while let Some(el) = stack.pop() {
            cut_all(&mut el.text, &secrets);
            for (_, value) in &mut el.attrs {
                cut_all(value, &secrets);
            }
            stack.extend(el.kids.iter_mut());
        }
    }

    /// What an answer says: its elements, or why not (a SOAP fault, a busy server, HTTP). The
    /// body is read with this session's sign-in secrets cut out first ([`Client::redact`]), and
    /// the parsed elements are scrubbed again ([`Client::scrub`]): a server that reflects the
    /// `Authorization` header can't put it in an error, a log, or a refusal kept for later.
    pub(super) fn answer(&self, resp: &Response) -> std::result::Result<El, Busy> {
        let raw = String::from_utf8_lossy(&resp.body);
        let text = self.redact(&raw);
        let mut doc = parse(&text);
        self.scrub(&mut doc);
        if let Some(wait) = busy(&doc) {
            return Err(Busy::Wait(wait));
        }
        if let Some(fault) = doc.find("Fault") {
            let why = fault.find("faultstring").map(|f| f.text.clone()).unwrap_or_else(|| "the server refused the request".into());
            // The fault's detail says which refusal it is (`ErrorInvalidRequest`) and, when the
            // server gives one, a message naming the part it didn't like: "The request is invalid."
            // alone left a refused calendar change unexplained.
            let detail = fault.find("detail");
            let code = detail.and_then(|d| d.text_of("ResponseCode")).unwrap_or("").trim().to_string();
            let more = detail.and_then(|d| d.text_of("Message")).unwrap_or("").trim().to_string();
            let transient = TRANSIENT.contains(&code.as_str());
            let unknown = !transient && not_offered(fault, &code);
            let said = [code, more].into_iter().filter(|s| !s.is_empty() && *s != why).collect::<Vec<_>>().join(": ");
            // Masked as for the log: the error is logged as it is by callers, so a token a
            // hostile server reflected in its faultstring must not survive in it.
            let message = masked(&if said.is_empty() { why } else { format!("{why} ({said})") });
            // The answer came whole: the connection is fine, and a refusal of one request (a
            // folder it won't list, an item it won't take) isn't a reason to drop it and start
            // the whole sync again — that kept a big mailbox's sync from ever finishing.
            if unknown {
                return Err(Busy::Unknown(NetError::No(message)));
            }
            return Err(Busy::Failed(if transient { NetError::Later(message) } else { NetError::No(message) }));
        }
        if resp.status == 503 {
            let after = resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(5);
            return Err(Busy::Wait(std::time::Duration::from_secs(after)));
        }
        if !resp.ok() {
            return Err(Busy::Failed(NetError::Protocol(answered_http(resp.status))));
        }
        Ok(doc)
    }

    /// Run an operation on one thing: its single response message, checked.
    /// The account's own address.
    pub(crate) fn email(&self) -> &str {
        &self.email
    }

    pub(crate) fn call_one(&self, body: &str) -> Result<El> {
        let doc = self.call(body)?;
        let m = messages(&doc).first().map(|m| (*m).clone()).ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        check_message(&m)?;
        Ok(m)
    }

    /// Run an operation on many things: every response message checked.
    pub(crate) fn call_all(&self, body: &str) -> Result<()> {
        let doc = self.call(body)?;
        for m in messages(&doc) {
            check_message(m)?;
        }
        Ok(())
    }

    /// Like [`Self::call_all`], but a thing the server no longer has (`ErrorItemNotFound`: a rule,
    /// or another client, moved it first) is skipped, not an error. How many were skipped.
    pub(crate) fn call_all_present(&self, body: &str) -> Result<usize> {
        let doc = self.call(body)?;
        let mut gone = 0;
        for m in messages(&doc) {
            if m.attr("ResponseClass") == Some("Error") && m.text_of("ResponseCode").map(str::trim) == Some("ErrorItemNotFound") {
                gone += 1;
                continue;
            }
            check_message(m)?;
        }
        if gone > 0 {
            // The operation's element, its namespace prefix aside: `<m:MoveItem …>` is "MoveItem".
            let what = op_name(body);
            log::info!("ews: {gone} item(s) already gone from the server, skipped ({what})");
        }
        Ok(gone)
    }

    /// Like [`Self::call_all_present`], for mail given to the server to put in its mailbox's
    /// Deleted Items: one it refuses for want of rights (Exchange's `ErrorAccessDenied`) or
    /// whose move there fails (grommunio's `ErrorMoveCopyFailed`, its only word for Deleted
    /// Items refusing it) makes the whole [`quatrelle_model::job::TRASH_REFUSED`], the refusal
    /// the engine asks about; any other failure stays the server's own (a busy server's, tried
    /// again later).
    pub(crate) fn call_to_deleted_items(&self, body: &str) -> Result<()> {
        let doc = self.call(body)?;
        let mut refused = false;
        for m in messages(&doc) {
            match (m.attr("ResponseClass"), m.text_of("ResponseCode").map(str::trim)) {
                (Some("Error"), Some("ErrorItemNotFound")) => log::info!("ews: an item already gone from the server, skipped (to Deleted Items)"),
                (Some("Error"), Some("ErrorAccessDenied" | "ErrorMoveCopyFailed")) => refused = true,
                _ => check_message(m)?,
            }
        }
        if refused { Err(NetError::Refused(quatrelle_model::job::TRASH_REFUSED.into())) } else { Ok(()) }
    }
}

/// The name of a request's first element, its namespace prefix aside (`<m:MoveItem>`: "MoveItem").
pub(super) fn op_name(body: &str) -> &str {
    let element = body.trim_start().trim_start_matches('<').split(|c: char| c == '>' || c == '/' || c.is_whitespace()).next().unwrap_or("");
    element.rsplit(':').next().unwrap_or("")
}

/// What an HTTP refusal without a SOAP answer says.
pub(super) fn answered_http(status: u16) -> String {
    format!("Exchange answered HTTP {status}")
}

/// [`without_secret_parsed`] for each of this session's secrets, in order.
fn cut_all(text: &mut String, secrets: &[String]) {
    for secret in secrets {
        if text.contains(secret.as_str()) {
            *text = without_secret_parsed(text, Some(secret));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{El, not_offered, op_name, parse};

    /// A SOAP fault that says the server doesn't know the request: Exchange's codes for it, or a
    /// server's own words without Exchange's detail; a refusal Exchange explains isn't one.
    #[test]
    fn a_fault_says_when_the_server_doesnt_know_the_request() {
        let fault = |inner: &str| -> El {
            parse(&format!("<s:Envelope><s:Body><s:Fault>{inner}</s:Fault></s:Body></s:Envelope>")).find("Fault").cloned().unwrap_or_default()
        };
        let grommunio = fault("<faultcode>SOAP:Server</faultcode><faultstring>Unknown request 'GetReminders'.</faultstring>");
        assert!(not_offered(&grommunio, ""));
        let version = fault(
            "<faultcode>a:ErrorInvalidServerVersion</faultcode><faultstring>x</faultstring><detail><e:ResponseCode>ErrorInvalidServerVersion</e:ResponseCode></detail>",
        );
        assert!(not_offered(&version, "ErrorInvalidServerVersion"));
        let denied = fault(
            "<faultcode>a:ErrorAccessDenied</faultcode><faultstring>x</faultstring><detail><e:ResponseCode>ErrorAccessDenied</e:ResponseCode></detail>",
        );
        assert!(!not_offered(&denied, "ErrorAccessDenied"));
    }

    #[test]
    fn the_operation_is_named_without_its_prefix() {
        assert_eq!(op_name("<m:MoveItem><m:ToFolderId/></m:MoveItem>"), "MoveItem");
        assert_eq!(op_name(" <m:DeleteItem DeleteType=\"MoveToDeletedItems\">"), "DeleteItem");
        assert_eq!(op_name("<GetItem/>"), "GetItem");
        assert_eq!(op_name(""), "");
    }
}
