// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The ways out for a message that wasn't sent, its file not shared with someone outside the organisation:
//! the file's page on the user's own OneDrive, where it can be shared by hand once (`teams.retry` sends the
//! message then), and a new mail to those people with its words and its files. Nothing is shared nor
//! sent here: a page and a mail open, for the user to go on.
//!
//! What is hostile here: whom the file was refused to and its page, which came from the worker: an address
//! that isn't a plain one and a page anywhere but on the user's own OneDrive are let go. The files a mail
//! takes are those the user gave the message, by the paths this run was given (`files.rs`): a message read
//! back from the copy has none, and the mail says that they are to be attached again. A mail's cap is counted
//! file after file ([`crate::ATTACH_MAX`]); what is left out is said by its name.

use quatrelle_mime::rich::{self, Styles};
use quatrelle_mime::{OutAttachment, mime_from_name, sanitize_filename};
use quatrelle_model::pim::teams::{NEW_CHAT_PEOPLE, REFUSED_MAX, Unsent, is_internal, outside_address_ok, own_drive_page};
use serde_json::json;

use super::*;
use crate::cmd::{compose_size, plain_file_size, read_capped};

/// Whom `o`'s file was refused to, and the page of that file, as they can be used: whole addresses, at most
/// [`REFUSED_MAX`], and a page on the user's own OneDrive (`drive`, its host).
pub(super) fn checked(o: &mut Outgoing, drive: Option<&str>) {
    o.refused.retain(|a| outside_address_ok(a));
    o.refused.truncate(REFUSED_MAX);
    o.page = o.page.take().filter(|p| drive.is_some_and(|d| own_drive_page(p, d)));
}

impl Session {
    /// The message of the open chat `seq` (or `local`) names, when it is one that wasn't sent.
    fn teams_unsent(&self, seq: u64, local: Option<&str>) -> Result<&Outgoing, CmdError> {
        let o = self.teams.outgoing.get(self.teams.outgoing_at(seq, local)?);
        o.filter(|o| o.what == OutKind::Send && matches!(o.state, OutState::NotSent { .. }))
            .ok_or_else(|| CmdError::Disabled("only a message that wasn't sent has another way".into()))
    }

    /// The page of the file that couldn't be shared with someone outside ([`Outgoing::page`]: only on the
    /// user's own OneDrive), of a message of the open chat that wasn't sent, handed to the window: shared
    /// there once, [`Session::teams_retry`] sends it.
    pub(crate) fn teams_share_in_onedrive(&mut self, seq: u64, local: Option<&str>) -> Result<String, CmdError> {
        let drive = self.teams_drive();
        let o = self.teams_unsent(seq, local)?;
        let refused = matches!(o.state, OutState::NotSent { reason: Unsent::OutsideNotShared, .. });
        let page = o.page.clone().filter(|p| refused && drive.is_some_and(|d| own_drive_page(p, &d)));
        let page = page.ok_or_else(|| CmdError::Disabled("OneDrive didn't give a page to share this file on".into()))?;
        self.teams.open_page(TeamsPage::File(page.clone()));
        Ok(page)
    }

    /// A new mail with what a message of the open chat that wasn't sent says, to the people it couldn't be
    /// shared with (else those of the chat from outside), for the user to look over: nothing is sent. Its
    /// files by the paths they were attached by here, never by what the copy says of them; one that can't be
    /// attached is said. What `mail.new` gives, with the names attached and those left out.
    pub(crate) fn teams_mail_unsent(&mut self, seq: u64, local: Option<&str>) -> Result<Value, CmdError> {
        let o = self.teams_unsent(seq, local)?.clone();
        let people = self.teams_mailed_to(&o);
        let parts = self.teams.files.paths_of(&o.chat, &o.local).to_vec();
        let c = self.new_compose(None)?;
        c.to = people.join(", ");
        on_top(c, &o.body.plain());
        let (mut attached, mut again, mut too_big) = (Vec::new(), Vec::new(), Vec::new());
        if parts.is_empty() {
            again = o.parts.iter().map(|p| one_line(&p.name)).collect();
        }
        for part in &parts {
            let (Part::File { path } | Part::Picture { path }) = part;
            let name = sanitize_filename(&files::shown_part(part).name);
            let room = crate::ATTACH_MAX.saturating_sub(compose_size(c));
            match plain_file_size(path) {
                Ok(size) if size > room as u64 => too_big.push(name),
                Ok(_) => match read_capped(path, room as u64) {
                    Ok(data) => {
                        let mime = mime_from_name(&name).to_string();
                        c.attachments.push(OutAttachment { name: name.clone(), mime, data, ..Default::default() });
                        attached.push(name);
                    }
                    Err(_) => again.push(name),
                },
                Err(_) => again.push(name),
            }
        }
        let (id, window) = (c.id, c.window);
        if !window {
            self.module = Module::Mail;
        }
        for name in &too_big {
            self.notice_with("{name} wasn't attached: a message carries at most 25 MB", &[("name", name)], true);
        }
        if !again.is_empty() {
            self.notice_with("Not attached, to be attached again: {name}", &[("name", &again.join(", "))], true);
        }
        again.append(&mut too_big);
        Ok(json!({"compose": id, "attached": attached, "notAttached": again}))
    }

    /// Whom a mail in place of `o`, a message of the open chat, is to: the people its file couldn't be shared
    /// with, else those of the chat from outside.
    pub(in super::super) fn teams_mailed_to(&self, o: &Outgoing) -> Vec<String> {
        if o.refused.is_empty() { self.teams_people_outside() } else { o.refused.clone() }
    }

    /// The addresses of the open chat's people from outside the organisation, when they are whole ones: at
    /// most [`NEW_CHAT_PEOPLE`].
    fn teams_people_outside(&self) -> Vec<String> {
        let (me, tenant) = (&self.prefs.teams.object_id, &self.prefs.teams.tenant_id);
        let outside = self.teams.members().iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me) && !is_internal(m, tenant));
        outside.map(|m| m.address.clone()).filter(|a| outside_address_ok(a)).take(NEW_CHAT_PEOPLE).collect()
    }
}

/// `text` over what the mail `c` holds (the signature); nothing when there is none.
fn on_top(c: &mut crate::Compose, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let mut body = text.trim_end().to_string();
    if !c.body.starts_with('\n') {
        body.push('\n');
    }
    let mut styles = Styles::plain(&body);
    let (old, old_styles) = (std::mem::take(&mut c.body), std::mem::take(&mut c.styles));
    rich::append(&mut body, &mut styles, &old, &old_styles);
    (c.body, c.styles) = (body, styles);
}
