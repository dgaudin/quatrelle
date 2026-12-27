// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks as calendar files (`VTODO`, RFC 5545 §3.6.2): read from a CalDAV server's item
//! ([`read_task`]), written into it one field at a time, every line Quatrelle doesn't know left as
//! it came ([`patch_task`]), or as a file of its own: a new item ([`new_task`]), and the copy of
//! one kept when the server no longer had it (Sync Issues › Conflicts, [`write_task`]), with the
//! message it was made from as its `URL`.
//!
//! What iCalendar has no word for goes in lines of Quatrelle's own, which other programs leave
//! alone: waiting on someone else, or deferred ([`X_STATUS`]); a repeat counted from the day the
//! last one was done ([`X_REPEAT`]), whose `RRULE` says the same periods to the others.

use super::*;

mod reading;
mod writing;
pub use reading::{ReadTask, read_task};
pub use writing::{new_task, patch_task, task_uid_in, write_task};

/// The most characters of a task's subject and notes read.
const SUBJECT_KEPT: usize = 1_000;
const NOTES_KEPT: usize = 100_000;

/// `WAITING` or `DEFERRED`, beside `STATUS:NEEDS-ACTION`.
const X_STATUS: &str = "X-QUATRELLE-TASK-STATUS";
/// `AFTER-DONE`, beside its `RRULE`.
const X_REPEAT: &str = "X-QUATRELLE-TASK-REPEAT";

/// When a task's alarm (its `VALARM`'s lines) rings: at a moment, or so long from the task's start
/// (its due day when it has none) or, `RELATED=END`, from when it's due. `None`: it doesn't (an
/// alarm of `ACTION:NONE`), was dismissed (`ACKNOWLEDGED`, RFC 9074), or can't be read.
fn alarm_moment<'a>(alarm: impl Iterator<Item = &'a Line> + Clone, zones: &FileZones, start: Option<&Line>, due: Option<&Line>) -> Option<i64> {
    let get = |name: &str| alarm.clone().find(|l| l.name == name);
    if get("ACTION").is_some_and(|l| l.value.trim().eq_ignore_ascii_case("NONE")) {
        return None;
    }
    let trigger = get("TRIGGER")?;
    let moment = |l: &Line| zones.time(l, "").map(|(t, all_day, _)| if all_day { zones.local.to_utc(t) } else { t });
    let at = if trigger.value.trim().get(..4).is_some_and(|y| y.bytes().all(|b| b.is_ascii_digit())) {
        moment(trigger)?
    } else {
        let end = trigger.param("RELATED").is_some_and(|r| r.eq_ignore_ascii_case("END"));
        let from = if end { due.or(start) } else { start.or(due) };
        moment(from?)?.checked_add(duration(&trigger.value)?)?
    };
    (!get("ACKNOWLEDGED").and_then(moment).is_some_and(|seen| seen >= at)).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::Task;
    use crate::pim::TaskStatus;
    use crate::zone::Zone;

    #[test]
    fn a_task_is_written_as_a_vtodo() {
        let t = Task {
            uid: "task:T1".into(),
            subject: "Devis, Martin".into(),
            notes: "Relancer\nvendredi".into(),
            due: Some(crate::dates::days_from_civil(2026, 10, 27)),
            importance: 1,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO\r\n".into()),
            message: "CAF=x7r@mail.example".into(),
            ..Default::default()
        };
        let ics = write_task(&t, 1_792_000_000);
        for line in [
            "METHOD:PUBLISH",
            "BEGIN:VTODO",
            "UID:task:T1",
            "SUMMARY:Devis\\, Martin",
            "DESCRIPTION:Relancer\\nvendredi",
            "DUE;VALUE=DATE:20261027",
            "PRIORITY:1",
            "RRULE:FREQ=WEEKLY;BYDAY=MO",
            "URL:mid:CAF=x7r@mail.example",
        ] {
            assert!(ics.lines().any(|l| l == line), "{line} in {ics}");
        }
    }

    /// The `URL` line a task's file has, unfolded, when it has one.
    fn url_of(ics: &str) -> Option<String> {
        crate::ical::lines(ics).into_iter().find(|l| l.name == "URL").map(|l| l.value)
    }

    /// A task made from a message links to it by its `Message-ID` as a `mid:` address, which
    /// reads back as the id; another `URL` (a web page) isn't a message, a part of a message
    /// names the message, and an id that can't be one links nothing.
    #[test]
    fn a_task_links_to_its_message() {
        let mut t = Task { uid: "t".into(), subject: "Answer Sam".into(), ..Default::default() };
        assert_eq!(t.message_id(), None);
        assert!(t.set_message(" <CAF=x7/r%@mail.example> "));
        assert_eq!(t.message_id(), Some("CAF=x7/r%@mail.example"));
        let url = url_of(&write_task(&t, 1_792_000_000)).unwrap_or_default();
        assert_eq!(url, "mid:CAF=x7%2Fr%25@mail.example");
        assert_eq!(crate::pim::tasks::mid_id(&url).as_deref(), t.message_id());
        // Nothing to link: as it was.
        for bad in ["", "<>", " ", &"x".repeat(2000), "a\r\nURL:https://evil.example", "a\u{0}b"] {
            let mut u = t.clone();
            assert!(!u.set_message(bad), "{bad:?}");
            assert_eq!(u, t, "{bad:?}");
        }
        for (url, id) in [
            ("https://tracker.example/1", None),
            ("MID:abc%40mail.example/part2", Some("abc@mail.example")),
            ("mid:", None),
            ("mid:%00", None),
            ("mid:a%0D%0Ab", None),
            ("midx:abc", None),
        ] {
            assert_eq!(crate::pim::tasks::mid_id(url).as_deref(), id, "{url}");
        }
        assert_eq!(crate::pim::tasks::mid_id(&format!("mid:{}", "a".repeat(4000))), None, "too long to read");
        // A task with no link writes none.
        assert_eq!(url_of(&write_task(&Task { uid: "u".into(), ..Default::default() }, 0)), None);
    }

    fn paris() -> Zone {
        Zone::named("Europe/Paris").unwrap_or_default()
    }

    fn d(y: i64, m: u32, day: u32) -> i64 {
        crate::dates::days_from_civil(y, m, day)
    }

    /// As Nextcloud Tasks and Tasks.org write one, with lines Quatrelle doesn't know.
    const THEIRS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Nextcloud Tasks\r\nBEGIN:VTODO\r\nUID:n1\r\nCREATED:20261201T080000Z\r\n\
DTSTAMP:20261201T080000Z\r\nLAST-MODIFIED:20261201T080000Z\r\nSUMMARY:Devis\\, Martin\r\nDESCRIPTION:Relancer\\nvendredi\r\n\
DTSTART;TZID=Europe/Paris:20261224T090000\r\nDUE;TZID=Europe/Paris:20261228T173000\r\nPRIORITY:1\r\nSTATUS:IN-PROCESS\r\n\
PERCENT-COMPLETE:40\r\nCATEGORIES:Clients,Paris\r\nCATEGORIES:Urgent\r\nRELATED-TO:parent-1\r\nRELATED-TO;RELTYPE=SIBLING:other\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\nX-APPLE-SORT-ORDER:42\r\nX-OC-HIDESUBTASKS:1\r\nATTACH;FMTTYPE=text/plain:https://files.example/a-very-long-a\r\n ddress-folded-over-two-lines.txt\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nX-WR-ALARMUID:A1\r\nTRIGGER;RELATED=END:-PT1H\r\nEND:VALARM\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER;VALUE=DATE-TIME:20261228T162500Z\r\nEND:VALARM\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_servers_task_is_read_whole() {
        let r = read_task(THEIRS, paris()).unwrap();
        let t = &r.task;
        assert!(r.cut.is_empty());
        assert_eq!((t.uid.as_str(), t.subject.as_str(), t.notes.as_str()), ("n1", "Devis, Martin", "Relancer\nvendredi"));
        assert_eq!((t.start, t.due, t.due_time), (Some(d(2026, 12, 24)), Some(d(2026, 12, 28)), Some(17 * 60 + 30)));
        assert_eq!((t.status, t.percent, t.importance), (TaskStatus::InProgress, 40, 1));
        assert_eq!(t.categories, ["Clients", "Paris", "Urgent"]);
        assert_eq!((t.parent.as_str(), t.rrule.as_deref(), t.after_done), ("parent-1", Some("FREQ=WEEKLY;BYDAY=MO"), false));
        assert_eq!(t.reminder, Some(paris().to_utc(d(2026, 12, 28) * 86_400 + 16 * 3600 + 1800)), "the first of its alarms");
        // Days alone; a start and a length; a uid is needed.
        let days = "BEGIN:VTODO\nUID:a\nDTSTART;VALUE=DATE:20261224\nDURATION:P2D\nEND:VTODO";
        let t = read_task(days, paris()).unwrap().task;
        assert_eq!((t.start, t.due, t.due_time), (Some(d(2026, 12, 24)), Some(d(2026, 12, 26)), None));
        assert!(read_task("BEGIN:VTODO\nSUMMARY:x\nEND:VTODO", paris()).is_none());
        assert!(read_task("BEGIN:VEVENT\nUID:x\nEND:VEVENT", paris()).is_none());
        // An evening due in another zone falls on the user's own day.
        let late = "BEGIN:VTODO\nUID:a\nDUE:20261224T233000Z\nEND:VTODO";
        let t = read_task(late, paris()).unwrap().task;
        assert_eq!((t.due, t.due_time), (Some(d(2026, 12, 25)), Some(30)));
    }

    /// The lines of `a` that `b` hasn't, and the other way round.
    fn differences(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
        let raw = |x: &str| crate::ical::lines(x).into_iter().map(|l| l.raw).collect::<Vec<_>>();
        let (a, b) = (raw(a), raw(b));
        (a.iter().filter(|l| !b.contains(l)).cloned().collect(), b.iter().filter(|l| !a.contains(l)).cloned().collect())
    }

    #[test]
    fn one_field_changed_leaves_every_other_line() {
        use crate::pim::tasks::{CH_DUE, CH_PARENT, CH_REMINDER, CH_STATUS, CH_SUBJECT};
        let now = 1_798_200_000;
        let read = read_task(THEIRS, paris()).unwrap().task;
        let mut t = Task { subject: "Autre".into(), ..read.clone() };
        let out = patch_task(THEIRS, &t, CH_SUBJECT, now, paris()).unwrap();
        let (gone, new) = differences(THEIRS, &out);
        assert_eq!(gone, ["DTSTAMP:20261201T080000Z", "LAST-MODIFIED:20261201T080000Z", "SUMMARY:Devis\\, Martin"]);
        assert_eq!(new.len(), 3, "{new:?}");
        assert!(out.contains("X-APPLE-SORT-ORDER:42") && out.contains("RELATED-TO;RELTYPE=SIBLING:other") && out.contains("X-WR-ALARMUID:A1"));
        assert!(out.lines().all(|l| l.trim_end().len() <= 75), "folded");
        // Its due day: in the zone it was written in, the start's own time of day kept.
        t = Task { due: Some(d(2026, 12, 29)), ..read.clone() };
        let out = patch_task(THEIRS, &t, CH_DUE, now, paris()).unwrap();
        assert!(out.contains("DUE;TZID=Europe/Paris:20261229T173000") && out.contains("DTSTART;TZID=Europe/Paris:20261224T090000"), "{out}");
        // No time any more: both days are dates (RFC 5545: the same kind).
        t.due_time = None;
        let out = patch_task(THEIRS, &t, CH_DUE, now, paris()).unwrap();
        assert!(out.contains("DUE;VALUE=DATE:20261229") && out.contains("DTSTART;VALUE=DATE:20261224"), "{out}");
        // Its reminder off: only the alarm it was read from goes.
        t = Task { reminder: None, ..read.clone() };
        let out = patch_task(THEIRS, &t, CH_REMINDER, now, paris()).unwrap();
        assert!(!out.contains("X-WR-ALARMUID:A1") && out.contains("ACTION:AUDIO"), "{out}");
        // Done; its parent taken off, its sibling staying.
        t = read.clone();
        t.set_complete(true, d(2026, 12, 25));
        t.parent.clear();
        let out = patch_task(THEIRS, &t, CH_STATUS | CH_PARENT, now, paris()).unwrap();
        assert!(out.contains("STATUS:COMPLETED") && out.contains("PERCENT-COMPLETE:100") && out.contains("\r\nCOMPLETED:"), "{out}");
        assert!(!out.contains("parent-1") && out.contains("SIBLING:other"));
    }

    /// The series moved on: an alarm set so long before it's due needs no other.
    #[test]
    fn a_series_moves_on_in_its_own_item() {
        use crate::pim::tasks::changed_fields;
        let clock = crate::dates::Clock::new(0, 0).in_zone(Some(paris()));
        let one = THEIRS.replace("BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER;VALUE=DATE-TIME:20261228T162500Z\r\nEND:VALARM\r\n", "");
        let read = read_task(&one, paris()).unwrap().task;
        let next = read.next_occurrence(d(2026, 12, 25), &clock).unwrap();
        assert_eq!((next.start, next.due), (Some(d(2026, 12, 28)), Some(d(2027, 1, 1))));
        let out = patch_task(&one, &next, changed_fields(&read, &next), 0, paris()).unwrap();
        assert!(out.contains("TRIGGER;RELATED=END:-PT1H") && !out.contains("VALUE=DATE-TIME"), "{out}");
        let again = read_task(&out, paris()).unwrap().task;
        assert_eq!(Task { modified: 0, ..again }, Task { modified: 0, ..next });
    }

    /// Thunderbird writes the occurrences done as items of their own: the one to do shows.
    #[test]
    fn occurrences_dealt_with_are_passed_over() {
        let file = "BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:s\nRECURRENCE-ID;VALUE=DATE:20261221\nSTATUS:COMPLETED\nEND:VTODO\n\
BEGIN:VTODO\nUID:s\nSUMMARY:Bins\nDTSTART;VALUE=DATE:20261221\nDUE;VALUE=DATE:20261222\nRRULE:FREQ=WEEKLY;COUNT=4\nEXDATE;VALUE=DATE:20261228\nEND:VTODO\nEND:VCALENDAR";
        let t = read_task(file, paris()).unwrap().task;
        assert_eq!((t.subject.as_str(), t.start, t.due), ("Bins", Some(d(2027, 1, 4)), Some(d(2027, 1, 5))));
        assert_eq!(t.rrule.as_deref(), Some("FREQ=WEEKLY;COUNT=2"));
        // Written, it's the series that changes, not the occurrence before it.
        let out = patch_task(file, &Task { subject: "Bacs".into(), ..t }, crate::pim::tasks::CH_SUBJECT, 0, paris()).unwrap();
        assert_eq!(out.matches("SUMMARY:Bacs").count(), 1);
        assert!(out.find("RECURRENCE-ID") < out.find("SUMMARY:Bacs"), "{out}");
        // All dealt with: done.
        let t = read_task(&file.replace("COUNT=4", "COUNT=2"), paris()).unwrap().task;
        assert!(t.is_complete());
    }

    #[test]
    fn hostile_items_are_bounded() {
        let many = format!("BEGIN:VTODO\nUID:a\nDTSTART:20260101T000000Z\nRRULE:FREQ=DAILY\n{}END:VTODO", "EXDATE:20260101T000000Z\n".repeat(20_000));
        let deep = format!("BEGIN:VTODO\nUID:a\n{}SUMMARY:in\nEND:VTODO", "BEGIN:X\n".repeat(50_000));
        let long = format!(
            "BEGIN:VTODO\nUID:a\nSUMMARY:{}\nDESCRIPTION:{}\nCATEGORIES:{}\nEND:VTODO",
            "s".repeat(9_000),
            "n".repeat(300_000),
            "c,d".repeat(900)
        );
        let r = read_task(&long, paris()).unwrap();
        assert_eq!((r.task.subject.len(), r.task.notes.len(), r.cut.notes), (SUBJECT_KEPT, NOTES_KEPT, true));
        for x in [many.as_str(), deep.as_str(), "BEGIN:VTODO", "END:VTODO", "", "BEGIN:VTODO\nUID:a\nBEGIN:VALARM\nEND:VTODO\nEND:VTODO"] {
            if let Some(r) = read_task(x, paris()) {
                let _ = patch_task(x, &r.task, crate::pim::tasks::CH_ALL, 0, paris());
            }
        }
        // A line break in a rule or a uid can't add a line.
        let t =
            Task { uid: "a\r\nATTACH:x".into(), rrule: Some("FREQ=DAILY\r\nATTACH:y".into()), parent: "p\nATTACH:z".into(), ..Default::default() };
        assert!(!new_task(&t, 0, paris()).lines().any(|l| l.starts_with("ATTACH")));
    }

    use proptest::strategy::Strategy as _;

    proptest::proptest! {
        /// A task made here reads back from its server's item as it was, and one field changed
        /// in it changes that field alone. (Never due between two and three: one night a year has
        /// no such hour in Paris, and it reads an hour later.)
        #[test]
        fn a_task_survives_its_servers_item(
            subject in "[a-zA-Zé;,\\\\ ]{0,30}", notes in "[a-zA-Zé;,\\\\\n ]{0,60}", start in proptest::option::of(10_000i64..30_000),
            due in proptest::option::of(10_000i64..30_000), time in proptest::option::of((0u16..1380).prop_map(|m| if m < 120 { m } else { m + 60 })), status in 0usize..5, percent in 1u8..100,
            importance in -1i8..=1, remind in proptest::option::of(20_000_000i64..40_000_000), categories in proptest::collection::vec("[a-zé,;]{1,9}", 0..4),
            private in 0usize..4, weekly in 0usize..3, parent in "[a-z]{0,5}", other in "[a-z]{1,9}",
        ) {
            use crate::ical::PrivateKind::{Confidential, Personal, Private};
            let mut t = Task {
                uid: "u-1".into(), subject: subject.trim().to_string(), notes, start, due, due_time: time.filter(|_| due.is_some()),
                status: TaskStatus::ALL[status], percent, importance, reminder: remind.map(|m| m * 60), private: private > 0,
                private_kind: [Private, Private, Confidential, Personal][private], rrule: (weekly > 0).then(|| "FREQ=WEEKLY".to_string()),
                after_done: weekly > 1, parent, ..Default::default()
            };
            for c in categories {
                if !t.categories.contains(&c) { t.categories.push(c); }
            }
            t.settle(false, 20_000);
            let file = new_task(&t, 1_800_000_000, paris());
            let read = |f: &str| read_task(f, paris()).map(|r| Task { modified: 0, ..r.task });
            proptest::prop_assert_eq!(read(&file), Some(t.clone()), "{}", file);
            t.subject = other;
            let file = patch_task(&file, &t, crate::pim::tasks::CH_SUBJECT, 1_800_000_100, paris()).unwrap_or_default();
            proptest::prop_assert_eq!(read(&file), Some(t), "{}", file);
        }

        /// Any message id a task is linked to reads back the same from the file written (or,
        /// one no message has, links nothing), and linked again to what it reads, it's the
        /// same link.
        #[test]
        fn a_message_link_survives_writing(id in "\\PC{0,60}") {
            let mut t = Task { uid: "t".into(), subject: "x".into(), ..Default::default() };
            let linked = t.set_message(&id);
            let url = url_of(&write_task(&t, 1_800_000_000));
            proptest::prop_assert_eq!(linked, url.is_some(), "{:?}", id);
            if let Some(url) = url {
                let read = crate::pim::tasks::mid_id(&url);
                proptest::prop_assert_eq!(read.as_deref(), t.message_id(), "{:?}", id);
                let mut again = t.clone();
                proptest::prop_assert!(again.set_message(read.as_deref().unwrap_or_default()));
                proptest::prop_assert_eq!(&again, &t, "{:?}", id);
            }
        }
    }

    /// A damaged item, an alarm's end without its beginning (found by the fuzz target): changed as
    /// it's read, its end where the reading has it.
    #[test]
    fn an_end_without_its_beginning_isnt_the_tasks() {
        let data = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:a\r\nEND:VALARM\r\nSUMMARY:Water\r\nX-KEPT:1\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let zone = Zone::Fixed(0);
        let mut t = read_task(data, zone).unwrap().task;
        assert_eq!(t.subject, "Water");
        t.subject = "Renamed".into();
        let out = patch_task(data, &t, crate::pim::tasks::CH_SUBJECT, 1_792_000_000, zone).unwrap();
        assert!(out.contains("X-KEPT:1") && !out.contains("Water"), "{out}");
        assert_eq!(read_task(&out, zone).unwrap().task.subject, "Renamed");
    }

    /// A line of the server's holding what it may not stays as it was: without it, it could
    /// become one Quatrelle knows (found by the fuzz target).
    #[test]
    fn a_line_not_known_is_kept_to_the_letter() {
        let odd = "X-QUATRELLE\u{7f}-TASK-REPEAT:AFTER-DONE";
        let data = format!("BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:a\r\nRRULE:FREQ=DAILY\r\n{odd}\r\nEND:VTODO\r\nEND:VCALENDAR\r\n");
        let zone = Zone::Fixed(0);
        let t = read_task(&data, zone).unwrap().task;
        let out = patch_task(&data, &t, crate::pim::tasks::CH_SUBJECT, 1_792_000_000, zone).unwrap();
        assert!(out.contains(odd) && !read_task(&out, zone).unwrap().task.after_done, "{out:?}");
    }

    /// A line that begins with a blank once put together (the one before is empty) isn't written
    /// as a piece of its neighbour (found by the fuzz target).
    #[test]
    fn a_line_after_an_empty_one_joins_no_other() {
        let zone = Zone::Fixed(0);
        for blank in [" ", "\t", " \r"] {
            let data = format!("BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:b\r\n\r\n {blank}X-KEPT:1\r\nSUMMARY:Water\r\nEND:VTODO\r\nEND:VCALENDAR\r\n");
            let mut t = read_task(&data, zone).unwrap().task;
            t.subject = "Renamed".into();
            let out = patch_task(&data, &t, crate::pim::tasks::CH_SUBJECT, 1_792_000_000, zone).unwrap();
            assert!(out.contains("\r\nX-KEPT:1\r\n"), "{out:?}");
            assert_eq!(read_task(&out, zone).unwrap().task.uid, "b", "{blank:?}");
        }
    }

    /// A series the server's item has gone past (an occurrence done, a day taken out), its day
    /// changed here: as many times left as it was read with.
    #[test]
    fn a_series_moved_from_where_it_is_has_the_times_left() {
        let data = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:s\r\nDUE;VALUE=DATE:20261221\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\nEXDATE;VALUE=DATE:20261221,20261228\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let mut t = read_task(data, paris()).unwrap().task;
        assert_eq!(t.rrule.as_deref(), Some("FREQ=WEEKLY;COUNT=2"));
        t.due = t.due.map(|d| d + 1);
        let out = patch_task(data, &t, crate::pim::tasks::CH_DUE, 0, paris()).unwrap();
        assert!(out.contains("RRULE:FREQ=WEEKLY;COUNT=2\r\n") && !out.contains("COUNT=4"), "{out}");
        // Its name alone: its rule as it was.
        let out = patch_task(data, &t, crate::pim::tasks::CH_SUBJECT, 0, paris()).unwrap();
        assert!(out.contains("COUNT=4"), "{out}");
    }

    /// A series brought back to a day that had been taken out of it stays there, with the times it has left; a day
    /// taken out further on still is.
    #[test]
    fn a_series_moved_to_a_day_taken_out_stays_there() {
        let data = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:s\r\nDUE;VALUE=DATE:20261221\r\nRRULE:FREQ=WEEKLY;COUNT=6\r\nEXDATE;VALUE=DATE:20261221,20261228,20270118\r\nEXDATE;VALUE=DATE:20261228\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let mut t = read_task(data, paris()).unwrap().task;
        let back = crate::dates::days_from_civil(2026, 12, 28);
        assert_eq!((t.due, t.rrule.as_deref()), (Some(back + 7), Some("FREQ=WEEKLY;COUNT=4")));
        t.due = Some(back);
        let out = patch_task(data, &t, crate::pim::tasks::CH_DUE, 0, paris()).unwrap();
        let again = read_task(&out, paris()).unwrap().task;
        assert_eq!((again.due, again.rrule.as_deref()), (Some(back), Some("FREQ=WEEKLY;COUNT=4")), "{out}");
        assert!(out.matches("EXDATE").count() == 1 && out.contains("EXDATE;VALUE=DATE:20270118\r\n"), "{out}");
        // One without an end as well, whose rule says no number to go by.
        let endless = data.replace(";COUNT=6", "");
        let mut t = read_task(&endless, paris()).unwrap().task;
        assert_eq!(t.due, Some(back + 7));
        t.due = Some(back);
        let out = patch_task(&endless, &t, crate::pim::tasks::CH_DUE, 0, paris()).unwrap();
        assert_eq!(read_task(&out, paris()).unwrap().task.due, Some(back), "{out}");
    }

    /// The day its rule names is the user's, not the one it's in UTC.
    #[test]
    fn a_new_series_due_just_after_midnight_keeps_its_day() {
        let due = crate::dates::days_from_civil(2026, 12, 22);
        let t = Task { uid: "n".into(), due: Some(due), due_time: Some(30), rrule: Some("FREQ=WEEKLY;BYDAY=TU".into()), ..Default::default() };
        let out = new_task(&t, 0, paris());
        assert!(out.contains("DUE:20261222T003000\r\n"), "{out}");
        assert_eq!(read_task(&out, paris()).unwrap().task.due_time, Some(30));
        assert!(new_task(&Task { rrule: None, ..t }, 0, paris()).contains("DUE:20261221T233000Z"));
    }
}
