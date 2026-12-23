// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An answer longer than what is read of it, of which the beginning is still worth showing: a poll
//! with the name of everyone who voted, the people of a conversation of thousands. It is read up to
//! its cap and no further ([`Nextcloud::send_cut`]), then closed where its last whole part ends
//! ([`mended`]), and whoever reads it is told that it was cut.
//!
//! What is hostile here: the answer. Never more than the cap is held, whatever length it says; the
//! mending is one pass over it, and what it gives is read as any JSON of the server's is.

use std::cell::Cell;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use super::*;
use crate::stream::{self, Stream};

impl Nextcloud {
    /// `req` sent within `within`, as [`send_in`](Self::send_in) does, its answer cut at `req.max`
    /// bytes in place of refused when it is longer; whether it was. A signed request like the
    /// others: nothing is followed.
    pub(super) fn send_cut(&self, req: Request, what: &str, within: Duration) -> Result<(Response, bool), NextcloudError> {
        self.send_begun(req, what, within, false)
    }

    /// [`send_cut`](Self::send_cut), for whoever must act on what the head of the answer says: one
    /// whose body breaks off is given with what came of it, said to be cut.
    pub(super) fn send_headed(&self, req: Request, what: &str, within: Duration) -> Result<(Response, bool), NextcloudError> {
        self.send_begun(req, what, within, true)
    }

    fn send_begun(&self, req: Request, what: &str, within: Duration, broken: bool) -> Result<(Response, bool), NextcloudError> {
        let max = req.max;
        // The writer counts: past the cap, it ends the exchange.
        let req = Request { max: usize::MAX, ..req };
        let asked = self.clock.as_ref().map(|c| (c, c.local()));
        let (mut head, mut body, over) = (Head(None), Vec::new(), Cell::new(false));
        let sent = exchange_within(&req, within, |answer| {
            head.0 = Some(answer.clone());
            #[cfg(test)]
            tests::HEADS.with(|h| h.borrow_mut().extend(head.0.iter().flat_map(|r| &r.headers).map(|(_, v)| (v.as_ptr() as usize, v.len()))));
            // No body comes with these.
            Ok((!matches!(answer.status, 204 | 304)).then_some(Beginning { body: &mut body, max, over: &over }))
        });
        let cut = sent.is_err() && (broken || over.get());
        let sent = match head.0.take_if(|_| cut) {
            Some(head) => {
                over.set(true);
                Ok(head)
            }
            None => sent,
        };
        if let (Some((clock, at)), Some(date)) = (asked, sent.as_ref().ok().and_then(Response::date)) {
            clock.heard(at, date);
        }
        let r = self.answered(&req, what, sent)?;
        Ok((Response { body, ..r }, over.get()))
    }
}

/// The head of an answer, kept in case what follows breaks off: not given, its values are wiped (it may
/// set the cookie of a session).
struct Head(Option<Response>);

impl Drop for Head {
    fn drop(&mut self) {
        self.0.iter_mut().flat_map(|r| &mut r.headers).for_each(|(_, v)| v.zeroize());
    }
}

/// `req` on a connection of its own, its answer's body where `open` says, all of it by `within`.
fn exchange_within<W: Write>(
    req: &Request,
    within: Duration,
    open: impl FnOnce(&Response) -> Result<Option<W>, NetError>,
) -> Result<Response, NetError> {
    let url = Url::parse(&req.url)?;
    let until = Instant::now().checked_add(within).ok_or_else(|| NetError::Protocol("no time for the request".into()))?;
    let sock = stream::tcp_within(&url.host, url.port, until)?;
    let mut s = if url.https { stream::tls_within(sock, &url.host, until)? } else { Stream::PlainWithin(stream::Timed::new(sock, until)) };
    http::exchange_into(&mut s, req, &url, open)
}

/// The first `max` bytes of a body; one more ends the exchange.
struct Beginning<'a> {
    body: &'a mut Vec<u8>,
    max: usize,
    over: &'a Cell<bool>,
}

impl Write for Beginning<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let taken = buf.get(..self.max.saturating_sub(self.body.len())).unwrap_or(buf);
        if taken.is_empty() && !buf.is_empty() {
            self.over.set(true);
            return Err(io::Error::other("an answer past what is read of it"));
        }
        self.body.extend_from_slice(taken);
        Ok(taken.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The JSON that `beginning` begins, closed after its last whole part: of what is inside more than
/// `depth` lists and objects, nothing is kept by half (someone's name without their number). None
/// when nothing of it is whole.
pub(super) fn mended(beginning: &[u8], depth: usize) -> Option<Vec<u8>> {
    // What closes each list and object open, and, after the last whole part, how much is kept and
    // how many are open there: those stay the first of `open`, as a close is a whole part too.
    let mut open: Vec<u8> = Vec::new();
    let mut whole = None;
    let (mut quoted, mut escaped) = (false, false);
    for (i, b) in beginning.iter().enumerate() {
        if quoted {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'{' => open.push(b'}'),
            b'[' => open.push(b']'),
            b'}' | b']' => {
                open.pop()?;
                if open.len() <= depth {
                    whole = Some((i.saturating_add(1), open.len()));
                }
            }
            b',' if open.len() <= depth => whole = Some((i, open.len())),
            _ => {}
        }
    }
    let (kept, left) = whole?;
    let mut json = beginning.get(..kept)?.to_vec();
    json.extend(open.get(..left)?.iter().rev());
    Some(json)
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpListener;

    use serde_json::json;

    use super::*;

    thread_local! {
        /// Where the values of the heads kept in case an answer breaks off are: their address, their length.
        pub(super) static HEADS: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The head kept in case the answer breaks off is wiped once it is of no use: a cookie of the
    /// server's in it is worth a sign-in for as long as the server keeps it.
    #[test]
    #[cfg(target_os = "linux")]
    fn the_head_kept_beside_an_answer_is_wiped() {
        use std::os::unix::fs::FileExt;
        let cookie = format!("sid={}", "s3cr3t-".repeat(40));
        let n = answering(&format!("Set-Cookie: {cookie}\r\nContent-Length: 2\r\n"), b"{}".to_vec());
        let (r, cut) = n.send_headed(n.ocs_json("GET", "x", None).unwrap(), "test", Duration::from_secs(60)).unwrap();
        assert_eq!((r.header("Set-Cookie"), cut), (Some(cookie.as_str()), false), "the answer has its own");
        let kept = HEADS.with(|h| h.take());
        let (at, len) = *kept.iter().find(|(_, len)| *len == cookie.len()).expect("the copy");
        let mut there = vec![0u8; len];
        std::fs::File::open("/proc/self/mem").unwrap().read_at(&mut there, at as u64).unwrap();
        assert!(!String::from_utf8_lossy(&there).contains("s3cr3t"), "the copy's memory still has it");
    }

    /// A server that answers once with `head`, then `body`: a client signed in to it.
    fn answering(head: &str, body: Vec<u8>) -> Nextcloud {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let head = format!("HTTP/1.1 200 OK\r\n{head}\r\n");
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let _ = s.read(&mut [0u8; 4096]);
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        Nextcloud::on(&base).with_app_password("ana", Secret::from("app-pass"))
    }

    fn read(head: &str, body: &[u8]) -> Result<(Vec<u8>, bool), NextcloudError> {
        let n = answering(head, body.to_vec());
        let mut req = n.ocs_json("GET", "x", None).unwrap();
        req.max = 8;
        n.send_cut(req, "test", Duration::from_secs(5)).map(|(r, cut)| (r.body, cut))
    }

    /// What the head said is there when the body breaks off, for who asks for it.
    #[test]
    fn an_answer_that_breaks_off_gives_its_head_to_who_asks_for_it() {
        let head = "Set-Cookie: sid=1\r\nContent-Length: 8\r\n";
        assert!(matches!(read(head, b"1234"), Err(NextcloudError::Network(_))));
        let n = answering(head, b"1234".to_vec());
        let mut req = n.ocs_json("GET", "x", None).unwrap();
        req.max = 8;
        let (r, cut) = n.send_headed(req, "test", Duration::from_secs(60)).unwrap();
        assert_eq!((r.status, r.header("Set-Cookie"), cut), (200, Some("sid=1"), true));
        assert!(answering("", Vec::new()).send_headed(Request::get("http://127.0.0.1:1/", 8), "test", Duration::from_secs(60)).is_err());
    }

    /// Whatever its length is said by, an answer is whole up to the cap, then cut there; one that
    /// ends before its length is the network's.
    #[test]
    fn an_answer_is_read_up_to_its_cap() {
        for (whole, body) in [(true, &b"12345678"[..]), (false, b"123456789"), (false, &[b'x'; 100_000])] {
            let chunked = [format!("{:x}\r\n", body.len()).as_bytes(), body, b"\r\n0\r\n\r\n"].concat();
            for (head, sent) in [
                (format!("Content-Length: {}\r\n", body.len()), body),
                ("Transfer-Encoding: chunked\r\n".to_string(), chunked.as_slice()),
                (String::new(), body),
            ] {
                let (got, cut) = read(&head, sent).unwrap();
                assert_eq!((got.as_slice(), cut), (&body[..8], !whole), "{head}");
            }
        }
        // A length no answer has isn't waited for.
        assert_eq!(read("Content-Length: 18446744073709551615\r\n", b"123456789").unwrap(), (b"12345678".to_vec(), true));
        assert!(matches!(read("Content-Length: 8\r\n", b"1234"), Err(NextcloudError::Network(_))));
    }

    #[test]
    fn a_beginning_is_closed_after_its_last_whole_part() {
        let list = r#"{"ocs":{"meta":{},"data":[{"id":1,"n":"a"},{"id":2,"n":"b,]}\"\\"},{"id":3,"n":"c"}]}}"#;
        let ids = |cut: usize| {
            let v: Value = serde_json::from_slice(&mended(&list.as_bytes()[..cut], 3)?).unwrap();
            v.pointer("/ocs/data")?.as_array().map(|a| a.iter().map(|p| (p["id"].as_i64().unwrap(), p["n"].is_string())).collect::<Vec<_>>())
        };
        let end = |what: &str| list.find(what).unwrap() + what.len();
        assert_eq!(ids(end(r#""data":[{"id":1"#)), None, "not one is whole");
        assert_eq!(ids(end(r#""n":"a"}"#)), Some(vec![(1, true)]));
        assert_eq!(ids(end(r#"{"id":2,"#)), Some(vec![(1, true)]), "the second isn't");
        assert_eq!(ids(end(r#""b,]}\"\\"}"#)), Some(vec![(1, true), (2, true)]), "marks in a text close nothing");
        assert_eq!(ids(list.len()).map(|l| l.len()), Some(3));
    }

    /// Cut anywhere, what is mended is JSON, and only things of the whole.
    #[test]
    fn whatever_the_cut_what_is_mended_is_json() {
        let whole =
            json!({"ocs": {"meta": {"s": "é\u{1F600}\\\""}, "data": {"id": 7, "l": ["a", [1, 2.5e3], {"x": null}], "o": {"option-0": 12}, "e": []}}});
        let text = whole.to_string();
        for cut in 0..=text.len() {
            for depth in 0..6 {
                let Some(json) = mended(&text.as_bytes()[..cut], depth) else { continue };
                let v: Value = serde_json::from_slice(&json).unwrap_or_else(|e| panic!("{e} at {cut}, {depth}: {}", String::from_utf8_lossy(&json)));
                assert!(v.pointer("/ocs/data/id").is_none_or(|id| *id == 7), "{v}");
            }
        }
        for odd in [&b""[..], b"]", b"}{", b"\"", b"{", b"[[[[", b",", b"a,b", b"\xff\x00,", b"\\"] {
            let _ = mended(odd, 3);
        }
        assert_eq!(mended(&vec![b'['; 1 << 20], 3), None);
    }
}
