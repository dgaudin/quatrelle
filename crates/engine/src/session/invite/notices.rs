// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting messages and a calendar server that could send them itself (RFC 6638; see
//! `quatrelle_model::ical`'s scheduling).
//!
//! Quatrelle stays the one that mails invitations, changes, cancellations and answers, so each
//! guest gets one and the organizer one answer wherever they are; the server is told to send
//! none (`SCHEDULE-AGENT=CLIENT`, written as the meeting is stored). On such a server they wait
//! for it ([`Notice`]): an invitation or a change goes with the version the server stored (a
//! server may raise its `SEQUENCE`, and the copy it puts in a colleague's calendar is that
//! version), a cancellation once the server deleted the meeting (so a guest on that server
//! doesn't take it in while the server still keeps it), one occurrence's once the series is
//! stored without it. A guest's answer to a meeting the server put in the calendar itself (a
//! colleague's on the same server) is the server's to take on; one to the user's own copy, put
//! there by Quatrelle from the invitation's mail ([`ical::GUEST_COPY`]), is mailed once that
//! copy is on the server (deleted, for a refusal).
//!
//! Exchange and Microsoft 365 tell the guests themselves ([`Session::server_tells_guests`]):
//! none of this applies to them, and nothing is mailed for their meetings.
//!
//! What waits is bounded ([`MAX_NOTICES`]): past it, the oldest goes, said in the log without
//! who or what.

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::{MAX_NOTICES, Notice};

use super::*;
use crate::session::pim::own_calendar;

/// A message inviting the guests: the invitation itself, or a change (sent as one, said as an
/// update).
fn invites(method: &str) -> bool {
    matches!(method, "REQUEST" | "UPDATE")
}

/// The user's copy of the meeting `uid`: its parts in the account's own calendars.
fn own_parts<'a>(p: &'a Pim, uid: &str) -> Vec<&'a StoredEvent> {
    p.events.iter().filter(|e| e.event.uid == uid && own_calendar(&e.calendar)).collect()
}

/// Whether the server has yet to store something of a meeting: a part changed here and not sent,
/// or never stored.
fn unsent(parts: &[&StoredEvent]) -> bool {
    parts.iter().any(|e| e.dirty || (e.href.is_empty() && e.calendar != LOCAL))
}

/// Whether the server already schedules the user's meeting: it has it, and its copy doesn't
/// leave the messages to Quatrelle (stored by another program, or by Quatrelle before it said
/// who sends). The server goes on telling the guests; Quatrelle stores it as it is
/// (`quatrelle_net`'s DAV scheduling), and mails nothing of it.
fn server_schedules(parts: &[&StoredEvent]) -> bool {
    let stored = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()).is_some_and(|m| !m.href.is_empty());
    stored && !parts.iter().any(|e| e.event.client_scheduled)
}

/// The part of a meeting a message speaks of (`at`: an occurrence), as kept now.
fn part_at(parts: &[&StoredEvent], at: Option<i64>) -> Option<CalEvent> {
    parts.iter().find(|e| e.event.recurrence_id == at).map(|e| e.event.clone())
}

/// The meeting's series as kept now, else its first part.
fn series(parts: &[&StoredEvent]) -> Option<CalEvent> {
    parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()).map(|e| e.event.clone())
}

impl Session {
    /// Whether meeting messages about a copy in `calendar` wait for the account's calendar
    /// server: it schedules ([`Pim::auto_schedule`]), and the calendar is on it. Never on
    /// Exchange or Microsoft 365, which tell the guests themselves.
    pub(crate) fn waits_for_server(&self, account: &str, calendar: &str) -> bool {
        !self.server_tells_guests(account)
            && self.pim.get(account).is_some_and(|p| p.auto_schedule)
            && !calendar.is_empty()
            && calendar != LOCAL
            && own_calendar(calendar)
    }

    /// Invite the guests of the user's meeting (`REQUEST`) or tell them of a change (`UPDATE`),
    /// from its copy `stored` (the series, or one occurrence): now, or once the account's
    /// calendar server has that version, when it schedules. Says who tells them: `mail` (gone
    /// now), `later` (once the server has the change) or `server` (a meeting the server schedules:
    /// it tells them itself).
    pub(crate) fn mail_guests(&mut self, account: &str, stored: &StoredEvent, method: &str) -> Result<&'static str, CmdError> {
        let on_server = self.waits_for_server(account, &stored.calendar);
        let (unsent, servers) = self.pim.get(account).map_or((false, false), |p| {
            let parts = own_parts(p, &stored.event.uid);
            (unsent(&parts), server_schedules(&parts))
        });
        // The server schedules it: it tells the guests of the change itself.
        if on_server && servers {
            return Ok("server");
        }
        let wait = on_server && unsent;
        if !wait {
            self.send_invitations(&stored.event, account, method)?;
            return Ok("mail");
        }
        self.add_meeting_message(
            account,
            Notice { uid: stored.event.uid.clone(), method: method.into(), event: stored.event.clone(), ..Default::default() },
        );
        Ok("later")
    }

    /// Tell the guests of the user's meeting that it's off (`event`: the series, or the
    /// occurrence taken out), as it was kept in `calendar` at `href` (empty: never stored there).
    /// Guests never invited (their invitation still waiting for the server) hear nothing, and
    /// what was still to tell them of it goes. On a server that schedules, the whole meeting's
    /// cancellation waits for the server to delete it, one occurrence's for the series to be
    /// stored without it.
    pub(crate) fn tell_guests_off(&mut self, account: &str, event: &CalEvent, calendar: &str, href: &str) -> Result<(), CmdError> {
        let whole = event.recurrence_id.is_none();
        let p = self.pim_mut(account);
        let never_invited = p.notices.iter().any(|n| n.uid == event.uid && n.method == "REQUEST" && n.event.recurrence_id.is_none());
        let before = p.notices.len();
        p.notices.retain(|n| !(n.uid == event.uid && invites(&n.method) && (whole || n.event.recurrence_id == event.recurrence_id)));
        let dropped = p.notices.len() != before;
        // A meeting the server schedules: it calls it off itself as it deletes it (or stores the
        // series without the occurrence).
        let by_server = !href.is_empty() && !event.client_scheduled && self.waits_for_server(account, calendar);
        // Never invited; or nothing stored there to delete first, told now.
        if never_invited || by_server || !self.waits_for_server(account, calendar) || (whole && href.is_empty()) {
            if dropped {
                self.write_pim(account);
            }
            if !never_invited && !by_server {
                self.send_invitations(event, account, "CANCEL")?;
            }
            return Ok(());
        }
        let href = if whole { href.to_string() } else { String::new() };
        self.add_meeting_message(
            account,
            Notice { uid: event.uid.clone(), method: "CANCEL".into(), event: event.clone(), href, ..Default::default() },
        );
        Ok(())
    }

    /// Send the organizer the user's answer to their meeting `event`: now, or once the account's
    /// calendar server has the user's copy, when it schedules. `before`: the copy as it was
    /// before the answer, when that changed more than the answer (a declined one leaves the
    /// calendar, its item deleted on the server). A meeting the server put in the calendar
    /// itself is the server's to answer for, but for the user's words, mailed besides (`how`);
    /// the user's own copy ([`ical::GUEST_COPY`]), and one never stored there, are answered by
    /// mail. Kept quiet, nothing is sent.
    pub(super) fn answer_organizer(
        &mut self,
        account: &str,
        before: &[StoredEvent],
        event: &CalEvent,
        stat: &str,
        how: &Telling,
    ) -> Result<(), CmdError> {
        if how.quiet {
            self.keep_answer_quiet(account, before, event, stat);
            return Ok(());
        }
        // Nobody to tell (the user's own meeting, or no organizer to write to): as always.
        let tells = event.organizer.as_ref().is_some_and(|o| addr::is_valid_email(&o.email) && !self.is_my_address(&o.email));
        let Some(p) = self.pim.get(account).filter(|_| tells) else { return self.send_reply(account, event, stat, &how.note) };
        let now = own_parts(p, &event.uid);
        let all = || now.iter().copied().chain(before.iter());
        let calendar = all().find(|e| e.event.recurrence_id.is_none()).or_else(|| all().next()).map(|e| e.calendar.clone()).unwrap_or_default();
        let gone = stat == "DECLINED" && event.recurrence_id.is_none() && now.is_empty();
        let href = if gone { before.iter().find(|e| !e.href.is_empty()).map(|e| e.href.clone()).unwrap_or_default() } else { String::new() };
        let by_mail = all().any(|e| ical::is_guest_copy(&e.event)) || p.guest_copies.contains(&event.uid) || !how.note.is_empty();
        let first = if gone { !href.is_empty() } else { unsent(&now) };
        let stored = series(&now);
        let guest_copies: HashSet<String> = p.guest_copies.iter().cloned().collect();
        let n = Notice {
            uid: event.uid.clone(),
            method: "REPLY".into(),
            answer: stat.into(),
            event: event.clone(),
            href,
            by_mail,
            note: how.note.clone(),
        };
        if !self.waits_for_server(account, &calendar) || (gone && !first) {
            // Not on such a server, or never stored there: nobody but Quatrelle tells the organizer.
            return self.send_reply(account, event, stat, &how.note);
        }
        if first {
            self.add_meeting_message(account, n);
            return Ok(());
        }
        // The server has the copy as it is already: who tells the organizer is known now.
        self.send_notice(account, n, stored, &guest_copies)
    }

    /// Keep a message to send once the server has the change: the newest of each kind only (an
    /// invitation not sent yet takes a change in: the guests are invited once, to the version
    /// the server stores). Past [`MAX_NOTICES`], the oldest goes, said in the log without who or
    /// what.
    fn add_meeting_message(&mut self, account: &str, mut n: Notice) {
        let p = self.pim_mut(account);
        if n.method != "CANCEL" {
            let (uid, at, method) = (n.uid.clone(), n.event.recurrence_id, n.method.clone());
            let same = |x: &Notice| x.uid == uid && x.event.recurrence_id == at && (x.method == method || (invites(&x.method) && invites(&method)));
            if p.notices.iter().any(|x| same(x) && x.method == "REQUEST") {
                n.method = "REQUEST".into();
            }
            p.notices.retain(|x| !same(x));
        }
        p.notices.push(n);
        let extra = p.notices.len().saturating_sub(MAX_NOTICES);
        if extra > 0 {
            p.notices.drain(..extra);
            log::warn!("calendar: {extra} meeting messages waiting for the calendar server let go, the oldest (at most {MAX_NOTICES} wait)");
        }
        self.write_pim(account);
    }

    /// After a sync of the account's calendars: the guests' own copies Quatrelle put there learnt
    /// from their mark (an update taken from the organizer's mail comes without it), and the
    /// messages whose change the server now has sent. One about a meeting gone meanwhile isn't.
    pub(crate) fn after_dav_sync(&mut self, account: &str) {
        // Exchange and Microsoft 365: nothing waits, nor is marked (their calendars can be huge,
        // and synced every minute or two).
        if self.server_tells_guests(account) {
            return;
        }
        let Some(p) = self.pim.get_mut(account) else { return };
        let mut known: HashSet<String> = p.guest_copies.iter().cloned().collect();
        for e in p.events.iter().filter(|e| ical::is_guest_copy(&e.event)) {
            if known.insert(e.event.uid.clone()) {
                p.guest_copies.push(e.event.uid.clone());
            }
        }
        let notices = std::mem::take(&mut p.notices);
        let mut ready: Vec<(Notice, Option<CalEvent>)> = Vec::new();
        let mut waiting: Vec<Notice> = Vec::new();
        {
            let uids: HashSet<&str> = notices.iter().map(|n| n.uid.as_str()).collect();
            let mut parts: HashMap<&str, Vec<&StoredEvent>> = HashMap::new();
            for e in p.events.iter().filter(|e| uids.contains(e.event.uid.as_str()) && own_calendar(&e.calendar)) {
                parts.entry(e.event.uid.as_str()).or_default().push(e);
            }
            let deleting: HashSet<&str> = p.deleted.iter().map(|t| t.href.as_str()).filter(|h| !h.is_empty()).collect();
            for n in &notices {
                let of = parts.get(n.uid.as_str()).map_or(&[][..], Vec::as_slice);
                if unsent(of) || deleting.contains(n.href.as_str()) {
                    waiting.push(n.clone());
                } else {
                    let stored = if invites(&n.method) { part_at(of, n.event.recurrence_id) } else { series(of) };
                    ready.push((n.clone(), stored));
                }
            }
        }
        p.notices = waiting;
        let guest_copies = known;
        for (n, stored) in ready {
            let method = n.method.clone();
            // One that can't go (the account gone) isn't kept: it would never go.
            if self.send_notice(account, n, stored, &guest_copies).is_err() {
                log::info!("calendar: a meeting message ({method}) waiting for the calendar server couldn't be sent");
            }
        }
        self.forget_guest_copies(account);
    }

    /// The guests' own copies no longer kept nor waiting to be answered: forgotten.
    fn forget_guest_copies(&mut self, account: &str) {
        let Some(p) = self.pim.get_mut(account) else { return };
        let held: HashSet<&str> = p.events.iter().map(|e| e.event.uid.as_str()).chain(p.notices.iter().map(|n| n.uid.as_str())).collect();
        p.guest_copies.retain(|u| held.contains(u.as_str()));
    }

    /// Send a message whose change the server has (`stored`: the meeting's part it speaks of, as
    /// kept now).
    fn send_notice(&mut self, account: &str, n: Notice, stored: Option<CalEvent>, guest_copies: &HashSet<String>) -> Result<(), CmdError> {
        match n.method.as_str() {
            // The version the server stored, unless the server mailed the guests itself after all
            // (it says it delivered them: one that doesn't do as `SCHEDULE-AGENT` asks). Gone
            // meanwhile, it isn't sent.
            "REQUEST" | "UPDATE" => match stored {
                Some(s) if !s.server_delivered => {
                    self.send_invitations(&s, account, &n.method)?;
                    Ok(())
                }
                _ => Ok(()),
            },
            "CANCEL" => {
                let mut e = n.event;
                // One occurrence off: as new as the series the server keeps.
                if let Some(s) = &stored {
                    e.sequence = e.sequence.max(s.sequence);
                }
                self.send_invitations(&e, account, "CANCEL")?;
                Ok(())
            }
            "REPLY" if n.by_mail || guest_copies.contains(&n.uid) || stored.as_ref().is_some_and(ical::is_guest_copy) => {
                self.send_reply(account, &n.event, &n.answer, &n.note)
            }
            _ => Ok(()),
        }
    }
}
