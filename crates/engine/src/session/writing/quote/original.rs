// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What becomes of the original in a reply or forward (File › Options › Mail, [`Original`]):
//! under what's written as it always was, further in, marked down its side, attached as it came,
//! or left out. An answer is made with its original in it; what was chosen is then done to it.

use mime::SetOff;
use mime::rich::{self, Style, Styles};

use super::*;
use crate::session::prefs::Original;

/// What an answer does with its original, decided before anything opens.
pub(in crate::session::writing) enum Chosen {
    Included(Original),
    Attached(OutAttachment),
    Left,
}

/// A message attached whole, less what was its writer's alone ([`mime::given_on`]): an `.eml`
/// named by its subject.
pub(in crate::session::writing) fn attached(subject: &str, raw: Vec<u8>) -> OutAttachment {
    let subject = subject.trim();
    let name = format!("{}.eml", if subject.is_empty() { "message" } else { subject });
    OutAttachment::message(name, raw)
}

impl Session {
    /// Whether `file`, one of the files of the message `c`, is the original of the reply it is, attached because
    /// replies attach theirs: the writer attached nothing. Known by its `Message-ID`, so in a draft opened again too.
    pub(in crate::session::writing) fn is_original(&self, c: &Compose, file: &OutAttachment) -> bool {
        let answered = quatrelle_model::thread::norm_id(&c.in_reply_to);
        self.prefs.defaults.original(ReplyMode::Reply) == Original::Attach
            && c.mode != Some(ReplyMode::Forward)
            && file.mime.eq_ignore_ascii_case("message/rfc822")
            && !answered.is_empty()
            && mime::written_message_id(&file.data) == answered
    }

    /// What the answer `a` in `mode` does with its original, as chosen for replies or forwards.
    /// Refused, with nothing opened, when it's to be attached and isn't here whole.
    pub(in crate::session::writing) fn chosen_original(&self, a: &mut Answered, mode: ReplyMode) -> Result<Chosen, CmdError> {
        Ok(match self.prefs.defaults.original(mode) {
            Original::Attach => {
                if a.text_first {
                    self.whole_here()?;
                }
                // As it came, its signature or its encryption on it; a message open apart, its own.
                let raw = self.kept_or_held(&a.key).or_else(|| a.raw.clone()).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
                // Nothing of it goes in the text: its pictures aren't got ready.
                a.raw = None;
                Chosen::Attached(attached(&a.parsed.subject, raw))
            }
            Original::Leave => {
                a.raw = None;
                Chosen::Left
            }
            included => Chosen::Included(included),
        })
    }

    /// Whether an answer in `mode` leaves its original out: what isn't here of it isn't missed.
    pub(in crate::session::writing) fn left_out(&self, mode: ReplyMode) -> bool {
        self.prefs.defaults.original(mode) == Original::Leave
    }

    /// The answer just started, its original as `chosen`.
    pub(in crate::session::writing) fn place_original(&mut self, chosen: Chosen) {
        let sign = self.prefs.defaults.sign().to_string();
        let Some(c) = self.compose.as_mut() else { return };
        match chosen {
            Chosen::Included(Original::Indent) => c.set_original_off(SetOff::Indent, &sign),
            Chosen::Included(Original::Prefix) => c.set_original_off(SetOff::Line, &sign),
            Chosen::Included(_) => {}
            Chosen::Attached(file) => {
                c.leave_original_out();
                c.attachments = vec![file];
            }
            Chosen::Left => c.leave_original_out(),
        }
    }
}

impl Compose {
    /// The original taken out of a reply or forward, its header and its files with it.
    fn leave_original_out(&mut self) {
        self.quote = None;
        self.inline.clear();
        self.attachments.clear();
        let Some(at) = self.original_start() else { return };
        // With the blank lines that stood before it.
        let own: String = self.body.chars().take(at).collect();
        let end = own.trim_end_matches('\n').chars().count();
        rich::splice(&mut self.body, &mut self.styles, end..usize::MAX, "", &Styles::plain(""));
    }

    /// The original of a reply or forward set off. Kept in HTML, its header goes in the box with
    /// it; in the text, its lines are.
    fn set_original_off(&mut self, how: SetOff, sign: &str) {
        self.styles.fit(&self.body);
        let Some(at) = self.original_start() else { return };
        if let Some(q) = self.quote.as_mut() {
            // After the line (an empty paragraph) and its line break: who sent it to whom and when.
            let from = at.saturating_add(1);
            let (header, styles) = rich::slice(&self.body, &self.styles, from..usize::MAX);
            let q = Arc::make_mut(q);
            q.set_off = how;
            q.sign = if sign == mime::QUOTE_SIGN { String::new() } else { sign.to_string() };
            q.put_first(&rich::to_html_in(&format!("{header}\n"), &styles, self.size));
            rich::splice(&mut self.body, &mut self.styles, at..usize::MAX, "", &Styles::plain(""));
            return;
        }
        let line = self.body.chars().take(at).filter(|c| *c == '\n').count();
        if how == SetOff::Indent {
            let n = self.body.chars().count();
            self.styles.relayout(&self.body, at.saturating_add(1)..n, |p| p.indent = p.indent.saturating_add(1));
            return;
        }
        // The sign before each line under the rule, in one go: the original may be long.
        let plain = self.styles.intern(Style::default());
        let mark = format!("{sign} ");
        let mut body = String::with_capacity(self.body.len().saturating_mul(2));
        let mut chars: Vec<u16> = Vec::with_capacity(self.styles.chars.len().saturating_mul(2));
        let mut was = self.styles.chars.iter().copied();
        for (n, text) in self.body.split('\n').enumerate() {
            if n > 0 {
                body.push('\n');
                chars.push(was.next().unwrap_or(plain));
            }
            if n > line {
                let mark = if text.is_empty() { sign } else { mark.as_str() };
                body.push_str(mark);
                chars.extend(std::iter::repeat_n(plain, mark.chars().count()));
            }
            body.push_str(text);
            chars.extend(was.by_ref().take(text.chars().count()));
        }
        self.body = body;
        self.styles.chars = chars;
        self.styles.fit(&self.body);
    }
}
