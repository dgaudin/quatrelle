// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the search of messages on the server: the term sent as it was typed, the provider of
//! one conversation, what a hit carries, the pages and their cursor, the hostile answers, the
//! server that has no such search, and that a search only reads. The fake Nextcloud serves it.

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{CURSOR_MAX, Event, HIT_TEXT, Job, MAX_HITS, SEARCH_MAX, SEARCH_MISSING, TalkFound, TalkHit, valid_token};
use quatrelle_model::pim::teams::{Sender, is_invisible};
use serde_json::{Value, json};

use super::super::worker_tests::{ACCOUNT, harness};
use super::*;
use crate::fake_nextcloud::{APP_PASSWORD, FakeHit, LOGIN, Server};

const TALK: &str = "GET /ocs/v2.php/search/providers/talk-message/search";
const CURRENT: &str = "GET /ocs/v2.php/search/providers/talk-message-current/search";
const AT: i64 = 1_793_000_000;

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

fn hit(token: &str, message: i64, subline: &str) -> FakeHit {
    FakeHit {
        token: token.into(),
        message,
        actor_type: "users".into(),
        actor_id: "bob".into(),
        title: "Budget".into(),
        subline: subline.into(),
        timestamp: AT,
    }
}

fn serving(hits: Vec<FakeHit>) -> Server {
    let server = crate::fake_nextcloud::serve(crate::fake_nextcloud::Data::default());
    for h in hits {
        server.add_hit(h);
    }
    server
}

/// What the server was asked by searches: the route and the decoded form of each.
fn searches(server: &Server) -> Vec<(String, Vec<(String, String)>)> {
    server.calls().into_iter().filter(|c| c.target.contains("/search/providers/")).map(|c| (c.route(), c.form)).collect()
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    form.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// What a provider answers, around `entries`.
fn wire(entries: Value, cursor: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": {"name": "Messages", "isPaginated": true, "entries": entries, "cursor": cursor}}})
        .to_string()
        .into_bytes()
}

fn entry(token: &str, id: Value) -> Value {
    json!({"title": "t", "subline": "s", "attributes": {"conversation": token, "messageId": id}})
}

fn found(entries: Vec<Value>) -> TalkFound {
    hits_of(&wire(Value::Array(entries), Value::Null)).unwrap()
}

#[test]
fn a_search_asks_the_talk_provider_with_its_term() {
    let term = "a&b=c#d+é%";
    let server = serving(vec![hit("abc123", 7, "see a&b=c#d+é% there"), hit("abc123", 8, "something else")]);
    let got = signed_in(&server).talk_search(term, None, None).unwrap().unwrap();
    assert_eq!(got.hits.iter().map(|h| h.message).collect::<Vec<_>>(), [7]);
    let asked = searches(&server);
    assert_eq!(asked.len(), 1);
    let (route, form) = &asked[0];
    assert_eq!(route, TALK);
    // The server read the term as it was typed, and nothing else of it leaked into the query.
    assert_eq!(field(form, "term"), Some(term));
    assert_eq!(field(form, "limit"), Some("20"));
    assert_eq!(field(form, "cursor"), None);
    assert_eq!(field(form, "from"), None);
    // A long one with accents goes through whole.
    let long = "é".repeat(SEARCH_MAX);
    server.add_hit(hit("abc123", 9, &format!("x {long}")));
    let got = signed_in(&server).talk_search(&long, None, None).unwrap().unwrap();
    assert_eq!(got.hits.len(), 1);
    assert_eq!(field(&searches(&server)[1].1, "term"), Some(long.as_str()));
}

#[test]
fn a_search_in_a_conversation_uses_the_current_provider_and_from() {
    let server = serving(vec![hit("abc123", 1, "budget one"), hit("xyz789", 2, "budget two"), hit("abc123", 3, "budget three")]);
    let n = signed_in(&server);
    let got = n.talk_search("budget", Some("abc123"), None).unwrap().unwrap();
    assert_eq!(got.hits.iter().map(|h| (h.token.as_str(), h.message)).collect::<Vec<_>>(), [("abc123", 1), ("abc123", 3)]);
    let (route, form) = &searches(&server)[0];
    assert_eq!(route, CURRENT);
    assert_eq!(field(form, "from"), Some("/call/abc123"));
    assert_eq!(field(form, "term"), Some("budget"));
    // Without a conversation, all of them, by the other provider.
    let all = n.talk_search("budget", None, None).unwrap().unwrap();
    assert_eq!(all.hits.len(), 3);
    assert_eq!(searches(&server)[1].0, TALK);
}

#[test]
fn hits_carry_room_message_author_excerpt_and_date() {
    let guest = FakeHit { actor_type: "guests".into(), actor_id: "g-1".into(), ..hit("abc123", 2, "guest says budget") };
    let far = FakeHit { actor_type: "federated_users".into(), actor_id: "eve@other.example".into(), ..hit("abc123", 3, "far budget") };
    let bot = FakeHit { actor_type: "bots".into(), actor_id: "bot".into(), ..hit("abc123", 4, "bot budget") };
    let odd = FakeHit { actor_type: "mystery".into(), actor_id: "x".into(), timestamp: 0, ..hit("abc123", 5, "odd budget") };
    let server = serving(vec![hit("abc123", 1, "the budget is set"), guest, far, bot, odd]);
    let got = signed_in(&server).talk_search("budget", None, None).unwrap().unwrap();
    let first = &got.hits[0];
    assert_eq!(
        (first.token.as_str(), first.message, first.title.as_str(), first.line.as_str(), first.at),
        ("abc123", 1, "Budget", "the budget is set", AT)
    );
    // The author carries no name: the screen finds it by the id, a guest stays a guest.
    assert_eq!(first.actor, Some(Sender::User { id: "bob".into(), name: String::new(), identity_type: None, tenant_id: None }));
    assert_eq!(got.hits[1].actor, Some(Sender::Guest { id: "g-1".into(), name: String::new() }));
    assert_eq!(got.hits[2].actor, Some(Sender::Federated { id: "eve@other.example".into(), name: String::new(), server: "other.example".into() }));
    assert_eq!(got.hits[3].actor, None, "an app is no author to show");
    assert_eq!((got.hits[4].actor.clone(), got.hits[4].at), (None, 0));
}

#[test]
fn the_next_page_is_asked_with_the_cursor_and_the_last_has_none() {
    let server = serving((1..=45).map(|i| hit("abc123", i, "budget")).collect());
    let n = signed_in(&server);
    let one = n.talk_search("budget", None, None).unwrap().unwrap();
    assert_eq!((one.hits.len(), one.cursor.as_deref()), (20, Some("20")));
    let two = n.talk_search("budget", None, one.cursor.as_deref()).unwrap().unwrap();
    assert_eq!((two.hits.first().map(|h| h.message), two.hits.len(), two.cursor.as_deref()), (Some(21), 20, Some("40")));
    let three = n.talk_search("budget", None, two.cursor.as_deref()).unwrap().unwrap();
    assert_eq!((three.hits.len(), three.cursor), (5, None));
    let asked = searches(&server);
    assert_eq!(field(&asked[1].1, "cursor"), Some("20"));
    assert_eq!(field(&asked[2].1, "cursor"), Some("40"));
    // A cursor that isn't plain is never sent.
    assert!(n.talk_search("budget", None, Some("a b&x=1")).is_err());
    assert_eq!(searches(&server).len(), 3);
}

#[test]
fn a_cursor_that_is_not_plain_is_dropped() {
    let at = |cursor: Value| hits_of(&wire(json!([entry("abc123", json!("5"))]), cursor)).unwrap();
    assert_eq!(at(json!("20")).cursor.as_deref(), Some("20"));
    assert_eq!(at(json!("a.b_c:d-E9")).cursor.as_deref(), Some("a.b_c:d-E9"));
    // Talk's own provider counts in numbers.
    assert_eq!(at(json!(40)).cursor.as_deref(), Some("40"));
    assert_eq!(at(json!("x".repeat(CURSOR_MAX))).cursor.as_deref(), Some("x".repeat(CURSOR_MAX).as_str()));
    for bad in [
        json!(""),
        json!(" "),
        json!("a b"),
        json!("a/b"),
        json!("../x"),
        json!("a&b=c"),
        json!("é"),
        json!("a\nb"),
        json!("%20"),
        json!("x".repeat(CURSOR_MAX + 1)),
        json!(-1),
        json!(1.5),
        json!(1e30),
        json!(true),
        json!([]),
        json!({}),
        Value::Null,
    ] {
        let got = at(bad.clone());
        assert_eq!(got.cursor, None, "{bad}");
        assert_eq!(got.hits.len(), 1, "the hits of the page stay");
    }
    // An answer with no cursor at all.
    assert_eq!(found(vec![entry("abc123", json!("5"))]).cursor, None);
}

#[test]
fn hostile_hits_are_left_out() {
    let good = entry("abc123", json!("5"));
    let got = found(vec![
        entry("../x", json!("5")),
        entry("abc123", json!("0")),
        entry("abc123", json!(0)),
        entry("abc123", json!("-5")),
        entry("abc123", json!("99999999999999999999")),
        entry("abc123", json!("9223372036854775808")),
        entry("abc123", json!("5x")),
        entry("abc123", json!("")),
        entry("abc123", json!(1.5)),
        entry("abc123", Value::Null),
        entry("", json!("5")),
        entry(&"a".repeat(65), json!("5")),
        entry("é", json!("5")),
        json!({"attributes": {"conversation": "abc123"}}),
        json!({"attributes": []}),
        json!({"title": "no attributes at all"}),
        json!(7),
        json!("text"),
        Value::Null,
        json!([]),
        good,
        entry("abc123", json!(9_223_372_036_854_775_807_i64)),
        entry("abc123", json!(6)),
    ]);
    assert_eq!(got.hits.iter().map(|h| (h.token.as_str(), h.message)).collect::<Vec<_>>(), [("abc123", 5), ("abc123", i64::MAX), ("abc123", 6)]);
    // An answer that isn't a list of entries has none.
    for entries in [json!({}), json!("x"), json!(3), Value::Null] {
        assert!(hits_of(&wire(entries, Value::Null)).unwrap().hits.is_empty());
    }
    assert!(hits_of(b"not json").is_err());
    assert!(hits_of(b"{}").is_err());
    // Through the server: a hit with a token that isn't one, or an id that isn't, is left out.
    let server = serving(vec![hit("../x", 1, "budget"), hit("abc123", 0, "budget"), hit("abc123", -3, "budget"), hit("abc123", 4, "budget")]);
    let got = signed_in(&server).talk_search("budget", None, None).unwrap().unwrap();
    assert_eq!(got.hits.iter().map(|h| h.message).collect::<Vec<_>>(), [4]);
}

#[test]
fn the_address_of_a_hit_gives_its_token_and_id_and_nothing_else() {
    let by_url = |url: &str| found(vec![json!({"title": "t", "subline": "s", "resourceUrl": url})]).hits;
    // Another host's address is read for the two and no more; no address is kept in the hit.
    let hits = by_url("https://elsewhere.example/call/abc123#message_42");
    assert_eq!(hits.iter().map(|h| (h.token.as_str(), h.message)).collect::<Vec<_>>(), [("abc123", 42)]);
    let kept = format!("{:?}", hits[0]);
    assert!(!kept.contains("elsewhere"), "{kept}");
    assert_eq!(by_url("/call/abc123#message_7").len(), 1);
    assert_eq!(by_url("http://h/index.php/call/abc123?x=1#message_7").len(), 1);
    for bad in [
        "",
        "https://h/call/../x#message_5",
        "https://h/call/abc123",
        "https://h/call/abc123#message_",
        "https://h/call/abc123#message_0",
        "https://h/call/abc123#message_-1",
        "https://h/call/abc123#message_99999999999999999999",
        "https://h/call/#message_5",
        "https://h/call/a b#message_5",
        "https://h/nothing#message_5",
        "javascript:alert(1)",
    ] {
        assert!(by_url(bad).is_empty(), "{bad}");
    }
    // What the attributes say wins; a bad attribute is never made good by the address.
    let both = json!({"resourceUrl": "https://h/call/zzz999#message_9", "attributes": {"conversation": "abc123", "messageId": "5"}});
    assert_eq!(found(vec![both]).hits.iter().map(|h| (h.token.as_str(), h.message)).collect::<Vec<_>>(), [("abc123", 5)]);
    let spoiled = json!({"resourceUrl": "https://h/call/zzz999#message_9", "attributes": {"conversation": "../x", "messageId": "5"}});
    assert!(found(vec![spoiled]).hits.is_empty());
    let half = json!({"resourceUrl": "https://h/call/zzz999#message_9", "attributes": {"conversation": "abc123"}});
    assert_eq!(found(vec![half]).hits.iter().map(|h| (h.token.as_str(), h.message)).collect::<Vec<_>>(), [("abc123", 9)]);
}

#[test]
fn a_page_is_cut_to_the_most_a_page_may_hold() {
    let entries: Vec<Value> = (1..=80).map(|i| entry("abc123", json!(i.to_string()))).collect();
    let got = found(entries);
    assert_eq!(got.hits.len(), MAX_HITS);
    assert_eq!(got.hits.last().map(|h| h.message), Some(50));
    // Only so many entries are looked at: a flood of bad ones hides nothing and costs nothing more.
    let mut flood: Vec<Value> = (0..MAX_HITS * 4).map(|_| entry("../x", json!("1"))).collect();
    flood.extend((1..=10).map(|i| entry("abc123", json!(i))));
    assert!(found(flood).hits.is_empty());
    assert!(hits_of(&wire(Value::Array(vec![Value::Null; 100_000]), Value::Null)).unwrap().hits.is_empty());
}

#[test]
fn hit_text_is_one_line_and_bounded() {
    let nasty = format!("first\nsecond\r\n\t{}\u{202e}\u{200b}evil\u{0}end {}", "x".repeat(10_000), "y".repeat(10_000));
    let loud = json!({
        "title": nasty, "subline": nasty,
        "attributes": {"conversation": "abc123", "messageId": "5", "actorType": "users", "actorId": format!("bob{}", "z".repeat(10_000)),
            "timestamp": "-5"},
    });
    let got = found(vec![loud]);
    let h = &got.hits[0];
    for text in [&h.title, &h.line] {
        assert!(text.chars().count() <= HIT_TEXT, "{}", text.chars().count());
        assert!(!text.chars().any(|c| c.is_control() || is_invisible(c)), "{text:?}");
        assert!(text.starts_with("first second"));
    }
    assert_eq!(h.at, 0, "a date before 1970 is none");
    let Some(Sender::User { id, .. }) = &h.actor else { panic!("{:?}", h.actor) };
    assert!(id.chars().count() <= 2_048 && !id.chars().any(char::is_control));
    // Dates: a number, a string of digits, a float, an absurd one.
    let at = |v: Value| found(vec![json!({"attributes": {"conversation": "abc123", "messageId": "5", "timestamp": v}})]).hits[0].at;
    assert_eq!((at(json!("1793000000")), at(json!(1_793_000_000)), at(json!(1e30)), at(json!("1e30")), at(json!("junk"))), (AT, AT, 0, 0, 0));
    assert!(at(json!(i64::MAX)) > 0 && at(json!(i64::MAX)) < i64::MAX);
    assert_eq!(at(Value::Null), 0);
}

#[test]
fn a_server_without_the_provider_says_so() {
    let server = serving(vec![hit("abc123", 1, "budget")]);
    server.set_search_missing(true);
    assert_eq!(signed_in(&server).talk_search("budget", None, None).unwrap(), None);
    assert_eq!(signed_in(&server).talk_search("budget", Some("abc123"), None).unwrap(), None);
    // The worker says why, each time, and goes on as before.
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    h.server().set_search_missing(true);
    for ask in [3, 4] {
        h.job(Job::Search { account: ACCOUNT.into(), ask, term: "budget".into(), here: None, cursor: None });
        let events = h.take();
        let Some(Event::Found { ask: got, hits, cursor, error, .. }) = events.iter().find(|e| matches!(e, Event::Found { .. })) else {
            panic!("{events:?}")
        };
        assert_eq!((*got, hits.len(), cursor.clone(), error.as_deref()), (ask, 0, None, Some(SEARCH_MISSING)));
        assert!(!events.iter().any(|e| matches!(e, Event::Status { .. })), "no failure is reported for it: {events:?}");
    }
    // Back: it works again.
    h.server().set_search_missing(false);
    h.server().add_hit(hit("abc123", 1, "budget"));
    h.job(Job::Search { account: ACCOUNT.into(), ask: 5, term: "budget".into(), here: None, cursor: None });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Found { ask: 5, hits, error: None, .. } if hits.len() == 1)), "{events:?}");
}

#[test]
fn the_worker_answers_with_the_hits_and_the_cursor_of_its_page() {
    let mut h = harness(vec![]);
    for i in 1..=25 {
        h.server().add_hit(hit("abc123", i, "budget"));
    }
    h.settle();
    h.take();
    h.job(Job::Search { account: ACCOUNT.into(), ask: 9, term: "budget".into(), here: Some("abc123".into()), cursor: None });
    let events = h.take();
    let Some(Event::Found { hits, cursor, error: None, .. }) = events.iter().find(|e| matches!(e, Event::Found { ask: 9, .. })) else {
        panic!("{events:?}")
    };
    assert_eq!((hits.len(), cursor.as_deref()), (20, Some("20")));
    assert_eq!(
        hits[0],
        TalkHit {
            token: "abc123".into(),
            message: 1,
            title: "Budget".into(),
            line: "budget".into(),
            actor: hits[0].actor.clone(),
            at: AT,
            expires: None
        }
    );
    h.job(Job::Search { account: ACCOUNT.into(), ask: 10, term: "budget".into(), here: Some("abc123".into()), cursor: Some("20".into()) });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Found { ask: 10, hits, cursor: None, .. } if hits.len() == 5)), "{events:?}");
    assert_eq!(h.routes_matching("search/providers"), [CURRENT, CURRENT]);
}

#[test]
fn a_search_changes_nothing_on_the_server() {
    let server = serving(vec![hit("abc123", 1, "budget"), hit("abc123", 2, "budget")]);
    let n = signed_in(&server);
    n.talk_search("budget", None, None).unwrap();
    n.talk_search("budget", Some("abc123"), None).unwrap();
    n.talk_search("budget", None, Some("1")).unwrap();
    server.set_search_missing(true);
    n.talk_search("budget", None, None).unwrap();
    let calls = server.calls();
    assert_eq!(calls.len(), 4);
    assert!(calls.iter().all(|c| c.method == "GET"), "{:?}", server.routes());
    // The worker, too: what it sent for the search is only reads, and no read marker moved.
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    h.job(Job::Search { account: ACCOUNT.into(), ask: 1, term: "budget".into(), here: None, cursor: None });
    h.job(Job::Search { account: ACCOUNT.into(), ask: 2, term: "budget".into(), here: Some("abc123".into()), cursor: None });
    let routes = h.routes_matching("search/providers");
    assert_eq!(routes.len(), 2);
    assert!(routes.iter().all(|r| r.starts_with("GET ")), "{routes:?}");
    assert!(h.server().calls().iter().all(|c| !c.target.contains("search/providers") || !c.target.contains("setReadMarker")));
    let after = h.server().calls().into_iter().skip_while(|c| !c.target.contains("search/providers")).collect::<Vec<_>>();
    assert!(after.iter().all(|c| c.method == "GET"), "{after:?}");
}

#[test]
fn a_short_term_is_refused_before_any_request() {
    let server = serving(vec![hit("abc123", 1, "budget")]);
    let n = signed_in(&server);
    let too_long = "a".repeat(SEARCH_MAX + 1);
    for term in ["", "a", " a ", "   ", too_long.as_str(), "ab\ncd", "ab\u{0}"] {
        assert!(n.talk_search(term, None, None).is_err(), "{term:?}");
    }
    for here in ["../x", "", "a b", "é"] {
        assert!(n.talk_search("budget", Some(here), None).is_err(), "{here:?}");
    }
    for cursor in ["", "a b", "../x", &"1".repeat(CURSOR_MAX + 1)] {
        assert!(n.talk_search("budget", None, Some(cursor)).is_err(), "{cursor:?}");
    }
    assert!(server.calls().is_empty());
    assert!(!valid_token("../x"));
    // Through the worker: said, not sent, and nothing slowed down.
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    let before = h.calls();
    h.job(Job::Search { account: ACCOUNT.into(), ask: 1, term: "a".into(), here: None, cursor: None });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Found { ask: 1, hits, error: Some(_), .. } if hits.is_empty())), "{events:?}");
    assert_eq!(h.calls(), before);
    h.server().add_hit(hit("abc123", 1, "budget"));
    h.job(Job::Search { account: ACCOUNT.into(), ask: 2, term: "budget".into(), here: None, cursor: None });
    assert!(h.take().iter().any(|e| matches!(e, Event::Found { ask: 2, hits, error: None, .. } if hits.len() == 1)));
}

#[test]
fn offline_a_search_says_nextcloud_cant_be_reached() {
    let mut h = harness(vec![]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    let before = h.calls();
    h.job(Job::Search { account: ACCOUNT.into(), ask: 1, term: "budget".into(), here: None, cursor: None });
    let events = h.take();
    assert!(
        events.iter().any(|e| matches!(e, Event::Found { ask: 1, error: Some(why), .. } if why == "Nextcloud can't be reached right now")),
        "{events:?}"
    );
    assert_eq!(h.calls(), before);
}

#[test]
fn a_page_of_results_is_read_for_at_most_a_small_answer() {
    let page = |hits: usize, each: usize| {
        let entries: Vec<Value> = (0..hits)
            .map(|i| entry("abc123", json!(i + 1)))
            .map(|mut e| {
                e["subline"] = json!("s".repeat(each));
                e
            })
            .collect();
        String::from_utf8(wire(Value::Array(entries), Value::Null)).unwrap_or_default()
    };
    // A page of 50 hits with long excerpts (about 2 kB each) is 100 kB: read, and cut to its most.
    let server = serving(vec![]);
    server.data.lock().unwrap().next.push_back((200, page(50, 2_000)));
    let found = signed_in(&server).talk_search("budget", None, None).unwrap().unwrap();
    assert_eq!(found.hits.len(), MAX_HITS);
    // 8 MB of hits are not read into memory to be cut.
    let server = serving(vec![]);
    server.data.lock().unwrap().next.push_back((200, page(10, 100_000)));
    assert!(signed_in(&server).talk_search("budget", None, None).is_err());
}

#[test]
fn the_fuzz_seeds_of_the_search_hold_what_they_were_written_for() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/talk_search");
    let page = hits_of(&std::fs::read(dir.join("one_page")).unwrap()).unwrap();
    assert_eq!((page.hits.len(), page.cursor.as_deref()), (2, Some("20")));
    // The last page has no cursor; its second hit has no attributes, so the address says what it is.
    let last = hits_of(&std::fs::read(dir.join("last_page_without_cursor")).unwrap()).unwrap();
    assert_eq!((last.hits.len(), last.cursor), (2, None));
    assert!(matches!(last.hits[0].actor, Some(Sender::Federated { .. })));
    assert_eq!((last.hits[1].token.as_str(), last.hits[1].message), ("xyz789", 9));
}
