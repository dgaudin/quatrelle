// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A guest's proposal of a new time for the user's meeting (iTIP's `COUNTER`, RFC 5546 section
//! 3.2.7) on the card of its message, and Accept proposal, as Outlook takes one: the meeting moves
//! to that time (the whole meeting, or the one occurrence the proposal names) the way the
//! calendar moves it, and its guests hear of the change as after any move, asked to answer again
//! (mailed from here; on Exchange and Microsoft 365 by the server, at the next sync); the message
//! then goes the way of an answered invitation. Undo puts the meeting back in the account it moved
//! in, its guests told once more, as after any move undone (the message comes back first, a step
//! of its own). The organizer's refusal of the user's own proposal
//! (`DECLINECOUNTER`) is shown, nothing more: Quatrelle sends none, as Outlook doesn't. On Exchange
//! and Microsoft 365 a proposal is read from its message as the server gives it (its MIME source,
//! `METHOD:COUNTER`, as MS-OXCICAL exports a meeting forward notification or a counter proposal).
//!
//! What's hostile: the message, which anyone can write. A proposal is taken only when all of this
//! holds, else its card shows it with nothing to do: it's for a meeting the user organizes from
//! the account it came to (`addresses_in`), in that account's own calendars, and for an occurrence
//! still in the series when it names one (a series' proposal that names none, and doesn't say
//! it's for all of it with its rule, is for no telling which: an Exchange guest's appointment of
//! its own sends it so); its sender is the guest it names (the `From` address);
//! that guest is on the list of the copy kept here; it's for the meeting as it is (its `SEQUENCE`
//! not older); and the sender check has nothing to say about its sender (the one an arriving
//! answer goes through, `answers`). Its times are bounded and their sums checked. Taking it tells
//! only the guests of the copy kept here, never an address the message gives besides.

use quatrelle_model::pim::Proposed;

use super::counter::time_asked;
use super::*;

/// A day, for an all-day meeting kept on whole days.
const DAY: i64 = 86_400;

/// A guest's proposal on view, as its card and Accept proposal see it.
struct Look {
    /// The guest it's from: the one it names whose address is its sender's.
    who: Option<Attendee>,
    /// The UID the user's meeting is kept under in the account it came to (an Exchange appointment
    /// of its own as `UID#start`), when it's the user's meeting there.
    kept: Option<String>,
    /// What it's for in that meeting: the series, or the occurrence it names (`None`: that
    /// occurrence isn't in the series any more).
    meeting: Option<CalEvent>,
    /// The occurrence of a series it's for.
    occurrence: Option<i64>,
    /// For a series, but naming no occurrence of it nor saying it's for all of it.
    unnamed: bool,
    /// That guest is on the list of what it's for.
    listed: bool,
    /// For the meeting as it is: its `SEQUENCE` not older.
    current: bool,
    /// The time proposed, read and bounded as the meeting would have it, or why it can't be.
    time: Result<Proposed, CmdError>,
}

impl Look {
    /// The meeting is at the time proposed already: the proposal is taken.
    fn taken(&self) -> bool {
        matches!((&self.meeting, &self.time), (Some(m), Ok(t)) if m.start == t.start && m.end == t.end)
    }
}

/// A guest's proposal as Accept proposal takes it.
struct ProposalPlan {
    account: String,
    /// The message it came in.
    key: MessageKey,
    /// The meeting's UID as kept here, and as the proposal names it.
    kept: String,
    uid: String,
    occurrence: Option<i64>,
    time: Proposed,
    /// The meeting is at that time already: nothing to move nor to tell.
    taken: bool,
}

impl Session {
    /// Take the guest's proposal of a new time in the open message (`COUNTER`): the user's meeting
    /// moves to it (the occurrence it names alone), its guests hear of it as after any move and are
    /// asked to answer again, and the message goes to Deleted Items as an answered invitation does.
    /// One taken already changes nothing more. Every refusal comes before anything changes.
    pub fn accept_proposal(&mut self) -> CmdResult {
        // What the sender check says of its sender, as it stands now.
        self.keep_senders();
        let plan = self.proposal_plan()?;
        let account = plan.account.clone();
        let told = if plan.taken {
            "none".to_string()
        } else {
            // The copy in the account the proposal came to: another of the user's may keep one.
            let was = self.event_account.replace(account.clone());
            let moved = self.move_event(&plan.kept, plan.occurrence, plan.time.start, plan.time.end, true);
            self.event_account = was;
            moved?.get("told").and_then(Value::as_str).unwrap_or("none").to_string()
        };
        // Dealt with, as an answered invitation: its window closes, and it goes to Deleted Items.
        self.close_window(&plan.key);
        let moved = self.tidy_meeting_mail(&account, &plan.uid, &[], None, &[], Some(&plan.key));
        if !plan.taken {
            let when = quatrelle_model::dates::full_time(plan.time.start, &self.clock);
            self.notice_with("Proposal accepted: the meeting is at {when} now.", &[("when", &when)], false);
        }
        log::info!("{account}: a guest's proposal of a new time taken");
        Ok(serde_json::json!({
            "uid": plan.kept,
            "account": account,
            "start": plan.time.start,
            "end": plan.time.end,
            "occurrence": plan.occurrence,
            "taken": plan.taken,
            "told": told,
            "moved": moved,
        }))
    }

    /// The guest's proposal in message `key` dealt with by the update the user's meeting `uid` (as
    /// kept in the account the message came to) was sent with, from its form (Accept proposal
    /// opens it there): as an answered invitation, its window closes and it goes to Deleted Items.
    /// A message that isn't a proposal for that meeting stays where it is. How many moved.
    pub fn proposal_dealt_with(&mut self, key: &MessageKey, uid: &str) -> usize {
        let Some((cal, _)) = self.message_invitation(key).filter(|(c, _)| c.method.as_deref() == Some("COUNTER")) else { return 0 };
        let Some(part) = answers::answered_part(&cal) else { return 0 };
        if self.kept_uid(Some(&key.account), &part.uid, named_start(part)).as_deref() != Some(uid) {
            return 0;
        }
        let named = part.uid.clone();
        self.close_window(key);
        self.tidy_meeting_mail(&key.account, &named, &[], None, &[], Some(key))
    }

    /// What [`Session::accept_proposal`] does, or why it doesn't.
    fn proposal_plan(&self) -> Result<ProposalPlan, CmdError> {
        let no_proposal = || CmdError::Disabled("this message proposes no new time".into());
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(no_proposal)?;
        let (cal, sender) = self.message_invitation(&key).filter(|(c, _)| c.method.as_deref() == Some("COUNTER")).ok_or_else(no_proposal)?;
        let part = answers::answered_part(&cal).ok_or_else(no_proposal)?;
        if let Some(refused) = self.others_refusal(&key, &part.uid) {
            return Err(refused);
        }
        let account = key.account.clone();
        let look = self.look_at(&account, part, &sender);
        let Some(kept) = look.kept.clone() else {
            return Err(CmdError::Disabled("the proposal isn't for a meeting you organize from this account".into()));
        };
        let Some(meeting) = look.meeting.clone() else {
            if look.unnamed {
                return Err(CmdError::Disabled("the proposal doesn't say which occurrence of the series it's for".into()));
            }
            return Err(CmdError::Disabled("the occurrence the proposal is for was cancelled".into()));
        };
        if look.who.is_none() {
            return Err(CmdError::Disabled("the proposal wasn't sent by the guest it's from".into()));
        }
        if !look.listed {
            return Err(CmdError::Disabled("the proposal's sender isn't among the meeting's guests".into()));
        }
        if self.reading.as_ref().and_then(|r| r.parsed.as_deref()).is_none_or(|p| self.sender_in_doubt(p)) {
            return Err(CmdError::Disabled("the proposal's sender can't be confirmed".into()));
        }
        let time = look.time?;
        let taken = meeting.start == time.start && meeting.end == time.end;
        if !taken && !look.current {
            return Err(CmdError::Disabled("the proposal is for an earlier version".into()));
        }
        // The guests are told by mail from here, but for Exchange's and Microsoft 365's accounts.
        if !taken
            && !self.server_tells_guests(&account)
            && let Some(b) = self.send_block(&account)
        {
            return Err(CmdError::Disabled(b.reason().into()));
        }
        Ok(ProposalPlan { account, key, kept, uid: part.uid.clone(), occurrence: look.occurrence, time, taken })
    }

    /// What a proposal (`part`, as its message names it, from `sender`) is for in `account`.
    fn look_at(&self, account: &str, part: &CalEvent, sender: &str) -> Look {
        let who = part.attendees.iter().find(|a| same_address(&a.email, sender)).cloned();
        let mine = self.addresses_in(account);
        let organizes = |e: &CalEvent| e.organizer.as_ref().is_some_and(|o| mine.contains(&without_mailto(&o.email).to_ascii_lowercase()));
        // The user's meeting, organized from that account, in its own calendars.
        let kept = self.kept_uid(Some(account), &part.uid, named_start(part));
        let series = kept.as_deref().and_then(|k| self.newest_meeting_in(account, k).filter(|m| m.uid == k && organizes(m)));
        let kept = kept.filter(|_| series.is_some());
        // The occurrence it names, of a series kept here (by its rule or its added days; gone from
        // it: nothing); an appointment kept on its own (`UID#start`), or a meeting that doesn't
        // recur, stands for all of it. One for a series naming no occurrence, and without the
        // series' rule or days to say it's for all of it, can't be told: nothing.
        let (meeting, occurrence, unnamed) = match (series, part.recurrence_id) {
            (Some(m), Some(at)) if ical::is_series(&m) && m.uid == part.uid => (self.occurrence_event_in(account, &m.uid, at), Some(at), false),
            (Some(m), None) if ical::is_series(&m) && m.uid == part.uid && !ical::is_series(part) => (None, None, true),
            (m, _) => (m, None, false),
        };
        let listed = meeting.as_ref().is_some_and(|m| who.as_ref().is_some_and(|w| m.attendees.iter().any(|a| same_address(&a.email, &w.email))));
        let current = meeting.as_ref().is_some_and(|m| part.sequence >= m.sequence);
        // No end of its own (none written, or none after its start): as long as the meeting.
        let end = (part.end > part.start).then_some(part.end);
        let time = time_asked(part.start, end, meeting.as_ref().unwrap_or(part)).map(|t| on_whole_days(meeting.as_ref(), t));
        Look { who, kept, meeting, occurrence, unnamed, listed, current, time }
    }

    /// The card of a guest's proposal (`COUNTER`) or of the organizer's refusal of the user's own
    /// (`DECLINECOUNTER`), from `sender` to `account`; any other `card` as it is.
    pub(super) fn with_proposal(&self, mut card: Invite, account: &str, sender: &str) -> Invite {
        match card.method.as_str() {
            "COUNTER" => {
                let look = self.look_at(account, &card.event, sender);
                let taken = look.taken();
                // The sender check as it stands: the message's opening gathered it.
                let doubt = self.reading.as_ref().and_then(|r| r.parsed.as_deref()).is_none_or(|p| self.sender_in_doubt(p));
                let mine = look.meeting.is_some();
                // A stranger's is never shown as taken, even for the time the meeting is at.
                let from_guest = look.who.is_some() && (!mine || look.listed) && !doubt;
                card.problem = if !from_guest {
                    Some(InviteProblem::NotFromGuest)
                } else if mine && !taken && !look.current {
                    Some(InviteProblem::OutOfDate)
                } else {
                    None
                };
                card.in_calendar = mine;
                card.recorded = taken && from_guest;
                let who = match &look.who {
                    Some(a) if !a.name.trim().is_empty() => a.name.trim().to_string(),
                    Some(a) => without_mailto(&a.email).to_string(),
                    None => without_mailto(sender).to_string(),
                };
                let meeting = look.meeting.as_ref().map(|m| m.summary.clone()).unwrap_or_default();
                let guests = look
                    .meeting
                    .iter()
                    .flat_map(|m| &m.attendees)
                    .map(|a| if a.name.trim().is_empty() { without_mailto(&a.email).to_string() } else { a.name.trim().to_string() })
                    .collect();
                card.proposal = look.time.ok().map(|t| Proposal {
                    who,
                    start: t.start,
                    end: t.end,
                    occurrence: look.occurrence,
                    account: account.to_string(),
                    kept: look.kept.clone(),
                    meeting,
                    guests,
                });
                card.replier = look.who;
            }
            "DECLINECOUNTER" => {
                // From the organizer of the copy kept here (else of the meeting it names).
                let kept = self.kept_uid(Some(account), &card.event.uid, named_start(&card.event));
                let parts = kept.and_then(|k| self.stored_parts_in(Some(account), &k).map(|(_, p)| p)).unwrap_or_default();
                let copy = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()).map(|e| &e.event);
                let organizer = copy.unwrap_or(&card.event).organizer.as_ref();
                if !organizer.is_some_and(|o| same_address(&o.email, sender)) {
                    card.problem = Some(InviteProblem::NotFromOrganizer);
                }
                (card.replier, card.recorded) = (None, false);
            }
            _ => {}
        }
        card
    }
}

/// The time proposed as `meeting` takes it: an all-day meeting stays on whole days (as the
/// calendar moves one), its end a day after its start at least.
fn on_whole_days(meeting: Option<&CalEvent>, t: Proposed) -> Proposed {
    if !meeting.is_some_and(|m| m.all_day) {
        return t;
    }
    let start = t.start.saturating_sub(t.start.rem_euclid(DAY));
    let end = t.end.saturating_sub(t.end.rem_euclid(DAY)).max(start.saturating_add(DAY));
    Proposed { start, end }
}
