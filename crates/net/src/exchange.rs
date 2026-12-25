// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Exchange: on-premises through EWS (signed in with NTLM or Basic), Exchange Online through
//! Microsoft Graph; mail, and calendars and contacts.

pub mod delayed;
pub mod ews;
pub(crate) mod ews_pim;
pub mod ews_sharing;
pub(crate) mod file_names;
pub mod graph;
pub mod graph_pim;
pub(crate) mod inbox_rules;
pub mod kerberos;
pub mod mapi;
pub mod missed;
pub mod ntlm;
pub mod oab;
pub(crate) mod protected;
pub mod work_time;

/// An automatic reply's text as the HTML both transports send it as: the text's own `&`, `<`
/// and `>` escaped (a reply saying `Back <soon>` or `R&D` isn't taken for markup), its lines
/// parted by `<br>`.
pub(crate) fn reply_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

/// An automatic reply's text from the HTML a server keeps: what [`reply_html`] wrote comes back
/// exactly as it was typed (a `&amp;` typed stays `&amp;`, spaces stay), whether or not it had a
/// `<` in it; anything with other markup (set by another program, or wrapped by the server) is
/// read as HTML.
pub(crate) fn reply_text(html: &str) -> String {
    plain_reply(html).unwrap_or_else(|| quatrelle_mime::html_to_text(html)).trim().to_string()
}

/// Whether a reply the server keeps is formatted beyond what [`reply_text`] shows (issue #330).
pub(crate) fn reply_formatted(html: &str) -> bool {
    !html.trim().is_empty() && plain_reply(html).is_none()
}

/// The HTML to write for a reply typed as `text`, where the server has `kept` now: the server's
/// own, formatting and all, while its words are the same (issue #330: saving the replies on or
/// off, or their days, lost their bold, links and signature); else the text's.
pub(crate) fn reply_kept(kept: &str, text: &str) -> String {
    if !kept.trim().is_empty() && reply_text(kept) == text.trim() { kept.to_string() } else { reply_html(text) }
}

/// The HTML to write for the reply inside the organisation: the one given (what the rich editor
/// made), else as [`reply_kept`] has it.
pub(crate) fn reply_inside(v: &quatrelle_model::job::Vacation, kept: &str) -> String {
    v.html.clone().unwrap_or_else(|| reply_kept(kept, &v.text))
}

/// The HTML to write for the reply to people outside: its own when given; the same as inside when
/// that's given and there's no text of its own; the server's when no one outside is answered and
/// nothing's given; else as [`reply_kept`] has it.
pub(crate) fn reply_outside(v: &quatrelle_model::job::Vacation, kept: &str) -> String {
    match (&v.external_html, &v.html) {
        (Some(h), _) => h.clone(),
        (None, Some(h)) if v.external.is_none() && v.outside != "none" => h.clone(),
        _ if v.outside == "none" && v.external.is_none() => kept.to_string(),
        _ => reply_kept(kept, v.external_text()),
    }
}

/// The moment to write for one end of the replies: `exact` when it's a moment, else `day` at
/// `at` (`00:00:00` or `23:59:59`) in UTC, as whole days were always written.
pub(crate) fn reply_bound(exact: Option<&str>, day: Option<&str>, at: &str) -> Option<i64> {
    match exact.and_then(quatrelle_model::job::moment) {
        Some(t) => Some(t),
        None => day.filter(|d| quatrelle_model::job::is_day(d)).and_then(|d| quatrelle_model::job::moment(&format!("{d}T{at}Z"))),
    }
}

/// The text [`reply_html`] made `html` from; `None` when it has a tag other than `<br>`.
fn plain_reply(html: &str) -> Option<String> {
    const BREAKS: [&str; 3] = ["<br>", "<br/>", "<br />"];
    const WRITTEN: [(&str, char); 3] = [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>')];
    let starts = |rest: &str, word: &str| rest.get(..word.len()).is_some_and(|r| r.eq_ignore_ascii_case(word));
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        let (text, len) = match c {
            '<' => ('\n', BREAKS.iter().find(|b| starts(rest, b))?.len()),
            // Each reference is read once: `&amp;lt;` was `&lt;` typed, not a `<`.
            '&' => WRITTEN.iter().find(|(r, _)| starts(rest, r)).map_or(('&', 1), |(r, c)| (*c, r.len())),
            c => (c, c.len_utf8()),
        };
        out.push(text);
        rest = rest.get(len..)?;
    }
    Some(out)
}
