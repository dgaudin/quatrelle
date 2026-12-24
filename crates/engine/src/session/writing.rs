// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: messages being written, drafts and sending.

use quatrelle_model::lookalike;

use super::*;

mod assistant;
mod autosave;
mod compose;
mod drafts;
mod finding;
mod items;
mod mailtips;
mod names;
mod quote;
mod reminder;
mod reopen;
mod senders;
mod sending;
mod signature_web;
mod tables;
mod vote;
pub use assistant::{AssistKind, Assistant, Filing, LlmModels, Rewrite, RewriteProblem};
pub(crate) use autosave::DraftBuilds;
pub use autosave::{AutoSave, DraftWork, SAVE_DRAFTS_MAX};
use compose::with_html_signature;
pub use compose::{
    CLOUD_UNSHARES, CloudState, LISTINGS_MAX, LinkAttachment, LinkState, Listed, PATHS_MAX, PasswordReminder, PendingUnshare, new_link_password,
};
pub use compose::{COPY_BY_SERVER, MessageOptions};
pub use compose::{
    Compose, TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_FILE_MAX, TEMPLATES_MAX, Template, add_pictures, signature_block,
    style_signature, template_title,
};
pub use finding::{FIND_MAX, FindIn, Finding, Found, REPLACE_ALL_MAX, find_text_problem};
pub use items::{ItemChoice, ItemKind};
pub use mailtips::{MailTipsState, mail_tips_recipients};
pub(crate) use names::NameCheck;
pub use names::{NAMES_NOT_FOUND, NameChoice, Outcome, Resolved, group_entry};
pub use quote::{Quote, QuotePoint, Written};
pub use reopen::{AGAIN_FILES_MAX, AGAIN_PEOPLE_MAX, AGAIN_REFUSALS, AgainAsk};
pub use senders::Sender;
pub use sending::SendBlock;

/// From this many people (counted as [`SendCheck::Exposed`] says), sending to all of them in To
/// and Cc asks first.
const EXPOSED_FROM: usize = 8;

/// At most this many messages closed as they went are kept for word of them
/// ([`Session::sent_away`]); past it the oldest goes.
const SENT_AWAY_MAX: usize = 64;

/// Beside `pending-marks.json`, which keeps the shape 1.5.0 reads strictly: the Outbox ids
/// (`Vec<u64>`) whose owed mark is a reply to all (the `bool` of `Session::pending_marks`). Read
/// leniently (`opening/docs.rs`): damaged or gone, those marks go as replies.
pub(super) const PENDING_REPLY_ALL: &str = "pending-reply-all.json";

/// Something to look at before a message goes (`compose.send` holds it and says what).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SendCheck {
    /// A recipient's domain looks like `like`, one the user deals with, but isn't it: a typo,
    /// or a reply going to someone passing for a colleague.
    Lookalike { address: String, like: String },
    /// Everyone in To and Cc sees everyone else's address: `count` people who may not know each
    /// other (each organisation outside the sender's own counted once, each address at a big mail
    /// service on its own).
    Exposed { count: usize },
    /// The message says something goes with it ("see attached", "ci-joint"…) and nothing is
    /// attached.
    MissingAttachment,
    /// Links to these Nextcloud files couldn't be made: sent anyway, they're left out.
    LinksFailed { names: Vec<String> },
    /// This many links of a draft couldn't be read on their Nextcloud again.
    LinksUnverified { count: usize },
    /// A delivery receipt is asked for, and the outgoing server offers none: sent anyway, it goes
    /// without.
    NoReceipts,
    /// It will have expired by the time it goes.
    Expired,
}

impl Session {
    pub(super) fn me(&self, account: &str) -> Vec<String> {
        let mut v: Vec<String> = self.accounts.iter().map(|a| a.config.email.clone()).collect();
        if let Some(a) = self.account(account) {
            v.push(a.config.username.clone());
        }
        v
    }

    /// An account's signature as it goes into a message: its text, or where one written in HTML
    /// stands ([`mime::rich::SIGNATURE`], drawn and sent as it was written).
    pub(super) fn signature(&self, account: &str) -> String {
        if self.html_signature(account).is_some() { mime::rich::SIGNATURE.to_string() } else { self.signature_rich(account).0 }
    }

    /// An account's signature written in HTML (Signatures… › HTML code), when it has one with
    /// words in it.
    pub(crate) fn html_signature(&self, account: &str) -> Option<String> {
        let c = &self.account(account)?.config;
        (!c.signature_raw_html.trim().is_empty() && !c.signature.trim().is_empty()).then(|| c.signature_raw_html.clone())
    }

    /// The signature added when a message starts: a new one (`reply` false) or a reply or
    /// forward, as the account says (Outlook's New messages and Replies/forwards); empty when
    /// it adds none there.
    pub(super) fn signature_when(&self, account: &str, reply: bool) -> String {
        let off = self.account(account).is_some_and(|a| if reply { a.config.signature_not_replies } else { a.config.signature_not_new });
        if off { String::new() } else { self.signature(account) }
    }

    /// An account's signature with its look: its text and styles (plain when it has none). The
    /// styles its editor kept come back as they were; a signature from before that was kept
    /// (or pasted as HTML from the command line) is read from its HTML.
    pub fn signature_rich(&self, account: &str) -> (String, mime::rich::Styles) {
        let Some(a) = self.account(account) else { return (String::new(), mime::rich::Styles::default()) };
        let c = &a.config;
        if !c.signature_styles.is_empty()
            && !c.signature.trim().is_empty()
            && let Ok(mut styles) = serde_json::from_str::<mime::rich::Styles>(&c.signature_styles)
        {
            styles.fit(&c.signature);
            return (c.signature.clone(), styles);
        }
        if !c.signature_html.trim().is_empty() {
            let (text, styles) = mime::signature_html(&c.signature_html);
            if !text.trim().is_empty() {
                return (text, styles);
            }
        }
        (c.signature.clone(), mime::rich::Styles::plain(&c.signature))
    }

    /// `sig` as it goes into a message: after a `-- ` line when the preferences ask for one.
    pub(crate) fn signature_in_message(&self, sig: &str) -> String {
        if sig.trim().is_empty() { String::new() } else { signature_block(sig, self.prefs.signature_dashes) }
    }

    /// The signature in the message being made, given its look (the text went in plain), or the
    /// HTML it stands for.
    pub(super) fn style_signature(&mut self) {
        let Some(account) = self.compose.as_ref().map(|c| c.account.clone()) else { return };
        let sig = self.signature_rich(&account);
        let pictures = self.signature_pictures(&account);
        let html = self.html_signature(&account);
        let dashes = self.prefs.signature_dashes;
        if let Some(c) = self.compose.as_mut() {
            if c.body.contains(mime::rich::SIGNATURE)
                && let Some(html) = html
            {
                c.signature_html = html;
            } else {
                style_signature(c, &sig, dashes);
            }
            // Its pictures go with it: a message started without it doesn't carry them.
            if !c.signature.is_empty() {
                add_pictures(c, pictures);
            }
        }
    }

    /// An account's signature pictures, as pictures of a message.
    pub fn signature_pictures(&self, account: &str) -> Vec<mime::InlinePicture> {
        self.account(account)
            .map(|a| {
                a.config
                    .signature_pictures
                    .iter()
                    .map(|p| mime::InlinePicture { cid: p.cid.clone(), name: p.name.clone(), mime: p.mime.clone(), data: p.data.clone() })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A new message from a `mailto:` link (Quatrelle as the system's mail app): its addresses,
    /// subject and first words, above the signature. Nothing is attached and nothing is sent.
    pub fn mailto_compose(&mut self, m: &quatrelle_model::mailto::Mailto) -> CmdResult {
        let c = self.new_compose(None)?;
        let cap = |x: &str| x.chars().take(1 << 20).collect::<String>();
        c.to = cap(&m.to);
        c.cc = cap(&m.cc);
        c.bcc = cap(&m.bcc);
        c.show_cc |= !c.bcc.is_empty();
        c.subject = cap(&m.subject);
        if !m.body.is_empty() {
            let text = format!("{}{}", cap(&m.body), c.body);
            c.set_text(text);
        }
        let id = c.id;
        self.style_signature();
        Ok(serde_json::json!({"compose": id}))
    }

    /// Whether mail from `account` starts asking for a read receipt (issue #418).
    pub(crate) fn read_receipt_from(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.read_receipt)
    }

    /// Start writing `c`: the message being written, if any, is set aside in a window of its
    /// own ([`Session::composes`]), never lost; one that's empty (nothing typed) goes.
    pub fn open_compose(&mut self, mut c: Compose) {
        self.smime_defaults(&mut c);
        if let Some(mut old) = self.compose.take()
            && (self.written(&old) || old.sending)
        {
            old.window = true;
            self.composes.push(old);
        }
        self.compose = Some(c);
    }

    /// Act on message `id` (one set aside comes back; the current one is set aside in turn).
    /// False when there's no such message.
    pub fn activate_compose(&mut self, id: u64) -> bool {
        if self.compose.as_ref().is_some_and(|c| c.id == id) {
            return true;
        }
        let Some(at) = self.composes.iter().position(|c| c.id == id) else { return false };
        let c = self.composes.remove(at);
        if let Some(old) = self.compose.replace(c) {
            self.composes.insert(at, old);
        }
        true
    }

    /// Every message being written: the current one, then those set aside.
    pub fn all_composes(&self) -> impl Iterator<Item = &Compose> {
        self.compose.iter().chain(self.composes.iter())
    }

    /// Every message being written, to change: the current one, then those set aside.
    pub fn all_composes_mut(&mut self) -> impl Iterator<Item = &mut Compose> {
        self.compose.iter_mut().chain(self.composes.iter_mut())
    }

    /// The message being written with `id`, changed in place, if it's on screen or set aside.
    pub(crate) fn compose_mut(&mut self, id: u64) -> Option<&mut Compose> {
        self.all_composes_mut().find(|c| c.id == id)
    }

    /// Message `id`: the one on screen, one set aside, or one closed as it went
    /// ([`Session::sent_away`]): news of a send may come for any of them.
    pub(super) fn compose_by_id(&self, id: u64) -> Option<Compose> {
        self.all_composes().chain(self.sent_away.iter()).find(|c| c.id == id).cloned()
    }

    /// The message being written leaves the screen (closed or discarded). One being sent is kept
    /// out of sight until word of it comes ([`Session::sent_away`]).
    pub(crate) fn let_go_compose(&mut self) -> Option<Compose> {
        let c = self.compose.take()?;
        if c.sending {
            if self.sent_away.len() >= SENT_AWAY_MAX {
                self.sent_away.remove(0);
            }
            self.sent_away.push(c.clone());
        }
        Some(c)
    }

    /// A message closed as it went and not sent after all opens again in a window of its own,
    /// beside the one being written: it's in neither Drafts nor the Outbox.
    pub(super) fn back_from_sent_away(&mut self, id: u64) {
        if let Some(at) = self.sent_away.iter().position(|c| c.id == id) {
            let c = self.sent_away.remove(at);
            self.composes.push(Compose { window: true, ..c });
        }
    }

    /// How many messages are still on their way and not in the Outbox yet: those being written
    /// that are being sent, and those closed as they went (but an account removed since, whose
    /// word won't come). And what was written in Webex that its worker, busy, doesn't keep yet.
    pub fn still_sending(&self) -> usize {
        let open = self.all_composes().filter(|c| c.sending).count();
        open + self.sent_away.iter().filter(|c| self.account(&c.account).is_some()).count() + self.webex_on_the_way()
    }

    pub fn new_compose(&mut self, account: Option<&str>) -> Result<&mut Compose, CmdError> {
        let account = match account {
            Some(a) => self.account(a).map(|a| a.config.id.clone()),
            None => self.current_account().map(|a| self.sending_account(a.config.id.clone())),
        }
        .ok_or_else(|| CmdError::Disabled("add an account first".into()))?;
        let signature = self.signature_in_message(&self.signature_when(&account, false));
        let id = self.fresh_id();
        let body = if signature.is_empty() { String::new() } else { format!("\n\n{signature}") };
        let window = self.prefs.new_mail_window;
        let styles = mime::rich::Styles::plain(&body);
        let (size, html) = (self.prefs.compose_size, self.prefs.compose_html);
        let read_receipt = self.read_receipt_from(&account);
        self.open_compose(Compose { id, account, body, styles, window, signature, size, html, read_receipt, ..Default::default() });
        self.style_signature();
        self.compose.as_mut().ok_or_else(|| CmdError::Failed("compose".into()))
    }

    pub fn reply_compose(&mut self, mode: ReplyMode) -> CmdResult {
        let answered = self.answered_from_reading(mode)?;
        self.answer(answered, mode)
    }

    /// The open message as something to answer in `mode`.
    pub(crate) fn answered_from_reading(&mut self, mode: ReplyMode) -> Result<Answered, CmdError> {
        let r = self.reading.clone().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        // Answered the way it came (S/MIME or OpenPGP): encrypted too when it was and the account
        // can.
        let came_as = r.security.as_ref().filter(|s| s.lock.is_some() || s.signed.is_some()).map(|s| if s.pgp { Scheme::Pgp } else { Scheme::Smime });
        let encrypted = r.security.as_ref().is_some_and(|s| matches!(s.lock, Some(Lock::Open { .. })));
        let parsed = r.parsed.ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
        if r.text_first && !answerable_from_text(&parsed, mode) {
            self.whole_here()?;
        }
        let raw = self.readable_raw(&r.key);
        Ok(Answered {
            key: r.key.clone(),
            parsed,
            raw,
            came_as,
            encrypted,
            account: r.key.account.clone(),
            folder: Some(r.key.clone()),
            source: Some(r.key),
            text_first: r.text_first,
            // From a message's own window, in a window of its own, as Outlook answers it.
            window: self.prefs.reply_window || self.own_windows.acting.is_some(),
        })
    }

    /// The answer to (or forward of) the message `a` says, as Outlook writes it.
    pub(crate) fn answer(&mut self, a: Answered, mode: ReplyMode) -> CmdResult {
        let can = match a.came_as {
            Some(Scheme::Pgp) => self.pgp_active(&a.account),
            _ => self.identity(&a.account).is_some(),
        };
        let encrypted = a.encrypted && can;
        // The reply's own copy (the quote's pictures are put in it), the one shown left as it is.
        let shown = Some(a.parsed.clone());
        let mut parsed = Arc::unwrap_or_clone(a.parsed);
        // Answered from an account that can send (not the data file it's in).
        let account = self.sending_account(a.account.clone());
        let sig = self.signature_in_message(&self.signature_when(&account, true));
        // In another mailbox's folder (a shared one): from that mailbox, which isn't written to.
        let from = a.folder.as_ref().map(|k| self.reply_from(k, &parsed)).unwrap_or_default();
        let mut me = self.me(&account);
        me.extend(addr::parse_list(&from).unwrap_or_default().into_iter().map(|a| a.email));
        let raw = a.raw;
        // The pictures in the quoted message go with it (they showed as "[picture]", issue #10).
        let (inline, quoted, given) = raw.as_deref().map(|raw| mime::quoted_pictures_given(&mut parsed, raw)).unwrap_or_default();
        // Written in HTML, the original goes as it came, its columns and all (the editor's text
        // has no tables), after who sent it to whom and when, which stay the text's: as Outlook
        // quotes it, changed where it stands.
        let html = raw.as_deref().filter(|_| parsed.had_html).and_then(mime::html_body).unwrap_or_default();
        let quote = shown.and_then(|shown| Quote::of(a.key.clone(), shown, &parsed, &given, &html)).map(Arc::new);
        let (d, styles) = match quote {
            Some(_) => mime::reply_head_doc(&parsed, mode, &me, &self.clock, &sig, &self.quote_words),
            None => mime::reply_doc(&parsed, mode, &me, &self.clock, &sig, &self.quote_words),
        };
        // Whoever it goes to, as worked out above (one's own message goes to its recipients):
        // a name alone can't be written to.
        if a.text_first && d.to.iter().chain(&d.cc).any(|a| a.email.trim().is_empty()) {
            self.whole_here()?;
        }
        let id = self.fresh_id();
        let mut attachments = Vec::new();
        if mode == ReplyMode::Forward
            && let Some(raw) = &raw
        {
            // Pictures the quote shows go in it; any other, inline or not, as a file (a picture
            // sent inline beside plain text was lost).
            for a in parsed.attachments.iter().filter(|a| !quoted.contains(&a.index)) {
                if let Some(out) = mime::attachment_out(raw, a.index) {
                    attachments.push(OutAttachment { name: a.name.clone(), ..out });
                }
            }
        }
        let read_receipt = self.read_receipt_from(&account);
        self.open_compose(Compose {
            id,
            account,
            from,
            signature: sig,
            to: addr::format_field(&d.to),
            cc: addr::format_field(&d.cc),
            subject: d.subject,
            body: d.body,
            styles,
            in_reply_to: d.in_reply_to,
            references: d.references,
            size: self.prefs.compose_size,
            html: self.prefs.compose_html,
            read_receipt,
            attachments,
            inline,
            mode: Some(mode),
            source: a.source,
            // An answer to encrypted mail quotes it: encrypted too, and signed, when it can be.
            sign: encrypted,
            encrypt: encrypted,
            came_as: a.came_as,
            window: a.window,
            quote,
            ..Default::default()
        });
        self.style_signature();
        if let Some(c) = self.compose.as_mut() {
            c.started = Some(c.fingerprint());
        }
        Ok(serde_json::json!({ "compose": id }))
    }
}

/// What an answer is made from ([`Session::answer`]): a message as it's read.
pub(crate) struct Answered {
    /// The message: the quote's pictures are found by it.
    pub(crate) key: MessageKey,
    pub(crate) parsed: Arc<mime::Parsed>,
    /// Its source as written (its signature and encryption taken off), if it's here.
    pub(crate) raw: Option<Vec<u8>>,
    /// How it came signed or encrypted (S/MIME or OpenPGP), and whether encrypted: the answer is
    /// too, when the account can.
    pub(crate) came_as: Option<Scheme>,
    pub(crate) encrypted: bool,
    /// The account it's answered from, and the folder that says from which mailbox (a shared
    /// one's) when there's one.
    pub(crate) account: String,
    pub(crate) folder: Option<MessageKey>,
    /// The message in a folder marked answered or forwarded once it goes; none for one apart.
    pub(crate) source: Option<MessageKey>,
    /// Only its text is here yet (the rest is fetched when the answer needs it).
    pub(crate) text_first: bool,
    /// Written in a window of its own.
    pub(crate) window: bool,
}

impl Session {
    /// Forward the open message as an attachment, as Outlook's More › Forward as Attachment: the
    /// original goes along whole (an `.eml`), the new message holds only the signature.
    pub fn forward_as_attachment(&mut self) -> CmdResult {
        self.whole_here()?;
        let r = self.reading.clone().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        // Shown (the command's `when`), but neither kept nor held (past the cap): it won't come.
        let raw = self.kept_or_held(&r.key).ok_or_else(|| CmdError::Failed(crate::NOT_DOWNLOADED.into()))?;
        let out = self.reply_compose(ReplyMode::Forward)?;
        // The signature of the account it goes from (not the data file it's in).
        let from = self.compose.as_ref().map_or(r.key.account.clone(), |c| c.account.clone());
        let sig = self.signature_in_message(&self.signature_when(&from, true));
        let subject = r.parsed.as_ref().map(|p| p.subject.trim().to_string()).unwrap_or_default();
        let name = format!("{}.eml", if subject.is_empty() { "message" } else { subject.as_str() });
        if let Some(c) = self.compose.as_mut() {
            c.set_text(if sig.is_empty() { String::new() } else { format!("\n\n{sig}") });
            c.signature = sig;
            c.quote = None;
            c.attachments = vec![OutAttachment::message(name, raw)];
        }
        self.style_signature();
        Ok(out)
    }

    pub(super) fn compose_draft(&self, c: &Compose, ids: &mut mime::rich::mention::MentionIds) -> Result<mime::Draft, CmdError> {
        let parse = |field: &str, s: &str| addr::parse_list(s).map_err(|bad| CmdError::Params(format!("{field}: not an email address: {bad}")));
        // A signature written in HTML goes as it was written, where its text stands (one that
        // stands as itself already went in); the original kept as it came after it all.
        // That of the account, and not another's: its code never goes in place of words the message shows.
        let its = |a: &&AccountState| [false, true].into_iter().any(|dashes| signature_block(&a.config.signature, dashes) == c.signature);
        let raw = self.account(&c.account).filter(its).map(|a| a.config.signature_raw_html.clone()).unwrap_or_default();
        // With tables pasted in (issue #268), own_bodies puts the raw signature around them itself;
        // without, that path would write the HTML from the text alone and drop them.
        let (body, html, inline) = c.own_bodies(&raw, ids);
        let html = if raw.trim().is_empty() || c.plain || c.body.contains(mime::rich::SIGNATURE) || !c.tables.is_empty() {
            html
        } else {
            with_html_signature(c, &raw, ids).or(html)
        };
        // Its Nextcloud links told of after what was written (a failed one left out).
        let (body, html) = self.with_links_block(c, body, html);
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
            // Exchange alone carries voting buttons.
            voting: if self.account(&c.account).is_some_and(|a| a.config.ews.is_some()) { c.voting.clone() } else { String::new() },
            seven_bit: false,
        })
    }

    pub(super) fn compose_bytes(&mut self, c: &Compose, d: &mime::Draft) -> Result<(Vec<u8>, String), CmdError> {
        self.compose_bytes_as(c, d, None).map(|(raw, email, _)| (raw, email))
    }

    /// [`Session::compose_bytes`] under the `Message-ID` given (a new one without), and that id.
    fn compose_bytes_as(&mut self, c: &Compose, d: &mime::Draft, mid: Option<&str>) -> Result<(Vec<u8>, String, String), CmdError> {
        let (from, email, mid) = self.sender_and_id(c, mid)?;
        let raw = mime::build(d, &from, self.clock.now, &mid).map_err(CmdError::Failed)?;
        Ok((raw, email, mid))
    }

    /// Who `c` is from, the account's own address (the envelope's sender), and the `Message-ID`
    /// it goes under (`mid`, a new one without).
    fn sender_and_id(&mut self, c: &Compose, mid: Option<&str>) -> Result<(EmailAddress, String, String), CmdError> {
        let acc = self.account(&c.account).ok_or_else(|| CmdError::Failed("the sending account is gone".into()))?;
        // The account signs in and hands it over (the envelope's sender), whoever it's from.
        let email = acc.config.email.clone();
        let from = self.compose_from(c);
        let mid = match mid {
            Some(m) => m.to_string(),
            None => mime::new_message_id(&email, self.clock.now, self.random()),
        };
        Ok((from, email, mid))
    }

    /// What to look at before `c` goes ([`SendCheck`]).
    pub fn send_checks(&mut self, c: &Compose, d: &mime::Draft) -> Vec<SendCheck> {
        let mut found = Vec::new();
        let known = self.known_domains();
        for a in d.to.iter().chain(&d.cc).chain(&d.bcc) {
            if let Some(like) = lookalike::imitates(&lookalike::domain_of(&a.email), &known)
                && found.len() < 20
            {
                found.push(SendCheck::Lookalike { address: a.email.trim().to_string(), like: like.to_string() });
            }
        }
        let mine = self.account(&c.account).map(|a| lookalike::domain_of(&a.config.email)).unwrap_or_default();
        let mut people = BTreeSet::new();
        for a in d.to.iter().chain(&d.cc) {
            let domain = lookalike::domain_of(&a.email);
            if domain.is_empty() || domain == mine {
                continue;
            }
            people.insert(if lookalike::is_mail_service(&domain) { a.email.trim().to_lowercase() } else { domain });
        }
        if people.len() >= EXPOSED_FROM {
            found.push(SendCheck::Exposed { count: people.len() });
        }
        // Something said to be attached, and nothing is: the words the user wrote alone, not the
        // signature, nor a reply's subject as it came, nor the original under it.
        if d.attachments.is_empty() && c.links.is_empty() && self.prefs.attachment_reminder {
            let (own, subject) = reminder::own_words(c, &self.quote_words);
            if reminder::mentions_attachment(subject, &own) {
                found.push(SendCheck::MissingAttachment);
            }
        }
        found.extend(Self::link_checks(c));
        found.extend(self.option_checks(c));
        found
    }

    /// Everyone in To and Cc moved to Bcc, with the sender in To: each gets the message without
    /// seeing who else did.
    pub fn hide_recipients(&mut self) -> CmdResult {
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let me = self.compose_from(c).to_string();
        let c = self.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let moved: Vec<&str> = [c.to.as_str(), c.cc.as_str(), c.bcc.as_str()]
            .into_iter()
            .map(|f| f.trim().trim_end_matches(';').trim())
            .filter(|f| !f.is_empty())
            .collect();
        c.bcc = moved.join("; ");
        c.to = if me.is_empty() { String::new() } else { format!("{me}; ") };
        c.cc.clear();
        c.show_cc = true;
        Ok(serde_json::json!({ "bcc": c.bcc }))
    }

    /// Send the message being written. Unless `checked`, it's held when [`Session::send_checks`]
    /// finds anything, and the answer says what (`{"check": [...]}`).
    pub fn send_compose(&mut self, allow_empty_subject: bool, checked: bool) -> CmdResult {
        // Encryption following the recipients: as they are now.
        if self.compose.as_ref().is_some_and(|c| c.encrypt_auto) {
            self.encryption_reach();
        }
        let c = self.compose.clone().ok_or_else(|| CmdError::Disabled("nothing to send".into()))?;
        if c.sending {
            return Err(CmdError::Disabled("already sending".into()));
        }
        self.can_send(&c.account)?;
        let mut ids = self.mention_ids();
        let mut d = self.compose_draft(&c, &mut ids)?;
        if d.recipients().is_empty() {
            return Err(CmdError::Params("add at least one recipient".into()));
        }
        if d.subject.is_empty() && !allow_empty_subject {
            return Err(CmdError::Params("the subject is empty (send with {\"allowEmptySubject\": true} to send anyway)".into()));
        }
        // Where the photos were taken stays with the sender (the draft keeps them as attached).
        if !self.prefs.keep_photo_location {
            for a in &mut d.attachments {
                if let Some(clean) = mime::without_location(&a.data) {
                    a.data = clean;
                }
            }
        }
        if !checked {
            let found = self.send_checks(&c, &d);
            if !found.is_empty() {
                return Ok(serde_json::json!({ "check": found }));
            }
        }
        // A bank account number never seen in sent mail is warned about (not held).
        let html = d.html.clone().unwrap_or_default();
        self.iban_outgoing(&c.account, &d.body, &html);
        // Signed or encrypted (S/MIME or OpenPGP): its parts must reach the reader byte for byte.
        if c.sign || c.encrypt {
            d.seven_bit = true;
        }
        // An Exchange account's OpenPGP key goes attached too, to whoever hasn't had it: its server
        // may take the Autocrypt header off on the way.
        self.with_key_attached(&c, &mut d);
        let (raw, from) = self.compose_bytes(&c, &d)?;
        // The account's OpenPGP key goes along, for answers to be encrypted (Autocrypt).
        let raw = self.with_autocrypt(&c, raw);
        // Written to: suggested first from now on, as Outlook's AutoComplete list does.
        let written: Vec<EmailAddress> = d.to.iter().chain(&d.cc).chain(&d.bcc).cloned().collect();
        self.contacts_sent(&written);
        self.remember_sender(&c);
        let recipients = d.recipients();
        if let Some(job) = self.protect_job(&c, &raw, &recipients, &from)? {
            self.jobs.push(job);
            self.mark_sending(c.id);
            return Ok(serde_json::json!({ "protecting": c.id }));
        }
        self.deliver(&c, raw, from, recipients)
    }

    fn mark_sending(&mut self, id: u64) {
        for cm in self.compose.iter_mut().chain(self.composes.iter_mut()).filter(|x| x.id == id) {
            cm.sending = true;
            cm.error = None;
            cm.maybe_sent = false;
        }
    }

    /// `c` as `raw` (signed or encrypted already, if it's to be), on its way: into the Outbox for
    /// later, filed in Sent in the sample mailbox, or handed to the network layer. From an
    /// account that can't send ([`SendBlock`]), refused: nothing goes, nothing says it went.
    pub(super) fn deliver(&mut self, c: &Compose, raw: Vec<u8>, from: String, recipients: Vec<String>) -> CmdResult {
        self.can_send(&c.account)?;
        let local = self.account(&c.account).is_some_and(AccountState::is_local);
        let options = self.send_options(c);
        let sent_folder = self.sent_copy_folder(&c.account, &options);
        // Flagged to follow up: its copy in Sent looked for, then a reply to it.
        let goes = c.send_after.filter(|at| *at > self.clock.now && !local).unwrap_or(self.clock.now);
        self.watch_for_reply(c, &raw, goes);
        // Delay Delivery: into the Outbox, sent once it's time (the app has to be running then).
        // Microsoft 365 and Exchange keep it on the server instead, as Outlook leaves it: it's
        // handed over with its time at once (and kept here until the server has it, or while the
        // account is offline).
        if let Some(at) = c.send_after.filter(|at| *at > self.clock.now && !local) {
            // Its copy going elsewhere than Sent, it's kept here: the server, sending it by itself,
            // would only know of Sent Items.
            let usual_copy = options.copy.is_usual();
            let item =
                OutboxItem { id: c.id, from, recipients, sent_folder, queued: self.clock.now, attempts: 0, error: None, not_before: at, options };
            let store = self.store.as_ref().ok_or_else(|| CmdError::Failed("there is nowhere to keep it".into()))?;
            store.outbox_add(&c.account, &item, &raw).map_err(|e| CmdError::Failed(format!("the Outbox couldn't keep it: {e}")))?;
            if self.account(&c.account).is_some_and(|a| a.config.server_holds_delayed()) {
                self.jobs.push(Job::FlushOutbox { account: c.account.clone() });
            }
            self.after_outbox_change();
            self.finish_sent(c, false);
            // finish_sent says "sent"; it isn't yet.
            self.notices.pop();
            if self.server_may_have(&c.account) && usual_copy {
                self.notice_with("It will be sent {when}", &[("when", &quatrelle_model::dates::full_time(at, &self.clock))], false);
            } else {
                self.waits_here(at);
            }
            return Ok(serde_json::json!({ "queued": c.id, "sendAfter": at }));
        }
        if local {
            // Not kept in Sent: the message stays open, its draft too.
            if let Some(folder) = sent_folder.as_ref().filter(|_| options.copy != quatrelle_model::SentCopy::None) {
                self.file_locally(&c.account, folder, &raw, true)?;
                self.follow_up_reloaded(&c.account, folder);
            }
            self.finish_sent(c, true);
            return Ok(serde_json::json!({ "sent": c.id, "local": true }));
        }
        self.jobs.push(Job::Send { account: c.account.clone(), id: c.id, raw, from, recipients, sent_folder, options });
        self.mark_sending(c.id);
        Ok(serde_json::json!({ "sending": c.id }))
    }

    pub(super) fn save_pending_marks(&self) {
        if self.docs_unread.contains(PENDING_MARKS) {
            return;
        }
        let Some(store) = &self.store else { return };
        let list: Vec<(u64, &MessageKey, &Flag)> = self.pending_marks.iter().map(|(id, (k, f, _))| (*id, k, f)).collect();
        if let Err(e) = store.save_doc(PENDING_MARKS, &list) {
            log::warn!("{PENDING_MARKS}: {e}");
        }
        if self.docs_unread.contains(PENDING_REPLY_ALL) {
            return;
        }
        let to_all: Vec<u64> = self.pending_marks.iter().filter(|(_, (_, f, all))| *all && *f == Flag::Answered).map(|(id, _)| *id).collect();
        if let Err(e) = store.save_doc(PENDING_REPLY_ALL, &to_all) {
            log::warn!("{PENDING_REPLY_ALL}: {e}");
        }
    }

    /// The compose is finished. `delivered`: the server accepted it, so the original gets its
    /// Replied (to all) or Forwarded flag now; otherwise it sits in the Outbox and the flag is
    /// owed until delivery.
    pub(super) fn finish_sent(&mut self, c: &Compose, delivered: bool) {
        if let (Some(src), Some(mode)) = (&c.source, c.mode) {
            let flag = if mode == ReplyMode::Forward { Flag::Forwarded } else { Flag::Answered };
            let all = mode == ReplyMode::ReplyAll;
            if delivered {
                self.mark_original(src.clone(), flag, all);
            } else if self.pending_marks.len() < 1000 {
                self.pending_marks.insert(c.id, (src.clone(), flag, all));
                self.save_pending_marks();
            }
        }
        self.cloud_note_sent(c);
        self.remove_saved_copies(c);
        self.remind_link_passwords(c);
        if self.compose.as_ref().is_some_and(|x| x.id == c.id) {
            self.compose = None;
        }
        self.composes.retain(|x| x.id != c.id);
        self.sent_away.retain(|x| x.id != c.id);
        self.set_aside.retain(|x| x.id != c.id);
        self.mail_tips.remove(&c.id);
        self.notice(c.sent_words(), false);
    }

    /// A reply or forward delivered: its original marked replied to or forwarded. Exchange keeps
    /// the last thing done with a message, and Outlook shows that one: there the other arrow
    /// goes first (the server, told the new one, has no use for that change). IMAP and JMAP keep
    /// both marks, each a fact of its own. `all`: a reply to all (`\Answered` with
    /// `$RepliedAll`); on Exchange a reply after one takes Answered off first, for the reply to
    /// all's mark to go with it (the server makes nothing of that either).
    pub(super) fn mark_original(&mut self, key: MessageKey, flag: Flag, all: bool) {
        // Its account gone (moved to Microsoft Graph as another, removed): nothing to mark, and
        // nothing written in its place.
        if self.account(&key.account).is_none() {
            return;
        }
        let exchange = self.account(&key.account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some());
        let other = if flag == Flag::Forwarded { Flag::Answered } else { Flag::Forwarded };
        let all = all && flag == Flag::Answered;
        let (other_on, to_all) = self.summary(&key).map_or((false, false), |m| (other.get(&m.flags), m.flags.replied_all()));
        let account = key.account.clone();
        if exchange && other_on {
            self.apply_op(&account, Op::SetFlag { keys: vec![key.clone()], flag: other, on: false, all: false });
        }
        if exchange && flag == Flag::Answered && !all && to_all {
            self.apply_op(&account, Op::SetFlag { keys: vec![key.clone()], flag, on: false, all: false });
        }
        self.apply_op(&account, Op::SetFlag { keys: vec![key], flag, on: true, all });
    }

    /// File a message in a local account's folder; returns its key. A folder that can't be read,
    /// or a source that can't be kept, changes nothing: the folder was saved as if empty (its
    /// mail gone), or listed a message that had no source.
    pub(super) fn file_locally(&mut self, account: &str, folder: &str, raw: &[u8], seen: bool) -> Result<MessageKey, CmdError> {
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("there is nowhere to keep it".into()))?;
        // The folder read after the marks made before.
        self.finish_local_marks();
        let failed = |e: quatrelle_store::StoreError| CmdError::Failed(format!("The message couldn't be kept in {folder}: {e}"));
        let mut st = store.load_folder(account, folder).map_err(failed)?;
        if st.validity == 0 {
            st.validity = 1;
        }
        let mut next = st.free_uid(account, folder).map_err(failed)?;
        let uid = quatrelle_store::FolderState::take_uid(&mut next, account, folder).map_err(failed)?;
        st.uid_next = next;
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: st.validity, uid };
        let flags = quatrelle_model::Flags { seen, draft: !seen, ..Default::default() };
        let size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
        let s = mime::summary_from_full(raw, key.clone(), flags, size, self.clock.now);
        store.write_body(&key, raw).map_err(failed)?;
        st.messages.push(s);
        sort_newest_first(&mut st.messages);
        store.save_folder(account, folder, &st).map_err(failed)?;
        self.reload_folder(account, folder);
        self.recount_local(account, Some(&[folder.to_string()]));
        self.refresh_list();
        Ok(key)
    }
}

/// Whether an answer can be written from a message's text alone, as far as its content goes. It
/// can't quote pictures not here yet (a `cid:` the text names counts: Microsoft Graph's inline
/// files read as plain ones until the whole message comes), nor forward what's still coming.
fn answerable_from_text(p: &Parsed, mode: ReplyMode) -> bool {
    let pictures = p.attachments.iter().any(|a| a.inline) || p.images.iter().any(|i| i.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("cid:")));
    mode != ReplyMode::Forward && !pictures
}
