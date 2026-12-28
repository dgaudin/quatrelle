// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A guest's answer, or the organizer's cancellation, taken into the calendar from the open
//! message. A guest's answer is a plain one (accepted, tentative, declined): any other word isn't
//! written in the calendar. Exchange, Microsoft 365 and grommunio record the answers themselves:
//! there, the calendar is read again for it, nothing is written from here (an occurrence's answer
//! would make a changed occurrence the server doesn't take).

use super::*;

impl Session {
    /// Take in an answer from a guest, or a cancellation from the organizer, in the open message.
    pub fn apply_invite(&mut self) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        let (cal, sender) = self.message_invitation(&key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let inv = self.invite().ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        let uid = inv.event.uid.clone();
        // Received for someone else: their calendar is their server's and theirs to change.
        if let Some(refused) = self.others_refusal(&key, &uid) {
            return Err(refused);
        }
        // The UID it's kept under here: Exchange keeps a single appointment as `UID#start`, which
        // then stands alone for whatever of the meeting the message names.
        let found = self
            .kept_uid(Some(&key.account), &uid, named_start(&inv.event))
            .and_then(|kept| self.stored_parts_in(Some(&key.account), &kept).map(|(a, _)| (a.to_string(), kept)));
        let Some((account, kept)) = found else {
            return match inv.method.as_str() {
                // Out of the calendar already (never answered, it went as the cancellation came):
                // its mail goes all the same, as Outlook's Remove from Calendar takes it. No copy
                // says who organizes the meeting: only the sender's own messages about it go.
                "CANCEL" => {
                    let parts: Vec<CalEvent> = cal.events.into_iter().filter(|e| e.uid == uid).take(MAX_PARTS).collect();
                    let only = tidy::occurrences_only(&parts);
                    let methods = ["REQUEST", "CANCEL"];
                    let moved = self.tidy_meeting_mail_of(&key.account, &uid, &methods, only.as_deref(), &parts, Some(&key), None, Some(&sender));
                    Ok(serde_json::json!({"removed": false, "moved": moved}))
                }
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
                // Cancelled by the organizer: no answer is sent, nor one by a server that
                // schedules. The whole series, or the occurrences it names.
                let cancelled_parts: Vec<CalEvent> = cal.events.iter().filter(|e| e.uid == uid).cloned().collect();
                if cancelled_parts.len() > MAX_PARTS {
                    return Err(CmdError::Disabled(format!("this cancellation names more than {MAX_PARTS} parts of the meeting")));
                }
                let whole = cancelled_parts.iter().any(|e| e.recurrence_id.is_none());
                let p = self.pim_mut(&account);
                let calendars = p.calendars.clone();
                let mut remote = false;
                // In the user's own calendars: one they subscribe to keeps what its owner published.
                let mine = |e: &StoredEvent| e.event.uid == kept && owned(&calendars, &e.calendar);
                if single || whole {
                    let gone: Vec<StoredEvent> = p.events.iter().filter(|e| mine(e)).cloned().collect();
                    remote |= delete_items(p, &gone, true);
                    p.events.retain(|e| !mine(e));
                } else {
                    remote |= drop_occurrences(p, &uid, &cancelled_parts.iter().filter_map(|e| e.recurrence_id).collect(), true);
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
                if !answers::PLAIN_ANSWERS.contains(&who.partstat.trim().to_ascii_uppercase().as_str()) {
                    return Err(CmdError::Disabled("only an answer accepted, tentative or declined is recorded".into()));
                }
                if self.exchange_places_invites(&account) {
                    self.ask_pim_sync(&account);
                    return Ok(serde_json::json!({"recorded": who.partstat, "byServer": true}));
                }
                // The occurrence it names (made from the series when it has no copy of its own);
                // an appointment of its own stands for all of it.
                let at = if single { None } else { inv.event.recurrence_id };
                match self.record_answer(&account, &kept, at, &who) {
                    answers::Recorded::Gone => return Err(CmdError::Disabled("the occurrence isn't in your calendar".into())),
                    answers::Recorded::Same => {}
                    answers::Recorded::Changed { remote } => self.after_pim_change(&account, remote),
                }
                Ok(serde_json::json!({"recorded": who.partstat}))
            }
            _ => Err(CmdError::Disabled("answer the invitation instead".into())),
        }
    }
}
