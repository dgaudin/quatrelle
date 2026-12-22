// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange (EWS): an invitation to some occurrences of a series, answered on the server as
//! Outlook answers one: on those occurrences' own items, so the series keeps its own answer and
//! the organizer is told about those occurrences alone (an answer to the series went to every
//! one).

use super::*;

impl Session {
    /// Answer an invitation that names occurrences only (no series), through the server: each
    /// occurrence waits, shown with the answer, to be answered on its item (asked for by its place
    /// in the series) at the next sync, the series' answer left as it is. Nothing is mailed from
    /// here: the server tells the organizer as `how` says, of a new time proposed too.
    pub(crate) fn answer_occurrences_by_server(&mut self, account: &str, uid: &str, events: &[CalEvent], stat: &str, how: &Telling) -> CmdResult {
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        // The user's own copies: a colleague's calendar opened here has its own, theirs to answer.
        let calendars = self.calendars_answered(account, |e| same_meeting(&e.event.uid, uid));
        let p = self.pim_mut(account);
        // None on the server yet: what waits here for the answer, in the user's own calendars.
        let own: Vec<String> = p.calendars.iter().filter(|c| c.is_own()).map(|c| c.id.clone()).collect();
        let mine_here =
            |e: &StoredEvent| if calendars.is_empty() { e.href.is_empty() || own.contains(&e.calendar) } else { calendars.contains(&e.calendar) };
        let master = p
            .events
            .iter()
            .find(|e| e.event.uid == uid && e.event.recurrence_id.is_none() && !e.href.is_empty() && mine_here(e))
            .map(|e| e.calendar.clone());
        let calendar = master.or_else(|| p.default_calendar().map(|c| c.id.clone())).unwrap_or_else(|| LOCAL.into());
        let mut answered = 0usize;
        for event in events.iter().filter(|e| e.recurrence_id.is_some()) {
            let this = |e: &StoredEvent| e.event.uid == uid && e.event.recurrence_id == event.recurrence_id && mine_here(e);
            // Invited to that occurrence alone, the user has no series: Exchange placed it in their
            // calendar as an appointment of its own (kept as `UID#start`), and the answer goes
            // there. A copy kept waiting for a series that won't come goes.
            let alone = |e: &StoredEvent| {
                !e.href.is_empty()
                    && mine_here(e)
                    && e.event.recurrence_id.is_none()
                    && e.event.rrule.is_none()
                    && same_meeting(&e.event.uid, uid)
                    && (e.event.start == event.start || Some(e.event.start) == event.recurrence_id)
            };
            let stored = |e: &StoredEvent| this(e) && !e.href.is_empty();
            if !p.events.iter().any(stored) && p.events.iter().any(alone) {
                p.events.retain(|e| !this(e));
            }
            let found = p.events.iter().position(stored).or_else(|| p.events.iter().position(alone)).or_else(|| p.events.iter().position(this));
            if let Some(e) = found.and_then(|i| p.events.get_mut(i)) {
                // A change made here before, not sent yet: it goes once the answer is given.
                e.changed_too |= e.dirty && e.respond.is_none();
                e.reply = how.reply(Some(e), &mine, stat);
                set_answer(&mut e.event, &mine, &me, stat);
                e.event.my_answer = stat.to_string();
                e.respond = Some(stat.to_string());
                e.proposed = how.proposed;
                e.dirty = true;
            } else {
                let mut shown = event.clone();
                set_answer(&mut shown, &mine, &me, stat);
                shown.my_answer = stat.to_string();
                p.events.push(StoredEvent {
                    calendar: calendar.clone(),
                    event: shown,
                    dirty: true,
                    respond: Some(stat.to_string()),
                    proposed: how.proposed,
                    reply: how.reply(None, &mine, stat),
                    ..Default::default()
                });
            }
            answered += 1;
        }
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"answer": stat, "uid": uid, "byServer": true, "sent": !how.quiet, "occurrences": answered}))
    }

    /// After a sync: the occurrences the server took the answer to. One kept here for the answer
    /// alone is let go (the server's own copy is read back), a declined one is gone from here as
    /// from the server, and one with its own item takes the answer. Whether a change made around
    /// an answer is still to send.
    pub(super) fn settle_occurrence_answers(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) -> bool {
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let p = self.pim_mut(account);
        let mut changed_too = false;
        for (uid, at, stat) in &sync.responded_at {
            let this = |e: &StoredEvent| e.event.uid == *uid && e.event.recurrence_id == Some(*at) && !telling::answered_since(e, sync);
            let on = settling::Answered::among(p, this);
            let this = |e: &StoredEvent| this(e) && on.takes(e);
            p.events.retain(|e| !(this(e) && (e.href.is_empty() || stat == "DECLINED")));
            for e in p.events.iter_mut().filter(|e| this(e)) {
                set_answer(&mut e.event, &mine, &me, stat);
                e.event.my_answer = stat.clone();
                e.respond = None;
                e.proposed = None;
                e.reply = Default::default();
                e.dirty = e.changed_too;
                changed_too |= e.changed_too;
                e.changed_too = false;
            }
        }
        changed_too
    }
}
