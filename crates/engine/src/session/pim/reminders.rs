// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Reminders: those whose time has come, from the user's own calendars and tasks, as
//! Outlook's Reminders window lists them; dismissed and snoozed, and the server told (issue #40).
//! A conversation's message reminder comes beside them (`chats.rs`).

use super::*;

mod chats;

pub use chats::ChatReminder;
#[cfg(test)]
pub(crate) use chats::chat_reminder_key;
pub(crate) use chats::is_chat_key;

/// A reminder whose time has come (File › Reminders, as Outlook's Reminders window lists them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueReminder {
    /// Names it for snoozing and dismissing: `<account>|<uid>|<occurrence>`.
    pub key: String,
    pub account: String,
    pub uid: String,
    pub occurrence: i64,
    pub summary: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// When it was due (its start, less its reminder; or the end of a snooze).
    pub due: i64,
    /// A task's (`uid` names the task; `start` is the day it's due, or its reminder's time).
    pub task: bool,
    /// A flagged message's reminder: the message to open.
    pub message: Option<MessageKey>,
    /// A conversation's message reminder: the message to open (`None` for any other).
    pub chat: Option<ChatReminder>,
}

/// How long after an event has ended its reminder still waits to be answered.
const REMINDER_KEPT_AFTER_END: i64 = 86_400;
/// Most reminders listed at once.
const REMINDERS_MAX: usize = 200;

/// An event's reminder, in minutes before its start: its own field (`CalEvent::reminder`, which
/// its `VALARM` is read into and written from, and which Exchange reads and writes); or, for one
/// made elsewhere with an alarm still among its `extra` lines, that alarm.
pub(super) fn reminder_of(e: &CalEvent) -> Option<i64> {
    e.reminder.or_else(|| ical::reminder_minutes(e))
}

/// What the reminder's key of an event or a task names: its account, its uid (which may hold any
/// character), and its time. `None` for a message's.
fn named(key: &str) -> Option<(&str, &str, i64)> {
    let (account, rest) = key.split_once('|')?;
    let (uid, at) = rest.rsplit_once('|')?;
    (!uid.starts_with("mail|")).then_some((account, uid, at.parse().ok()?))
}

impl Session {
    /// The reminders due at `now`, soonest first: occurrences of the user's own calendars (shown
    /// or hidden; not others' shared with them) whose reminder time has passed, that haven't
    /// ended a day ago, weren't dismissed, and aren't snoozed past `now`; and the tasks not done
    /// whose reminder has come.
    pub fn due_reminders(&self, now: i64) -> Vec<DueReminder> {
        let ahead = ical::REMINDER_MAX_MINUTES * 60;
        let mut out = Vec::new();
        for (account, p) in &self.pim {
            if self.account(account).is_none() {
                continue;
            }
            // Not others' calendars, nor ones subscribed to (a holiday list's alarms are its own).
            // Nor ones removed from the list: no longer read, what's kept of them may be gone.
            for cal in p.calendars.iter().filter(|c| c.is_own() && !self.calendar_removed(account, &c.id)) {
                // Only the series with a reminder somewhere (an exception may have its own).
                let with: std::collections::BTreeSet<&str> =
                    p.events.iter().filter(|e| e.calendar == cal.id && reminder_of(&e.event).is_some()).map(|e| e.event.uid.as_str()).collect();
                if with.is_empty() {
                    continue;
                }
                let events: Vec<&CalEvent> =
                    p.events.iter().filter(|e| e.calendar == cal.id && with.contains(e.event.uid.as_str())).map(|e| &e.event).collect();
                for o in ical::occurrences(&events, now - REMINDER_KEPT_AFTER_END - 86_400, now + ahead + 86_400) {
                    let Some(e) = events.get(o.event) else { continue };
                    let Some(minutes) = reminder_of(e) else { continue };
                    if e.status.eq_ignore_ascii_case("CANCELLED") {
                        continue;
                    }
                    let (start, end) = if e.all_day { (self.clock.utc(o.start), self.clock.utc(o.end)) } else { (o.start, o.end) };
                    let occurrence = e.recurrence_id.unwrap_or(o.start);
                    let key = format!("{account}|{}|{occurrence}", e.uid);
                    // Dismissed in another calendar program, which wrote so into the event
                    // (RFC 9074's `ACKNOWLEDGED`): not due here either, unless snoozed here.
                    if ical::acknowledged(e).is_some_and(|at| at >= start - minutes * 60) && !self.prefs.reminders.contains_key(&key) {
                        continue;
                    }
                    let due = match self.prefs.reminders.get(&key) {
                        Some(0) => continue,
                        Some(until) => *until,
                        None => start - minutes * 60,
                    };
                    if due > now || end.max(start) < now - REMINDER_KEPT_AFTER_END {
                        continue;
                    }
                    out.push(DueReminder {
                        key,
                        account: account.clone(),
                        uid: e.uid.clone(),
                        occurrence,
                        summary: e.summary.clone(),
                        location: e.location.clone(),
                        start,
                        end,
                        all_day: e.all_day,
                        due,
                        task: false,
                        message: None,
                        chat: None,
                    });
                }
            }
            // Tasks not done whose reminder has come: its day due, or the reminder's time.
            for t in p.tasks.iter().map(|t| &t.task).filter(|t| !t.is_complete()) {
                let Some(at) = t.reminder else { continue };
                let key = format!("{account}|{}|{at}", t.uid);
                let due = match self.prefs.reminders.get(&key) {
                    Some(0) => continue,
                    Some(until) => *until,
                    None => at,
                };
                if due > now {
                    continue;
                }
                let (start, end, all_day) = match t.due {
                    Some(d) => {
                        let midnight = self.clock.utc(d.saturating_mul(86_400));
                        (midnight, midnight + 86_400, true)
                    }
                    None => (at, at, false),
                };
                out.push(DueReminder {
                    key,
                    account: account.clone(),
                    uid: t.uid.clone(),
                    occurrence: at,
                    summary: t.subject.clone(),
                    location: String::new(),
                    start,
                    end,
                    all_day,
                    due,
                    task: true,
                    message: None,
                    chat: None,
                });
            }
        }
        // A flagged message's reminder, as the server or this computer keeps it (MS-OXOFLAG
        // 2.2.1): its title (else its subject) and the folder it's in. Not one done, deleted
        // or no longer flagged, nor one in the Junk or the Trash; dismissed and snoozed as the
        // others (`reminders.dismiss`, `.snooze`), under a key its Message-ID makes (a move
        // doesn't ring it again). The folders not opened this session are read from the cache
        // on disk too, so a reminder set there rings as well.
        let roles: std::collections::HashMap<(&str, &str), quatrelle_model::FolderRole> =
            self.accounts.iter().flat_map(|a| a.folders.iter().map(move |f| ((a.config.id.as_str(), f.path.as_str()), f.role))).collect();
        self.scan_mail(|account, folder, m| {
            if !m.flags.flagged || m.flags.follow_up_complete() || m.flags.deleted {
                return;
            }
            if matches!(roles.get(&(account, folder)), Some(quatrelle_model::FolderRole::Junk | quatrelle_model::FolderRole::Trash)) {
                return;
            }
            if !self.in_own_mailbox(account, folder) {
                return;
            }
            let Some(at) = self.follow_up_reminder(m).filter(|t| *t > 0) else { return };
            let key = crate::session::mail_reminder_key(account, m, at);
            let due = match self.prefs.reminders.get(&key) {
                Some(0) => return,
                Some(until) => *until,
                None => at,
            };
            if due > now {
                return;
            }
            out.push(DueReminder {
                key,
                account: account.to_string(),
                uid: m.message_id.clone(),
                occurrence: at,
                summary: self.follow_up_title(m).map(str::to_string).unwrap_or_else(|| m.subject.clone()),
                location: folder.to_string(),
                start: at,
                end: at,
                all_day: false,
                due,
                task: false,
                message: Some(m.key.clone()),
                chat: None,
            });
        });
        out.extend(self.chat_reminders_due(now));
        out.sort_by(|a, b| (a.start, &a.summary, &a.key).cmp(&(b.start, &b.summary, &b.key)));
        out.dedup_by(|a, b| a.key == b.key);
        out.truncate(REMINDERS_MAX);
        out
    }

    /// Dismiss reminders: the one named by `key`, or every one due at `now` (`None`).
    pub fn dismiss_reminders(&mut self, key: Option<&str>, now: i64) -> usize {
        let keys: Vec<String> = match key {
            Some(k) => vec![k.to_string()],
            None => self.due_reminders(now).into_iter().map(|r| r.key).collect(),
        };
        for k in &keys {
            // A conversation's: answered here only.
            if self.dismiss_chat_reminder(k) {
                continue;
            }
            // A task's reminder is taken off the task, as Outlook does (and Exchange learns it).
            let task = named(k).filter(|(account, uid, _)| self.task_in(account, uid).is_some());
            let off = task.is_some_and(|(account, uid, _)| {
                self.update_task_in(account, uid, TaskChange { reminder: Some(None), ..Default::default() }).is_ok()
            }) || self.turn_off_reminder_of_single(k);
            if off {
                self.prefs.reminders.remove(k);
                // A snooze still waiting for the server is overtaken.
                self.forget_reminder_answer(k);
            } else {
                self.prefs.reminders.insert(k.clone(), 0);
                self.tell_server_reminder(k, None, now);
            }
        }
        // One that would still ring (another copy of it, in a calendar that can't be changed):
        // dismissed here all the same.
        let left = self.due_reminders(now).into_iter().map(|r| r.key).filter(|k| keys.contains(k) && !chats::is_chat_key(k));
        for k in left.collect::<Vec<_>>() {
            self.prefs.reminders.insert(k, 0);
        }
        self.forget_old_reminders(now);
        keys.len()
    }

    /// An appointment that is no part of a series, in one of the user's own calendars, loses its
    /// reminder when it's dismissed, as in Outlook (Exchange's `ReminderIsSet`): it's on the item,
    /// so every device sees it and moving the appointment doesn't bring it back. A personal
    /// matter: the guests are never told, and its `SEQUENCE` isn't raised (a CalDAV server that
    /// schedules could take it for a change to the meeting). The one of the reminder's own
    /// account: the same meeting may be in another of the user's, with a reminder of its own.
    /// False for anything else (a series or one of its occurrences, an event not found, a
    /// calendar that can't be changed): that one is answered per occurrence.
    fn turn_off_reminder_of_single(&mut self, key: &str) -> bool {
        let Some((account, uid, _)) = named(key) else { return false };
        let Some(p) = self.pim.get(account) else { return false };
        if p.events.iter().any(|e| e.event.uid == uid && (e.event.rrule.is_some() || e.event.recurrence_id.is_some())) {
            return false;
        }
        // Those `due_reminders` lists, as far as they can be changed.
        let listed = |c: &&quatrelle_model::pim::CalendarInfo| c.is_own() && !c.read_only && !self.calendar_removed(account, &c.id);
        let own: std::collections::HashSet<String> = p.calendars.iter().filter(listed).map(|c| c.id.clone()).collect();
        let Some(p) = self.pim.get_mut(account) else { return false };
        let (mut off, mut to_send) = (false, false);
        for stored in p.events.iter_mut().filter(|e| e.event.uid == uid && own.contains(e.calendar.as_str()) && reminder_of(&e.event).is_some()) {
            let remote = stored.calendar != quatrelle_model::pim::LOCAL;
            stored.changing();
            ical::set_reminder(&mut stored.event, None);
            stored.changed_here(remote);
            (off, to_send) = (true, to_send || remote);
        }
        if off {
            self.after_pim_change(account, to_send);
        }
        off
    }

    /// An event of `account`'s given a reminder (`is`), or another than it had (`was`): the one
    /// dismissed before was not this one, which rings. Not for what has begun already: an
    /// occurrence that's over isn't said again.
    pub(super) fn reminder_changed(&mut self, account: &str, uid: &str, was: Option<i64>, is: Option<i64>) {
        if is.is_none() || was == is {
            return;
        }
        let now = self.clock.now;
        let its = |k: &str| named(k).is_some_and(|(a, u, at)| (a, u) == (account, uid) && at > now);
        self.prefs.reminders.retain(|k, answer| *answer != 0 || !its(k));
    }

    /// Snooze a reminder until `until` (Unix seconds).
    pub fn snooze_reminder(&mut self, key: &str, until: i64) {
        self.prefs.reminders.insert(key.to_string(), until.max(1));
        self.tell_server_reminder(key, Some(until.max(1)), self.clock.now);
        // Now is the clock's, not the snooze's end: that forgot the answers of every occurrence
        // begun before it (adapted from upstream 80af6305).
        self.forget_old_reminders(self.clock.now);
    }

    /// Tell the event's server a reminder answered here that it can't learn from the event
    /// itself, so the user's other programs (Outlook, Outlook on the web, the phone) don't show
    /// it again (issue #40). Exchange learns it through its own reminder action at the next
    /// sync, as Outlook in Cached Exchange Mode tells it: the answer waits with the account's
    /// calendar ([`quatrelle_model::pim::ReminderAnswer`]), so one given offline isn't lost. A CalDAV server learns a
    /// dismissal from the event, its alarm acknowledged at `now` (RFC 9074), which every client
    /// reads; its `SEQUENCE` isn't raised (no guest has anything to learn); a snooze stays here.
    /// A single appointment's dismissal isn't for this: its reminder is turned off on the item
    /// ([`Self::turn_off_reminder_of_single`]). Nor is a calendar this account can't change.
    fn tell_server_reminder(&mut self, key: &str, snooze_until: Option<i64>, now: i64) {
        use quatrelle_model::pim::{LOCAL, MAX_REMINDER_ANSWERS, ReminderAnswer, is_web_calendar, shared_calendar_owner};
        let Some((account, uid, occurrence)) = named(key) else { return };
        let Some(config) = self.account(account).map(|a| a.config.clone()) else { return };
        if config.is_local() {
            return;
        }
        let exchange = config.graph.is_some() || config.ews.is_some();
        let p = self.pim_mut(account);
        let writable = |e: &StoredEvent| {
            e.calendar != LOCAL
                && shared_calendar_owner(&e.calendar).is_none()
                && !is_web_calendar(&e.calendar)
                && !p.calendars.iter().any(|c| c.id == e.calendar && c.read_only)
                && (!exchange || !e.href.is_empty())
        };
        // The occurrence's own copy (one changed on its own), and its series.
        let own = p.events.iter().position(|e| e.event.uid == uid && e.event.recurrence_id == Some(occurrence));
        let series = p.events.iter().position(|e| e.event.uid == uid && e.event.recurrence_id.is_none());
        if exchange {
            // Exchange finds an occurrence's reminder by its series and start; a single
            // appointment's (or an occurrence whose series isn't here) by its own item.
            let (at, of_series) = match series.filter(|&i| p.events.get(i).is_some_and(|e| e.event.rrule.is_some() && writable(e))) {
                Some(i) => (i, true),
                None => match own.or(series).filter(|&i| p.events.get(i).is_some_and(writable)) {
                    Some(i) => (i, false),
                    None => return,
                },
            };
            let Some(stored) = p.events.get(at) else { return };
            let answer = ReminderAnswer {
                calendar: stored.calendar.clone(),
                href: stored.href.clone(),
                uid: uid.to_string(),
                occurrence,
                series: of_series,
                all_day: stored.event.all_day,
                snooze_until,
            };
            // Answered again (snoozed, then dismissed): the later answer stands. Those for
            // occurrences long past go, and the list is kept small.
            p.reminder_answers.retain(|a| !(a.uid == uid && a.occurrence == occurrence) && a.occurrence >= now.saturating_sub(30 * 86_400));
            if p.reminder_answers.len() >= MAX_REMINDER_ANSWERS {
                p.reminder_answers.remove(0);
            }
            p.reminder_answers.push(answer);
        } else if snooze_until.is_none() {
            let Some(i) = own.or(series).filter(|&i| p.events.get(i).is_some_and(writable)) else { return };
            let Some(e) = p.events.get_mut(i) else { return };
            e.changing();
            ical::acknowledge(&mut e.event, now);
            e.changed_here(true);
        } else {
            return;
        }
        self.after_pim_change(account, true);
    }

    /// The answer waiting for the server for this reminder, if any, goes.
    fn forget_reminder_answer(&mut self, key: &str) {
        let Some((account, uid, occurrence)) = named(key) else { return };
        if let Some(p) = self.pim.get_mut(account)
            && p.reminder_answers.iter().any(|a| a.uid == uid && a.occurrence == occurrence)
        {
            p.reminder_answers.retain(|a| !(a.uid == uid && a.occurrence == occurrence));
            self.write_pim(account);
        }
    }

    /// Answers for occurrences long past go, except a snooze still running (a task's reminder
    /// long overdue, snoozed); and the list is kept small.
    /// Answers whose reminder can't be listed any more go ([`Session::reminder_may_be_listed`]),
    /// and the list is kept small. They went by the occurrence's start, a month on: a dismissed
    /// reminder of an event that went on longer, or of a task due later than it reminded, came
    /// back (adapted from upstream 80af6305). A flagged message's go as before, a month after
    /// the time they were for, unless snoozed past now.
    fn forget_old_reminders(&mut self, now: i64) {
        let cutoff = now - 30 * 86_400;
        let gone: Vec<String> = self
            .prefs
            .reminders
            .iter()
            .filter(|(k, until)| {
                if chats::is_chat_key(k) {
                    !chats::chat_answer_kept(k, now)
                } else if k.contains("|mail|") {
                    **until <= now && k.rsplit('|').next().and_then(|t| t.parse::<i64>().ok()).is_some_and(|t| t < cutoff)
                } else {
                    !self.reminder_may_be_listed(k, now)
                }
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in gone {
            self.prefs.reminders.remove(&k);
        }
        while self.prefs.reminders.len() > 5000 {
            let Some(first) = self.prefs.reminders.keys().next().cloned() else { break };
            self.prefs.reminders.remove(&first);
        }
    }

    /// Whether the reminder `key` names (`account|uid|time`: an occurrence's start, or a task's
    /// reminder time) may still be listed at `now` or later: its event or task is there, the
    /// occurrence hasn't ended more than [`REMINDER_KEPT_AFTER_END`] ago (and a day to spare),
    /// the task isn't done and still reminds at that time.
    fn reminder_may_be_listed(&self, key: &str, now: i64) -> bool {
        let Some((account, uid, at)) = named(key) else { return false };
        let Some(p) = self.pim.get(account) else { return false };
        let since = now.saturating_sub(REMINDER_KEPT_AFTER_END).saturating_sub(86_400);
        if let Some(t) = p.tasks.iter().map(|t| &t.task).find(|t| t.uid == uid) {
            // Its due day is a day number here, as `due_reminders` reads it.
            let end = t.due.map_or(at, |d| self.clock.utc(d.saturating_mul(86_400)).saturating_add(86_400));
            return !t.is_complete() && t.reminder == Some(at) && end >= since;
        }
        let events: Vec<&CalEvent> = p.events.iter().map(|e| &e.event).filter(|e| e.uid == uid).collect();
        // The occurrence's own copy, else the series' length from that start.
        let (end, all_day) = match events.iter().find(|e| e.recurrence_id == Some(at)) {
            Some(e) => (e.end, e.all_day),
            None => match events.iter().find(|e| e.recurrence_id.is_none()) {
                Some(m) => (at.saturating_add(m.end.saturating_sub(m.start).max(0)), m.all_day),
                None => return false,
            },
        };
        (if all_day { self.clock.utc(end) } else { end }) >= since
    }
}
