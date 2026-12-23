// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the client everything that asks Webex shares, over the fake server, and of what it
//! refuses.

use serde_json::json;

use super::*;
use crate::fake_webex::chat::{Space, T0};
use crate::fake_webex::{self, Chat, Data, Server, TOKEN};

/// A sign-in that hands out these tokens, one after each refusal.
struct Tokens(Vec<&'static str>);

impl SignIn for Tokens {
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError> {
        self.0.last().map(|t| Zeroizing::new(format!("Bearer {t}"))).ok_or(WebexError::SignIn)
    }

    fn refused(&mut self) {
        self.0.pop();
    }
}

fn spaces(n: i64) -> Chat {
    let mut chat = Chat::new(json!({"id": "me"}));
    chat.spaces = (0..n).map(|i| Space::new(&format!("s{i}"), "group", "Space", T0 + i)).collect();
    chat
}

fn on(chat: Chat) -> (Client<Tokens>, Server) {
    let server = fake_webex::serve(Data { chat: Some(chat), ..Default::default() });
    (Client::new(&server.base, Tokens(vec![TOKEN])), server)
}

fn calls(server: &Server) -> Vec<String> {
    server.data.lock().unwrap().calls.clone()
}

/// Every page of a listing: how many rows each had, or how it failed.
fn read(c: &mut Client<Tokens>, pages: &mut Pages) -> Vec<Result<usize, CallError>> {
    std::iter::from_fn(|| c.page(pages)).take(20).map(|p| p.map(|p| p.items.len())).collect()
}

#[test]
fn a_listing_is_followed_to_its_end() {
    let (mut c, server) = on(spaces(5));
    let mut pages = Pages::new("rooms?max=2", 10);
    assert_eq!(read(&mut c, &mut pages), [Ok(2), Ok(2), Ok(1)]);
    assert!(!pages.more() && pages.odd.is_none());
    assert_eq!(calls(&server), ["GET /v1/rooms?max=2", "GET /v1/rooms?max=2&cursor=2", "GET /v1/rooms?max=2&cursor=4"]);
    // As many pages as asked for, and it is known that some are left.
    let mut pages = Pages::new("rooms?max=2", 2);
    assert_eq!(read(&mut c, &mut pages), [Ok(2), Ok(2)]);
    assert!(pages.more());
    assert_eq!(c.seen().requests, 5);
}

/// Hostile: the token would go wherever a `Link` says.
#[test]
fn a_next_page_elsewhere_is_not_asked() {
    let other = fake_webex::serve(Data { chat: Some(spaces(3)), ..Default::default() });
    let elsewhere = |link: String| {
        let (mut c, server) = on(Chat { link: Some(link.clone()), ..spaces(3) });
        let mut pages = Pages::new("rooms?max=2", 10);
        assert_eq!(read(&mut c, &mut pages), [Ok(2)], "{link}");
        assert_eq!(pages.odd, Some(OddLink::Elsewhere), "{link}");
        assert_eq!(calls(&server).len(), 1, "{link}");
    };
    // Another server, another listing, out of the API.
    elsewhere(format!("<{}/rooms?max=2&cursor=2>; rel=\"next\"", other.base));
    elsewhere("</v1/people?max=2>; rel=\"next\"".into());
    elsewhere("</v1/rooms/../people?max=2>; rel=next".into());
    elsewhere("<//evil.example/v1/rooms?max=2>; rel=next".into());
    assert_eq!(calls(&other), [""; 0]);
}

/// Hostile: a listing that points at itself, or turns in a circle, is read once.
#[test]
fn a_listing_that_loops_ends() {
    for link in ["</v1/rooms?max=2>; rel=\"next\"", "</v1/rooms?max=2#again>; rel=\"next\""] {
        let (mut c, server) = on(Chat { link: Some(link.into()), ..spaces(3) });
        let mut pages = Pages::new("rooms?max=2", 10);
        assert_eq!(read(&mut c, &mut pages), [Ok(2)], "{link}");
        assert_eq!(pages.odd, Some(OddLink::Again), "{link}");
        assert_eq!(calls(&server).len(), 1, "{link}");
    }
    let (mut c, server) = on(Chat { link: Some("</v1/rooms?max=2&cursor=2>; rel=\"next\"".into()), ..spaces(9) });
    let mut pages = Pages::new("rooms?max=2", 10);
    assert_eq!(read(&mut c, &mut pages), [Ok(2), Ok(2)]);
    assert_eq!((pages.odd, calls(&server).len()), (Some(OddLink::Again), 2));
}

#[test]
fn the_next_link_is_found_among_the_others() {
    let of = |values: &[&str]| next_link(&values.iter().map(|v| ("link".to_string(), v.to_string())).collect::<Vec<_>>());
    let next = Some("https://webexapis.com/v1/rooms?a=1,2;3".to_string());
    assert_eq!(of(&["<https://webexapis.com/v1/rooms?a=1,2;3>; rel=\"next\""]), next);
    assert_eq!(of(&["<https://webexapis.com/v1/rooms>; rel=\"first\", <https://webexapis.com/v1/rooms?a=1,2;3>; title=\"a, b; c\"; REL=next"]), next);
    assert_eq!(of(&["<x>; rel=prev", "<https://webexapis.com/v1/rooms?a=1,2;3>;rel=\"last next\""]), next);
    let many = "<x>; rel=prev, ".repeat(5000);
    for none in
        ["", "<", "<>", "rel=next", "<x", "<x>", "<x>; rel=\"nextish\"", "<x>; notrel=next", "<x>; title=\"rel=next", "<x>; rel=\"", many.as_str()]
    {
        assert_eq!(of(&[none]), None, "{}", &none[..none.len().min(40)]);
    }
}

/// The token goes to Webex's API over HTTPS, and to nothing that looks like it.
#[test]
fn only_the_apis_own_addresses_get_the_token() {
    let api = "https://webexapis.com/v1";
    let own = |a: &str| own_address(api, a);
    assert_eq!(own("https://webexapis.com/v1/rooms?max=2").as_deref(), Some("https://webexapis.com/v1/rooms?max=2"));
    assert_eq!(own("https://WEBEXAPIS.com:443/v1/contents/Y2lz/0").as_deref(), Some("https://webexapis.com/v1/contents/Y2lz/0"));
    let long = format!("https://webexapis.com/v1/rooms?a={}", "a".repeat(9000));
    for bad in [
        "http://webexapis.com/v1/rooms",
        "https://webexapis.com:8443/v1/rooms",
        "https://webexapis.com.evil.example/v1/rooms",
        "https://evil.example/v1/rooms",
        "https://webexapis.com@evil.example/v1/rooms",
        "https://api.webexapis.com/v1/rooms",
        "https://webexapis.com/v2/rooms",
        "https://webexapis.com/v1",
        "https://webexapis.com/v1rooms",
        "https://webexapis.com/v1/../v2/rooms",
        "https://webexapis.com/v1/%2e%2E/v2/rooms",
        "https://webexapis.com/v1/x%2f..%2f../rooms",
        "https://webexapis.com/v1//evil.example/rooms",
        "https://webexapis.com/v1/x\\..\\rooms",
        "https://webexapis.com/v1/rooms?a=\u{1b}[31m",
        "https://webexapis.com/v1/rooms?a=\u{e9}",
        "https://webexapis.com/v1/rooms?a=1 HTTP/1.1",
        "webexapis.com/v1/rooms",
        "file:///etc/passwd",
        "",
        long.as_str(),
    ] {
        assert_eq!(own(bad), None, "{}", &bad[..bad.len().min(80)]);
    }
}

#[test]
fn a_refused_token_is_renewed_once() {
    let server = fake_webex::serve(Data { chat: Some(spaces(1)), ..Default::default() });
    let mut c = Client::new(&server.base, Tokens(vec![TOKEN, "old"]));
    assert!(c.get("people/me").is_ok());
    assert_eq!((calls(&server).len(), c.seen().requests), (2, 2));
    let mut c = Client::new(&server.base, Tokens(vec!["older", "old"]));
    assert_eq!(c.get("people/me").unwrap_err(), CallError::SignIn);
    // Nothing goes without a token.
    let before = calls(&server).len();
    assert_eq!(c.get("people/me").unwrap_err(), CallError::SignIn);
    assert_eq!(calls(&server).len(), before);
}

#[test]
fn too_many_requests_says_how_long_to_wait() {
    for (said, wait) in [
        (Some("30"), Some(30)),
        (Some(" 3600 "), Some(3600)),
        (None, None),
        (Some("soon"), None),
        (Some("-1"), None),
        (Some("99999999999999999999"), None),
    ] {
        let (mut c, _server) = on(Chat { limited: Some((0, said.map(str::to_string))), ..spaces(1) });
        assert_eq!(c.get("rooms").unwrap_err(), CallError::Limited(wait), "{said:?}");
        assert_eq!(c.seen().limited, 1);
        assert_eq!(c.seen().headers, said.map(|_| ("Retry-After", wait)).into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn the_headers_about_a_limit_are_kept_as_numbers() {
    let headers = [("x-ratelimit-remaining", "17"), ("RateLimit-Policy", "300;w=60"), ("TrackingID", "zoe")];
    let (mut c, _server) = on(Chat { headers: headers.map(|(k, v)| (k.to_string(), v.to_string())).to_vec(), ..spaces(1) });
    c.get("rooms").unwrap();
    assert_eq!(c.seen().headers, [("RateLimit-Policy", None), ("X-RateLimit-Remaining", Some(17))]);
}

#[test]
fn no_more_requests_than_allowed() {
    let (c, server) = on(spaces(9));
    let mut c = c.at_most(2);
    let mut pages = Pages::new("rooms?max=2", 10);
    assert_eq!(read(&mut c, &mut pages), [Ok(2), Ok(2), Err(CallError::Spent)]);
    assert_eq!((c.left(), calls(&server).len()), (0, 2));
    assert_eq!(c.post("messages", &json!({})).unwrap_err(), CallError::Spent);
}

/// Hostile: what isn't the JSON of a listing, however deep, is refused whole.
#[test]
fn an_answer_that_is_no_listing_is_refused() {
    for junk in [json!("<html>"), json!({}), json!({"items": {"a": 1}}), json!([1]), Value::Null, json!("[".repeat(100_000))] {
        let (mut c, _server) = on(Chat { instead: vec![("GET /v1/rooms", 200, junk.clone())], ..spaces(1) });
        let mut pages = Pages::new("rooms", 10);
        assert_eq!(read(&mut c, &mut pages), [Err(CallError::Unreadable)], "{}", junk.to_string().chars().take(40).collect::<String>());
    }
    // More rows than a page has: the first thousand.
    let (mut c, _server) = on(Chat { instead: vec![("GET /v1/rooms", 200, json!({"items": vec![0; 5000]}))], ..spaces(1) });
    assert_eq!(read(&mut c, &mut Pages::new("rooms", 10)), [Ok(1000)]);
}

/// Hostile: an answer too long is refused by the length it says, before any of it is kept.
#[test]
fn an_answer_too_long_is_not_read() {
    let raw = |head: &str| vec![format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\n{{}}").into_bytes()];
    for head in ["Content-Length: 5000000000", "Content-Length: 4194305"] {
        let (base, _seen) = crate::http::tests::serve(raw(head));
        let mut c = Client::new(&format!("{base}/v1"), Tokens(vec![TOKEN]));
        assert_eq!(c.get("rooms").unwrap_err(), CallError::TooBig, "{head}");
    }
}

/// Hostile: a redirect would take the token, or the request, elsewhere: it is an answer, no more.
#[test]
fn a_redirect_is_not_followed() {
    let other = fake_webex::serve(Data { chat: Some(spaces(1)), ..Default::default() });
    let (mut c, _server) = on(Chat {
        instead: vec![("GET /v1/rooms", 302, Value::Null)],
        headers: vec![("Location".into(), format!("{}/rooms", other.base))],
        file: (307, Vec::new()),
        ..spaces(1)
    });
    assert_eq!(c.get("rooms").unwrap_err(), CallError::Status(302));
    let file = c.at("contents/abc/0");
    let head = c.file_head(&file).unwrap();
    assert_eq!(head.status, 307);
    assert_eq!(calls(&other), [""; 0]);
}

#[test]
fn a_files_head_is_asked_of_webex_alone() {
    let (mut c, server) = on(spaces(1));
    for bad in ["https://files.elsewhere.example/v1/contents/abc", "https://webexapis.com/v1/contents/abc", ""] {
        assert_eq!(c.file_head(bad).unwrap_err(), CallError::Elsewhere, "{bad}");
    }
    // The API's own, but no file.
    let people = c.at("people/me");
    assert_eq!(c.file_head(&people).unwrap_err(), CallError::Elsewhere);
    assert_eq!(calls(&server), [""; 0]);
    let file = c.at("contents/abc/0");
    let head = c.file_head(&file).unwrap();
    assert!(head.status == 200 && head.headers.iter().any(|(k, _)| k == "Content-Length"));
    assert_eq!(calls(&server), ["HEAD /v1/contents/abc/0"]);
}

/// A message posted whose answer is lost may be there: it's said, and not sent again.
#[test]
fn a_lost_answer_to_a_post_is_unconfirmed() {
    let (mut c, server) = on(Chat { lost: Some("send"), ..spaces(1) });
    let room = server.data.lock().unwrap().chat.as_ref().unwrap().spaces[0].id.clone();
    assert_eq!(c.post("messages", &json!({"roomId": room, "text": "x"})).unwrap_err(), CallError::Unconfirmed);
    assert_eq!(calls(&server), ["POST /v1/messages"]);
}

/// A client left on the real address, in a test, reaches nothing.
#[test]
fn no_test_reaches_the_real_webex() {
    for method in ["GET", "POST", "HEAD"] {
        let mut c = Client::new(crate::webex::API, Tokens(vec![TOKEN]));
        let r = match method {
            "GET" => c.get("people/me").map(|_| ()),
            "POST" => c.post("messages", &json!({})).map(|_| ()),
            _ => c.file_head("https://webexapis.com/v1/contents/abc").map(|_| ()),
        };
        assert_eq!(r, Err(CallError::NoAnswer), "{method}");
    }
}

/// Hostile, or a line that dies slowly: what is posted and answered a byte at a time, without end, holds
/// the thread no longer than any request, and is said to have gone perhaps.
#[test]
fn a_post_answered_a_byte_at_a_time_ends() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://127.0.0.1:{}/v1", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let Ok((mut s, _)) = l.accept() else { return };
        let _ = std::io::Read::read(&mut s, &mut [0u8; 4096]);
        let _ = std::io::Write::write_all(&mut s, b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\n");
        while std::io::Write::write_all(&mut s, b" ").is_ok() {
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let (done, came) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut c = Client { within: Duration::from_secs(1), ..Client::new(&api, Tokens(vec![TOKEN])) };
        let _ = done.send(c.post("messages", &json!({"text": "ok"})).map(|a| a.body));
    });
    assert_eq!(came.recv_timeout(Duration::from_secs(20)).expect("the post still waits on the trickle"), Err(CallError::Unconfirmed));
}
