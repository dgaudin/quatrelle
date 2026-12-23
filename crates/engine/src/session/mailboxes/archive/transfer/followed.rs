// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The follow-up of a message sent to another account: its days, its title and its reminder go
//! with it, wherever they were kept. Exchange has a place for all of them; Microsoft 365 for the
//! days alone, and the other servers for none: what the target can't keep stays on this computer,
//! under the message's Message-ID, once the message is there.

use quatrelle_model::FollowUp;

use super::*;

/// The longest title that goes along, in characters: Exchange's own limit.
const TITLE_CHARS: usize = 255;
const DAY: i64 = 86_400;
/// The last second of a date a carnet takes (the year 9999).
const LAST_SECOND: i64 = 253_402_300_799;

/// Where a server keeps a follow-up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FollowUpKept {
    There,
    /// Its days there, its title and its reminder here.
    DaysThere,
    Here,
}

impl Session {
    /// Where the server of `account` keeps a follow-up.
    fn follow_ups_kept(&self, account: &str) -> FollowUpKept {
        match self.account(account).map(|a| &a.config) {
            Some(c) if c.ews.is_some() => FollowUpKept::There,
            Some(c) if c.graph.is_some() => FollowUpKept::DaysThere,
            _ => FollowUpKept::Here,
        }
    }

    /// What goes along of a message's follow-up to `to`, and when it was done (0: it isn't, or no
    /// one knows).
    pub(super) fn follow_up_marks(&self, m: &Summary, to: &str) -> (FollowUp, i64) {
        let complete = m.flags.follow_up_complete();
        if !m.flags.flagged && !complete {
            return Default::default();
        }
        let midnight = |day: Option<i64>| day.map_or(0, |d| d.saturating_mul(DAY)).clamp(0, LAST_SECOND);
        // As Outlook flags, its title is the message's subject: nothing to keep elsewhere.
        let title = self.follow_up_title(m).map(str::trim).filter(|t| !t.is_empty() && *t != m.subject.trim());
        let title = match title {
            None if m.flags.flagged && self.follow_ups_kept(to) == FollowUpKept::There => m.subject.trim(),
            title => title.unwrap_or_default(),
        };
        let done = match m.flags.completed {
            at if at > 0 => at,
            // The day alone is known here: its noon.
            _ => self.follow_up_done(m).map_or(0, |d| d.saturating_mul(DAY).saturating_add(DAY / 2)),
        };
        let done = done.clamp(0, LAST_SECOND);
        let follow_up = FollowUp {
            start: midnight(self.follow_up_start(m)),
            due: midnight(self.follow_up_due_any(m)),
            // One done doesn't ring any more.
            reminder: self.follow_up_reminder(m).filter(|_| !complete).unwrap_or(0).clamp(0, LAST_SECOND),
            title: title.chars().filter(|c| !c.is_control()).take(TITLE_CHARS).collect(),
        };
        (follow_up, if complete { done } else { 0 })
    }

    /// Messages of a lot are in their new account: what its server has no place for is kept here.
    /// How many of them Microsoft 365 couldn't keep whole, and how many lost something: without a
    /// Message-ID, nothing says here which message it is over there.
    pub(super) fn keep_follow_ups(&mut self, id: &LotId, gesture: &Gesture, filed: &[MessageKey]) -> (usize, usize) {
        // Read before the entries are put out of the carnet.
        let Some(lot) = self.store.as_ref().and_then(|s| s.transfer_lot(&id.1, id.0).ok()).flatten() else { return (0, 0) };
        let filed: HashSet<&MessageKey> = filed.iter().collect();
        let kept = self.follow_ups_kept(&gesture.to);
        let (mut here_only, mut lost) = (0usize, 0usize);
        for e in lot.entries.iter().filter(|e| filed.contains(&e.key)) {
            let (f, done) = (&e.marks.follow_up, e.marks.completed);
            if f.is_none() && done == 0 {
                continue;
            }
            let mid = e.message_id.clone().or_else(|| e.listed_id.clone()).unwrap_or_default();
            let extra = f.reminder > 0 || !f.title.is_empty();
            if mid.is_empty() {
                if kept == FollowUpKept::Here || (kept == FollowUpKept::DaysThere && extra) {
                    lost = lost.saturating_add(1);
                }
                continue;
            }
            if kept == FollowUpKept::DaysThere && extra {
                here_only = here_only.saturating_add(1);
            }
            self.carry_reminder_answer(&id.1, &gesture.to, &mid, f.reminder);
            if kept == FollowUpKept::There {
                // The server's from now on: taken off there, it doesn't come back from here. The
                // original of a copy may have its own only here.
                if !gesture.copy {
                    self.forget_follow_up(&mid);
                }
                continue;
            }
            let day = |at: i64| (at > 0).then(|| quatrelle_model::dates::utc_day(at));
            if kept == FollowUpKept::Here {
                self.keep_follow_up_days(&mid, day(f.start), day(f.due));
            }
            self.keep_follow_up_extras(&mid, (f.reminder > 0).then_some(f.reminder), Some(f.title.clone()).filter(|t| !t.is_empty()));
            if done > 0 {
                self.keep_follow_up_done(&mid, self.clock.local_day(done));
            }
        }
        (here_only, lost)
    }

    /// A reminder dismissed or put off in the account a message leaves is so in its new one.
    fn carry_reminder_answer(&mut self, from: &str, to: &str, mid: &str, reminder: i64) {
        let key = |account: &str| format!("{account}|mail|{mid}|{reminder}");
        if let Some(answer) = self.prefs.reminders.get(&key(from)).copied().filter(|_| reminder > 0) {
            self.prefs.reminders.insert(key(to), answer);
        }
    }
}
