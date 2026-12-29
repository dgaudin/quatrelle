// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The images shown with their messages.

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::webex::WEBEX_PICTURE_MAX;

use super::*;
use crate::http::tests::{credentials_seen, serve};

const PNG: &[u8] = b"\x89PNG";

/// An account whose space s0, open, has the image `plan`, its name and size known; nothing goes to the
/// disk.
fn looking(name: &str) -> (Harness, PathBuf) {
    let dir = folder(name);
    let mut h = sharing(&dir);
    named_as(&h, "roof.png", "image/png", 4);
    h.open("s0", true);
    h.settle();
    h.told();
    (h, dir)
}

fn named_as(h: &Harness, name: &str, mime: &str, size: u64) {
    let head = |k: &str, v: &str| (k.to_string(), v.to_string());
    let said = vec![
        head("Content-Disposition", &format!("attachment; filename=\"{name}\"")),
        head("Content-Type", mime),
        head("Content-Length", &size.to_string()),
    ];
    h.fake(|c| c.file = (200, said));
}

impl Harness {
    fn looks(&mut self) {
        self.job(Job::Preview { chat: space_id("s0"), message: message_id("roof"), attachment: file_id("plan") });
    }

    /// The image looked at, and what came of it.
    fn sees(&mut self) -> PreviewAnswer {
        self.told();
        self.looks();
        self.answers()
    }

    fn answers(&mut self) -> PreviewAnswer {
        for _ in 0..500 {
            if let Some(a) = answers(&self.told()).pop() {
                return a;
            }
            if self.w.files.on_its_way() {
                let news = self.hears();
                self.w.hear(news);
            } else {
                self.during(1);
            }
        }
        panic!("it was never answered");
    }

    fn fetched(&self) -> usize {
        self.asked_of_files().iter().filter(|c| c.starts_with("GET ")).count()
    }
}

fn answers(told: &[Event]) -> Vec<PreviewAnswer> {
    told.iter().filter_map(|e| if let Event::Preview { answer, .. } = e { Some(answer.clone()) } else { None }).collect()
}

/// Handed over as it came, in memory: nothing of it on the disk. Asked twice at once, it goes once.
#[test]
fn an_image_comes_in_memory() {
    let (mut h, dir) = looking("pictures-memory");
    h.fake(|c| c.gets = vec![Got::new(200, &[("Content-Type", "image/png")], PNG)]);
    h.looks();
    h.looks();
    assert_eq!(h.answers(), PreviewAnswer::Bytes { bytes: PNG.to_vec() });
    h.during(5);
    assert_eq!((h.fetched(), answers(&h.told()).len(), within(&dir)), (1, 0, vec![]));
    assert_eq!(h.sees(), PreviewAnswer::Bytes { bytes: PNG.to_vec() }, "asked again when the window let it go");
}

/// What the antivirus stopped, or couldn't look into, isn't shown, nor asked for in spite of it; one it is
/// at is waited for, not for ever.
#[test]
fn what_the_antivirus_says_is_heeded() {
    let (mut h, _) = looking("pictures-antivirus");
    for status in [410, 428, 403, 404] {
        h.fake(|c| c.gets = vec![Got::new(status, &[], b"")]);
        assert_eq!(h.sees(), PreviewAnswer::Refused, "{status}");
    }
    assert!(!h.asked_of_files().iter().any(|c| c.contains('?')), "{:?}", h.asked_of_files());
    let checking = || Got::new(423, &[("Retry-After", "5")], b"");
    h.fake(|c| c.gets = vec![checking(), Got::new(200, &[], PNG)]);
    assert_eq!(h.sees(), PreviewAnswer::Bytes { bytes: PNG.to_vec() });
    let before = h.fetched();
    h.fake(|c| c.gets = vec![checking()]);
    assert_eq!((h.sees(), h.fetched() - before), (PreviewAnswer::Refused, 4));
}

/// Hostile: more bytes than an image may have, whatever was said of them, is let go; so is a file that
/// isn't an image, or that is said too large, before anything is asked.
#[test]
fn an_image_is_bounded() {
    let (mut h, _) = looking("pictures-bounded");
    h.fake(|c| c.gets = vec![Got { zeros: Some(WEBEX_PICTURE_MAX + 1), ..Got::new(200, &[], PNG) }]);
    assert_eq!(h.sees(), PreviewAnswer::Refused);
    let before = h.fetched();
    for (name, mime, size) in [("plan.pdf", "application/pdf", 4), ("roof.png", "image/png", WEBEX_PICTURE_MAX + 1)] {
        let mut h = sharing(&folder("pictures-not"));
        named_as(&h, name, mime, size);
        h.open("s0", true);
        h.settle();
        assert_eq!((h.sees(), h.fetched()), (PreviewAnswer::Refused, 0), "{name}");
    }
    assert_eq!(h.fetched(), before);
}

/// Hostile: sent on to another place, the image is asked for there without the sign-in.
#[test]
fn a_redirect_elsewhere_carries_no_token() {
    let (mut h, _) = looking("pictures-redirect");
    let (elsewhere, seen) = serve(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n\x89PNG".to_vec()]);
    let there = format!("{}/image", elsewhere.replace("127.0.0.1", "localhost"));
    h.fake(|c| c.gets = vec![Got::new(302, &[("Location", &there)], b"")]);
    assert_eq!(h.sees(), PreviewAnswer::Bytes { bytes: PNG.to_vec() });
    let seen = seen.join().unwrap();
    assert_eq!((seen.len(), credentials_seen(&seen[0])), (1, (false, false)), "{seen:?}");
}

/// A space left is no longer asked for its images, and one that can't be asked for now is told so.
#[test]
fn only_the_open_spaces_images_are_asked_for() {
    let (mut h, _) = looking("pictures-left");
    h.job(Job::Open { chat: None, focused: true });
    assert_eq!((h.sees(), h.fetched()), (PreviewAnswer::Later, 0));
    h.open("s0", true);
    h.settle();
    h.w.hear(Msg::Offline(true));
    assert_eq!((h.sees(), h.fetched()), (PreviewAnswer::Later, 0));
}

/// They leave room for what is read and written: a minute much used, they wait for the next, and a message
/// goes meanwhile.
#[test]
fn images_leave_room_for_the_rest() {
    let (mut h, _) = looking("pictures-pace");
    h.fake(|c| c.gets = vec![Got::new(200, &[], PNG)]);
    let now = h.w.now();
    (0..36).for_each(|_| h.w.pace.asked(now));
    h.looks();
    h.settle();
    assert_eq!((h.fetched(), h.w.blocked()), (0, None));
    assert_eq!(h.answers(), PreviewAnswer::Bytes { bytes: PNG.to_vec() });
    assert!((h.w.now() - now).as_secs() >= 59);
}

/// One that stops on its way is asked for again, four times in all: its place isn't held for ever.
#[test]
fn an_image_cut_off_is_asked_for_again() {
    let (mut h, _) = looking("pictures-cut");
    let short = || Got::new(200, &[("Content-Length", "10")], b"short");
    h.fake(|c| c.gets = vec![short(), Got::new(200, &[], PNG)]);
    assert_eq!(h.sees(), PreviewAnswer::Bytes { bytes: PNG.to_vec() });
    let before = h.fetched();
    h.fake(|c| c.gets = vec![short()]);
    assert_eq!((h.sees(), h.fetched() - before), (PreviewAnswer::Refused, 4));
}
