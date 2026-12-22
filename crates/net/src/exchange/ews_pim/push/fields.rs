// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Which fields of an appointment a change writes, as Outlook writes only what was changed: those
//! the user changed here since the server's copy was read (`was`: how it was then), where the
//! server doesn't have them so already. What was changed there meanwhile, and not here, stays. The
//! guests are written only from a server's copy read just before ([`super::guests`]).

use super::*;

/// The times of an appointment, written together: one moved here and elsewhere there never gets
/// the start of one with the end of the other. A series given another pattern has them too.
const TIMES: [&str; 5] = ["calendar:Start", "calendar:End", "calendar:IsAllDayEvent", "calendar:StartTimeZone", "calendar:EndTimeZone"];

/// The reminder, written together.
const REMINDER: [&str; 2] = ["item:ReminderIsSet", "item:ReminderMinutesBeforeStart"];

/// What goes with a meeting's having guests at all.
const MEETING: [&str; 2] = ["calendar:IsResponseRequested", "calendar:AllowNewTimeProposal"];

/// A change to an appointment on the server.
#[derive(Clone, Copy)]
pub(super) struct Change<'a> {
    pub(super) e: &'a CalEvent,
    /// How the server had it when it was changed here; `None`: not known, every field may have
    /// been changed.
    pub(super) was: Option<&'a CalEvent>,
    /// This account's address.
    pub(super) me: &'a str,
    /// The change takes the Teams meeting out of an appointment that had one, the one time its
    /// property is taken off (an appointment that never had it is sent no deletion of it).
    pub(super) teams_meeting_taken_off: bool,
    /// How long the change to its guests has waited for the server's copy.
    pub(super) wait: GuestsWait,
}

/// The fields a change writes, as `UpdateItem` takes them, and their names.
#[derive(Default)]
pub(super) struct Fields {
    pub(super) updates: String,
    pub(super) names: Vec<&'static str>,
}

impl Fields {
    fn set(&mut self, uri: &'static str, x: &str) {
        self.updates.push_str(&format!("<t:SetItemField>{}<t:CalendarItem>{x}</t:CalendarItem></t:SetItemField>", tasks::path(uri)));
        self.names.push(uri);
    }

    fn take_off(&mut self, uri: &'static str) {
        self.updates.push_str(&format!("<t:DeleteItemField>{}</t:DeleteItemField>", tasks::path(uri)));
        self.names.push(uri);
    }

    /// Whether one of the lists of guests is among them.
    pub(super) fn guests(&self) -> bool {
        self.names.iter().any(|n| guests::is_list(n))
    }
}

type Written = Vec<(&'static str, String)>;

fn field<'a>(fields: &'a Written, uri: &str) -> Option<&'a str> {
    fields.iter().find(|(n, _)| *n == uri).map(|(_, x)| x.as_str())
}

impl Change<'_> {
    /// Whether the guests were changed here (required, optional or rooms); not known, whether
    /// there are any.
    pub(super) fn guests_changed(&self) -> bool {
        let now = event_fields(self.e, self.me);
        let was = self.was.map(|w| event_fields(w, self.me)).unwrap_or_default();
        guests::FIELDS.iter().any(|uri| field(&now, uri) != field(&was, uri))
    }

    /// The meeting as the server has it once the change went without its guests; `None`: not known.
    pub(super) fn without_guests(&self) -> Option<CalEvent> {
        self.was.map(|w| CalEvent { attendees: w.attendees.clone(), ..self.e.clone() })
    }

    /// What the user's copy of someone else's meeting keeps ([`KEPT_ON_A_GUESTS_COPY`]).
    fn kept(&self, uri: &str) -> bool {
        !self.e.my_answer.is_empty() && KEPT_ON_A_GUESTS_COPY.contains(&uri)
    }

    /// The fields to write: those changed here that differ from `theirs`, the server's copy as
    /// just read (`None`: not read, those changed here). A list of guests written keeps those of
    /// the server's that `listed` keeps; `hold`: the lists aren't written, nor what comes with
    /// having guests when the server's copy had none.
    pub(super) fn fields(&self, theirs: Option<&CalEvent>, listed: &guests::Kept, hold: bool) -> Fields {
        let (e, me) = (self.e, self.me);
        let now = event_fields(e, me);
        let there = theirs.map(|t| event_fields(t, me));
        let was = self.was.map(|w| event_fields(w, me));
        let held = |uri: &str| hold && (guests::is_list(uri) || (MEETING.contains(&uri) && was.as_ref().is_none_or(|w| field(w, uri).is_none())));
        let differs = |uri: &str| was.as_ref().is_none_or(|w| field(w, uri) != field(&now, uri));
        let changed = |uri: &str| {
            if TIMES.contains(&uri) {
                TIMES.iter().any(|t| differs(t)) || differs("calendar:Recurrence")
            } else if REMINDER.contains(&uri) {
                REMINDER.iter().any(|t| differs(t))
            } else {
                differs(uri)
            }
        };
        let mut out = Fields::default();
        for (uri, x) in &now {
            if self.kept(uri) || held(uri) || !changed(uri) || there.as_ref().is_some_and(|t| field(t, uri) == Some(x.as_str())) {
                continue;
            }
            out.set(uri, &listed.with_kept(uri, x.clone()));
        }
        // Taken off: the last of its categories; the Teams meeting's id, from an appointment
        // whose meeting was taken out; the
        // Talk meeting's link, from one that no longer has it where the server's copy does (left
        // there, it would come back with the next sync and be followed again); the pattern of an
        // appointment that no longer repeats (an occurrence never had one), where the server's
        // copy has one.
        let had = |of: fn(&CalEvent) -> bool| self.was.is_none_or(of);
        let off = [
            (events::TEAMS_MEETING_ID, self.teams_meeting_taken_off),
            (events::TALK_LINK, e.talk_link.is_none() && had(|w| w.talk_link.is_some()) && theirs.is_some_and(|t| t.talk_link.is_some())),
            (
                "calendar:Recurrence",
                e.rrule.is_none() && e.recurrence_id.is_none() && had(|w| w.rrule.is_some()) && theirs.is_none_or(|t| t.rrule.is_some()),
            ),
            (
                "item:Categories",
                e.categories.is_empty() && had(|w| !w.categories.is_empty()) && theirs.or(self.was).is_some_and(|t| !t.categories.is_empty()),
            ),
        ];
        for (uri, _) in off.into_iter().filter(|(uri, off)| *off && !self.kept(uri)) {
            out.take_off(uri);
        }
        // A meeting of the user's whose room was taken off loses its resources too; so with its
        // optional guests, all taken off (or all made required), and the required ones, the last
        // of them included (a plain appointment, with no one invited, is left alone: nothing to
        // take off). Those the server's copy keeps stay.
        let mine = e.organizer.as_ref().is_none_or(|o| o.email.eq_ignore_ascii_case(me));
        for uri in guests::FIELDS.into_iter().filter(|uri| mine && !hold && field(&now, uri).is_none()) {
            let on_server = match &there {
                Some(t) => field(t, uri).is_some(),
                None => uri != "calendar:RequiredAttendees" && !e.attendees.is_empty(),
            };
            if !on_server || was.as_ref().is_some_and(|w| field(w, uri).is_none()) {
                continue;
            }
            match listed.of_field(uri) {
                "" => out.take_off(uri),
                more => {
                    let list = uri.strip_prefix("calendar:").unwrap_or("");
                    out.set(uri, &format!("<t:{list}>{more}</t:{list}>"));
                }
            }
        }
        out
    }

    /// Its times, as they were written before.
    pub(super) fn times(&self) -> Fields {
        let mut out = Fields::default();
        for (uri, x) in event_fields(self.e, self.me) {
            if TIMES.contains(&uri) && !self.kept(uri) {
                out.set(uri, &x);
            }
        }
        out
    }

    /// With nothing to write and the guests to be told all the same: the fields the server's copy
    /// (`theirs`) has as they are here, so that nothing changed there is written over; not the
    /// pattern, which set again makes a series anew, without its changed occurrences.
    pub(super) fn same_fields(&self, theirs: &CalEvent, listed: &guests::Kept) -> Fields {
        let there = event_fields(theirs, self.me);
        let mut out = Fields::default();
        for (uri, x) in event_fields(self.e, self.me) {
            if !self.kept(uri) && uri != "calendar:Recurrence" && field(&there, uri) == Some(x.as_str()) {
                out.set(uri, &listed.with_kept(uri, x));
            }
        }
        out
    }
}

/// What the user's copy of someone else's meeting keeps as its organizer made it, neither set nor
/// taken off here: the meeting's pattern and the zone it's set in, and the id of a Teams meeting of
/// Quatrelle's own. (The server keeps the user's answer to such a meeting, where it says
/// "Organizer" of the user's own.) Exchange refuses the zone written on a guest's copy, and the
/// whole change with it ("Set action is invalid for property.", naming `calendar:StartTimeZone`).
/// Two outside meetings changed here were refused so at every sync on 04/11, which was taken at
/// first for a refused answer.
const KEPT_ON_A_GUESTS_COPY: [&str; 4] = ["calendar:Recurrence", "calendar:StartTimeZone", "calendar:EndTimeZone", events::TEAMS_MEETING_ID];

/// The changes [`update_item`] makes, field by field, how the server had the appointment not
/// known, nor its copy read: each field set, and those it no longer has taken off.
#[cfg(test)]
pub(in crate::exchange::ews_pim) fn updates(e: &CalEvent, me: &str, teams_meeting_taken_off: bool) -> String {
    changes(e, me, teams_meeting_taken_off, None).0
}

/// [`updates`] with the fields' names, and only those that differ from `theirs`, the server's
/// copy when it was read (issue #312).
#[cfg(test)]
pub(in crate::exchange::ews_pim) fn changes(
    e: &CalEvent,
    me: &str,
    teams_meeting_taken_off: bool,
    theirs: Option<&CalEvent>,
) -> (String, Vec<&'static str>) {
    let f = Change { e, was: None, me, teams_meeting_taken_off, wait: GuestsWait::default() }.fields(theirs, &guests::Kept::default(), false);
    (f.updates, f.names)
}
