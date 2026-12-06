// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A proxy in front of an HTTP server on this computer that passes each request on over any of
//! its kept connections to the server, as Envoy does by default (issue #342): the one freed last,
//! or a new one when all are at work. A client's connection is not kept to one of the server's,
//! so what the server holds per connection (an NTLM sign-in, begun or done) serves whichever
//! request comes next on it. Or, as Envoy can be set to, each client connection with its own;
//! and either closing a connection after an NTLM challenge, as one that closes them after so
//! many requests does; or passing an answer to another server than its challenge's, as one that
//! balances each request across Exchange's servers does (issue #372). It counts the NTLM answers
//! to challenges that go through it: what a domain controller counts toward locking an account
//! when they're refused.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How the proxy behaves; by default it passes everything at once.
#[derive(Clone, Default)]
pub(crate) struct Pooling {
    /// How long each answer is held at the server: a busy Exchange's time, so requests overlap.
    pub slow: Duration,
    /// The NTLM challenges (counted from 1, on any connection) after which the proxy closes its
    /// connection to the server, as one that closes them after so many requests does: the
    /// answer to it goes to the server on another.
    pub close_after_challenges: Range<usize>,
    /// The NTLM challenges (counted the same) after which the proxy closes the client's
    /// connection, saying so (`Connection: close`), as one that closes them after so many
    /// requests does: the answer comes on a new one.
    pub close_client_after_challenges: Range<usize>,
    /// Each client connection has connections to the server of its own (Envoy's
    /// `connection_pool_per_downstream_connection`): what it signed in serves it alone.
    pub per_client: bool,
    /// The NTLM answers to challenges (counted from 1, on any connection) the proxy passes to
    /// another of the servers than the one that gave their challenge, as one balancing each
    /// request across Exchange's servers does: on a connection of its own to the server, which
    /// never gave it a challenge. Not empty, every answer names the server that gave it, as
    /// Exchange's do (`X-FEServer`: `EX01`, the other `EX02`).
    pub split_answers: Range<usize>,
}

/// The proxy started: its port, and the NTLM answers to challenges that went through it so far.
pub(crate) struct Started {
    pub port: u16,
    pub answers: Arc<AtomicUsize>,
}

impl Started {
    /// The NTLM answers to challenges (credentials) that went through so far.
    pub(crate) fn answers(&self) -> usize {
        self.answers.load(Ordering::SeqCst)
    }

    /// The EWS address through it.
    pub(crate) fn url(&self) -> String {
        format!("http://127.0.0.1:{}/EWS/Exchange.asmx", self.port)
    }
}

/// A connection to the server, kept for the next request.
struct Upstream {
    to: TcpStream,
    from: BufReader<TcpStream>,
}

/// What the proxy counts, shared by its connections.
#[derive(Default)]
struct Counts {
    challenges: AtomicUsize,
    answers: Arc<AtomicUsize>,
}

impl Pooling {
    /// The proxy started in front of the server at `port` on this computer.
    pub(crate) fn to(self, port: u16) -> Started {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap().port();
        let idle: Arc<Mutex<Vec<Upstream>>> = Arc::default();
        let counts = Arc::new(Counts::default());
        let answers = counts.answers.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (idle, counts, how) = (idle.clone(), counts.clone(), self.clone());
                std::thread::spawn(move || how.serve(client, port, &idle, &counts));
            }
        });
        Started { port: at, answers }
    }

    /// A client's requests, each on the server connection freed last.
    fn serve(&self, client: TcpStream, port: u16, shared: &Mutex<Vec<Upstream>>, counts: &Counts) {
        let own: Mutex<Vec<Upstream>> = Mutex::default();
        let idle = if self.per_client { &own } else { shared };
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut client = client;
        while let Some((head, body, answer)) = read_request(&mut reader) {
            let a = if answer { counts.answers.fetch_add(1, Ordering::SeqCst) + 1 } else { 0 };
            let elsewhere = answer && self.split_answers.contains(&a);
            let taken = if elsewhere { None } else { idle.lock().unwrap().pop() };
            let mut up = match taken {
                Some(up) => up,
                None => {
                    let Ok(s) = TcpStream::connect(("127.0.0.1", port)) else { return };
                    let Ok(from) = s.try_clone() else { return };
                    Upstream { from: BufReader::new(from), to: s }
                }
            };
            if up.to.write_all(head.as_bytes()).and_then(|()| up.to.write_all(&body)).is_err() {
                return;
            }
            std::thread::sleep(self.slow);
            let Some((mut answer, challenge)) = read_answer(&mut up.from) else { return };
            let n = if challenge { counts.challenges.fetch_add(1, Ordering::SeqCst) + 1 } else { 0 };
            // Free again as soon as the server has answered, before the client has the answer; the
            // other server's connection isn't kept.
            if !elsewhere && (!challenge || !self.close_after_challenges.contains(&n)) {
                idle.lock().unwrap().push(up);
            }
            if !self.split_answers.is_empty() {
                let named = format!("X-FEServer: {}\r\n", if elsewhere { "EX02" } else { "EX01" });
                if let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
                    answer.splice(at + 2..at + 2, named.bytes());
                }
            }
            let ending = challenge && self.close_client_after_challenges.contains(&n);
            if ending {
                // `Connection: close` among the answer's headers (before the blank line).
                if let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
                    answer.splice(at + 2..at + 2, b"Connection: close\r\n".iter().copied());
                }
            }
            if client.write_all(&answer).is_err() || ending {
                return;
            }
        }
    }
}

/// One request off a client connection: its head as it goes on, its body, and whether it
/// carries an NTLM answer to a challenge (message type 3).
fn read_request(from: &mut BufReader<TcpStream>) -> Option<(String, Vec<u8>, bool)> {
    let mut head = String::new();
    let (mut length, mut answer) = (0usize, false);
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        head.push_str(&line);
        if line == "\r\n" {
            break;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("content-length") {
            length = v.parse().ok()?;
        }
        if k.eq_ignore_ascii_case("authorization") {
            let token = v.split_once(' ').map_or("", |(_, t)| t.trim());
            answer |= crate::ews::unb64(token).is_some_and(|m| m.get(8) == Some(&3));
        }
    }
    let mut body = vec![0u8; length];
    from.read_exact(&mut body).ok()?;
    Some((head, body, answer))
}

/// One answer off a server connection, whole (its length is in `Content-Length`, or it comes in
/// chunks: the notifications', passed on once it ends, as a proxy that holds answers till their
/// end does), and whether it carries an NTLM challenge.
fn read_answer(from: &mut BufReader<TcpStream>) -> Option<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let (mut length, mut challenge, mut chunked) = (0usize, false, false);
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        out.extend_from_slice(line.as_bytes());
        if line == "\r\n" {
            break;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("content-length") {
            length = v.parse().ok()?;
        }
        challenge |= k.eq_ignore_ascii_case("www-authenticate") && v.len() > 5 && v.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("ntlm "));
        chunked |= k.eq_ignore_ascii_case("transfer-encoding") && v.eq_ignore_ascii_case("chunked");
    }
    let mut body = vec![0u8; length];
    from.read_exact(&mut body).ok()?;
    out.extend_from_slice(&body);
    while chunked {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        out.extend_from_slice(line.as_bytes());
        let size = usize::from_str_radix(line.trim(), 16).ok()?;
        // The chunk and its CRLF; the last, empty, ends with the trailer's blank line.
        let mut chunk = vec![0u8; size + 2];
        from.read_exact(&mut chunk).ok()?;
        out.extend_from_slice(&chunk);
        chunked = size > 0;
    }
    Some((out, challenge))
}
