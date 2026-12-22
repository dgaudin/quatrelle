// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: the HTTP interface the transport runs over, and signing in (fetching the JMAP
//! session, RFC 8620 §2, and resolving its URLs).

use quatrelle_model::addr::trust::{Service, Trust, site, url_host};
use zeroize::Zeroizing;

use super::*;

/// An HTTP request.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// Header values are wiped when the request is dropped (one carries the credentials).
    pub headers: Vec<(String, Zeroizing<String>)>,
    pub body: Vec<u8>,
    /// Largest body accepted.
    pub max: usize,
    /// The sites (as [`quatrelle_model::addr::trust::site`] gives them) a redirect may carry
    /// this request's credentials to, besides its own URL's.
    pub trusted: Vec<String>,
    /// Not to go twice (a message submitted): once it went out whole, an answer that doesn't come
    /// is [`Error::Unconfirmed`](crate::Error::Unconfirmed), where the client can tell.
    pub once: bool,
}

impl Request {
    pub fn get(url: &str, max: usize) -> Request {
        Request { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Vec::new(), max, trusted: Vec::new(), once: false }
    }

    pub fn post(url: &str, content_type: &str, body: Vec<u8>, max: usize) -> Request {
        Request {
            method: "POST".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), Zeroizing::new(content_type.into()))],
            body,
            max,
            trusted: Vec::new(),
            once: false,
        }
    }

    /// This request, whose credentials may follow a redirect to these sites as well.
    pub fn trusting(mut self, sites: Vec<String>) -> Request {
        self.trusted = sites;
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.headers.push((name.into(), Zeroizing::new(value.into())));
        self
    }
}

/// An HTTP response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    /// Where it ended: the URL the answer came from once the redirects were followed, when the
    /// client knows it.
    pub url: Option<String>,
}

/// The HTTP client JMAP runs over. Implementations follow redirects for GET, never from https
/// to http, and cap the body at [`Request::max`].
#[allow(async_fn_in_trait)]
pub trait Http {
    async fn send(&self, req: Request) -> Result<Response>;

    /// Keeps the `Authorization` header value for the session. The default holds it as it is, in
    /// a buffer wiped when dropped (the browser); the desktop keeps it sealed, in clear only
    /// while a request is built.
    fn keep(&self, header: Zeroizing<String>) -> Box<dyn Credential> {
        Box::new(header)
    }
}

/// What a session sends as its `Authorization` header: the value in clear, for one request.
pub trait Credential: Send + Sync {
    /// The header value, in a copy that wipes itself when dropped. `None` for a credential that
    /// can't be opened: nothing is sent then, not an empty or a partial one.
    fn header(&self) -> Option<Zeroizing<String>>;
}

impl Credential for Zeroizing<String> {
    fn header(&self) -> Option<Zeroizing<String>> {
        Some(Zeroizing::new(String::clone(self)))
    }
}

/// The session URL for what the user typed: a bare host or origin gets the well-known path
/// (RFC 8620 §2.2).
pub fn session_url(input: &str) -> String {
    let s = input.trim().trim_end_matches('/');
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let after_scheme = s.split_once("://").map_or("", |(_, r)| r);
    if after_scheme.contains('/') { s } else { format!("{s}/.well-known/jmap") }
}

/// A signed-in JMAP session.
pub struct Client<H> {
    pub(super) http: H,
    pub(super) auth: Box<dyn Credential>,
    pub(super) api: String,
    pub(super) download: String,
    pub(super) upload: String,
    /// The push template (RFC 8620 §7.3), when the server offers one.
    pub(super) events: Option<String>,
    pub(super) account: String,
    pub(super) submission: bool,
    pub(super) quota: bool,
    pub(super) vacation: bool,
    pub(super) max_get: usize,
    /// The sites the credentials may go to: each request's redirects stay within them.
    pub(super) trusted: Vec<String>,
}

pub(super) fn str_at<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key).and_then(Value::as_str).ok_or_else(|| Error::Protocol(format!("the JMAP session has no `{key}`")))
}

pub(super) fn json_body(resp: &Response) -> Result<Value> {
    serde_json::from_slice(&resp.body).map_err(|e| Error::Protocol(format!("JMAP: {e}")))
}

/// Turn an HTTP failure into the error the caller knows how to handle.
pub(super) fn check(resp: &Response) -> Result<()> {
    match resp.status {
        200..=299 => Ok(()),
        401 | 403 => Err(Error::Auth("the server refused the user name or password".into())),
        // Busy or down: reconnect with back-off.
        429 | 500..=599 => Err(Error::Closed(format!("HTTP {}", resp.status))),
        s => {
            // RFC 7807 problem details, when there are any.
            let detail = serde_json::from_slice::<Value>(&resp.body)
                .ok()
                .and_then(|v| v.get("detail").or_else(|| v.get("type")).and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            Err(Error::Bad(format!("HTTP {s} {detail}").trim().to_string()))
        }
    }
}

/// `{accountId}`-style template variables (RFC 6570 level 1), percent-encoded.
pub(super) fn expand(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), &pct(v));
    }
    out
}

impl<H: Http> Client<H> {
    /// Fetch the session and check it offers mail. `bearer` signs in with an OAuth access token.
    ///
    /// `trust` is where the account's credentials may go (its sites, and its own hosts on them),
    /// besides the session address's site, which the user gave. The session GET follows
    /// redirects with them (credentials go along only within them), and where it ended must be
    /// one of them: a redirect elsewhere answers without the credentials, and that is
    /// `Untrusted`, not a failed sign-in. Every URL the session names (`apiUrl`, `downloadUrl`,
    /// `uploadUrl`, `eventSourceUrl`) is the server's to give, so each must be on a trusted site
    /// too, or the connection fails with `Untrusted` before anything is sent there; and on that
    /// site, on the host that answered for the session or one of the account's own
    /// ([`Trust::owns`]), or it is `Refused`: at a shared host a neighbour on the same site may
    /// be anyone's (GHSA-fqq8-f723-24r4). A push address there is left unused.
    pub async fn connect(http: H, url: &str, user: &str, secret: &str, bearer: bool, trust: &Trust) -> Result<Client<H>> {
        let auth = Zeroizing::new(if bearer {
            format!("Bearer {secret}")
        } else {
            let pair = Zeroizing::new(format!("{user}:{secret}"));
            format!("Basic {}", Zeroizing::new(base64(pair.as_bytes())).as_str())
        });
        let session = session_url(url);
        let mut trusted = trust.sites();
        trusted.push(site_of(&Url::parse(&session)?)?);
        let resp = http
            .send(Request::get(&session, 1 << 20).header("Authorization", &auth).header("Accept", "application/json").trusting(trusted.clone()))
            .await?;
        // The session's relative URLs resolve against where it ended (RFC 8620 §2.2's redirect).
        let base = Url::parse(resp.url.as_deref().unwrap_or(&session))?;
        allowed(&base, &trusted)?;
        check(&resp)?;
        let own = |u: String| on_own_host(u, &base, trust);
        let v = json_body(&resp)?;
        let caps = v.get("capabilities").cloned().unwrap_or(Value::Null);
        if caps.get(MAIL).is_none() {
            return Err(Error::Protocol("this JMAP server doesn't offer mail".into()));
        }
        let account = v
            .get("primaryAccounts")
            .and_then(|p| p.get(MAIL))
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Protocol("no mail account in the JMAP session".into()))?;
        let resolve = |key: &str| -> Result<String> {
            let u = base.join(str_at(&v, key)?)?;
            // Never from HTTPS down to plain HTTP (the password goes with every request).
            if base.https && !u.https {
                return Err(Error::Tls(format!("the JMAP {key} isn't https")));
            }
            allowed(&u, &trusted)?;
            own(u.full())
        };
        // Push is optional: a template that doesn't read, or that names a neighbour, leaves it
        // off, but one on a site the account doesn't trust is said, as the others are.
        let events = match v.get("eventSourceUrl").and_then(Value::as_str).map(|t| template_url(&base, t, &trusted).and_then(own)) {
            Some(Ok(u)) => Some(u),
            Some(Err(e @ Error::Untrusted { .. })) => return Err(e),
            Some(Err(Error::Refused(why))) => {
                log::warn!("JMAP: push is left unused: {why}");
                None
            }
            Some(Err(_)) | None => None,
        };
        let max_get = caps.get(CORE).and_then(|c| c.get("maxObjectsInGet")).and_then(Value::as_u64).unwrap_or(500);
        Ok(Client {
            api: resolve("apiUrl")?,
            // Templates keep their braces: resolve only the part before them.
            download: own(template_url(&base, str_at(&v, "downloadUrl")?, &trusted)?)?,
            upload: own(template_url(&base, str_at(&v, "uploadUrl")?, &trusted)?)?,
            events,
            account: account.to_string(),
            submission: caps.get(SUBMISSION).is_some(),
            quota: caps.get(QUOTA).is_some(),
            vacation: caps.get(VACATION).is_some(),
            max_get: usize::try_from(max_get).unwrap_or(500).clamp(1, 1000),
            auth: http.keep(auth),
            trusted,
            http,
        })
    }

    /// The `Authorization` header value every request carries.
    ///
    /// # Errors
    /// [`Error::Refused`] when the saved sign-in can't be read: no request goes out with an empty one.
    pub fn authorization(&self) -> Result<Zeroizing<String>> {
        self.auth.header().ok_or_else(|| Error::Refused("the saved sign-in couldn't be read".into()))
    }

    /// Carry a new OAuth access token from now on (the old one ran out).
    pub fn set_bearer(&mut self, token: &str) {
        self.auth = self.http.keep(Zeroizing::new(format!("Bearer {token}")));
    }

    /// The push address (RFC 8620 §7.3) for every type of change, when the server pushes.
    pub fn events_url(&self) -> Option<String> {
        self.events.as_ref().map(|t| expand(t, &[("types", "*"), ("closeafter", "no"), ("ping", "30")]))
    }
}

/// A download or upload template resolved against the session URL, braces intact, on a trusted
/// site.
pub(super) fn template_url(base: &Url, t: &str, trusted: &[String]) -> Result<String> {
    let cut = t.find('{').unwrap_or(t.len());
    let (head, rest) = t.split_at(cut);
    let u = base.join(head)?;
    if base.https && !u.https {
        return Err(Error::Tls("a JMAP address isn't https".into()));
    }
    allowed(&u, trusted)?;
    Ok(format!("{}{rest}", u.full()))
}

/// A URL's site ([`site`]); an IPv6 address keeps its brackets, as the account's trusted sites
/// spell it. A host two parsers could read differently (`evil.example\.good.example`, which a
/// browser reads as `evil.example`) is refused: it is no site to trust or to ask about.
pub(super) fn site_of(u: &Url) -> Result<String> {
    let host = if u.host.contains(':') { format!("[{}]", u.host) } else { u.host.clone() };
    url_host(&host)
        .map(|h| site(&h))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Protocol("the JMAP server named an address that can't be read safely".into()))
}

/// A URL the session names (`url`, on a trusted site), kept if it is on the host that answered
/// for the session (`base`'s, which had the credentials) or one of the account's own; `Refused`
/// otherwise.
fn on_own_host(url: String, base: &Url, trust: &Trust) -> Result<String> {
    let host = url_host(&url).unwrap_or_default().to_ascii_lowercase();
    let answered = if base.host.contains(':') { format!("[{}]", base.host) } else { base.host.clone() };
    if (!host.is_empty() && host == answered.to_ascii_lowercase()) || trust.owns(&host, Service::Jmap) {
        Ok(url)
    } else {
        Err(Error::Refused(format!(
            "the JMAP session named {host}, which isn't this account's server though on the same site (at a shared host, another customer's may be there): nothing was sent there; if it is your provider's, allow {} in the account's server settings",
            site(&host)
        )))
    }
}

/// `Untrusted` unless the URL is on one of the trusted sites.
fn allowed(u: &Url, trusted: &[String]) -> Result<()> {
    let s = site_of(u)?;
    if trusted.iter().any(|t| t.eq_ignore_ascii_case(&s)) { Ok(()) } else { Err(Error::Untrusted { site: s }) }
}
