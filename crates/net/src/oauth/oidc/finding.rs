// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation's sign-in page found from an address alone, as Outlook and phones do: its
//! Exchange server, asked with no credential, refuses and says in a `Bearer` challenge where its
//! authority is (`authorization_uri`); that authority's discovery document names the issuer, the
//! very value an account is given ([`super::discover`]).
//!
//! What is hostile here: every answer, and the name of every host in it. What is protected: who
//! the person is, and where Quatrelle goes on its own.
//! - Asked before the user's click: the hosts Autodiscover asks for the address's domain, and the
//!   authority when it's one of them or on the address's site. The issuer is asked nothing: it's
//!   shown, and [`super::discover`] reads its own document once the user goes on.
//! - Over https with its certificate checked, no redirect followed, no credential, no cookie, no
//!   name; the question says neither the address nor whose it is.
//! - Of the authority's document only `issuer` is taken: its endpoints are a relay's, made for
//!   Outlook. The challenge's `client_id` is the server's, never Quatrelle's.
//! - Two authorities announced are none, and so is anything that can't be read in one way.
//!
//! No server is a case of its own: any that announces a page is asked alike.

use std::time::{Duration, Instant};

use quatrelle_model::addr::sign_in_page::{microsoft_host, named_host};
use quatrelle_model::addr::trust::{site, url_host};
use serde_json::Value;

use super::DISCOVERY_MAX;
use crate::ews::{FIRST_ANSWER, address_domain, asked_without_credentials, log_try, on_the_tests_computer};
use crate::http::{Request, Response, Url, challenges, send_within_unfollowed};

/// How long a search may take in all, its three hosts included.
pub const SEARCH_DEADLINE: Duration = Duration::from_secs(15);

/// The longest authority taken: a challenge's value is cut at 1024 bytes, and one cut would be
/// read as another address.
const MAX_AUTHORITY: usize = 512;

/// An Autodiscover question (MS-OXDSCLI) that doesn't say about whom: whoever asks for a sign-in
/// refuses it before reading it.
pub(crate) const QUESTION: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
    <Autodiscover xmlns=\"http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006\"><Request>\
    <AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema>\
    </Request></Autodiscover>";

/// A page found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its issuer.
    pub issuer: String,
    /// The server that announces it takes a password too.
    pub password: bool,
}

/// The page `email`'s organisation signs its accounts in on, when its Exchange server
/// announces one that can be proposed. `wanted` is asked before each request: another address
/// typed meanwhile, nothing more is asked about this one.
pub fn find_page(email: &str, wanted: &dyn Fn() -> bool) -> Option<Found> {
    find_page_within(email, wanted, SEARCH_DEADLINE)
}

/// [`find_page`], given up `within` that long.
pub(crate) fn find_page_within(email: &str, wanted: &dyn Fn() -> bool, within: Duration) -> Option<Found> {
    let until = Instant::now().checked_add(within)?;
    let left = || until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
    let domain = address_domain(email).filter(|d| d.contains('.'))?;
    let urls = asked_without_credentials(email);
    let hosts: Vec<String> = urls.iter().filter_map(|u| url_host(u)).map(|h| h.to_ascii_lowercase()).collect();
    for (i, url) in urls.iter().enumerate() {
        if !wanted() {
            return None;
        }
        // Another to ask after it: it has less time to say its first word.
        let time = if i + 1 < urls.len() { left()?.min(FIRST_ANSWER) } else { left()? };
        let began = Instant::now();
        let came = send_within_unfollowed(&Request::post(url, "text/xml; charset=utf-8", QUESTION.as_bytes().to_vec(), DISCOVERY_MAX), time);
        log_try(i + 1, urls.len(), began, &came);
        let Ok(resp) = came else { continue };
        if resp.status != 401 {
            continue;
        }
        // The first that asks for a sign-in is the domain's Exchange server: what it says stands.
        let asked = asked_by(&resp);
        let authority = authority_of(&authority_announced(&asked)?, &domain, &hosts)?;
        if !wanted() {
            return None;
        }
        let url = format!("{authority}/.well-known/openid-configuration");
        let doc = send_within_unfollowed(&Request::get(&url, DISCOVERY_MAX), left()?).ok().filter(|r| r.status == 200)?;
        let issuer = issuer_in(&doc.body)?;
        log::info!("sign-in page: {} announces {}", url_host(&authority).unwrap_or_default(), url_host(&issuer).unwrap_or_default());
        return Some(Found { issuer, password: takes_a_password(&asked) });
    }
    None
}

/// Whether these `WWW-Authenticate` headers offer a sign-in that a password makes (NTLM,
/// Kerberos, Basic).
fn takes_a_password(headers: &[String]) -> bool {
    challenges(headers).iter().any(|c| ["ntlm", "negotiate", "basic"].iter().any(|s| c.scheme.eq_ignore_ascii_case(s)))
}

/// An answer's `WWW-Authenticate` headers.
fn asked_by(resp: &Response) -> Vec<String> {
    resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).map(|(_, v)| v.clone()).collect()
}

/// The `authorization_uri` of the `Bearer` challenges in these `WWW-Authenticate` headers: one,
/// said once or the same each time. Two are none: whichever is right, the other isn't.
pub fn authority_announced(headers: &[String]) -> Option<String> {
    let all = challenges(headers);
    let mut said = all
        .iter()
        .filter(|c| c.scheme.eq_ignore_ascii_case("bearer"))
        .flat_map(|c| &c.params)
        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization_uri"))
        .map(|(_, uri)| uri.as_str());
    let first = said.next()?;
    said.all(|other| other == first).then(|| first.to_string())
}

/// The authority an `authorization_uri` is of (what comes before `/oauth2/authorize` or
/// `/oauth2/v2.0/authorize`), when it may be asked for its document about an address at `domain`:
/// https, a plain path, and a host that is one of `asked` (those asked already) or on the
/// domain's site. Elsewhere, in figures, this computer or Microsoft's: none.
pub fn authority_of(uri: &str, domain: &str, asked: &[String]) -> Option<String> {
    if uri.len() > MAX_AUTHORITY || !uri.starts_with("https://") && !on_the_tests_computer(uri) {
        return None;
    }
    let one = uri.strip_suffix('/').unwrap_or(uri);
    let authority = one.strip_suffix("/oauth2/authorize").or_else(|| one.strip_suffix("/oauth2/v2.0/authorize"))?;
    // Read alike by whoever reads it: no user name, query, escape or parent folder in it, no name
    // ending in a dot (a Windows server drops it), and the host the connection goes to is the one
    // looked at here.
    let (_, rest) = authority.split_once("://")?;
    let (at, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let plain = |s: &str, more: &[u8]| s.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    if !plain(at, b".-:[]") || !plain(path, b"/.-_~") || path.split('/').any(|p| p.ends_with('.') || p.contains("..")) {
        return None;
    }
    let host = url_host(authority)?.to_ascii_lowercase();
    if Url::parse(authority).ok()?.host != host.trim_matches(|c| c == '[' || c == ']') || microsoft_host(&host) {
        return None;
    }
    let here = asked.contains(&host) || named_host(&host) && site(&host) == site(domain);
    here.then(|| authority.to_string())
}

/// The issuer an authority's discovery document names, when it can be proposed: one an account
/// can be given ([`quatrelle_model::valid_oidc_issuer`]) as it is written there, in plain ASCII,
/// its host a name and not Microsoft's.
pub fn issuer_in(document: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(document).ok()?;
    let issuer = doc.get("issuer")?.as_str()?;
    let as_kept = quatrelle_model::valid_oidc_issuer(issuer) && quatrelle_model::oidc_issuer_typed(issuer) == issuer;
    if !as_kept || !issuer.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'"' | b'<' | b'>')) {
        return None;
    }
    let host = url_host(issuer)?.to_ascii_lowercase();
    // The host shown is the one the connection goes to.
    if Url::parse(issuer).ok()?.host != host {
        return None;
    }
    // (The tests' provider serves on 127.0.0.1, which no other build takes for an issuer.)
    ((named_host(&host) && !microsoft_host(&host)) || on_the_tests_computer(issuer)).then(|| issuer.to_string())
}

#[cfg(test)]
mod tests;
