// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation's mail server as it's asked with no credential: a `401` with the challenges a
//! test gives it, and the discovery document of the authority they announce (grommunio's and AD
//! FS's `…/adfs`). It serves under any name a test sends to this computer
//! ([`crate::stream::test_loopback`]) and keeps every request whole, so a test can prove what
//! none of them carries.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How the discovery document is answered.
#[derive(Clone)]
pub(crate) enum Doc {
    /// This text, as JSON.
    Says(String),
    /// This status, without a document.
    Status(u16),
    /// A redirect to this address.
    To(String),
    /// A byte at a time, without end.
    Trickles,
}

/// What the server answers.
#[derive(Clone)]
pub(crate) struct Announced {
    /// The status of everything but the document: 401, unless a test says otherwise.
    pub status: u16,
    /// Its `WWW-Authenticate` headers, one each.
    pub challenges: Vec<String>,
    /// Where it redirects instead, when it does.
    pub moved: Option<String>,
    pub doc: Doc,
    /// The status of EWS, when it isn't that of the rest.
    pub ews: Option<u16>,
    /// A path that isn't there is answered as Autodiscover is, not with a `404`.
    pub everywhere: bool,
}

impl Announced {
    pub(crate) fn new(challenges: Vec<String>, doc: Doc) -> Announced {
        Announced { status: 401, challenges, moved: None, doc, ews: None, everywhere: false }
    }
}

/// The challenge that announces `authorize`, as grommunio and Exchange write it: its client ID is
/// the server's, never Quatrelle's.
pub(crate) fn bearer(authorize: &str) -> String {
    format!("Bearer client_id=\"{SERVERS_CLIENT_ID}\", authorization_uri=\"{authorize}\", issuer_kind=\"ADFS\"")
}

/// The client ID of the challenges: Exchange's own, in every organisation.
pub(crate) const SERVERS_CLIENT_ID: &str = "00000002-0000-0ff1-ce00-000000000000";

pub(crate) const BASIC: &str = "Basic realm=\"mail\"";

/// A discovery document of a relay made for Outlook: the real issuer, and endpoints on the mail
/// server that are no use to anyone else.
pub(crate) fn document(issuer: &str) -> Doc {
    Doc::Says(
        serde_json::json!({
            "issuer": issuer,
            "authorization_endpoint": "https://mail.example.org/adfs/oauth2/authorize",
            "token_endpoint": "https://mail.example.org/adfs/oauth2/token",
        })
        .to_string(),
    )
}

/// The server, until the test process ends.
pub(crate) struct Front {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Front {
    /// A server answering what `says` gives for its port.
    pub(crate) fn start(says: impl FnOnce(u16) -> Announced) -> Front {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (says, seen) = (says(port), Arc::new(Mutex::new(Vec::new())));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(s) = conn else { continue };
                let (says, kept) = (says.clone(), kept.clone());
                std::thread::spawn(move || answer(s, &says, &kept));
            }
        });
        Front { port, seen }
    }

    /// Its Autodiscover address under the name `host`.
    pub(crate) fn autodiscover(&self, host: &str) -> String {
        format!("http://{host}:{}/autodiscover/autodiscover.xml", self.port)
    }

    /// Its EWS address under the name `host`.
    pub(crate) fn ews(&self, host: &str) -> String {
        format!("http://{host}:{}/EWS/Exchange.asmx", self.port)
    }

    /// The requests received, each whole: its line, its headers and its body.
    pub(crate) fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// The hosts asked for, each once, without the port.
    pub(crate) fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = self
            .seen()
            .iter()
            .filter_map(|r| r.lines().find_map(|l| l.strip_prefix("Host: ")).map(|h| h.split(':').next().unwrap_or(h).to_string()))
            .collect();
        hosts.sort();
        hosts.dedup();
        hosts
    }

    /// The discovery documents asked for, by their path.
    pub(crate) fn documents(&self) -> Vec<String> {
        self.seen().iter().filter_map(|r| r.split(' ').nth(1).filter(|p| p.contains("/.well-known/")).map(str::to_string)).collect()
    }
}

fn answer(mut s: TcpStream, says: &Announced, kept: &Mutex<Vec<String>>) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        raw.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&raw);
        let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
        let whole = text.find("\r\n\r\n").is_some_and(|at| raw.len() >= at + 4 + length.unwrap_or(0));
        if whole || n == 0 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let document = text.split(' ').nth(1).is_some_and(|p| p.contains("/.well-known/"));
    let status = match text.split(' ').nth(1) {
        // EWS takes nothing but a POST: grommunio says so before it asks who it is.
        Some("/EWS/Exchange.asmx") if !text.starts_with("POST ") => 405,
        Some("/EWS/Exchange.asmx") => says.ews.unwrap_or(says.status),
        Some("/EWS-none/Exchange.asmx") if !says.everywhere => 404,
        _ => says.status,
    };
    kept.lock().unwrap().push(text);
    let end = "Connection: close\r\n\r\n";
    let moved = |to: &str| format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n{end}");
    let out = match (&says.doc, document) {
        (Doc::Says(text), true) => format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{end}{text}", text.len()),
        (Doc::Status(status), true) => format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n{end}"),
        (Doc::To(to), true) => moved(to),
        (Doc::Trickles, true) => {
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 60000\r\n{end}").as_bytes());
            while s.write_all(b" ").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
            return;
        }
        (_, false) => match &says.moved {
            Some(to) => moved(to),
            None => {
                let challenges: String = says.challenges.iter().filter(|_| status != 405).map(|c| format!("WWW-Authenticate: {c}\r\n")).collect();
                format!("HTTP/1.1 {status} X\r\n{challenges}Content-Length: 0\r\n{end}")
            }
        },
    };
    let _ = s.write_all(out.as_bytes());
}
