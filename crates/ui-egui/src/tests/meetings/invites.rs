// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a guest's answer to the user's meeting, on its card; an invitation someone other than
//! its organizer sent, said so there. What a calendar sync says of a meeting it
//! couldn't store whole, in the language shown.

use super::*;

use quatrelle_engine::mime::{Draft, OutAttachment};
use quatrelle_engine::model::EmailAddress;
use quatrelle_engine::model::ical::{self, Attendee, CalEvent};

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

/// An invitation its organizer didn't send (a colleague passed it on, a calendar service sent it,
/// or someone wrote it in their name) says who did, by their address, and is answered all the
/// same, on every kind of account. The organizer's own says nothing.
#[test]
fn an_invitation_sent_by_someone_else_says_so() {
    let ctx = egui::Context::default();
    let ana = ("Ana Exemple", "ana@soundlab.example");
    let event = CalEvent {
        uid: "listening@soundlab.example".into(),
        summary: "Listening session".into(),
        start: NOW + 2 * 86_400,
        end: NOW + 2 * 86_400 + 3600,
        organizer: Some(Attendee { email: ana.1.into(), name: ana.0.into(), partstat: "ACCEPTED".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "riley@studio.example".into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() }],
        ..Default::default()
    };
    for kind in ["imap", "ews", "graph"] {
        for (from, said) in [(ana, false), (("Ana Exemple", "mallory@example.org"), true)] {
            let (mut a, dir) = app(&format!("invite-sender-{kind}-{said}"));
            let config = &mut a.session.accounts.iter_mut().find(|x| x.config.id == "sample").unwrap().config;
            match kind {
                "ews" => config.ews = Some("https://ews.contoso.example/EWS/Exchange.asmx".into()),
                "graph" => config.graph = Some(quatrelle_engine::model::GRAPH_URL.into()),
                _ => {}
            }
            super::proposing::deliver(&mut a, from, "REQUEST", &event, 1);
            let texts = drawn(&ctx, &mut a);
            let line = "Sent by mallory@example.org, not by the organizer, ana@soundlab.example.";
            assert_eq!(texts.iter().any(|t| t == line), said, "{kind}: {texts:?}");
            assert!(texts.iter().any(|t| t == "Accept"), "{kind}: answered all the same: {texts:?}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// What a sync couldn't store of a meeting is said in the language shown, its title, its guests
/// and the server's words put in as they are; a reason in Quatrelle's own words too.
#[test]
fn a_meetings_sync_warnings_are_in_the_language_shown() {
    use quatrelle_engine::model::pim::notices::warnings::{SERIES_NOT_THERE, Said};
    let (mut a, dir) = app("sync-warnings");
    crate::i18n::set_current(crate::i18n::Lang::from_code("fr").expect("French"));
    for (said, names, error, line) in [
        (
            Said::GuestsNotTold,
            "Ana",
            "ErrorInvalidRecipients",
            "Board: v2 : enregistré, mais le serveur n’a pas voulu prévenir les invités (Ana) : ErrorInvalidRecipients",
        ),
        (
            Said::GuestsWaiting,
            "",
            "",
            "Board: v2 : ses invités n’ont pas été modifiés : la copie du serveur n’a pas pu être lue ; nouvel essai à la prochaine synchronisation",
        ),
        (Said::Failed, "", SERIES_NOT_THERE, "calendriers, contacts et tâches : Board: v2 : la série n’est pas encore sur le serveur"),
    ] {
        let mut sync = quatrelle_engine::model::pim::DavSync { partial: true, ..Default::default() };
        sync.warn(said, "Board: v2", names, error);
        a.session.apply_dav("sample", &sync);
        let shown = a.session.notices.last().map(crate::i18n::notice);
        assert_eq!(shown.as_deref(), Some(line), "{said:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
