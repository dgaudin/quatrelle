// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Forwarding a meeting the user is invited to (issue #234), as Outlook's Forward: the
//! organizer's invitation goes to someone else as an invitation (the same meeting, the same
//! version, the organizer's still), with them among its guests, asked to answer, so their
//! program shows it with its buttons; their answer goes to the organizer. The user's own copy
//! and answer stay as they are, and their reminders are their own. All of it, or one occurrence
//! alone. It goes by the account whose calendar (or open invitation) holds the meeting (issue
//! #469), and only for a meeting that account is invited to: one's own takes more guests in its
//! form. An organizer who doesn't want it forwarded says so (`X-MICROSOFT-DONOTFORWARDMEETING`),
//! and it isn't.
//!
//! Microsoft 365 forwards it itself (Graph's `forward`, which tells the organizer too); every
//! other account mails the invitation from here (iMIP), Exchange and grommunio included, as
//! Outlook builds it there.
//!
//! Hostile: the addresses come from a recipient box or a `--cmd`, the meeting from a server or a
//! message received. The list is bounded, cleaned (the account's own addresses, the same person
//! twice, the guests already there) and refused when no one is left or too many are, all before
//! anything is asked of the network.

use std::collections::HashSet;

use super::finding::made_occurrence;
use super::*;

/// The most people a meeting is forwarded to at once.
pub const MAX_FORWARD: usize = quatrelle_model::job::MAX_FORWARD;
/// The most entries of a list looked at before it's cleaned: one of thousands is refused whole.
const MAX_LISTED: usize = MAX_FORWARD * 10;
/// The most bytes of a list as typed (a recipient box's worth).
const MAX_TYPED: usize = 64 * 1024;
/// The longest name kept for someone it's forwarded to.
const MAX_NAME: usize = 200;
/// The longest address (RFC 5321's path).
const MAX_ADDRESS: usize = 254;
/// The longest UID looked for.
const MAX_UID: usize = 1000;
/// What's said of a meeting found only in a calendar the user may only read (a colleague's).
const NOT_FORWARDED: &str = "this meeting can't be forwarded from there";

/// Whether the organizer lets `e` be forwarded (Outlook's "Allow forwarding", written
/// `X-MICROSOFT-DONOTFORWARDMEETING:TRUE` when it's off, with parameters or not).
pub fn forwarding_allowed(e: &CalEvent) -> bool {
    !e.extra.iter().any(|l| {
        l.split_once(':').is_some_and(|(head, v)| {
            let name = head.split(';').next().unwrap_or("").trim();
            name.eq_ignore_ascii_case("X-MICROSOFT-DONOTFORWARDMEETING") && v.trim().eq_ignore_ascii_case("TRUE")
        })
    })
}

/// The people a meeting is forwarded to, as typed in a recipient box: refused when it's longer
/// than a recipient box holds or an entry isn't an address.
pub(crate) fn forward_list(typed: &str) -> Result<Vec<EmailAddress>, CmdError> {
    if typed.len() > MAX_TYPED {
        return Err(CmdError::Params("the list of people is longer than a recipient box holds".into()));
    }
    addr::parse_list(typed).map_err(|bad| CmdError::Params(format!("`{}` isn't an address", short(&bad))))
}

fn too_many() -> CmdError {
    CmdError::Params(format!("a meeting is forwarded to {MAX_FORWARD} people at most"))
}

/// What a refusal quotes of something given: its first hundred characters.
fn short(s: &str) -> String {
    s.chars().take(100).collect()
}

/// The meeting's UID as its invitation names it: Exchange's single appointments are kept here
/// as `UID#start` (EWS), which no other calendar knows.
pub(super) fn invitation_uid(uid: &str, ews: bool) -> &str {
    match uid.rsplit_once('#') {
        Some((base, start)) if ews && !base.is_empty() && start.parse::<i64>().is_ok() => base,
        _ => uid,
    }
}

/// A meeting's forward as it goes: by which account, to whom, and how.
pub(crate) struct ForwardPlan {
    pub(crate) account: String,
    /// The meeting's UID, as its invitation names it.
    pub(crate) uid: String,
    pub(crate) to: Vec<EmailAddress>,
    /// The occurrence forwarded alone.
    pub(crate) occurrence: Option<i64>,
    pub(crate) way: ForwardWay,
}

/// How a forward goes.
pub(crate) enum ForwardWay {
    /// The invitation mailed from here (iMIP): its parts, its subject and its text.
    Mail { events: Vec<CalEvent>, subject: String, body: String },
    /// Microsoft 365's own forward of its copy `item`: the series, one event, or one
    /// occurrence's instance.
    Graph { item: String },
}

impl Session {
    /// Forward the meeting `uid` (else the open invitation's) to `to`: all of it, or its
    /// occurrence `occurrence` alone when it repeats. `account`: whose copy, when two of the
    /// user's accounts hold one (else the one whose calendar or open invitation holds it).
    pub fn forward_meeting(&mut self, to: Vec<EmailAddress>, uid: Option<&str>, account: Option<&str>, occurrence: Option<i64>) -> CmdResult {
        let plan = self.forward_plan(&to, uid, account, occurrence)?;
        let n = plan.to.len();
        let (account, uid, at) = (plan.account.clone(), plan.uid.clone(), plan.occurrence);
        match plan.way {
            ForwardWay::Mail { events, subject, body } => self.send_itip(&plan.account, plan.to, "REQUEST", &events, &subject, &body)?,
            ForwardWay::Graph { item } => {
                let id = self.fresh_id();
                self.jobs.push(Job::ForwardEvent { account: plan.account, id, item, to: plan.to });
            }
        }
        log::info!("{account}: a meeting forwarded to {n} people");
        Ok(serde_json::json!({"uid": uid, "account": account, "forwarded": n, "occurrence": at}))
    }

    /// What [`Session::forward_meeting`] sends, or why it doesn't: every refusal, before anything
    /// is sent or asked of a server.
    pub(crate) fn forward_plan(
        &self,
        to: &[EmailAddress],
        uid: Option<&str>,
        account: Option<&str>,
        occurrence: Option<i64>,
    ) -> Result<ForwardPlan, CmdError> {
        if to.len() > MAX_LISTED {
            return Err(too_many());
        }
        // The meeting: the one named, else the open invitation's.
        let open = self.invite().filter(|i| i.method == "REQUEST");
        if let (None, Some(i), Some(r)) = (uid, &open, &self.reading)
            && let Some(refused) = self.others_refusal(&r.key, &i.event.uid)
        {
            return Err(refused);
        }
        let open = open.filter(|i| i.received.own());
        let uid = match uid {
            Some(u) => u.trim().to_string(),
            None => open.as_ref().map(|i| i.event.uid.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?,
        };
        if uid.is_empty() || uid.len() > MAX_UID {
            return Err(CmdError::Params("say which meeting to forward".into()));
        }
        let reading = self.reading.as_ref().map(|r| r.key.account.clone());
        if let Some(a) = account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account `{}`", short(a))));
        }
        // The open invitation, when it's this meeting's and came to the account named.
        let open = open.filter(|i| same_meeting(&i.event.uid, &uid) && account.is_none_or(|a| reading.as_deref() == Some(a)));
        let account = match account {
            Some(a) => Some(a.to_string()),
            None => self.event_account(&uid).or_else(|| open.as_ref().and(reading.clone())),
        }
        .ok_or_else(|| self.read_only_copy(&uid, NOT_FORWARDED).unwrap_or_else(|| CmdError::Params(format!("no meeting `{}`", short(&uid)))))?;
        // The copy in that account's calendar, else the invitation not in it yet.
        let from_invitation = open.as_ref().filter(|_| reading.as_deref() == Some(account.as_str())).map(|i| i.event.clone());
        let master = self.newest_meeting_in(&account, &uid).or_else(|| from_invitation.clone()).ok_or_else(|| {
            self.read_only_copy(&uid, NOT_FORWARDED).unwrap_or_else(|| CmdError::Params(format!("no meeting `{}` in this account", short(&uid))))
        })?;
        let mine = self.addresses_in(&account);
        if master.organizer.as_ref().is_none_or(|o| mine.iter().any(|m| same_address(m, &o.email))) {
            return Err(CmdError::Disabled("one's own meeting takes more guests in its form, not forwarded".into()));
        }
        if !forwarding_allowed(&master) || from_invitation.as_ref().is_some_and(|e| !forwarding_allowed(e)) {
            return Err(CmdError::Disabled("the organizer doesn't let this meeting be forwarded".into()));
        }
        let parts: Vec<&StoredEvent> = self
            .pim
            .get(&account)
            .map(|p| p.events.iter().filter(|e| e.event.uid == master.uid && owned(&p.calendars, &e.calendar)).collect())
            .unwrap_or_default();
        // One occurrence (issue #234: the whole series went for one day): its own part as the
        // calendar has it, else made from the series, as Outlook forwards it. All of it: the
        // series with its changed occurrences, as the organizer sent them.
        let repeats = master.rrule.is_some() || !master.rdates.is_empty();
        let at = occurrence.filter(|_| repeats);
        let no_occurrence = |at: i64| CmdError::Params(format!("the series has no occurrence at {at}"));
        let mut events = match at {
            Some(at) if !parts.is_empty() => vec![self.occurrence_event_in(&account, &master.uid, at).ok_or_else(|| no_occurrence(at))?],
            Some(at) => vec![made_occurrence(master.clone(), at).ok_or_else(|| no_occurrence(at))?],
            None => {
                std::iter::once(master.clone()).chain(parts.iter().filter(|p| p.event.recurrence_id.is_some()).map(|p| p.event.clone())).collect()
            }
        };
        let people = self.cleaned(to, &mine, &master, &events)?;
        let config = self.account(&account).map(|a| a.config.clone()).unwrap_or_default();
        let base = invitation_uid(&master.uid, config.ews.is_some()).to_string();
        let plan = |way| ForwardPlan { account: account.clone(), uid: base.clone(), to: people.clone(), occurrence: at, way };
        // Microsoft 365: its copy forwarded by the server, the series' or the occurrence's own
        // instance. One with none kept here isn't forwarded as the whole series (R3).
        if config.graph.is_some() {
            let series = parts.iter().find(|p| p.event.recurrence_id.is_none()).map(|p| p.href.clone()).unwrap_or_default();
            let item = match at {
                None => series,
                Some(at) => parts
                    .iter()
                    .find(|p| p.event.recurrence_id == Some(at) && !p.href.is_empty() && p.href != series)
                    .map(|p| p.href.clone())
                    .ok_or_else(|| CmdError::Disabled("on Microsoft 365, this occurrence is forwarded only with its whole series".into()))?,
            };
            if item.is_empty() {
                return Err(CmdError::Disabled("the meeting isn't in the server's calendar yet: forward it once the calendar is read".into()));
            }
            return Ok(plan(ForwardWay::Graph { item }));
        }
        if let Some(b) = self.send_block(&account) {
            return Err(CmdError::Disabled(b.reason().into()));
        }
        for e in &mut events {
            e.uid = base.clone();
            for p in &people {
                if !e.attendees.iter().any(|a| same_address(&a.email, &p.email)) {
                    e.attendees.push(Attendee {
                        email: p.email.clone(),
                        name: p.name.clone(),
                        partstat: "NEEDS-ACTION".into(),
                        rsvp: true,
                        ..Default::default()
                    });
                }
            }
            // The user's reminders are their own.
            ical::set_reminder(e, None);
        }
        let first = events.first().cloned().unwrap_or_else(|| master.clone());
        let who = if config.name.trim().is_empty() { config.email.trim().to_string() } else { config.name.trim().to_string() };
        let organizer =
            master.organizer.as_ref().map(|o| if o.name.trim().is_empty() { o.email.clone() } else { o.name.clone() }).unwrap_or_default();
        // When the occurrence forwarded is, for one alone; in the window's language (issue #235).
        let w = &self.mail_words;
        let lines = w.when_where(&w.time(first.start, &self.clock), &first.location);
        let said = MailWords::fill(&w.forwarded_body, &[("who", &who), ("organizer", &organizer)]);
        let body = format!("{said}\n\n{}\n{lines}\n\n{}", first.summary, first.description);
        let subject = MailWords::fill(&w.forward, &[("summary", &master.summary)]);
        Ok(plan(ForwardWay::Mail { events, subject, body }))
    }

    /// The people `to` a meeting is forwarded to, cleaned: each a valid address (refused
    /// otherwise), its name without control characters and of [`MAX_NAME`] at most; the
    /// account's own addresses (`mine`), the same person twice, and the organizer and the guests
    /// of what's forwarded already there, left out. Refused when no one is left, or more than
    /// [`MAX_FORWARD`] are.
    fn cleaned(&self, to: &[EmailAddress], mine: &[String], master: &CalEvent, events: &[CalEvent]) -> Result<Vec<EmailAddress>, CmdError> {
        let there = |email: &str| {
            master.organizer.iter().chain(events.iter().flat_map(|e| e.organizer.iter().chain(&e.attendees))).any(|a| same_address(&a.email, email))
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<EmailAddress> = Vec::new();
        for p in to {
            let email = p.email.trim();
            if email.len() > MAX_ADDRESS || email.chars().any(char::is_control) || !addr::is_valid_email(email) {
                return Err(CmdError::Params(format!("`{}` isn't an address", short(email))));
            }
            let key = email.to_ascii_lowercase();
            if mine.contains(&key) || there(email) || !seen.insert(key) {
                continue;
            }
            let name: String = p.name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
            out.push(EmailAddress { name: name.trim().to_string(), email: email.to_string() });
        }
        if out.is_empty() {
            return Err(CmdError::Params("say who to forward it to: not yourself, nor someone already invited".into()));
        }
        if out.len() > MAX_FORWARD {
            return Err(too_many());
        }
        Ok(out)
    }
}
