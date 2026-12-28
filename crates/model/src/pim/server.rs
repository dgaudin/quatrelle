// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What happens to an account's calendars and address books when its calendar server changes.

use super::*;

impl Pim {
    /// The calendar server changed (an account moving to Microsoft Graph): what came from the
    /// old one goes, except what was changed here and not yet sent, which is kept in the calendar,
    /// contacts and tasks on this computer (it would otherwise go to the old server with the new
    /// account's password, or be lost). Calendars subscribed to by their links, other people's
    /// opened here, and the task lists and address books made on this computer (`local:<n>`, an
    /// IMAP account's) aren't the server's: they stay with what's in them, as this computer has
    /// their only copy. Where the homes are is looked for again.
    pub fn leave_server(&mut self) {
        let mut kept_any = false;
        let stays = |calendar: &str| calendar == LOCAL || calendar.starts_with("shared:") || is_web_calendar(calendar);
        self.events.retain_mut(|e| {
            if stays(&e.calendar) {
                return true;
            }
            if !e.dirty {
                return false;
            }
            e.calendar = LOCAL.into();
            e.href.clear();
            e.etag.clear();
            e.dirty = false;
            e.was = None;
            kept_any = true;
            true
        });
        let book_stays = |book: &str| is_local_book(book) || book.starts_with("shared-book:");
        self.cards.retain_mut(|c| {
            if book_stays(&c.book) {
                return true;
            }
            if !c.dirty {
                return false;
            }
            c.book = LOCAL.into();
            c.href.clear();
            c.etag.clear();
            c.dirty = false;
            kept_any = true;
            true
        });
        // Those of its task lists; one in none, or in a list made here, is kept here.
        self.tasks.retain_mut(|t| {
            if t.list.is_empty() || is_local_task_list(&t.list) {
                return true;
            }
            t.list.clear();
            t.href.clear();
            t.etag.clear();
            std::mem::take(&mut t.dirty)
        });
        // What the old server was to do or had done goes with it.
        self.book_changes.clear();
        self.books_deleting.clear();
        self.card_bases.clear();
        self.moves_out.clear();
        self.deleted.clear();
        self.cancel_occurrences.clear();
        self.held.clear();
        self.task_lists.retain(|l| is_local_task_list(&l.id));
        self.task_list_changes.clear();
        self.task_moves.clear();
        self.others_tasks.clear();
        self.reminder_answers.clear();
        self.notes_state.clear();
        self.tasks_state.clear();
        self.calendars.retain(|c| stays(&c.id));
        self.books.retain(|b| book_stays(&b.id));
        if kept_any || self.calendars.is_empty() {
            if !self.calendars.iter().any(|c| c.id == LOCAL) {
                self.calendars.insert(
                    0,
                    CalendarInfo {
                        id: LOCAL.into(),
                        name: "Calendar".into(),
                        color: 0,
                        read_only: false,
                        ctag: String::new(),
                        group: String::new(),
                        main: false,
                        not_own: false,
                        sees_private: false,
                    },
                );
            }
            if !self.books.iter().any(|b| b.id == LOCAL) {
                self.books.insert(0, BookInfo { id: LOCAL.into(), name: "Contacts".into(), read_only: false, ctag: String::new() });
            }
        }
        self.caldav_home = None;
        self.carddav_home = None;
        self.dav_checked = None;
        self.dav_untrusted = None;
        self.dav_homes_checked = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical::CalEvent;
    use crate::pim::others::shared_calendar_id;
    use crate::vcard::Card;

    fn event(calendar: &str, dirty: bool) -> StoredEvent {
        StoredEvent { calendar: calendar.into(), event: CalEvent { uid: "u".into(), ..Default::default() }, dirty, ..Default::default() }
    }

    /// Leaving the server keeps what's on this computer alone or another person's, moves what was
    /// changed here and not yet sent to the local calendar, and drops what the old server had.
    #[test]
    fn leaving_the_server_keeps_only_whats_not_the_servers() {
        let web = web_calendar_id("https://holidays.example/de.ics");
        let mut p = Pim {
            calendars: vec![
                CalendarInfo { id: "/cal/work/".into(), name: "Work".into(), ..Default::default() },
                CalendarInfo { id: LOCAL.into(), name: "Calendar".into(), ..Default::default() },
                CalendarInfo { id: web.clone(), name: "Holidays".into(), read_only: true, ..Default::default() },
                CalendarInfo { id: shared_calendar_id("ann@studio.example"), name: "Ann".into(), read_only: true, ..Default::default() },
            ],
            books: vec![
                BookInfo { id: "/book/work/".into(), name: "Work".into(), ..Default::default() },
                BookInfo { id: LOCAL.into(), name: "Contacts".into(), ..Default::default() },
                BookInfo { id: "local:b1".into(), name: "Family".into(), ..Default::default() },
            ],
            task_lists: vec![
                TaskListInfo { id: "list-1".into(), name: "Work".into(), ..Default::default() },
                TaskListInfo { id: "local:x1".into(), name: "Garden".into(), ..Default::default() },
            ],
            events: vec![
                event("/cal/work/", false),
                event("/cal/work/", true),
                event(LOCAL, false),
                event(&web, false),
                event(&shared_calendar_id("ann@studio.example"), false),
            ],
            cards: vec![
                StoredCard { book: "/book/work/".into(), card: Card { name: "Bo".into(), ..Default::default() }, dirty: false, ..Default::default() },
                StoredCard { book: "/book/work/".into(), card: Card { name: "Cy".into(), ..Default::default() }, dirty: true, ..Default::default() },
                StoredCard { book: LOCAL.into(), card: Card { name: "Dee".into(), ..Default::default() }, ..Default::default() },
                StoredCard { book: "local:b1".into(), card: Card { name: "Eve".into(), ..Default::default() }, ..Default::default() },
            ],
            tasks: vec![
                StoredTask { list: "list-1".into(), dirty: false, ..Default::default() },
                StoredTask { list: "list-1".into(), dirty: true, ..Default::default() },
                StoredTask { list: String::new(), ..Default::default() },
                StoredTask { list: "local:x1".into(), ..Default::default() },
            ],
            deleted: vec![Tombstone { href: "gone".into(), ..Default::default() }],
            caldav_home: Some("https://dav.example/".into()),
            notes_state: "state".into(),
            ..Default::default()
        };
        p.leave_server();
        let cals: Vec<&str> = p.calendars.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(cals, [LOCAL, web.as_str(), shared_calendar_id("ann@studio.example").as_str()], "{cals:?}");
        assert_eq!(p.books.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [LOCAL, "local:b1"], "the book made here stays");
        let events: Vec<(&str, bool)> = p.events.iter().map(|e| (e.calendar.as_str(), e.dirty)).collect();
        assert_eq!(
            events,
            [(LOCAL, false), (LOCAL, false), (web.as_str(), false), (shared_calendar_id("ann@studio.example").as_str(), false)],
            "the dirty one on the server's calendar moved here, not dirty any more; the unchanged one there went"
        );
        let books: Vec<&str> = p.cards.iter().map(|c| c.book.as_str()).collect();
        assert_eq!(books, [LOCAL, LOCAL, "local:b1"], "the dirty one on the server's book moved here; the unchanged one there went");
        let tasks: Vec<&str> = p.tasks.iter().map(|t| t.list.as_str()).collect();
        assert_eq!(tasks, ["", "", "local:x1"], "the task of the server's list went unless changed here; the list made here kept its own");
        assert_eq!(p.task_lists.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["local:x1"], "the list made here stays");
        assert!(p.deleted.is_empty() && p.caldav_home.is_none() && p.notes_state.is_empty());
    }
}
