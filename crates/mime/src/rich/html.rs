// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message being written as HTML: a `<div>` per paragraph, lists grouped, runs in their
//! styles, links, pictures by `cid:`, and mentions as Outlook writes them ([`mention`]).

use super::*;
use mention::MentionIds;

/// Spaces as HTML keeps them: a run of several, a tab, or one at the paragraph's start would
/// collapse to one (or nothing) where the message is read, so all but the last of a run are
/// non-breaking (the last stays a space, so the line can still wrap there). `after_space`
/// says whether the paragraph so far ends in a space (true at its start).
fn keep_spaces(escaped: &str, after_space: &mut bool) -> String {
    let mut out = String::with_capacity(escaped.len());
    for c in escaped.chars() {
        match c {
            ' ' => {
                out.push_str(if *after_space { "&nbsp;" } else { " " });
                *after_space = true;
            }
            '\t' => {
                out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;");
                *after_space = true;
            }
            c => {
                out.push(c);
                *after_space = false;
            }
        }
    }
    out
}

/// The typefaces a message's text is written in where none is set on it.
const FAMILY: &str = "Aptos, Calibri, 'Segoe UI', Arial, sans-serif";

/// One paragraph's runs as HTML, in a message whose text is `base` points where none is set.
/// With `ids` (a message going out), each mention in it is written as Outlook writes one, its
/// id the next of them.
fn para_html(line: &str, start: usize, styles: &Styles, base: u8, mut ids: Option<&mut MentionIds>) -> String {
    let mut out = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut after_space = true;
    while i < chars.len() {
        let st = styles.style(start + i);
        let mut j = i + 1;
        while j < chars.len() && styles.style(start + j) == st && chars.get(j) != Some(&PICTURE) && chars.get(i) != Some(&PICTURE) {
            j += 1;
        }
        let run: String = chars.get(i..j).map(|c| c.iter().collect()).unwrap_or_default();
        if let Some(cid) = st.picture.as_ref().filter(|_| run.starts_with(PICTURE)) {
            // Given a width: as wide as that (its height follows), as Outlook writes a picture
            // resized.
            let width = st.picture_width.map(|w| format!(" width=\"{w}\"")).unwrap_or_default();
            // One on the web (quoted from a message) by its address; the message's own by `cid:`.
            let src = if web_picture(cid) { esc(cid) } else { format!("cid:{}", esc(cid)) };
            out.push_str(&format!("<img src=\"{src}\"{width} style=\"max-width:100%\">"));
            after_space = false;
            i = j;
            continue;
        }
        let mut h = keep_spaces(&esc(&run.replace(PICTURE, "")), &mut after_space);
        if st.mono {
            h = format!("<code>{h}</code>");
        }
        if st.strike {
            h = format!("<s>{h}</s>");
        }
        if st.underline {
            h = format!("<u>{h}</u>");
        }
        if st.italic {
            h = format!("<i>{h}</i>");
        }
        if st.bold {
            h = format!("<b>{h}</b>");
        }
        let mut css = Vec::new();
        let font = st
            .font
            .as_ref()
            .map(|f| f.replace(|c: char| !(c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')), ""))
            .filter(|f| !f.trim().is_empty());
        if let Some(f) = &font {
            css.push(format!("font-family:'{}',sans-serif", f.trim()));
        }
        if let Some(sz) = st.size.filter(|s| *s != base) {
            css.push(format!("font-size:{sz}pt"));
        }
        if let Some(c) = st.color {
            css.push(format!("color:{}", hex(c)));
        }
        if let Some(c) = st.highlight {
            css.push(format!("background-color:{}", hex(c)));
        }
        let link = st.link.as_ref().filter(|l| safe_link(l));
        // A mention going out: as Outlook writes one, in the message's typeface unless its run
        // has its own.
        if let Some((l, ids)) = link.filter(|l| mention::is_mention_run(&run, l)).zip(ids.as_deref_mut()) {
            if font.is_none() {
                css.insert(0, format!("font-family:{FAMILY}"));
            }
            out.push_str(&mention::html(&ids.next_id(), &esc(l.trim()), &css, &h));
            i = j;
            continue;
        }
        if !css.is_empty() {
            h = format!("<span style=\"{}\">{h}</span>", css.join("; "));
        }
        // Underlined whatever the reader's mail program does with links, as Outlook writes them
        // (a link pasted without its underline gets it back, as the editor shows it).
        if let Some(l) = link {
            h = format!("<a href=\"{}\" style=\"text-decoration:underline\">{h}</a>", esc(l.trim()));
        }
        out.push_str(&h);
        i = j;
    }
    out
}

fn para_css(p: &Para) -> String {
    let mut css = Vec::new();
    if p.indent > 0 {
        css.push(format!("margin-left:{}em", u32::from(p.indent) * 2));
    }
    match p.align {
        Align::Left => {}
        Align::Center => css.push("text-align:center".into()),
        Align::Right => css.push("text-align:right".into()),
    }
    if css.is_empty() { String::new() } else { format!(" style=\"{}\"", css.join("; ")) }
}

/// A rule as [`to_html`] writes it (the line above the original under a reply): the block of
/// Nextcloud links goes before it (`reply/links.rs`).
pub(crate) const RULE_HTML: &str = "<hr style=\"border:none; border-top:1px solid #e1e1e1; margin:0.5em 0\">";

/// The message as HTML: a `<div>` per paragraph (as Outlook writes them), lists grouped, rules
/// as `<hr>`, pictures by `cid:`.
pub fn to_html(text: &str, styles: &Styles) -> String {
    to_html_in(text, styles, None)
}

/// [`to_html`], its text in `size` points where none is set on it (issue #267: the size chosen
/// for new messages), else in Quatrelle's own.
pub fn to_html_in(text: &str, styles: &Styles, size: Option<u8>) -> String {
    html_of(text, styles, size, None)
}

/// [`to_html_in`] for a message going out: each mention in it ([`mention::is_mention_run`])
/// written as Outlook writes one ([`mention::html`]), its id the next of `ids` (one `ids` for
/// all the HTML of one message, so that none comes twice in it).
pub fn to_html_mentioning(text: &str, styles: &Styles, size: Option<u8>, ids: &mut MentionIds) -> String {
    html_of(text, styles, size, Some(ids))
}

fn html_of(text: &str, styles: &Styles, size: Option<u8>, mut ids: Option<&mut MentionIds>) -> String {
    let base = font_size(size).unwrap_or(DEFAULT_SIZE);
    let mut st = styles.clone();
    st.fit(text);
    let mut out = format!("<div style=\"font-family: {FAMILY}; font-size: {base}pt\">\n");
    let mut open: Option<(List, u8)> = None;
    for (n, (line, start)) in paragraphs(text).into_iter().enumerate() {
        let p = st.para(n);
        let want = (p.list != List::None).then_some((p.list, p.indent));
        if want != open {
            if let Some((l, _)) = open.take() {
                out.push_str(if l == List::Number { "</ol>\n" } else { "</ul>\n" });
            }
            if let Some((l, ind)) = want {
                let margin = if ind > 0 { format!(" style=\"margin-left:{}em\"", u32::from(ind) * 2) } else { String::new() };
                out.push_str(&format!("{}{margin}>\n", if l == List::Number { "<ol" } else { "<ul" }));
                open = want;
            }
        }
        let body = para_html(line, start, &st, base, ids.as_deref_mut());
        if p.rule {
            out.push_str(RULE_HTML);
            out.push('\n');
        } else if open.is_some() {
            out.push_str(&format!("<li{}>{}</li>\n", para_css(&Para { indent: 0, ..p }), if body.is_empty() { "<br>".into() } else { body }));
        } else {
            out.push_str(&format!("<div{}>{}</div>\n", para_css(&p), if body.is_empty() { "<br>".into() } else { body }));
        }
    }
    if let Some((l, _)) = open {
        out.push_str(if l == List::Number { "</ol>\n" } else { "</ul>\n" });
    }
    out.push_str("</div>\n");
    out
}
