// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message saved before (a draft from Drafts, a message taken back out of the Outbox), opened
//! to carry on writing it as Outlook opens one: as it was saved. Its recipients (Bcc too, which
//! a draft's copy keeps), subject, importance and read receipt; its text with its formatting and
//! the line over a quote; a signature written in HTML as that HTML again; its pictures in place
//! (they came back as files) and its files; the original under a reply as it came, with what
//! was changed in it; the message it answers or forwards, which gets its flag once it's sent;
//! and its links to Nextcloud files (a draft's copy keeps them).

use quatrelle_model::thread::norm_id;

use super::*;

mod again;
pub use again::{AGAIN_FILES_MAX, AGAIN_PEOPLE_MAX, AGAIN_REFUSALS, AgainAsk};

impl Session {
    /// A draft nothing could keep (the server and the disk both refused it, [`Event::DraftReturned`])
    /// opens again in a window of its own, as it was written, the notice saying why: a draft is
    /// never gone without being on the server, on the disk or on the screen.
    /// One still being written isn't opened again: its message says no time of saving that
    /// nothing vouches for (the copy kept before, if any), its next look saves it again, and a
    /// save on its own says so once (the browser offline gives back every one). One that
    /// couldn't be encrypted (`encrypt`) opens again still to be encrypted. Each is counted
    /// ([`Session::drafts_returned`]).
    pub(in crate::session) fn draft_returned(&mut self, account: &str, raw: &[u8], error: &str, encrypt: bool) {
        self.drafts_returned = self.drafts_returned.wrapping_add(1);
        let mid = written_message_id(raw);
        // One kept back before it goes: it isn't in Drafts after all, and nothing will say it is.
        if let Some(c) = self.held_sends.iter_mut().find(|c| !mid.is_empty() && norm_id(&c.saved_id) == mid) {
            c.autosave.saved_fp = None;
            self.save_held_sends();
            let e = CmdError::Failed(error.to_string());
            self.notice(format!("The message being written couldn't be saved in Drafts: {e}"), true);
            return;
        }
        let writing = self.all_composes().find(|c| !mid.is_empty() && norm_id(&c.saved_id) == mid).map(|c| c.id);
        if let Some(id) = writing {
            if let Some(c) = self.compose_mut(id) {
                c.saved_at = c.autosave.saved_before.take();
                c.autosave.saved_fp = None;
            }
            let e = CmdError::Failed(error.to_string());
            if self.quiet_saves.contains(account) {
                self.quiet_save_failed(id, account, &e);
            } else {
                self.notice(format!("The message being written couldn't be saved in Drafts: {e}"), true);
            }
            return;
        }
        let key = MessageKey { account: account.to_string(), ..Default::default() };
        let mut c = self.compose_from_saved(account, &key, raw).unwrap_or_else(|_| {
            // A source that can't be read is still shown, as the text it holds.
            let mut c = Compose { id: self.fresh_id(), account: account.to_string(), ..Default::default() };
            c.set_text(String::from_utf8_lossy(raw).into_owned());
            c
        });
        // Still being written in a window or the pane: that one is the draft; no second copy.
        let open = !c.saved_id.is_empty() && self.all_composes().any(|o| o.saved_id == c.saved_id);
        if encrypt {
            // As chosen, whatever the account does by itself: sent as it opens, it went in the clear.
            (c.encrypt, c.encrypt_auto) = (true, false);
        }
        if !open {
            c.window = true;
            self.composes.push(c);
        }
        self.notice_with("A draft couldn't be kept: {error}. It is open again so that nothing is lost", &[("error", error)], true);
    }

    /// Message `raw`, kept at `key`, as one being written from `account`.
    pub(in crate::session) fn compose_from_saved(&mut self, account: &str, key: &MessageKey, raw: &[u8]) -> Result<Compose, CmdError> {
        let p = mime::parse(raw).ok_or_else(|| CmdError::Failed("the message can't be read".into()))?;
        let html = mime::html_body(raw).filter(|h| p.had_html && !h.trim().is_empty());
        // The pictures its text shows stay in it; every other part is one of its files (a text
        // file's charset kept).
        let shows = |cid: &str| html.as_deref().is_some_and(|h| h.contains(&format!("cid:{cid}")));
        let mut attachments = Vec::new();
        let mut inline: Vec<mime::InlinePicture> = Vec::new();
        for a in &p.attachments {
            let Some(out) = mime::attachment_out(raw, a.index) else { continue };
            match a.content_id.as_deref().map(str::trim).filter(|c| !c.is_empty() && shows(c) && out.mime.starts_with("image/")) {
                Some(cid) if !inline.iter().any(|x| x.cid == cid) => {
                    inline.push(mime::InlinePicture { cid: cid.to_string(), name: a.name.clone(), mime: out.mime, data: out.data })
                }
                Some(_) => {}
                None => attachments.push(OutAttachment { name: a.name.clone(), ..out }),
            }
        }
        let (importance, read_receipt, named) = mime::sending_options(raw);
        // From another address than the account's own: still from it.
        let own = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let from = if p.from.email.is_empty() || p.from.email.eq_ignore_ascii_case(&own) { String::new() } else { p.from.to_string() };
        let mut c = Compose {
            id: self.fresh_id(),
            account: account.to_string(),
            from,
            to: addr::format_field(&p.to),
            cc: addr::format_field(&p.cc),
            bcc: addr::format_field(&p.bcc),
            show_cc: !p.bcc.is_empty(),
            reply_to: addr::format_field(&p.reply_to),
            show_reply_to: !p.reply_to.is_empty(),
            subject: p.subject.clone(),
            in_reply_to: p.in_reply_to.clone(),
            references: p.references.clone(),
            attachments,
            inline,
            importance,
            read_receipt,
            saved_id: p.message_id.clone(),
            // The follow-up flag it was kept with (never in the message itself).
            follow_up: self.draft_follow_up(&p.message_id),
            // Saved as HTML, it goes as HTML again, formatted or not (upstream issue #305).
            html: html.is_some(),
            ..Default::default()
        };
        match html.as_deref() {
            Some(h) => {
                // The original under a reply, as it came, with what was changed in it.
                let own = match mime::split_marked(h, mime::QUOTE_CLASS).filter(|(_, q, _)| !q.trim().is_empty()) {
                    Some((own, q, _)) => {
                        let mut quote = Quote::saved(key.clone(), &p, q);
                        // The sign before its lines is in the message's plain text alone.
                        if quote.set_off == mime::SetOff::Line {
                            let said = |words: &mime::QuoteWords| reminder::quote_header(&p.text, words).map(|(.., sign)| sign);
                            let sign = said(&self.quote_words).or_else(|| said(&mime::QuoteWords::default())).unwrap_or_default();
                            quote.sign = if sign == mime::QUOTE_SIGN { String::new() } else { sign.to_string() };
                        }
                        c.quote = Some(Arc::new(quote));
                        own
                    }
                    None => h.to_string(),
                };
                own_text(&mut c, &own);
            }
            None => c.set_text(p.text.clone()),
        }
        c.take_saved_options(raw, self.clock.now);
        self.check_copy(&mut c);
        // The message it answers or forwards, for its flag once it's sent: as its copy names it,
        // else (a draft saved elsewhere) the one its In-Reply-To names.
        let named = named.and_then(|(mode, k)| MessageKey::from_id(&k).filter(|k| self.account(&k.account).is_some()).map(|k| (k, mode)));
        let found = match named {
            Some(n) => Some(n),
            None => self.find_message(&key.account, &p.in_reply_to).map(|k| (k, ReplyMode::Reply)),
        };
        if let Some((src, mode)) = found {
            c.source = Some(src);
            c.mode = Some(mode);
        }
        // What's typed in it from now on, where its text says nothing of its look.
        c.typed = self.prefs.writing_look(c.mode.is_some()).style();
        // Its Nextcloud links, which only a draft's copy keeps: read again on their server.
        c.links = self.links_from_saved(raw);
        self.recognise_signature(&mut c);
        Ok(c)
    }
}

/// The text of a saved message, from its HTML, into `c` with its formatting; a signature written
/// in HTML ([`mime::SIGNATURE_CLASS`]) stands where it was, as that HTML again.
fn own_text(c: &mut Compose, html: &str) {
    // Each table the message went out with (issue #268) is its text again, kept in `tables`.
    let mut tables = Vec::new();
    let rich = |h: &str, tables: &mut Vec<mime::PastedTable>| {
        let (mut text, mut styles) = super::tables::text_with_tables(h, tables);
        tight_rules(&mut text, &mut styles);
        (text, styles)
    };
    let Some((before, code, after)) = mime::split_marked(html, mime::SIGNATURE_CLASS).filter(|(_, code, _)| !code.trim().is_empty()) else {
        let (text, styles) = rich(html, &mut tables);
        (c.body, c.styles, c.tables) = (text, styles, tables);
        return;
    };
    let (mut text, mut styles) = rich(&before, &mut tables);
    while text.ends_with('\n') {
        text.pop();
        styles.fit(&text);
    }
    let sig = mime::rich::SIGNATURE.to_string();
    if !text.is_empty() {
        mime::rich::append(&mut text, &mut styles, "\n", &mime::rich::Styles::plain("\n"));
    }
    mime::rich::append(&mut text, &mut styles, &sig, &mime::rich::Styles::plain(&sig));
    let (rest, rest_styles) = rich(&after, &mut tables);
    if !rest.trim().is_empty() {
        mime::rich::append(&mut text, &mut styles, "\n", &mime::rich::Styles::plain("\n"));
        mime::rich::append(&mut text, &mut styles, &rest, &rest_styles);
    }
    c.body = text;
    c.styles = styles;
    c.tables = tables;
    c.signature = sig;
    c.signature_html = code;
}

/// A line across the text (the one over the original under a reply), read back from HTML, comes
/// with an empty line after it that wasn't written (its paragraph's own room): that one goes,
/// or each save added one.
fn tight_rules(text: &mut String, styles: &mut mime::rich::Styles) {
    styles.fit(text);
    let lines: Vec<usize> = text.split('\n').map(|l| l.chars().count()).collect();
    let after_rule = |i: usize| i > 0 && styles.para(i - 1).rule && lines.get(i) == Some(&0) && !styles.para(i).rule;
    let gone: Vec<usize> = (1..lines.len()).filter(|&i| after_rule(i)).collect();
    for &i in gone.iter().rev() {
        // The line break before it: the empty line joins the rule's, which keeps its layout.
        let start: usize = lines.iter().take(i).map(|n| n + 1).sum();
        mime::rich::splice(text, styles, start.saturating_sub(1)..start, "", &mime::rich::Styles::plain(""));
    }
}
