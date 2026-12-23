// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Nextcloud's notifications say of Talk: a call, a message that mentions the user or answers
//! theirs, an invitation to a room. Pure: no clock and no I/O.

use serde::{Deserialize, Serialize};

/// The most notifications kept of one answer.
pub const MAX_NOTES: usize = 200;
/// The longest name kept of a notification, in characters.
pub const NOTE_NAME: usize = 100;
/// The longest extract kept of a message, in characters.
pub const NOTE_TEXT: usize = 200;

/// A Talk notification of the server, as far as Quatrelle reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkNote {
    /// The notification's own id (what the server numbers it by); always above 0.
    pub id: i64,
    /// The room's token; always [`super::valid_token`].
    pub token: String,
    pub kind: NoteKind,
    /// When it was made, in seconds since 1970.
    pub at: i64,
    /// Who it comes from, when the server says.
    pub actor: Option<NoteActor>,
    /// The server wants the user told (absent from its answer means yes).
    pub should_notify: bool,
    /// The room's name as the notification gives it; empty when it doesn't.
    pub room_name: String,
}

/// What a notification is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteKind {
    /// A call has started in the room.
    Call,
    /// A message of the room (a mention, a reply, a reaction): its id, and the thread it is in when
    /// the server names it.
    Chat {
        message: i64,
        #[serde(default)]
        thread: Option<i64>,
    },
    /// An invitation to a room, or a change of the user's place in one.
    Room,
    /// A reminder the user set on a message is due: the message's id, 0 when the server doesn't
    /// say it (a conversation the user keeps private shows no message in its notifications).
    Reminder { message: i64 },
}

/// Who a notification comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteActor {
    pub id: String,
    pub name: String,
    /// A guest of a public room, not an account.
    pub guest: bool,
    /// The account is of another server (federation): that server, as the notification says it.
    /// The window shows it after the name, as a stranger's name can read like a colleague's.
    pub federated: Option<String>,
}

/// What the worker made of a notification, for the engine to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Noticed {
    /// A call that is going on and wasn't answered yet.
    Ringing,
    /// A call that is over, or was begun before the user's notification.
    MissedCall,
    /// A message that mentions the user (or everyone); its first line.
    Mention { text: String },
    /// A message that answers the user's own; its first line.
    Reply { text: String },
    /// A message that couldn't be read at the server (too many at once, gone, an error).
    Unreadable,
    /// Any other message of the room (a reaction, a message about a message).
    Plain,
    /// An invitation to a room, or a change of the user's place in one.
    Invitation,
    /// A reminder set on a message is due: the message's id, empty when the server didn't say it.
    Reminder { message: String },
}

/// A notification and what it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkNotice {
    /// `note.at` is never later than the moment the worker first saw it.
    pub note: TalkNote,
    pub what: Noticed,
    /// Never told before (by id) and not older than 24 hours: it may be announced.
    pub fresh: bool,
}

/// The latest second kept of a date (the end of the year 9999).
const MAX_SECS: i64 = 253_402_300_799;

/// The seconds since 1970 of an ISO 8601 date and time, `2026-12-14T10:00:00Z` or with an offset
/// (`+01:00`); fractions of a second are dropped. `None` for what isn't one or falls outside the
/// years 1970 to 9999.
pub fn iso_seconds(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = b.get(from..from.checked_add(len)?)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        part.iter().try_fold(0i64, |n, d| n.checked_mul(10)?.checked_add(i64::from(d - b'0')))
    };
    let (year, month, day) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if *b.get(4)? != b'-' || *b.get(7)? != b'-' || !matches!(b.get(10)?, b'T' | b't' | b' ') {
        return None;
    }
    let (hour, minute, second) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if *b.get(13)? != b':' || *b.get(16)? != b':' {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=in_month).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut at = 19;
    if b.get(at) == Some(&b'.') {
        at += 1;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
    }
    let offset = match b.get(at)? {
        b'Z' | b'z' if b.len() == at + 1 => 0,
        sign @ (b'+' | b'-') => {
            let (h, m) = (num(at + 1, 2)?, if b.get(at + 3) == Some(&b':') { num(at + 4, 2)? } else { num(at + 3, 2)? });
            let end = if b.get(at + 3) == Some(&b':') { at + 6 } else { at + 5 };
            if b.len() != end || h > 23 || m > 59 {
                return None;
            }
            let secs = h * 3600 + m * 60;
            if *sign == b'+' { secs } else { -secs }
        }
        _ => return None,
    };
    // Days since 1970 (the civil calendar, proleptic Gregorian).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let total = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
    (0..=MAX_SECS).contains(&total).then_some(total)
}
