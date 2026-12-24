// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done unless it's said otherwise (File › Options): the look of what's written
//! ([`WritingLook`]). Kept together in the settings under `defaults`, each read alone: one that isn't
//! what it should be starts as it does for everyone, the others are kept.

use super::*;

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
}

impl Defaults {
    /// Whether nothing was chosen (it isn't saved then).
    pub(super) fn is_first(&self) -> bool {
        *self == Defaults::default()
    }

    fn read(v: &Value) -> Defaults {
        let look = WritingLook::read(v);
        Defaults { font: look.font, color: look.color, reply: v.get("reply").filter(|r| r.is_object()).map(WritingLook::read) }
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
