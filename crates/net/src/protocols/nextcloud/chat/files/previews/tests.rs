// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The previews of shared images over the fake server: what is asked, what comes, what is
//! refused and never asked again, and what is never asked at all.

use std::sync::Arc;
use std::time::Duration;

use quatrelle_model::pim::talk::{Event, Job, PREVIEW_MAX, PreviewAnswer};
use quatrelle_store::Store;

use super::super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness_with};
use super::preview_kind;
use crate::fake_nextcloud::{self, Chat, ChatRoom, Data, FakePreview};

/// What a PNG starts with, then filler: the worker looks at the first bytes only.
fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[7u8; 300]);
    bytes
}

fn with_previews(previews: &[(&str, FakePreview)]) -> Harness {
    let server = Arc::new(fake_nextcloud::serve(Data {
        chat: Chat { caps: true, rooms: vec![ChatRoom::new("abc123", "Budget", 2)], ..Chat::default() },
        ..Data::default()
    }));
    {
        let mut data = server.data.lock().unwrap();
        for (id, preview) in previews {
            data.dav.previews.insert((*id).to_string(), preview.clone());
        }
    }
    let connect = connecting(&server);
    let base = server.base.clone();
    let mut h = harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana");
    h.settle();
    h.take();
    h
}

fn ask(h: &mut Harness, file: &str) {
    h.job(Job::Preview { account: ACCOUNT.into(), room: "abc123".into(), file: file.into() });
}

fn answer_of(h: &mut Harness, file: &str) -> PreviewAnswer {
    let want = file.to_string();
    match h.hear_until(|e| matches!(e, Event::Preview { file, .. } if *file == want)) {
        Event::Preview { answer, .. } => answer,
        other => panic!("{other:?}"),
    }
}

fn requests(h: &Harness) -> usize {
    h.routes_matching("/index.php/core/preview").len()
}

#[test]
fn the_preview_of_a_file_of_the_server_arrives_asked_with_the_accounts_own_sign_in() {
    let mut h = with_previews(&[("42", FakePreview::found("image/png", png()))]);
    ask(&mut h, "42");
    assert_eq!(answer_of(&mut h, "42"), PreviewAnswer::Bytes { bytes: png() });
    let calls = h.server().calls();
    let call = calls.iter().find(|c| c.target.starts_with("/index.php/core/preview")).expect("the request");
    assert_eq!(call.route(), "GET /index.php/core/preview");
    assert!(call.target.contains("fileId=42") && call.target.contains("x=480") && call.target.contains("y=480") && call.target.contains("a=1"));
    assert!(call.shows(crate::fake_nextcloud::LOGIN, crate::fake_nextcloud::APP_PASSWORD), "the account's own sign-in");
}

#[test]
fn a_number_that_is_not_one_is_refused_without_a_request() {
    let mut h = with_previews(&[("42", FakePreview::found("image/png", png()))]);
    let before = requests(&h);
    for bad in ["", "../x", "42/../7", "4 2", "42a", "-1", "12345678901234567890"] {
        ask(&mut h, bad);
        assert_eq!(answer_of(&mut h, bad), PreviewAnswer::Refused, "{bad:?}");
    }
    // A room that is not a token is no better.
    h.job(Job::Preview { account: ACCOUNT.into(), room: "../x".into(), file: "42".into() });
    assert!(h.take().iter().any(|e| matches!(e, Event::Preview { answer: PreviewAnswer::Refused, .. })));
    assert_eq!(requests(&h), before);
}

#[test]
fn a_preview_refused_is_not_asked_again() {
    let mut h = with_previews(&[]);
    ask(&mut h, "9");
    assert_eq!(answer_of(&mut h, "9"), PreviewAnswer::Refused);
    assert_eq!(requests(&h), 1);
    // Asked again: refused at once, from what the worker remembers.
    ask(&mut h, "9");
    assert_eq!(answer_of(&mut h, "9"), PreviewAnswer::Refused);
    assert_eq!(requests(&h), 1, "no second request for that file");
}

#[test]
fn an_answer_past_two_mebibytes_or_of_another_kind_is_refused_and_not_asked_again() {
    let big = {
        let mut b = png();
        b.resize(PREVIEW_MAX + 1, 0);
        b
    };
    let mut h = with_previews(&[
        ("1", FakePreview::found("image/png", big)),
        ("2", FakePreview::found("image/png", b"<html>not an image</html>".to_vec())),
        ("3", FakePreview::found("text/html", b"<html>not an image</html>".to_vec())),
        ("4", FakePreview::found("image/png", png())),
    ]);
    for file in ["1", "2", "3"] {
        ask(&mut h, file);
        assert_eq!(answer_of(&mut h, file), PreviewAnswer::Refused, "{file}");
        ask(&mut h, file);
        assert_eq!(answer_of(&mut h, file), PreviewAnswer::Refused, "{file} again");
    }
    assert_eq!(requests(&h), 3, "one request for each file, none again");
    // A preview of exactly the cap is taken.
    let mut full = png();
    full.resize(PREVIEW_MAX, 0);
    h.server().data.lock().unwrap().dav.previews.insert("5".into(), FakePreview::found("image/png", full.clone()));
    ask(&mut h, "5");
    assert_eq!(answer_of(&mut h, "5"), PreviewAnswer::Bytes { bytes: full });
    // The first bytes say what it is, not the header.
    h.server().data.lock().unwrap().dav.previews.insert("6".into(), FakePreview::found("application/octet-stream", png()));
    ask(&mut h, "6");
    assert_eq!(answer_of(&mut h, "6"), PreviewAnswer::Bytes { bytes: png() });
}

#[test]
fn a_redirect_is_not_followed_not_even_to_another_origin() {
    let elsewhere = Arc::new(fake_nextcloud::serve(Data::default()));
    elsewhere.data.lock().unwrap().dav.previews.insert("42".into(), FakePreview::found("image/png", png()));
    let to = format!("{}/index.php/core/preview?fileId=42", elsewhere.base);
    let mut h = with_previews(&[("42", FakePreview::redirect(&to))]);
    ask(&mut h, "42");
    assert_eq!(answer_of(&mut h, "42"), PreviewAnswer::Refused);
    assert_eq!(requests(&h), 1);
    assert!(elsewhere.calls().is_empty(), "nothing reached the other origin");
}

#[test]
fn nothing_is_asked_while_the_server_is_out_of_reach_and_it_is_asked_again_later() {
    let mut h = with_previews(&[("42", FakePreview::found("image/png", png()))]);
    h.w.set_offline(true);
    h.take();
    ask(&mut h, "42");
    assert!(h.take().iter().any(|e| matches!(e, Event::Preview { answer: PreviewAnswer::Later, .. })));
    assert_eq!(requests(&h), 0);
    // Back online: it can be asked, and is not remembered as refused.
    h.w.set_offline(false);
    ask(&mut h, "42");
    assert_eq!(answer_of(&mut h, "42"), PreviewAnswer::Bytes { bytes: png() });
}

#[test]
fn at_most_two_previews_run_at_once_and_the_rest_wait_their_turn() {
    let all: Vec<(String, FakePreview)> = (1..=6).map(|i| (i.to_string(), FakePreview::found("image/png", png()))).collect();
    let previews: Vec<(&str, FakePreview)> = all.iter().map(|(i, p)| (i.as_str(), p.clone())).collect();
    let mut h = with_previews(&previews);
    for i in 1..=6 {
        ask(&mut h, &i.to_string());
    }
    // Nothing is heard yet: two are under way, four wait, and a file asked twice is one.
    assert_eq!((h.w.previews.running.len(), h.w.previews.queue.len()), (2, 4));
    ask(&mut h, "6");
    assert_eq!(h.w.previews.queue.len(), 4);
    for i in 1..=6 {
        assert_eq!(answer_of(&mut h, &i.to_string()), PreviewAnswer::Bytes { bytes: png() });
        assert!(h.w.previews.running.len() <= 2);
    }
    h.hear_all(Duration::from_millis(50));
    assert_eq!(requests(&h), 6);
    assert!(h.w.previews.running.is_empty() && h.w.previews.queue.is_empty());
}

#[test]
fn the_kind_of_an_image_is_read_from_its_first_bytes() {
    assert_eq!(preview_kind(b"\x89PNG\r\n\x1a\n...."), Some("png"));
    assert_eq!(preview_kind(b"\xFF\xD8\xFF\xE0...."), Some("jpeg"));
    assert_eq!(preview_kind(b"GIF89a...."), Some("gif"));
    assert_eq!(preview_kind(b"GIF87a"), Some("gif"));
    assert_eq!(preview_kind(b"RIFF\x10\x00\x00\x00WEBPVP8 "), Some("webp"));
    assert_eq!(preview_kind(b"RIFF\x10\x00\x00\x00WAVEfmt "), None);
    assert_eq!(preview_kind(b"RIFF"), None);
    assert_eq!(preview_kind(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
    assert_eq!(preview_kind(b""), None);
}
