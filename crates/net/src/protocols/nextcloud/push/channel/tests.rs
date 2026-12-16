// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Client Push's channel, over the fake server's WebSocket: its sign-in, what wakes it
//! and what doesn't, its bounds (a message's length, the opening's time, a server that never
//! answers, the silence), its stop, a panic behind its fence, its certificates, and the token
//! kept out of the log.

use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, FakePush, LOGIN, Said, Server};

/// The longest a test waits for news it expects.
const WAIT: Duration = Duration::from_secs(5);
/// How long a test listens for news it doesn't expect.
const QUIET: Duration = Duration::from_millis(300);

/// The tests' bounds: two seconds to open, reads in 20 ms slices, ten minutes of silence.
fn limits() -> PushLimits {
    PushLimits { open: Duration::from_secs(2), slice: Duration::from_millis(20), silence: Duration::from_secs(600) }
}

/// The worker's clock, which a test moves (milliseconds).
#[derive(Clone, Default)]
struct Clock(Arc<AtomicU64>);

impl Clock {
    fn reader(&self) -> Box<dyn Fn() -> Duration + Send> {
        let at = self.0.clone();
        Box::new(move || Duration::from_millis(at.load(Ordering::SeqCst)))
    }

    fn advance(&self, by: Duration) {
        self.0.fetch_add(u64::try_from(by.as_millis()).unwrap(), Ordering::SeqCst);
    }
}

/// A channel running, the news it gives, and its clock.
struct Open {
    run: PushRun,
    news: Receiver<PushNews>,
    clock: Clock,
}

impl Open {
    /// The next news, waited for.
    fn next(&self) -> PushNews {
        self.news.recv_timeout(WAIT).expect("news in time")
    }

    /// No news for a while.
    fn quiet(&self) {
        let got = self.news.recv_timeout(QUIET);
        assert!(got.is_err(), "unexpected news: {got:?}");
    }
}

/// A fake with Client Push on, as `push` says beyond that.
fn pushing(push: FakePush) -> Server {
    fake_nextcloud::serve(Data { push: FakePush { on: true, ..push }, ..Default::default() })
}

/// A client of the fake, signed in with the app password.
fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret(APP_PASSWORD.into()))
}

/// The channel to `server`'s Client Push, its news sent to the test.
fn open(server: &Server) -> Open {
    let (tx, news) = mpsc::channel();
    let clock = Clock::default();
    let run = spawn_channel(signed_in(server), limits(), clock.reader(), Box::new(move |n| tx.send(n).is_ok())).unwrap();
    Open { run, news, clock }
}

/// The channel to `server`, signed in: its first news is `Connected`.
fn connected(server: &Server) -> Open {
    let o = open(server);
    assert_eq!(o.next(), PushNews::Connected);
    o
}

/// What the fake says next on its WebSocket.
fn say(server: &Server, said: Said) {
    server.data.lock().unwrap().push.script.push_back(said);
}

fn text(t: &str) -> Said {
    Said::Text(t.into())
}

/// A server's frame of text (unmasked, as notify_push writes it), of fewer than 126 bytes.
fn frame(t: &str) -> Vec<u8> {
    let mut f = vec![0x81, u8::try_from(t.len()).unwrap()];
    f.extend_from_slice(t.as_bytes());
    f
}

#[test]
fn push_channel_authenticates_with_an_empty_name_then_the_token() {
    let server = pushing(FakePush::default());
    let o = open(&server);
    assert_eq!(o.next(), PushNews::Connected);
    assert_eq!(server.push_heard(), ["", "<token>"]);
    let tokens = server.push_tokens();
    assert_eq!(tokens.len(), 1);
    assert_eq!(server.data.lock().unwrap().push.used, tokens, "the token given was taken");
    assert_eq!(server.push_sockets(), 1);
}

/// Probe (a hostile server): only `authenticated` opens the channel.
#[test]
fn push_channel_refused_unless_first_message_is_authenticated() {
    let refusing = pushing(FakePush { refuse_auth: true, ..Default::default() });
    let o = open(&refusing);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Refused));

    let other_word = pushing(FakePush { answer: Some("notify_notification".into()), ..Default::default() });
    let o = open(&other_word);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Refused));
}

#[test]
fn push_channel_wakes_once_until_the_flag_is_taken() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    for _ in 0..3 {
        say(&server, text("notify_notification"));
    }
    assert_eq!(o.next(), PushNews::Wake);
    o.quiet();
    assert!(o.run.flags.notes.load(Ordering::SeqCst));
    assert!(!o.run.flags.files.load(Ordering::SeqCst));

    o.run.flags.notes.store(false, Ordering::SeqCst);
    say(&server, text("notify_notification"));
    assert_eq!(o.next(), PushNews::Wake);
    assert!(o.run.flags.notes.load(Ordering::SeqCst));

    say(&server, text("notify_file"));
    say(&server, text("notify_file"));
    assert_eq!(o.next(), PushNews::Wake);
    o.quiet();
    assert!(o.run.flags.files.load(Ordering::SeqCst));
}

#[test]
fn push_channel_ignores_binary_activity_file_ids_and_custom_messages() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    say(&server, Said::Binary(b"notify_notification".to_vec()));
    say(&server, Said::Ping);
    say(&server, text("notify_activity"));
    say(&server, text("notify_file_id [1]"));
    say(&server, text("custom {}"));
    say(&server, text("Notify_Notification"));
    o.quiet();
    assert!(!o.run.flags.notes.load(Ordering::SeqCst) && !o.run.flags.files.load(Ordering::SeqCst));
    // Still open.
    say(&server, text("notify_notification"));
    assert_eq!(o.next(), PushNews::Wake);
}

/// Probe (a message too long): past 64 KiB the channel is closed, and a frame announcing far
/// more is refused from its header, nothing reserved for it.
#[test]
fn push_channel_message_over_64_kib_closes_it() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    let start = Instant::now();
    say(&server, Said::Text("x".repeat(64 * 1024 + 1)));
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Lost));
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());

    let o = connected(&server);
    let mut huge = vec![0x81, 0x7f];
    huge.extend_from_slice(&(1u64 << 40).to_be_bytes());
    huge.extend_from_slice(b"notify_notification");
    say(&server, Said::Raw(huge));
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Lost));
}

/// A frame cut by a read's timeout (`WouldBlock`, `TimedOut` on Windows) is read whole once the
/// rest comes: the channel holds.
#[test]
fn push_frame_split_across_a_read_timeout_is_read_whole() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    let whole = frame("notify_notification");
    let (first, rest) = whole.split_at(9);
    say(&server, Said::Raw(first.to_vec()));
    say(&server, Said::Pause(Duration::from_millis(100)));
    say(&server, Said::Raw(rest.to_vec()));
    assert_eq!(o.next(), PushNews::Wake);
    o.quiet();
}

/// A TLS server showing the tests' `mail.corp.test` certificate, signed by their internal CA: one
/// no authority vouches for, made out to another name.
fn tls_server() -> u16 {
    use crate::stream::trust::test_certs::{server, server_key};
    let config = rustls::ServerConfig::builder_with_provider(crate::stream::kx::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![server()], server_key())
        .unwrap();
    let config = Arc::new(config);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut sock in l.incoming().map_while(Result::ok) {
            let Ok(mut conn) = rustls::ServerConnection::new(Arc::clone(&config)) else { continue };
            while conn.is_handshaking() {
                if conn.complete_io(&mut sock).is_err() {
                    break;
                }
            }
        }
    });
    port
}

/// Probe (certificates): the WebSocket's TLS checks the certificate as the account's every
/// connection does, and refuses one it can't check.
#[test]
fn push_channel_refuses_a_certificate_it_cannot_check() {
    let port = tls_server();
    let at = PushEndpoints { websocket: format!("wss://127.0.0.1:{port}/push/ws"), pre_auth: format!("https://127.0.0.1:{port}/pre_auth") };
    let until = Instant::now() + Duration::from_secs(5);
    match dial(&at, until) {
        Err(NetError::Tls(said)) => assert!(crate::stream::certificate_refused(&said), "{said}"),
        Err(e) => panic!("not the certificate's refusal: {e}"),
        Ok(_) => panic!("a certificate nobody vouches for was taken"),
    }
}

#[test]
fn push_channel_gives_up_on_a_server_that_never_upgrades() {
    let server = pushing(FakePush { mute: true, ..Default::default() });
    let start = Instant::now();
    let o = open(&server);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Lost));
    assert!(start.elapsed() < limits().open + Duration::from_secs(1), "{:?}", start.elapsed());
    assert_eq!(server.push_sockets(), 1);
    assert_eq!(server.push_heard(), Vec::<String>::new());
}

/// A server that answers its first `answers` requests with capabilities offering Client Push at
/// its own address, then holds every later connection without a word: its address.
fn stalling(answers: usize) -> String {
    use std::io::{Read, Write};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let ws = base.replacen("http://", "ws://", 1);
    let endpoints = serde_json::json!({"websocket": format!("{ws}/push/ws"), "pre_auth": format!("{base}/apps/notify_push/pre_auth")});
    let data = serde_json::json!({"version": {"major": 31}, "capabilities": {"notify_push": {"type": ["notifications"], "endpoints": endpoints}}});
    let caps = serde_json::json!({"ocs": {"meta": {"status": "ok", "statuscode": 200, "message": "OK"}, "data": data}}).to_string();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for (i, mut sock) in l.incoming().map_while(Result::ok).enumerate() {
            if i >= answers {
                held.push(sock);
                continue;
            }
            let (mut asked, mut buf) = (Vec::new(), [0; 4096]);
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => asked.extend_from_slice(&buf[..n]),
                }
            }
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", caps.len());
            let _ = sock.write_all(format!("{head}{caps}").as_bytes());
        }
    });
    base
}

/// Probe (a server that takes the request and never answers): the opening as a whole, the offer
/// and the token included, ends within its bound, not after each request's own 30 seconds.
#[test]
fn push_channel_opening_is_bounded_as_a_whole() {
    for (answers, end) in [(0, PushEnd::Lost), (1, PushEnd::NoToken)] {
        let n = Nextcloud::on(&stalling(answers)).with_app_password(LOGIN, Secret(APP_PASSWORD.into()));
        let (tx, news) = mpsc::channel();
        let start = Instant::now();
        let _run = spawn_channel(n, limits(), Clock::default().reader(), Box::new(move |n| tx.send(n).is_ok())).unwrap();
        assert_eq!(news.recv_timeout(WAIT), Ok(PushNews::Ended(end)), "held after {answers} answer(s)");
        assert!(start.elapsed() < limits().open + Duration::from_secs(1), "{:?}", start.elapsed());
    }
}

#[test]
fn push_channel_stops_within_two_slices() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    let start = Instant::now();
    o.run.stop.store(true, Ordering::SeqCst);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Stopped));
    assert!(start.elapsed() < limits().slice * 2 + Duration::from_millis(200), "{:?}", start.elapsed());
}

#[test]
fn push_channel_silent_past_the_limit_ends() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    o.clock.advance(Duration::from_secs(599));
    o.quiet();
    o.clock.advance(Duration::from_secs(1));
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Silent));
}

/// Probe (a third-party library): a panic in the channel's thread is said, not spread.
#[test]
fn push_channel_panic_is_reported_not_spread() {
    let server = pushing(FakePush::default());
    let (tx, news) = mpsc::channel();
    let tell = Box::new(move |n: PushNews| {
        assert_ne!(n, PushNews::Connected, "a library's panic");
        tx.send(n).is_ok()
    });
    let _run = spawn_channel(signed_in(&server), limits(), Clock::default().reader(), tell).unwrap();
    assert_eq!(news.recv_timeout(WAIT), Ok(PushNews::Ended(PushEnd::Panicked)));
}

/// Probe (the token in the log): a whole session (its token, then its channel), then a refusal
/// (401), and no line of the log holds a token or the app password.
#[test]
fn push_token_never_reaches_the_log() {
    let tap = crate::fakes::logs::tap(|_| true);
    let server = pushing(FakePush::default());
    let o = connected(&server);
    say(&server, text("notify_notification"));
    assert_eq!(o.next(), PushNews::Wake);
    o.run.stop.store(true, Ordering::SeqCst);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Stopped));

    // The capabilities are read without a sign-in: the token's request alone is refused.
    server.data.lock().unwrap().revoked = true;
    let o = open(&server);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Denied));

    let tokens = server.push_tokens();
    assert_eq!(tokens.len(), 1);
    let lines = tap.lines();
    for line in &lines {
        for token in &tokens {
            assert!(!line.contains(token.as_str()), "a token in the log: {line}");
        }
        assert!(!line.contains(APP_PASSWORD), "the app password in the log: {line}");
    }
}

#[test]
fn push_channel_goes_nowhere_when_the_address_is_refused() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    let reached = Arc::new(AtomicUsize::new(0));
    let seen = reached.clone();
    std::thread::spawn(move || {
        for _ in elsewhere.incoming().flatten() {
            seen.fetch_add(1, Ordering::SeqCst);
        }
    });
    let server = pushing(FakePush { websocket: Some(format!("ws://127.0.0.1:{port}/push/ws")), ..Default::default() });
    let o = open(&server);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::NotOffered(Some(PushRefused::OtherServer))));
    o.quiet();
    assert!(!server.routes().iter().any(|r| r.contains("pre_auth")), "{:?}", server.routes());
    assert_eq!(reached.load(Ordering::SeqCst), 0);
    assert_eq!(server.push_sockets(), 0);
}

/// Nobody listening any more ends the thread without a word.
#[test]
fn push_channel_ends_once_nobody_listens() {
    let server = pushing(FakePush::default());
    let said = Arc::new(Mutex::new(Vec::new()));
    let kept = said.clone();
    let tell = Box::new(move |n: PushNews| {
        kept.lock().unwrap().push(n);
        n != PushNews::Wake
    });
    let _run = spawn_channel(signed_in(&server), limits(), Clock::default().reader(), tell).unwrap();
    let start = Instant::now();
    while said.lock().unwrap().is_empty() && start.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(10));
    }
    say(&server, text("notify_notification"));
    say(&server, text("notify_file"));
    std::thread::sleep(QUIET);
    assert_eq!(*said.lock().unwrap(), [PushNews::Connected, PushNews::Wake]);
}

/// A server's close ends the channel: lost, tried again later.
#[test]
fn push_channel_closed_by_the_server_is_lost() {
    let server = pushing(FakePush::default());
    let o = connected(&server);
    say(&server, Said::Close);
    assert_eq!(o.next(), PushNews::Ended(PushEnd::Lost));
}

/// The token's frame, written by hand: FIN and text, the mask's bit, the length in 7 or 16 bits,
/// the mask, the payload masked.
#[test]
fn push_secret_frame_is_masked_text() {
    let mask = [1, 2, 3, 4];
    let short = masked_text(b"abcde", mask);
    assert_eq!(short[..6], [0x81, 0x85, 1, 2, 3, 4]);
    let unmasked: Vec<u8> = short[6..].iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m).collect();
    assert_eq!(unmasked, b"abcde");
    assert_eq!(masked_text(&[b'x'; 125], mask)[1], 0x80 | 125);
    let long = masked_text(&[b'x'; 1024], mask);
    assert_eq!(long[..4], [0x81, 0x80 | 126, 0x04, 0x00]);
    assert_eq!(long.len(), 4 + 4 + 1024);
}

/// The fuzz target's reader: the signals of a channel's bytes, at most 64, read as the channel
/// reads them, up to the first error.
#[test]
fn push_frames_are_read_within_their_bounds() {
    let mut bytes = frame("authenticated");
    bytes.extend(frame("notify_notification"));
    bytes.extend([0x89, 0x00]);
    bytes.extend(frame("notify_file"));
    bytes.extend(frame("notify_activity"));
    assert_eq!(push_frames_of(&bytes), [PushSignal::Authenticated, PushSignal::Notifications, PushSignal::Files, PushSignal::Other]);

    // Fragmented: one message.
    let mut parts = vec![0x01, 0x06];
    parts.extend_from_slice(b"notify");
    parts.extend([0x80, 0x0d]);
    parts.extend_from_slice(b"_notification");
    assert_eq!(push_frames_of(&parts), [PushSignal::Notifications]);

    let many: Vec<u8> = (0..100).flat_map(|_| frame("notify_file")).collect();
    assert_eq!(push_frames_of(&many).len(), 64);

    let mut long = vec![0x81, 0x7f];
    long.extend_from_slice(&(64u64 * 1024 + 1).to_be_bytes());
    long.extend(std::iter::repeat_n(b'x', 64 * 1024 + 1));
    long.extend(frame("notify_file"));
    assert_eq!(push_frames_of(&long), []);
}
