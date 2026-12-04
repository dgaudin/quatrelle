// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! My templates (upstream issue #327): pieces of text with a title, formatted as the message
//! editor formats them, to put into a message being written. What a template holds, and the
//! person's list of them read from its file as hostile: at most [`TEMPLATES_MAX`] (the rest
//! passed over unread), each title once, on one line of at most [`TEMPLATE_TITLE_MAX`]
//! characters with no control characters, each text at most [`TEMPLATE_TEXT_MAX`] characters and
//! each HTML at most [`TEMPLATE_HTML_MAX`] bytes. A template brings nothing from the web: its
//! HTML is read into text and look as a signature's is, and its pictures are left out.

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::{PICTURE, Styles, retain, slice, to_html};

/// The most templates kept, the longest title, and the longest text and HTML: far past any piece
/// of text kept to reuse (a page of legal text is some 4,000 characters).
pub const TEMPLATES_MAX: usize = 500;
pub const TEMPLATE_TITLE_MAX: usize = 200;
pub const TEMPLATE_TEXT_MAX: usize = 100_000;
pub const TEMPLATE_HTML_MAX: usize = 1 << 20;

/// Two templates' titles that are the same whatever their case.
pub fn same_title(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A template: its title, its text, and its look as HTML when it has one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Template {
    pub title: String,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub html: String,
}

impl Template {
    /// A template from its title and its text with its look (`styles`; plain when it has none),
    /// pictures and the editor's own marks left out; `None` with no title or no text.
    pub fn new(title: &str, text: &str, styles: &Styles) -> Option<Template> {
        let title = template_title(title)?;
        let (text, mut styles) = kept_text(text, styles);
        if text.trim().is_empty() {
            return None;
        }
        styles.fit(&text);
        let html = if styles.is_plain() { String::new() } else { to_html(&text, &styles) };
        Some(Template { title, text, html })
    }

    /// Its text and look, to put into a message: from its HTML when it has one (read as a
    /// signature's is, every picture left out), else its text as it is.
    pub fn parts(&self) -> (String, Styles) {
        if !self.html.trim().is_empty() && self.html.len() <= TEMPLATE_HTML_MAX {
            let (text, styles) = crate::signature_html(&self.html);
            let (text, mut styles) = kept_text(&text, &styles);
            if !text.trim().is_empty() {
                styles.fit(&text);
                return (text, styles);
            }
        }
        let text = plain_text(&self.text);
        let styles = Styles::plain(&text);
        (text, styles)
    }

    /// The template as read from a file, if it can be one: a title on one line, some text, each
    /// kept to its length.
    pub fn sound(self) -> Option<Template> {
        let title = template_title(&self.title)?;
        let text = plain_text(&self.text);
        let html = if self.html.len() > TEMPLATE_HTML_MAX { String::new() } else { self.html };
        if text.trim().is_empty() && html.trim().is_empty() {
            return None;
        }
        Some(Template { title, text, html })
    }
}

/// A title as kept: on one line, trimmed, without control characters or the ones that turn the
/// text's direction around what follows (a title is shown in a menu among others), at most
/// [`TEMPLATE_TITLE_MAX`] characters; `None` when that leaves nothing.
pub fn template_title(title: &str) -> Option<String> {
    let one: Vec<&str> = title.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect();
    let one: String = one.join(" ").chars().filter(|c| !c.is_control() && !turns_direction(*c)).take(TEMPLATE_TITLE_MAX).collect();
    let one = one.trim().to_string();
    (!one.is_empty()).then_some(one)
}

/// The characters that embed, override or isolate a direction up to their end (a right-to-left
/// title is its letters, which stay).
fn turns_direction(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Whether `c` stays in a template's text: not a picture, nor one of the marks the editor and
/// the HTML reader keep for themselves (the signature's place, a rule, a heading), nor a control
/// character other than a line break or a tab.
fn kept_char(c: char) -> bool {
    c != PICTURE && !('\u{E000}'..='\u{E06F}').contains(&c) && (!c.is_control() || c == '\n' || c == '\t')
}

/// A text read from a file, as kept: its lines broken by `\n` alone, without what [`kept_char`]
/// leaves out, at most [`TEMPLATE_TEXT_MAX`] characters, no blank end.
fn plain_text(text: &str) -> String {
    let text: String =
        text.replace("\r\n", "\n").chars().map(|c| if c == '\r' { '\n' } else { c }).filter(|c| kept_char(*c)).take(TEMPLATE_TEXT_MAX).collect();
    text.trim_end().to_string()
}

/// `text` and its `styles` as a template keeps them: without the characters [`kept_char`] leaves
/// out (a picture with what it stands for), in one pass; at most [`TEMPLATE_TEXT_MAX`]
/// characters, no blank end, no picture left in the look.
fn kept_text(text: &str, styles: &Styles) -> (String, Styles) {
    let (mut text, mut styles) = (text.to_string(), styles.clone());
    retain(&mut text, &mut styles, |c, _| kept_char(c));
    for s in &mut styles.palette {
        (s.picture, s.picture_width) = (None, None);
    }
    let taken: String = text.chars().take(TEMPLATE_TEXT_MAX).collect();
    let n = taken.trim_end().chars().count();
    let (text, mut styles) = slice(&text, &styles, 0..n);
    styles.fit(&text);
    (text, styles)
}

/// The templates as read from the file: those that can be ones, at most [`TEMPLATES_MAX`], each
/// title once; the rest passed over unread, so a file of a million empty ones takes no more.
#[derive(Debug, Default)]
pub struct ReadTemplates(pub Vec<Template>);

impl<'de> Deserialize<'de> for ReadTemplates {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = ReadTemplates;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of templates")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ReadTemplates, A::Error> {
                let mut out: Vec<Template> = Vec::new();
                while out.len() < TEMPLATES_MAX {
                    let Some(t) = seq.next_element::<Template>()? else { return Ok(ReadTemplates(out)) };
                    if let Some(t) = t.sound().filter(|t| !out.iter().any(|o| same_title(&o.title, &t.title))) {
                        out.push(t);
                    }
                }
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(ReadTemplates(out))
            }
        }
        d.deserialize_seq(List)
    }
}
