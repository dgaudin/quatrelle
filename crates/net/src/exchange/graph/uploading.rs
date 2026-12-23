// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a file of 3 MB or more put in a message by an upload session, range by range.
//!
//! The session's address carries its own authorisation. It is taken only over https on
//! Microsoft's mail hosts, never given the token, nor followed elsewhere, kept sealed between two
//! ranges, and never written out: an error or the log says the end of its host at most.
//!
//! Cut in the middle, the upload goes on from where the server says it is. When it doesn't say,
//! or forgot the session, the file is looked for in the message (its last answer may be what was
//! lost), and starts again in a new session when it isn't there.

use std::time::{Duration, Instant};

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_ELSEWHERE, TRANSFER_GRAPH_TOO_BIG};
use quatrelle_shield::Sealed;

use super::transfer::{File, pause};
use super::*;
use crate::http::Url;
use crate::stream::{self, Reach, Stream};
use crate::teams::graph::{host_tail, next_expected_of, transfer_public_only, upload_url_of};

/// What the address's host ends with, after a label of its own: Exchange Online's, in each of
/// Microsoft's clouds.
const HOSTS: [&str; 5] = [".office.com", ".office365.com", ".outlook.com", ".office365.us", ".partner.outlook.cn"];
/// One range: a multiple of 320 KiB, under the 4 MB Graph takes.
const RANGE: usize = 12 * 320 * 1024;
/// How long one range has, its connection and its answer included.
const RANGE_WITHIN: Duration = Duration::from_secs(600);
/// How many times one session goes on after a cut, and one file starts again.
const RESUMES: u32 = 5;
const SESSIONS: u32 = 3;
/// The largest file that may be refused a session as too small: what is 3 MB there isn't said.
const SMALL: usize = 3 << 20;
/// The most of an answer read.
const ANSWER_MAX: usize = 64 << 10;

/// The address of an upload session answered to a client of `base`: https on the usual port, on
/// one of [`HOSTS`]; or this computer when `base` is there too (the tests' servers).
#[doc(hidden)]
pub fn upload_address(base: &str, answer: &Value) -> Option<Url> {
    let said = upload_url_of(answer).filter(|u| !u.contains(|c: char| c.is_whitespace() || c.is_control()))?;
    let url = Url::parse(said).ok()?;
    let named = url.host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
    let own = |suffix: &str| url.host.strip_suffix(suffix).is_some_and(|own| !own.is_empty() && !own.split('.').any(str::is_empty));
    let theirs = url.https && url.port == 443 && named && HOSTS.iter().any(|s| own(s));
    let here = !url.https && !transfer_public_only(base) && matches!(url.host.as_str(), "127.0.0.1" | "localhost");
    (theirs || here).then_some(url)
}

/// Why a session goes no further.
enum Stop {
    /// It isn't known any more, or doesn't say where it is. `whole`: the end of the file went out,
    /// so it may be in; else it isn't, and starts again.
    Forgotten {
        why: NetError,
        whole: bool,
    },
    Failed(NetError),
}

/// What a request to the session's address came to.
enum Answer {
    /// The next byte it waits for.
    Next(u64),
    Done,
    /// Nothing sure: asked where it is, after the server's hint when it gave one.
    Unsure(NetError, Option<String>),
}

struct Session {
    url: Sealed,
    /// What is said of its host.
    tail: String,
    public_only: bool,
}

impl Session {
    /// One request, without the token, no redirect followed. Its error says nothing of the address.
    fn ask(&self, method: &str, range: Option<(u64, u64)>, body: &[u8]) -> Result<Response> {
        let lost = |what: &str| NetError::Closed(format!("{}: {what}", self.tail));
        let url = self.url.open_str(Url::parse).and_then(Result::ok).ok_or_else(|| lost("the upload's address couldn't be read"))?;
        let mut r = Request::get(&format!("{}{}", url.origin(), url.path), ANSWER_MAX);
        r.method = method.into();
        if let Some((from, total)) = range {
            let last = from.saturating_add(body.len() as u64).saturating_sub(1);
            r = r.header("Content-Type", "application/octet-stream").header("Content-Range", &format!("bytes {from}-{last}/{total}"));
            r.body = body.to_vec().into();
        }
        let until = Instant::now().checked_add(RANGE_WITHIN).ok_or_else(|| lost("no time for the upload"))?;
        let reach = if self.public_only { Reach::Internet } else { Reach::Anywhere };
        let sock = stream::tcp_reaching(&url.host, url.port, reach, Some(until)).map_err(|_| lost("no connection"))?;
        let mut s =
            if url.https { stream::tls_within(sock, &url.host, until).map_err(|_| lost("no secure connection"))? } else { Stream::Plain(sock) };
        http::exchange(&mut s, &r, &url).map_err(|_| lost("the connection was cut"))
    }

    /// What `resp` says of the upload, `sent` bytes of `total` gone out so far.
    fn read(&self, resp: &Response, sent: u64, total: u64) -> std::result::Result<Answer, Stop> {
        let status = format!("{}: HTTP {}", self.tail, resp.status);
        let next = || serde_json::from_slice::<Value>(&resp.body).ok().and_then(|v| next_expected_of(&v, sent));
        match resp.status {
            201 if sent == total => Ok(Answer::Done),
            200 | 202 => match next() {
                Some(n) if n < total => Ok(Answer::Next(n)),
                _ => Err(Stop::Forgotten { why: NetError::Closed(status), whole: sent == total }),
            },
            429 | 503 => Ok(Answer::Unsure(NetError::Later(status), resp.header("Retry-After").map(str::to_string))),
            507 => Err(Stop::Failed(NetError::No(format!("{status} (ErrorQuotaExceeded)")))),
            413 => Err(Stop::Failed(NetError::Refused(TRANSFER_GRAPH_TOO_BIG.into()))),
            // Not where the server is.
            409 | 416 | 500..=599 => Ok(Answer::Unsure(NetError::Closed(status), None)),
            401 | 403 | 404 | 405 | 410 => Err(Stop::Forgotten { why: NetError::Closed(status), whole: sent == total }),
            _ => Err(Stop::Failed(NetError::No(status))),
        }
    }

    /// The whole file sent, from where the server is after each cut.
    fn send(&self, bytes: &[u8]) -> std::result::Result<(), Stop> {
        let total = bytes.len() as u64;
        // `asking`: the next request asks where the server is, instead of going on.
        let (mut at, mut sent, mut resumes, mut asking) = (0u64, 0u64, 0u32, false);
        loop {
            let answer = if asking {
                self.ask("GET", None, &[])
            } else {
                let from = usize::try_from(at).unwrap_or(usize::MAX);
                let range = bytes.get(from..from.saturating_add(RANGE).min(bytes.len())).unwrap_or_default();
                sent = sent.max(at.saturating_add(range.len() as u64));
                self.ask("PUT", Some((at, total)), range)
            };
            let answer = match answer {
                Ok(resp) => self.read(&resp, sent, total)?,
                Err(e) => Answer::Unsure(e, None),
            };
            let (why, hint) = match answer {
                Answer::Done => return Ok(()),
                // Where it is, once asked; or on from there.
                Answer::Next(n) if asking || n > at => {
                    (at, asking) = (n, false);
                    continue;
                }
                Answer::Next(_) => (NetError::Closed(format!("{}: the upload doesn't go on", self.tail)), None),
                Answer::Unsure(why, hint) => (why, hint),
            };
            resumes = resumes.saturating_add(1);
            if resumes > RESUMES {
                return Err(Stop::Failed(why));
            }
            pause(hint.as_deref(), resumes);
            asking = true;
        }
    }

    /// The server told it's over: what it has of the file goes. It ends by itself otherwise.
    fn cancel(&self) {
        if let Err(e) = self.ask("DELETE", None, &[]) {
            log::debug!("graph: an upload session wasn't ended: {e}");
        }
    }
}

impl Client {
    /// The file `f` put in the message `item`, which has `there` files already, by an upload
    /// session.
    pub(super) fn upload(&self, item: &str, f: &File, there: usize) -> Result<()> {
        let mut last = NetError::Closed("the upload didn't begin".into());
        for _ in 0..SESSIONS {
            let Some(session) = self.open_upload(item, f)? else { return self.put_file(item, f, there) };
            match session.send(&f.bytes) {
                Ok(()) => return Ok(()),
                Err(Stop::Failed(e)) => {
                    session.cancel();
                    return Err(e);
                }
                Err(Stop::Forgotten { why: e, whole }) => {
                    if whole {
                        return self.came_in(item, there)?.ok_or(e);
                    }
                    session.cancel();
                    log::info!("graph: an upload starts again ({e})");
                    last = e;
                }
            }
        }
        Err(last)
    }

    /// A session for the file `f`; `None` when it's too small for one, the server says.
    fn open_upload(&self, item: &str, f: &File) -> Result<Option<Session>> {
        let mut about = json!({"attachmentType": "file", "name": f.name, "size": f.bytes.len(), "contentType": f.mime, "isInline": f.inline});
        if let Some(id) = &f.content_id {
            about["contentId"] = json!(id);
        }
        let answer = match self.post(&format!("{item}/attachments/createUploadSession"), &json!({"AttachmentItem": about})) {
            Err(NetError::No(why)) if why.starts_with("HTTP 400") && f.bytes.len() <= SMALL => return Ok(None),
            r => r?,
        };
        let url = upload_address(&self.base, &answer).ok_or_else(|| NetError::Refused(TRANSFER_GRAPH_ELSEWHERE.into()))?;
        let whole = quatrelle_shield::Zeroizing::new(format!("{}{}", url.origin(), url.path));
        Ok(Some(Session { url: Sealed::new(whole.as_bytes()), tail: host_tail(&url.host), public_only: transfer_public_only(&self.base) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uploads_address_is_microsofts_over_https() {
        let taken = |base: &str, url: &str| upload_address(base, &json!({ "uploadUrl": url })).is_some();
        for url in [
            "https://outlook.office.com/api/gv1.0/users('x')/messages('y')/AttachmentSessions('z')?authtoken=abc",
            "https://OUTLOOK.office365.com/x",
            "https://attachments.outlook.com/x",
            "https://outlook.office365.us/x",
            "https://outlook.office.com:443/x",
        ] {
            assert!(taken(DEFAULT_URL, url), "{url}");
        }
        for url in [
            "http://outlook.office.com/x",
            "https://outlook.office.com:444/x",
            "https://office.com/x",
            "https://.office.com/x",
            "https://a..office.com/x",
            "https://outlook.office.com.example.org/x",
            "https://notoffice.com/x",
            "https://me@outlook.office.com/x",
            "https://example.org\\.office.com/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "http://127.0.0.1/x",
            "https://outlook.office.com/a b",
            "outlook.office.com/x",
            "",
        ] {
            assert!(!taken(DEFAULT_URL, url), "{url}");
        }
        assert!(taken("http://127.0.0.1:9/v1.0", "http://127.0.0.1:10/x"), "the tests' servers");
        assert!(!taken("http://127.0.0.1:9/v1.0", "http://example.org/x"));
        assert!(upload_address(DEFAULT_URL, &json!({"uploadUrl": 3})).is_none() && upload_address(DEFAULT_URL, &Value::Null).is_none());
    }
}
