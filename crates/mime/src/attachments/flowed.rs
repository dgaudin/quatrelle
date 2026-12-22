// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Plain text whose lines its sender wrapped softly (`format=flowed`, RFC 3676), its paragraphs
//! whole again.

use mail_parser::MessagePart;

/// How a text part's lines are wrapped softly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SoftWrap {
    /// The space that ends a line was added to wrap it, and goes (`delsp=yes`, Apple Mail's: a
    /// word may be wrapped in its middle).
    delsp: bool,
}

/// How a text part says its lines are wrapped, when it says they are.
pub(super) fn soft_wrapped(p: MessagePart<'_>) -> Option<SoftWrap> {
    let says =
        |attribute: &str, value: &str| p.content_type().and_then(|c| c.attribute(attribute)).is_some_and(|v| v.trim().eq_ignore_ascii_case(value));
    says("format", "flowed").then(|| SoftWrap { delsp: says("delsp", "yes") })
}

/// `text` with its paragraphs whole again (RFC 3676, 4.2): a line ending in a space carries on in
/// the next one of the same quote depth, a space before a line's text is stuffing, and `-- ` (a
/// signature's start) never carries on. One pass; never longer than it came, but for the space
/// after a quote's marks and a last line's end.
pub(super) fn joined(text: &str, wrap: SoftWrap) -> String {
    let mut out = String::with_capacity(text.len());
    // The quote depth of the line being put together.
    let mut open: Option<usize> = None;
    for line in text.lines() {
        let depth = line.bytes().take_while(|b| *b == b'>').count();
        let rest = line.get(depth..).unwrap_or_default();
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        let signature = rest == "-- ";
        if open.is_some_and(|d| d != depth || signature) {
            out.push('\n');
            open = None;
        }
        if open.is_none() {
            out.push_str(line.get(..depth).unwrap_or_default());
            if depth > 0 && !rest.is_empty() {
                out.push(' ');
            }
        }
        let soft = rest.ends_with(' ') && !signature;
        out.push_str(if soft && wrap.delsp { rest.strip_suffix(' ').unwrap_or(rest) } else { rest });
        open = soft.then_some(depth);
        if !soft {
            out.push('\n');
        }
    }
    out
}
