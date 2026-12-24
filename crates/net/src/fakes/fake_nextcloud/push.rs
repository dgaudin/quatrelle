// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's Client Push (notify_push), its HTTP side: the capabilities announce it
//! (`notify_push`, with its two addresses) when it is on, and `POST /apps/notify_push/pre_auth`
//! hands a signed-in user a new token each time, which the server notes ([`Server::push_tokens`]).
//!
//! A test can make the announced addresses others (another host, `ws://` on an `https` server,
//! anything at all), and the token's answer another status (a redirect with its `Location`, a
//! 401) or another body (too long, blank, two words).
//!
//! Its WebSocket side (`GET /push/ws`, upgraded) runs on a thread of its own: it reads the name
//! and the token, takes a token it handed out only once, answers `authenticated` (or the
//! refusal), then says what the test's script says, as it comes. It notes what it heard, the
//! token as `<token>`; the name and the token are read by hand, as tungstenite's trace would
//! write what it reads.

use std::io::Cursor;
use std::net::TcpStream;
use std::time::Duration;

use tungstenite::handshake::derive_accept_key;
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket};

use super::*;
use crate::stream::sock::Sock;

/// What the fake's WebSocket says, in its turn, once the token is taken.
#[derive(Clone, Debug)]
pub enum Said {
    Text(String),
    Binary(Vec<u8>),
    Ping,
    /// Bytes written as they are: a frame cut in two, one that announces what it never sends.
    Raw(Vec<u8>),
    /// A wait before the next.
    Pause(Duration),
    /// A close frame.
    Close,
}

/// The fake's Client Push.
#[derive(Clone, Debug, Default)]
pub struct FakePush {
    /// The server has Client Push: its capabilities say so, and its token is handed out.
    pub on: bool,
    /// The WebSocket's address announced, in place of `{ws-base}/push/ws` (`ws://127.0.0.1:<port>`).
    pub websocket: Option<String>,
    /// The token's address announced, in place of `{base}/apps/notify_push/pre_auth`.
    pub pre_auth: Option<String>,
    /// The status the token's request gets; 0: 200 and a new token.
    pub pre_auth_status: u16,
    /// The `Location` that answer carries (a redirect's).
    pub pre_auth_location: Option<String>,
    /// That answer's body, in place of a new token (with 200 when `pre_auth_status` is 0).
    pub pre_auth_body: Option<String>,
    /// The tokens handed out, in order. Each is good for one connection.
    pub tokens: Vec<String>,
    /// The tokens a WebSocket was opened with.
    pub used: Vec<String>,
    /// What the WebSocket says once the token is taken, taken from the front as it goes: a test
    /// adds to it while the channel is open. A close ends a connection's part: what follows it is
    /// the next connection's.
    pub script: VecDeque<Said>,
    /// What the WebSockets heard, in order: the name, then the token (`<token>` for one handed
    /// out and not used yet, `<token again>` for one used, anything else as it is).
    pub heard: Vec<String>,
    /// The token is refused (`err: Invalid credentials`), whatever it is.
    pub refuse_auth: bool,
    /// The first word after the token, in place of `authenticated` or of the refusal.
    pub answer: Option<String>,
    /// The WebSocket's request is taken and never answered.
    pub mute: bool,
    /// The WebSocket requests taken.
    pub sockets: usize,
    /// The WebSockets that ended: the client closed or left, or the fake did.
    pub ended: usize,
}

/// The token's path, after the path the server is installed under.
pub(super) const PRE_AUTH: &str = "/apps/notify_push/pre_auth";
/// The WebSocket's path, at the host's root as notify_push's.
const WS_PATH: &str = "/push/ws";
/// The refusal of a token, as notify_push words it.
const REFUSED: &str = "err: Invalid credentials";

impl Data {
    /// What the capabilities say of Client Push (`notify_push`), when it is on.
    pub(super) fn push_caps(&self) -> Option<Value> {
        if !self.push.on {
            return None;
        }
        let ws_base = self.base.replacen("http://", "ws://", 1);
        let websocket = self.push.websocket.clone().unwrap_or_else(|| format!("{ws_base}/push/ws"));
        let pre_auth = self.push.pre_auth.clone().unwrap_or_else(|| format!("{}{}{PRE_AUTH}", self.base, self.under));
        Some(json!({"type": ["files", "activities", "notifications"], "endpoints": {"websocket": websocket, "pre_auth": pre_auth}}))
    }

    /// `POST /apps/notify_push/pre_auth`: a new token, as plain text, for a signed-in user who
    /// came through the CSRF check (`OCS-APIRequest: true`), as a set status or body says.
    pub(super) fn pre_auth(&mut self, who: Who, ocs_request: bool) -> (u16, Value) {
        if !self.push.on {
            return (404, json!({"message": "Page not found"}));
        }
        if !ocs_request {
            return (412, json!({"message": "CSRF check failed"}));
        }
        if self.push.pre_auth_status != 0 {
            if let Some(location) = &self.push.pre_auth_location {
                self.headers_out.push(("Location".into(), location.clone()));
            }
            let body = self.push.pre_auth_body.clone().unwrap_or_default();
            self.raw_out = Some(("text/plain; charset=utf-8".into(), body.into_bytes()));
            return (self.push.pre_auth_status, Value::Null);
        }
        if !who.signed() {
            return (401, Value::Null);
        }
        let body = match &self.push.pre_auth_body {
            Some(body) => body.clone(),
            None => {
                let token = format!("push-token-{:04}", self.push.tokens.len() + 1);
                self.push.tokens.push(token.clone());
                token
            }
        };
        self.raw_out = Some(("text/plain; charset=utf-8".into(), body.into_bytes()));
        (200, Value::Null)
    }
}

impl Server {
    /// The Client Push tokens handed out, in order; each is good for one connection.
    pub fn push_tokens(&self) -> Vec<String> {
        self.data.lock().unwrap().push.tokens.clone()
    }

    /// How many WebSocket requests Client Push took.
    pub fn push_sockets(&self) -> usize {
        self.data.lock().unwrap().push.sockets
    }

    /// How many of Client Push's WebSockets ended ([`FakePush::ended`]).
    pub fn push_ended(&self) -> usize {
        self.data.lock().unwrap().push.ended
    }

    /// What Client Push's WebSockets heard ([`FakePush::heard`]).
    pub fn push_heard(&self) -> Vec<String> {
        self.data.lock().unwrap().push.heard.clone()
    }
}

/// The key of a WebSocket's request (`GET /push/ws` with `Upgrade: websocket`), or `None` for
/// any other request.
pub(super) fn upgrade(method: &str, target: &str, headers: &[(String, String)]) -> Option<String> {
    let get = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
    let path = target.split('?').next().unwrap_or_default();
    let upgraded = get("Upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
    (method == "GET" && path == WS_PATH && upgraded).then(|| get("Sec-WebSocket-Key")).flatten().map(str::to_string)
}

/// Take a WebSocket's request on a thread of its own: its connection, the bytes read past the
/// request, its key.
pub(super) fn websocket(s: TcpStream, read: Vec<u8>, key: String, data: Arc<Mutex<Data>>) {
    std::thread::spawn(move || {
        hold(s, read, &key, &data);
        data.lock().unwrap().push.ended += 1;
    });
}

/// The WebSocket's life: the sign-in, then the script, until the client goes.
fn hold(mut s: TcpStream, read: Vec<u8>, key: &str, data: &Mutex<Data>) -> Option<()> {
    let (on, mute) = {
        let mut d = data.lock().unwrap();
        d.push.sockets += 1;
        (d.push.on, d.push.mute)
    };
    if !on {
        return s.write_all(b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok();
    }
    if mute {
        // Taken, never answered: until the client gives up.
        let mut sink = [0u8; 512];
        while s.read(&mut sink).is_ok_and(|n| n > 0) {}
        return Some(());
    }
    let accept = derive_accept_key(key.as_bytes());
    let head = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
    s.write_all(head.as_bytes()).ok()?;
    let mut r = Cursor::new(read).chain(s.try_clone().ok()?);
    let name = client_text(&mut r)?;
    let token = client_text(&mut r)?;
    let (left, _) = r.into_inner();
    let rest = left.get_ref().get(usize::try_from(left.position()).unwrap_or(0)..).unwrap_or_default().to_vec();
    let (answer, taken) = {
        let mut d = data.lock().unwrap();
        let given = d.push.tokens.contains(&token);
        let fresh = given && !d.push.used.contains(&token);
        d.push.heard.push(name.clone());
        d.push.heard.push(match (given, fresh) {
            (_, true) => "<token>".into(),
            (true, false) => "<token again>".into(),
            _ => token.clone(),
        });
        if fresh {
            d.push.used.push(token);
        }
        let taken = fresh && name.is_empty() && !d.push.refuse_auth;
        let word = if taken { "authenticated" } else { REFUSED };
        (d.push.answer.clone().unwrap_or_else(|| word.into()), taken)
    };
    let mut ws = WebSocket::from_partially_read(Sock(s), rest, Role::Server, None);
    ws.send(Message::text(answer.clone())).ok()?;
    if !taken && answer == REFUSED {
        let _ = ws.close(None);
        let _ = ws.flush();
        return Some(());
    }
    ws.get_ref().0.set_read_timeout(Some(Duration::from_millis(20))).ok()?;
    // Once it closed, nothing more of the script: the next connection says the rest.
    let mut closed = false;
    loop {
        let next = if closed { None } else { data.lock().unwrap().push.script.pop_front() };
        match next {
            Some(said) => {
                closed = matches!(said, Said::Close);
                play(&mut ws, said)?;
            }
            // The client's pongs and close, read as they come.
            None => match ws.read() {
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return Some(()),
            },
        }
    }
}

/// Say one thing of the script.
fn play(ws: &mut WebSocket<Sock>, said: Said) -> Option<()> {
    match said {
        Said::Text(t) => ws.send(Message::text(t)).ok(),
        Said::Binary(b) => ws.send(Message::binary(b)).ok(),
        Said::Ping => ws.send(Message::Ping(tungstenite::Bytes::new())).ok(),
        Said::Raw(bytes) => {
            let s = ws.get_mut();
            s.write_all(&bytes).ok()?;
            s.flush().ok()
        }
        Said::Pause(d) => {
            std::thread::sleep(d);
            Some(())
        }
        Said::Close => {
            ws.close(None).ok()?;
            ws.flush().ok()
        }
    }
}

/// A client's frame of text, read by hand: whole, masked, shorter than 64 KiB; unmasked.
fn client_text(r: &mut impl Read) -> Option<String> {
    let mut head = [0u8; 2];
    r.read_exact(&mut head).ok()?;
    if head[0] != 0x81 || head[1] & 0x80 == 0 {
        return None;
    }
    let len = match head[1] & 0x7f {
        126 => {
            let mut n = [0u8; 2];
            r.read_exact(&mut n).ok()?;
            usize::from(u16::from_be_bytes(n))
        }
        127 => return None,
        n => usize::from(n),
    };
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask).ok()?;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).ok()?;
    for (b, m) in payload.iter_mut().zip(mask.iter().cycle()) {
        *b ^= m;
    }
    String::from_utf8(payload).ok()
}
