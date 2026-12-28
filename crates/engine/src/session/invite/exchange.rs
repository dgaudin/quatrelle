// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange (on premises through EWS, Microsoft 365 through Graph) puts a meeting request in the
//! attendee's calendar itself as it delivers it, and changes or cancels it there as its organizer
//! does, as Outlook finds it (issue #364). That copy is the meeting: one made here beside it had
//! the meeting in the calendar twice. So an invitation or cancellation that comes in has the
//! calendar read again, and an answer given before the server's copy was read waits on that copy
//! as soon as a sync brings it. An answer the server said no to, while its copy read back has it,
//! was given (issue #385).

use quatrelle_model::MessageKind;
use quatrelle_model::pim::DavSync;

use super::*;

mod for_someone;

pub(crate) use for_someone::ForOthers;
pub use for_someone::{ForSomeone, Received};

/// Whether the server's copy of a meeting (`stored`) is what an invitation to it (`msg`) says:
/// its organizer's, at its times, and of its version, unless the copy says none (Exchange's has
/// neither `SEQUENCE` nor `DTSTAMP`). An appointment of its own (`lone`, EWS's `UID#start`) whose
/// organizer the server names by no address is told by the rest.
fn as_it_says(msg: &CalEvent, stored: &CalEvent, lone: bool) -> bool {
    let organizer = match (&msg.organizer, &stored.organizer) {
        (Some(a), Some(b)) => same_address(&a.email, &b.email),
        (Some(_), None) => lone,
        _ => false,
    };
    let unsaid = stored.sequence == 0 && stored.dtstamp == 0;
    organizer && (unsaid || msg.sequence == stored.sequence) && (msg.start, msg.end, msg.all_day) == (stored.start, stored.end, stored.all_day)
}

impl Session {
    /// Whether `msg`, a `REQUEST`, is the invitation to the very meeting Exchange put in the
    /// calendar as it delivered it (`parts`: its copy in `account`'s own calendars, on the
    /// server), as [`as_it_says`] has it. A calendar service sends for the organizer from an
    /// address of its own (Google Calendar's); Exchange's copy, which says no version, wasn't
    /// the invitation as it arrived, and the invitation "wasn't sent by the meeting's
    /// organizer": it couldn't be answered. It's answered as the calendar has it. Elsewhere the
    /// server puts nothing in the calendar, and the organizer is checked as before (adapted from
    /// upstream ece3e00a).
    pub(super) fn as_placed(&self, account: &str, msg: &[&CalEvent], parts: &[&StoredEvent]) -> bool {
        let on_server = |s: &StoredEvent| !s.href.is_empty() && s.calendar != quatrelle_model::pim::LOCAL;
        // An appointment of its own is the whole of what the user is invited to, one occurrence too.
        let lone = |m: &CalEvent, s: &StoredEvent| {
            let kept_by_start = s.event.uid.strip_prefix(m.uid.as_str()).is_some_and(|r| r.starts_with('#'));
            kept_by_start && s.event.recurrence_id.is_none()
        };
        let placed = |m: &CalEvent, s: &StoredEvent| {
            let lone = lone(m, s);
            on_server(s) && (lone || s.event.recurrence_id == m.recurrence_id) && as_it_says(m, &s.event, lone)
        };
        self.exchange_places_invites(account) && !msg.is_empty() && msg.iter().all(|m| parts.iter().any(|s| placed(m, s)))
    }

    /// Whether `account`'s calendar is on Exchange (on premises through EWS, or Microsoft 365
    /// through Graph), whose server puts the invitations it delivers in the calendar itself.
    pub(crate) fn exchange_places_invites(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some())
    }

    /// New mail in an Exchange account's Inbox: a meeting request or cancellation among it (as
    /// the server names them) has the calendar read again, so the meeting the server put there,
    /// changed or took out shows soon, as Outlook's calendar has it. Nothing is made here.
    pub(crate) fn meeting_mail_arrived(&mut self, account: &str, arrived: &[Summary]) {
        let meeting = |m: &Summary| matches!(m.kind, MessageKind::MeetingRequest | MessageKind::MeetingCanceled);
        if !self.exchange_places_invites(account) {
            return;
        }
        self.ask_whose_arrived(account, arrived);
        if arrived.iter().any(meeting) {
            log::info!("{account}: a meeting's mail came in: the calendar is read again");
            self.ask_pim_sync(account);
        }
    }

    /// Answers given before the server's copy of their meeting was read: each waited, shown
    /// with the answer, to be given on that copy ([`Session::answer_by_server`]). Once a sync has
    /// brought the copy and the answer wasn't given in it (refused once, or the sync had left
    /// before the answer was given), the answer waits on the copy itself and the one made here
    /// goes: until the next sync, the meeting was in the calendar twice on EWS, which keeps a
    /// single appointment as `UID#start`; on Graph, which keeps the invitation's UID, the copy
    /// read wasn't taken in, the one made here standing for it. The copy is the one in
    /// the calendar the server puts invitations in (the account's main one), the one starting as
    /// the invitation says when there are several (a series sent as separate appointments). A
    /// first refusal goes with the answer, so a second one still lets it go. Whether there's an
    /// answer to give.
    pub(super) fn wait_on_servers_copy(&mut self, account: &str, sync: &DavSync) -> bool {
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let Some(p) = self.pim.get_mut(account) else { return false };
        let main: Vec<String> = p.calendars.iter().filter(|c| c.main).map(|c| c.id.clone()).collect();
        let waiting: Vec<(String, i64, String, Option<Proposed>, quatrelle_model::pim::AnswerReply)> = p
            .events
            .iter()
            .filter(|e| e.href.is_empty() && e.event.recurrence_id.is_none())
            .filter_map(|e| e.respond.clone().map(|stat| (e.event.uid.clone(), e.event.start, stat, e.proposed, e.reply.clone())))
            .collect();
        let mut moved: Vec<(String, String)> = Vec::new();
        for (uid, start, stat, proposed, reply) in waiting {
            let servers = |x: &StoredEvent| {
                !x.href.is_empty() && x.event.recurrence_id.is_none() && main.contains(&x.calendar) && same_meeting(&x.event.uid, &uid)
            };
            let kept = p.events.iter().position(|x| servers(x) && x.event.start == start).or_else(|| p.events.iter().position(servers));
            let at = match kept {
                Some(at) => at,
                None => {
                    let read = sync.events.iter().filter(|x| servers(x)).min_by_key(|x| x.event.start != start);
                    let Some(read) = read.cloned() else { continue };
                    p.events.push(read);
                    p.events.len().saturating_sub(1)
                }
            };
            let Some(x) = p.events.get_mut(at) else { continue };
            // Answered there since (from the calendar): that answer stands.
            if x.respond.is_none() {
                // A change made here before, not sent yet: it goes once the answer is given.
                x.changed_too |= x.dirty;
                set_answer(&mut x.event, &mine, &me, &stat);
                x.event.my_answer.clone_from(&stat);
                x.respond = Some(stat);
                x.proposed = proposed;
                x.reply = reply;
                x.dirty = true;
                moved.push((uid.clone(), x.event.uid.clone()));
            }
            p.events.retain(|e| !(e.href.is_empty() && e.event.recurrence_id.is_none() && e.event.uid == uid));
        }
        for (was, now) in &moved {
            log::info!("{account}: the answer waiting for {was} now waits on the server's copy of the meeting");
            if self.refused_once.remove(&(account.to_string(), was.clone())) {
                self.refused_once.insert((account.to_string(), now.clone()));
            }
        }
        !moved.is_empty()
    }

    /// An answer to meeting `uid` the server refused (`why`) in `sync`, settled as given when its
    /// copy read back has it ([`Session::answer_read_back`]), as Outlook takes the server's word:
    /// what waited for the server's copy goes, and what was changed besides still goes, as after
    /// any answer. Whether it was.
    pub(super) fn given_all_the_same(&mut self, account: &str, uid: &str, why: &str, sync: &DavSync) -> bool {
        if !self.answer_read_back(account, uid, sync) {
            return false;
        }
        log::info!("{account}: the server refused the answer to {uid} ({why}), but its copy has it: given");
        self.refused_once.remove(&(account.to_string(), uid.to_string()));
        let p = self.pim_mut(account);
        p.events.retain(|e| !(e.href.is_empty() && answer_for(&e.event.uid, uid)));
        for e in p.events.iter_mut().filter(|e| answer_for(&e.event.uid, uid) && e.respond.is_some()) {
            e.respond = None;
            e.proposed = None;
            e.reply = Default::default();
            e.dirty = e.changed_too;
            e.changed_too = false;
        }
        true
    }

    /// Whether the server's copy of meeting `uid`, as read in the sync that refused the answer to
    /// it, has that answer all the same, in every part answered (issue #385): the server took it
    /// though the call said no (it saved the answer, then failed on what came after), or it was
    /// given meanwhile elsewhere (Outlook on the web, a phone). Then it's given: not sent again,
    /// not said refused. A copy read without it, or not read, leaves the refusal as it was. The
    /// answer is the server's word for the user's (`my_answer`), else the user's own line among
    /// the guests; copies in a colleague's calendar or a public folder don't count. An answer the
    /// server had before, to be sent all the same, isn't told apart by that: refused, it wasn't.
    pub(super) fn answer_read_back(&self, account: &str, uid: &str, sync: &DavSync) -> bool {
        let Some(p) = self.pim.get(account) else { return false };
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let answer_of = |e: &CalEvent| -> Option<String> {
            if !e.my_answer.is_empty() {
                return Some(e.my_answer.clone());
            }
            e.attendees.iter().find(|a| mine.contains(&a.email.to_ascii_lowercase()) || same_address(&a.email, &me)).map(|a| a.partstat.clone())
        };
        if p.events.iter().any(|e| answer_for(&e.event.uid, uid) && e.respond.is_some() && e.reply.again) {
            return false;
        }
        let waiting: Vec<(Option<i64>, &str)> = p
            .events
            .iter()
            .filter(|e| answer_for(&e.event.uid, uid))
            .filter_map(|e| e.respond.as_deref().map(|r| (e.event.recurrence_id, r)))
            .collect();
        !waiting.is_empty()
            && waiting.iter().all(|(at, given)| {
                sync.events.iter().any(|x| {
                    !x.href.is_empty()
                        && x.event.recurrence_id == *at
                        && answer_for(&x.event.uid, uid)
                        && owned(&p.calendars, &x.calendar)
                        && answer_of(&x.event).is_some_and(|a| a.eq_ignore_ascii_case(given))
                })
            })
    }
}
