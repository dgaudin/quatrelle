// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph's requests on connections kept open, and messages downloaded ahead three at a time.

use std::sync::Condvar;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::graph::Client;
use crate::sync::SyncOptions;

/// A request as the server below reads it.
struct Asked {
    method: String,
    target: String,
    authorized: bool,
}

fn read_asked(reader: &mut impl BufRead) -> Option<Asked> {
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let mut words = first.split(' ');
    let mut asked = Asked { method: words.next()?.into(), target: words.next()?.into(), authorized: false };
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        asked.authorized |= lower.starts_with("authorization:");
        if let Some(n) = lower.strip_prefix("content-length:") {
            length = n.trim().parse().ok()?;
        }
    }
    reader.read_exact(&mut vec![0u8; length]).ok()?;
    Some(asked)
}

/// What the server below does with a request.
enum Answer {
    /// Its status and body, the connection kept open.
    Kept(u16, Vec<u8>),
    /// The same, and the connection closed all the same, unsaid.
    ThenClosed(u16, Vec<u8>),
    /// Sent elsewhere (302).
    To(String),
    /// The connection closed with no answer.
    Cut,
}

/// A server that keeps its connections open, each on its own thread: its address, and how many
/// connections it took.
fn serve_kept(handle: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}/v1.0", listener.local_addr().unwrap().port());
    let (taken, handle) = (Arc::new(AtomicUsize::new(0)), Arc::new(handle));
    let count = taken.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let handle = handle.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                while let Some(asked) = read_asked(&mut reader) {
                    let (status, body, location, last) = match handle(&asked) {
                        Answer::Kept(status, body) => (status, body, String::new(), false),
                        Answer::ThenClosed(status, body) => (status, body, String::new(), true),
                        Answer::To(to) => (302, Vec::new(), format!("Location: {to}\r\n"), false),
                        Answer::Cut => return,
                    };
                    let head = format!("HTTP/1.1 {status} X\r\n{location}Content-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
                    if stream.write_all(&[head.as_bytes(), &body].concat()).is_err() || last {
                        return;
                    }
                }
            });
        }
    });
    (base, taken)
}

/// The answer to the sign-in's check (the Inbox's id).
fn inbox_id() -> Vec<u8> {
    br#"{"id":"F1"}"#.to_vec()
}

fn is_check(asked: &Asked) -> bool {
    asked.target.contains("/mailFolders/inbox")
}

/// One request after another goes on the same connection: each opened its own, a TCP and a TLS
/// handshake for every message.
#[test]
fn requests_one_after_another_share_a_connection() {
    let (base, taken) = serve_kept(|r| Answer::Kept(200, if is_check(r) { inbox_id() } else { r.target.clone().into_bytes() }));
    let c = Client::connect(&base, TOKEN).unwrap();
    for i in 1..=5 {
        assert_eq!(c.download(&format!("M{i}"), None).unwrap(), format!("/v1.0/me/messages/M{i}/$value").into_bytes());
    }
    c.post("/me/calendars", &json!({"name": "Studio"})).unwrap_err(); // (an answer that isn't JSON)
    assert_eq!(c.sibling().download("M6", None).unwrap().len(), "/v1.0/me/messages/M6/$value".len());
    assert_eq!(taken.load(Ordering::SeqCst), 1);
}

/// A `GET` on a connection the server closed as it stood idle goes on another.
#[test]
fn a_get_after_the_server_closed_the_connection_goes_on_another() {
    let (base, taken) = serve_kept(|r| Answer::ThenClosed(200, if is_check(r) { inbox_id() } else { b"x".to_vec() }));
    let c = Client::connect(&base, TOKEN).unwrap();
    assert_eq!(c.download("M1", None).unwrap(), b"x");
    assert_eq!(c.download("M2", None).unwrap(), b"x");
    assert_eq!(taken.load(Ordering::SeqCst), 3);
}

/// A change (`POST`) sent and never answered may have been made: it's sent once.
#[test]
fn a_change_whose_answer_is_lost_isnt_sent_again() {
    let posts = Arc::new(AtomicUsize::new(0));
    let seen = posts.clone();
    let (base, _) = serve_kept(move |r| {
        if r.method == "POST" {
            seen.fetch_add(1, Ordering::SeqCst);
            return Answer::Cut;
        }
        Answer::Kept(200, inbox_id())
    });
    let c = Client::connect(&base, TOKEN).unwrap();
    let e = c.post("/me/calendars", &json!({"name": "Studio"})).unwrap_err();
    assert!(matches!(e, crate::NetError::Closed(_) | crate::NetError::Io(_)), "{e:?}");
    assert_eq!(posts.load(Ordering::SeqCst), 1);
}

/// A change after the server closed the idle connection isn't lost on it: seen closed first, it
/// goes on another.
#[test]
fn a_change_after_the_server_closed_the_connection_goes_on_another() {
    let (base, taken) = serve_kept(|r| Answer::ThenClosed(200, if is_check(r) { inbox_id() } else { b"{}".to_vec() }));
    let c = Client::connect(&base, TOKEN).unwrap();
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(100)); // the close is on its way
        c.post("/me/calendars", &json!({"name": "Studio"})).unwrap();
    }
    assert_eq!(taken.load(Ordering::SeqCst), 4);
}

/// A redirect is followed from a kept connection as from any: to another site, without the token.
#[test]
fn a_redirect_to_another_site_takes_no_token_along() {
    let tokens = Arc::new(Mutex::new(Vec::new()));
    let seen = tokens.clone();
    let (elsewhere, _) = serve_kept(move |r| {
        seen.lock().unwrap().push(r.authorized);
        Answer::Kept(200, b"from there".to_vec())
    });
    // The same computer by its other name: another site.
    let to = format!("{}/file", elsewhere.replace("127.0.0.1", "localhost"));
    let (base, _) = serve_kept(move |r| if is_check(r) { Answer::Kept(200, inbox_id()) } else { Answer::To(to.clone()) });
    let c = Client::connect(&base, TOKEN).unwrap();
    assert_eq!(c.download("M1", None).unwrap(), b"from there");
    assert_eq!(*tokens.lock().unwrap(), [false]);
}

/// An Inbox of `n` messages listed (none downloaded yet), whose sources `source` answers.
fn listed(name: &str, n: u32, source: impl Fn(u32) -> Answer + Send + Sync + 'static) -> (Client, crate::jmap::State, Store, Arc<AtomicUsize>) {
    let messages: Vec<Value> = (1..=n)
        .rev()
        .map(|i| {
            json!({"id": format!("M{i}"), "subject": format!("Note {i}"), "from": {"emailAddress": {"address": "zoe@x.example"}},
                "receivedDateTime": format!("2024-05-{i:02}T09:00:00Z"), "internetMessageId": format!("<m{i}@x>"), "flag": {"flagStatus": "notFlagged"}})
        })
        .collect();
    let (base, taken) = serve_kept(move |r| {
        if let Some(i) = r.target.strip_prefix("/v1.0/me/messages/M").and_then(|t| t.strip_suffix("/$value")) {
            return source(i.parse().unwrap());
        }
        Answer::Kept(200, if is_check(r) { inbox_id() } else { json!({ "value": messages }).to_string().into_bytes() })
    });
    let c = Client::connect(&base, TOKEN).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    st.mailboxes.insert("INBOX".into(), "F1".into());
    st.delta_refused = true; // (listed whole: no delta queries here)
    // More than are asked one by one: listed from the listing alone.
    assert!(n > 20);
    let store = crate::fake::store(name);
    let opts = SyncOptions { prefetch: 0, ..Default::default() };
    crate::graph::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    (c, st, store, taken)
}

fn source_of(i: u32) -> Vec<u8> {
    mail(&format!("Note {i}"), &format!("m{i}"))
}

/// The numbers of the notes whose source is here, and of those whose list entry says so (its size).
fn downloaded(store: &Store) -> (Vec<u32>, Vec<u32>) {
    let fs = store.load_folder("a1", "INBOX").unwrap();
    let number = |m: &quatrelle_model::Summary| m.subject.trim_start_matches("Note ").parse::<u32>().unwrap();
    let with = |f: &dyn Fn(&quatrelle_model::Summary) -> bool| fs.messages.iter().filter(|m| f(m)).map(number).collect();
    (with(&|m| store.has_body(&m.key)), with(&|m| m.size > 0))
}

/// Messages downloaded ahead come three at a time (Exchange Online takes four requests at once
/// from an app in a mailbox: one is left for a message being opened), on connections kept from
/// one step to the next.
#[test]
fn messages_are_downloaded_ahead_three_at_a_time() {
    let state = Arc::new((Mutex::new((0usize, 0usize)), Condvar::new()));
    let at_work = state.clone();
    let (c, st, store, taken) = listed("graph-ahead-three", 24, move |i| {
        let (lock, changed) = &*at_work;
        let mut now = lock.lock().unwrap();
        now.0 += 1;
        now.1 = now.1.max(now.0);
        changed.notify_all();
        // Held till three are asked at once, or a while.
        let (mut now, _) = changed.wait_timeout_while(now, Duration::from_millis(300), |n| n.1 < 3).unwrap();
        now.0 -= 1;
        Answer::Kept(200, source_of(i))
    });
    let opts = SyncOptions::default();
    for left in [12, 0] {
        assert_eq!(crate::graph::download_ahead(&c, &st, &store, "a1", "INBOX", &opts, 12).unwrap(), left);
    }
    let all: Vec<u32> = (1..=24).rev().collect();
    assert_eq!(downloaded(&store), (all.clone(), all));
    assert_eq!(store.take_arrivals().0.len(), 24, "noted as come, for the IBAN watch");
    assert_eq!(state.0.lock().unwrap().1, 3, "at once");
    let taken = taken.load(Ordering::SeqCst);
    assert!(taken <= 3, "{taken} connections");
}

/// Messages here and there the server won't give, quicker to fail than the others to come, are
/// no sign of a lost connection: only three failing one after another in the folder's order are.
#[test]
fn failures_are_counted_in_the_folders_order() {
    let (c, st, store, _) = listed("graph-ahead-order", 24, |i| {
        if i % 2 == 1 {
            return Answer::Kept(500, b"{}".to_vec());
        }
        std::thread::sleep(Duration::from_millis(40));
        Answer::Kept(200, source_of(i))
    });
    assert_eq!(crate::graph::download_ahead(&c, &st, &store, "a1", "INBOX", &SyncOptions::default(), 24).unwrap(), 12);
    assert_eq!(downloaded(&store).0, (1..=12).rev().map(|n| n * 2).collect::<Vec<_>>());
}

/// Stopped by three failures one after another, what came before is kept, its list entries
/// filled in: a source here is never asked for again, so an entry left without its size stayed so.
#[test]
fn what_came_before_a_stop_is_kept_and_listed() {
    let (c, st, store, _) =
        listed("graph-ahead-stopped", 24, |i| if i <= 20 { Answer::Kept(500, b"{}".to_vec()) } else { Answer::Kept(200, source_of(i)) });
    let stopped = crate::graph::download_ahead(&c, &st, &store, "a1", "INBOX", &SyncOptions::default(), 24);
    assert!(matches!(stopped, Err(crate::NetError::Closed(_))), "{stopped:?}");
    assert_eq!(downloaded(&store), (vec![24, 23, 22, 21], vec![24, 23, 22, 21]));
}

/// A sign-in refused stops it at once, not after every message was asked for.
#[test]
fn a_refused_sign_in_stops_the_download() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let (c, st, store, _) = listed("graph-ahead-refused", 24, move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Answer::Kept(401, b"{}".to_vec())
    });
    let stopped = crate::graph::download_ahead(&c, &st, &store, "a1", "INBOX", &SyncOptions::default(), 24);
    assert!(matches!(stopped, Err(crate::NetError::Auth(_))), "{stopped:?}");
    assert!(asked.load(Ordering::SeqCst) <= 12, "{asked:?}");
}
