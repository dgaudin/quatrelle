// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message being written as what goes out: its recipients read, its text and HTML with the
//! signature, the links and the original in their places. What it takes from the session is read
//! first ([`Around`]), so that a mail merge's messages are made from it on another thread
//! ([`super::merge`]), as an ordinary one is here.

use super::*;

/// What a message takes from the session beside what's written in it.
pub(in crate::session) struct Around {
    /// The signature written in HTML whose words stand in the text ([`Session::html_for_words`]).
    signature: String,
    /// The block of its Nextcloud links, as text and as HTML.
    links: (String, String),
    /// Its voting buttons: Exchange alone carries them.
    voting: String,
}

impl Session {
    pub(in crate::session) fn around(&self, c: &Compose) -> Around {
        Around {
            signature: self.html_for_words(c),
            links: self.links_block_of(c),
            voting: if self.account(&c.account).is_some_and(|a| a.config.ews.is_some()) { c.voting.clone() } else { String::new() },
        }
    }

    pub(in crate::session) fn compose_draft(&self, c: &Compose, ids: &mut MentionIds) -> Result<mime::Draft, CmdError> {
        drafted(c, &self.around(c), ids)
    }
}

/// `c` as it goes out, with what's `around` it.
pub(in crate::session) fn drafted(c: &Compose, around: &Around, ids: &mut MentionIds) -> Result<mime::Draft, CmdError> {
    let parse = |field: &str, s: &str| addr::parse_list(s).map_err(|bad| CmdError::Params(format!("{field}: not an email address: {bad}")));
    // A signature written in HTML goes as it was written, where its text stands (one that
    // stands as itself already went in); the original kept as it came after it all.
    let raw = &around.signature;
    // With tables pasted in (issue #268), own_bodies puts the raw signature around them itself;
    // without, that path would write the HTML from the text alone and drop them.
    let (body, html, inline) = c.own_bodies(raw, ids);
    let html = if raw.trim().is_empty() || c.plain || c.body.contains(mime::rich::SIGNATURE) || !c.tables.is_empty() {
        html
    } else {
        with_html_signature(c, raw, ids).or(html)
    };
    // Its Nextcloud links told of after what was written (a failed one left out).
    let (body, html) = with_links(c, body, html, &around.links);
    let (body, html, inline) = c.with_quote((body, html, inline));
    Ok(mime::Draft {
        reply_to: parse("Replies to", &c.reply_to)?,
        to: parse("To", &c.to)?,
        cc: parse("Cc", &c.cc)?,
        bcc: parse("Bcc", &c.bcc)?,
        subject: c.subject.trim().to_string(),
        body,
        in_reply_to: c.in_reply_to.clone(),
        references: c.references.clone(),
        attachments: c.attachments.clone(),
        html,
        inline,
        calendar: None,
        importance: c.importance,
        read_receipt: c.read_receipt,
        sensitivity: c.options.sensitivity,
        expires: c.options.expires,
        voting: around.voting.clone(),
        seven_bit: false,
    })
}

/// `text` and `html` (what `c`'s author wrote, before the original under a reply) with the block
/// of its links. A message with no HTML yet but an original kept as HTML gets its HTML here, as
/// [`Compose::with_quote`] would write it, for the block to be in it.
fn with_links(c: &Compose, text: String, html: Option<String>, block: &(String, String)) -> (String, Option<String>) {
    if block.0.is_empty() && block.1.is_empty() {
        return (text, html);
    }
    let html = match html {
        None if c.quote.is_some() && !c.plain => {
            let mut styles = c.styles.clone();
            styles.fit(&c.body);
            Some(mime::rich::to_html_in(&c.body, &styles, c.size))
        }
        html => html,
    };
    mime::insert_links(&text, html.as_deref(), block)
}
