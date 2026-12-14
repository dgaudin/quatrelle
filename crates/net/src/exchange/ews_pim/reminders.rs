// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Reminders answered in Quatrelle, told to Exchange (issue #40), as Outlook in Cached Exchange
//! Mode does at its next sync: EWS's `GetReminders` finds the server's reminder of a series'
//! occurrence (or of a single appointment snoozed), and `PerformReminderAction` dismisses or
//! snoozes it (Exchange 2013 and later), so Outlook, Outlook on the web and the phone don't show
//! it again. A single appointment's dismissal isn't among them: the engine turns its reminder
//! off on the item (`ReminderIsSet`), as Outlook does, which every version takes. An older
//! server doesn't know the operations: it isn't asked, and those answers stay on this computer.

use quatrelle_model::ical::REMINDER_MAX_MINUTES;
use quatrelle_model::pim::{MAX_REMINDER_ANSWERS, ReminderAnswer};

use super::*;
use crate::ews::{Listed, MAX_REMINDERS, check_message, reminders_listed};

/// How far from the occurrence's start its reminder is looked for: a day either way (an all-day
/// occurrence is kept as its local day).
const AROUND: i64 = 86_400;

/// How far a series reminder's start may be from the occurrence's and still be that occurrence:
/// the server rounds times to the minute and may shift them a little, never by a few minutes.
const SAME_START: u64 = 300;

/// The server's reminder for the answer: the event's own, or its series' occurrence, which is the
/// one starting at the occurrence's start (give or take [`SAME_START`]). A neighbouring
/// occurrence is never taken: a dismissal told twice (the first answer lost) must not dismiss
/// the next day's. An all-day occurrence, kept as its local day, may be listed at another hour: it
/// takes the one candidate less than a day away, and none when several are.
fn pick<'a>(listed: &'a [Listed], a: &ReminderAnswer) -> Option<&'a Listed> {
    let found = listed.iter().filter(|r| (if a.series { r.master == a.href } else { r.item == a.href }) || (!r.uid.is_empty() && r.uid == a.uid));
    if !a.series {
        return found.filter(|r| r.start.abs_diff(a.occurrence) <= AROUND.unsigned_abs()).min_by_key(|r| r.start.abs_diff(a.occurrence));
    }
    let found: Vec<&Listed> = found.collect();
    if let Some(r) = found.iter().filter(|r| r.start.abs_diff(a.occurrence) <= SAME_START).min_by_key(|r| r.start.abs_diff(a.occurrence)) {
        return Some(r);
    }
    if !a.all_day {
        return None;
    }
    let mut near = found.iter().filter(|r| r.start.abs_diff(a.occurrence) < AROUND.unsigned_abs());
    match (near.next(), near.next()) {
        (Some(r), None) => Some(r),
        _ => None,
    }
}

/// The reminders the server lists around `at`, from four weeks and a day before (the longest
/// reminder) to a day after; `None` when it doesn't offer them.
fn listed_around(c: &Client, at: i64) -> Result<Option<Vec<Listed>>> {
    let from = at.saturating_sub(REMINDER_MAX_MINUTES * 60).saturating_sub(AROUND);
    let Some(doc) = c.call_optional(
        "Exchange2013",
        &format!(
            "<m:GetReminders><m:BeginTime>{}</m:BeginTime><m:EndTime>{}</m:EndTime><m:MaxItems>{MAX_REMINDERS}</m:MaxItems>\
             <m:ReminderType>All</m:ReminderType></m:GetReminders>",
            utc(from),
            utc(at.saturating_add(AROUND))
        ),
    )?
    else {
        return Ok(None);
    };
    match doc.find("GetRemindersResponse") {
        Some(m) => check_message(m)?,
        None => return Err(NetError::Protocol("an empty answer".into())),
    }
    Ok(Some(reminders_listed(&doc)))
}

/// What became of one answer told to the server.
enum Told {
    Done,
    /// The server has no reminders to answer (it doesn't know the operations).
    NotOffered,
}

/// Tell Exchange one answer. `NetError::Gone`: it can't apply there (the server doesn't list that
/// reminder any more); any other refusal is the server's, and the answer is asked again.
fn answer(c: &Client, a: &ReminderAnswer) -> Result<Told> {
    let Some(listed) = listed_around(c, a.occurrence)? else { return Ok(Told::NotOffered) };
    let Some(r) = pick(&listed, a) else {
        return Err(NetError::Gone("that reminder isn't listed".into()));
    };
    let (action, time) = match a.snooze_until {
        None => ("Dismiss", String::new()),
        Some(until) => ("Snooze", format!("<t:NewReminderTime>{}</t:NewReminderTime>", utc(until))),
    };
    let Some(doc) = c.call_optional(
        "Exchange2013",
        &format!(
            "<m:PerformReminderAction><m:ReminderItemActions><t:ReminderItemAction><t:ActionType>{action}</t:ActionType>\
             <t:ItemId Id=\"{}\" ChangeKey=\"{}\"/>{time}</t:ReminderItemAction></m:ReminderItemActions></m:PerformReminderAction>",
            esc(&r.item),
            esc(&r.change_key)
        ),
    )?
    else {
        return Ok(Told::NotOffered);
    };
    match doc.find("PerformReminderActionResponse") {
        Some(m) => check_message(m).map(|()| Told::Done),
        None => Err(NetError::Protocol("an empty answer".into())),
    }
}

/// Every answer waiting: those the server took, or that can't apply there, are said answered;
/// the rest (the server out of reach, or busy) wait for the next sync.
pub(super) fn answer_all(c: &Client, pim: &Pim, out: &mut DavSync) {
    let waiting: Vec<&ReminderAnswer> = pim.reminder_answers.iter().take(MAX_REMINDER_ANSWERS).collect();
    if waiting.is_empty() {
        return;
    }
    if let Some(v) = c.server_major().filter(|v| *v < 15) {
        log::info!("Exchange {v} (older than 2013) has no reminders to answer: {} answer(s) stay on this computer", waiting.len());
        out.answered.extend(waiting.into_iter().cloned());
        return;
    }
    // A server that doesn't know the reminders' operations (grommunio) has none to answer, as
    // Exchange 2010: the answers stay on this computer, said once in the log, never an error.
    if !c.offers("GetReminders") || !c.offers("PerformReminderAction") {
        log::info!("the server has no reminders to answer: {} answer(s) stay on this computer", waiting.len());
        out.answered.extend(waiting.into_iter().cloned());
        return;
    }
    for (n, a) in waiting.iter().enumerate() {
        match answer(c, a) {
            Ok(Told::Done) => out.answered.push((*a).clone()),
            Ok(Told::NotOffered) => {
                log::info!("the server has no reminders to answer: {} answer(s) stay on this computer", waiting.len() - n);
                out.answered.extend(waiting.iter().skip(n).map(|a| (*a).clone()));
                return;
            }
            Err(e) if crate::gone(&e) => {
                log::info!("a reminder answer can't be told to Exchange: {e}");
                out.answered.push((*a).clone());
            }
            // Out of reach: the others wait too, rather than each failing in turn.
            Err(e) => {
                out.errors.push(format!("a reminder: {e}"));
                break;
            }
        }
    }
}
