// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The look what's written has unless it's given another (File › Options › Mail): a size, a
//! typeface and a colour, one for new messages and one for replies and forwards, as Outlook's
//! Stationery and Fonts. The size is the whole message's ([`Compose::size`]); the typeface and the
//! colour are the writer's own words' ([`Compose::typed`]): the signature, the original's header
//! and the original keep theirs.

use mime::rich::{self, Style, Styles};

use super::*;

/// The longest name of a typeface kept, in characters.
pub const FONT_NAME_MAX: usize = 64;

/// A look chosen for what's written; what it doesn't say is Quatrelle's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WritingLook {
    /// In points, one of [`rich::SIZES`]; none: [`rich::DEFAULT_SIZE`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

impl WritingLook {
    /// The look of the words typed: its typeface and colour (the size is the message's).
    pub fn style(&self) -> Style {
        Style { font: self.font.clone(), color: self.color, ..Style::default() }
    }

    /// A look as the settings file has it, each part read alone: what isn't a size offered, a
    /// typeface's name or a colour is none.
    pub(crate) fn read(v: &Value) -> WritingLook {
        WritingLook {
            size: rich::font_size(v.get("size").and_then(Value::as_u64).and_then(|z| u8::try_from(z).ok())),
            font: v.get("font").and_then(Value::as_str).and_then(font_name),
            color: v.get("color").and_then(|c| <[u8; 3]>::deserialize(c).ok()),
        }
    }
}

/// A typeface's name, trimmed: letters, digits, spaces, `-` and `_`, [`FONT_NAME_MAX`] characters
/// at most, as it goes into a message; else none.
pub fn font_name(name: &str) -> Option<String> {
    let name = name.trim();
    let fits = !name.is_empty() && name.chars().count() <= FONT_NAME_MAX;
    (fits && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))).then(|| name.to_string())
}

impl Compose {
    /// Styles for `text` as if it were typed in this message ([`Compose::typed`]).
    pub(crate) fn typed_styles(&self, text: &str) -> Styles {
        let mut styles = Styles::plain(text);
        if self.typed != Style::default() {
            styles.restyle(text, 0..text.chars().count(), |_| self.typed.clone());
        }
        styles
    }

    /// Give the writer's part of the text the look of what's typed in it: all of it but its
    /// signature and the original under its line; what a stretch says of its own look stays.
    pub(crate) fn dress(&mut self) {
        if self.typed == Style::default() {
            return;
        }
        self.styles.fit(&self.body);
        let end = self.original_start().unwrap_or_else(|| self.body.chars().count());
        let signed = (!self.signature.is_empty())
            .then(|| self.body.rfind(&self.signature))
            .flatten()
            .and_then(|b| self.body.get(..b))
            .map(|before| before.chars().count())
            .map(|from| from..from.saturating_add(self.signature.chars().count()));
        let typed = self.typed.clone();
        // Code stays in its own face, a link in its own colour.
        let dressed = |s: &Style| Style {
            font: s.font.clone().or_else(|| typed.font.clone().filter(|_| !s.mono)),
            color: s.color.or(typed.color.filter(|_| s.link.is_none())),
            ..s.clone()
        };
        match signed.filter(|s| s.start < end) {
            Some(sig) => {
                self.styles.restyle(&self.body, 0..sig.start, dressed);
                self.styles.restyle(&self.body, sig.end.min(end)..end, dressed);
            }
            None => self.styles.restyle(&self.body, 0..end, dressed),
        }
    }

    /// Where the original starts in the text of a reply or forward, in characters: the line over
    /// it. None in a new message (a line across one is the writer's), or without an original in
    /// the text.
    pub(crate) fn original_start(&self) -> Option<usize> {
        self.mode?;
        let mut at = 0usize;
        for (n, line) in self.body.split('\n').enumerate() {
            if self.styles.para(n).rule {
                return Some(at);
            }
            at = at.saturating_add(line.chars().count()).saturating_add(1);
        }
        None
    }
}

impl Session {
    /// The message just started, its writer's part given the look chosen for it ([`Compose::dress`]).
    pub(in crate::session::writing) fn dress_compose(&mut self) {
        if let Some(c) = self.compose.as_mut() {
            c.dress();
        }
    }
}
