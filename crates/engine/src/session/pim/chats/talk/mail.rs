// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk and mail: a conversation made for a customer whose link goes in a new mail or in the
//! reply to a mail received, and the link of a conversation sent by mail. Nothing is
//! ever sent: the mail only opens, written, for the user to read and send.
//!
//! What is hostile here: the subject of a received mail (it names the room: cut to the room's
//! longest name, on one line, stripped of its reply prefixes) and the sentence given with the
//! command (bounded, on one line). The link is made from the account's own server and the
//! token the server gave (checked by the worker and again before the room is kept).

use quatrelle_mime::rich::{self, Styles};

use super::*;
use crate::session::writing::Answered;

/// The sentence that goes before the link when the window gives none.
pub const LINK_INTRO: &str = "Let's continue this conversation on Talk:";
/// The name a room takes when the mail it answers has no subject, when none is given.
pub const UNTITLED: &str = "Conversation";
/// The longest sentence kept.
const INTRO_MAX: usize = 300;

/// What a room made goes on with: a mail written with its link.
pub(crate) enum After {
    /// A new mail.
    NewMail { intro: String },
    /// The reply to a mail received, the link above the quote.
    Reply { intro: String, answered: Box<Answered> },
}

/// `intro` on one line and bounded, or the default.
fn intro_of(given: Option<&str>) -> String {
    let said: String = one_line(given.unwrap_or_default()).chars().take(INTRO_MAX).collect();
    if said.trim().is_empty() { LINK_INTRO.to_string() } else { said.trim().to_string() }
}

impl Session {
    /// The account whose server makes the room: `wanted` if it chats, else `prefer` (the
    /// message's), else the first (by name) that does.
    fn talk_account_for(&self, wanted: Option<&str>, prefer: Option<&str>) -> Result<String, CmdError> {
        if let Some(w) = wanted {
            return if self.talk_chats.running.contains_key(w) {
                Ok(w.to_string())
            } else {
                Err(CmdError::Params(format!("`{w}` has no Nextcloud server that chats")))
            };
        }
        if let Some(p) = prefer.filter(|p| self.talk_chats.running.contains_key(*p)) {
            return Ok(p.to_string());
        }
        let mut all: Vec<&String> = self.talk_chats.running.keys().collect();
        all.sort();
        all.first()
            .map(|a| (*a).clone())
            .ok_or_else(|| CmdError::Disabled(self.talk_unavailable().unwrap_or("sign in to a Nextcloud server first").into()))
    }

    /// Why a mail can't be answered by Talk now.
    pub(crate) fn talk_reply_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or_else(|| match &self.reading {
            Some(r) if r.parsed.is_some() => None,
            Some(_) => Some(crate::STILL_DOWNLOADING),
            None => Some("open a message first"),
        })
    }

    /// The account whose server makes the room of a new mail: `account` if it chats, else the
    /// current one, else the first that does.
    pub(super) fn talk_new_mail_account(&self, account: Option<&str>) -> Result<String, CmdError> {
        let prefer = self.current_account().map(|a| a.config.id.clone());
        self.talk_account_for(account, prefer.as_deref())
    }

    /// The room a mail received on `account`, of subject `subject`, is answered by: the account
    /// whose server makes it, and its name (`untitled` for a mail without a subject).
    fn talk_room_for(&self, account: &str, subject: &str, untitled: Option<&str>) -> Result<(String, String), CmdError> {
        let subject = quatrelle_model::thread::base_subject(&one_line(subject));
        let name: String = subject.trim().chars().take(talk::MAX_NAME).collect();
        let name = if name.is_empty() { one_line(untitled.unwrap_or(UNTITLED)).chars().take(talk::MAX_NAME).collect() } else { name };
        Ok((self.talk_account_for(None, Some(account))?, name))
    }

    /// The room the mail open would be answered by; none with no mail to answer.
    pub(super) fn talk_reply_room(&self, untitled: Option<&str>) -> Option<(String, String)> {
        let r = self.reading.as_ref()?;
        self.talk_room_for(&r.key.account, &r.parsed.as_ref()?.subject, untitled).ok()
    }

    /// A room named `name` made for a new mail with its link: the ask's number.
    pub(crate) fn talk_new_with_mail(&mut self, account: Option<&str>, name: &str, intro: Option<&str>) -> Result<u64, CmdError> {
        let account = self.talk_new_mail_account(account)?;
        self.talk_make_then(&account, name, Some(After::NewMail { intro: intro_of(intro) }))
    }

    /// A room named after the open mail's subject, made to answer it with the link on top.
    pub(crate) fn talk_reply_by_talk(&mut self, intro: Option<&str>, untitled: Option<&str>) -> Result<u64, CmdError> {
        if let Some(why) = self.talk_reply_unavailable() {
            return Err(CmdError::Disabled(why.into()));
        }
        let answered = self.answered_from_reading(ReplyMode::Reply)?;
        let (account, name) = self.talk_room_for(&answered.account, &answered.parsed.subject, untitled)?;
        self.talk_make_then(&account, &name, Some(After::Reply { intro: intro_of(intro), answered: Box::new(answered) }))
    }

    /// A new mail with the link of `chat` (a listed room), else of the open conversation.
    pub(crate) fn talk_mail_link(&mut self, chat: Option<&str>, intro: Option<&str>) -> CmdResult {
        let (row, link) = match chat {
            Some(c) => (c.to_string(), self.talk_link_of(c).ok_or_else(|| CmdError::Params("that conversation isn't listed".into()))?),
            None => {
                let open = self.talk_chats.open.clone().unwrap_or_default();
                (open, self.talk_link().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?)
            }
        };
        let name = self.talk_chats.row(&row).map(|r| r.name.clone()).unwrap_or_default();
        let account = talk::split_row_id(&row).map(|(a, _)| self.sending_account(a.to_string()));
        let id = self.new_compose(account.as_deref())?.id;
        self.talk_link_on_top(&intro_of(intro), &link);
        if let Some(c) = self.compose.as_mut() {
            c.subject = name;
            c.started = Some(c.fingerprint());
        }
        Ok(serde_json::json!({ "compose": id }))
    }

    /// A room made for a mail: the mail opens with the link on top. A mail that can't open
    /// (the account is gone) is said, and the room is kept.
    pub(super) fn talk_mail_after(&mut self, account: &str, token: &str, name: &str, after: After) {
        let Some(base) = self.account(account).and_then(|a| a.config.nextcloud.clone()) else {
            self.talk_chats.error = Some("the account's Nextcloud server is gone".into());
            return;
        };
        let link = talk::call_link(&base, token);
        let (made, intro) = match after {
            After::NewMail { intro } => {
                let sending = self.sending_account(account.to_string());
                (self.new_compose(Some(&sending)).map(|c| c.id), intro)
            }
            After::Reply { intro, answered } => (self.answer(*answered, ReplyMode::Reply).map(|_| self.compose.as_ref().map_or(0, |c| c.id)), intro),
        };
        match made {
            Ok(_) => {
                self.talk_link_on_top(&intro, &link);
                if let Some(c) = self.compose.as_mut() {
                    if c.subject.is_empty() {
                        c.subject = bounded_name(name);
                    }
                    c.started = Some(c.fingerprint());
                }
            }
            Err(e) => self.talk_chats.error = Some(e.to_string()),
        }
    }

    /// The sentence and the link on their own lines at the top of the open message being
    /// written, above whatever is there (the signature, the quoted mail).
    fn talk_link_on_top(&mut self, intro: &str, link: &str) {
        let Some(c) = self.compose.as_mut() else { return };
        let mut text = format!("{intro}\n{link}");
        if !c.body.starts_with('\n') {
            text.push('\n');
        }
        let mut styles = Styles::plain(&text);
        let (old, old_styles) = (std::mem::take(&mut c.body), std::mem::take(&mut c.styles));
        rich::append(&mut text, &mut styles, &old, &old_styles);
        c.body = text;
        c.styles = styles;
    }
}
