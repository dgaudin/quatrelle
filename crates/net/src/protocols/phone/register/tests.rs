// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the registration, a message at a time: what is answered to what a server says, in order
//! or not, and that what may have been registered is always taken back.

use super::*;

const S: fn(u64) -> Duration = Duration::from_secs;

struct Line {
    r: Registration,
    sent: Vec<Message>,
    found: Vec<Found>,
}

impl Line {
    fn new() -> Line {
        Line::with(None)
    }

    fn with(device: Option<&str>) -> Line {
        let phone = Phone {
            host: "cucm.example".into(),
            line: "2001".into(),
            user: "quatrelle-test".into(),
            password: Sealed::new(b"s3cret"),
            device: device.map(str::to_string),
        };
        let mut n = 0;
        let fresh = move || {
            n += 1;
            format!("word{n}")
        };
        let r = Registration::new(phone, "192.0.2.7:49152", S(0), Box::new(fresh));
        let mut l = Line { r, sent: Vec::new(), found: Vec::new() };
        l.gather();
        l
    }

    fn gather(&mut self) {
        let mut reader = Reader::default();
        reader.push(&self.r.outgoing());
        while let Some(m) = reader.next().unwrap() {
            self.sent.push(m);
        }
        self.found.extend(self.r.found());
    }

    fn last(&self) -> &Message {
        self.sent.last().unwrap()
    }

    /// The last registration sent.
    fn asked(&self) -> &Message {
        self.sent.iter().rfind(|m| matches!(&m.start, Start::Request { .. })).unwrap()
    }

    /// The server's answer to the last registration sent.
    fn answer(&self, status: u16, reason: &str) -> Message {
        let asked = self.asked();
        let mut m = Message { start: Start::Response { status, reason: reason.into() }, headers: Vec::new(), body: Vec::new() };
        for name in ["Via", "From", "To", "Call-ID", "CSeq"] {
            m = m.with(name, asked.only(name).unwrap());
        }
        m
    }

    fn says(&mut self, m: Message, at: u64) {
        self.r.receive(&m.write(), S(at));
        self.gather();
    }

    fn challenge(&self, nonce: &str, more: &str) -> Message {
        self.answer(401, "Unauthorized").with("WWW-Authenticate", format!("Digest realm=\"ccmsipline\", nonce=\"{nonce}\", algorithm=MD5{more}"))
    }

    fn accepted(&self, secs: u32) -> Message {
        let contact = self.asked().only("Contact").unwrap();
        self.answer(200, "OK").with("Contact", format!("{contact};expires={secs}"))
    }

    /// Registered, at one second.
    fn registered(device: Option<&str>) -> Line {
        let mut l = Line::with(device);
        l.says(l.challenge("n1", ""), 1);
        l.says(l.accepted(120), 1);
        l
    }

    fn tick(&mut self, at: u64) {
        self.r.tick(S(at));
        self.gather();
    }

    /// Taken back as it should be: whether the last registration is one of no time, for the same
    /// contact and call.
    fn leaves(&self) -> bool {
        let (first, last) = (&self.sent[0], self.asked());
        last.only("Expires") == Some("0")
            && last.only("Contact") == first.only("Contact")
            && last.only("Call-ID") == first.only("Call-ID")
            && last.cseq().unwrap().0 > first.cseq().unwrap().0
    }
}

#[test]
fn a_phone_registers_listens_and_leaves() {
    let mut l = Line::new();
    let first = &l.sent[0];
    assert_eq!(first.start, Start::Request { method: "REGISTER".into(), uri: "sip:cucm.example".into() });
    assert_eq!(first.only("To"), Some("<sip:2001@cucm.example>"));
    assert_eq!(first.only("Contact"), Some("<sip:2001@192.0.2.7:49152;transport=tls>"));
    assert_eq!((first.only("Expires"), first.only("Authorization")), (Some("120"), None), "nothing of the password before it's asked for");
    l.says(l.challenge("n1", ""), 1);
    let auth = l.last().only("Authorization").unwrap();
    assert!(auth.contains("username=\"quatrelle-test\"") && auth.contains("uri=\"sip:cucm.example\"") && !auth.contains("s3cret"), "{auth}");
    l.says(l.answer(100, "Trying"), 1);
    l.says(l.accepted(120), 2);
    assert_eq!(l.found, [Found::Challenged { qop: false }, Found::Registered { secs: Some(120), ours: true, took: S(2) }]);
    l.tick(13);
    assert_eq!(l.sent.len(), 2, "it listens");
    l.tick(14);
    assert!(l.leaves() && !l.r.over());
    l.says(l.challenge("n2", ",qop=\"auth\""), 14);
    assert!(l.leaves() && l.last().only("Authorization").unwrap().contains("qop=auth"));
    l.says(l.answer(200, "OK"), 15);
    assert_eq!(l.found.last(), Some(&Found::Left));
    assert!(l.r.over() && !l.r.held());
}

#[test]
fn the_device_is_named_only_when_given() {
    let l = Line::with(Some("02AABBCCDDEE"));
    let contact = l.sent[0].only("Contact").unwrap();
    assert!(contact.ends_with(";+sip.instance=\"<urn:uuid:00000000-0000-0000-0000-02aabbccddee>\""), "{contact}");
    assert!(!Line::new().sent[0].only("Contact").unwrap().contains("instance"));
    let mut l = Line::registered(Some("02AABBCCDDEE"));
    assert!(l.found.contains(&Found::Registered { secs: Some(120), ours: true, took: S(1) }), "{:?}", l.found);
    l.tick(20);
    assert!(l.leaves(), "the contact taken back is the same, name included");
}

#[test]
fn a_password_refused_is_told_from_a_nonce_too_old() {
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.says(l.challenge("n2", ", stale=true"), 1);
    assert!(l.last().only("Authorization").unwrap().contains("nonce=\"n2\""));
    l.says(l.challenge("n3", ""), 2);
    assert!(matches!(l.found.last(), Some(Found::Password(r)) if r.status == 401));
    assert!(l.r.over() && !l.r.held() && l.sent.len() == 3);
    // Too old, and the same one again: it would never end.
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.says(l.challenge("n1", ", stale=true"), 1);
    assert!(matches!(l.found.last(), Some(Found::Password(_))));
}

#[test]
fn challenges_are_counted_and_one_is_kept_for_leaving() {
    let mut l = Line::new();
    for n in 1..=5 {
        l.says(l.challenge(&format!("n{n}"), ", stale=true"), 1);
    }
    assert_eq!(l.found.last(), Some(&Found::Challenges));
    assert_eq!(l.sent.len(), 1 + 4);
    let mut l = Line::new();
    for n in 1..=4 {
        l.says(l.challenge(&format!("n{n}"), ", stale=true"), 1);
    }
    l.says(l.accepted(120), 1);
    l.tick(30);
    l.says(l.challenge("n5", ""), 30);
    l.says(l.answer(200, "OK"), 30);
    assert_eq!(l.found.last(), Some(&Found::Left));
}

#[test]
fn a_challenge_is_answered_for_the_first_realm_and_our_address_only() {
    let mut l = Line::new();
    l.says(l.challenge("n1", ", domain=\"sip:evil.example\""), 1);
    assert!(
        l.last().only("Authorization").unwrap().contains("uri=\"sip:cucm.example\"") && !l.last().only("Authorization").unwrap().contains("evil")
    );
    l.says(l.answer(401, "Unauthorized").with("WWW-Authenticate", "Digest realm=\"other\", nonce=\"n2\", stale=true"), 1);
    assert_eq!((l.found.last(), l.sent.len()), (Some(&Found::Realm), 2));
    let mut l = Line::new();
    l.says(l.answer(401, "Unauthorized").with("WWW-Authenticate", "Basic realm=\"x\""), 1);
    assert_eq!((l.found.last(), l.sent.len()), (Some(&Found::Unanswerable(Unanswerable::NotDigest)), 1));
    // A proxy's own challenge isn't the CUCM's.
    let mut l = Line::new();
    l.says(l.answer(407, "Proxy Authentication Required").with("Proxy-Authenticate", "Digest realm=\"x\", nonce=\"n\""), 1);
    assert!(matches!(l.found.last(), Some(Found::Refused(r)) if r.status == 407) && l.sent.len() == 1);
}

#[test]
fn an_answer_to_something_else_is_left_alone() {
    let mut l = Line::new();
    let good = l.challenge("n1", "");
    let changed = |name: &str, value: &str| {
        let mut m = good.clone();
        m.headers.iter_mut().filter(|(n, _)| n == name).for_each(|(_, v)| *v = value.into());
        m
    };
    let strays = [
        changed("Via", "SIP/2.0/TLS 192.0.2.7:49152;branch=z9hG4bKother"),
        changed("Via", "SIP/2.0/TLS 192.0.2.7:49152"),
        changed("Call-ID", "other"),
        changed("CSeq", "2 REGISTER"),
        changed("CSeq", "1 INVITE"),
        good.clone().with("CSeq", "1 REGISTER"),
        good.clone().with("Call-ID", "other"),
    ];
    for m in strays {
        l.says(m, 1);
    }
    assert!(l.sent.len() == 1 && l.found.is_empty(), "{:?}", l.found);
    l.says(good.clone(), 1);
    assert_eq!(l.sent.len(), 2);
    l.says(good, 1);
    assert_eq!(l.sent.len(), 2, "an answer said twice is answered once");
}

#[test]
fn a_registration_too_short_is_asked_for_once_more() {
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.says(l.answer(423, "Interval Too Brief").with("Min-Expires", "600"), 1);
    assert_eq!((l.found.last(), l.last().only("Expires")), (Some(&Found::Longer(600)), Some("600")));
    l.says(l.answer(423, "Interval Too Brief").with("Min-Expires", "900"), 1);
    assert!(matches!(l.found.last(), Some(Found::Refused(r)) if r.status == 423));
    for bad in ["4294967295", "3601", "0", "120", "x", ""] {
        let mut l = Line::new();
        l.says(l.answer(423, "Interval Too Brief").with("Min-Expires", bad), 1);
        assert!(matches!(l.found.last(), Some(Found::Refused(_))) && l.sent.len() == 1, "{bad}");
    }
}

#[test]
fn a_redirection_is_said_and_not_followed() {
    let mut l = Line::new();
    l.says(l.answer(302, "Moved Temporarily").with("Contact", "<sip:evil.example>"), 1);
    assert_eq!((l.found.as_slice(), l.sent.len()), (&[Found::Elsewhere(302)][..], 1));
    assert!(l.r.over() && !l.r.held());
}

#[test]
fn a_refusal_keeps_the_warnings_text_without_who_says_it() {
    let mut l = Line::new();
    let m = l
        .answer(404, "Not Found")
        .with("Warning", "399 cucm-pub \"Unable to find device/user in database\", 399 x \"a \\\"b\\\", c\"")
        .with("Warning", "not one");
    l.says(m, 1);
    let warnings = vec![("399".to_string(), "Unable to find device/user in database".to_string()), ("399".into(), "a \"b\", c".into())];
    assert_eq!(l.found, [Found::Refused(Refusal { status: 404, reason: "Not Found".into(), warnings })]);
}

fn request(method: &str, more: &[(&str, &str)]) -> Message {
    let mut m = Message::request(method, "sip:2001@192.0.2.7:49152")
        .with("Via", "SIP/2.0/TLS 192.0.2.1:5061;branch=z9hG4bKs1")
        .with("Via", "SIP/2.0/TLS 192.0.2.2;branch=z9hG4bKs0")
        .with("From", "<sip:2002@192.0.2.1>;tag=9")
        .with("To", "<sip:2001@192.0.2.7>")
        .with("Call-ID", "theirs")
        .with("CSeq", format!("101 {method}"));
    for (n, v) in more {
        m = m.with(n, *v);
    }
    m
}

#[test]
fn what_the_server_asks_is_answered_and_nothing_done() {
    let mut l = Line::registered(None);
    let cases: [(&str, &[(&str, &str)], u16, Request); 9] = [
        ("OPTIONS", &[], 200, Request::Options),
        ("NOTIFY", &[("Event", "message-summary;id=1")], 200, Request::MessageWaiting),
        ("NOTIFY", &[("Event", "service-control")], 489, Request::Other),
        ("NOTIFY", &[], 489, Request::Other),
        ("INVITE", &[], 486, Request::Call),
        ("REFER", &[("Refer-To", "<sip:evil.example>")], 603, Request::Transfer),
        ("BYE", &[], 405, Request::Other),
        ("SUBSCRIBE", &[], 405, Request::Other),
        ("WHATEVER", &[], 501, Request::Other),
    ];
    for (method, more, status, asked) in cases {
        let before = l.sent.len();
        l.says(request(method, more), 2);
        assert_eq!(l.sent.len(), before + 1, "{method}");
        let a = l.last();
        assert!(matches!(&a.start, Start::Response { status: s, .. } if *s == status), "{method}: {:?}", a.start);
        assert_eq!(a.all("Via").count(), 2);
        assert_eq!((a.only("Call-ID"), a.cseq()), (Some("theirs"), Some((101, method))));
        assert!(param(a.only("To").unwrap(), "tag").is_some());
        assert!(l.found.contains(&Found::Asked(asked)));
    }
    let before = l.sent.len();
    l.says(request("ACK", &[]), 2);
    l.says(Message::request("OPTIONS", "sip:x"), 2);
    assert_eq!(l.sent.len(), before, "neither the end of a refusal nor what says nobody is answered");
}

#[test]
fn it_listens_no_longer_than_half_of_what_it_was_given() {
    let mut l = Line::new();
    l.says(l.accepted(6), 1);
    l.tick(4);
    assert!(l.leaves());
}

#[test]
fn silence_ends_it_and_what_may_have_been_heard_is_taken_back() {
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.tick(20);
    assert_eq!(l.sent.len(), 2);
    l.tick(21);
    assert_eq!(l.found.last(), Some(&Found::Silent));
    assert!(l.leaves());
    l.tick(29);
    assert!(l.r.over() && l.r.held(), "nobody knows: another connection may take it back");
    l.r.again("192.0.2.7:49153", S(30));
    l.gather();
    assert!(l.leaves() && l.last().only("Via").unwrap().contains(":49153;"));
    l.says(l.answer(200, "OK"), 30);
    assert_eq!(l.found.last(), Some(&Found::Left));
    // Challenged for ever so slowly, it ends all the same.
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 19);
    l.says(l.challenge("n2", ", stale=true"), 38);
    l.says(l.challenge("n3", ", stale=true"), 57);
    l.says(l.challenge("n4", ", stale=true"), 76);
    l.tick(90);
    assert!(l.leaves());
}

#[test]
fn a_connection_cut_owes_what_was_registered_and_nothing_else() {
    let mut l = Line::registered(None);
    l.r.closed();
    l.gather();
    assert!(l.found.last() == Some(&Found::Closed) && l.r.held());
    let mut l = Line::new();
    l.r.closed();
    assert!(!l.r.held(), "without a password nobody is registered");
    let mut l = Line::registered(None);
    l.r.receive(b"garbage\r\n\r\n", S(2));
    l.gather();
    assert!(l.found.last() == Some(&Found::Unreadable) && l.r.held());
}

#[test]
fn stopping_takes_back_what_was_registered() {
    let mut l = Line::registered(None);
    l.r.stop(S(2));
    l.gather();
    assert!(l.leaves());
    // Before the answer: it is waited for a little.
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.r.stop(S(1));
    l.gather();
    assert_eq!(l.sent.len(), 2);
    l.says(l.accepted(120), 2);
    assert!(l.leaves());
    let mut l = Line::new();
    l.says(l.challenge("n1", ""), 1);
    l.r.stop(S(1));
    l.tick(4);
    assert!(l.leaves() && !l.found.contains(&Found::Silent));
    // Before the password: nothing to take back, and it isn't given.
    let mut l = Line::new();
    l.r.stop(S(1));
    l.says(l.challenge("n1", ""), 1);
    assert!(l.r.over() && !l.r.held() && l.sent.len() == 1);
}

#[test]
fn a_flood_ends_it_with_the_registration_taken_back() {
    let mut l = Line::registered(None);
    let mut n = 2;
    while !l.leaves() {
        l.says(request("OPTIONS", &[]), 2);
        n += 1;
        assert!(n <= MESSAGES_BEFORE_LEAVING);
    }
    assert_eq!(l.found.last(), Some(&Found::Enough));
    for _ in 0..100 {
        l.says(request("OPTIONS", &[]), 2);
    }
    assert!(l.r.over() && l.sent.len() <= MESSAGES_MAX + 5);
}

/// What ended the first connection, too many messages or challenges, isn't counted against the one
/// that takes the registration back.
#[test]
fn another_connection_has_messages_and_a_challenge_of_its_own() {
    let mut flooded = Line::registered(None);
    for _ in 0..MESSAGES_MAX {
        flooded.says(request("OPTIONS", &[]), 2);
    }
    let mut challenged = Line::new();
    for n in 1..=4 {
        challenged.says(challenged.challenge(&format!("n{n}"), ", stale=true"), 1);
    }
    challenged.says(challenged.accepted(120), 1);
    challenged.tick(30);
    challenged.says(challenged.challenge("n5", ""), 30);
    challenged.r.closed();
    for mut l in [flooded, challenged] {
        assert!(l.r.over() && l.r.held());
        l.r.again("192.0.2.7:49153", S(31));
        l.gather();
        l.says(l.challenge("n6", ""), 31);
        assert!(l.leaves() && l.last().only("Authorization").is_some_and(|a| a.contains("nonce=\"n6\"")), "{:?}", l.found);
        l.says(l.answer(200, "OK"), 31);
        assert_eq!(l.found.last(), Some(&Found::Left));
        assert!(!l.r.held());
    }
}

#[test]
fn a_leaving_refused_is_said() {
    let mut l = Line::registered(None);
    l.tick(20);
    l.says(l.answer(500, "Server Internal Error"), 20);
    assert_eq!(l.found.last(), Some(&Found::NotLeft));
    assert!(l.r.over() && !l.r.held());
}
