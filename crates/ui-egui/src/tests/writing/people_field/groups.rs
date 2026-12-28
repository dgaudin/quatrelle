// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message or a meeting to a contact group: replaced by its people, it goes straight away while
//! they are those the person was shown in it, and stops once, saying why, when it was never shown
//! or someone came in since.

use quatrelle_engine::model::{Addressee, AddresseeKind, Job};

use super::meeting::{form, frames, open_meeting};
use super::message::{Taken, chip_named, field, handed, has_send, new_message_on, to};
use super::*;
use crate::pim_dialogs::GroupForm;

const TEAM: &str = "Team <group:AAMk=>";

fn group_named(name: &str, id: &str) -> Addressee {
    Addressee { item_id: id.into(), ..Addressee::new(name, "", AddresseeKind::ContactGroup) }
}

fn people(list: &[&str]) -> Vec<Addressee> {
    list.iter().map(|a| Addressee::new("", *a, AddresseeKind::Person)).collect()
}

/// The server says who the group `id` has.
fn answer(a: &mut MailApp, account: &str, id: &str, members: Vec<Addressee>) {
    let total = members.len();
    a.session.apply(MailEvent::ListExpanded {
        account: account.into(),
        address: String::new(),
        item_id: Some(id.into()),
        members,
        more: false,
        total,
        error: None,
    });
}

/// Who the message handed over goes to (none: nothing was).
fn recipients(jobs: &[Job]) -> Vec<String> {
    let sent = jobs.iter().find_map(|j| match j {
        Job::Send { recipients, .. } => Some(recipients.clone()),
        _ => None,
    });
    sent.unwrap_or_default()
}

/// The group's members, as its server says them now.
fn changed(a: &mut MailApp, account: &str, members: &[&str]) {
    let who = group_named("Team", "AAMk=");
    a.session.people_expand(Some(account), &who).unwrap();
    answer(a, account, "AAMk=", people(members));
}

/// A message to the group sent: whether it went, and to whom, or why it stopped.
fn send_to_team(ctx: &egui::Context, a: &mut MailApp, jobs: &std::rc::Rc<std::cell::RefCell<Vec<Job>>>, gal: &str) -> Result<Vec<String>, String> {
    new_message_on(a, gal, TEAM);
    frame(ctx, a, vec![]);
    handed(jobs);
    a.run("compose.send", json!({}));
    frames(ctx, a, 2);
    match a.ui.compose_alert.take() {
        Some(why) => Err(why),
        None => Ok(recipients(&handed(jobs))),
    }
}

/// A contact group has no address: Send asks the server for its members first, and stops once
/// they're in the field; the message goes to them when it's sent again, whoever they are now
/// seen by the person writing.
#[test]
fn a_contact_group_is_expanded_before_the_message_goes() {
    let (mut a, dir) = app("send-group");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    new_message_on(&mut a, &gal, "Dupont family <group:AAMk=>");
    frame(&ctx, &mut a, vec![]);
    handed(&jobs);
    a.run("compose.send", json!({}));
    frame(&ctx, &mut a, vec![]);
    let out = handed(&jobs);
    assert!(out.iter().any(|j| matches!(j, Job::ExpandList { item_id: Some(id), .. } if id == "AAMk=")), "{out:?}");
    assert!(!has_send(&out));
    let marc = Addressee::new("Marc Dupont", "marc@contoso.example", AddresseeKind::Person);
    answer(&mut a, &gal, "AAMk=", vec![Addressee::new("Anne Dupont", "anne@contoso.example", AddresseeKind::Person), marc]);
    frame(&ctx, &mut a, vec![]);
    let f = field(&a, "to");
    let p = a.ui.people.pieces(f).to_vec();
    assert!(p.len() == 2 && chip_named(&p[0], "Anne Dupont") && chip_named(&p[1], "Marc Dupont"), "{p:?}");
    assert!(!has_send(&handed(&jobs)), "the members are shown first");
    assert_eq!(
        a.ui.compose_alert.take().as_deref(),
        Some("You haven't seen the people of Dupont family yet: they're in the field now. Look them over, then send again.")
    );
    a.run("compose.send", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(recipients(&handed(&jobs)), ["anne@contoso.example", "marc@contoso.example"]);
    assert_eq!(to(&a), "Anne Dupont <anne@contoso.example>; Marc Dupont <marc@contoso.example>; ");
    let _ = std::fs::remove_dir_all(dir);
}

/// Two contact groups of a server that hold each other: one sending opens both, each once, and
/// stops once with everyone in the field; the next goes, to those people alone.
#[test]
fn groups_that_hold_each_other_are_opened_once_each() {
    let (mut a, dir) = app("send-group-loop");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    new_message_on(&mut a, &gal, "One <group:AAA1=>");
    frame(&ctx, &mut a, vec![]);
    a.run("compose.send", json!({}));
    for (id, inside, who) in
        [("AAA1=", group_named("Two", "AAA2="), "ann@contoso.example"), ("AAA2=", group_named("One", "AAA1="), "bob@contoso.example")]
    {
        assert_eq!(a.ui.compose_alert, None, "{id}: still opening");
        answer(&mut a, &gal, id, vec![inside, Addressee::new("", who, AddresseeKind::Person)]);
        frame(&ctx, &mut a, vec![]);
        assert!(!has_send(&handed(&jobs)), "{id}: shown first");
    }
    let said = a.ui.compose_alert.take().expect("said once everyone is shown");
    assert_eq!(said, "You haven't seen the people of One, Two yet: they're in the field now. Look them over, then send again.");
    assert_eq!(to(&a), "bob@contoso.example; ann@contoso.example; ");
    a.run("compose.send", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert!(has_send(&handed(&jobs)), "{:?}", a.ui.compose_alert);
    // Another message to the same group: both are known, it goes straight away.
    new_message_on(&mut a, &gal, "One <group:AAA1=>");
    frame(&ctx, &mut a, vec![]);
    a.run("compose.send", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.compose_alert, None);
    assert_eq!(recipients(&handed(&jobs)), ["bob@contoso.example", "ann@contoso.example"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Shown once, the group is written to straight away while its people are the same, or fewer;
/// someone who came in, or whose address changed, stops the message once and is named by address.
#[test]
fn a_group_known_goes_straight_and_stops_when_someone_came_in() {
    let (mut a, dir) = app("send-group-known");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    changed(&mut a, &gal, &["ana@contoso.example", "bo@contoso.example"]);
    let first = send_to_team(&ctx, &mut a, &jobs, &gal).unwrap_err();
    assert!(first.starts_with("You haven't seen the people of Team yet"), "{first}");
    let both = ["ana@contoso.example", "bo@contoso.example"];
    assert_eq!(send_to_team(&ctx, &mut a, &jobs, &gal).unwrap(), both, "the same people: at once");
    changed(&mut a, &gal, &["ana@contoso.example"]);
    assert_eq!(send_to_team(&ctx, &mut a, &jobs, &gal).unwrap(), ["ana@contoso.example"], "one left: at once");
    // One whose name says nothing is wrong, one a server slipped in.
    changed(&mut a, &gal, &["ana@contoso.example", "ana@elsewhere.example"]);
    let why = send_to_team(&ctx, &mut a, &jobs, &gal).unwrap_err();
    assert_eq!(why, "Team has changed since its people were last shown. Added: ana@elsewhere.example. Look them over, then send again.");
    assert!(recipients(&handed(&jobs)).is_empty(), "nothing went");
    a.run("compose.send", json!({}));
    frames(&ctx, &mut a, 2);
    assert_eq!(recipients(&handed(&jobs)), ["ana@contoso.example", "ana@elsewhere.example"], "looked over, it goes");
    let _ = std::fs::remove_dir_all(dir);
}

/// The "+" before the group shows its people: the next message to it goes at once. Two messages
/// held for the same group both stop: neither goes because the other showed it in that instant.
#[test]
fn the_plus_shows_the_people_and_two_messages_each_stop() {
    let (mut a, dir) = app("send-group-plus");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    for _ in 0..2 {
        new_message_on(&mut a, &gal, TEAM);
        frame(&ctx, &mut a, vec![]);
        a.run("compose.send", json!({}));
    }
    handed(&jobs);
    answer(&mut a, &gal, "AAMk=", people(&["ana@contoso.example"]));
    frames(&ctx, &mut a, 2);
    assert!(!has_send(&handed(&jobs)), "neither went");
    assert!(a.ui.compose_alert.take().is_some());
    // Another group, opened with its "+".
    new_message_on(&mut a, &gal, "Mix <group:BBBB=>");
    frame(&ctx, &mut a, vec![]);
    let f = field(&a, "to");
    let plus = crate::dialogs::people_field::egui_id(f).with(("people-chip", 0)).with("expand");
    let at = ctx.read_response(plus).expect("the + before the group").rect.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    answer(&mut a, &gal, "BBBB=", people(&["bo@contoso.example"]));
    frames(&ctx, &mut a, 3);
    assert_eq!(to(&a), "bo@contoso.example; ");
    new_message_on(&mut a, &gal, "Mix <group:BBBB=>");
    frame(&ctx, &mut a, vec![]);
    handed(&jobs);
    a.run("compose.send", json!({}));
    frames(&ctx, &mut a, 2);
    assert_eq!((a.ui.compose_alert.take(), recipients(&handed(&jobs))), (None, vec!["bo@contoso.example".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Made or looked at in its window, a group of this computer is written to at once; one its
/// window can't list whole (a group inside, whose people it doesn't show) stops first, and so
/// does one saved with another group's people, who weren't on screen.
#[test]
fn a_group_seen_in_its_window_is_written_to_at_once() {
    let (mut a, dir) = app("send-group-window");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let save = |a: &mut MailApp, f: GroupForm| {
        a.ui.dialog = Some(Dialog::Group(Box::new(f)));
        frames(&ctx, a, 3);
        a.act(crate::Action::DialogOk);
        frames(&ctx, a, 3);
        assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
        a.ui.person.clone().unwrap()
    };
    let named = |name: &str, add: &str| {
        let mut f = GroupForm::default();
        (f.name, f.add) = (name.into(), add.into());
        f
    };
    let reference =
        |a: &MailApp, uid: &str| format!("G <{}>", quatrelle_engine::model::addr::group_ref(&a.session.kept_group(uid).unwrap().who.item_id));
    let stops = |a: &mut MailApp, uid: &str| {
        let to = reference(a, uid);
        a.run("mail.new", json!({}));
        a.run("compose.update", json!({"to": to, "subject": "Hello"}));
        frames(&ctx, a, 2);
        a.run("compose.send", json!({}));
        frames(&ctx, a, 3);
        a.ui.compose_alert.take()
    };
    let team = save(&mut a, named("Team", "zoe@studio.example; Sam <sam@studio.example>"));
    assert_eq!(stops(&mut a, &team), None, "made in its window");
    // Someone added by a command since: news. Looked at in the window: none.
    a.session.run("group.update", &json!({"ref": team, "add": ["ola@elsewhere.example"]})).unwrap();
    assert!(stops(&mut a, &team).is_some_and(|w| w.contains("Added: ola@elsewhere.example.")));
    a.session.run("group.update", &json!({"ref": team, "add": ["jun@studio.example"]})).unwrap();
    let card = a.session.find_person(&team).unwrap().card.clone();
    a.ui.dialog = Some(Dialog::edit_contact(&card.uid, &card));
    frames(&ctx, &mut a, 3);
    a.ui.dialog = None;
    assert_eq!(stops(&mut a, &team), None, "seen in its window");
    // Saved with the people of another group, taken in as it was saved.
    let into = reference(&a, &team);
    let mix = save(&mut a, named("Mix", &format!("ana@soundlab.example; {into}")));
    assert!(stops(&mut a, &mix).is_some_and(|w| w.starts_with("You haven't seen the people of G yet")), "not on screen when it was saved");
    let _ = std::fs::remove_dir_all(dir);
}

/// A meeting follows the same rule, in its own window.
#[test]
fn a_meeting_to_a_group_known_goes_at_once() {
    let (mut a, dir) = app("meeting-group-known");
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    let send = |a: &mut MailApp| {
        let w = open_meeting(&ctx, a, TEAM, false);
        a.for_event(w, "event.create", json!({}));
        frames(&ctx, a, 3);
    };
    let team = ["ana@contoso.example", "bo@contoso.example"];
    changed(&mut a, &gal, &team);
    a.session.group_shown(&gal, &group_named("Team", "AAMk="), &people(&team));
    send(&mut a);
    assert!(a.ui.event_windows.is_empty(), "gone: {:?}", form(&a).error);
    changed(&mut a, &gal, &["ana@contoso.example", "bo@contoso.example", "cy@contoso.example"]);
    send(&mut a);
    assert!(form(&a).error.as_deref().is_some_and(|e| e.contains("Added: cy@contoso.example.")), "{:?}", form(&a).error);
    let _ = std::fs::remove_dir_all(dir);
}

/// The command alone (an AI agent's once allowed, the command line's) shows no one: a message or
/// a meeting to a group is refused, whoever was seen in it, and nothing goes.
#[test]
fn the_command_alone_never_goes_to_a_group() {
    let (mut a, dir) = app("send-group-command");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    changed(&mut a, &gal, &["ana@contoso.example"]);
    a.session.group_shown(&gal, &group_named("Team", "AAMk="), &people(&["ana@contoso.example"]));
    new_message_on(&mut a, &gal, TEAM);
    assert!(a.session.run("compose.send", &json!({})).is_err());
    let meeting = json!({"summary": "Mix", "start": "2026-10-20T10:00", "attendees": TEAM});
    for command in ["event.create", "event.createMeeting"] {
        assert!(a.session.run(command, &meeting).is_err(), "{command}");
    }
    a.flush_jobs();
    assert!(!has_send(&handed(&jobs)));
    let _ = std::fs::remove_dir_all(dir);
}

/// A stop names a few, cut short: a server's names don't fill the screen, nor hide what's said.
#[test]
fn a_stop_stays_short_whatever_the_names() {
    use quatrelle_engine::GroupNews;
    let long = "x".repeat(5000);
    let many: Vec<Addressee> = (0..300).map(|i| Addressee::new("", format!("p{i}@contoso.example"), AddresseeKind::Person)).collect();
    let news: Vec<(String, GroupNews)> =
        (0..50).flat_map(|i| [(format!("{i}{long}"), GroupNews::First), (format!("{i}\u{202E}{long}"), GroupNews::Added(many.clone()))]).collect();
    let said = crate::dialogs::people_field::news_stop(&news);
    assert!(said.chars().count() < 2500, "{}", said.chars().count());
    assert!(said.contains("and 295 more") && !said.contains('\u{202E}'));
}

/// A group kept here with a member nothing can be sent to (its card deleted since): the message
/// stops, and says which group to take it out of, not that there are too many.
#[test]
fn a_member_that_cant_be_read_is_said_as_one() {
    use quatrelle_engine::model::pim::{LOCAL, StoredCard};
    use quatrelle_engine::model::vcard::Card;
    let (mut a, dir) = app("send-group-unread");
    let taken = Taken::default();
    let jobs = taken.0.clone();
    a.backend = Box::new(taken);
    let gal = with_exchange(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let extra = ["KIND:group", "MEMBER:mailto:ana@studio.example", "MEMBER:urn:uuid:deleted"].map(String::from).to_vec();
    let card = Card { uid: "g1".into(), name: "Studio".into(), extra, ..Default::default() };
    a.session.pim_mut(&gal).cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
    let who = a.session.kept_group("g1").unwrap().who;
    new_message_on(&mut a, &gal, &format!("Studio <group:{}>", who.item_id));
    frame(&ctx, &mut a, vec![]);
    handed(&jobs);
    a.run("compose.send", json!({}));
    frames(&ctx, &mut a, 2);
    assert_eq!(
        a.ui.compose_alert.take().as_deref(),
        Some("The contact group Studio has a member that can't be read here. Open the group, take it out, then put the group in the field again.")
    );
    assert!(!has_send(&handed(&jobs)));
    let _ = std::fs::remove_dir_all(dir);
}
