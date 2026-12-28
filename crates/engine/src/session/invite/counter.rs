// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Proposing a new time for a meeting the user is invited to (issue #238, iTIP's `COUNTER`,
//! RFC 5546 section 3.2.7), as Outlook's Propose New Time: the user answers Tentative or Decline,
//! and the organizer gets the time they'd rather have, which they take or not; the meeting
//! doesn't move until they do. All of it, or the one occurrence the invitation (or the calendar)
//! holds alone.
//!
//! How it goes depends on the account:
//! - IMAP, CalDAV, a calendar kept here: the answer is set here, and no answer is mailed
//!   (`REPLY`); the proposal is (`COUNTER`): the time proposed, the user alone among its guests
//!   with their answer, the meeting's organizer and version (`SEQUENCE`).
//! - Exchange (EWS) and grommunio: the server keeps the answer without telling the organizer
//!   (`MessageDisposition="SaveOnly"`), and the same proposal is mailed from here.
//! - Microsoft 365 (Graph): the server takes the answer and the time together
//!   (`proposedNewTime`), and tells the organizer; nothing is mailed from here. Where the
//!   organizer takes no proposals, nothing is sent: the answer is refused, said once, and let go
//!   when it is refused again.
//!
//! On a CalDAV server that schedules (RFC 6638), a meeting the server put in the calendar itself
//! (a colleague's there) has its answer taken to the organizer by the server, and the proposal
//! mailed besides: the organizer gets both. No server carries a proposal, and a guest's copy may
//! not keep its answer from the server (RFC 6638 §3.2.2.1), so the one message isn't to be had.
//!
//! Hostile: the meeting comes from a server or from a message received (its times, its length,
//! its `SEQUENCE`, its organizer), the time proposed from a form or a `--cmd`. Times are bounded
//! and their sums checked; the proposal goes only to the organizer of the copy kept here (the
//! open invitation's when there's none yet), never to another address a message names; an
//! organizer who takes no proposals (`X-MICROSOFT-DISALLOW-COUNTER`) is sent none. Every refusal
//! comes before anything is answered or sent.

use quatrelle_model::pim::Proposed;

use super::forward::invitation_uid;
use super::*;
use crate::session::pim::MAX_SECONDS;

/// The longest UID looked for.
const MAX_UID: usize = 1000;
/// A day, for an all-day meeting moved by whole days.
const DAY: i64 = 86_400;

/// Whether the organizer takes proposals for a new time for `e` (Outlook's "Allow new time
/// proposals"; `X-MICROSOFT-DISALLOW-COUNTER:TRUE` when it's off, Exchange's
/// `AllowNewTimeProposal` false).
pub fn proposals_allowed(e: &CalEvent) -> bool {
    !e.no_new_times
}

/// What a refusal quotes of something given: its first hundred characters.
fn short(s: &str) -> String {
    s.chars().take(100).collect()
}

/// A proposal as it goes: by which account, for which meeting, with which answer, and how.
struct CounterPlan {
    account: String,
    /// The meeting's UID as kept here, and as its invitation names it.
    kept: String,
    uid: String,
    stat: &'static str,
    proposed: Proposed,
    /// The open invitation answered (its message), else the calendar's copy.
    message: Option<MessageKey>,
    /// The occurrence the proposal is for, alone (its `RECURRENCE-ID`).
    occurrence: Option<i64>,
    /// The occurrence kept alone in the calendar (no series there), answered on its own.
    lone: Option<CalEvent>,
    /// The server takes the answer (Exchange, Microsoft 365).
    by_server: bool,
    /// The proposal mailed from here (all but Microsoft 365): to whom, its part, its subject and
    /// its text.
    mail: Option<(EmailAddress, CalEvent, String, String)>,
}

impl Session {
    /// Propose a new time (`start` to `end`, Unix seconds) for the meeting `uid` (else the open
    /// invitation's), answering it `answer` (`tentative`, the default, or `declined`): the
    /// organizer is sent the proposal rather than the answer.
    pub fn propose_time(&mut self, start: i64, end: Option<i64>, uid: Option<&str>, answer: Option<&str>) -> CmdResult {
        let plan = self.counter_plan(start, end, uid, answer)?;
        let (account, stat, proposed) = (plan.account.clone(), plan.stat, plan.proposed);
        let how = Telling::proposing(proposed);
        // The answer first, kept here or on the server, without the organizer told of it.
        match (&plan.message, &plan.lone) {
            (Some(key), _) => {
                let cal = self.message_calendar(key);
                let answered: Vec<CalEvent> = cal.map(|c| c.events.into_iter().filter(|e| e.uid == plan.uid).collect()).unwrap_or_default();
                self.answer_invite(key, stat, &how)?;
                // Answered: as after any answer, its window closes and the invitation goes to
                // Deleted Items.
                self.close_window(key);
                let only = tidy::occurrences_only(&answered);
                self.tidy_meeting_mail(&account, &plan.uid, &["REQUEST"], only.as_deref(), &answered, Some(key));
            }
            (None, lone) => {
                // As it was: one declined leaves the calendar.
                let was = self.answered_copy(&account, &plan.kept);
                match lone {
                    Some(one) if plan.by_server => self.answer_occurrences_by_server(&account, &plan.kept, std::slice::from_ref(one), stat, &how)?,
                    _ if plan.by_server => self.answer_by_server(&account, &plan.kept, None, stat, &how)?,
                    _ => self.answer_event(&account, &plan.kept, stat, &how)?,
                };
                // Its invitations in the Inbox go to Deleted Items, as after any answer.
                let only: Option<Vec<i64>> = lone.as_ref().and_then(|e| e.recurrence_id).map(|at| vec![at]);
                let upto = lone.clone().map_or(was, |one| vec![one]);
                self.tidy_meeting_mail(&account, &plan.kept, &["REQUEST"], only.as_deref(), &upto, None);
            }
        }
        let mailed = plan.mail.is_some();
        if let Some((to, counter, subject, body)) = plan.mail {
            self.send_itip(&account, vec![to], "COUNTER", &[counter], &subject, &body)?;
        }
        log::info!("{account}: a new time proposed for a meeting");
        Ok(serde_json::json!({
            "uid": plan.uid,
            "account": account,
            "answer": stat,
            "proposed": {"start": proposed.start, "end": proposed.end},
            "occurrence": plan.occurrence,
            "byServer": plan.by_server,
            "mailed": mailed,
        }))
    }

    /// What [`Session::propose_time`] does, or why it doesn't: every refusal, before anything is
    /// answered, sent or asked of a server.
    fn counter_plan(&self, start: i64, end: Option<i64>, uid: Option<&str>, answer: Option<&str>) -> Result<CounterPlan, CmdError> {
        let stat = match answer.map(partstat) {
            None => "TENTATIVE",
            Some(Some(s @ ("TENTATIVE" | "DECLINED"))) => s,
            Some(_) => {
                let a = short(answer.unwrap_or_default());
                return Err(CmdError::Params(format!("`{a}`: a new time goes with a tentative answer or a decline")));
            }
        };
        // The meeting: the one named, else the open invitation's.
        let open = self.invite().filter(|i| i.method == "REQUEST");
        if let (None, Some(i), Some(r)) = (uid, &open, &self.reading)
            && let Some(refused) = self.others_refusal(&r.key, &i.event.uid)
        {
            return Err(refused);
        }
        let open = open.filter(|i| i.received.own());
        let named = uid.is_some();
        let uid = match uid {
            Some(u) => u.trim().to_string(),
            None => open.as_ref().map(|i| i.event.uid.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?,
        };
        if uid.is_empty() || uid.len() > MAX_UID {
            return Err(CmdError::Params("say which meeting to propose a new time for".into()));
        }
        let reading = self.reading.as_ref().map(|r| r.key.clone());
        let open = open.filter(|i| same_meeting(&i.event.uid, &uid));
        let account = self
            .event_account(&uid)
            .or_else(|| open.as_ref().and(reading.as_ref()).map(|k| k.account.clone()))
            .or_else(|| self.occurrence_account(&uid, reading.as_ref().map(|k| k.account.as_str())))
            .ok_or_else(|| CmdError::Params(format!("no meeting `{}`", short(&uid))))?;
        // Named in a colleague's calendar: theirs to answer.
        if let Some(refused) =
            self.event_calendar.as_ref().and_then(|_| self.find_event(&uid)).and_then(|(a, e)| self.not_ones_own_refusal(a, &e.calendar))
        {
            return Err(refused);
        }
        // The copy in that account's calendar: its series, else the one occurrence it holds.
        let parts: Vec<&StoredEvent> = self
            .pim
            .get(&account)
            .map(|p| p.events.iter().filter(|e| same_meeting(&e.event.uid, &uid) && owned(&p.calendars, &e.calendar)).collect())
            .unwrap_or_default();
        let lone = match parts.iter().filter(|e| e.event.recurrence_id.is_some()).collect::<Vec<_>>().as_slice() {
            [one] if !parts.iter().any(|e| e.event.recurrence_id.is_none()) => Some(one.event.clone()),
            _ => None,
        };
        let stored = self.newest_meeting_in(&account, &uid).or_else(|| lone.clone());
        // The open invitation, when it came to that account and can be taken: answered from its
        // message, as Accept there is, when no meeting was named, when the calendar has no copy,
        // or when it's newer than that copy (an update not answered yet).
        let open = open.filter(|i| i.problem.is_none() && reading.as_ref().is_some_and(|k| k.account == account));
        let from_open = open.as_ref().is_some_and(|i| !named || stored.as_ref().is_none_or(|s| i.event.sequence > s.sequence));
        let meeting = match (&open, &stored) {
            (Some(i), _) if from_open => i.event.clone(),
            (_, Some(s)) => s.clone(),
            _ => return Err(CmdError::Params(format!("no meeting `{}` in this account", short(&uid)))),
        };
        // The organizer is the copy's kept here: never an address a message gives besides.
        let organizer = stored.as_ref().map_or_else(|| meeting.organizer.clone(), |s| s.organizer.clone());
        let mine = self.addresses_in(&account);
        let Some(organizer) = organizer.filter(|o| !mine.iter().any(|m| same_address(m, &o.email))) else {
            return Err(CmdError::Disabled("one's own meeting is moved in its form, not proposed a new time".into()));
        };
        let to = without_mailto(&organizer.email).to_string();
        if !addr::is_valid_email(&to) {
            return Err(CmdError::Disabled("the meeting's organizer has no address to send a new time to".into()));
        }
        if !proposals_allowed(&meeting) || stored.as_ref().is_some_and(|s| !proposals_allowed(s)) {
            return Err(CmdError::Disabled("the organizer doesn't take proposals for a new time".into()));
        }
        let proposed = proposed_time(start, end, &meeting)?;
        let config = self.account(&account).map(|a| a.config.clone()).unwrap_or_default();
        let by_server = self.server_answers(&account);
        // Microsoft 365 takes the proposal with the answer; every other account mails it.
        let graph = by_server && config.ews.is_none() && config.graph.is_some();
        if !graph && let Some(b) = self.send_block(&account) {
            return Err(CmdError::Disabled(b.reason().into()));
        }
        let kept = stored.as_ref().map_or_else(|| meeting.uid.clone(), |s| s.uid.clone());
        let base = invitation_uid(&kept, config.ews.is_some()).to_string();
        // An Exchange appointment kept on its own (`UID#start`) may be one occurrence of the
        // organizer's series: the proposal names it (its `RECURRENCE-ID`), as the invitation open
        // does, else by the start it's kept under when the account keeps others of the meeting so
        // (a series that reached Exchange as so many appointments). One alone can't be told from
        // a meeting that doesn't recur: it goes as it is, and an organizer's series refuses it
        // rather than move (`proposals.rs`).
        let occurrence = meeting.recurrence_id.or_else(|| {
            let start = kept.rsplit_once('#').and_then(|(_, t)| t.parse::<i64>().ok()).filter(|_| kept != base)?;
            let siblings = self.pim.get(&account).is_some_and(|p| {
                p.events.iter().any(|e| e.event.uid != kept && invitation_uid(&e.event.uid, true) == base && owned(&p.calendars, &e.calendar))
            });
            open.as_ref().and_then(|i| i.event.recurrence_id).or(siblings.then_some(start))
        });
        let mail = (!graph).then(|| {
            let who = if config.name.trim().is_empty() { config.email.trim().to_string() } else { config.name.trim().to_string() };
            let me = meeting
                .attendees
                .iter()
                .find(|a| mine.iter().any(|m| same_address(m, &a.email)))
                .map(|a| (without_mailto(&a.email).to_string(), a.name.clone()))
                .unwrap_or_else(|| (config.email.trim().to_string(), config.name.trim().to_string()));
            let mut counter = meeting.clone();
            counter.uid = base.clone();
            counter.recurrence_id = occurrence;
            counter.all_day = meeting.all_day && by_whole_days(&meeting, proposed);
            (counter.start, counter.end) = (proposed.start, proposed.end);
            counter.organizer = Some(organizer.clone());
            counter.attendees = vec![Attendee { email: me.0, name: me.1, partstat: stat.into(), rsvp: false, ..Default::default() }];
            counter.description.clear();
            // No alarm in a message to the organizer: the user's reminders are their own.
            ical::set_reminder(&mut counter, None);
            // In the window's language (issue #235).
            let w = &self.mail_words;
            let when = w.time(proposed.start, &self.clock);
            let summary = meeting.summary.as_str();
            let subject = MailWords::fill(&w.proposed, &[("summary", summary)]);
            let body = MailWords::fill(&w.proposed_body, &[("who", &who), ("summary", summary), ("when", &when)]);
            (EmailAddress::new(organizer.name.clone(), to.clone()), counter, subject, body)
        });
        let message = if from_open { reading } else { None };
        let lone = lone.filter(|_| message.is_none());
        Ok(CounterPlan { account, kept, uid: base, stat, proposed, message, occurrence, lone, by_server, mail })
    }

    /// The account whose own calendar holds an occurrence of the meeting `uid` without its series
    /// (invited to it alone), `first` looked at first.
    fn occurrence_account(&self, uid: &str, first: Option<&str>) -> Option<String> {
        self.pim_in_order(first).into_iter().find_map(|(a, p)| {
            let held =
                p.events.iter().any(|e| e.event.recurrence_id.is_some() && same_meeting(&e.event.uid, uid) && owned(&p.calendars, &e.calendar));
            held.then(|| a.to_string())
        })
    }
}

/// The time proposed: `start` to `end`, or for the meeting's length when there's no `end`. A time
/// out of what a calendar holds, an end before the start, or the meeting's own time, refused.
fn proposed_time(start: i64, end: Option<i64>, meeting: &CalEvent) -> Result<Proposed, CmdError> {
    let proposed = time_asked(start, end, meeting)?;
    if proposed.start == meeting.start && proposed.end == meeting.end {
        return Err(CmdError::Params("propose a time other than the meeting's".into()));
    }
    Ok(proposed)
}

/// A time asked for `meeting`: `start` to `end`, or for the meeting's length when there's no
/// `end`. A time out of what a calendar holds, or an end before the start, refused; the meeting's
/// own time is one (a guest's proposal taken already).
pub(super) fn time_asked(start: i64, end: Option<i64>, meeting: &CalEvent) -> Result<Proposed, CmdError> {
    let in_range = |t: i64| (-MAX_SECONDS..MAX_SECONDS).contains(&t);
    if !in_range(start) {
        return Err(CmdError::Params(format!("`start`: {start} is no time a calendar has")));
    }
    let end = match end {
        Some(end) if !in_range(end) => return Err(CmdError::Params(format!("`end`: {end} is no time a calendar has"))),
        Some(end) if end <= start => return Err(CmdError::Params("the new time ends before it starts".into())),
        Some(end) => end,
        // As long as the meeting: its times are a stranger's, the sum checked.
        None => {
            let length = meeting.end.saturating_sub(meeting.start).max(0);
            start.checked_add(length).filter(|t| in_range(*t)).ok_or_else(|| CmdError::Params("the new time ends past what a calendar has".into()))?
        }
    };
    Ok(Proposed { start, end })
}

/// Whether an all-day meeting stays one at the time proposed: moved by whole days, for whole days.
fn by_whole_days(meeting: &CalEvent, proposed: Proposed) -> bool {
    let whole = |t: Option<i64>| t.is_some_and(|t| t.rem_euclid(DAY) == 0);
    whole(proposed.start.checked_sub(meeting.start)) && proposed.end > proposed.start && whole(proposed.end.checked_sub(proposed.start))
}
