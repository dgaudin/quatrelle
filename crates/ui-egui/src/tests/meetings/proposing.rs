// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: proposing a new time for a meeting the user is invited to (the card's Propose new
//! time, its form, `invite.propose`), and a guest's proposal for the user's meeting on its card
//! (Accept proposal opens the meeting at that time; the organizer's refusal is only said).

use super::forwarding::{invitation, sent_to};
use super::*;

use quatrelle_engine::mime::{Draft, OutAttachment};
use quatrelle_engine::model::EmailAddress;
use quatrelle_engine::model::ical::{self, Attendee, CalEvent};

const RILEY: (&str, &str) = ("Riley Moreno", "riley@studio.example");
const ZOE: (&str, &str) = ("Zoe Park", "zoe@studio.example");
const ANA: (&str, &str) = ("Ana Exemple", "ana@soundlab.example");

fn person(who: (&str, &str), partstat: &str) -> Attendee {
    Attendee { email: who.1.into(), name: who.0.into(), partstat: partstat.into(), ..Default::default() }
}

/// A message from `from` to the user carrying `event` with `method`, in the Inbox and opened.
pub(super) fn deliver(a: &mut MailApp, from: (&str, &str), method: &str, event: &CalEvent, n: u32) {
    let d = Draft {
        to: vec![EmailAddress::new(RILEY.0, RILEY.1)],
        subject: format!("{method}: {}", event.summary),
        body: "See the calendar.".into(),
        attachments: vec![OutAttachment {
            name: "invite.ics".into(),
            mime: format!("text/calendar; method={method}"),
            data: ical::write(std::slice::from_ref(event), Some(method), NOW).into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_engine::mime::build(&d, &EmailAddress::new(from.0, from.1), NOW, &format!("<p{n}@studio.example>")).unwrap();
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
    // On Exchange, its server says it came for the user.
    use quatrelle_engine::model::job::{ReceivedFor, Whose};
    for j in a.session.take_jobs() {
        if let quatrelle_engine::model::Job::ReceivedFor { account, ask, messages, .. } = j {
            let own = messages.into_iter().map(|(k, _)| (k, Ok(ReceivedFor { whose: Whose::Own, meeting: None }))).collect();
            a.session.apply(MailEvent::ReceivedFor { account, ask, told: own });
        }
    }
}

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

fn frames(ctx: &egui::Context, a: &mut MailApp, n: usize) {
    for _ in 0..n {
        frame(ctx, a, vec![]);
    }
}

/// The user's meeting a day out, Zoe its guest, her proposal of `LATER` come in and opened.
const LATER: i64 = NOW + 86_400 + 7200;

fn proposal_card(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, String) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let made = a
        .session
        .run(
            "event.create",
            &json!({"summary": "Trailer review", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": "Zoe Park <zoe@studio.example>"}),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    a.session.take_jobs();
    let mut counter = a.session.find_event(&uid).unwrap().1.event.clone();
    counter.attendees = vec![person(ZOE, "TENTATIVE")];
    counter.start = LATER;
    counter.end = LATER + 3600;
    deliver(&mut a, ZOE, "COUNTER", &counter, 1);
    (a, dir, ctx, uid)
}

fn sent_subjects(a: &MailApp) -> Vec<String> {
    let sent = a.session.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    sent.messages.iter().map(|m| m.subject.clone()).collect()
}

/// A REQUEST the user is invited to, whose organizer takes proposals, offers Propose new time
/// on its card, with its two entries (tentative, or a decline); one that doesn't, doesn't.
#[test]
fn the_card_offers_propose_new_time() {
    let (mut a, dir, ctx) = invitation("propose-card");
    let nodes = mail_test_nodes(&ctx, &mut a);
    let at = |nodes: &[(String, egui::Pos2)], label: &str| nodes.iter().filter(|(n, _)| n == label).map(|(_, at)| *at).collect::<Vec<_>>();
    let accept = at(&nodes, "Accept");
    let propose = at(&nodes, "Propose new time");
    assert!(!propose.is_empty(), "no Propose new time on the card: {nodes:?}");
    assert!(propose.iter().any(|p| (p.y - accept[0].y).abs() < 4.0), "beside Accept: {propose:?}");
    // Its two entries, under it.
    click_named(&ctx, &mut a, "Propose new time");
    frames(&ctx, &mut a, 2);
    let nodes = mail_test_nodes(&ctx, &mut a);
    assert_eq!(at(&nodes, "Tentative").len(), 2, "the answer's button and the entry: {nodes:?}");
    assert_eq!(at(&nodes, "Decline").len(), 2, "the answer's button and the entry: {nodes:?}");
    // The decline's entry opens the form with a decline.
    click_named(&ctx, &mut a, "Decline");
    frames(&ctx, &mut a, 2);
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_ref() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!((f.answer, f.uid.as_deref()), ("declined", None), "of the open invitation");
    // An organizer who takes no proposals: not offered.
    a.ui.dialog = None;
    let mut closed = CalEvent {
        uid: "closed@soundlab.example".into(),
        summary: "Closed mix".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(person(ANA, "ACCEPTED")),
        attendees: vec![person(RILEY, "NEEDS-ACTION")],
        ..Default::default()
    };
    closed.no_new_times = true;
    deliver(&mut a, ANA, "REQUEST", &closed, 2);
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Accept"), "its card is there: {texts:?}");
    assert!(!texts.iter().any(|t| t == "Propose new time"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A whole series' invitation offers no Propose new time on its card, as Outlook proposes a time
/// for one meeting, never for every occurrence at once.
#[test]
fn a_series_card_offers_no_new_time() {
    let (mut a, dir, ctx) = invitation("propose-series-card");
    let weekly = CalEvent {
        uid: "weekly@soundlab.example".into(),
        summary: "Weekly mix".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        rrule: Some("FREQ=WEEKLY;COUNT=6".into()),
        organizer: Some(person(ANA, "ACCEPTED")),
        attendees: vec![person(RILEY, "NEEDS-ACTION")],
        ..Default::default()
    };
    deliver(&mut a, ANA, "REQUEST", &weekly, 3);
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Weekly mix") && texts.iter().any(|t| t == "Accept"), "its card is there: {texts:?}");
    assert!(!texts.iter().any(|t| t == "Propose new time"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The form sends `invite.propose` with the times typed and the answer: a refused time (an end
/// before the start) is said in the form, which stays, and nothing goes; a good one goes to the
/// organizer, and the form closes.
#[test]
fn the_propose_form_sends_invite_propose_with_the_times() {
    let (mut a, dir, ctx) = invitation("propose-form");
    click_named(&ctx, &mut a, "Propose new time");
    frames(&ctx, &mut a, 2);
    click_named(&ctx, &mut a, "Tentative");
    frames(&ctx, &mut a, 3);
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_mut() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!(f.answer, "tentative");
    // An end before the start.
    f.start = "16:00".into();
    f.end_date = f.date.clone();
    f.end = "15:00".into();
    frames(&ctx, &mut a, 3);
    click_named(&ctx, &mut a, "Propose new time");
    frames(&ctx, &mut a, 4);
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_ref() else { panic!("stays open: {:?}", a.ui.dialog) };
    assert!(f.error.is_some(), "the refusal is said");
    assert!(!sent_to(&a, "New time proposed: Sound mix playback", "ana@soundlab.example"), "nothing sent");
    // A good one: the refusal goes once the time is changed, before it's sent.
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_mut() else { panic!("stays open") };
    f.end = "16:30".into();
    let date = f.date.clone();
    frames(&ctx, &mut a, 3);
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_ref() else { panic!("stays open") };
    assert_eq!(f.error, None, "the refusal was for the time before");
    click_named(&ctx, &mut a, "Propose new time");
    frames(&ctx, &mut a, 4);
    assert!(a.ui.dialog.is_none(), "sent: {:?}", a.ui.dialog);
    assert!(sent_to(&a, "New time proposed: Sound mix playback", "ana@soundlab.example"));
    // With the times typed.
    let store = a.session.store.clone().unwrap();
    let sent = store.load_folder("sample", "Sent").unwrap();
    let mail = sent.messages.iter().find(|m| m.subject.starts_with("New time proposed")).unwrap();
    let raw = store.read_body(&mail.key).unwrap();
    let parsed = quatrelle_engine::mime::parse(&raw).unwrap();
    let part = parsed.attachments.iter().find(|p| p.mime.to_ascii_lowercase().starts_with("text/calendar")).unwrap();
    let ics = quatrelle_engine::mime::attachment_text(&raw, part.index).unwrap();
    let day = date.replace('-', "");
    assert!(ics.contains("METHOD:COUNTER"), "{ics}");
    assert!(ics.contains(&format!("DTSTART:{day}T160000Z")), "{ics}");
    assert!(ics.contains(&format!("DTEND:{day}T163000Z")), "{ics}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The form's refusal is said in the interface's language: in French, the meeting's own time
/// proposed again (the form opens on it) says so in French on the form's error line.
#[test]
fn the_propose_forms_refusal_is_in_the_interface_language() {
    let (mut a, dir, ctx) = invitation("propose-french");
    click_named(&ctx, &mut a, "Propose new time");
    frames(&ctx, &mut a, 2);
    click_named(&ctx, &mut a, "Tentative");
    frames(&ctx, &mut a, 3);
    a.ui.language = "fr".into();
    frames(&ctx, &mut a, 3);
    let propose = crate::i18n::t("Propose new time").to_string();
    click_named(&ctx, &mut a, &propose);
    frames(&ctx, &mut a, 4);
    let error = match a.ui.dialog.as_ref() {
        Some(Dialog::ProposeTime(f)) => f.error.clone(),
        other => panic!("stays open: {other:?}"),
    };
    crate::i18n::set_current(crate::i18n::Lang::EN);
    assert_eq!(propose, "Proposer un nouvel horaire");
    assert_eq!(error.as_deref(), Some("proposez un autre horaire que celui de la réunion"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A guest's proposal for a meeting that isn't in the calendar (deleted since, say) says so on
/// its card, with nothing to take.
#[test]
fn a_proposal_for_a_meeting_not_in_the_calendar_says_why() {
    let (mut a, dir, ctx, uid) = proposal_card("proposal-gone");
    a.session.pim_mut("sample").events.retain(|e| e.event.uid != uid);
    a.session.pim_revision += 1;
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t.starts_with("Zoe Park proposes a new time: ")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "The meeting isn't in your calendar."), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Accept proposal"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A guest's proposal on the card of the user's meeting: who and when, and Accept proposal; no
/// "Record the answer" (that is for a reply).
#[test]
fn a_proposal_card_offers_accept() {
    let (mut a, dir, ctx, _) = proposal_card("proposal-card");
    let texts = drawn(&ctx, &mut a);
    let line = texts.iter().find(|t| t.starts_with("Zoe Park proposes a new time: ")).unwrap_or_else(|| panic!("no line: {texts:?}"));
    // The time she proposes, its day and start in full and its end, as the card writes a time.
    let day = crate::i18n::date(&quatrelle_engine::model::dates::full_time(LATER, &a.session.clock));
    let when = format!("{day} – {}", crate::calendar::hm(LATER + 3600, &a.session));
    assert_eq!(line.as_str(), format!("Zoe Park proposes a new time: {when}"));
    assert!(texts.iter().any(|t| t == "Accept proposal"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Record the answer" || t == "Zoe Park answered."), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Accept proposal opens the meeting at the proposed time, for its organizer to send; before
/// that click on the update, the calendar is as it was and nothing has gone. Once the update has
/// gone, the proposal goes to Deleted Items, as an answered invitation does.
#[test]
fn accepting_opens_the_meeting_at_the_proposed_time() {
    let (mut a, dir, ctx, uid) = proposal_card("proposal-accept");
    let proposal = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let before = a.session.find_event(&uid).unwrap().1.event.clone();
    let sent = sent_subjects(&a);
    frames(&ctx, &mut a, 3);
    click_named(&ctx, &mut a, "Accept proposal");
    frames(&ctx, &mut a, 4);
    let form = a.ui.event_windows.last().map(|(_, f)| f.clone()).unwrap_or_else(|| panic!("the meeting opened: {:?}", a.ui.dialog));
    assert_eq!(form.summary, "Trailer review");
    let (from, to) =
        (quatrelle_engine::model::dates::civil(LATER, &a.session.clock), quatrelle_engine::model::dates::civil(LATER + 3600, &a.session.clock));
    assert_eq!(form.date, format!("{:04}-{:02}-{:02}", from.year, from.month, from.day));
    assert_eq!(form.start, format!("{:02}:{:02}", from.hour, from.minute));
    assert_eq!(form.end, format!("{:02}:{:02}", to.hour, to.minute));
    // Nothing changed nor went.
    assert_eq!(a.session.find_event(&uid).unwrap().1.event, before, "the meeting stays where it was");
    assert_eq!(sent_subjects(&a), sent, "nothing sent");
    assert!(a.session.folder_state("sample", "INBOX").messages.iter().any(|m| m.key == proposal), "the proposal still there");
    // Sent: the guests have the update, and the proposal is dealt with.
    let w = a.ui.event_windows.last().map(|(w, _)| *w).unwrap();
    a.for_event(w, "event.update", form.params());
    frames(&ctx, &mut a, 2);
    assert!(a.ui.event_windows.is_empty(), "sent");
    assert!(sent_subjects(&a).len() > sent.len(), "the update went");
    assert!(!a.session.folder_state("sample", "INBOX").messages.iter().any(|m| m.key == proposal), "the proposal left the Inbox");
    let _ = std::fs::remove_dir_all(dir);
}

/// On Exchange, the user's meeting kept as `UID#start`, and a guest's proposal naming its UID
/// alone: Accept proposal opens it in its form at the time proposed, and nothing moves nor goes
/// before its update is sent; sent, the proposal goes to Deleted Items, as an answered
/// invitation does.
#[test]
fn accepting_on_exchange_opens_the_meeting_kept_under_its_start() {
    let (mut a, dir) = app("proposal-accept-ews");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let made = a
        .session
        .run(
            "event.create",
            &json!({"summary": "Trailer review", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": "Zoe Park <zoe@studio.example>"}),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    a.session.take_jobs();
    let mut counter = a.session.find_event(&uid).unwrap().1.event.clone();
    // Exchange's copy: kept under its start, the account's server telling the guests.
    let kept = format!("{uid}#{}", counter.start);
    for e in &mut a.session.pim_mut("sample").events {
        if e.event.uid == uid {
            e.event.uid = kept.clone();
        }
    }
    if let Some(acc) = a.session.accounts.iter_mut().find(|x| x.config.id == "sample") {
        acc.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    counter.attendees = vec![person(ZOE, "TENTATIVE")];
    (counter.start, counter.end) = (LATER, LATER + 3600);
    deliver(&mut a, ZOE, "COUNTER", &counter, 1);
    let proposal = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let before = a.session.pim["sample"].events.clone();
    let sent = sent_subjects(&a);
    frames(&ctx, &mut a, 3);
    click_named(&ctx, &mut a, "Accept proposal");
    frames(&ctx, &mut a, 4);
    assert_eq!(a.session.pim["sample"].events, before, "the meeting stays where it was");
    assert!(!a.session.take_jobs().iter().any(|j| matches!(j, quatrelle_engine::model::job::Job::SyncDav { .. })), "nothing asked of the server");
    assert_eq!(sent_subjects(&a), sent, "nothing sent");
    let (w, form) = a.ui.event_windows.last().map(|(w, f)| (*w, f.clone())).unwrap_or_else(|| panic!("the meeting opened: {:?}", a.ui.dialog));
    assert_eq!((form.summary.as_str(), form.uid.as_deref()), ("Trailer review", Some(kept.as_str())));
    let from = quatrelle_engine::model::dates::civil(LATER, &a.session.clock);
    assert_eq!(form.start, format!("{:02}:{:02}", from.hour, from.minute));
    // Its update sent: the proposal is dealt with.
    a.for_event(w, "event.update", form.params());
    frames(&ctx, &mut a, 2);
    assert!(a.ui.event_windows.is_empty(), "sent: {:?}", a.ui.event_windows.last().map(|(_, f)| &f.error));
    assert_eq!(a.session.find_event(&kept).map(|(_, e)| e.event.start), Some(LATER), "moved by its update");
    assert!(!a.session.folder_state("sample", "INBOX").messages.iter().any(|m| m.key == proposal), "the proposal left the Inbox");
    let _ = std::fs::remove_dir_all(dir);
}

/// A guest's proposal for one occurrence of the user's series: its form can't move it alone,
/// so Accept proposal asks first, naming the meeting and who is told; nothing moves nor goes
/// before Yes, and then the occurrence moves.
#[test]
fn accepting_for_one_occurrence_asks_first() {
    let (mut a, dir) = app("proposal-accept-occurrence");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let made = a
        .session
        .run(
            "event.create",
            &json!({"summary": "Weekly cut", "start": NOW + 86_400, "end": NOW + 90_000, "repeat": "weekly", "attendees": "Zoe Park <zoe@studio.example>"}),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    a.session.take_jobs();
    let series = a.session.find_event(&uid).unwrap().1.event.clone();
    let second = series.start + 7 * 86_400;
    let counter = CalEvent {
        rrule: None,
        recurrence_id: Some(second),
        start: second + 7200,
        end: second + 10_800,
        attendees: vec![person(ZOE, "TENTATIVE")],
        ..series.clone()
    };
    deliver(&mut a, ZOE, "COUNTER", &counter, 1);
    let before = a.session.pim["sample"].events.clone();
    let sent = sent_subjects(&a);
    frames(&ctx, &mut a, 3);
    click_named(&ctx, &mut a, "Accept proposal");
    let texts = drawn(&ctx, &mut a);
    assert_eq!(a.session.pim["sample"].events, before, "nothing moved");
    assert_eq!(sent_subjects(&a), sent, "nothing sent");
    assert!(texts.iter().any(|t| t.starts_with("This occurrence of “Weekly cut” moves to ")), "asked: {texts:?}");
    assert!(texts.iter().any(|t| t == "Its guests are told of the change: Zoe Park"), "{texts:?}");
    // Yes: the occurrence moves, its guests told.
    click_named(&ctx, &mut a, "Accept proposal");
    frames(&ctx, &mut a, 3);
    assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
    let moved = a.session.pim["sample"].events.iter().find(|e| e.event.recurrence_id == Some(second)).map(|e| e.event.start);
    assert_eq!(moved, Some(second + 7200), "that occurrence alone moved");
    assert_ne!(sent_subjects(&a), sent, "its guests told");
    let _ = std::fs::remove_dir_all(dir);
}

/// The organizer's refusal of the user's proposal is said, with nothing to do: not the generic
/// "answered" line and its Record the answer.
#[test]
fn a_declined_proposal_card_says_so() {
    let (mut a, dir) = app("proposal-declined");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let event = CalEvent {
        uid: "mix@soundlab.example".into(),
        summary: "Mix".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(person(ANA, "ACCEPTED")),
        attendees: vec![person(RILEY, "TENTATIVE")],
        ..Default::default()
    };
    deliver(&mut a, ANA, "DECLINECOUNTER", &event, 1);
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "The organizer didn't take the new time you proposed."), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Record the answer" || t.ends_with(" answered.") || t == "Accept proposal"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Propose new time… in the menu of someone else's meeting asks for the time, for that meeting;
/// the user's own meeting hasn't it.
#[test]
fn the_calendar_menu_proposes_a_new_time() {
    use crate::tests::pim::calendar_menu::{choose, day_view, right_click, shown};
    let (mut a, dir, ctx) = day_view("propose-menu", 1);
    let mix = shown(&a, "Sound mix playback");
    let menu = right_click(&ctx, &mut a, &mix);
    assert!(menu.iter().any(|t| t == "Propose new time…"), "offered: {menu:?}");
    choose(&ctx, &mut a, &["Propose new time…"]);
    let Some(Dialog::ProposeTime(f)) = a.ui.dialog.as_ref() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_deref(), f.answer), (Some(mix.uid.as_str()), "tentative"));
    let _ = std::fs::remove_dir_all(dir);
}
