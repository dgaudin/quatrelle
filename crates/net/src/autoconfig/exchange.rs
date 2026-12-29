// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation's own Exchange server (Microsoft's, grommunio, any that speaks EWS), looked for
//! when an address's domain publishes no settings, as Outlook does: the hosts Autodiscover asks are
//! asked with no credential, and without saying about whom. The account is then proposed for an
//! Exchange server, its address found by Autodiscover once it signs in.
//!
//! What is hostile here: every answer. What is protected: where a password would go. Nothing is
//! taken from an answer but that a sign-in is asked for, and which kinds: no address, no name. The
//! hosts are the domain's own, over https with their certificate checked, no redirect followed.
//!
//! Hosting providers answer at Autodiscover too, for IMAP: only what an Exchange server asks for
//! (NTLM, Negotiate, a `Bearer` that says where its authority is) counts there. Asked for less
//! (`Basic` alone), or at the domain's plain address, whose web site may ask anyone to sign in, EWS
//! itself must ask as well, where a path that isn't there doesn't.

use std::time::Instant;

use quatrelle_model::AccountConfig;
use quatrelle_model::addr::trust::url_host;

use super::Found;
use crate::ews::{AUTODISCOVER, FIRST_ANSWER, address_domain, asked_without_credentials, log_try};
use crate::http::{Challenge, Request, Response, challenges, send_within_unfollowed};
use crate::oauth::oidc::finding::QUESTION;

/// The largest answer read: what is looked at is its status and its headers.
const MAX_ANSWER: usize = 64 << 10;

/// A path no server has.
const NOWHERE: &str = "/EWS-none/Exchange.asmx";

/// The settings of an account on the Exchange server that answers for `email`'s domain, if one does.
pub(super) fn found(email: &str) -> Option<Found> {
    let domain = address_domain(email).filter(|d| d.contains('.'))?;
    answers(email).then(|| {
        log::info!("autoconfiguration: an Exchange server answers for the domain");
        let config = AccountConfig { ews: Some(AUTODISCOVER.to_string()), ..AccountConfig::guess(email) };
        Found { config, source: format!("the Exchange server of {domain}"), unverified: false }
    })
}

/// Whether an Exchange server answers for `email`'s domain: the first host that asks for a sign-in
/// says it, as Autodiscover takes it.
fn answers(email: &str) -> bool {
    let urls = asked_without_credentials(email);
    for (i, url) in urls.iter().enumerate() {
        let began = Instant::now();
        let came = asked(url);
        log_try(i + 1, urls.len(), began, &came);
        let Some(offered) = came.ok().as_ref().and_then(sign_ins) else { continue };
        let named = url_host(url).is_some_and(|h| h.to_ascii_lowercase().starts_with("autodiscover."));
        return named && offered.iter().any(exchange_only) || ews_asks(url);
    }
    false
}

/// The question asked at `url`, as Autodiscover and EWS take theirs: with a `POST` (grommunio's EWS
/// refuses anything else before it asks for a sign-in).
fn asked(url: &str) -> crate::Result<Response> {
    let question = Request::post(url, "text/xml; charset=utf-8", QUESTION.as_bytes().to_vec(), MAX_ANSWER);
    send_within_unfollowed(&question, FIRST_ANSWER)
}

/// The sign-ins an answer asks for, when it's that one is needed.
fn sign_ins(resp: &Response) -> Option<Vec<Challenge>> {
    let said = resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    (resp.status == 401).then(|| challenges(&said))
}

/// Whether a sign-in is one an Exchange server asks for and a mail host's Autodiscover doesn't.
fn exchange_only(c: &Challenge) -> bool {
    let is = |scheme: &str| c.scheme.eq_ignore_ascii_case(scheme);
    is("ntlm") || is("negotiate") || is("bearer") && c.param("authorization_uri").is_some()
}

/// Whether EWS, on the host of `autodiscover`, asks for a sign-in (any it offers will do), and not
/// because the whole host does.
fn ews_asks(autodiscover: &str) -> bool {
    let Some((scheme, rest)) = autodiscover.split_once("://") else { return false };
    let host = rest.split('/').next().unwrap_or(rest);
    let asks = |path: &str| {
        let came = asked(&format!("{scheme}://{host}{path}"));
        came.ok().as_ref().and_then(sign_ins).is_some_and(|offered| !offered.is_empty())
    };
    asks("/EWS/Exchange.asmx") && !asks(NOWHERE)
}

#[cfg(test)]
mod tests;
