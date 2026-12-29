// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the images shared in the open space, asked for as the window shows them.

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::teams::Picture;
use quatrelle_model::pim::webex::WEBEX_PICTURE_MAX;

use super::*;

const ROOF_PNG: &str = "UE5H";

fn file(id: &str, name: &str, size: u64) -> Attachment {
    let mut a = shared(name);
    if let Attachment::Shared { id: own, size: of, path, .. } = &mut a {
        (*own, *of, *path) = (id.into(), Some(size), Some(format!("https://api.example.com/v1/contents/{id}")));
    }
    a
}

/// The space open, with these files in its last message.
fn with(name: &str, files: Vec<Attachment>) -> Session {
    let mut s = writing(name);
    let m = ChatMessage { attachments: files, ..message("TTU", &karim(), "The roof", 9) };
    says(&mut s, Said::Messages { chat: ROOF.into(), messages: vec![m], fresh: true, older: false });
    asked(&mut s);
    s
}

fn preview(s: &mut Session, file: &str) -> Result<Value, CmdError> {
    run(s, "webex.preview", json!({ "file": file }))
}

fn answered(s: &mut Session, answer: PreviewAnswer) {
    says(s, Said::Preview { chat: ROOF.into(), attachment: ROOF_PNG.into(), answer });
}

fn picture() -> Picture {
    Picture::Shared { room: ROOF.into(), file: ROOF_PNG.into() }
}

/// An image of the window is asked for once and handed over once; anything else is refused.
#[test]
fn an_image_of_the_window_is_asked_for_once() {
    let more = WEBEX_PICTURE_MAX + 1;
    let mut s = with("webex-pictures-once", vec![file(ROOF_PNG, "roof.png", 9), file("UERG", "plan.pdf", 9), file("QklH", "big.png", more)]);
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": true}));
    let job = Asked::Preview { chat: ROOF.into(), message: "TTU".into(), attachment: ROOF_PNG.into() };
    assert_eq!(asked(&mut s), [job]);
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": false}));
    for other in ["UERG", "QklH", FILE, "bm8", "", "../x"] {
        assert!(preview(&mut s, other).is_err(), "{other:?}");
    }
    assert!(asked(&mut s).is_empty() && s.webex_chats.preview_asked(&picture()));
    answered(&mut s, PreviewAnswer::Bytes { bytes: vec![1, 2] });
    answered(&mut s, PreviewAnswer::Bytes { bytes: vec![3] });
    assert_eq!(s.webex_chats.take_previews(), [(picture(), vec![1, 2])]);
    // Taken, the window may want it again: it let it go.
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": true}));
    // Longer than an image may be: it isn't one that can be had.
    answered(&mut s, PreviewAnswer::Bytes { bytes: vec![0; usize::try_from(more).unwrap()] });
    assert_eq!((s.webex_chats.take_previews(), s.webex_chats.take_no_previews()), (vec![], vec![picture()]));
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": false}), "a refusal stays");
    done(s);
}

/// Not while Webex can't be reached; what couldn't be asked is asked again once it can. A space left
/// forgets its own: an answer that comes late is let go.
#[test]
fn an_image_waits_for_webex_and_goes_with_its_space() {
    let mut s = with("webex-pictures-later", vec![file(ROOF_PNG, "roof.png", 9)]);
    says(&mut s, Said::Status { status: Status::Offline, again: None });
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": false}));
    assert!(!s.webex_chats.preview_asked(&picture()));
    says(&mut s, Said::Status { status: Status::UpToDate, again: None });
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": true}));
    answered(&mut s, PreviewAnswer::Later);
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": false}));
    says(&mut s, Said::Status { status: Status::UpToDate, again: None });
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": true}));
    s.webex_show(Some(GARDEN.into()));
    answered(&mut s, PreviewAnswer::Bytes { bytes: vec![1] });
    assert!(s.webex_chats.take_previews().is_empty() && !s.webex_chats.preview_asked(&picture()));
    assert!(preview(&mut s, ROOF_PNG).is_err(), "it isn't of this space");
    done(s);
}

/// A worker started anew knows nothing of what the last was asked: the window asks it again.
#[test]
fn another_start_asks_again() {
    let mut s = with("webex-pictures-start", vec![file(ROOF_PNG, "roof.png", 9)]);
    assert_eq!(preview(&mut s, ROOF_PNG).unwrap(), json!({"asked": true}));
    s.prefs.webex_client_id = "C2".into();
    s.webex_reconcile();
    assert!(!s.webex_chats.preview_asked(&picture()));
    done(s);
}

/// A message deleted no longer shows its image.
#[test]
fn a_deleted_messages_image_isnt_asked_for() {
    let mut s = with("webex-pictures-deleted", vec![file(ROOF_PNG, "roof.png", 9)]);
    let gone = ChatMessage { deleted: Some(10), attachments: vec![file(ROOF_PNG, "roof.png", 9)], ..message("TTU", &karim(), "", 9) };
    says(&mut s, Said::Changed { chat: ROOF.into(), messages: vec![gone] });
    assert!(preview(&mut s, ROOF_PNG).is_err());
    done(s);
}
