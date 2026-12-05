// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Automatic replies (out of office) and the dates and moments they are limited by.

use serde::{Deserialize, Serialize};

/// Automatic replies (out of office): sent once per sender while on, between the dates when
/// set. Kept on the server, so they work while this computer is off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vacation {
    pub enabled: bool,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// First and last day (`YYYY-MM-DD`), when limited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// The moments they start and stop, to the second (UTC, `YYYY-MM-DDTHH:MM:SSZ`, [`moment`]),
    /// when limited: what Exchange and JMAP keep (Outlook schedules from a day and a time, issue
    /// #330), and what's written when set. `from` and `until` are then the days they fall on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<String>,
    /// Exchange and JMAP (issue #330): the server keeps a reply formatted (HTML: bold, links, a
    /// picture) that `text` shows only the words of. Saved with its words unchanged, it's kept as
    /// the server has it; changed, it's written as the text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub formatted: bool,
    /// Exchange: the reply to people outside the organisation, when it isn't the same as `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<String>,
    /// Exchange: who outside the organisation gets a reply: `all` (the default, empty), `known`
    /// (the user's contacts only) or `none`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outside: String,
    /// Exchange and JMAP: the reply as the server keeps it (HTML) when read, and as it's to be
    /// written when set (what the rich editor made of `text`). Unset, `text` is written as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// Exchange: the same for the reply to people outside the organisation, when it has its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_html: Option<String>,
    /// IMAP (Sieve, issue #243): these are the replies another program's filters send (the name
    /// of its script that holds them), not Quatrelle's: shown as they are, and changed in that
    /// program. Never set from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_by: Option<String>,
    /// IMAP (Sieve, issue #243): another program made its filters (this script) the ones that
    /// run, in place of Quatrelle's: Quatrelle's replies and rules on the server don't run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead: Option<String>,
    /// IMAP (Sieve, issues #243 and #330): another program's filters that run with Quatrelle's
    /// (this script, included in ours) send a reply of their own as well, turned on there since.
    /// The server sends one at a time: Pigeonhole then stops the script, sending neither and
    /// running no rule. Never set from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub also: Option<String>,
}

impl Vacation {
    /// The reply to people outside the organisation.
    pub fn external_text(&self) -> &str {
        self.external.as_deref().unwrap_or(&self.text)
    }
}

/// A moment as [`Vacation::starts`] keeps it (`YYYY-MM-DDTHH:MM:SSZ`), in Unix seconds; `None`
/// for anything else.
pub fn moment(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if !s.get(..10).is_some_and(is_day)
        || b.len() != 20
        || b.get(10) != Some(&b'T')
        || b.get(13) != Some(&b':')
        || b.get(16) != Some(&b':')
        || b.get(19) != Some(&b'Z')
    {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z).filter(|x| x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<i64>().ok());
    let (y, mo, d, h, m, sec) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if h > 23 || m > 59 || sec > 59 {
        return None;
    }
    let days = crate::dates::days_from_civil(y, u32::try_from(mo).ok()?, u32::try_from(d).ok()?);
    Some(days * 86_400 + h * 3600 + m * 60 + sec)
}

/// A `YYYY-MM-DD` date that is a real day.
pub fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return false;
    }
    let num = |a: usize, z: usize| s.get(a..z).filter(|x| x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<u32>().ok());
    match (num(0, 4), num(5, 7), num(8, 10)) {
        (Some(y), Some(m), Some(d)) => {
            let days = match m {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
                2 => 28,
                _ => 0,
            };
            y >= 1970 && (1..=days).contains(&d)
        }
        _ => false,
    }
}

/// A time of day as `HH:MM` (what the replies' dialog and `account.setVacation` give), in minutes
/// since midnight; `None` for anything else.
pub fn clock_time(s: &str) -> Option<u32> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() != 5 || b.get(2) != Some(&b':') {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z).filter(|x| x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<u32>().ok());
    let (h, m) = (num(0, 2)?, num(3, 5)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// `HH:MM` for minutes since midnight.
pub fn clock_string(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// The moment (Unix seconds) of local day `day` (`YYYY-MM-DD`) at `minutes` past local midnight,
/// in the clock's zone (summer time as it was on that day); `None` for a day that isn't one. An
/// end at 23:59 is to the last second of the minute, as a whole day's end was always written.
pub fn local_moment(day: &str, minutes: u32, end: bool, clock: &crate::dates::Clock) -> Option<i64> {
    let t = moment(&format!("{}T00:00:00Z", day.trim()))?;
    let secs = i64::from(minutes.min(24 * 60 - 1)) * 60 + i64::from(end && minutes >= 24 * 60 - 1) * 59;
    Some(clock.utc(t.saturating_add(secs)))
}

/// The local day (`YYYY-MM-DD`) and minutes since local midnight of a moment, in the clock's zone.
pub fn local_parts(t: i64, clock: &crate::dates::Clock) -> (String, u32) {
    let local = clock.local(t);
    (crate::dates::day_string(local.div_euclid(86_400)), u32::try_from(local.rem_euclid(86_400) / 60).unwrap_or(0))
}
