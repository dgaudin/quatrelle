// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting invitations by mail (iTIP, RFC 5546, over iMIP, RFC 6047): answering one, taking
//! in the answers and cancellations organizers and guests send, and inviting people to the
//! user's own events. Invitations travel as `text/calendar` parts with a `METHOD`.
//!
//! Mail can come from anyone, so a change or cancellation counts only from the event's
//! organizer, an answer only from the guest it speaks for, and an invitation older than the copy
//! in the calendar (a lower `SEQUENCE`, or the same one stamped earlier) changes nothing. One that
//! names occurrences (`RECURRENCE-ID`) without the series changes those occurrences only.

use quatrelle_model::ical::{self, Attendee, CalEvent, ICalendar};
use quatrelle_model::pim::{LOCAL, Pim, StoredEvent, Tombstone, same_meeting};

use super::*;

mod exchange;
mod occurrences;
mod tidy;
mod words;

pub use words::{MONTH_NAMES, MailWords, PRINT_WORDS, PrintWords};

/// The most occurrences one message can take out of a series.
const MAX_EXDATES: usize = 1000;
/// The most occurrences (without their series) one answer to an invitation goes to.
const MAX_OCCURRENCES_ANSWERED: usize = 50;

/// An invitation (or an answer to one, or a cancellation) in the open message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// `REQUEST`, `REPLY` or `CANCEL`.
    pub method: String,
    pub event: CalEvent,
    /// The user's answer so far (`NEEDS-ACTION`, `ACCEPTED`…), from their calendar when it's there.
    pub answer: String,
    /// The event is in one of the user's calendars.
    pub in_calendar: bool,
    /// For a reply: who answered, and how.
    pub replier: Option<Attendee>,
    /// Why it can't be taken into the calendar, when it can't.
    pub problem: Option<InviteProblem>,
}

/// Why an invitation can't be taken into the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteProblem {
    /// A change or cancellation sent by someone other than the event's organizer.
    NotFromOrganizer,
    /// An answer sent by someone other than the guest it speaks for.
    NotFromGuest,
    /// Older than the copy in the calendar.
    OutOfDate,
}

impl InviteProblem {
    /// What to tell the user (the interface translates it).
    pub fn reason(self) -> &'static str {
        match self {
            Self::NotFromOrganizer => "This update wasn't sent by the meeting's organizer, so it can't change your calendar.",
            Self::NotFromGuest => "This answer wasn't sent by the guest it's from, so it can't be recorded.",
            Self::OutOfDate => "This invitation is out of date: your calendar has a newer version.",
        }
    }
}

/// The answers a guest can give.
pub fn partstat(answer: &str) -> Option<&'static str> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "accepted" | "accept" => Some("ACCEPTED"),
        "tentative" => Some("TENTATIVE"),
        "declined" | "decline" => Some("DECLINED"),
        _ => None,
    }
}

/// Two addresses are the same person's (`mailto:` and case aside).
fn same_address(one: &str, other: &str) -> bool {
    let one = without_mailto(one);
    if one.is_empty() {
        return false;
    }
    one.eq_ignore_ascii_case(without_mailto(other))
}

/// An attendee or organizer value as a plain address: trimmed, any `mailto:` (in any case) taken
/// off the front.
pub(super) fn without_mailto(value: &str) -> &str {
    const SCHEME: &str = "mailto:";
    let value = value.trim();
    let has_scheme = value.get(..SCHEME.len()).is_some_and(|start| start.eq_ignore_ascii_case(SCHEME));
    if has_scheme { value.get(SCHEME.len()..).unwrap_or_default().trim() } else { value }
}

/// Whether the answer the server gave for `answered` (a meeting's UID, as the answer waited
/// under it) is the one of the appointment `uid`: an appointment of its own (Exchange's
/// `UID#start`, one occurrence the user alone was invited to) is answered alone, the series'
/// other occurrences kept that way left as they are; an invitation's UID covers every copy of
/// the meeting.
fn answer_for(uid: &str, answered: &str) -> bool {
    if answered.contains('#') { uid == answered } else { same_meeting(uid, answered) }
}

/// The message's version is older than the stored one.
fn older(msg: &CalEvent, stored: &CalEvent) -> bool {
    msg.sequence < stored.sequence || (msg.sequence == stored.sequence && msg.dtstamp > 0 && stored.dtstamp > 0 && msg.dtstamp < stored.dtstamp)
}

impl Session {
    /// The user's addresses (lower case).
    fn my_addresses(&self) -> Vec<String> {
        self.accounts
            .iter()
            .flat_map(|a| [a.config.email.trim().to_ascii_lowercase(), a.config.username.trim().to_ascii_lowercase()])
            .filter(|e| e.contains('@'))
            .collect()
    }

    /// The calendar in a message (its `text/calendar` part or `.ics` file), if it has one.
    pub fn message_calendar(&self, key: &MessageKey) -> Option<ICalendar> {
        self.message_invitation(key).map(|(cal, _)| cal)
    }

    /// The calendar in a message, and the address it's from. The open message is looked at as it
    /// was parsed to be shown: one with no calendar part is neither read nor parsed again. Asked
    /// on the window's first frame of every message, that read and parsed each of them a second
    /// time on the window's thread (149 ms for a 33 MB message upstream).
    fn message_invitation(&self, key: &MessageKey) -> Option<(ICalendar, String)> {
        let shown = self.reading.as_ref().filter(|r| &r.key == key && !r.text_first).and_then(|r| r.parsed.as_deref());
        match shown {
            Some(p) => {
                let (index, from) = calendar_part(p)?;
                let raw = self.readable_raw(key)?;
                // Shown with its protected header fields, a message's parts can be numbered
                // otherwise than in what's read here: then read as it is.
                self.calendar_at(&raw, index, from).or_else(|| self.calendar_in(&raw))
            }
            None => self.calendar_in(&self.readable_raw(key)?),
        }
    }

    /// The calendar in a message's source (its `text/calendar` part or `.ics` file), and the
    /// address the message is from.
    fn calendar_in(&self, raw: &[u8]) -> Option<(ICalendar, String)> {
        let (index, from) = calendar_part(&mime::parse(raw)?)?;
        self.calendar_at(raw, index, from)
    }

    /// The calendar in part `index` of a message's source, from `from`.
    fn calendar_at(&self, raw: &[u8], index: usize, from: String) -> Option<(ICalendar, String)> {
        // Read in the charset the part names: its bytes are as they came.
        let text = mime::attachment_text(raw, index)?;
        let cal = ical::parse_in(&text, self.clock.local_zone());
        (!cal.events.is_empty()).then_some((cal, from))
    }

    /// The account holding an event (the series or any occurrence of it), and its parts there.
    fn stored_parts(&self, uid: &str) -> Option<(&str, Vec<&StoredEvent>)> {
        self.pim.iter().find_map(|(a, p)| {
            let parts: Vec<&StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid).collect();
            (!parts.is_empty()).then_some((a.as_str(), parts))
        })
    }

    /// Why the calendar in a message (from `sender`) can't be taken in, if it can't.
    fn invite_problem(&self, cal: &ICalendar, sender: &str) -> Option<InviteProblem> {
        let uid = cal.events.first().map(|e| e.uid.as_str())?;
        let msg: Vec<&CalEvent> = cal.events.iter().filter(|e| e.uid == uid).collect();
        match cal.method.as_deref() {
            Some("REPLY") => (!msg.iter().any(|e| e.attendees.iter().any(|a| same_address(&a.email, sender)))).then_some(InviteProblem::NotFromGuest),
            Some("REQUEST" | "CANCEL") => {
                // A new invitation can come from anyone; what's in the calendar changes only
                // from its organizer, and only for something newer.
                let (_, parts) = self.stored_parts(uid)?;
                let master = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first())?;
                if !master.event.organizer.as_ref().is_some_and(|o| same_address(&o.email, sender)) {
                    return Some(InviteProblem::NotFromOrganizer);
                }
                let stale = msg.iter().any(|m| parts.iter().any(|s| s.event.recurrence_id == m.recurrence_id && older(m, &s.event)));
                stale.then_some(InviteProblem::OutOfDate)
            }
            _ => None,
        }
    }

    /// The invitation in the open message.
    pub fn invite(&self) -> Option<Invite> {
        // Its files still coming: asked again once they're here.
        let r = self.reading.as_ref().filter(|r| !r.text_first)?;
        let (cal, sender) = self.message_invitation(&r.key)?;
        let method = cal.method.clone().unwrap_or_else(|| "PUBLISH".into());
        if !matches!(method.as_str(), "REQUEST" | "REPLY" | "CANCEL") {
            return None;
        }
        let event = cal.events.iter().find(|e| e.recurrence_id.is_none()).or_else(|| cal.events.first())?.clone();
        let mine = self.my_addresses();
        let parts = self.stored_parts(&event.uid).map(|(_, p)| p).unwrap_or_default();
        let kept =
            parts.iter().find(|e| e.event.recurrence_id == event.recurrence_id).or_else(|| parts.iter().find(|e| e.event.recurrence_id.is_none()));
        let stored = kept.map(|e| e.event.clone());
        // The answer: one given and on its way, else the user's among the guests, else the one
        // the server keeps (an invitation sent to a group the user is in names the group, not
        // them: answered, it showed no answer at all).
        let answer = kept
            .and_then(|e| e.respond.clone())
            .or_else(|| {
                stored.as_ref().unwrap_or(&event).attendees.iter().find(|a| mine.contains(&a.email.to_ascii_lowercase())).map(|a| a.partstat.clone())
            })
            .or_else(|| stored.as_ref().map(|e| e.my_answer.clone()).filter(|a| !a.is_empty()))
            .unwrap_or_else(|| "NEEDS-ACTION".into());
        let replier = (method == "REPLY")
            .then(|| event.attendees.iter().find(|a| same_address(&a.email, &sender)).or_else(|| event.attendees.first()).cloned())
            .flatten();
        let problem = self.invite_problem(&cal, &sender);
        Some(Invite { method, event, answer, in_calendar: !parts.is_empty(), replier, problem })
    }

    /// Answer the invitation in the open message: the event goes into the calendar (or out of
    /// it, when declined) and the organizer gets the answer. An invitation to some occurrences
    /// of a series changes those occurrences only.
    pub fn respond_to_invite(&mut self, answer: &str) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        // The version answered: the meeting's parts in the message.
        let cal = self.message_calendar(&key);
        let uid = cal.as_ref().and_then(|c| c.events.first()).map(|e| e.uid.clone()).unwrap_or_default();
        let answered: Vec<CalEvent> = cal.map(|c| c.events.into_iter().filter(|e| e.uid == uid).collect()).unwrap_or_default();
        let mut out = self.answer_invite(&key, answer)?;
        // Answered: its window closes (it stayed open, and nothing said the answer had gone),
        // and, as Outlook does by default, the invitation and the meeting's earlier ones in the
        // Inbox go to Deleted Items. One answered again from Deleted Items stays there. Some
        // occurrences answered take only the invitations to those.
        self.close_window(&key);
        let only = tidy::occurrences_only(&answered);
        let moved = self.tidy_meeting_mail(&key.account, &uid, &["REQUEST"], only.as_deref(), &answered, Some(&key));
        if let Some(o) = out.as_object_mut() {
            o.insert("moved".into(), moved.into());
        }
        Ok(out)
    }

    /// [`Session::respond_to_invite`]'s answer, to the invitation in message `key`.
    fn answer_invite(&mut self, key: &MessageKey, answer: &str) -> CmdResult {
        let stat = partstat(answer).ok_or_else(|| CmdError::Params(format!("`{answer}`: answer accepted, tentative or declined")))?;
        let (cal, sender) = self.message_invitation(key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        if cal.method.as_deref() != Some("REQUEST") {
            return Err(CmdError::Disabled("this message isn't an invitation".into()));
        }
        if let Some(p) = self.invite_problem(&cal, &sender) {
            return Err(CmdError::Disabled(p.reason().into()));
        }
        let account = key.account.clone();
        let me = self.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
        let uid = cal.events.first().map(|e| e.uid.clone()).unwrap_or_default();
        let mut events: Vec<CalEvent> = cal.events.into_iter().filter(|e| e.uid == uid).collect();
        // Occurrences without their series are each answered on their own (on Exchange, a
        // request to the server each): a stranger's file naming thousands isn't answered.
        if events.iter().all(|e| e.recurrence_id.is_some()) && events.len() > MAX_OCCURRENCES_ANSWERED {
            return Err(CmdError::Disabled(format!(
                "this invitation names {} occurrences of the meeting; more than {MAX_OCCURRENCES_ANSWERED} aren't answered at once",
                events.len()
            )));
        }
        for e in &mut events {
            set_answer(e, &self.my_addresses(), &me, stat);
        }
        if self.server_answers(&account) {
            // Some occurrences only: answered on their own items, not the whole series.
            if events.iter().all(|e| e.recurrence_id.is_some()) && !events.is_empty() {
                return self.answer_occurrences_by_server(&account, &uid, &events, stat);
            }
            return self.answer_by_server(&account, &uid, events.into_iter().find(|e| e.recurrence_id.is_none()), stat);
        }
        let whole = events.iter().any(|e| e.recurrence_id.is_none());
        let p = self.pim_mut(&account);
        let existing: Vec<StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid).cloned().collect();
        let calendar =
            existing.first().map(|e| e.calendar.clone()).or_else(|| p.default_calendar().map(|c| c.id.clone())).unwrap_or_else(|| LOCAL.into());
        let mut remote = false;
        if whole {
            // The series: into the calendar, replacing an earlier copy (an updated
            // invitation); out if declined.
            p.events.retain(|e| e.event.uid != uid);
            if stat == "DECLINED" {
                remote |= delete_items(p, &existing);
            } else {
                for e in &events {
                    let old = existing.iter().find(|x| x.event.recurrence_id == e.recurrence_id);
                    p.events.push(StoredEvent {
                        calendar: calendar.clone(),
                        href: old.map(|o| o.href.clone()).unwrap_or_default(),
                        etag: old.map(|o| o.etag.clone()).unwrap_or_default(),
                        event: e.clone(),
                        dirty: calendar != LOCAL,
                        notify: false,
                        respond: None,
                        changed_too: false,
                        teams_meeting_taken_off: false,
                    });
                    remote |= calendar != LOCAL;
                }
            }
        } else {
            // Some occurrences: those change, the series and the others stay.
            for e in &events {
                remote |= match e.recurrence_id {
                    Some(at) if stat == "DECLINED" => drop_occurrence(p, &uid, at),
                    _ => put_occurrence(p, &calendar, e.clone()),
                };
            }
        }
        self.after_pim_change(&account, remote);
        if let Some(first) = events.first().cloned() {
            self.send_reply(&account, &first, stat)?;
        }
        Ok(serde_json::json!({"answer": stat, "uid": uid}))
    }

    /// Whether the account's server answers invitations itself (Exchange, on premises or
    /// Microsoft 365: the meeting it placed in the calendar is updated and the organizer told, as
    /// Outlook has it), rather than the answer going by mail and the meeting into the calendar
    /// from here.
    fn server_answers(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| {
            // Microsoft 365 (Graph) too, once its calendar has been read: where it never was (the
            // sign-in without calendars), the answer goes by mail as before.
            a.config.ews.is_some() || (a.config.graph.is_some() && self.pim.get(account).is_some_and(|p| p.calendars.iter().any(|c| !c.read_only)))
        })
    }

    /// Answer an invitation through the server: on the meeting it placed in the calendar, found
    /// by the invitation's UID (Exchange keeps a single one as `UID#start`); one not in the
    /// calendar here yet waits, shown with the answer, for the calendar to be read, and is
    /// answered there (it waits on the server's copy once a sync brings it:
    /// [`Session::wait_on_servers_copy`]). Never a second copy of the meeting: answering one
    /// from the invitation made one, with the user as its organizer, beside the server's.
    /// Nothing is mailed from here: the server tells the organizer.
    fn answer_by_server(&mut self, account: &str, uid: &str, invitation: Option<CalEvent>, stat: &str) -> CmdResult {
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let p = self.pim_mut(account);
        let mut found = false;
        for e in p.events.iter_mut().filter(|e| same_meeting(&e.event.uid, uid) && !e.href.is_empty() && e.event.recurrence_id.is_none()) {
            // A change made here before, not sent yet: it goes once the answer is given.
            e.changed_too |= e.dirty && e.respond.is_none();
            set_answer(&mut e.event, &mine, &me, stat);
            e.event.my_answer = stat.to_string();
            e.respond = Some(stat.to_string());
            e.dirty = true;
            found = true;
        }
        // An earlier answer still waiting, and copies of the invitation made before (never sent).
        p.events.retain(|e| !(e.href.is_empty() && same_meeting(&e.event.uid, uid)));
        if !found && let Some(event) = invitation {
            let calendar = p.default_calendar().map(|c| c.id.clone()).unwrap_or_else(|| LOCAL.into());
            p.events.push(StoredEvent { calendar, event, dirty: true, respond: Some(stat.to_string()), ..Default::default() });
        }
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"answer": stat, "uid": uid, "byServer": true}))
    }

    /// After a sync: the invitations the server answered take their answer (a declined one leaves
    /// the calendar, as the server took it out), and what waited for it goes. (Those whose answer
    /// the server refused again went before: [`Session::drop_refused_answers`].) Then copies of
    /// invitations made here before the server answered them (accepted from the invitation,
    /// never sent: they showed beside the server's meeting, twice) become the user's answer on
    /// the server's meeting. Whether there's something new to send (a change made around an
    /// answer given, or an answer to give).
    pub(super) fn settle_answers(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) -> bool {
        if !self.server_answers(account) {
            return false;
        }
        let (mine, me) = (self.my_addresses(), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let p = self.pim_mut(account);
        // A change made here around the answer (Show As, Private…): the server gave the answer
        // alone, so the change goes now, as any change does.
        let mut changed_too = false;
        for (uid, stat) in &sync.responded {
            p.events.retain(|e| !(answer_for(&e.event.uid, uid) && (e.href.is_empty() || stat == "DECLINED")));
            for e in p.events.iter_mut().filter(|e| answer_for(&e.event.uid, uid)) {
                set_answer(&mut e.event, &mine, &me, stat);
                e.event.my_answer = stat.clone();
                e.respond = None;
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
            .filter(|(uid, _)| p.events.iter().any(|x| !x.href.is_empty() && x.event.recurrence_id.is_none() && same_meeting(&x.event.uid, uid)))
            .collect();
        for (uid, stat) in &copies {
            log::info!("{account}: an invitation's copy made here ({uid}) becomes the answer on the server's meeting");
            p.events.retain(|e| !(e.href.is_empty() && same_meeting(&e.event.uid, uid)));
            for e in p.events.iter_mut().filter(|e| !e.href.is_empty() && e.event.recurrence_id.is_none() && same_meeting(&e.event.uid, uid)) {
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
    /// once, with the server's words, so the user can answer it in Outlook on the web. Refused
    /// the first time, the answer stays as it is, nothing said, and is sent again at the next
    /// sync: a busy server refuses for a while (too many connections, an internal error) as it
    /// refuses for good. That first refusal is forgotten once the server takes the answer, or
    /// nothing waits to be answered there any more; it's held in memory only. Done when a sync's
    /// result comes, before the server's copies are weighed, so the meeting comes back as the
    /// server keeps it.
    pub(super) fn drop_refused_answers(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) {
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
            let summary = p.events.iter().find(|e| same_meeting(&e.event.uid, uid)).map(|e| e.event.summary.clone()).unwrap_or_default();
            p.events.retain(|e| !(e.href.is_empty() && same_meeting(&e.event.uid, uid)));
            // What was changed besides still goes, as any change does.
            for e in p.events.iter_mut().filter(|e| same_meeting(&e.event.uid, uid)) {
                e.respond = None;
                e.dirty = e.changed_too;
                e.changed_too = false;
            }
            let summary = if summary.trim().is_empty() { uid.as_str() } else { summary.as_str() };
            self.notice_with(
                "Exchange refused your answer to {summary}: {error}. Answer it in Outlook on the web.",
                &[("summary", summary), ("error", why)],
                true,
            );
        }
    }

    /// Answer an invitation already in the calendar (from the event form). Someone else's meeting
    /// answered, its invitations in the Inbox go to Deleted Items, as when answered in the
    /// message; the user's own meetings are left alone.
    pub fn respond_to_event(&mut self, uid: &str, answer: &str) -> CmdResult {
        let stat = partstat(answer).ok_or_else(|| CmdError::Params(format!("`{answer}`: answer accepted, tentative or declined")))?;
        let (account, organizer) = self
            .find_event(uid)
            .map(|(a, e)| (a.to_string(), e.event.organizer.as_ref().map(|o| without_mailto(&o.email).to_ascii_lowercase())))
            .ok_or_else(|| CmdError::Params(format!("no event `{uid}`")))?;
        let mut out =
            if self.server_answers(&account) { self.answer_by_server(&account, uid, None, stat)? } else { self.answer_event(&account, uid, stat)? };
        // No organizer known (an Exchange colleague's meeting names them by an internal
        // address) counts as someone else's.
        let theirs = organizer.is_none_or(|o| !self.my_addresses().contains(&o));
        let moved = if theirs {
            let upto = self.answered_copy(&account, uid);
            self.tidy_meeting_mail(&account, uid, &["REQUEST"], None, &upto, None)
        } else {
            0
        };
        if let Some(o) = out.as_object_mut() {
            o.insert("moved".into(), moved.into());
        }
        Ok(out)
    }

    /// [`Session::respond_to_event`]'s answer, by mail: in the calendar, and to the organizer.
    fn answer_event(&mut self, account: &str, uid: &str, stat: &str) -> CmdResult {
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let mine = self.my_addresses();
        let mut master = None;
        let p = self.pim_mut(account);
        let mut remote = false;
        for e in p.events.iter_mut().filter(|e| e.event.uid == uid) {
            set_answer(&mut e.event, &mine, &me, stat);
            remote |= e.calendar != LOCAL;
            e.dirty |= e.calendar != LOCAL;
            if e.event.recurrence_id.is_none() {
                master = Some(e.event.clone());
            }
        }
        self.after_pim_change(account, remote);
        if let Some(m) = master {
            self.send_reply(account, &m, stat)?;
        }
        Ok(serde_json::json!({"answer": stat, "uid": uid}))
    }

    /// Take in an answer from a guest, or a cancellation from the organizer, in the open message.
    pub fn apply_invite(&mut self) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        let (cal, sender) = self.message_invitation(&key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let inv = self.invite().ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let uid = inv.event.uid.clone();
        let Some(account) = self.stored_parts(&uid).map(|(a, _)| a.to_string()) else {
            return match inv.method.as_str() {
                "CANCEL" => Ok(serde_json::json!({"removed": false})),
                "REPLY" => Err(CmdError::Disabled("the event isn't in your calendar".into())),
                _ => Err(CmdError::Disabled("answer the invitation instead".into())),
            };
        };
        if let Some(p) = self.invite_problem(&cal, &sender) {
            return Err(CmdError::Disabled(p.reason().into()));
        }
        match inv.method.as_str() {
            "CANCEL" => {
                // Cancelled by the organizer: no answer is sent. The whole series, or the
                // occurrences it names.
                let cancelled_parts: Vec<CalEvent> = cal.events.iter().filter(|e| e.uid == uid).cloned().collect();
                let cancelled: Vec<Option<i64>> = cancelled_parts.iter().map(|e| e.recurrence_id).collect();
                let p = self.pim_mut(&account);
                let mut remote = false;
                if cancelled.iter().any(Option::is_none) {
                    let gone: Vec<StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid).cloned().collect();
                    remote |= delete_items(p, &gone);
                    p.events.retain(|e| e.event.uid != uid);
                } else {
                    for at in cancelled.into_iter().flatten() {
                        remote |= drop_occurrence(p, &uid, at);
                    }
                }
                self.after_pim_change(&account, remote);
                // Out of the calendar: the cancellation, and the meeting's invitations in the
                // Inbox (one sent again since, newer, stays), go to Deleted Items.
                let only = tidy::occurrences_only(&cancelled_parts);
                let moved = self.tidy_meeting_mail(&key.account, &uid, &["REQUEST", "CANCEL"], only.as_deref(), &cancelled_parts, Some(&key));
                Ok(serde_json::json!({"removed": true, "moved": moved}))
            }
            "REPLY" => {
                let who = inv.replier.ok_or_else(|| CmdError::Disabled("the answer names no one".into()))?;
                let p = self.pim_mut(&account);
                let mut remote = false;
                for e in p.events.iter_mut().filter(|e| e.event.uid == uid && e.event.recurrence_id == inv.event.recurrence_id) {
                    match e.event.attendees.iter_mut().find(|a| a.email.eq_ignore_ascii_case(&who.email)) {
                        Some(a) => a.partstat = who.partstat.clone(),
                        None => e.event.attendees.push(Attendee { rsvp: false, ..who.clone() }),
                    }
                    remote |= e.calendar != LOCAL;
                    e.dirty |= e.calendar != LOCAL;
                }
                self.after_pim_change(&account, remote);
                Ok(serde_json::json!({"recorded": who.partstat}))
            }
            _ => Err(CmdError::Disabled("answer the invitation instead".into())),
        }
    }

    /// Send the organizer the user's answer.
    fn send_reply(&mut self, account: &str, event: &CalEvent, stat: &str) -> Result<(), CmdError> {
        let Some(organizer) = event.organizer.clone().filter(|o| addr::is_valid_email(&o.email)) else { return Ok(()) };
        let me = self.account(account).map(|a| (a.config.name.clone(), a.config.email.clone())).unwrap_or_default();
        if organizer.email.eq_ignore_ascii_case(&me.1) {
            return Ok(());
        }
        let mine = self.my_addresses();
        let mut reply = event.clone();
        reply.attendees.retain(|a| mine.contains(&a.email.to_ascii_lowercase()));
        if reply.attendees.is_empty() {
            reply.attendees.push(Attendee {
                email: me.1.clone(),
                name: me.0.clone(),
                partstat: stat.into(),
                rsvp: false,
                cutype: String::new(),
                role: String::new(),
            });
        }
        reply.description.clear();
        // No alarm in a REPLY (RFC 5546). Cutting an alarm at its first line left an
        // `END:VALARM` never begun; this takes it whole.
        ical::set_reminder(&mut reply, None);
        // In the window's language (issue #235).
        let w = &self.mail_words;
        let (head, said) = match stat {
            "ACCEPTED" => (&w.accepted, &w.accepted_body),
            "TENTATIVE" => (&w.tentative, &w.tentative_body),
            _ => (&w.declined, &w.declined_body),
        };
        let who = if me.0.is_empty() { me.1.clone() } else { me.0.clone() };
        let summary = event.summary.as_str();
        let body = MailWords::fill(said, &[("who", &who), ("summary", summary)]);
        let to = vec![EmailAddress::new(organizer.name.clone(), organizer.email.clone())];
        let subject = MailWords::fill(head, &[("summary", summary)]);
        self.send_itip(account, to, "REPLY", &[reply], &subject, &body)
    }

    /// Invite the guests of one of the user's events (`REQUEST`), tell them of a change
    /// (`UPDATE`, sent as a `REQUEST` that says it's an update), or that it's off (`CANCEL`, with
    /// the user's own words when they gave some: the event's notes then). In the window's
    /// language (issue #235).
    pub fn send_invitations(&mut self, event: &CalEvent, account: &str, method: &str) -> Result<usize, CmdError> {
        let me = self.account(account).map(|a| a.config.email.to_ascii_lowercase()).unwrap_or_default();
        // A room or equipment the account's CalDAV server listed is booked by that server as the
        // meeting is stored (RFC 6638): it isn't mailed as well.
        let booked = |a: &quatrelle_model::ical::Attendee| {
            a.is_resource()
                && self.people.rooms_from_server.contains(account)
                && self.dav_lists_rooms(account)
                && self.room_name(account, &a.email).is_some()
        };
        let to: Vec<EmailAddress> = event
            .attendees
            .iter()
            .filter(|a| !a.email.eq_ignore_ascii_case(&me) && addr::is_valid_email(&a.email) && !booked(a))
            .map(|a| EmailAddress::new(a.name.clone(), a.email.clone()))
            .collect();
        if to.is_empty() {
            return Ok(0);
        }
        let mut e = event.clone();
        let update = method == "UPDATE";
        let method = if update { "REQUEST" } else { method };
        let w = &self.mail_words;
        let summary = event.summary.as_str();
        let (subject, body) = if method == "CANCEL" {
            e.status = "CANCELLED".into();
            let when = w.time(event.start, &self.clock);
            let (subject, mut body) = if event.recurrence_id.is_some() {
                // One occurrence of a series: which one, or it read as the whole series called off.
                let v = [("summary", summary), ("when", when.as_str())];
                (MailWords::fill(&w.cancelled_on, &v), MailWords::fill(&w.cancelled_on_body, &v))
            } else {
                (MailWords::fill(&w.cancelled, &[("summary", summary)]), MailWords::fill(&w.cancelled_body, &[("summary", summary)]))
            };
            // What the user wrote when asked to send it.
            if !event.description.trim().is_empty() {
                body.push_str("\n\n");
                body.push_str(&event.description);
            }
            (subject, body)
        } else {
            let when = w.time(event.start, &self.clock);
            let head = if update { &w.updated } else { &w.invitation };
            let lines = w.when_where(&when, &event.location);
            (MailWords::fill(head, &[("summary", summary)]), format!("{summary}\n{lines}\n\n{}", event.description))
        };
        let n = to.len();
        self.send_itip(account, to, method, &[e], &subject, &body)?;
        Ok(n)
    }

    /// Send a message carrying a calendar (`text/calendar; method=…`, RFC 6047).
    fn send_itip(
        &mut self,
        account: &str,
        to: Vec<EmailAddress>,
        method: &str,
        events: &[CalEvent],
        subject: &str,
        body: &str,
    ) -> Result<(), CmdError> {
        // From an account that can't send, the answer stays unsent, and the user is told (it was
        // filed in a data file's Sent Items as if it had gone).
        if let Some(b) = self.send_block(account) {
            log::info!("{subject}: {}", b.reason());
            self.notice_with("{subject}: not sent, this account can't send mail", &[("subject", subject)], true);
            return Ok(());
        }
        let acc = self.account(account).ok_or_else(|| CmdError::Failed("the account is gone".into()))?;
        let from = EmailAddress::new(acc.config.name.clone(), acc.config.email.clone());
        let local = acc.is_local();
        let sent_folder = acc.folder(FolderRole::Sent).map(|f| f.path.clone());
        let ics = ical::write(events, Some(method), self.clock.now);
        let d = mime::Draft {
            to,
            subject: subject.to_string(),
            body: body.to_string(),
            attachments: vec![mime::OutAttachment {
                name: "invite.ics".into(),
                mime: format!("text/calendar; method={method}"),
                data: ics.into_bytes(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let now = self.clock.now;
        let mid = mime::new_message_id(&from.email, now, self.random());
        let raw = mime::build(&d, &from, now, &mid).map_err(CmdError::Failed)?;
        if local {
            if let Some(folder) = &sent_folder {
                self.file_locally(account, folder, &raw, true)?;
            }
            return Ok(());
        }
        let id = self.fresh_id();
        self.jobs.push(Job::Send { account: account.to_string(), id, raw, from: from.email.clone(), recipients: d.recipients(), sent_folder });
        Ok(())
    }
}

/// Set the user's answer on an event (adding them as a guest when the invitation came through a
/// list or an alias).
pub(super) fn set_answer(e: &mut CalEvent, mine: &[String], me: &str, stat: &str) {
    let mut found = false;
    for a in e.attendees.iter_mut().filter(|a| mine.contains(&a.email.to_ascii_lowercase())) {
        a.partstat = stat.to_string();
        a.rsvp = false;
        found = true;
    }
    if !found && !me.is_empty() {
        e.attendees.push(Attendee {
            email: me.to_string(),
            name: String::new(),
            partstat: stat.to_string(),
            rsvp: false,
            cutype: String::new(),
            role: String::new(),
        });
    }
    ical::show_as_answered(e, stat);
}

/// Delete these parts of an event on the server: each item once. True when the server has
/// something to learn.
fn delete_items(p: &mut Pim, gone: &[StoredEvent]) -> bool {
    let mut remote = false;
    for g in gone {
        if g.href.is_empty() {
            // Not on the server as far as this computer knows, but a sync may be making it
            // there now: held until a result says where (see `Pim::held`).
            pim::hold_unsent(p, g, false);
            continue;
        }
        if !p.deleted.iter().any(|t| t.href == g.href) {
            p.deleted.push(Tombstone { href: g.href.clone(), etag: g.etag.clone(), calendar: g.calendar.clone(), notify: false });
        }
        remote = true;
    }
    remote
}

/// Take one occurrence out of a series (declined, or cancelled by the organizer): an exception
/// on the series, and a changed copy of it goes. On the server only that copy's own item is
/// deleted; one it shares with the rest of the series (CalDAV keeps a series in one item) is
/// written again without it. True when the server has something to learn.
fn drop_occurrence(p: &mut Pim, uid: &str, at: i64) -> bool {
    let gone: Vec<StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid && e.event.recurrence_id == Some(at)).cloned().collect();
    p.events.retain(|e| !(e.event.uid == uid && e.event.recurrence_id == Some(at)));
    let mut remote = false;
    for g in &gone {
        if g.href.is_empty() {
            pim::hold_unsent(p, g, false);
            continue;
        }
        match p.events.iter_mut().find(|e| e.event.uid == uid && e.href == g.href) {
            Some(rest) => rest.dirty = true,
            None => {
                delete_items(p, std::slice::from_ref(g));
            }
        }
        remote = true;
    }
    if let Some(m) = p.events.iter_mut().find(|e| e.event.uid == uid && e.event.recurrence_id.is_none()) {
        if !m.event.exdates.contains(&at) && m.event.exdates.len() < MAX_EXDATES {
            m.event.exdates.push(at);
        }
        let r = m.calendar != LOCAL;
        m.dirty |= r;
        remote |= r;
    }
    remote
}

/// Put one changed occurrence of a series in the calendar, replacing an earlier copy of it (and
/// bringing it back if it had been taken out). True when the server has something to learn.
fn put_occurrence(p: &mut Pim, calendar: &str, e: CalEvent) -> bool {
    let at = e.recurrence_id;
    let old = p.events.iter().find(|x| x.event.uid == e.uid && x.event.recurrence_id == at).cloned();
    p.events.retain(|x| !(x.event.uid == e.uid && x.event.recurrence_id == at));
    if let Some(at) = at
        && let Some(m) = p.events.iter_mut().find(|x| x.event.uid == e.uid && x.event.recurrence_id.is_none())
        && m.event.exdates.contains(&at)
    {
        m.event.exdates.retain(|x| *x != at);
        m.dirty |= m.calendar != LOCAL;
    }
    let calendar = old.as_ref().map_or_else(|| calendar.to_string(), |o| o.calendar.clone());
    let remote = calendar != LOCAL;
    p.events.push(StoredEvent {
        href: old.as_ref().map(|o| o.href.clone()).unwrap_or_default(),
        etag: old.map(|o| o.etag).unwrap_or_default(),
        calendar,
        event: e,
        dirty: remote,
        notify: false,
        respond: None,
        changed_too: false,
        teams_meeting_taken_off: false,
    });
    remote
}

/// A message's calendar part (its `text/calendar` part or `.ics` file), and who it's from.
fn calendar_part(p: &mime::Parsed) -> Option<(usize, String)> {
    p.attachments
        .iter()
        .find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar") || a.name.to_ascii_lowercase().ends_with(".ics"))
        .map(|a| (a.index, p.from.email.clone()))
}
