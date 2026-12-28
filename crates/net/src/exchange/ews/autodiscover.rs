// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: Autodiscover — a server's address found from an email address, and what its answer says about a mailbox.

use std::time::{Duration, Instant};

use quatrelle_model::addr::kerberos::{KDC_PORT, KerberosConfig, KerberosProblem, KerberosProposal, proposed_realm};
use quatrelle_model::addr::trust::{Service, Trust, site, url_host};

use super::*;

/// The address in an Autodiscover answer about a mailbox.
pub(super) fn autodiscover_smtp(xml: &str) -> Option<String> {
    let doc = parse(xml);
    doc.find("AutoDiscoverSMTPAddress").map(|a| a.text.trim().to_string()).filter(|a| a.contains('@') && a.len() < 320)
}

/// The X.500 name in an Autodiscover answer about a mailbox (`User/LegacyDN`, MS-OXDSCLI
/// 2.2.4.1.1.1.2), with the address the answer says it's about (`AutoDiscoverSMTPAddress`) when
/// it says one: a name only of what an X.500 name holds (ASCII, starting `/`, bounded).
pub(crate) fn autodiscover_legacy_dn(xml: &str) -> Option<(String, Option<String>)> {
    let doc = parse(xml);
    let user = doc.find("User")?;
    let dn = user.text_of("LegacyDN")?.trim();
    let ok = dn.starts_with('/') && dn.len() <= 1024 && dn.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
    let said = user.text_of("AutoDiscoverSMTPAddress").map(|a| a.trim().to_string()).filter(|a| a.contains('@') && a.len() < 320);
    ok.then(|| (dn.to_string(), said))
}

/// The public folder hierarchy mailbox in an Autodiscover answer about the account (Exchange
/// 2013 and later: `PublicFolderInformation`'s `SmtpAddress`).
pub(super) fn autodiscover_public(xml: &str) -> Option<String> {
    let doc = parse(xml);
    doc.find("PublicFolderInformation")
        .and_then(|p| p.find("SmtpAddress"))
        .map(|a| a.text.trim().to_string())
        .filter(|a| a.contains('@') && a.len() < 320)
}

/// A mailbox Autodiscover maps to the account (Outlook opens these by itself).
pub(super) struct Alternative {
    pub(super) name: String,
    pub(super) smtp: Option<String>,
    pub(super) legacy_dn: Option<String>,
}

/// The mailboxes an Autodiscover answer maps to the account: `AlternativeMailbox` entries for
/// mailboxes it may open (`Delegate`, `TeamMailbox`), not its archive ([`archive_mailbox`]).
pub(super) fn alternative_mailboxes(xml: &str) -> Vec<Alternative> {
    let doc = parse(xml);
    let mut alts = Vec::new();
    doc.all("AlternativeMailbox", &mut alts);
    alts.iter()
        .filter(|a| a.text_of("Type").is_some_and(|t| matches!(t.trim(), "Delegate" | "TeamMailbox")))
        .map(|a| alternative(a))
        .take(MAX_SHARED)
        .collect()
}

/// One `AlternativeMailbox` entry, its texts bounded.
fn alternative(a: &El) -> Alternative {
    let text = |k: &str| a.text_of(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && v.len() < 500);
    Alternative { name: text("DisplayName").unwrap_or_default(), smtp: text("SmtpAddress").filter(|v| v.contains('@')), legacy_dn: text("LegacyDN") }
}

/// The account's online archive in an Autodiscover answer: the first `AlternativeMailbox` of type
/// `Archive` (Exchange 2010 SP1 and later; Outlook's "Online Archive"), with the name the server
/// gives it (shortened, without control characters; empty when it gives none) and its address
/// when it has one.
pub(super) fn archive_mailbox(xml: &str) -> Option<Alternative> {
    let doc = parse(xml);
    let mut alts = Vec::new();
    doc.all("AlternativeMailbox", &mut alts);
    let a = alts.iter().find(|a| a.text_of("Type").is_some_and(|t| t.trim() == "Archive"))?;
    let mut found = alternative(a);
    found.name = clean_name(a.text_of("DisplayName").unwrap_or_default());
    found.smtp = found.smtp.filter(|s| s.len() < 320 && !s.chars().any(|c| c.is_control() || c.is_whitespace()));
    Some(found)
}

/// The online archive an Autodiscover answer names, as [`archive_mailbox`] reads it: its name and
/// its address (the fuzz target reads it so).
pub fn archive_named(xml: &str) -> Option<(String, Option<String>)> {
    archive_mailbox(xml).map(|a| (a.name, a.smtp))
}

/// A name the server gives (a mailbox's, a folder's) as it's shown: without control characters,
/// at most [`MAX_NAME`] characters.
pub(super) fn clean_name(name: &str) -> String {
    name.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_string()
}

/// Characters kept of a name the server gives.
pub(super) const MAX_NAME: usize = 120;

/// The domain of an address, when it can name a host (letters, digits, dots and hyphens), in
/// lower case.
pub(crate) fn address_domain(email: &str) -> Option<String> {
    let domain = email.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).unwrap_or_default();
    let ok = !domain.is_empty() && domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    ok.then_some(domain)
}

/// How long an address asked has to answer its first word (connection and encryption included)
/// while another can be asked after it.
#[cfg(not(test))]
pub(crate) const FIRST_ANSWER: Duration = Duration::from_secs(5);
#[cfg(test)]
pub(crate) const FIRST_ANSWER: Duration = Duration::from_secs(2);

/// How long the address before `after` in a discovery has for its first word: [`FIRST_ANSWER`]
/// while one of `after` is to be asked (`asked`), the usual delays (`None`) for the last.
pub(super) fn patience(after: &[String], asked: impl Fn(&str) -> bool) -> Option<Duration> {
    after.iter().any(|u| asked(u)).then_some(FIRST_ANSWER)
}

/// Every address of a discovery is to be asked.
pub(super) fn any_address(_: &str) -> bool {
    true
}

/// A discovery's address asked, for the log: which one of how many, what came of it and the time
/// it took. Neither the address nor an error's words, which name the account's domain.
pub(crate) fn log_try(which: usize, of: usize, began: Instant, came: &Result<Response>) {
    let what = match came {
        Ok(resp) => format!("HTTP {}", resp.status),
        Err(NetError::Io(e)) if e.kind() == std::io::ErrorKind::TimedOut => "no answer in time".into(),
        Err(NetError::Io(_) | NetError::Closed(_)) => "no connection".into(),
        Err(NetError::Tls(_)) => "no secure connection".into(),
        Err(NetError::Auth(_) | NetError::Split(_) | NetError::Kerberos(_) | NetError::Session(_)) => "the sign-in failed".into(),
        Err(_) => "no usable answer".into(),
    };
    log::info!("autodiscover: address {which} of {of}: {what}, {:.1} s", began.elapsed().as_secs_f32());
}

impl Client {
    /// The same session, its server given `within` to answer its first word (it may not be
    /// there); once it has, the usual delays, for a sign-in that takes its time. `None`: those
    /// from the start.
    #[must_use]
    pub(super) fn answering(self, within: Option<Duration>) -> Client {
        self.first_answer.set(within);
        self
    }

    /// [`Client::post_with`] of a discovery's question, its time in the log ([`log_try`]).
    pub(super) fn post_try(&self, body: &str, headers: &[(&str, &str)], which: usize, of: usize) -> Result<Response> {
        let began = Instant::now();
        let came = self.post_with(body.as_bytes().to_vec(), headers);
        log_try(which, of, began, &came);
        came
    }
}

/// Where Autodiscover is asked (POX, MS-OXDSCLI): the domain's `autodiscover.` host, then the
/// domain itself.
pub(super) fn autodiscover_urls(email: &str) -> Vec<String> {
    let Some(domain) = address_domain(email) else { return Vec::new() };
    vec![format!("https://autodiscover.{domain}/autodiscover/autodiscover.xml"), format!("https://{domain}/autodiscover/autodiscover.xml")]
}

/// The addresses a search asks with no credential about `email`: [`autodiscover_urls`], or those a
/// test set for it ([`TEST_BASES`]).
pub(crate) fn asked_without_credentials(email: &str) -> Vec<String> {
    #[cfg(test)]
    {
        let bases = TEST_BASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, urls)) = bases.iter().find(|(a, _)| a == email) {
            return urls.clone();
        }
    }
    autodiscover_urls(email)
}

/// `base` with its host replaced by `domain`, its port and path kept: where a test asks about an
/// address on another domain (the fakes answer on 127.0.0.1 and localhost alike).
fn on_host(base: &str, domain: &str) -> String {
    let Some((scheme, rest)) = base.split_once("://") else { return base.to_string() };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let port = authority.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|(_, p)| format!(":{p}")).unwrap_or_default();
    format!("{scheme}://{domain}{port}{path}")
}

/// Whether the account's credentials may go to this host (an `EwsUrl`'s, a `RedirectAddr`'s
/// domain): `Untrusted` names its site otherwise.
pub(super) fn allowed(host: &str, trust: &Trust) -> Result<()> {
    if trust.allows(host) { Ok(()) } else { Err(NetError::Untrusted { site: site(host) }) }
}

/// Whether the password may go where an Autodiscover answer says (an `EwsUrl`'s host, a
/// `RedirectAddr`'s domain): [`allowed`], and a host of the account's own ([`Trust::owns`]: its
/// address's domain, its servers, the hosts their provider and the domain above the address's name
/// for Exchange, a site the user allowed) or Microsoft 365's. A neighbour on the site of one of the account's servers is refused, never
/// asked: at a shared host anyone may rent one (GHSA-fqq8-f723-24r4).
pub(crate) fn owned(host: &str, trust: &Trust) -> Result<()> {
    allowed(host, trust)?;
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let microsoft = h == "outlook.office365.com" || h.ends_with(".outlook.com");
    if trust.owns(&h, Service::Exchange) || microsoft {
        Ok(())
    } else {
        Err(NetError::Refused(format!(
            "Autodiscover named {h}, which isn't one of this account's servers though on the same site as one (at a shared host, another customer's may be there): nothing was sent there; if it is your provider's, allow {} in the account's server settings",
            site(&h)
        )))
    }
}

/// Tests: where a worker's Autodiscover asks about an address instead of its domain's servers
/// (the fakes listen on 127.0.0.1 only), as (address, the addresses asked in turn); after a
/// redirect, the first with the new domain for its host.
#[cfg(test)]
pub(crate) static TEST_BASES: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// Tests: the fakes answer in plain HTTP, on this computer or under a name that reaches it.
#[cfg(test)]
pub(crate) fn on_the_tests_computer(url: &str) -> bool {
    url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
        || url.starts_with("http://") && url_host(url).is_some_and(|h| crate::stream::in_test_loopback(&h))
}
#[cfg(not(test))]
pub(crate) fn on_the_tests_computer(_: &str) -> bool {
    false
}

/// The EWS address in an Autodiscover answer (the outside one first), or the address to ask
/// about instead (a redirect).
pub(super) fn autodiscover_answer(xml: &str) -> (Option<String>, Option<String>) {
    let doc = parse(xml);
    let Some(account) = doc.find("Account") else { return (None, None) };
    if account.text_of("Action") == Some("redirectAddr") {
        return (None, account.text_of("RedirectAddr").map(|r| r.trim().to_string()));
    }
    let protocols: Vec<&El> = account.children("Protocol").collect();
    let url = ["EXPR", "EXCH", "WEB"]
        .iter()
        .find_map(|kind| protocols.iter().find(|p| p.text_of("Type") == Some(kind)).and_then(|p| p.text_of("EwsUrl")))
        .map(|u| u.trim().to_string())
        .filter(|u| u.starts_with("https://") || on_the_tests_computer(u));
    (url, None)
}

/// Find a mailbox's EWS address with Autodiscover, signed in as the account. `base`: where to
/// ask instead of the usual addresses (tests); an address redirected to another domain is asked
/// about at `base` with that domain for its host. `trust`: the sites the account's credentials
/// may go to.
pub fn autodiscover(email: &str, user: &str, password: &str, base: Option<&str>, trust: &Trust) -> Result<String> {
    autodiscover_as(email, user, password, base, None, trust)
}

/// [`autodiscover`], naming itself `agent` to the servers asked.
pub fn autodiscover_as(email: &str, user: &str, password: &str, base: Option<&str>, agent: Option<&str>, trust: &Trust) -> Result<String> {
    autodiscover_with(email, user, password, base, agent, None, trust)
}

/// [`autodiscover_as`], with the account's Kerberos settings: a candidate that offers
/// `Negotiate` is signed in with Kerberos (a `NoServiceName` there passes to the next
/// candidate, or to NTLM in Négocier, through the sign-in's own fallbacks).
pub fn autodiscover_kerberos(
    email: &str,
    user: &str,
    password: &str,
    base: Option<&str>,
    agent: Option<&str>,
    kerberos: &KerberosConfig,
    trust: &Trust,
) -> Result<String> {
    autodiscover_with(email, user, password, base, agent, Some(kerberos), trust)
}

fn autodiscover_with(
    email: &str,
    user: &str,
    password: &str,
    base: Option<&str>,
    agent: Option<&str>,
    kerberos: Option<&KerberosConfig>,
    trust: &Trust,
) -> Result<String> {
    // Where the first round asks instead of the address's domain (tests): `base`, or for a
    // worker's own Autodiscover the addresses a test set for this address.
    let first: Option<Vec<String>> = base.map(|b| vec![b.to_string()]);
    #[cfg(test)]
    let first = first.or_else(|| {
        let bases = TEST_BASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bases.iter().find(|(a, _)| a == email).map(|(_, b)| b.clone())
    });
    let mut address = email.to_string();
    for round in 0..3 {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><Autodiscover xmlns=\"http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006\">\
             <Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>",
            esc(&address)
        );
        let urls = match &first {
            Some(f) if round == 0 => f.clone(),
            Some(f) => f.first().zip(address_domain(&address)).map(|(b, d)| vec![on_host(b, &d)]).unwrap_or_default(),
            None => autodiscover_urls(&address),
        };
        let mut redirect = None;
        let mut last = NetError::No("Autodiscover found no Exchange server for this address".into());
        // An Exchange's answer naming a site the account doesn't trust. It stands, as Outlook
        // takes it: the domain's other address isn't asked (its web server's 401 would read as a
        // wrong password, and the question would never come).
        let mut untrusted = None;
        let trusted = |url: &str| round == 0 || url_host(url).is_some_and(|h| allowed(&h, trust).is_ok());
        for (i, url) in urls.iter().enumerate() {
            // After a redirect, each address asked must itself be on a trusted site: a domain
            // allowed that is a public suffix itself mustn't widen what is asked.
            if round > 0 {
                match url_host(url).map(|h| allowed(&h, trust)) {
                    Some(Ok(())) => {}
                    Some(Err(e)) => {
                        untrusted.get_or_insert(e);
                        continue;
                    }
                    None => {
                        last = NetError::Protocol("Autodiscover was sent to an address that can't be read safely".into());
                        continue;
                    }
                }
            }
            let c = match Client::new(url, user, password, email) {
                Ok(c) => {
                    let c = c.with_agent(agent).answering(patience(urls.get(i + 1..).unwrap_or_default(), trusted));
                    match kerberos {
                        Some(k) => c.with_kerberos(k),
                        None => c,
                    }
                }
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            match c.post_try(&body, &[], i + 1, urls.len()) {
                Ok(resp) if resp.ok() => match autodiscover_answer(&String::from_utf8_lossy(&resp.body)) {
                    // The server the mailbox is on: only on a site the account trusts, on a
                    // host of its own.
                    (Some(found), _) => match url_host(&found).map(|h| owned(&h, trust)) {
                        Some(Ok(())) => return Ok(found),
                        Some(Err(e)) => {
                            untrusted = Some(e);
                            break;
                        }
                        None => last = NetError::Protocol("Autodiscover named an address that can't be read safely".into()),
                    },
                    // Another address to ask about: only on a domain the account trusts, or
                    // the password would go there with the next question.
                    (None, Some(r)) if r != address && r.contains('@') => {
                        if let Some(Err(e)) = address_domain(&r).map(|d| owned(&d, trust)) {
                            untrusted = Some(e);
                            break;
                        }
                        // Trusted, or no domain to ask (then there's nowhere to ask either).
                        redirect = Some(r);
                        break;
                    }
                    _ => {}
                },
                Ok(resp) => last = NetError::Protocol(format!("Autodiscover answered HTTP {}", resp.status)),
                Err(e @ (NetError::Auth(_) | NetError::Split(_))) => return Err(e),
                // Nothing to do with this address: the next would say the same, and what helps
                // would be lost under its own trouble.
                Err(
                    e @ NetError::Session(
                        KerberosProblem::NoTicket
                        | KerberosProblem::Unsupported
                        | KerberosProblem::NoKdc
                        | KerberosProblem::Skew
                        | KerberosProblem::AccountLocked,
                    ),
                ) => return Err(e),
                Err(e) => last = e,
            }
        }
        match (redirect, untrusted) {
            (Some(r), _) => address = r,
            (None, Some(e)) => return Err(e),
            (None, None) => return Err(last),
        }
    }
    Err(NetError::No("Autodiscover sent Quatrelle round in circles".into()))
}

/// Find a mailbox's EWS address with Autodiscover, signed in with a bearer token (an OpenID
/// Connect account): asked only at the account's own `https://autodiscover.<domain>/…` (never
/// the domain's plain address), a redirect to another domain is never followed, and the EWS
/// address kept is over `https` on the account's domain or a subdomain of it, or on a host of the
/// account's own on a site it trusts ([`owned`]) — another site is [`NetError::Untrusted`], asked
/// before any token goes there, and a neighbour of its servers refused. An `http` answer is
/// refused outright. `base`: where to ask instead (tests).
pub fn autodiscover_bearer(email: &str, token: &str, base: Option<&str>, agent: Option<&str>, trust: &Trust) -> Result<String> {
    let Some(domain) = address_domain(email) else { return Err(NetError::No("the address has no domain".into())) };
    let urls: Vec<String> = match base {
        Some(b) => vec![b.to_string()],
        None => {
            #[cfg(test)]
            let from_test =
                TEST_BASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(a, _)| a == email).map(|(_, b)| b.clone());
            #[cfg(test)]
            if let Some(b) = from_test {
                b
            } else {
                vec![format!("https://autodiscover.{domain}/autodiscover/autodiscover.xml")]
            }
            #[cfg(not(test))]
            vec![format!("https://autodiscover.{domain}/autodiscover/autodiscover.xml")]
        }
    };
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Autodiscover xmlns=\"http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006\">\
         <Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>",
        esc(email)
    );
    let mut last = NetError::No("Autodiscover found no Exchange server for this address".into());
    for (i, url) in urls.iter().enumerate() {
        let c = match Client::bearer_client(url, email, token, email) {
            Ok(c) => c.with_agent(agent).answering(patience(urls.get(i + 1..).unwrap_or_default(), any_address)),
            Err(e) => {
                last = e;
                continue;
            }
        };
        match c.post_try(&body, &[], i + 1, urls.len()) {
            Ok(resp) if resp.ok() => match autodiscover_answer(&String::from_utf8_lossy(&resp.body)) {
                // The server the mailbox is on: https, on the account's domain or a subdomain,
                // or a site the account trusts — before any token goes there, asked if not.
                (Some(found), _) => {
                    return match url_host(&found) {
                        Some(host) if host == domain || host.ends_with(&format!(".{domain}")) => Ok(found),
                        Some(host) => owned(&host, trust).map(|()| found),
                        None => Err(NetError::Protocol("Autodiscover named an address that can't be read safely".into())),
                    };
                }
                // A redirect to another address or domain: never followed with a token.
                (None, Some(r)) => {
                    let site = address_domain(&r).map(|d| site(&d)).unwrap_or_else(|| site(&r));
                    return Err(NetError::Untrusted { site });
                }
                (None, None) => return Err(last),
            },
            Ok(resp) => last = NetError::Protocol(format!("Autodiscover answered HTTP {}", resp.status)),
            Err(e @ (NetError::Auth(_) | NetError::Split(_))) => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// What a Kerberos sign-in would need for this address, asked without any credential being
/// sent: the realm proposed for the account ([`proposed_realm`]), and the controllers the
/// realm's DNS names for `_kerberos._tcp.<realm>`, most preferred first. `Some` when a
/// candidate answered 401 offering `Negotiate`; `None` when none did. Nothing is sent to any
/// KDC here, and no password anywhere: the password goes to the controllers only once the
/// user confirms them. `base`: where to ask instead of the usual addresses (tests).
pub fn kerberos_proposal(email: &str, user: &str, base: Option<&str>, trust: &Trust) -> Option<KerberosProposal> {
    let realm = proposed_realm(user, email)?;
    let urls: Vec<String> = match base {
        Some(b) => vec![b.to_string()],
        None => asked_without_credentials(email),
    };
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Autodiscover xmlns=\"http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006\">\
         <Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>",
        esc(email)
    );
    let trusted = |url: &str| url_host(url).is_some_and(|h| allowed(&h, trust).is_ok());
    for (i, url) in urls.iter().enumerate() {
        // Only a host the account trusts is asked at all.
        if !trusted(url) {
            continue;
        }
        let req = Request::post(url, "text/xml; charset=utf-8", body.clone().into_bytes(), MAX_ANSWER);
        let began = Instant::now();
        let came = match patience(urls.get(i + 1..).unwrap_or_default(), trusted) {
            Some(within) => crate::http::send_within(&req, within),
            None => crate::http::send(&req),
        };
        log_try(i + 1, urls.len(), began, &came);
        let Ok(resp) = came else { continue };
        if resp.status != 401 {
            continue;
        }
        let headers: Vec<String> =
            resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).map(|(_, v)| v.trim().to_string()).collect();
        if crate::http::challenges(&headers).iter().any(|c| c.scheme.eq_ignore_ascii_case("negotiate")) {
            let name = format!("_kerberos._tcp.{}", realm.to_ascii_lowercase());
            let kdcs = crate::dns::srv_all(&name).into_iter().map(|(h, p)| if p == KDC_PORT { h } else { format!("{h}:{p}") }).collect();
            return Some(KerberosProposal { realm: realm.to_string(), kdcs });
        }
    }
    None
}
