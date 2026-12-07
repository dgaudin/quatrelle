// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The contacts field in a meeting's window (`pim_dialogs/meeting.rs`): its Required, Optional and
//! Rooms lines, a room typed among the guests moved to Rooms, the Room Finder and the Rooms line
//! kept in step, and the Select Attendees and Resources dialog's rows.

use quatrelle_engine::FieldId;
use quatrelle_engine::model::{Addressee, AddresseeKind};

use super::message::{chip_named, focus_field, text_with};
use super::*;
use crate::dialogs::people_field::{accepts_of, egui_id, meeting_field};
use crate::pim_dialogs::{EventForm, Line, line_button_id};

pub(super) const SIZE: egui::Vec2 = egui::vec2(1280.0, 900.0);

pub(super) const LAB: &str = "sound.lab@studio.example";

pub(super) fn frames(ctx: &egui::Context, a: &mut MailApp, n: usize) {
    for _ in 0..n {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

/// A new meeting with `guests` in Required, open in its window (`finder`: its Room Finder open);
/// the window's number.
pub(super) fn open_meeting(ctx: &egui::Context, a: &mut MailApp, guests: &str, finder: bool) -> u64 {
    frame_sized(ctx, a, vec![], SIZE);
    let mut d = Dialog::new_event(&a.session, Some(NOW + 2 * 3600));
    if let Dialog::Event(f) = &mut d {
        f.summary = "Foley review".into();
        f.inviting = true;
        f.guests = guests.into();
        if finder {
            f.finder = Some(crate::pim_dialogs::RoomFinderUi::default());
        }
    }
    a.ui.dialog = Some(d);
    frames(ctx, a, 3);
    a.ui.event_windows.first().map_or(0, |(w, _)| *w)
}

pub(super) fn form(a: &MailApp) -> &EventForm {
    &a.ui.event_windows[0].1
}

/// What the meeting books: its rooms' addresses.
pub(super) fn booked(a: &MailApp) -> Vec<String> {
    form(a).rooms.iter().map(|(_, e)| e.clone()).collect()
}

/// Type `text` in the field, its input given the keyboard first; a few frames after.
pub(super) fn type_in(ctx: &egui::Context, a: &mut MailApp, field: FieldId, text: &str) {
    focus_field(ctx, field);
    frame_sized(ctx, a, vec![], SIZE);
    frame_sized(ctx, a, vec![Event::Text(text.into())], SIZE);
    frames(ctx, a, 3);
}

/// Why the field's chip of `address` is refused (`Some(None)`: taken), if the field holds one.
fn refusal(a: &MailApp, field: FieldId, address: &str) -> Option<Option<String>> {
    a.ui.people.pieces(field).iter().find_map(|p| match p {
        Piece::Chip { who, refused } if who.address == address => Some(refused.clone()),
        _ => None,
    })
}

/// Whether the field's input stays where it is from a frame to the next: a line laid out wider
/// than its row grows the window it's in by as much every frame (an embedded window, as in the
/// browser).
fn steady(ctx: &egui::Context, a: &mut MailApp, field: FieldId) -> bool {
    let rect = |ctx: &egui::Context| ctx.read_response(input_id(egui_id(field))).map(|r| r.rect);
    frame_sized(ctx, a, vec![], SIZE);
    let before = rect(ctx);
    frame_sized(ctx, a, vec![], SIZE);
    before.is_some() && rect(ctx) == before
}

/// How far under its input the field's underline is drawn (the line under the field's lines,
/// from where its input starts when it holds nothing).
fn underline_gap(ctx: &egui::Context, a: &mut MailApp, field: FieldId) -> Option<f32> {
    let shapes = frame_shapes(ctx, a, vec![], SIZE);
    let input = ctx.read_response(input_id(egui_id(field))).map(|r| r.rect)?;
    let flat = |p: &[egui::Pos2; 2]| (p[0].y - p[1].y).abs() < 0.5 && (p[0].x - input.left()).abs() < 1.5 && p[0].y > input.top();
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::LineSegment { points, .. } if flat(points) => Some(points[0].y - input.bottom()),
            _ => None,
        })
        .min_by(f32::total_cmp)
}

/// A click on the field's chip `i` opens its card; its Remove takes the chip out.
fn remove_chip(ctx: &egui::Context, a: &mut MailApp, field: FieldId, i: usize) {
    let chip = ctx.read_response(egui_id(field).with(("people-chip", i))).map(|r| r.rect.center()).expect("the chip is drawn");
    click_at(ctx, a, chip, 1, SIZE);
    let remove = settled_text_at(ctx, a, "Remove", SIZE).expect("the chip's card offers Remove");
    click_at(ctx, a, remove, 1, SIZE);
}

/// A meeting's Required line is the contacts field: its guests are chips, a name typed is
/// suggested, and Ctrl+K checks the line in the meeting's window (`people.resolve` with its text),
/// never Check Names on a message written meanwhile.
#[test]
fn meeting_lines_are_contacts_fields() {
    let (mut a, dir) = app("meeting-lines");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    // A message being written, a name left in its To: Check Names on it would mark it.
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "nobody here"}));
    let compose_to = FieldId { window: a.session.compose.as_ref().map_or(0, |c| c.id), name: "to" };
    let w = open_meeting(&ctx, &mut a, "Zoe Park <zoe@studio.example>, sam@studio.example", false);
    let required = meeting_field(w, "required");
    let p = a.ui.people.pieces(required).to_vec();
    assert!(p.len() == 2 && p.iter().all(|p| matches!(p, Piece::Chip { refused: None, .. })), "two chips: {p:?}");
    assert!(chip_named(&p[0], "Zoe Park"), "{p:?}");
    assert!(steady(&ctx, &mut a, required) && steady(&ctx, &mut a, meeting_field(w, "rooms")), "the lines fit their rows");
    let gap = underline_gap(&ctx, &mut a, meeting_field(w, "optional"));
    assert!(gap.is_some_and(|g| g <= 8.0), "the line's underline is under it, not in the next row: {gap:?}");
    // Typing suggests.
    type_in(&ctx, &mut a, required, "zo");
    assert!(a.ui.people.suggestions(required).iter().any(|s| s.who.address == "zoe@studio.example"), "{:?}", a.ui.people.suggestions(required));
    // Ctrl+K checks what's typed in the line itself.
    frame_sized(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE), key(Key::Backspace, Modifiers::NONE)], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::Text("nobody here".into())], SIZE);
    frame_sized(&ctx, &mut a, vec![key(Key::K, Modifiers::COMMAND)], SIZE);
    frames(&ctx, &mut a, 3);
    let p = a.ui.people.pieces(required).to_vec();
    assert!(p.len() == 3 && text_with(&p[2], "nobody here", Some(PieceError::NotFound)), "checked in the line: {p:?}");
    assert!(form(&a).guests.contains("nobody here"), "{}", form(&a).guests);
    let left = a.ui.people.pieces(compose_to).to_vec();
    assert!(left.len() == 1 && text_with(&left[0], "nobody here", None), "the message's To wasn't checked: {left:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The lesson of the search bug of 2026-10-30, in a meeting: thirty guests are parsed once, not
/// on every frame, and once more when a guest is typed and closed.
#[test]
fn meeting_lines_parse_once_per_change_not_per_frame() {
    let (mut a, dir) = app("meeting-parse-once");
    let ctx = egui::Context::default();
    let many: Vec<String> = (0..30).map(|i| format!("Person {i} <p{i}@studio.example>")).collect();
    let w = open_meeting(&ctx, &mut a, &many.join("; "), false);
    let required = meeting_field(w, "required");
    frames(&ctx, &mut a, 10);
    assert_eq!(a.ui.people.pieces(required).len(), 30);
    assert_eq!(a.ui.people.syncs(required), 1, "idle frames parse nothing");
    type_in(&ctx, &mut a, required, "zoe@studio.example;");
    frames(&ctx, &mut a, 5);
    assert_eq!(a.ui.people.pieces(required).len(), 31, "{:?}", a.ui.people.pieces(required).last());
    assert_eq!(a.ui.people.syncs(required), 2, "parsed once more, for the guest closed");
    let _ = std::fs::remove_dir_all(dir);
}

/// A room typed among the guests is no guest: it leaves Required for Rooms (the window asked its
/// account's rooms, so it's known without the Room Finder), the place follows, and the line says
/// where it went.
#[test]
fn a_room_typed_among_the_guests_moves_to_rooms() {
    let (mut a, dir) = app("meeting-room-moved");
    let ctx = egui::Context::default();
    let w = open_meeting(&ctx, &mut a, "zoe@studio.example", false);
    assert!(a.session.rooms_now("sample").is_some(), "the meeting asked for its account's rooms");
    let required = meeting_field(w, "required");
    type_in(&ctx, &mut a, required, "Sound Lab <sound.lab@studio.example>;");
    frames(&ctx, &mut a, 3);
    let f = form(&a);
    assert!(f.guests.contains("zoe@studio.example") && !f.guests.contains("sound.lab"), "{}", f.guests);
    assert_eq!(f.rooms, [("Sound Lab".to_string(), LAB.to_string())]);
    assert_eq!(f.location, "Sound Lab", "the place follows the rooms");
    assert_eq!(a.ui.people.note(required), Some("Sound Lab was moved to Rooms"));
    assert!(settled_text_at(&ctx, &mut a, "Sound Lab was moved to Rooms", SIZE).is_some(), "said under the line");
    let rooms = meeting_field(w, "rooms");
    assert!(a.ui.people.pieces(rooms).iter().any(|p| chip_named(p, "Sound Lab")), "{:?}", a.ui.people.pieces(rooms));
    let _ = std::fs::remove_dir_all(dir);
}

/// The Rooms line books a room or an address typed in full (an equipment, a mailbox only the
/// owner knows is one), and refuses a person picked by name and a list.
#[test]
fn the_rooms_field_takes_rooms_and_addresses_and_refuses_the_rest() {
    let (mut a, dir) = app("meeting-rooms-field");
    // A list the directory told about.
    let team = Addressee::new("Design Team", "team@contoso.example", AddresseeKind::DistributionList);
    a.session.apply(MailEvent::DirectoryPeople { account: "sample".into(), query: "team".into(), people: vec![team], more: false, error: None });
    let ctx = egui::Context::default();
    let w = open_meeting(&ctx, &mut a, "", false);
    let rooms = meeting_field(w, "rooms");
    let not_a_room = Some(Some("This isn't a room".to_string()));
    // A person picked by name (Ctrl+K settles "Zoe" as the Zoe known here): red, not booked.
    type_in(&ctx, &mut a, rooms, "Zoe");
    frame_sized(&ctx, &mut a, vec![key(Key::K, Modifiers::COMMAND)], SIZE);
    frames(&ctx, &mut a, 3);
    assert_eq!(refusal(&a, rooms, "zoe@studio.example"), not_a_room, "{:?}", a.ui.people.pieces(rooms));
    assert!(a.ui.people.blocked(rooms) && booked(&a).is_empty());
    // Taken out again (Backspace twice).
    frame_sized(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)], SIZE);
    frame_sized(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)], SIZE);
    frames(&ctx, &mut a, 2);
    assert!(a.ui.people.pieces(rooms).is_empty(), "{:?}", a.ui.people.pieces(rooms));
    // An address typed in full: booked, an equipment's as a mailbox's.
    type_in(&ctx, &mut a, rooms, "beamer@studio.example;");
    assert_eq!(booked(&a), ["beamer@studio.example"]);
    assert_eq!(form(&a).location, "beamer@studio.example", "the place follows the rooms");
    type_in(&ctx, &mut a, rooms, "zoe@studio.example;");
    assert_eq!(booked(&a), ["beamer@studio.example", "zoe@studio.example"]);
    assert_eq!(refusal(&a, rooms, "zoe@studio.example"), Some(None), "typed in full: taken");
    // A known list: red.
    type_in(&ctx, &mut a, rooms, "team@contoso.example;");
    assert_eq!(refusal(&a, rooms, "team@contoso.example"), not_a_room, "{:?}", a.ui.people.pieces(rooms));
    assert_eq!(booked(&a).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The Room Finder and the Rooms line book the same rooms: one booked in the finder is a chip on
/// the line, a chip removed frees it, and the place follows the rooms until it's typed by hand.
#[test]
fn the_rooms_field_and_the_room_finder_stay_in_step() {
    use crate::pim_dialogs::rooms::room_row_id;
    let (mut a, dir) = app("meeting-rooms-finder");
    let ctx = egui::Context::default();
    let w = open_meeting(&ctx, &mut a, "", true);
    let rooms = meeting_field(w, "rooms");
    assert!(steady(&ctx, &mut a, rooms), "the line and the Room Finder's toggle fit their row");
    let row = ctx.read_response(room_row_id(w, LAB)).map(|r| r.rect.center()).expect("the Sound Lab in the Room Finder");
    click_at(&ctx, &mut a, row, 2, SIZE);
    frames(&ctx, &mut a, 2);
    assert_eq!(booked(&a), [LAB]);
    assert_eq!(form(&a).location, "Sound Lab");
    assert!(a.ui.people.pieces(rooms).iter().any(|p| chip_named(p, "Sound Lab")), "{:?}", a.ui.people.pieces(rooms));
    // Its chip removed: freed, and the place follows.
    remove_chip(&ctx, &mut a, rooms, 0);
    assert!(booked(&a).is_empty() && a.ui.people.pieces(rooms).is_empty(), "{:?}", a.ui.people.pieces(rooms));
    assert_eq!(form(&a).location, "", "the place follows the rooms");
    // A place typed by hand stays when the room is booked again.
    a.ui.event_windows[0].1.location = "Online".into();
    let row = ctx.read_response(room_row_id(w, LAB)).map(|r| r.rect.center()).expect("the Sound Lab in the Room Finder");
    click_at(&ctx, &mut a, row, 2, SIZE);
    frames(&ctx, &mut a, 2);
    assert_eq!(booked(&a), [LAB]);
    assert_eq!(form(&a).location, "Online");
    assert!(a.ui.people.pieces(rooms).iter().any(|p| chip_named(p, "Sound Lab")), "{:?}", a.ui.people.pieces(rooms));
    let _ = std::fs::remove_dir_all(dir);
}

/// Select Attendees and Resources: its rows are the contacts field. A person put in Resources is
/// red and OK waits; a room picked there instead is booked at OK; Cancel leaves the meeting as it
/// was.
#[test]
fn the_attendees_dialog_rows_are_contacts_fields() {
    let (mut a, dir) = app("meeting-attendees-rows");
    let ctx = egui::Context::default();
    let w = open_meeting(&ctx, &mut a, "sam@studio.example", false);
    let open = |a: &MailApp| form(a).attendees_book.is_some();
    let at = ctx.read_response(line_button_id(w, Line::Required)).map(|r| r.rect.center()).expect("the Required button");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert_eq!(form(&a).attendees_book.as_ref().map(|b| b.target), Some(Line::Required));
    frames(&ctx, &mut a, 3);
    let (att_required, att_optional, att_rooms) = (meeting_field(w, "att-required"), meeting_field(w, "att-optional"), meeting_field(w, "att-rooms"));
    assert_eq!(refusal(&a, att_required, "sam@studio.example"), Some(None), "{:?}", a.ui.people.pieces(att_required));
    // Zoe picked in the list, then Resources ->: red, and OK waits.
    frame_sized(&ctx, &mut a, vec![Event::Text("zoe".into())], SIZE);
    let zoe = settled_text_at(&ctx, &mut a, "Zoe Park", SIZE).expect("Zoe in the list");
    click_at(&ctx, &mut a, zoe, 1, SIZE);
    let to_rooms = settled_text_at(&ctx, &mut a, "Resources ->", SIZE).expect("the Resources button");
    click_at(&ctx, &mut a, to_rooms, 1, SIZE);
    assert_eq!(refusal(&a, att_rooms, "zoe@studio.example"), Some(Some("This isn't a room".to_string())), "{:?}", a.ui.people.pieces(att_rooms));
    let ok = settled_text_at(&ctx, &mut a, "OK", SIZE).expect("OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    assert!(open(&a) && booked(&a).is_empty(), "OK is disabled while a row holds what it doesn't take");
    // Taken out, and a room picked in its stead (a suggestion): OK books it.
    remove_chip(&ctx, &mut a, att_rooms, 0);
    assert!(a.ui.people.pieces(att_rooms).is_empty(), "{:?}", a.ui.people.pieces(att_rooms));
    type_in(&ctx, &mut a, att_rooms, "sound");
    assert_eq!(a.ui.people.suggestions(att_rooms).first().map(|s| s.who.address.as_str()), Some(LAB));
    frame_sized(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], SIZE);
    frames(&ctx, &mut a, 2);
    assert_eq!(refusal(&a, att_rooms, LAB), Some(None), "{:?}", a.ui.people.pieces(att_rooms));
    let ok = settled_text_at(&ctx, &mut a, "OK", SIZE).expect("OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    assert!(!open(&a), "closed");
    assert_eq!(booked(&a), [LAB]);
    assert!(form(&a).guests.contains("sam@studio.example"), "{}", form(&a).guests);
    // Cancel: the meeting as it was.
    let before = (form(&a).guests.clone(), form(&a).optional.clone(), form(&a).rooms.clone());
    let at = ctx.read_response(line_button_id(w, Line::Optional)).map(|r| r.rect.center()).expect("the Optional button");
    click_at(&ctx, &mut a, at, 1, SIZE);
    frames(&ctx, &mut a, 3);
    type_in(&ctx, &mut a, att_optional, "zoe@studio.example;");
    assert!(a.ui.people.pieces(att_optional).iter().any(|p| chip_named(p, "Zoe Park")), "{:?}", a.ui.people.pieces(att_optional));
    let cancel = settled_text_at(&ctx, &mut a, "Cancel", SIZE).expect("Cancel");
    click_at(&ctx, &mut a, cancel, 1, SIZE);
    assert!(!open(&a));
    assert_eq!((form(&a).guests.clone(), form(&a).optional.clone(), form(&a).rooms.clone()), before);
    let _ = std::fs::remove_dir_all(dir);
}

/// A list's members are entries like any other: among a meeting's guests, a room in a contact
/// group expanded at sending moves to Rooms, and a member the line doesn't take is red.
#[test]
fn a_lists_members_are_checked_as_any_entry() {
    let (mut a, dir) = app("meeting-members");
    let gal = with_exchange(&mut a);
    let wid = 4;
    let required = meeting_field(wid, "required");
    let (mut guests, mut optional, mut rooms) = ("Dupont family <group:AAMk=>".to_string(), String::new(), String::new());
    let lines = [("required", &mut guests), ("optional", &mut optional), ("rooms", &mut rooms)];
    assert!(a.ui.people.gate_meeting(&mut a.session, wid, &gal, lines, 1.0), "held for the group's members");
    let members = vec![
        Addressee::new("Anne Dupont", "anne@contoso.example", AddresseeKind::Person),
        Addressee::new("Salle Seine", "room.seine@contoso.example", AddresseeKind::Room),
        Addressee::new("News", "news@contoso.example", AddresseeKind::PublicFolder),
    ];
    a.session.apply(MailEvent::ListExpanded {
        account: gal.clone(),
        address: String::new(),
        item_id: Some("AAMk=".into()),
        members,
        more: false,
        total: 3,
        error: None,
    });
    a.ui.people.prepare(&mut a.session, required, Some(&gal), accepts_of("required"), &guests);
    assert_eq!(refusal(&a, required, "anne@contoso.example"), Some(None));
    assert_eq!(refusal(&a, required, "news@contoso.example"), Some(Some("Only people, lists and groups can be invited".to_string())));
    assert_eq!(refusal(&a, required, "room.seine@contoso.example"), None, "out of the guests: {:?}", a.ui.people.pieces(required));
    let moved = a.ui.people.take_moved(required);
    assert!(moved.len() == 1 && moved[0].address == "room.seine@contoso.example", "{moved:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #378: a saved meeting opened again shows every guest in Required as a chip — the last
/// was text, `Name <address>` on a line of its own, the form having been filled with no separator
/// after it. Reply with meeting fills it the same way.
#[test]
fn a_reopened_meetings_last_guest_is_a_chip() {
    let (mut a, dir) = app("guest-chips-reopened");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let made = a.session.run(
        "event.create",
        &json!({"summary": "Stand-up", "start": "2026-10-20T10:00", "end": "2026-10-20T10:30",
            "attendees": "Zoe Park <zoe@studio.example>, \"Lee, Ann\" <ann@x.example>, Kim Bo <kim@x.example>"}),
    );
    assert!(made.is_ok(), "{made:?}");
    let e = a.session.agenda(NOW, NOW + 60 * 86_400).into_iter().find(|i| i.summary == "Stand-up").expect("made");
    // As the form is filled, before any frame: a separator after the last, so each is a chip.
    let raw = EventForm::open(&a.session, &e.uid, e.occurrence).expect("opened");
    assert!(raw.guests.ends_with("; "), "a separator after the last: {}", raw.guests);
    a.ui.dialog = Some(Dialog::Event(Box::new(raw)));
    frames(&ctx, &mut a, 3);
    let f = form(&a);
    let field = meeting_field(f.window, "required");
    let pieces = a.ui.people.pieces(field);
    let chips = pieces.iter().filter(|p| matches!(p, Piece::Chip { .. })).count();
    let texts = pieces.iter().filter(|p| matches!(p, Piece::Text { .. })).count();
    assert_eq!((chips, texts), (3, 0), "every guest a chip, none still being typed: {}", f.guests);
    // Saved again as it is: the same three guests.
    let sent = f.params()["attendees"].as_str().unwrap_or_default().to_string();
    assert_eq!(quatrelle_engine::model::addr::parse_list(&sent).map(|l| l.len()), Ok(3), "{sent}");
    // Reply with meeting: the people the message went to, each a chip too.
    let k = a.session.list.first().map(|m| m.key.clone()).expect("a message");
    a.run("list.open", json!({"key": k.to_id()}));
    let parsed = a.session.reading.as_ref().and_then(|r| r.parsed.clone()).expect("read");
    let Dialog::Event(mf) = Dialog::meeting_from(&a.session, &parsed) else { panic!("not the event form") };
    assert!(mf.guests.is_empty() || mf.guests.ends_with("; "), "{}", mf.guests);
    let _ = std::fs::remove_dir_all(dir);
}

/// What is drawn, with where: its text and rect.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
        match s {
            egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
            s => out.push(s),
        }
    }
    let mut shapes = Vec::new();
    for s in &frame_shapes(ctx, a, vec![], SIZE) {
        flat(s.clone(), &mut shapes);
    }
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
            _ => None,
        })
        .collect()
}

/// Issue #384: a meeting lists its guests by their answers, above its notes: the organizer
/// first (once, though Exchange lists them among the guests too), then those who accepted, said
/// maybe, declined and haven't answered, each group with how many, each guest by name with
/// their photo or initials. They were one line of text under the notes.
#[test]
fn a_meetings_guests_are_listed_by_their_answers() {
    let (mut a, dir) = app("guest-answers");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let made = a.session.run(
        "event.create",
        &json!({"summary": "Grading", "start": "2026-10-20T10:00", "end": "2026-10-20T11:00", "description": "Bring the reels.",
            "attendees": "riley@studio.example"}),
    );
    let uid = made.ok().and_then(|r| r["uid"].as_str().map(str::to_string)).expect("made");
    let guest = |name: &str, email: &str, partstat: &str| quatrelle_engine::model::ical::Attendee {
        name: name.into(),
        email: email.into(),
        partstat: partstat.into(),
        ..Default::default()
    };
    for e in a.session.pim.get_mut("sample").expect("its calendar").events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.organizer = Some(guest("Ann Lowe", "ann@x.example", ""));
        e.event.attendees = vec![
            guest("Ann Lowe", "ann@x.example", "ACCEPTED"),
            guest("Zoe Park", "zoe@studio.example", "ACCEPTED"),
            guest("Riley Moreno", "riley@studio.example", "ACCEPTED"),
            guest("Kim Bo", "kim@x.example", "TENTATIVE"),
            guest("", "ops@x.example", "NEEDS-ACTION"),
        ];
    }
    let start = a.session.find_event(&uid).map(|(_, e)| e.event.start).expect("kept");
    a.ui.dialog = Some(Dialog::open_event(&a.session, &uid, start).expect("opened"));
    frames(&ctx, &mut a, 3);
    let texts = drawn(&ctx, &mut a);
    let y = |w: &str| texts.iter().find(|d| d.0 == w).map(|d| d.1.center().y).unwrap_or_else(|| panic!("no {w:?}"));
    let x = |w: &str| texts.iter().find(|d| d.0 == w).map(|d| d.1).unwrap_or_else(|| panic!("no {w:?}"));
    // A guest's name can be drawn twice (a chip in the Invite line too): the list's, the highest.
    let x_top =
        |w: &str| texts.iter().filter(|d| d.0 == w).map(|d| d.1).min_by(|a, b| a.top().total_cmp(&b.top())).unwrap_or_else(|| panic!("no {w:?}"));
    assert!((y("Organizer") - y("Guests")).abs() < 12.0, "on the Guests row");
    for w in ["Organizer", "Ann Lowe", "Accepted: 2", "Zoe Park", "Riley Moreno", "Tentative: 1", "Kim Bo", "No answer yet: 1", "ops@x.example"] {
        let _ = y(w);
    }
    assert!(y("Accepted: 2") < y("Tentative: 1") && y("Tentative: 1") < y("No answer yet: 1"), "the groups in their order");
    // Each guest after its group's heading.
    let head = x("Accepted: 2");
    assert!((x_top("Zoe Park").center().y - head.center().y).abs() < 6.0 && x_top("Zoe Park").left() > head.right(), "after the heading");
    assert!((x_top("Riley Moreno").center().y - x_top("Zoe Park").center().y).abs() < 4.0, "side by side");
    let th = x("Tentative: 1");
    assert!(x_top("Kim Bo").left() > th.right() || x_top("Kim Bo").top() >= th.bottom() - 2.0, "with its group's heading");
    assert_eq!(texts.iter().filter(|d| d.0 == "Ann Lowe").count(), 1, "the organizer once");
    // Their initials where there's no photo; one with no name, their address's first letter.
    assert!(["AL", "KB", "O"].iter().all(|i| texts.iter().any(|d| d.0 == *i)) && !texts.iter().any(|d| d.0 == "OE"));
    assert!(!texts.iter().any(|d| d.0.starts_with("Declined")), "no group for no one");
    assert!(y("No answer yet: 1") < y("Bring the reels."), "above the notes");
    assert!(!texts.iter().any(|d| d.0.starts_with("Attendees:") || d.0.starts_with("Organizer:")), "not a line of text any more");
    let _ = std::fs::remove_dir_all(dir);
}
