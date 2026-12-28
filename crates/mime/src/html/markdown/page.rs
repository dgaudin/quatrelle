// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Markdown file read as a page: its titles, lists, tables, code and links laid out, where a text
//! preview shows its marks.
//!
//! The file is a stranger's. It is read as Markdown pasted into a message is (the same caps, raw
//! HTML dropped, links to the web or to mail alone, no picture fetched), and what is written of it
//! goes through the reader of a message's HTML, as any mail does.

use pulldown_cmark::Alignment;

use super::{MARKDOWN_MAX, written_with};
use crate::Parsed;

/// A table's tags (what follows isn't against it), a quote's (a line along its side, as a
/// message's quote has) and a code block's.
pub(super) const TABLE: &str = "<table style=\"border-collapse:collapse\">";
pub(super) const TABLE_END: &str = "</table><br>";
pub(super) const QUOTE: &str = "<table style=\"border-collapse:collapse\"><tr><td style=\"border-left:3px solid #c8c8c8;padding:2px 12px\">";
pub(super) const QUOTE_END: &str = "</td></tr></table>";
pub(super) const CODE: &str = "<pre style=\"background-color:#f2f2f2;padding:8px\"><code>";

/// A cell's opening tag: its lines, its column's alignment, and the first row's look.
pub(super) fn cell(align: Option<&Alignment>, head: bool) -> String {
    let align = match align {
        Some(Alignment::Center) => ";text-align:center",
        Some(Alignment::Right) => ";text-align:right",
        _ => "",
    };
    let (shade, bold) = if head { (";background-color:#f2f2f2", "<strong>") } else { ("", "") };
    format!("<td style=\"border:1px solid #c8c8c8;padding:4px 10px{align}{shade}\">{bold}")
}

/// Whether a file is Markdown, by its type or its name.
pub fn is_markdown(mime: &str, name: &str) -> bool {
    let kind = mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    ["text/markdown", "text/x-markdown"].contains(&kind.as_str()) || ["md", "markdown", "mkd", "mdown"].contains(&ext.as_str())
}

/// The file's text as a page to read, as a message's body is; `None` when it holds nothing, is
/// longer than [`MARKDOWN_MAX`] or can't be read: it is shown as text then.
pub fn markdown_page(text: &str) -> Option<Parsed> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() || text.len() > MARKDOWN_MAX {
        return None;
    }
    let html = written_with(text, false, false, true)?;
    let page = crate::parse(
        format!("MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{html}").as_bytes(),
    )?;
    // (A file of raw HTML alone has nothing left to show.)
    (page.had_html && !page.text.trim().is_empty()).then_some(page)
}
