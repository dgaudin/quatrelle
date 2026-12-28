// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An existing appointment opened in its window: the copy clicked in a calendar (a colleague's
//! copy of a meeting the user also has is hers), or the one its UID names, at one of its
//! occurrences, the form filled from it.
//!
//! What's hostile here: the copy comes from a server or another program; it's only read.

use super::*;

impl EventForm {
    /// An existing event, opened at one of its occurrences.
    pub fn open(s: &Session, uid: &str, occurrence: i64) -> Option<EventForm> {
        EventForm::open_in(s, &EventCopy::default(), uid, occurrence)
    }

    /// An existing event's `copy` (the one clicked in a calendar), opened at one of its
    /// occurrences: a colleague's copy of a meeting the user also has is hers, not the user's.
    pub fn open_in(s: &Session, copy: &EventCopy, uid: &str, occurrence: i64) -> Option<EventForm> {
        let (account, stored) = s.find_event_copy(&copy.account, &copy.calendar, uid)?;
        let copy = EventCopy::at(account, &stored.calendar);
        let e = &stored.event;
        let calendars = writable_calendars(s);
        // A colleague's private one: only its time is known here, and it isn't changed.
        let withheld = s.withheld(account, stored);
        // (Or the server kept the rest to itself, though it lets the private ones be seen.)
        let untitled = e.private && e.summary.trim().is_empty();
        let read_only = withheld || s.pim.get(account).is_some_and(|p| p.calendars.iter().any(|c| c.id == stored.calendar && c.read_only));
        // A recurring event is edited as a series: its first occurrence's dates.
        let (start, end) = if e.all_day { (s.clock.utc(e.start), s.clock.utc(e.end - 86_400)) } else { (e.start, e.end) };
        // The user's own meeting is changed, its guests with it, on their own copy: a colleague's
        // is a guest's, and offers theirs; so is that of an account another of theirs invited.
        let guests_copy = s.guests_copy(account, stored);
        let organized = !guests_copy && (e.organizer.is_none() || s.is_organizer_in(account, e));
        let shown = |a: &quatrelle_engine::model::ical::Attendee| if a.name.is_empty() { a.email.clone() } else { a.name.clone() };
        let cancelled = s.cancelled_part_of(&copy.account, &copy.calendar, uid, Some(occurrence)).is_some();
        Some(EventForm {
            uid: Some(uid.to_string()),
            account: account.to_string(),
            occurrence: Some(occurrence),
            recurring: e.rrule.is_some(),
            calendar: calendars.iter().position(|c| c.0 == account && c.1 == stored.calendar).unwrap_or(0),
            calendars,
            summary: if withheld || read_only && untitled { tl!("Private appointment").to_string() } else { e.summary.clone() },
            location: e.location.clone(),
            description: e.description.clone(),
            date: local_date(start, s),
            start: local_time(start, s),
            end_date: local_date(end, s),
            end: local_time(end, s),
            all_day: e.all_day,
            reminder: quatrelle_engine::model::ical::reminder_minutes(e),
            repeat: match e.rrule.as_deref() {
                None => String::new(),
                Some(r) => match r.to_ascii_uppercase().as_str() {
                    "FREQ=DAILY" => "daily".into(),
                    "FREQ=WEEKLY" => "weekly".into(),
                    "FREQ=MONTHLY" => "monthly".into(),
                    "FREQ=YEARLY" => "yearly".into(),
                    _ => r.to_string(),
                },
            },
            organizer: e.organizer.as_ref().map(|o| if o.name.is_empty() { o.email.clone() } else { format!("{} <{}>", o.name, o.email) }),
            attendees: e
                .attendees
                .iter()
                .filter(|a| !a.is_resource())
                .map(|a| Guest { name: shown(a), email: a.email.clone(), answer: a.partstat.clone() })
                .collect(),
            cancelled,
            // Answered on the user's own copy, as the calendar's menu offers it.
            answer: s.answer_given(account, e).filter(|_| !cancelled && !read_only && s.calendar_is_mine(account, &stored.calendar)),
            guests: guest_list(&e.attendees, false),
            optional: guest_list(&e.attendees, true),
            inviting: e.attendees.iter().any(|a| !a.is_resource()),
            show_as: e.show_as,
            private: e.private,
            responses: !e.no_responses,
            new_times: !e.no_new_times,
            rooms: e.attendees.iter().filter(|a| a.is_resource()).map(|a| (shown(a), a.email.clone())).collect(),
            rooms_line: line_of(e.attendees.iter().filter(|a| a.is_resource()).map(|a| room_entry(&a.name, &a.email))),
            equipment: e.attendees.iter().filter(|a| s.is_equipment(Some(account), &a.email)).map(|a| a.email.to_ascii_lowercase()).collect(),
            can_invite: organized,
            asks_cancel: organized && !e.attendees.is_empty() && !s.server_tells_guests(account),
            guests_copy: guests_copy.then(|| OwnCopy::of(s, account, stored)),
            links: e.links(),
            join: e.join_link(),
            reading_notes: read_only || !e.links().is_empty(),
            read_only,
            categories: e.categories.clone(),
            all_categories: all_categories(s, &e.categories),
            error: None,
            webex_allowed: !guests_copy && s.webex_can_hold(e),
            webex_id: e.webex_id.clone(),
            teams_allowed: !guests_copy && s.teams_meeting_can_hold(e),
            teams_meeting_id: e.teams_meeting_id.clone(),
            teams_online: e.teams_online,
            teams_online_saved: e.teams_online,
            teams_auto_tried: e.attendees.iter().any(|a| !a.is_resource()),
            talk: talk::opened(s, account, e, !guests_copy),
            conference: e.conference.clone(),
            conference_shown: e.conference.as_ref().is_some_and(|c| link_shown(&c.url, &e.location, &e.description)),
            conference_opened: e.conference.clone(),
            files: s.event_files_of((&copy.account, &copy.calendar), uid, Some(occurrence)),
            was: EventForm::stamp_of(s, &copy, uid, Some(occurrence)),
            copy,
            ..Default::default()
        })
    }
}
