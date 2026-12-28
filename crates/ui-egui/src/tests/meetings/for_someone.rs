// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the card of a meeting request received for someone else, whose delegate the user is:
//! for whom, with their whole address, before the answers; the answers given in their name; and
//! every state it's drawn in, for the tour.

use quatrelle_engine::model::job::{AnswerFor, AnsweredFor, Principal, ReceivedFor, TheirMeeting, Whose};
use quatrelle_engine::model::{Event as Told, Job, MessageKey};

use super::forwarding::invitation;
use super::*;
use crate::tests::pictures::raster::Screen;

const CLAIRE: &str = "claire.montgomery-delacroix@studio.example";

fn claire() -> Principal {
    Principal { address: CLAIRE.into(), name: "Claire Montgomery-Delacroix".into() }
}

fn there(answer: &str, overlaps: Option<u32>) -> TheirMeeting {
    TheirMeeting::There { answer: answer.into(), overlaps }
}

/// The sample account on Exchange, "Sound mix, version 3" opened there: what the server is asked.
fn on_exchange(a: &mut MailApp, graph: bool) -> MessageKey {
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == "sample") {
        let url = |on: bool, u: &str| on.then(|| u.to_string());
        (x.config.graph, x.config.ews) =
            (url(graph, "https://graph.microsoft.com/v1.0"), url(!graph, "https://mail.studio.example/EWS/Exchange.asmx"));
    }
    a.session.take_jobs();
    let k = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    a.session.run("list.open", &json!({"key": k.to_id()})).unwrap();
    k
}

/// The last thing the server is asked: its number and the message.
fn asked(a: &mut MailApp) -> (u64, MessageKey) {
    let jobs = a.session.take_jobs();
    let asked = jobs.iter().rev().find_map(|j| match j {
        Job::ReceivedFor { ask, messages, .. } => Some((*ask, messages.first()?.0.clone())),
        _ => None,
    });
    asked.unwrap_or_else(|| panic!("nothing asked: {jobs:?}"))
}

/// The server's word on the message it was last asked about.
fn told(a: &mut MailApp, said: Result<ReceivedFor, String>) {
    let (ask, key) = asked(a);
    a.session.apply(Told::ReceivedFor { account: "sample".into(), ask, told: vec![(key, said)] });
}

fn hers(meeting: TheirMeeting) -> Result<ReceivedFor, String> {
    Ok(ReceivedFor { whose: Whose::For(claire()), meeting: Some(meeting) })
}

/// Claire's request open on its card, not answered yet.
fn her_request(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = invitation(name);
    on_exchange(&mut a, false);
    told(&mut a, hers(there("NEEDS-ACTION", Some(1))));
    settle(&ctx, &mut a);
    (a, dir, ctx)
}

fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// What's drawn, from the top of each part down.
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame_shapes(ctx, a, vec![], egui::vec2(1280.0, 800.0));
    }
    let said = |s: &egui::Shape| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None };
    shapes.iter().filter_map(said).collect()
}

fn answers(a: &mut MailApp) -> Vec<AnswerFor> {
    let jobs = a.session.take_jobs();
    jobs.into_iter()
        .filter_map(|j| match j {
            Job::AnswerFor { answer, .. } => Some(*answer),
            _ => None,
        })
        .collect()
}

/// Whose it is comes first, whole; then how her calendar is, and three answers that name her to
/// the server. None of the user's own ways is there.
#[test]
fn the_card_says_for_whom_before_the_answers_given_in_their_name() {
    let (mut a, dir, ctx) = her_request("for-someone-card");
    let lines = texts(&ctx, &mut a);
    let at = |said: &str| lines.iter().position(|t| t == said).unwrap_or_else(|| panic!("no {said:?}: {lines:?}"));
    let whose = at(&format!("Received for Claire Montgomery-Delacroix <{CLAIRE}>"));
    let how = at("You answer in their name, and the organizer may see that you did. The meeting is in their calendar, not in yours.");
    assert!(whose < at("It overlaps another meeting in their calendar.") && whose < how && how < at("Accept"), "for whom first: {lines:?}");
    // None of the user's own ways beside the answers. (The message's own Forward is in the ribbon, far above.)
    let nodes = mail_test_nodes(&ctx, &mut a);
    let accept = nodes.iter().filter(|(t, _)| t == "Accept").map(|(_, at)| at.y).fold(0.0, f32::max);
    assert!(!nodes.iter().any(|(t, at)| (t == "Forward" || t == "Propose new time") && (at.y - accept).abs() < 4.0), "{nodes:?}");
    assert!(!lines.iter().any(|t| t == "Show in calendar"));

    click_named(&ctx, &mut a, "Accept");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Send only the answer");
    settle(&ctx, &mut a);
    // (The window hands the jobs over as it's drawn.)
    assert!(texts(&ctx, &mut a).iter().any(|t| t == "Answering in their name…"));
    let _ = std::fs::remove_dir_all(dir);
}

/// With a message, the dialog says in whose name; it goes with her address and the words.
#[test]
fn a_message_written_with_the_answer_goes_in_their_name() {
    let (mut a, dir, ctx) = her_request("for-someone-note");
    click_named(&ctx, &mut a, "Tentative");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Add a message…");
    settle(&ctx, &mut a);
    assert!(texts(&ctx, &mut a).iter().any(|t| *t == format!("In the name of Claire Montgomery-Delacroix <{CLAIRE}>")));
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_mut() else { panic!("asked: {:?}", a.ui.dialog) };
    f.note = "She may be late.".into();
    let form = f.clone();
    assert_eq!(form.whose, Some(claire()));
    a.session.take_jobs();
    a.session.run("invite.respondFor", &json!({"for": CLAIRE, "answer": form.answer, "note": form.note})).unwrap();
    let list = answers(&mut a);
    let [one] = list.as_slice() else { panic!("{list:?}") };
    assert_eq!((one.address.as_str(), one.answer.as_str(), one.note.as_str()), (CLAIRE, "TENTATIVE", "She may be late."));
    let _ = std::fs::remove_dir_all(dir);
}

/// Every state of the card, with what each says and whether it offers answers.
fn states() -> Vec<(&'static str, Result<ReceivedFor, String>, &'static str, bool)> {
    let unnamed = Ok(ReceivedFor { whose: Whose::Unnamed, meeting: None });
    vec![
        ("to answer", hers(there("NEEDS-ACTION", Some(0))), "It overlaps nothing in their calendar.", true),
        ("overlapping", hers(there("NEEDS-ACTION", Some(3))), "It overlaps other meetings in their calendar: 3", true),
        ("accepted", hers(there("ACCEPTED", None)), "Accepted in their calendar.", true),
        ("maybe", hers(there("TENTATIVE", None)), "Tentatively accepted in their calendar.", true),
        ("declined", hers(there("DECLINED", None)), "Declined in their calendar.", true),
        ("called off", hers(TheirMeeting::Cancelled), "The meeting was called off by its organizer.", false),
        (
            "not there",
            hers(TheirMeeting::NotThere),
            "The meeting isn't in their calendar: it was declined or deleted there, or their server didn't put it there. It can't be answered from here.",
            false,
        ),
        (
            "another",
            hers(TheirMeeting::Another),
            "The meeting in their calendar isn't the one this message shows: its time, its organizer or its version is another. It can't be answered from here.",
            false,
        ),
        ("closed", hers(TheirMeeting::NoAccess), "Their calendar doesn't open for you: they give that right, by making you an editor of it.", false),
        ("read only", hers(TheirMeeting::ReadOnly), "You may only read their calendar: to answer in it, they make you an editor of it.", false),
        (
            "unread",
            hers(TheirMeeting::Unread("the account is offline".into())),
            "Their calendar couldn't be looked at: the account is offline",
            false,
        ),
        ("unnamed", unnamed, "Received for someone else, whom the server doesn't name: answer it in Outlook.", false),
    ]
}

#[test]
fn every_state_says_why_and_answers_only_where_it_can() {
    for (name, said, shown, answered) in states() {
        let (mut a, dir, ctx) = invitation(&format!("for-someone-{}", name.replace(' ', "-")));
        on_exchange(&mut a, false);
        told(&mut a, said);
        settle(&ctx, &mut a);
        let drawn = texts(&ctx, &mut a);
        assert!(drawn.iter().any(|t| t == shown), "{name}: {drawn:?}");
        assert_eq!(drawn.iter().any(|t| t == "Accept"), answered, "{name}: {drawn:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
    // Whom it's for not known: nothing to answer with, unless the user's own calendar has it.
    let (mut a, dir, ctx) = invitation("for-someone-unknown");
    on_exchange(&mut a, false);
    settle(&ctx, &mut a);
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Asking the server whom this was received for…") && !drawn.iter().any(|t| t == "Accept"), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
    // Microsoft 365.
    let (mut a, dir, ctx) = invitation("for-someone-graph");
    on_exchange(&mut a, true);
    told(&mut a, Ok(ReceivedFor { whose: Whose::Unnamed, meeting: None }));
    settle(&ctx, &mut a);
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.contains("Microsoft 365 doesn't tell Quatrelle for whom")) && !drawn.iter().any(|t| t == "Accept"), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A request that isn't from its organizer says who wrote it, before the answers.
#[test]
fn who_sent_it_is_said_before_the_answers_when_it_isnt_the_organizer() {
    let (mut a, dir, ctx) = her_request("for-someone-passed-on");
    // As its card is worked out, from another sender.
    let key = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let mut card = a.session.invite().unwrap();
    assert_eq!(card.sent_by, None, "from its organizer");
    let organizer = card.event.organizer.as_ref().map(|o| o.email.clone()).unwrap();
    card.sent_by = Some("eve@elsewhere.example".into());
    a.ui.invite = vec![(key, a.session.pim_revision, Some(card))];
    let lines = texts(&ctx, &mut a);
    let at = |said: &str| lines.iter().position(|t| t == said).unwrap_or_else(|| panic!("no {said:?}: {lines:?}"));
    let whose = at(&format!("Received for Claire Montgomery-Delacroix <{CLAIRE}>"));
    let sender = at(&format!("Sent by eve@elsewhere.example, not by the organizer, {organizer}."));
    assert!(whose < sender && sender < at("Accept"), "{lines:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Nobody asked the server yet: the card says so, and asks when it's told to.
#[test]
fn a_question_nobody_asked_is_asked_from_the_card() {
    let (mut a, dir, ctx) = invitation("for-someone-unasked");
    let k = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    a.session.run("list.open", &json!({"key": k.to_id()})).unwrap();
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == "sample") {
        x.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    a.session.pim_revision += 1;
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Quatrelle hasn't asked the server yet whom this was received for."), "{drawn:?}");
    assert!(!drawn.iter().any(|t| t == "Accept" || t.starts_with("Asking the server")), "{drawn:?}");
    click_named(&ctx, &mut a, "Look again");
    settle(&ctx, &mut a);
    assert!(texts(&ctx, &mut a).iter().any(|t| t == "Asking the server whom this was received for…"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Every state drawn for the tour, with what comes of an answer.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let before = a.session.accounts.iter().find(|x| x.config.id == "sample").map(|x| (x.config.graph.clone(), x.config.ews.clone()));
    let was = a.session.reading.as_ref().map(|r| r.key.clone());
    let key = on_exchange(a, false);
    let (ask, _) = asked(a);
    frame(ctx, a, vec![]);
    a.session.apply(Told::ReceivedFor { account: "sample".into(), ask, told: vec![(key.clone(), Err("the account is offline".into()))] });
    frame(ctx, a, vec![]);
    for (_, said, ..) in states() {
        a.session.run("invite.lookAgain", &json!({})).unwrap();
        told(a, said);
        frame(ctx, a, vec![]);
    }
    for (meeting, outcome) in [
        (there("ACCEPTED", Some(1)), AnsweredFor::Given { kept: false }),
        (there("ACCEPTED", Some(1)), AnsweredFor::Changed),
        (there("ACCEPTED", Some(1)), AnsweredFor::Refused("you may only read their calendar".into())),
        (there("ACCEPTED", Some(1)), AnsweredFor::Unsure("no answer".into())),
        (there("ACCEPTED", Some(1)), AnsweredFor::Untold("the server refused".into())),
    ] {
        a.session.run("invite.lookAgain", &json!({})).unwrap();
        told(a, hers(meeting));
        a.session.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "declined"})).unwrap();
        let ask = a.session.take_jobs().iter().find_map(|j| if let Job::AnswerFor { ask, .. } = j { Some(*ask) } else { None });
        frame(ctx, a, vec![]);
        // (Said, but not put away: the tour goes on with the message.)
        let outcome = if matches!(outcome, AnsweredFor::Given { .. }) { AnsweredFor::Changed } else { outcome };
        a.session.apply(Told::AnsweredFor { account: "sample".into(), ask: ask.expect("answered"), key: key.clone(), outcome, now: None });
        frame(ctx, a, vec![]);
    }
    a.ui.dialog = Some(Dialog::AnswerNote(Box::new(crate::pim_dialogs::AnswerForm::for_someone(&key, "Sound mix playback", "accepted", &claire()))));
    frame(ctx, a, vec![]);
    a.ui.dialog = None;
    if let (Some(x), Some((graph, ews))) = (a.session.accounts.iter_mut().find(|x| x.config.id == "sample"), before) {
        (x.config.graph, x.config.ews) = (graph, ews);
    }
    a.session.take_jobs();
    if let Some(k) = was {
        a.session.run("list.open", &json!({"key": k.to_id()})).unwrap();
    }
}

/// The card saved in each state for someone to look at (`QUATRELLE_CARDS=folder`, `QUATRELLE_CARDS_IN=fr`).
#[test]
#[ignore = "writes pictures to look at"]
fn save_the_cards_to_look_at() {
    let Some(to) = std::env::var_os("QUATRELLE_CARDS").map(std::path::PathBuf::from) else { return };
    let lang = std::env::var("QUATRELLE_CARDS_IN").unwrap_or_else(|_| "fr".into());
    for dark in [false, true] {
        for (name, said, ..) in states() {
            let (mut a, dir, _) = invitation(&format!("for-someone-look-{}-{dark}", name.replace(' ', "-")));
            a.ui.language.clone_from(&lang);
            on_exchange(&mut a, false);
            told(&mut a, said);
            a.ui.dark = Some(dark);
            let ctx = egui::Context::default();
            // The system's, given by hand (`QUATRELLE_CARDS_FONTS=regular.ttf:bold.ttf`): else words in bold aren't drawn.
            if let Some((regular, bold)) = std::env::var("QUATRELLE_CARDS_FONTS").ok().as_deref().and_then(|f| f.split_once(':')) {
                a.install_fonts(&ctx, std::fs::read(regular).ok(), std::fs::read(bold).ok());
            }
            let mut screen = Screen::new(egui::vec2(1280.0, 800.0), 1.5);
            for _ in 0..12 {
                screen.frame(&ctx, |ui| a.ui(ui));
            }
            let out = screen.frame(&ctx, |ui| a.ui(ui));
            let picture = screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)));
            let file = format!("{}-{}.png", name.replace(' ', "-"), if dark { "sombre" } else { "clair" });
            picture.save_with_format(to.join(file), image::ImageFormat::Png).unwrap();
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
