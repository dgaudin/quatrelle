// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: the account's sign-in taken to another address of its server's (Autodiscover, MAPI over
//! HTTP), and a request of another kind than EWS's signed with it.

use super::*;

impl Client {
    /// This session's address.
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// The server's name, for the log.
    pub(crate) fn host(&self) -> String {
        http::Url::parse(&self.url).map(|u| u.host).unwrap_or_default()
    }

    /// Whether every request is signed with a token ([`Scheme::Bearer`]).
    pub(crate) fn signs_with_token(&self) -> bool {
        *self.scheme.borrow() == Scheme::Bearer
    }

    /// What Autodiscover says of the account, asked once a session.
    pub(crate) fn discovered(&self) -> Option<String> {
        self.discovery()
    }

    /// A session signed in as this one is, for `url`, on a connection of its own; how that
    /// address wants to be signed in to is learnt from its own challenge. `url` is one the
    /// account's credentials may go to: the caller sees to it.
    pub(crate) fn beside(&self, url: &str) -> Result<Client> {
        // The password goes along sealed, never opened for it.
        let mut c = Client { password: self.password.clone(), user_agent: self.user_agent.clone(), ..Client::new(url, &self.user, "", &self.email)? };
        // A bearer session's carries the same token, sealed too.
        if self.signs_with_token()
            && let Some(t) = self.bearer.borrow().clone()
        {
            *c.bearer.borrow_mut() = Some(t);
            *c.scheme.borrow_mut() = Scheme::Bearer;
        }
        // The account's Kerberos settings go along, with the same rules as the requests' client
        // (a « Kerberos only » account sends nothing to a server that offers no Negotiate).
        if let Some(k) = self.kerberos.as_ref() {
            c = c.with_kerberos(k);
        }
        Ok(c)
    }

    /// The same session, each of its connections given up `within` after it was opened, whatever
    /// the server answers on it meanwhile.
    #[must_use]
    pub(crate) fn lasting(mut self, within: std::time::Duration) -> Client {
        self.lasts = Some(within);
        self
    }

    /// [`Client::signed`] for a request that mustn't be carried out twice: never sent again once
    /// it went out whole. An error says whether it did, without an answer of the server's.
    pub(crate) fn signed_once(&self, base: Request) -> std::result::Result<Response, (NetError, bool)> {
        self.once.set(true);
        self.lost.set(false);
        let sent = self.signed(base);
        self.once.set(false);
        sent.map_err(|e| (e, self.lost.get()))
    }

    /// Ask Autodiscover where the account's mailbox is reached through MAPI over HTTP
    /// ([MS-OXDSCLI] 2.2.2.1, `X-MapiHttpCapability`): its answer. A question of its own: asked
    /// so, Exchange leaves the EWS address out of its answer. Asked where the account's other
    /// questions are (`autodiscover_targets`), so its sign-in goes nowhere new.
    pub(crate) fn ask_mapi_address(&self) -> std::result::Result<String, crate::exchange::mapi::Fail> {
        use crate::exchange::mapi::Fail;
        let anchor = self.email.clone();
        let headers = [("X-MapiHttpCapability", "1"), ("X-AnchorMailbox", anchor.as_str())];
        self.ask_autodiscover_with(&self.email, false, &headers).map_err(Fail::Net)
    }
}
