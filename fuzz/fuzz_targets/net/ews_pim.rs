// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Exchange's calendars, contacts, tasks and notes read as hostile XML: an appointment (its
//! times, pattern, guests, categories and reminder), an occurrence of a series changed on its own,
//! a contact card (its categories, private mark and flag), a note and a task, the folders of
//! contacts and of tasks a listing names, and the navigation shortcuts Outlook keeps for the calendars in
//! groups of its Calendar pane ([MS-OXOCFG] 2.2.9; their binary address book entry ids are
//! length-checked before they are read), and the room lists and rooms Exchange or grommunio
//! names (`GetRoomLists`, `GetRooms`). Guests, categories, deleted occurrences, folders,
//! shortcuts, room lists and rooms stay within their caps; nothing is read outside the bytes it
//! says it has.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::ews;
use quatrelle_net::{
    card_of, contact_folders_listed, event_of, exception_of, note_of, own_organizer, room_lists_read, rooms_read, shortcuts_checked,
    task_folders_listed, task_of,
};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let root = ews::parse(&text);
    let mut items = Vec::new();
    root.all("Message", &mut items);
    root.all("CalendarItem", &mut items);
    root.all("Contact", &mut items);
    root.all("Task", &mut items);
    for it in items.iter().take(512) {
        if let Some(e) = event_of(it) {
            assert!(!e.uid.is_empty(), "an event with no uid");
            assert!(e.attendees.len() <= 1500, "{} guests", e.attendees.len());
            assert!(e.categories.len() <= 20, "{} categories", e.categories.len());
            assert!(e.exdates.len() <= 1000, "{} deleted occurrences", e.exdates.len());
            assert!(e.end >= e.start, "{e:?}");
            assert!(e.rrule.as_ref().is_none_or(|r| r.len() <= 64 * 1024));
        }
        if let Some(x) = exception_of(it) {
            assert!(x.recurrence_id.is_some(), "an occurrence with no original start");
            assert!(x.rrule.is_none());
        }
        if let Some(c) = card_of(it) {
            assert!(c.categories.len() <= 20 && c.categories.iter().all(|x| x.chars().count() <= 100 && !x.trim().is_empty()));
            assert!(c.flag.as_ref().is_none_or(|f| f.due.is_empty() || f.due.len() == 10), "{:?}", c.flag);
        }
        let _ = note_of(it);
        if let Some(t) = task_of(it) {
            assert!(t.href.starts_with("task:"));
            assert!(t.task.categories.len() <= 64 * 1024);
        }
        // The account's own response as the organizer of its meetings.
        if let Some(mut e) = event_of(it) {
            own_organizer(&mut e, it, "zoe@studio.example");
            if let Some(o) = &e.organizer {
                assert!(o.email.contains('@'));
            }
        }
    }
    // Outlook's grouped calendars: the production read parser and the write parser, on the same
    // answer.
    let _ = shortcuts_checked(&root);
    // The folders of contacts under the Contacts, and of tasks under the Tasks, as a listing
    // names them.
    let mut answers = Vec::new();
    root.all("FindFolderResponseMessage", &mut answers);
    for m in answers.iter().take(16) {
        let books = contact_folders_listed(m);
        assert!(books.len() <= 64 && books.iter().all(|(id, name)| !id.is_empty() && id.len() <= 512 && name.chars().count() <= 120));
        let lists = task_folders_listed(m);
        assert!(lists.len() <= 64 && lists.iter().all(|(id, name)| !id.is_empty() && id.len() <= 512 && name.chars().count() <= 120));
    }
    // The room lists, and the rooms of one (under a list's name as long as any).
    use quatrelle_model::scheduling::{MAX_ROOM_LISTS, MAX_ROOMS, ROOM_ADDRESS_MAX, ROOM_NAME_MAX};
    if let Ok(lists) = room_lists_read(&root) {
        assert!(lists.len() <= MAX_ROOM_LISTS);
        assert!(lists.iter().all(|l| l.email.contains('@') && l.email.len() <= ROOM_ADDRESS_MAX && l.name.chars().count() <= ROOM_NAME_MAX));
    }
    if let Ok(rooms) = rooms_read(&root, &text) {
        assert!(rooms.len() <= MAX_ROOMS);
        assert!(rooms.iter().all(|r| r.email.contains('@') && r.name.chars().count() <= ROOM_NAME_MAX && r.list.chars().count() <= ROOM_NAME_MAX));
    }
});
