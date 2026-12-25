// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The contacts, calendar items, notes and tasks an import brings in. The account's own are in one document,
//! which the session writes whole from what it holds in memory: an import that wrote it too lost what was
//! changed there while it ran, and the session what the import had brought in. So the import keeps a document of
//! its own ([`IMPORT_PIM_DOC`]), written before its journal, and the session alone joins the two
//! ([`Pim::take_in`]) once the import ends, or as it opens after one cut short, saves the account's, then
//! removes the import's.

use std::collections::HashSet;

use serde::Serialize;

use crate::pim::{LOCAL, Pim};

/// Where an import keeps what it brought in that isn't among the account's yet (a [`Pim`]).
pub const IMPORT_PIM_DOC: &str = "import-pim.json";

impl Pim {
    /// Takes in what an import `brought`. What is here under the same id, in the same calendar, address book or
    /// task list, stays as it is: a change made here wins, and joined twice (stopped before the import's document
    /// was removed) nothing is doubled. An account with nothing of its own takes all of it, as it came.
    pub fn take_in(&mut self, brought: Pim) {
        let mut new = Pim { version: self.version, ..Default::default() };
        new.ensure_defaults();
        if *self == new {
            *self = brought;
            self.ensure_defaults();
            return;
        }
        // A change waiting among them may have been kept by a version that read less.
        self.version = self.version.min(brought.version);
        join(&mut self.events, brought.events, |e| (&e.calendar, &e.event.uid));
        join(&mut self.cards, brought.cards, |c| (&c.book, &c.card.uid));
        join(&mut self.notes, brought.notes, |n| ("", &n.note.uid));
        join(&mut self.tasks, brought.tasks, |t| (&t.list, &t.task.uid));
        // The lists those are in. The one kept on this computer only if something is in it: an account whose
        // server has its own doesn't list it otherwise.
        let events_here = self.events.iter().any(|e| e.calendar == LOCAL);
        let cards_here = self.cards.iter().any(|c| c.book == LOCAL);
        join(&mut self.calendars, brought.calendars.into_iter().filter(|c| events_here || c.id != LOCAL).collect(), |c| ("", &c.id));
        join(&mut self.books, brought.books.into_iter().filter(|b| cards_here || b.id != LOCAL).collect(), |b| ("", &b.id));
        join(&mut self.task_lists, brought.task_lists, |l| ("", &l.id));
        join(&mut self.subscribed, brought.subscribed, |w| ("", &w.id));
        self.ensure_defaults();
    }
}

/// `brought` after `ours`, but for those whose place and id were there before. A series and its changed
/// occurrences share theirs: they come, or stay out, together. One with no id is there when it's there whole.
fn join<T: Serialize>(ours: &mut Vec<T>, brought: Vec<T>, id: impl Fn(&T) -> (&str, &str)) {
    if brought.is_empty() {
        return;
    }
    let id = |t: &T| match id(t) {
        (_, "") => (None, serde_json::to_string(t).unwrap_or_default()),
        (place, id) => (Some(place.to_string()), id.to_string()),
    };
    let there: HashSet<(Option<String>, String)> = ours.iter().map(&id).collect();
    ours.extend(brought.into_iter().filter(|t| !there.contains(&id(t))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical::CalEvent;
    use crate::pim::{CalendarInfo, Note, StoredCard, StoredEvent, StoredNote};
    use crate::vcard::Card;

    fn event(calendar: &str, uid: &str, summary: &str, recurrence_id: Option<i64>) -> StoredEvent {
        let event = CalEvent { uid: uid.into(), summary: summary.into(), recurrence_id, ..Default::default() };
        StoredEvent { calendar: calendar.into(), event, ..Default::default() }
    }

    fn card(uid: &str, name: &str) -> StoredCard {
        StoredCard { book: LOCAL.into(), card: Card { uid: uid.into(), name: name.into(), ..Default::default() }, ..Default::default() }
    }

    /// What the account has stays as it is, a meeting in another calendar is another one, and joined again
    /// nothing changes.
    #[test]
    fn the_accounts_own_stay_and_nothing_is_doubled() {
        let mut p = Pim { calendars: vec![CalendarInfo { id: "https://dav.example/work/".into(), ..Default::default() }], ..Default::default() };
        p.events = vec![event("https://dav.example/work/", "m1", "Work's", None), event(LOCAL, "m2", "Changed here", None)];
        p.cards = vec![card("c1", "Changed here")];
        let mut brought = Pim::default();
        brought.ensure_defaults();
        brought.events = vec![
            event(LOCAL, "m1", "The file's", None),
            event(LOCAL, "m2", "As it was", None),
            event(LOCAL, "m2", "A day of it", Some(5)),
            // Two copies of one meeting in the file: both.
            event(LOCAL, "m3", "In one calendar", None),
            event(LOCAL, "m3", "In another", None),
        ];
        brought.cards = vec![card("c1", "As it was"), card("c2", "New"), card("", "No id")];
        brought.notes = vec![StoredNote { note: Note { uid: "n1".into(), text: "Note".into(), ..Default::default() }, ..Default::default() }];
        p.take_in(brought.clone());
        let events: Vec<&str> = p.events.iter().map(|e| e.event.summary.as_str()).collect();
        assert_eq!(events, ["Work's", "Changed here", "The file's", "In one calendar", "In another"]);
        let cards: Vec<&str> = p.cards.iter().map(|c| c.card.name.as_str()).collect();
        assert_eq!((cards, p.notes.len()), (vec!["Changed here", "New", "No id"], 1));
        assert_eq!(p.calendars.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["https://dav.example/work/", LOCAL], "listed, to be seen");
        let once = p.clone();
        p.take_in(brought);
        assert_eq!(p, once, "joined twice, nothing is doubled");
    }

    /// A new account takes a data file's as they are, its calendars and what goes with them; one whose calendars
    /// are its server's doesn't list one of this computer's for nothing.
    #[test]
    fn a_new_account_takes_all_of_it() {
        let mut p = Pim { version: crate::pim::PIM_VERSION, ..Default::default() };
        p.ensure_defaults();
        let mut whole = Pim { caldav_home: Some("https://dav.example/".into()), shared: vec!["desk@x.example".into()], ..Default::default() };
        whole.calendars.push(CalendarInfo { id: "https://dav.example/work/".into(), ..Default::default() });
        p.take_in(whole.clone());
        assert_eq!((&p.calendars, &p.caldav_home, &p.shared), (&whole.calendars, &whole.caldav_home, &whole.shared));
        let mut none = Pim::default();
        none.ensure_defaults();
        p.take_in(none);
        assert_eq!(p.calendars, whole.calendars);
    }

    /// 20,000 contacts joined to 20,000: each looked for once, not among all the others.
    #[test]
    fn many_are_joined_in_one_pass() {
        let many = |from: usize| (from..from + 20_000).map(|n| card(&format!("c{n}"), "Ana")).collect::<Vec<_>>();
        let mut p = Pim { cards: many(0), ..Default::default() };
        let began = std::time::Instant::now();
        p.take_in(Pim { cards: many(10_000), ..Default::default() });
        assert_eq!(p.cards.len(), 30_000);
        // Some 50 ms unoptimised; a look at every other for each takes minutes.
        assert!(began.elapsed().as_secs() < 10, "{:?}", began.elapsed());
    }
}
