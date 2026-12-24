// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done unless it's said otherwise (File › Options): how messages are written and answered. Kept
//! together in the settings under `defaults`, each read alone: one that isn't what it should be
//! starts as it does for everyone, the others are kept.

use super::*;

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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
}

impl Defaults {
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
        let original = |name: &str, forward: bool| text(name).and_then(|c| Original::from_code(c, forward)).unwrap_or_default();
        Defaults {
            font: look.font,
            color: look.color,
            reply: v.get("reply").filter(|r| r.is_object()).map(WritingLook::read),
            reply_original: original("replyOriginal", false),
            forward_original: original("forwardOriginal", true),
            quote_sign: text("quoteSign").and_then(quatrelle_mime::quote_sign).filter(|s| *s != quatrelle_mime::QUOTE_SIGN).map(str::to_string),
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
