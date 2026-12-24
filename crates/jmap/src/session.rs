// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: the HTTP interface the transport runs over, and signing in (fetching the JMAP
//! session, RFC 8620 §2, and resolving its URLs).

use quatrelle_model::addr::trust::{OwnHosts, Service, Trust, site, url_host};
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
    /// The hosts a redirect may carry this request's credentials to, besides its own URL's.
    pub trusted: OwnHosts,
    /// Not to go twice (a message submitted): once it went out whole, an answer that doesn't come
    /// is [`Error::Unconfirmed`](crate::Error::Unconfirmed), where the client can tell.
    pub once: bool,
}

impl Request {
    pub fn get(url: &str, max: usize) -> Request {
        Request { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Vec::new(), max, trusted: OwnHosts::default(), once: false }
    }

    pub fn post(url: &str, content_type: &str, body: Vec<u8>, max: usize) -> Request {
        Request {
            method: "POST".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), Zeroizing::new(content_type.into()))],
            body,
            max,
            trusted: OwnHosts::default(),
            once: false,
        }
    }

    /// This request, whose credentials may follow a redirect to these hosts as well.
    pub fn trusting(mut self, hosts: OwnHosts) -> Request {
        self.trusted = hosts;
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

/// Whether the session says mail submitted from `account` can ask for delivery receipts.
fn offers_receipts(session: &Value, account: &str) -> bool {
    let of = |v: &Value| {
        let extensions = v.get(SUBMISSION).and_then(|s| s.get("submissionExtensions")).and_then(Value::as_object);
        extensions.is_some_and(|e| e.keys().any(|k| k.eq_ignore_ascii_case("DSN")))
    };
    session.get("accounts").and_then(|a| a.get(account)).and_then(|a| a.get("accountCapabilities")).is_some_and(of)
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
    /// The server passes on a request for delivery receipts (`DSN` among the account's
    /// `submissionExtensions`, RFC 8621 section 1.3.2).
    pub(super) receipts: bool,
    pub(super) quota: bool,
    pub(super) vacation: bool,
    pub(super) max_get: usize,
    pub(super) max_upload: Option<u64>,
    /// The hosts the credentials may go to: each request's redirects keep them only there.
    pub(super) trusted: OwnHosts,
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
    /// besides the session address's own host, which the user gave. The session GET follows
    /// redirects, the credentials going along only to a host of the account's own
    /// ([`Trust::owns`]), and where it ended must be one: elsewhere it was answered without the
    /// credentials, and that is `Untrusted` on another site and `Refused` on the same one (at a
    /// shared host a neighbour may be anyone's, GHSA-fqq8-f723-24r4), not a failed sign-in. Every
    /// URL the session names (`apiUrl`, `downloadUrl`, `uploadUrl`, `eventSourceUrl`) is the
    /// server's to give as a redirect is, and judged the same before anything is sent there. A
    /// push address on a neighbour is left unused.
    pub async fn connect(http: H, url: &str, user: &str, secret: &str, bearer: bool, trust: &Trust) -> Result<Client<H>> {
        let auth = Zeroizing::new(if bearer {
            format!("Bearer {secret}")
        } else {
            let pair = Zeroizing::new(format!("{user}:{secret}"));
            format!("Basic {}", Zeroizing::new(base64(pair.as_bytes())).as_str())
        });
        let session = session_url(url);
        // (An address that can't be read safely goes nowhere.)
        site_of(&Url::parse(&session)?)?;
        let trust = trust.clone().and_server(&session);
        let (sites, trusted) = (trust.sites(), trust.own_hosts(Service::Jmap));
        let resp = http
            .send(Request::get(&session, 1 << 20).header("Authorization", &auth).header("Accept", "application/json").trusting(trusted.clone()))
            .await?;
        // The session's relative URLs resolve against where it ended (RFC 8620 §2.2's redirect).
        let base = Url::parse(resp.url.as_deref().unwrap_or(&session))?;
        allowed(&base, &sites)?;
        let own = |u: String| on_own_host(u, &trusted);
        own(base.full())?;
        check(&resp)?;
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
            allowed(&u, &sites)?;
            own(u.full())
        };
        // Push is optional: a template that doesn't read, or that names a neighbour, leaves it
        // off, but one on a site the account doesn't trust is said, as the others are.
        let events = match v.get("eventSourceUrl").and_then(Value::as_str).map(|t| template_url(&base, t, &sites).and_then(own)) {
            Some(Ok(u)) => Some(u),
            Some(Err(e @ Error::Untrusted { .. })) => return Err(e),
            Some(Err(Error::Refused(why))) => {
                log::warn!("JMAP: push is left unused: {why}");
                None
            }
            Some(Err(_)) | None => None,
        };
        let max_get = caps.get(CORE).and_then(|c| c.get("maxObjectsInGet")).and_then(Value::as_u64).unwrap_or(500);
        let max_upload = caps.get(CORE).and_then(|c| c.get("maxSizeUpload")).and_then(Value::as_u64).filter(|n| *n > 0);
        Ok(Client {
            api: resolve("apiUrl")?,
            // Templates keep their braces: resolve only the part before them.
            download: own(template_url(&base, str_at(&v, "downloadUrl")?, &sites)?)?,
            upload: own(template_url(&base, str_at(&v, "uploadUrl")?, &sites)?)?,
            events,
            account: account.to_string(),
            submission: caps.get(SUBMISSION).is_some(),
            receipts: offers_receipts(&v, account),
            quota: caps.get(QUOTA).is_some(),
            vacation: caps.get(VACATION).is_some(),
            max_get: usize::try_from(max_get).unwrap_or(500).clamp(1, 1000),
            max_upload,
            auth: http.keep(auth),
            trusted,
            http,
        })
    }

    /// The largest file the server takes, a message's source among them (`maxSizeUpload`,
    /// RFC 8620 §2), when it says one.
    pub fn max_upload(&self) -> Option<u64> {
        self.max_upload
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
pub(super) fn template_url(base: &Url, t: &str, sites: &[String]) -> Result<String> {
    let cut = t.find('{').unwrap_or(t.len());
    let (head, rest) = t.split_at(cut);
    let u = base.join(head)?;
    if base.https && !u.https {
        return Err(Error::Tls("a JMAP address isn't https".into()));
    }
    allowed(&u, sites)?;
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

/// A URL the server gave (`url`, on a trusted site: where a redirect led, or one the session
/// names), kept if it is on a host of the account's own; `Refused` otherwise.
fn on_own_host(url: String, own: &OwnHosts) -> Result<String> {
    let host = url_host(&url).unwrap_or_default().to_ascii_lowercase();
    if own.allows(&host) {
        Ok(url)
    } else {
        Err(Error::Refused(format!(
            "the JMAP server named {host}, which isn't this account's server though on the same site (at a shared host, another customer's may be there): nothing was sent there; if it is your provider's, allow {} in the account's server settings",
            site(&host)
        )))
    }
}

/// `Untrusted` unless the URL is on one of the trusted sites.
fn allowed(u: &Url, sites: &[String]) -> Result<()> {
    let s = site_of(u)?;
    if sites.iter().any(|t| t.eq_ignore_ascii_case(&s)) { Ok(()) } else { Err(Error::Untrusted { site: s }) }
}
