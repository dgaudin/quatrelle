// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Named signatures: one list for every account, each a name and a signature as its editor or
//! its HTML makes it. What one holds, and the list read from its file (`signatures.json`) as
//! hostile: at most [`SIGNATURES_MAX`] (the rest passed over unread), each name once, on one
//! line of at most [`SIGNATURE_NAME_MAX`] characters with none that hides or turns what follows
//! it in a menu, each text, HTML and picture kept to its size, the HTML cleaned again and only
//! pictures among the pictures. Where one stands in a message is [`place`]'s.

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::template::template_title;
use super::{PICTURE, Styles, retain, slice};
use crate::InlinePicture;

mod place;
pub use place::{place, placed, stands};

/// The most signatures kept, and the longest name.
pub const SIGNATURES_MAX: usize = 500;
pub const SIGNATURE_NAME_MAX: usize = 100;
/// The longest text of one and the longest HTML (bytes), as kept: past what the commands take
/// (10,000 characters, 200,000 characters before its style sheets are written into its tags).
pub const SIGNATURE_TEXT_MAX: usize = 50_000;
pub const SIGNATURE_HTML_MAX: usize = 2 << 20;
/// The most pictures one keeps, and the largest (bytes): the ones its editor takes, or a few
/// from the web for one written in HTML, 512 KB each at most.
pub const SIGNATURE_PICTURES_MAX: usize = 16;
pub const SIGNATURE_PICTURE_BYTES: usize = 512 * 1024;
/// Most different looks in one (its styles' palette).
const LOOKS_MAX: usize = 1000;

/// A signature and its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NamedSignature {
    /// What the accounts name it by: kept when it's renamed.
    pub id: String,
    pub name: String,
    /// Its words, a [`PICTURE`] where a picture stands (for one written in HTML, what its HTML
    /// reads as).
    pub text: String,
    /// How they look.
    #[serde(skip_serializing_if = "Styles::is_plain")]
    pub styles: Styles,
    /// Written in HTML (cleaned): sent as it is. Empty for one made in the editor.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub raw_html: String,
    /// The pictures its text or its HTML names (`cid:`).
    #[serde(skip_serializing_if = "Vec::is_empty", with = "pictures")]
    pub pictures: Vec<InlinePicture>,
}

impl NamedSignature {
    /// Written in HTML, sent as it was written.
    pub fn is_html(&self) -> bool {
        !self.raw_html.trim().is_empty()
    }

    /// Its words alone, to tell it in a list: no pictures, nor the lines a table laid out as
    /// text is drawn with, nor empty lines.
    pub fn words(&self) -> String {
        let words = |l: &str| {
            let l: String = l.chars().map(|c| if c == PICTURE || ('\u{2500}'..='\u{257F}').contains(&c) { ' ' } else { c }).collect();
            l.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        self.text.lines().map(words).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// Whether both say and show the same, whatever they're called.
    pub fn same_content(&self, other: &NamedSignature) -> bool {
        let look = |s: &NamedSignature| {
            let mut styles = s.styles.clone();
            styles.fit(&s.text);
            styles
        };
        if self.text != other.text || self.raw_html != other.raw_html || self.pictures != other.pictures {
            return false;
        }
        // An HTML one looks as its HTML says.
        if self.is_html() {
            return true;
        }
        let (a, b) = (look(self), look(other));
        a.paras == b.paras && (0..a.chars.len()).all(|i| a.style(i) == b.style(i))
    }

    /// The signature as it can be kept, read from a file or made from what a command was given:
    /// a name on one line and some words, each part within its bounds; `None` when it can't be one.
    pub fn sound(self) -> Option<NamedSignature> {
        let name = signature_name(&self.name)?;
        let id = if sound_id(&self.id) { self.id } else { String::new() };
        let mut raw_html = String::new();
        if !self.raw_html.trim().is_empty() && self.raw_html.len() <= SIGNATURE_HTML_MAX {
            raw_html = crate::layout::clean_html(&self.raw_html);
        }
        let (mut text, mut styles) = (self.text, self.styles);
        styles.palette.truncate(LOOKS_MAX);
        styles.fit(&text);
        if !raw_html.trim().is_empty() {
            // Its words are what the HTML reads as; the ones kept with it, should that fail.
            let (read, look) = crate::signature_html(&raw_html);
            if !read.trim().is_empty() {
                (text, styles) = (read, look);
            }
        }
        retain(&mut text, &mut styles, |c, _| kept_char(c));
        let words: String = text.chars().take(SIGNATURE_TEXT_MAX).collect();
        let n = words.trim_end().chars().count();
        let (text, mut styles) = slice(&text, &styles, 0..n);
        styles.fit(&text);
        if text.trim().is_empty() {
            return None;
        }
        let named = super::pictures(&text, &styles);
        let mut pictures: Vec<InlinePicture> = Vec::new();
        for p in self.pictures {
            let shown = named.contains(&p.cid) || raw_html.contains(&format!("cid:{}", p.cid));
            let sound = !p.cid.is_empty() && p.mime.starts_with("image/") && p.data.len() <= SIGNATURE_PICTURE_BYTES;
            if shown && sound && pictures.len() < SIGNATURE_PICTURES_MAX && !pictures.iter().any(|q| q.cid == p.cid) {
                pictures.push(p);
            }
        }
        Some(NamedSignature { id, name, text, styles, raw_html, pictures })
    }
}

/// Two signatures' names that are the same whatever their case.
pub fn same_signature_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A name as kept: on one line, trimmed, without control characters, the ones that turn the
/// text's direction around what follows (it's shown in a menu among others) nor the ones that
/// show nothing (the joiners, which emoji and some scripts need, stay), at most [`SIGNATURE_NAME_MAX`] characters;
/// `None` when that leaves nothing.
pub fn signature_name(name: &str) -> Option<String> {
    let seen: String = name.chars().filter(|c| !matches!(c, '\u{200B}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}')).collect();
    let one: String = template_title(&seen)?.chars().take(SIGNATURE_NAME_MAX).collect();
    let one = one.trim().to_string();
    (!one.is_empty()).then_some(one)
}

/// `wanted` when no name in `taken` is it, else `wanted (2)`, `(3)`…
pub fn free_name(wanted: &str, taken: &[&str]) -> String {
    let is_taken = |n: &str| taken.iter().any(|t| same_signature_name(t, n));
    if !is_taken(wanted) {
        return wanted.to_string();
    }
    let mut n = 2usize;
    loop {
        let tail = format!(" ({n})");
        let head: String = wanted.chars().take(SIGNATURE_NAME_MAX.saturating_sub(tail.chars().count())).collect();
        let name = format!("{}{tail}", head.trim_end());
        // As many tries as there are names, and one more, always finds one.
        if !is_taken(&name) || n > taken.len().saturating_add(2) {
            return name;
        }
        n = n.saturating_add(1);
    }
}

/// An id the accounts can name: short, letters and digits alone.
pub fn sound_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether `c` stays in a signature's words: not one of the marks the editor and the HTML reader
/// keep for themselves (where a signature stands, a rule, a heading), nor a control character
/// other than a line break or a tab.
fn kept_char(c: char) -> bool {
    c == PICTURE || (!('\u{E000}'..='\u{E06F}').contains(&c) && (!c.is_control() || c == '\n' || c == '\t'))
}

/// The signatures as read from the file: those that can be ones, at most [`SIGNATURES_MAX`], each
/// name and each id once (a second of the same id is one without); the rest passed over unread.
#[derive(Debug, Default)]
pub struct ReadSignatures(pub Vec<NamedSignature>);

impl<'de> Deserialize<'de> for ReadSignatures {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = ReadSignatures;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of signatures")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ReadSignatures, A::Error> {
                let mut out: Vec<NamedSignature> = Vec::new();
                while out.len() < SIGNATURES_MAX {
                    let Some(s) = seq.next_element::<NamedSignature>()? else { return Ok(ReadSignatures(out)) };
                    let Some(mut s) = s.sound() else { continue };
                    let taken: Vec<&str> = out.iter().map(|o| o.name.as_str()).collect();
                    s.name = free_name(&s.name, &taken);
                    if out.iter().any(|o| o.id == s.id) {
                        s.id.clear();
                    }
                    out.push(s);
                }
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(ReadSignatures(out))
            }
        }
        d.deserialize_seq(List)
    }
}

/// A signature's pictures in its file: their bytes in base64 (a list of numbers takes four
/// times their size).
mod pictures {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use crate::InlinePicture;

    #[derive(Serialize, Deserialize, Default)]
    #[serde(default)]
    struct Kept {
        cid: String,
        name: String,
        mime: String,
        data: String,
    }

    pub(super) fn serialize<S: Serializer>(pictures: &[InlinePicture], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(pictures.iter().map(|p| Kept {
            cid: p.cid.clone(),
            name: p.name.clone(),
            mime: p.mime.clone(),
            data: crate::subject::base64(&p.data),
        }))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<InlinePicture>, D::Error> {
        let kept = Vec::<Kept>::deserialize(d)?;
        Ok(kept
            .into_iter()
            .take(super::SIGNATURE_PICTURES_MAX)
            // One that isn't base64 is no picture: it's left out, the signature stays.
            .filter_map(|k| Some(InlinePicture { data: crate::html::base64_decode(&k.data)?, cid: k.cid, name: k.name, mime: k.mime }))
            .collect())
    }
}

#[cfg(test)]
mod tests;
