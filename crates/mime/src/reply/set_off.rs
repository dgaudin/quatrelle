// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The original under a reply or forward set off from what's written above it, as Outlook's
//! options do: further in, or marked down its side: by a line in HTML, and in plain text by a
//! sign (`>`) before each line.

use serde::{Deserialize, Serialize};

/// The sign before each line of an original in plain text unless another is chosen (RFC 3676's).
pub const QUOTE_SIGN: &str = ">";

/// How an original kept in HTML is set off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetOff {
    #[default]
    No,
    /// Further in.
    Indent,
    /// A line down its left side.
    Line,
}

/// What opens the box an original set off goes out in: found again as it is when a draft is opened
/// again ([`SetOff::open`]).
const INDENTED: &str = "<blockquote class=\"quatrelle-indented\" style=\"margin:5pt 0 5pt 30pt\">";
const CLOSED: &str = "</blockquote>";
/// The line is a box's of its own inside, written the way Outlook writes its own beside an
/// original: the one of a `blockquote` with no margin didn't show in Outlook (its recipient's
/// window, not a page of Microsoft's, says so; that this one does is supposed). The `blockquote`
/// stays, by which mail apps know what's quoted.
const LINED: &str = "<blockquote class=\"quatrelle-lined\" style=\"margin:5pt 0; border:none; padding:0\">\
                     <div style=\"border:none; border-left:solid #2b579a 1.5pt; padding:0cm 0cm 0cm 6.0pt\">";
const LINED_CLOSED: &str = "</div></blockquote>";
/// The same as 1.15 wrote it: a draft kept then is opened again.
const LINED_BEFORE: &str =
    "<blockquote class=\"quatrelle-lined\" style=\"margin:5pt 0; border:none; border-left:1.5pt solid #2b579a; padding:0 0 0 6pt\">";

impl SetOff {
    pub fn is_no(&self) -> bool {
        *self == SetOff::No
    }

    /// `html` set off so.
    pub fn wrap(self, html: String) -> String {
        match self {
            SetOff::No => html,
            SetOff::Indent => format!("{INDENTED}{html}{CLOSED}"),
            SetOff::Line => format!("{LINED}{html}{LINED_CLOSED}"),
        }
    }

    /// HTML as [`SetOff::wrap`] wrote it: how it was set off, and what was.
    pub fn open(html: &str) -> (SetOff, &str) {
        let html = html.trim();
        let boxes = [(SetOff::Indent, INDENTED, CLOSED), (SetOff::Line, LINED, LINED_CLOSED), (SetOff::Line, LINED_BEFORE, CLOSED)];
        for (how, opened, closed) in boxes {
            if let Some(inside) = html.strip_prefix(opened).and_then(|h| h.strip_suffix(closed)) {
                return (how, inside);
            }
        }
        (SetOff::No, html)
    }

    /// `text` set off so in plain text: `sign` before each line for a line down the side.
    pub fn text(self, text: &str, sign: &str) -> String {
        match self {
            SetOff::No => text.to_string(),
            SetOff::Indent => each_line(text, |l| if l.is_empty() { String::new() } else { format!("    {l}") }),
            SetOff::Line => each_line(text, |l| if l.is_empty() { sign.to_string() } else { format!("{sign} {l}") }),
        }
    }
}

fn each_line(text: &str, f: impl Fn(&str) -> String) -> String {
    text.split('\n').map(f).collect::<Vec<_>>().join("\n")
}

/// A sign to put before each line of a quoted text: 1 to 8 characters on one line, without spaces,
/// control characters or marks that turn the text's direction; else none.
pub fn quote_sign(sign: &str) -> Option<&str> {
    let sign = sign.trim();
    let hidden = |c: char| {
        c.is_control() || c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    ((1..=8).contains(&sign.chars().count()) && !sign.chars().any(hidden)).then_some(sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outlook's own writing of the line: on a box that isn't the `blockquote`, its style first.
    #[test]
    fn the_line_is_written_as_outlook_writes_its_own() {
        let html = SetOff::Line.wrap("<p>a</p>".into());
        assert!(html.starts_with("<blockquote ") && html.contains("<div style=\"border:none; border-left:solid #"), "{html}");
        let open = html.split('>').next().unwrap();
        assert!(!open.contains("border-left"), "one line, not two: {open}");
    }

    /// What's set off is found again as it was; what isn't Quatrelle's box is left alone.
    #[test]
    fn a_box_put_round_the_original_is_opened_again() {
        let html = "<div>Hi</div><blockquote>older</blockquote>";
        for how in [SetOff::No, SetOff::Indent, SetOff::Line] {
            assert_eq!(SetOff::open(&how.wrap(html.into())), (how, html));
        }
        assert_eq!(SetOff::open(&format!("{LINED_BEFORE}{html}{CLOSED}")), (SetOff::Line, html), "a draft of 1.15's");
        for other in ["<blockquote>a</blockquote>", "<blockquote class=\"quatrelle-lined\">a</blockquote>", "", LINED] {
            assert_eq!(SetOff::open(other), (SetOff::No, other));
        }
    }

    #[test]
    fn plain_text_is_set_off_line_by_line() {
        assert_eq!(SetOff::Line.text("From: Ann\n\n> older", ">"), "> From: Ann\n>\n> > older");
        assert_eq!(SetOff::Indent.text("a\n\nb", ">"), "    a\n\n    b");
        assert_eq!(SetOff::No.text("a", ">"), "a");
    }

    #[test]
    fn a_sign_is_short_and_seen() {
        for good in [">", "|", " > ", ">>", "»", "日"] {
            assert_eq!(quote_sign(good), Some(good.trim()));
        }
        for bad in ["", "  ", "a b", ">\n>", "123456789", "\u{202e}", ">\u{200b}", "\t"] {
            assert_eq!(quote_sign(bad), None, "{bad:?}");
        }
    }
}
