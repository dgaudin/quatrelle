// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a link goes, said beside it: when that's asked for, and whenever its words are themselves
//! an address, of another site (the screen says it under the pointer; paper has nothing else).

use quatrelle_model::lookalike::signs;

use crate::mime;

/// The longest address said beside a link.
const MAX_ADDRESS: usize = 300;
/// What ends a file's name rather than a site's.
const FILES: [&str; 14] = ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "zip", "txt", "csv", "html", "htm", "jpg", "png"];

/// `s` without what isn't seen: controls, characters with no width, and the marks that turn the
/// letters after them around.
fn seen(s: &str) -> String {
    let unseen = |c: &char| {
        c.is_control() || matches!(c, '\u{AD}' | '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
    };
    s.chars().filter(|c| !unseen(c)).collect()
}

/// `s` as it's compared: without what every address may start or end with.
fn plain(s: &str) -> String {
    let s = seen(s).trim().to_lowercase();
    let s = s.trim_start_matches("mailto:").trim_start_matches("tel:").trim_start_matches("https://").trim_start_matches("http://");
    s.trim_start_matches("www.").trim_end_matches(['/', '.', ',']).to_string()
}

/// A mail address, out of its `mailto:` and what it's written with.
fn mailbox(link: &str) -> Option<&str> {
    let to = link.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).and_then(|_| link.get(7..))?;
    to.split('?').next()
}

/// Whether a link's words, `said`, are an address of another site than its own (or someone else's).
pub(super) fn misleading(said: &str, link: &str) -> bool {
    let shown = seen(said).trim().to_string();
    if shown.is_empty() || shown.contains(char::is_whitespace) {
        return false;
    }
    let web = |s: &str| ["https://", "http://", "www."].iter().any(|p| s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)));
    let link = mime::link_destination(link);
    if let Some(to) = mailbox(&link) {
        return web(&shown) || (shown.contains('@') && plain(&shown) != plain(to));
    }
    // A file's name reads as a site's.
    let file = shown.rsplit_once('.').is_some_and(|(_, end)| FILES.iter().any(|f| f.eq_ignore_ascii_case(end)));
    if !web(&shown) && file {
        return false;
    }
    if !signs::misleading_links(&[(shown.clone(), link.clone())]).is_empty() {
        return true;
    }
    // One in letters that aren't plain ones, which that check doesn't read.
    let host = |s: &str| plain(s).split(['/', '?', '#', '\\', ':']).next().unwrap_or_default().to_string();
    web(&shown) && !host(&shown).is_ascii() && host(&shown) != host(&link)
}

/// The address to say beside a link whose words are `said`: none when they say it. `clean`: as it
/// ends up, out of what follows clicks.
pub(super) fn address(link: &str, said: &str, clean: bool) -> Option<String> {
    let link = if clean { mime::link_destination(link) } else { link.trim().to_string() };
    let bare = link.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).and_then(|_| link.get(7..)).unwrap_or(&link);
    let address = seen(bare);
    if address.is_empty() || address.starts_with('#') || plain(&address) == plain(said) {
        return None;
    }
    let shown: String = address.chars().take(MAX_ADDRESS).collect();
    Some(if shown.len() < address.len() { format!("{shown}…") } else { shown })
}
