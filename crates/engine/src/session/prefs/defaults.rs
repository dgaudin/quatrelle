// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done unless it's said otherwise (File › Options): how messages are written and answered,
//! the reminders of new events, how Quatrelle opens and quits, the calendar's second time zone. Kept
//! together in the settings under `defaults`, each read alone: one that isn't what it should be
//! starts as it does for everyone, the others are kept.

use quatrelle_model::ical::REMINDER_MAX_MINUTES;

use super::*;

/// The reminders of new events unless others are chosen, in minutes before the start, as Outlook
/// sets them: an appointment's, and one that lasts all day's (18 hours: at six the evening before).
pub const REMINDER: i64 = 15;
pub const ALL_DAY_REMINDER: i64 = 18 * 60;

/// What becomes of the original in a reply or forward, as Outlook's options have it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Original {
    /// Under what's written, after who sent it to whom and when.
    #[default]
    Include,
    /// The same, further in.
    Indent,
    /// The same, marked down its side: a line in HTML, a sign before each line in plain text.
    Prefix,
    /// Attached, whole and as it came; nothing of it in the text.
    Attach,
    /// Left out (a reply only: a forward goes with what it forwards).
    Leave,
}

impl Original {
    /// The choices for a reply; a forward has all but the last.
    pub const ALL: [Original; 5] = [Original::Include, Original::Indent, Original::Prefix, Original::Attach, Original::Leave];
    pub const FORWARDED: [Original; 4] = [Original::Include, Original::Indent, Original::Prefix, Original::Attach];

    pub fn code(self) -> &'static str {
        match self {
            Original::Include => "include",
            Original::Indent => "indent",
            Original::Prefix => "prefix",
            Original::Attach => "attach",
            Original::Leave => "leave",
        }
    }

    /// The choice `code` names for a reply, or (`forward`) a forward.
    pub fn from_code(code: &str, forward: bool) -> Option<Original> {
        let offered = if forward { &Original::FORWARDED[..] } else { &Original::ALL[..] };
        offered.iter().copied().find(|o| o.code() == code)
    }
}

/// The defaults chosen ([`Prefs::defaults`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Defaults {
    /// The typeface and the colour new messages are written in (their size is
    /// [`Prefs::compose_size`], kept where older versions read it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// The look of replies and forwards when it's their own; none: that of new messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<WritingLook>,
    /// What becomes of the original in a reply, and in a forward.
    pub reply_original: Original,
    pub forward_original: Original,
    /// The sign before each line of an original in plain text ([`Defaults::sign`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote_sign: Option<String>,
    /// The reminder of a new appointment, and of a new event that lasts all day, in minutes before
    /// it starts; none: without one.
    pub reminder: Option<i64>,
    pub all_day_reminder: Option<i64>,
    /// As Quatrelle quits, it asks whether to delete for good what Deleted Items holds.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub empty_deleted: bool,
    /// The folder shown as Quatrelle opens, and the one last shown (kept while it's the start).
    #[serde(skip_serializing_if = "StartAt::is_inbox")]
    pub start: StartAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_view: Option<View>,
    /// The second time zone in the calendar's Day and Week views.
    #[serde(skip_serializing_if = "SecondZone::is_none")]
    pub second_zone: SecondZone,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            font: None,
            color: None,
            reply: None,
            reply_original: Original::default(),
            forward_original: Original::default(),
            quote_sign: None,
            reminder: Some(REMINDER),
            all_day_reminder: Some(ALL_DAY_REMINDER),
            empty_deleted: false,
            start: StartAt::Inbox,
            last_view: None,
            second_zone: SecondZone::default(),
        }
    }
}

impl Defaults {
    /// The reminder of a new event, one that lasts all day or not.
    pub fn reminder_for(&self, all_day: bool) -> Option<i64> {
        if all_day { self.all_day_reminder } else { self.reminder }
    }

    /// The sign put before each line of an original in plain text: the one chosen, or `>`.
    pub fn sign(&self) -> &str {
        self.quote_sign.as_deref().unwrap_or(quatrelle_mime::QUOTE_SIGN)
    }

    /// What becomes of the original in an answer of `mode`.
    pub fn original(&self, mode: ReplyMode) -> Original {
        if mode == ReplyMode::Forward { self.forward_original } else { self.reply_original }
    }

    /// Whether nothing was chosen (it isn't saved then).
    pub(super) fn is_first(&self) -> bool {
        *self == Defaults::default()
    }

    fn read(v: &Value) -> Defaults {
        let look = WritingLook::read(v);
        let text = |name: &str| v.get(name).and_then(Value::as_str);
        let first = Defaults::default();
        // Null is no reminder; what isn't one, the first.
        let reminder = |name: &str, first: Option<i64>| match v.get(name) {
            Some(Value::Null) => None,
            m => m.and_then(Value::as_i64).filter(|m| (0..=REMINDER_MAX_MINUTES).contains(m)).or(first),
        };
        let original = |name: &str, forward: bool| text(name).and_then(|c| Original::from_code(c, forward)).unwrap_or_default();
        Defaults {
            font: look.font,
            color: look.color,
            reply: v.get("reply").filter(|r| r.is_object()).map(WritingLook::read),
            reply_original: original("replyOriginal", false),
            forward_original: original("forwardOriginal", true),
            quote_sign: text("quoteSign").and_then(quatrelle_mime::quote_sign).filter(|s| *s != quatrelle_mime::QUOTE_SIGN).map(str::to_string),
            reminder: reminder("reminder", first.reminder),
            all_day_reminder: reminder("allDayReminder", first.all_day_reminder),
            // Only a plain yes turns it on.
            empty_deleted: v.get("emptyDeleted") == Some(&Value::Bool(true)),
            start: StartAt::read(v.get("start")),
            last_view: start::read_view(v.get("lastView")),
            second_zone: SecondZone::read(v.get("secondZone")),
        }
    }
}

/// The defaults as the settings file has them, each read alone.
pub(super) fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Defaults, D::Error> {
    Ok(Defaults::read(&Value::deserialize(d)?))
}

impl Prefs {
    /// The look of new messages, or (`reply`) of replies and forwards.
    pub fn writing_look(&self, reply: bool) -> WritingLook {
        match self.defaults.reply.as_ref().filter(|_| reply) {
            Some(look) => look.clone(),
            None => WritingLook { size: self.compose_size, font: self.defaults.font.clone(), color: self.defaults.color },
        }
    }
}
