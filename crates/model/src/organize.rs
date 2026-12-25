// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Organising mail: categories (colour-coded keywords), inbox rules, snoozing, and the
//! Focused/Other split of the Inbox. Pure data and matching: the engine applies them.

use serde::{Deserialize, Serialize};

use crate::dates::{Clock, civil_from_days};
use crate::{Summary, keyword_for};

pub mod edited_subjects;
pub mod rule;
pub mod rulewatch;
pub mod sent_follow_up;

pub use rule::*;

/// A category: a name and colour shown on messages, stored on the server as a keyword so other
/// clients (and other computers) see it too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    pub keyword: String,
    /// An index into the UI's category palette.
    #[serde(default)]
    pub color: u8,
}

impl Category {
    pub fn new(name: &str, color: u8) -> Category {
        Category { name: name.trim().to_string(), keyword: keyword_for(name), color }
    }

    /// Whether a message carries it: by its keyword, or by its name as Exchange keeps it (read
    /// back as [`keyword_for`] the name: `Important` is `$label1` here, `important` there).
    pub fn marks(&self, f: &crate::Flags) -> bool {
        !f.keywords.is_empty() && (f.has(&self.keyword) || f.has(&keyword_for(&self.name)))
    }
}

/// The longest name of a category, in characters (as Outlook's).
const CATEGORY_CHARS: usize = 255;

/// A category's name as a server or a message says it, fit to be shown: one line, not too long,
/// with nothing that turns the text around it (bidi embeddings, overrides, isolates). `None`
/// otherwise: changed to fit, it would name another category.
pub fn category_name(said: &str) -> Option<&str> {
    let name = said.trim();
    let turns = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}');
    let fits = !name.is_empty() && name.chars().nth(CATEGORY_CHARS).is_none() && !name.chars().any(|c| c.is_control() || turns(c));
    fits.then_some(name)
}

/// The colours a category can have: Quatrelle's first eight, then the rest of Outlook's 25, so
/// a category made in Outlook keeps its colour here.
pub const CATEGORY_COLORS: u8 = 26;

/// Quatrelle's colour for an Outlook category colour, as Exchange's master category list numbers
/// them (MS-OXOCFG: 0 red, 1 orange, 2 peach, 3 yellow, 4 green, 5 teal, 6 olive, 7 blue,
/// 8 purple, 9 maroon, 10 steel, 11 dark steel, 12 gray, 13 dark gray, 14 black, then 15 to 24
/// the dark red to dark maroon); `None` for none (-1) or one unknown.
pub fn outlook_color(preset: i32) -> Option<u8> {
    const COLORS: [u8; 25] = [0, 1, 8, 5, 2, 6, 9, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25];
    usize::try_from(preset).ok().and_then(|i| COLORS.get(i)).copied()
}

/// What only this computer keeps of an account's mail, which an export to an Outlook data file
/// writes beside each message: when flagged messages are due and completed ones were done
/// (local days, by [`Summary::follow_up_id`]), and the categories' names (a message keeps a
/// category by its keyword).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMarks {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub due: std::collections::BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub done: std::collections::BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
}

impl Summary {
    /// What a follow-up date is kept under: the Message-ID, or (without one) the message's place.
    pub fn follow_up_id(&self) -> String {
        if self.message_id.trim().is_empty() { self.key.to_id() } else { self.message_id.trim().to_string() }
    }
}

/// The categories a new profile starts with. Their keywords are the ones Thunderbird uses for its
/// five default tags, so tags made there show here and back.
pub fn default_categories() -> Vec<Category> {
    [("Important", "$label1", 0), ("Work", "$label2", 1), ("Personal", "$label3", 2), ("To do", "$label4", 3), ("Later", "$label5", 4)]
        .into_iter()
        .map(|(n, k, c)| Category { name: n.into(), keyword: k.into(), color: c })
        .collect()
}

/// A rule Quatrelle didn't make but the account's server runs (Outlook's own, the server's web
/// page, a Sieve script the user wrote): listed as it is, never changed from here — whoever made
/// it owns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignRule {
    pub account: String,
    /// The id the server knows it by: what turns it off or removes it there.
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Quatrelle knows every condition and action of it, so it can run it here.
    pub runnable: bool,
    /// The rule in Quatrelle's terms, when it can be run here.
    pub rule: Option<Rule>,
    /// What it does, as parts the interface says in its own language (the server's own words
    /// where Quatrelle has none are values in them, cleaned).
    #[serde(default)]
    pub summary: RuleSummary,
}

/// What a foreign rule does, as parts: `when` is the test, `then` the actions in their order,
/// `stop` whether the script `stop`s after them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSummary {
    pub when: RulePart,
    pub then: Vec<RulePart>,
    pub stop: bool,
}

/// One part of what a foreign rule does, as the interface can say it in its own language. The
/// script's own words (a subject, a folder's name, a header's name, an unknown command) are
/// values, cleaned of what would only spoof the text shown — they aren't labels.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
// Not externally tagged on purpose: an internally tagged enum whose variants nest (Not, All,
// Any) makes serde's derives recurse without end in the trait solver (E0275) once a test
// serializes one to a Vec<u8>.
#[serde(rename_all = "camelCase")]
pub enum RulePart {
    /// An `if` with no test: every message.
    #[default]
    EveryMessage,
    /// The `else` block: otherwise.
    Otherwise,
    /// A `not` around another part.
    Not(Box<RulePart>),
    /// `allof`: every part of it.
    All(Vec<RulePart>),
    /// `anyof`: any part of it.
    Any(Vec<RulePart>),
    /// A `header :contains` test Quatrelle can say: the field, the values it looks for, and
    /// whether they were written as a list (a list is "one of these", even with one value).
    Field { field: HeaderField, values: Vec<String>, list: bool },
    /// A `header` test Quatrelle can't say: its fields and values as the script wrote them.
    Header { fields: Vec<String>, values: Vec<String>, list: bool },
    /// A word of the script the parser doesn't know (a command of an extension, a bare atom);
    /// empty when there was no test at all.
    Word(String),
    /// `fileinto` a mailbox.
    FileInto(String),
    /// `fileinto` with a tag (`:copy`…) Quatrelle can't do.
    FileIntoTagged(String),
    /// `addflag "\\Seen"`: mark as read.
    MarkRead,
    /// `addflag "\\Flagged"`: flag.
    Flag,
    /// `addflag` the pinned keyword: pin.
    Pin,
    /// `addflag` one of the account's category keywords.
    Categorise(String),
    /// `addflag` some other keyword.
    AddFlag(String),
    /// `discard`: delete.
    Delete,
    /// The message has an attachment.
    HasAttachment,
    /// A rule the server runs that gave no words for it.
    Unsaid,
    /// A test as Quatrelle's own rules have it.
    Test(Condition),
    /// What a rule does, as Quatrelle's own rules do it.
    Does(RuleAction),
    /// Except when any of these holds.
    Except(Vec<RulePart>),
}

/// Which header(s) a `header` test looks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeaderField {
    From,
    To,
    Subject,
    AnyText,
}

/// A snoozed message: it waits in the Snoozed folder and comes back to `back_to` at `until`.
/// Found again by Message-ID, since moving gives it a new UID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snooze {
    pub account: String,
    pub message_id: String,
    /// The Snoozed folder's path.
    pub folder: String,
    pub back_to: String,
    pub until: i64,
    #[serde(default)]
    pub subject: String,
}

/// Snooze choices, as the menu offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeUntil {
    /// In three hours.
    LaterToday,
    /// 8:00 tomorrow.
    Tomorrow,
    /// 8:00 next Saturday.
    Weekend,
    /// 8:00 next Monday.
    NextWeek,
}

impl SnoozeUntil {
    pub const ALL: [SnoozeUntil; 4] = [SnoozeUntil::LaterToday, SnoozeUntil::Tomorrow, SnoozeUntil::Weekend, SnoozeUntil::NextWeek];

    pub fn code(self) -> &'static str {
        match self {
            SnoozeUntil::LaterToday => "later",
            SnoozeUntil::Tomorrow => "tomorrow",
            SnoozeUntil::Weekend => "weekend",
            SnoozeUntil::NextWeek => "nextWeek",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SnoozeUntil::LaterToday => "Later today",
            SnoozeUntil::Tomorrow => "Tomorrow",
            SnoozeUntil::Weekend => "This weekend",
            SnoozeUntil::NextWeek => "Next week",
        }
    }

    pub fn from_code(s: &str) -> Option<SnoozeUntil> {
        SnoozeUntil::ALL.into_iter().find(|p| p.code().eq_ignore_ascii_case(s))
    }

    /// When, in Unix seconds, for a user at `clock` (local time).
    pub fn at(self, clock: &Clock) -> i64 {
        let day = clock.local(clock.now).div_euclid(86_400);
        // A clock at the ends of time (a damaged one) stays there rather than overflowing.
        let morning = |days_on: i64| clock.utc(day.saturating_add(days_on).saturating_mul(86_400).saturating_add(8 * 3600));
        // 1970-01-01 was a Thursday: 0 = Monday … 6 = Sunday.
        let weekday = (day + 3).rem_euclid(7);
        match self {
            SnoozeUntil::LaterToday => {
                let t = clock.now.saturating_add(3 * 3600);
                // The next whole hour.
                t.saturating_add((3600 - t.rem_euclid(3600)).rem_euclid(3600))
            }
            SnoozeUntil::Tomorrow => morning(1),
            SnoozeUntil::Weekend => morning(if weekday < 5 { 5 - weekday } else { 7 - weekday + 5 }),
            SnoozeUntil::NextWeek => morning(7 - weekday),
        }
    }
}

/// The calendar date of a day number (for tests and labels).
pub fn date_of(day: i64) -> (i64, u32, u32) {
    civil_from_days(day)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snooze_times_are_local() {
        // Wednesday 2026-10-14 15:20 UTC, in UTC+2 (17:20 local).
        let clock = Clock::new(1_791_991_200 + 20 * 60, 7200);
        let local_day = |t: i64| date_of((t + 7200).div_euclid(86_400));
        let local_hour = |t: i64| (t + 7200).rem_euclid(86_400) / 3600;
        let later = SnoozeUntil::LaterToday.at(&clock);
        assert!(later > clock.now + 3 * 3600 - 1 && later % 3600 == 0);
        let t = SnoozeUntil::Tomorrow.at(&clock);
        assert_eq!((local_day(t), local_hour(t)), ((2026, 10, 15), 8));
        let w = SnoozeUntil::Weekend.at(&clock);
        assert_eq!((local_day(w), local_hour(w)), ((2026, 10, 17), 8), "Saturday");
        let n = SnoozeUntil::NextWeek.at(&clock);
        assert_eq!((local_day(n), local_hour(n)), ((2026, 10, 19), 8), "Monday");
        // On a Sunday, "this weekend" is next Saturday and "next week" is tomorrow.
        let sunday = Clock::new(1_792_324_800, 0); // 2026-10-18 12:00 UTC
        assert_eq!(date_of(sunday.now.div_euclid(86_400)), (2026, 10, 18));
        assert_eq!(date_of(SnoozeUntil::NextWeek.at(&sunday).div_euclid(86_400)), (2026, 10, 19));
        assert_eq!(date_of(SnoozeUntil::Weekend.at(&sunday).div_euclid(86_400)), (2026, 10, 24));
        assert_eq!(SnoozeUntil::from_code("NEXTWEEK"), Some(SnoozeUntil::NextWeek));
    }

    /// A clock at either end of time (a damaged one) gives a time, not an overflow.
    #[test]
    fn snoozing_at_the_ends_of_time() {
        for now in [i64::MAX - 5, i64::MIN + 5] {
            let clock = Clock::new(now, 0);
            for s in [SnoozeUntil::LaterToday, SnoozeUntil::Tomorrow, SnoozeUntil::Weekend, SnoozeUntil::NextWeek] {
                let _ = s.at(&clock);
            }
        }
        assert_eq!(SnoozeUntil::LaterToday.at(&Clock::new(i64::MAX - 5, 0)), i64::MAX);
    }

    #[test]
    fn default_categories_use_shared_keywords() {
        let c = default_categories();
        assert_eq!(c[0].keyword, "$label1");
        assert_eq!(Category::new(" Clients ", 6), Category { name: "Clients".into(), keyword: "clients".into(), color: 6 });
    }
}
