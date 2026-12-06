// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A task as a calendar file (`VTODO`, RFC 5545 §3.6.2): the copy of one kept when the server
//! no longer had it (Sync Issues › Conflicts), with the message it was made from as its `URL`.

use super::{day, escape, fold, stamp};
use crate::pim::{Task, TaskStatus};

/// A calendar file published with this one task, stamped `now`. Its days (start, due,
/// completed) are written as dates.
pub fn write_task(t: &Task, now: i64) -> String {
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//Quatrelle//Quatrelle//EN".into(),
        "METHOD:PUBLISH".into(),
        "BEGIN:VTODO".into(),
        format!("UID:{}", t.uid.replace(['\r', '\n'], "")),
        format!("DTSTAMP:{}", stamp(now)),
        format!("SUMMARY:{}", escape(&t.subject)),
    ];
    if !t.notes.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape(&t.notes)));
    }
    let date = |d: i64| day(d.saturating_mul(86_400));
    if let Some(d) = t.start {
        lines.push(format!("DTSTART;VALUE=DATE:{}", date(d)));
    }
    if let Some(d) = t.due {
        lines.push(format!("DUE;VALUE=DATE:{}", date(d)));
    }
    if let Some(d) = t.completed {
        lines.push(format!("COMPLETED:{}", stamp(d.saturating_mul(86_400))));
    }
    let status = match t.status {
        TaskStatus::Completed => "COMPLETED",
        TaskStatus::InProgress => "IN-PROCESS",
        _ => "NEEDS-ACTION",
    };
    lines.push(format!("STATUS:{status}"));
    lines.push(format!("PERCENT-COMPLETE:{}", t.percent.min(100)));
    // RFC 5545's priorities: 1 the highest, 9 the lowest, 5 the middle.
    lines.push(format!(
        "PRIORITY:{}",
        match t.importance.signum() {
            1 => 1,
            -1 => 9,
            _ => 5,
        }
    ));
    if !t.categories.is_empty() {
        lines.push(format!("CATEGORIES:{}", t.categories.iter().map(|c| escape(c)).collect::<Vec<_>>().join(",")));
    }
    if t.private {
        lines.push("CLASS:PRIVATE".into());
    }
    // The message it was made from, as a `mid:` address (RFC 2392): another program shows it
    // as the task's link.
    if let Some(id) = t.message_id() {
        lines.push(format!("URL:{}", crate::pim::tasks::mid_url(id)));
    }
    // How it repeats, as kept from an Outlook data file (the fork's tasks don't repeat).
    if let Some(rule) = t.rrule.as_deref().map(|r| r.replace(['\r', '\n'], "")).filter(|r| !r.trim().is_empty()) {
        lines.push(format!("RRULE:{rule}"));
    }
    lines.push("END:VTODO".into());
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in lines {
        fold(&l, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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

    proptest::proptest! {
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
}
