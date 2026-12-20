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
//! What's hostile: mail comes from anyone. A copy is only ever made unanswered; what's in the
//! calendar changes only from its organizer, and only for something newer (`invite_problem`); a
//! copy the calendar server put there itself is the server's. A stranger's thousands of messages
//! make at most `MAX_ARRIVED_INVITES` looked at in a pass, `MAX_ARRIVALS_KEPT` waiting, and
//! `MAX_WAITING_CALENDARS` waiting for a sync of the calendars.

use std::collections::BTreeMap;

use quatrelle_model::MessageKind;

use super::*;

/// Most arrived messages looked at for an invitation in one pass.
pub(crate) const MAX_ARRIVED_INVITES: usize = 200;
/// Most arrived messages waiting to be looked at: past it, the oldest are let go.
pub(crate) const MAX_ARRIVALS_KEPT: usize = 1000;
/// Most invitations waiting for their account's calendars to be found.
pub(crate) const MAX_WAITING_CALENDARS: usize = 200;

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

/// The stored part a message's part is weighed against: the same occurrence, else the series.
fn counterpart<'a>(parts: &'a [StoredEvent], m: &CalEvent) -> Option<&'a StoredEvent> {
    parts.iter().find(|s| s.event.recurrence_id == m.recurrence_id).or_else(|| parts.iter().find(|s| s.event.recurrence_id.is_none()))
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
    /// be looked at (a meeting's whose source isn't here is downloaded; one whose kind isn't known
    /// yet, its header only read, is looked at once its source comes), then a pass. Called on
    /// every look at the Inbox, so what waited for its source is taken once it's here.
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
            if !(meeting || m.kind.is_unknown()) || self.sender_blocked(&m.from.email) || self.arrived_invites.contains(&m.key) {
                continue;
            }
            if meeting && asked < MAX_ARRIVED_INVITES && !self.source_here(&m.key) {
                self.jobs.push(quatrelle_model::Job::FetchBody { key: m.key.clone() });
                asked += 1;
            }
            self.arrived_invites.push_back(m.key.clone());
        }
        self.invitations_pass();
        let over = self.arrived_invites.len().saturating_sub(MAX_ARRIVALS_KEPT);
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
        for _ in 0..MAX_ARRIVED_INVITES {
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
    fn source_here(&self, key: &MessageKey) -> bool {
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
        self.own_copy(account, uid, parts.iter().copied())
            && unanswered(parts.iter().copied(), &self.my_addresses())
            && msg.iter().all(|m| parts.iter().any(|s| s.event.recurrence_id == m.recurrence_id && same_version(m, &s.event)))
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
        let Some((cal, sender)) = self.message_invitation(key) else { return };
        // A guest's answer to the user's meeting: recorded now, or left for Record the answer.
        if cal.method.as_deref() == Some("REPLY") {
            if self.take_answer(&account, key) == Ok(true) {
                let uid = answers::answered_part(&cal).map(|e| e.uid.as_str()).unwrap_or_default();
                let remote = self.pim.get(&account).is_some_and(|p| p.events.iter().any(|e| e.event.uid == uid && e.calendar != LOCAL));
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
        // From someone else than its organizer, or older than the copy: left as it is.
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
        let parts: Vec<StoredEvent> = self.stored_parts_in(Some(&account), &uid).map(|(_, p)| p.into_iter().cloned().collect()).unwrap_or_default();
        let remote = match method.as_str() {
            "REQUEST" if parts.is_empty() => self.new_copy(key, &account, &uid, events, &mine, synced),
            "REQUEST" => self.update_copy(&account, &uid, &parts, events, &mine),
            "CANCEL" if !parts.is_empty() => self.cancel_copy(&account, &uid, &parts, &events, &mine),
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
    /// as well as sent by the server. `Some(remote)` when the calendar changed.
    fn new_copy(&mut self, key: &MessageKey, account: &str, uid: &str, events: Vec<CalEvent>, mine: &[String], synced: bool) -> Option<bool> {
        let calendar = self.pim.get(account).and_then(Pim::default_calendar).map(|c| c.id.clone()).unwrap_or_else(|| LOCAL.into());
        let server_may = !synced && self.waits_for_server(account, &calendar);
        if self.calendars_unknown(account) || server_may {
            self.wait_for_calendars(key);
            if server_may {
                self.ask_pim_sync(account);
            }
            return None;
        }
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let p = self.pim_mut(account);
        let mut remote = false;
        for mut e in events {
            guest_part(&mut e, mine, &me, UNANSWERED, true);
            remote |= put_occurrence(p, &calendar, e);
        }
        // Known as the user's own even once an answer taken from the mail replaces it (on a
        // server's calendar: what's no longer there is forgotten after each sync of them).
        if calendar != LOCAL && !p.guest_copies.iter().any(|u| u == uid) {
            p.guest_copies.push(uid.to_string());
        }
        Some(remote)
    }

    /// An update from the organizer (`invite_problem` said so) of a meeting in the calendar: taken
    /// when newer than what's there, keeping the user's answer once they gave one. The series
    /// sent again stands for all of it: occurrences it no longer names go.
    fn update_copy(&mut self, account: &str, uid: &str, parts: &[StoredEvent], events: Vec<CalEvent>, mine: &[String]) -> Option<bool> {
        if self.servers_copy(account, uid, parts) || !events.iter().any(|m| counterpart(parts, m).is_none_or(|s| newer(m, &s.event))) {
            return None;
        }
        let ours = self.own_copy(account, uid, parts.iter());
        let unanswered = unanswered(parts, mine);
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let calendar = parts
            .iter()
            .find(|s| s.event.recurrence_id.is_none())
            .or_else(|| parts.first())
            .map(|s| s.calendar.clone())
            .unwrap_or_else(|| LOCAL.into());
        let p = self.pim_mut(account);
        let mut remote = false;
        if events.iter().any(|e| e.recurrence_id.is_none()) {
            let named: Vec<Option<i64>> = events.iter().map(|e| e.recurrence_id).collect();
            let kept: Vec<&str> = parts.iter().filter(|s| named.contains(&s.event.recurrence_id)).map(|s| s.href.as_str()).collect();
            // Those with an item of their own on the server are deleted there.
            let gone: Vec<StoredEvent> = parts
                .iter()
                .filter(|s| !named.contains(&s.event.recurrence_id) && !s.href.is_empty() && !kept.contains(&s.href.as_str()))
                .cloned()
                .collect();
            p.events.retain(|e| !(e.event.uid == uid && !named.contains(&e.event.recurrence_id)));
            remote |= delete_items(p, &gone);
        }
        for mut e in events {
            let stat = if unanswered { None } else { counterpart(parts, &e).and_then(|s| answer_in(&s.event, mine)) };
            guest_part(&mut e, mine, &me, stat.as_deref().unwrap_or(UNANSWERED), ours);
            remote |= put_occurrence(p, &calendar, e);
        }
        Some(remote)
    }

    /// A cancellation from the organizer: a copy never answered goes, as if it hadn't come; an
    /// answered one is marked cancelled (out of the calendar's view, and of the user's time), on
    /// its server too. The whole meeting, or the occurrences it names.
    fn cancel_copy(&mut self, account: &str, uid: &str, parts: &[StoredEvent], events: &[CalEvent], mine: &[String]) -> Option<bool> {
        if self.servers_copy(account, uid, parts) {
            return None;
        }
        let ours = self.own_copy(account, uid, parts.iter());
        let whole = events.iter().any(|e| e.recurrence_id.is_none());
        let named: Vec<i64> = events.iter().filter_map(|e| e.recurrence_id).collect();
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let calendar = parts
            .iter()
            .find(|s| s.event.recurrence_id.is_none())
            .or_else(|| parts.first())
            .map(|s| s.calendar.clone())
            .unwrap_or_else(|| LOCAL.into());
        let unanswered = unanswered(parts, mine);
        let p = self.pim_mut(account);
        let mut remote = false;
        if unanswered && whole {
            remote |= delete_items(p, parts);
            p.events.retain(|e| e.event.uid != uid);
        } else if unanswered {
            for at in named {
                remote |= drop_occurrence(p, uid, at);
            }
        } else {
            for e in p.events.iter_mut().filter(|e| e.event.uid == uid && (whole || e.event.recurrence_id.is_some_and(|at| named.contains(&at)))) {
                e.event.status = "CANCELLED".into();
                e.dirty |= e.calendar != LOCAL;
                remote |= e.calendar != LOCAL;
            }
            // An occurrence with no copy of its own gets one, cancelled, which keeps it out of
            // the calendar with the answer given.
            let alone = events.iter().filter(|m| m.recurrence_id.is_some() && !parts.iter().any(|s| s.event.recurrence_id == m.recurrence_id));
            for m in alone.filter(|_| !whole) {
                let mut e = m.clone();
                let stat = counterpart(parts, &e).and_then(|s| answer_in(&s.event, mine));
                guest_part(&mut e, mine, &me, stat.as_deref().unwrap_or(UNANSWERED), ours);
                e.status = "CANCELLED".into();
                remote |= put_occurrence(p, &calendar, e);
            }
        }
        Some(remote)
    }
}
