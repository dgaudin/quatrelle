// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a file of 3 MB or more put in a message by an upload session, range by range.
//!
//! The session's address carries its own authorisation. It is taken only over https on
//! Microsoft's mail hosts, never given the token, nor followed elsewhere, kept sealed between two
//! ranges, and never written out: an error or the log says the end of its host at most.
//!
//! Cut in the middle, or asked to wait, the upload goes on from where the server says it is, at
//! once or at another step ([`super::beside`]). When it doesn't say,
//! or forgot the session, the file is looked for in the message (its last answer may be what was
//! lost), and starts again in a new session when it isn't there.

use std::time::{Duration, Instant};

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_ELSEWHERE, TRANSFER_GRAPH_TOO_BIG};
use quatrelle_shield::Sealed;

use super::beside::{Going, Halted};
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
/// How far an upload goes at least for the failures before to be forgotten.
const UNIT: u64 = 320 * 1024;
/// How many times one session goes on after a cut with nothing taken in between, and one file
/// starts again.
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
    /// Not now: it goes on where it is.
    Halted(Halted),
}

/// What a request to the session's address came to.
enum Answer {
    /// The next byte it waits for.
    Next(u64),
    Done,
    /// Nothing sure: asked where it is.
    Unsure(NetError),
    /// To be asked again after a while, the server's when it says how long.
    Busy(Option<String>),
}

/// A file on its way in a session: kept from one step to the next.
pub(super) struct Upload {
    session: Session,
    /// The next byte the server waits for, as far as it said; and how many went out.
    at: u64,
    sent: u64,
    /// How far it was when the failures were last forgotten.
    best: u64,
    /// The next request asks where the server is, instead of going on.
    asking: bool,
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
            429 | 503 => Ok(Answer::Busy(resp.header("Retry-After").map(str::to_string))),
            507 => Err(Stop::Failed(NetError::No(format!("{status} (ErrorQuotaExceeded)")))),
            413 => Err(Stop::Failed(NetError::Refused(TRANSFER_GRAPH_TOO_BIG.into()))),
            // Not where the server is.
            409 | 416 | 500..=599 => Ok(Answer::Unsure(NetError::Closed(status))),
            401 | 403 | 404 | 405 | 410 => Err(Stop::Forgotten { why: NetError::Closed(status), whole: sent == total }),
            _ => Err(Stop::Failed(NetError::No(status))),
        }
    }
}

impl Upload {
    /// The rest of the file sent, from where the server is after each cut, until the step is over.
    fn send(&mut self, bytes: &[u8], going: &mut Going) -> std::result::Result<(), Stop> {
        let total = bytes.len() as u64;
        let mut resumes = 0u32;
        loop {
            if going.over() {
                return Err(Stop::Halted(Halted::StepOver));
            }
            let answer = if self.asking {
                self.session.ask("GET", None, &[])
            } else {
                let from = usize::try_from(self.at).unwrap_or(usize::MAX);
                let range = bytes.get(from..from.saturating_add(RANGE).min(bytes.len())).unwrap_or_default();
                self.sent = self.sent.max(self.at.saturating_add(range.len() as u64));
                self.session.ask("PUT", Some((self.at, total)), range)
            };
            let answer = match answer {
                Ok(resp) => self.session.read(&resp, self.sent, total)?,
                Err(e) => Answer::Unsure(e),
            };
            let why = match answer {
                Answer::Done => return Ok(()),
                // Where it is, once asked; or on from there. A step too small counts as none: a
                // server could make as many of them as the file has bytes.
                Answer::Next(n) if self.asking || n > self.at => {
                    let went = n >= self.best.saturating_add(UNIT);
                    let crawls = !self.asking && !went;
                    (self.at, self.asking) = (n, false);
                    if went {
                        (self.best, resumes) = (n, 0);
                        going.went();
                    }
                    if !crawls {
                        continue;
                    }
                    NetError::Closed(format!("{}: the upload hardly goes on", self.session.tail))
                }
                Answer::Next(_) => NetError::Closed(format!("{}: the upload doesn't go on", self.session.tail)),
                Answer::Unsure(why) => why,
                Answer::Busy(hint) => {
                    self.asking = true;
                    return Err(Stop::Halted(Halted::Busy(hint)));
                }
            };
            self.asking = true;
            resumes = resumes.saturating_add(1);
            if resumes > RESUMES {
                return Err(Stop::Halted(Halted::Cut(why)));
            }
            pause(None, resumes);
        }
    }

    /// The server told it's over: what it has of the file goes. It ends by itself otherwise.
    pub(super) fn cancel(&self) {
        if let Err(e) = self.session.ask("DELETE", None, &[]) {
            log::debug!("graph: an upload session wasn't ended: {e}");
        }
    }
}

impl Client {
    /// The file `f` put in the message `item`, which has `there` files already, by an upload
    /// session: `on` is where it stands, and how many sessions it was given.
    pub(super) fn upload(
        &self,
        item: &str,
        f: &File,
        there: usize,
        on: (&mut Option<Upload>, &mut u32),
        going: &mut Going,
    ) -> std::result::Result<(), Halted> {
        let (upload, sessions) = on;
        let mut last = NetError::Closed("the upload didn't begin".into());
        loop {
            let up = match upload {
                Some(up) => up,
                None if *sessions >= SESSIONS => return Err(Halted::Failed(last)),
                None => {
                    let Some(session) = self.open_upload(item, f)? else { return self.put_file(item, f, there) };
                    *sessions = sessions.saturating_add(1);
                    upload.insert(Upload { session, at: 0, sent: 0, best: 0, asking: false })
                }
            };
            match up.send(&f.bytes, going) {
                Ok(()) => return Ok(()),
                Err(Stop::Halted(h)) => return Err(h),
                Err(Stop::Failed(e)) => return Err(Halted::Failed(e)),
                Err(Stop::Forgotten { why, whole: true }) => return self.must_be_in(item, there, why.to_string()),
                Err(Stop::Forgotten { why, .. }) => {
                    up.cancel();
                    *upload = None;
                    log::info!("graph: an upload starts again ({why})");
                    last = why;
                }
            }
        }
    }

    /// A session for the file `f`; `None` when it's too small for one, the server says.
    fn open_upload(&self, item: &str, f: &File) -> std::result::Result<Option<Session>, Halted> {
        let mut about = json!({"attachmentType": "file", "name": f.name, "size": f.bytes.len(), "contentType": f.mime, "isInline": f.inline});
        if let Some(id) = &f.content_id {
            about["contentId"] = json!(id);
        }
        let asked = serde_json::to_vec(&json!({"AttachmentItem": about})).map_err(|e| NetError::Protocol(e.to_string()))?;
        let answer = match self.ask_once("POST", &format!("{item}/attachments/createUploadSession"), asked, true) {
            Err(Halted::Failed(NetError::No(why))) if why.starts_with("HTTP 400") && f.bytes.len() <= SMALL => return Ok(None),
            // A session made and not told of ends by itself.
            Err(Halted::Failed(NetError::Unconfirmed(why))) => return Err(Halted::Cut(NetError::Closed(why))),
            Err(Halted::Failed(e)) => return Err(Halted::cut(e)),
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
