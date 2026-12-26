// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the files attached to a message say, for search: PDF, Word, Excel, PowerPoint and
//! OpenDocument files, plain text, HTML, RTF, and the messages attached, with their own files.
//! A picture, a file of another kind, a protected or a damaged one gives nothing.
//!
//! Every byte is a stranger's, and it's read without anyone having opened it: how many files, how
//! big, how much text comes out and how long it takes are all bounded, a parser that breaks
//! costs its file alone, and what is enciphered stays so: nothing is deciphered here.

use std::panic::{AssertUnwindSafe, catch_unwind};

use mail_parser::MessageParser;

use super::{Attached, AttachmentKind, attached, is_smime, text_preview_kind};
use crate::html::html_to_plain_max;
use crate::{HTML_MAX, TnefBody, index_doc, rtf_body};

mod pdf;
#[cfg(test)]
pub(crate) mod samples;
#[cfg(test)]
mod tests;

/// The rule [`files_text`] reads by, numbered: raised with any change to what it gives of the same
/// files, so that what was read by the one before is read again.
pub const FILES_RULE: u8 = 1;

/// The biggest message whose files are read, in bytes of its source.
pub const MAX_FILES_SOURCE: usize = 96 << 20;
/// Most files read in one message, those of the messages attached to it included.
const MAX_FILES: usize = 60;
/// Most bytes of one text file read.
const MAX_TEXT_FILE: usize = 8 << 20;
/// Most characters kept of one file, and of all a message's.
const MAX_FILE_CHARS: usize = 400_000;
const MAX_CHARS: usize = 1_000_000;
/// How deep attached messages are followed for their files.
const MAX_DEPTH: usize = 3;
/// Longest name kept, in characters.
const MAX_NAME: usize = 200;

/// One attached file's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileText {
    /// Its name, as the reading pane lists it; a file of an attached message after that message's
    /// (`Minutes.eml › plan.pdf`).
    pub name: String,
    pub text: String,
}

/// What a message's files say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesText {
    /// Those that say something, in the message's order.
    pub files: Vec<FileText>,
    /// It was told to stop before the end: what was read until then.
    pub stopped: bool,
    /// How many files broke their parser, or weren't safe to give it.
    pub broken: u32,
}

/// The text of a message's files. `on` is asked again and again while it goes on (some times a
/// millisecond), and stops it by answering no: whoever calls has the clock.
pub fn files_text(raw: &[u8], on: &mut dyn FnMut() -> bool) -> FilesText {
    let mut r = Reading { files: Vec::new(), chars: MAX_CHARS, seen: 0, stopped: false, broken: 0, on };
    if raw.len() <= MAX_FILES_SOURCE {
        r.message(raw, "", 0);
    }
    FilesText { files: r.files, stopped: r.stopped, broken: r.broken }
}

struct Reading<'a> {
    files: Vec<FileText>,
    /// Characters still to keep.
    chars: usize,
    /// Files looked at so far.
    seen: usize,
    stopped: bool,
    broken: u32,
    on: &'a mut dyn FnMut() -> bool,
}

impl Reading<'_> {
    fn message(&mut self, raw: &[u8], within: &str, depth: usize) {
        let Some(m) = MessageParser::default().parse(raw) else { return };
        for a in attached(&m).0 {
            if self.stopped || self.chars == 0 || self.seen >= MAX_FILES {
                return;
            }
            if !(self.on)() {
                self.stopped = true;
                return;
            }
            // S/MIME's envelope or signature is the message itself, not a file of it.
            if a.part.is_some_and(is_smime) {
                continue;
            }
            self.seen += 1;
            self.file(a, within, depth);
        }
    }

    fn file(&mut self, a: Attached<'_>, within: &str, depth: usize) {
        let short: String = a.info.name.chars().take(MAX_NAME).collect();
        let name = if within.is_empty() { short } else { format!("{within} › {short}") };
        let (mime, file_name) = (a.info.mime.clone(), a.info.name.clone());
        if text_preview_kind(&mime, &file_name) == Some("message") {
            // Its own words, then its files'.
            self.keep(&name, &mut |out| {
                out.push_lines(&index_doc(&a.data).text);
                true
            });
            if depth < MAX_DEPTH {
                self.message(&a.data, &name, depth + 1);
            }
            return;
        }
        // A PDF or an Office file mislabelled as text (or as nothing) goes by its first bytes.
        let bytes: &[u8] = &a.data;
        let head = bytes.get(..bytes.len().min(1024)).unwrap_or_default();
        if head.windows(5).any(|w| w == b"%PDF-") {
            self.keep(&name, &mut |out| pdf::text(bytes, out));
        } else if head.starts_with(b"PK\x03\x04") {
            self.keep(&name, &mut |out| {
                crate::office::text(bytes, out);
                true
            });
        } else if head.starts_with(b"{\\rtf") {
            self.keep(&name, &mut |out| {
                match rtf_body(bytes.get(..bytes.len().min(MAX_TEXT_FILE)).unwrap_or_default()) {
                    TnefBody::Html(h) => out.push_lines(&html_to_plain_max(&h, HTML_MAX)),
                    TnefBody::Text(t) => out.push_lines(&t),
                    TnefBody::None => {}
                }
                true
            });
        } else if a.info.kind() != AttachmentKind::Image && text_preview_kind(&mime, &file_name).is_some() {
            // (A text part comes here in UTF-8, whatever charset it named.)
            let text = as_text(&a.data);
            let text = head_of(&text, MAX_TEXT_FILE);
            let html = mime == "text/html" || file_name.to_ascii_lowercase().ends_with(".html") || file_name.to_ascii_lowercase().ends_with(".htm");
            self.keep(&name, &mut |out| {
                out.push_lines(&if html { html_to_plain_max(text, HTML_MAX) } else { text.to_string() });
                true
            });
        }
    }

    /// One file's text, `read` behind a guard (it says whether the file was sound): one that breaks
    /// its parser keeps what came before, and the others are read all the same.
    fn keep(&mut self, name: &str, read: &mut dyn FnMut(&mut Written<'_>) -> bool) {
        let most = self.chars.min(MAX_FILE_CHARS);
        let mut out = Written::new(most, &mut *self.on);
        let sound = catch_unwind(AssertUnwindSafe(|| read(&mut out))).unwrap_or(false);
        let (stopped, used) = (out.stopped, most.saturating_sub(out.left));
        let text = std::mem::take(&mut out.text);
        self.stopped |= stopped;
        self.broken = self.broken.saturating_add(u32::from(!sound));
        let text = text.trim();
        if !text.is_empty() {
            self.chars = self.chars.saturating_sub(used);
            self.files.push(FileText { name: name.to_string(), text: text.to_string() });
        }
    }
}

/// A text file's bytes as text: UTF-16 by its mark, else UTF-8, else Windows-1252.
fn as_text(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    let units = |of: fn([u8; 2]) -> u16| {
        let body = bytes.get(2..).unwrap_or_default();
        body.as_chunks::<2>().0.iter().map(|c| of(*c)).collect::<Vec<u16>>()
    };
    match bytes {
        [0xff, 0xfe, ..] => String::from_utf16_lossy(&units(u16::from_le_bytes)).into(),
        [0xfe, 0xff, ..] => String::from_utf16_lossy(&units(u16::from_be_bytes)).into(),
        _ => super::parts::utf8_or_1252(bytes),
    }
}

/// The beginning of a text, `max` bytes at most, cut between two letters.
fn head_of(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

/// The text coming out of a file: so many characters at most, spaces and lines put together, and
/// whoever waits asked now and then whether to go on.
pub(crate) struct Written<'a> {
    text: String,
    left: usize,
    stopped: bool,
    /// Steps since `on` was last asked.
    steps: u32,
    on: &'a mut dyn FnMut() -> bool,
}

/// Steps between two questions to whoever waits.
const STEPS: u32 = 256;

impl<'a> Written<'a> {
    fn new(left: usize, on: &'a mut dyn FnMut() -> bool) -> Written<'a> {
        Written { text: String::new(), left, stopped: false, steps: 0, on }
    }

    /// A step of the reading: whether to stop there, enough being written or whoever waits
    /// having had enough.
    pub(crate) fn full(&mut self) -> bool {
        self.steps += 1;
        if self.steps >= STEPS {
            self.steps = 0;
            self.stopped |= !(self.on)();
        }
        self.stopped || self.left == 0
    }

    /// A piece of text on the line being written.
    pub(crate) fn push(&mut self, s: &str) {
        for c in s.chars() {
            if self.left == 0 {
                return;
            }
            match c {
                // A soft hyphen, a zero-width or a direction mark says nothing.
                '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{0}' => {}
                c if c.is_whitespace() || c.is_control() => self.space(),
                c => {
                    self.text.push(c);
                    self.left -= 1;
                }
            }
        }
    }

    /// [`Written::push`], its lines kept.
    fn push_lines(&mut self, s: &str) {
        for l in s.lines() {
            if self.full() {
                return;
            }
            self.push(l);
            self.line();
        }
    }

    pub(crate) fn space(&mut self) {
        self.gap(' ');
    }

    /// The line ends.
    pub(crate) fn line(&mut self) {
        if self.text.ends_with(' ') {
            self.text.pop();
        }
        self.gap('\n');
    }

    fn gap(&mut self, c: char) {
        if self.left > 0 && !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
            self.text.push(c);
            self.left -= 1;
        }
    }
}
