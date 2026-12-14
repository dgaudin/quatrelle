// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A guest's answer, or the organizer's cancellation, taken into the calendar from the open
//! message.

use super::*;

impl Session {
    /// Take in an answer from a guest, or a cancellation from the organizer, in the open message.
    pub fn apply_invite(&mut self) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        let (cal, sender) = self.message_invitation(&key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let inv = self.invite().ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let uid = inv.event.uid.clone();
        // The UID it's kept under here: Exchange keeps a single appointment as `UID#start`, which
        // then stands alone for whatever of the meeting the message names.
        let found = self
            .kept_uid(Some(&key.account), &uid, named_start(&inv.event))
            .and_then(|kept| self.stored_parts_in(Some(&key.account), &kept).map(|(a, _)| (a.to_string(), kept)));
        let Some((account, kept)) = found else {
            return match inv.method.as_str() {
                "CANCEL" => Ok(serde_json::json!({"removed": false})),
                "REPLY" => Err(CmdError::Disabled("the event isn't in your calendar".into())),
                _ => Err(CmdError::Disabled("answer the invitation instead".into())),
            };
        };
        if let Some(p) = self.invite_problem(&cal, &sender, &key.account) {
            return Err(CmdError::Disabled(p.reason().into()));
        }
        let single = kept != uid;
        match inv.method.as_str() {
            "CANCEL" => {
                // Cancelled by the organizer: no answer is sent. The whole series, or the
                // occurrences it names.
                let cancelled_parts: Vec<CalEvent> = cal.events.iter().filter(|e| e.uid == uid).cloned().collect();
                let cancelled: Vec<Option<i64>> = cancelled_parts.iter().map(|e| e.recurrence_id).collect();
                let p = self.pim_mut(&account);
                let mut remote = false;
                if single || cancelled.iter().any(Option::is_none) {
                    let gone: Vec<StoredEvent> = p.events.iter().filter(|e| e.event.uid == kept).cloned().collect();
                    remote |= delete_items(p, &gone);
                    p.events.retain(|e| e.event.uid != kept);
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
                for e in p.events.iter_mut().filter(|e| e.event.uid == kept && (single || e.event.recurrence_id == inv.event.recurrence_id)) {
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
}
