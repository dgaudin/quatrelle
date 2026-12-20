// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a guest's answer to the user's meeting, on its card.

use super::*;

use quatrelle_engine::mime::{Draft, OutAttachment};
use quatrelle_engine::model::EmailAddress;
use quatrelle_engine::model::ical::{self, Attendee};

/// The texts a frame drew.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let mut shapes = Vec::new();
    for _ in 0..4 {
        shapes = frame_shapes(ctx, a, vec![], egui::vec2(1280.0, 800.0));
    }
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// An answer the calendar has already says so on its card, where Record the answer was: as one
/// arriving is recorded, or once the user recorded it.
#[test]
fn a_guests_answer_says_it_was_recorded() {
    let (mut a, dir) = app("answer-recorded");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    // The user's meeting, Zoe its guest; her answer comes in.
    let made = a
        .session
        .run(
            "event.create",
            &json!({"summary": "Trailer review", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": "Zoe Park <zoe@studio.example>"}),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    a.session.take_jobs();
    let mut answer = a.session.find_event(&uid).unwrap().1.event.clone();
    answer.attendees =
        vec![Attendee { email: "zoe@studio.example".into(), name: "Zoe Park".into(), partstat: "ACCEPTED".into(), ..Default::default() }];
    let d = Draft {
        to: vec![EmailAddress::new("Riley Moreno", "riley@studio.example")],
        subject: "Accepted: Trailer review".into(),
        body: "Zoe accepted.".into(),
        attachments: vec![OutAttachment {
            name: "invite.ics".into(),
            mime: "text/calendar; method=REPLY".into(),
            data: ical::write(&[answer], Some("REPLY"), NOW).into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_engine::mime::build(&d, &EmailAddress::new("Zoe Park", "zoe@studio.example"), NOW, "<answer@studio.example>").unwrap();
    let store = a.session.store.clone().unwrap();
    let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
    let mut inbox = store.load_folder(account, "INBOX").unwrap();
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: inbox.validity, uid: inbox.uid_next.max(1) };
    inbox.messages.push(quatrelle_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW));
    inbox.uid_next = key.uid + 1;
    store.save_folder(account, "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    a.session.apply(MailEvent::FolderChanged { account: account.into(), folder: "INBOX".into() });
    a.run("list.open", json!({"key": key.to_id()}));
    // Not in the calendar yet: Record the answer.
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Zoe Park accepted."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Record the answer"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Recorded in your calendar."), "{texts:?}");
    // Recorded: the card says so, and offers nothing more.
    a.run("invite.apply", json!({}));
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Zoe Park accepted."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Recorded in your calendar."), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Record the answer"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}
