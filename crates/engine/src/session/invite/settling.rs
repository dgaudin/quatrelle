// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin

//! After a calendar sync on a server that answers invitations itself (Exchange, Microsoft 365):
//! the answers the server took settle on the meetings it keeps, and those it refused twice are
//! let go, so that the organizer is told once and only once.

use super::*;

/// The copies of a meeting an answer was given on: those its settling touches.
pub(super) struct Answered {
    /// The calendars with a copy whose answer waits.
    calendars: Vec<String>,
    /// The calendars that are the user's own, when it waits on a copy the server didn't have yet:
    /// the server's may be in another of them.
    own: Vec<String>,
}

impl Answered {
    /// Those of the copies `this` takes.
    pub(super) fn among(p: &Pim, this: impl Fn(&StoredEvent) -> bool) -> Self {
        let waiting: Vec<&StoredEvent> = p.events.iter().filter(|e| e.respond.is_some() && this(e)).collect();
        let own = if waiting.iter().any(|e| e.href.is_empty()) {
            p.calendars.iter().filter(|c| c.is_own()).map(|c| c.id.clone()).collect()
        } else {
            Vec::new()
        };
        Self { calendars: waiting.iter().map(|e| e.calendar.clone()).collect(), own }
    }

    pub(super) fn takes(&self, e: &StoredEvent) -> bool {
        self.calendars.contains(&e.calendar) || self.own.contains(&e.calendar)
    }
}

impl Session {
    /// After a sync: the invitations the server answered take their answer (a declined one leaves
    /// the calendar, as the server took it out), and what waited for it goes. (Those whose answer
    /// the server refused again went before: [`Session::drop_refused_answers`].) Then copies of
    /// invitations made here before the server answered them (accepted from the invitation,
    /// never sent: they showed beside the server's meeting, twice) become the user's answer on
    /// the server's meeting. Whether there's something new to send (a change made around an
    /// answer given, or an answer to give).
    pub(crate) fn settle_answers(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) -> bool {
        if !self.server_answers(account) {
            return false;
        }
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let p = self.pim_mut(account);
        // A change made here around the answer (Show As, Private…): the server gave the answer
        // alone, so the change goes now, as any change does.
        let mut changed_too = false;
        for (uid, stat) in &sync.responded {
            // One answered again here since that sync left still waits.
            let this = |e: &StoredEvent| answer_for(&e.event.uid, uid) && !telling::answered_since(e, sync);
            // On the copy answered alone: a colleague's calendar has its own, with their answer.
            let on = Answered::among(p, this);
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
        changed_too |= self.settle_occurrence_answers(account, sync);
        // Answers still waiting for a meeting the sync brought: on its copy now (issue #364).
        changed_too |= self.wait_on_servers_copy(account, sync);
        let p = self.pim_mut(account);
        // Copies of invitations: an appointment never sent, someone else's meeting, answered by
        // the user, whose meeting the server has.
        let mine_answer = |e: &CalEvent| e.attendees.iter().find(|a| mine.contains(&a.email.to_ascii_lowercase())).map(|a| a.partstat.clone());
        let copies: Vec<(String, String)> = p
            .events
            .iter()
            .filter(|e| e.href.is_empty() && e.respond.is_none() && e.event.recurrence_id.is_none())
            .filter(|e| e.event.organizer.as_ref().is_some_and(|o| !mine.contains(&o.email.to_ascii_lowercase())))
            .filter_map(|e| {
                mine_answer(&e.event).filter(|s| matches!(s.as_str(), "ACCEPTED" | "TENTATIVE" | "DECLINED")).map(|s| (e.event.uid.clone(), s))
            })
            .filter(|(uid, _)| {
                p.events
                    .iter()
                    .any(|x| !x.href.is_empty() && p.owns(&x.calendar) && x.event.recurrence_id.is_none() && same_meeting(&x.event.uid, uid))
            })
            .collect();
        for (uid, stat) in &copies {
            log::info!("{account}: an invitation's copy made here ({uid}) becomes the answer on the server's meeting");
            p.events.retain(|e| !(e.href.is_empty() && same_meeting(&e.event.uid, uid)));
            for e in p.events.iter_mut().filter(|e| {
                !e.href.is_empty() && e.event.recurrence_id.is_none() && same_meeting(&e.event.uid, uid) && owned(&p.calendars, &e.calendar)
            }) {
                set_answer(&mut e.event, &mine, &me, stat);
                e.respond = Some(stat.clone());
                e.dirty = true;
            }
        }
        changed_too || !copies.is_empty()
    }

    /// Answers the server refused at two syncs running (one refused for good was otherwise
    /// sent again at every sync, the organizer never told): the meeting is left unanswered
    /// from here, and what waited for it goes (or it would be made the answer on the server's meeting again). Said
    /// once, with the server's words, so the user can answer it in Outlook on the web; their
    /// words to the organizer are kept, and offered back with that notice. Refused
    /// the first time, the answer stays as it is, nothing said, and is sent again at the next
    /// sync: a busy server refuses for a while (too many connections, an internal error) as it
    /// refuses for good. That first refusal is forgotten once the server takes the answer, or
    /// nothing waits to be answered there any more; it's held in memory only. Done when a sync's
    /// result comes, before the server's copies are weighed, so the meeting comes back as the
    /// server keeps it.
    pub(crate) fn drop_refused_answers(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) {
        if self.refused_once.iter().any(|(a, _)| a == account) {
            let events = self.pim.get(account).map(|p| p.events.as_slice()).unwrap_or_default();
            let waits = |uid: &str| events.iter().any(|e| e.event.uid == uid && e.respond.is_some());
            let given = |uid: &str| sync.responded.iter().any(|(u, _)| same_meeting(u, uid));
            self.refused_once.retain(|(a, uid)| a != account || (waits(uid) && !given(uid)));
        }
        // Refused before this sync: the same answer refused twice in one sync counts once.
        let before: HashSet<String> = self.refused_once.iter().filter(|(a, _)| a == account).map(|(_, u)| u.clone()).collect();
        for (uid, why) in &sync.refused_answers {
            let key = (account.to_string(), uid.clone());
            // Refused, yet the server's copy read back has it (issue #385): given.
            if self.given_all_the_same(account, uid, why, sync) {
                continue;
            }
            if !before.contains(uid) {
                log::info!("{account}: the server refused the answer to {uid} ({why}); sent again at the next sync before it counts");
                self.refused_once.insert(key);
                continue;
            }
            self.refused_once.remove(&key);
            let p = self.pim_mut(account);
            // Of the copy answered alone, here too.
            let on = Answered::among(p, |e| same_meeting(&e.event.uid, uid));
            let this = |e: &StoredEvent| same_meeting(&e.event.uid, uid) && on.takes(e);
            let summary = p.events.iter().find(|e| this(e)).map(|e| e.event.summary.clone()).unwrap_or_default();
            // The user's words to the organizer: given back, else they went with the answer.
            let words: Vec<crate::RefusedAnswer> = p
                .events
                .iter()
                .filter(|e| this(e) && !e.reply.note.trim().is_empty())
                .filter_map(|e| {
                    Some(crate::RefusedAnswer {
                        account: account.to_string(),
                        calendar: e.calendar.clone(),
                        uid: e.event.uid.clone(),
                        occurrence: e.event.recurrence_id,
                        summary: e.event.summary.clone(),
                        answer: e.respond.clone()?,
                        note: e.reply.note.clone(),
                    })
                })
                .collect();
            p.events.retain(|e| !(e.href.is_empty() && this(e)));
            // What was changed besides still goes, as any change does.
            for e in p.events.iter_mut().filter(|e| this(e)) {
                e.respond = None;
                e.proposed = None;
                e.reply = Default::default();
                e.dirty = e.changed_too;
                e.changed_too = false;
            }
            let summary = if summary.trim().is_empty() { uid.as_str() } else { summary.as_str() };
            let mut kept = !words.is_empty();
            for w in &words {
                kept &= self.keep_refused_note(account, w);
            }
            if kept {
                self.notice_with(
                    "Exchange refused your answer to {summary}: {error}. Answer it in Outlook on the web. Your message is in Sync Issues › Conflicts.",
                    &[("summary", summary), ("error", why)],
                    true,
                );
            } else {
                self.notice_with(
                    "Exchange refused your answer to {summary}: {error}. Answer it in Outlook on the web.",
                    &[("summary", summary), ("error", why)],
                    true,
                );
            }
            if let Some(n) = self.notices.last_mut() {
                n.answer = words.into_iter().next().map(Box::new);
            }
        }
    }
}
