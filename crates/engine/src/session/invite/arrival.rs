// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting invitations into the calendar as they arrive, before they're answered (upstream #20),
//! as Outlook has them: a new one unanswered (the user's answer `NEEDS-ACTION`), marked as the
//! user's own copy as a guest (`ical::GUEST_COPY`); an update from its organizer changes it,
//! keeping the answer given; a cancellation from its organizer takes out one never answered and
//! marks an answered one cancelled. Nothing is sent: the organizer hears only the user's own
//! answer. Exchange, Microsoft 365 and grommunio put invitations in the calendar on their server:
//! their accounts are left to it, and a CalDAV server that schedules (RFC 6638) is let say first,
//! at the next sync of the calendars, whether it put the meeting there itself. Guests' answers to
//! the user's meetings arriving the same way are recorded (`answers`, upstream #236). File ›
//! Options › Calendar turns both off.
//!
//! What waits: an account whose sync brings messages' headers first (IMAP, JMAP) says little of a
//! message before its source is here. Words alone are ordinary mail and never wait; a calendar
//! alone is a meeting's by its header, and its source is downloaded at once; one with parts, as
//! most invitations and much other mail come, waits for its source, which isn't asked for here:
//! it comes with the sync (the newest are downloaded ahead, up to a size), with "Download all", or
//! when the message is opened. So where nothing is downloaded ahead, an invitation with parts
//! goes into the calendar once its message is opened. The queue is in memory: what still waits
//! when Quatrelle closes is taken from its card.
//!
//! What's hostile: mail comes from anyone. A copy is only ever made unanswered; what's in the
//! calendar changes only from its organizer, and only for something newer (`invite_problem`),
//! never the user's own meeting; an update or a cancellation whose sender is in doubt (the sender
//! check, or a domain that doesn't vouch for it) waits for the user's hand; a copy the calendar
//! server put there itself is the server's, and only the user's own calendars are written (not
//! one they subscribe to). A stranger's thousands of messages make at most `MAX_ARRIVED_INVITES`
//! looked at in a pass, `MAX_ARRIVALS_KEPT` waiting, and `MAX_WAITING_CALENDARS` waiting for a
//! sync of the calendars; a message is read only up to `tidy::MAX_MESSAGE`, its calendar up to
//! `MAX_CALENDAR`, and taken with at most `MAX_PARTS` parts of its meeting, put in the calendar
//! in one pass over it.

use std::collections::{BTreeMap, BTreeSet};

use quatrelle_model::MessageKind;

use super::*;

mod early;

/// Most arrived messages looked at for an invitation in one pass.
pub(crate) const MAX_ARRIVED_INVITES: usize = 200;
/// Most arrived messages waiting to be looked at: past it, those at the head of the queue are let
/// go (the longest not looked at: one looked at whose source isn't here goes back to its end).
pub(crate) const MAX_ARRIVALS_KEPT: usize = 1000;
/// Most invitations waiting for their account's calendars to be found.
pub(crate) const MAX_WAITING_CALENDARS: usize = 200;

/// How many arrived messages are looked at in a pass, and how many wait at most.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArrivalBounds {
    pub(crate) pass: usize,
    pub(crate) kept: usize,
}

impl Default for ArrivalBounds {
    fn default() -> Self {
        Self { pass: MAX_ARRIVED_INVITES, kept: MAX_ARRIVALS_KEPT }
    }
}

/// The answer that isn't one yet.
const UNANSWERED: &str = "NEEDS-ACTION";

/// The message's version is newer than the stored one: a higher `SEQUENCE`, or the same one
/// stamped later.
fn newer(msg: &CalEvent, stored: &CalEvent) -> bool {
    msg.sequence > stored.sequence || (msg.sequence == stored.sequence && msg.dtstamp > stored.dtstamp && stored.dtstamp > 0)
}

/// The same version of an event: its `SEQUENCE`, `DTSTAMP` and organizer.
fn same_version(msg: &CalEvent, stored: &CalEvent) -> bool {
    let organizer = match (&msg.organizer, &stored.organizer) {
        (Some(a), Some(b)) => same_address(&a.email, &b.email),
        (None, None) => true,
        _ => false,
    };
    organizer && msg.sequence == stored.sequence && msg.dtstamp == stored.dtstamp
}

/// The user's answer on an event, when they're among its guests (`NEEDS-ACTION` where none is
/// written, RFC 5545's default).
fn answer_in(e: &CalEvent, mine: &[String]) -> Option<String> {
    let a = e.attendees.iter().find(|a| mine.contains(&without_mailto(&a.email).to_ascii_lowercase()))?;
    let stat = a.partstat.trim();
    Some(if stat.is_empty() { UNANSWERED.to_string() } else { stat.to_ascii_uppercase() })
}

/// Whether the user hasn't answered these parts of a meeting: their answer, wherever they're a
/// guest, still `NEEDS-ACTION`.
fn unanswered<'a>(parts: impl IntoIterator<Item = &'a StoredEvent>, mine: &[String]) -> bool {
    let mut answers = parts.into_iter().filter_map(|p| answer_in(&p.event, mine)).peekable();
    answers.peek().is_some() && answers.all(|a| a == UNANSWERED)
}

/// The user's copy of an invitation's part: their answer `stat` (still asked for while it's
/// none), marked as their own copy as a guest when `ours`.
fn guest_part(e: &mut CalEvent, mine: &[String], me: &str, stat: &str, ours: bool) {
    set_answer(e, mine, me, stat);
    if stat == UNANSWERED {
        for a in e.attendees.iter_mut().filter(|a| mine.contains(&without_mailto(&a.email).to_ascii_lowercase())) {
            a.rsvp = true;
        }
    }
    if ours {
        ical::mark_guest_copy(e);
    }
}

impl Session {
    /// Whether invitations coming into `account` are put in the calendar from here: the option
    /// on, and an account mail comes into from its server (a local one's comes from files and
    /// other accounts), not Exchange, Microsoft 365 or grommunio, which do it themselves.
    pub(super) fn takes_invitations(&self, account: &str) -> bool {
        self.prefs.process_meetings && self.account(account).is_some_and(|a| !a.is_local()) && !self.exchange_places_invites(account)
    }

    /// Make the bounds of the arrivals' queue smaller, to try them on a few messages.
    #[cfg(test)]
    pub(crate) fn set_arrival_bounds(&mut self, pass: usize, kept: usize) {
        self.arrival_bounds = ArrivalBounds { pass, kept };
    }

    /// Turn the option on or off. Off, what was waiting is let go: back on, nothing that came
    /// meanwhile is taken.
    pub(crate) fn process_meetings(&mut self, on: bool) {
        self.prefs.process_meetings = on;
        if !on {
            self.arrived_invites.clear();
            self.waiting_calendars.clear();
        }
    }

    /// New mail in an Inbox (not from blocked senders): what may be a meeting's message waits to
    /// be looked at (one its header says is a meeting's, its source not here, is downloaded; one
    /// whose kind isn't known yet is looked at once its source comes), then a pass. One bigger than
    /// a meeting's message is taken at never waits. Called on every look at the Inbox, so what
    /// waited for its source is taken once it's here.
    pub(crate) fn invitations_arrived(&mut self, account: &str, arrived: &[Summary]) {
        if !self.takes_invitations(account) {
            return;
        }
        let mut asked = 0;
        for m in arrived {
            let meeting = matches!(
                m.kind,
                MessageKind::MeetingRequest
                    | MessageKind::MeetingCanceled
                    | MessageKind::MeetingAccepted
                    | MessageKind::MeetingTentative
                    | MessageKind::MeetingDeclined
            );
            let too_big = usize::try_from(m.size).unwrap_or(usize::MAX) > tidy::MAX_MESSAGE;
            if !(meeting || m.kind.is_unknown()) || too_big || self.sender_blocked(&m.from.email) || self.arrived_invites.contains(&m.key) {
                continue;
            }
            if meeting && asked < self.arrival_bounds.pass && !self.source_here(&m.key) {
                self.jobs.push(quatrelle_model::Job::FetchBody { key: m.key.clone() });
                asked += 1;
            }
            self.arrived_invites.push_back(m.key.clone());
        }
        self.invitations_pass();
        let over = self.arrived_invites.len().saturating_sub(self.arrival_bounds.kept);
        if over > 0 {
            self.arrived_invites.drain(..over);
            log::warn!("{account}: {over} new messages not looked at for a meeting invitation: too many at once");
        }
    }

    /// An arrived message's source came: its invitation, if it has one, into the calendar.
    pub(crate) fn invitation_body(&mut self, key: &MessageKey) {
        let Some(i) = self.arrived_invites.iter().position(|k| k == key) else { return };
        self.arrived_invites.remove(i);
        let mut changed = BTreeMap::new();
        self.take_arrived(key, &mut changed, false);
        self.invitations_changed(changed);
    }

    /// After a sync of the account's calendars: the invitations that waited for them, in.
    pub(crate) fn place_waiting_invitations(&mut self, account: &str) {
        if !self.waiting_calendars.iter().any(|k| k.account == account) {
            return;
        }
        let (now, rest): (Vec<MessageKey>, Vec<MessageKey>) =
            std::mem::take(&mut self.waiting_calendars).into_iter().partition(|k| k.account == account);
        self.waiting_calendars = rest;
        let mut changed = BTreeMap::new();
        for key in now {
            self.take_arrived(&key, &mut changed, true);
        }
        self.invitations_changed(changed);
    }

    /// One pass over what arrived: at most `MAX_ARRIVED_INVITES` looked at, oldest first; those
    /// whose source isn't here yet wait for it.
    fn invitations_pass(&mut self) {
        let mut changed = BTreeMap::new();
        let mut later = Vec::new();
        for _ in 0..self.arrival_bounds.pass {
            let Some(key) = self.arrived_invites.pop_front() else { break };
            if self.source_here(&key) {
                self.take_arrived(&key, &mut changed, false);
            } else {
                later.push(key);
            }
        }
        self.arrived_invites.extend(later);
        self.invitations_changed(changed);
    }

    /// Each account whose calendar changed saved once, and synced when its server has something
    /// to learn.
    fn invitations_changed(&mut self, changed: BTreeMap<String, bool>) {
        for (account, remote) in changed {
            self.after_pim_change(&account, remote);
        }
    }

    /// Whether a message's source is here: kept, or held with it open.
    pub(in crate::session) fn source_here(&self, key: &MessageKey) -> bool {
        self.store.as_ref().is_some_and(|s| s.has_body(key)) || self.held_source(key).is_some()
    }

    /// Whether the meeting's copy in `account` is the user's own as a guest: marked, or known as
    /// one (an answer taken from the mail replaced the marked one).
    fn own_copy<'a>(&self, account: &str, uid: &str, mut parts: impl Iterator<Item = &'a StoredEvent>) -> bool {
        parts.any(|s| ical::is_guest_copy(&s.event)) || self.pim.get(account).is_some_and(|p| p.guest_copies.iter().any(|u| u == uid))
    }

    /// Whether `msg`, a `REQUEST`, is the very invitation put in the calendar as it arrived
    /// (`parts`, its copy in `account`): the user's own copy as a guest, not answered yet, at the
    /// message's version. Answering it from its message changes nothing else, whoever sent it (a
    /// calendar service sends for the organizer); a newer version, or a cancellation, still has
    /// to come from the organizer.
    pub(super) fn as_arrived(&self, account: &str, msg: &[&CalEvent], parts: &[&StoredEvent]) -> bool {
        let Some(uid) = parts.first().map(|s| s.event.uid.as_str()) else { return false };
        let by_part = parts_by_occurrence(parts);
        self.own_copy(account, uid, parts.iter().copied())
            && unanswered(parts.iter().copied(), &self.my_addresses())
            && msg.iter().all(|m| by_part.get(&m.recurrence_id).is_some_and(|s| same_version(m, &s.event)))
    }

    /// Whether the meeting's copy is one the account's calendar server put there itself (it
    /// schedules, RFC 6638): the server's to change.
    fn servers_copy(&self, account: &str, uid: &str, parts: &[StoredEvent]) -> bool {
        !self.own_copy(account, uid, parts.iter()) && parts.iter().any(|s| !s.href.is_empty() && self.waits_for_server(account, &s.calendar))
    }

    /// Whether the account's calendars are on a server not asked yet where they are: a new
    /// invitation waits for them rather than going into the calendar on this computer.
    fn calendars_unknown(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| {
            let c = &a.config;
            c.oauth.is_none() && c.ews.is_none() && c.graph.is_none() && !quatrelle_model::google_mailbox(&c.imap.host, &c.smtp.host)
        }) && self.pim.get(account).is_none_or(|p| p.caldav_home.is_none())
    }

    /// An invitation waiting for a sync of its account's calendars. Past `MAX_WAITING_CALENDARS`, the
    /// oldest goes without a copy, as before this came (answering it puts it there).
    fn wait_for_calendars(&mut self, key: &MessageKey) {
        if self.waiting_calendars.contains(key) {
            return;
        }
        if self.waiting_calendars.len() >= MAX_WAITING_CALENDARS {
            self.waiting_calendars.remove(0);
            log::warn!("{}: an invitation not put in the calendar: too many wait for a sync of the calendars", key.account);
        }
        self.waiting_calendars.push(key.clone());
    }

    /// An arrived message's invitation or cancellation into the calendar of the account it came
    /// to; `changed` gathers the accounts changed, and whether their server has something to
    /// learn. `synced`: the account's calendars were just read again.
    fn take_arrived(&mut self, key: &MessageKey, changed: &mut BTreeMap<String, bool>, synced: bool) {
        let account = key.account.clone();
        if !self.takes_invitations(&account) {
            return;
        }
        // Read once, and only a message of a size a meeting's comes in (the bound tidying up
        // has): a bigger one is left for the user to open.
        let Some(raw) = self.readable_raw(key).filter(|r| r.len() <= tidy::MAX_MESSAGE) else { return };
        let Some(parsed) = mime::parse(&raw) else { return };
        let Some((cal, sender)) = calendar_part(&parsed).and_then(|(index, from)| self.calendar_at(&raw, index, from)) else { return };
        // A guest's answer to the user's meeting: recorded now, or left for Record the answer.
        if cal.method.as_deref() == Some("REPLY") {
            if let Ok(Some(remote)) = self.take_answer(&account, &parsed, &cal, &sender) {
                *changed.entry(account).or_default() |= remote;
            }
            return;
        }
        let Some(uid) = cal.events.first().map(|e| e.uid.clone()).filter(|u| !u.trim().is_empty()) else { return };
        let mine = self.my_addresses();
        // The user's own meeting (a copy to themselves, or one account inviting another): theirs.
        if cal.events.iter().any(|e| e.organizer.as_ref().is_some_and(|o| mine.contains(&without_mailto(&o.email).to_ascii_lowercase()))) {
            return;
        }
        // One message brings so many parts of its meeting at most: past that, none.
        if cal.events.iter().filter(|e| e.uid == uid).count() > MAX_PARTS {
            log::warn!("{account}: a meeting's message naming more than {MAX_PARTS} parts of it not put in the calendar");
            return;
        }
        // From someone else than its organizer, about the user's own meeting, or older than the
        // copy: left as it is.
        if self.invite_problem(&cal, &sender, &account).is_some() {
            return;
        }
        let method = cal.method.clone().unwrap_or_default();
        let events: Vec<CalEvent> = cal.events.into_iter().filter(|e| e.uid == uid).collect();
        // Occurrences without their series are each taken on their own: a stranger's file naming
        // thousands isn't.
        if events.is_empty() || (events.iter().all(|e| e.recurrence_id.is_some()) && events.len() > MAX_OCCURRENCES_ANSWERED) {
            return;
        }
        // The user's own copy: a calendar they subscribe to keeps what its owner published.
        let parts: Vec<StoredEvent> = self
            .pim
            .get(&account)
            .map(|p| p.events.iter().filter(|e| e.event.uid == uid && owned(&p.calendars, &e.calendar)).cloned().collect())
            .unwrap_or_default();
        // An update or a cancellation whose sender is in doubt (what the reading pane warns of,
        // or a domain that doesn't vouch for it) changes nothing: its card stays, to be taken by
        // hand. A new invitation replaces nothing: it comes in.
        if (!parts.is_empty() || method == "CANCEL") && self.doubtful_sender(&parsed) {
            return;
        }
        let remote = match method.as_str() {
            "REQUEST" if parts.is_empty() => self.new_copy(key, &account, &uid, events, &mine, synced),
            "REQUEST" => self.update_copy(&account, &uid, &parts, events, &mine),
            "CANCEL" if !parts.is_empty() => self.cancel_copy(&account, &uid, &parts, &events, &mine),
            "CANCEL" => self.cancel_early(&account, &uid, &events, &sender),
            _ => None,
        };
        if let Some(remote) = remote {
            *changed.entry(account).or_default() |= remote;
        }
    }

    /// A new invitation: its copy, unanswered, in the account's calendar (the one events go to,
    /// on its server when it has one). It waits for the next sync of the calendars while they
    /// aren't found, and on a server that schedules (RFC 6638), which may have put the meeting
    /// there itself (a colleague's): a second copy, the user's own, would have the answer mailed
    /// as well as sent by the server. Its cancellation read first keeps it out, or the occurrences
    /// it called off (`early`). `Some(remote)` when the calendar changed.
    fn new_copy(&mut self, key: &MessageKey, account: &str, uid: &str, mut events: Vec<CalEvent>, mine: &[String], synced: bool) -> Option<bool> {
        let off = match self.called_off(account, &events) {
            early::CalledOff::Whole => return None,
            early::CalledOff::Some(at) => at,
            early::CalledOff::Not => BTreeSet::new(),
        };
        let calendar = self.pim.get(account).and_then(Pim::default_calendar).map(|c| c.id.clone()).unwrap_or_else(|| LOCAL.into());
        let server_may = !synced && self.waits_for_server(account, &calendar);
        if self.calendars_unknown(account) || server_may {
            self.wait_for_calendars(key);
            if server_may {
                self.ask_pim_sync(account);
            }
            return None;
        }
        events.retain(|e| e.recurrence_id.is_none_or(|at| !off.contains(&at)));
        if events.is_empty() {
            return None;
        }
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        for e in &mut events {
            guest_part(e, mine, &me, UNANSWERED, true);
        }
        let p = self.pim_mut(account);
        let mut remote = put_parts(p, &calendar, uid, events);
        remote |= drop_occurrences(p, uid, &off, true);
        // Known as the user's own even once an answer taken from the mail replaces it (on a
        // server's calendar: what's no longer there is forgotten after each sync of them).
        if calendar != LOCAL && !p.guest_copies.iter().any(|u| u == uid) {
            p.guest_copies.push(uid.to_string());
        }
        Some(remote)
    }

    /// An update from the organizer (`invite_problem` said so) of a meeting in the calendar: taken
    /// when newer than what's there. Each part keeps the user's answer once they gave one, unless
    /// it moved: they're asked again, as Outlook asks them. Occurrences changed on their own that
    /// the message doesn't name stay, unless the series moved (they were for its old days).
    fn update_copy(&mut self, account: &str, uid: &str, parts: &[StoredEvent], mut events: Vec<CalEvent>, mine: &[String]) -> Option<bool> {
        let by_part: BTreeMap<Option<i64>, &StoredEvent> = parts.iter().rev().map(|s| (s.event.recurrence_id, s)).collect();
        let counterpart = |m: &CalEvent| by_part.get(&m.recurrence_id).or_else(|| by_part.get(&None)).copied();
        if self.servers_copy(account, uid, parts) || !events.iter().any(|m| counterpart(m).is_none_or(|s| newer(m, &s.event))) {
            return None;
        }
        let ours = self.own_copy(account, uid, parts.iter());
        let unanswered = unanswered(parts, mine);
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let calendar = by_part.get(&None).or_else(|| by_part.values().next()).map(|s| s.calendar.clone()).unwrap_or_else(|| LOCAL.into());
        let old_series = by_part.get(&None).map(|s| &s.event);
        let series_moved =
            events.iter().find(|e| e.recurrence_id.is_none()).zip(old_series).is_some_and(|(new, old)| ical::moved_for_guests(old, new));
        for e in &mut events {
            let moved = match by_part.get(&e.recurrence_id) {
                Some(s) => ical::moved_for_guests(&s.event, e),
                None => moved_occurrence(old_series, e),
            };
            let stat = if unanswered || moved { None } else { counterpart(e).and_then(|s| answer_in(&s.event, mine)) };
            guest_part(e, mine, &me, stat.as_deref().unwrap_or(UNANSWERED), ours);
        }
        let named: BTreeSet<Option<i64>> = events.iter().map(|e| e.recurrence_id).collect();
        let gone: Vec<StoredEvent> = if series_moved {
            // Those with an item of their own on the server are deleted there.
            let kept: BTreeSet<&str> = parts.iter().filter(|s| named.contains(&s.event.recurrence_id)).map(|s| s.href.as_str()).collect();
            parts
                .iter()
                .filter(|s| !named.contains(&s.event.recurrence_id) && !s.href.is_empty() && !kept.contains(s.href.as_str()))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let p = self.pim_mut(account);
        let mut remote = false;
        if series_moved {
            p.events.retain(|e| !(e.event.uid == uid && owned(&p.calendars, &e.calendar) && !named.contains(&e.event.recurrence_id)));
            remote |= delete_items(p, &gone, true);
        }
        remote |= put_parts(p, &calendar, uid, events);
        Some(remote)
    }

    /// A cancellation from the organizer: a copy never answered goes, as if it hadn't come; an
    /// answered one is marked cancelled (shown as called off until the user removes it, out of
    /// their time), on its server too. The whole meeting, or the occurrences it names.
    fn cancel_copy(&mut self, account: &str, uid: &str, parts: &[StoredEvent], events: &[CalEvent], mine: &[String]) -> Option<bool> {
        if self.servers_copy(account, uid, parts) {
            return None;
        }
        let ours = self.own_copy(account, uid, parts.iter());
        let whole = events.iter().any(|e| e.recurrence_id.is_none());
        let named: BTreeSet<i64> = events.iter().filter_map(|e| e.recurrence_id).collect();
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let by_part: BTreeMap<Option<i64>, &StoredEvent> = parts.iter().rev().map(|s| (s.event.recurrence_id, s)).collect();
        let calendar = by_part.get(&None).or_else(|| by_part.values().next()).map(|s| s.calendar.clone()).unwrap_or_else(|| LOCAL.into());
        let unanswered = unanswered(parts, mine);
        // An occurrence with no copy of its own gets one, cancelled, which takes its place in
        // the calendar with the answer given.
        let alone: Vec<CalEvent> = events
            .iter()
            .filter(|m| !whole && !unanswered && m.recurrence_id.is_some() && !by_part.contains_key(&m.recurrence_id))
            .map(|m| {
                let mut e = m.clone();
                let stat = by_part.get(&None).and_then(|s| answer_in(&s.event, mine));
                guest_part(&mut e, mine, &me, stat.as_deref().unwrap_or(UNANSWERED), ours);
                e.status = "CANCELLED".into();
                e
            })
            .collect();
        let p = self.pim_mut(account);
        let mut remote = false;
        if unanswered && whole {
            remote |= delete_items(p, parts, true);
            p.events.retain(|e| !(e.event.uid == uid && owned(&p.calendars, &e.calendar)));
        } else if unanswered {
            remote |= drop_occurrences(p, uid, &named, true);
        } else {
            let off = |e: &StoredEvent| {
                e.event.uid == uid && owned(&p.calendars, &e.calendar) && (whole || e.event.recurrence_id.is_some_and(|at| named.contains(&at)))
            };
            for e in p.events.iter_mut().filter(|e| off(e)) {
                e.changing();
                e.event.status = "CANCELLED".into();
                e.dirty |= e.calendar != LOCAL;
                remote |= e.calendar != LOCAL;
            }
            remote |= put_parts(p, &calendar, uid, alone);
        }
        Some(remote)
    }
}

/// Whether a message's occurrence `e`, with no copy of its own here, is at another time than its
/// series (`series`, as kept here) has it: its start, its length, all day or not. No series to
/// tell: as if it had.
fn moved_occurrence(series: Option<&CalEvent>, e: &CalEvent) -> bool {
    let (Some(s), Some(at)) = (series, e.recurrence_id) else { return true };
    let len = s.end.saturating_sub(s.start);
    e.start != at || e.end != at.saturating_add(len) || e.all_day != s.all_day
}
