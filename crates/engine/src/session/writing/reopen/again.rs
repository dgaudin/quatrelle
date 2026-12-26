// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message taken up as one being written: one's own sent again (`mail.resend`), corrected or to
//! more people, or any message made the start of a new one (`mail.editAsNew`). Its recipients,
//! subject, text with its look, pictures, files and importance open in a window to write in, no
//! line over them saying who wrote what; a new message, under a `Message-ID` and a date of its
//! own, and nothing goes before Send.
//!
//! What's hostile: all of the message. Unlike a draft ([`Session::compose_from_saved`]) it isn't
//! what the user saved here, and even one from their own address may be a forgery. So:
//! - it goes from the user, never from whoever wrote it, which is said before it opens
//!   ([`AgainAsk::NotYours`]); an address that failed its domain's check isn't taken for theirs;
//! - of someone else's, only what the window shows is taken: not its Bcc, its Reply-To, its
//!   receipt nor its thread; of one's own those come too, each shown in its row;
//! - no header Quatrelle writes in drafts is read (their links, the message they answer);
//! - its HTML is cleaned as a forward's is ([`mime::layout::quote_html`]), after the text its reader
//!   hides is taken out ([`mime::without_hidden`]): what the user doesn't see doesn't go in their
//!   name. Nothing is loaded from the web;
//! - its size, its files and a stranger's list of recipients are bounded, and its files are read
//!   from it in one go.
//!
//! What it protects: the user's name on the message, what was encrypted (never sent in the clear
//! without a word), and who gets it.

use mime::layout::{Block, inline_css, quote_html};

use super::*;
use crate::session::security::is_encrypted;

/// The most files taken up with a message.
pub const AGAIN_FILES_MAX: usize = 256;
/// The most recipients taken up from someone else's message; past it, none are.
pub const AGAIN_PEOPLE_MAX: usize = 1000;
/// The most marked parts (pasted tables, a signature) told apart in a message's HTML.
const MARKS_MAX: usize = 64;

const DRAFT: &str = "this message is a draft: open it to carry on writing it";
const WAITING: &str = "this message is still in the Outbox: open it there to change it";
const MEETING: &str =
    "a meeting's message can't be sent again as mail: change the meeting in the calendar, which tells its guests, or forward the invitation";
const SEALED: &str = "this message is encrypted: open it and let it be decrypted first";
const TOO_BIG: &str = "this message is too big to start a new one from: save its files, then attach them to a new message";
const TOO_MANY_FILES: &str = "this message has too many files to start a new one from: save them, then attach those you need";
const UNREADABLE: &str = "this message can't be read";
const NO_SENDER: &str = "no account here can send mail: add one first";

/// Why a message isn't taken up (said in the interface's language: the catalogs have them).
pub const AGAIN_REFUSALS: [&str; 8] = [DRAFT, WAITING, MEETING, SEALED, TOO_BIG, TOO_MANY_FILES, UNREADABLE, NO_SENDER];

/// Something to say before a message is taken up (`mail.resend` and `mail.editAsNew` answer
/// with these, and do it once run with `confirmed`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AgainAsk {
    /// Someone else wrote it: `author`; it would go from the user, as `from`.
    NotYours { author: String, from: String },
    /// It came encrypted, and nothing here encrypts what goes from that account.
    NotEncrypted,
    /// It came signed, and the new one isn't.
    NotSigned,
    /// Too many recipients for a stranger's list to be taken up: they're left out.
    People { count: usize },
}

/// A message to take up: its key, its source with its protection taken off, and what that
/// protection was.
struct Taken {
    key: MessageKey,
    raw: Vec<u8>,
    came_as: Option<Scheme>,
    signed: bool,
    encrypted: bool,
    /// The folder's message whose account and mailbox answer for it (none: a message file).
    folder: Option<MessageKey>,
}

/// A part of a message's HTML as it's taken up: with what it hides left out, its pictures under
/// the new message's `cid:`s.
#[derive(Clone)]
struct Part {
    html: String,
    shown: mime::Parsed,
    parsed: mime::Parsed,
    inline: Vec<mime::InlinePicture>,
    /// The attachments its text shows.
    used: Vec<usize>,
    given: Vec<(String, String)>,
}

impl Part {
    fn of(p: &mime::Parsed, raw: &[u8], html: &str) -> Part {
        let html = seen(html);
        let shown = mime::quoted_part(p, &html);
        let mut parsed = shown.clone();
        let (inline, used, given) = mime::quoted_pictures_given(&mut parsed, raw);
        Part { html, shown, parsed, inline, used, given }
    }

    /// Kept as it came, to be changed where it stands.
    fn kept(&self, key: &MessageKey) -> Option<Arc<Quote>> {
        Quote::of(key.clone(), Arc::new(self.shown.clone()), &self.parsed, &self.given, &self.html).map(Arc::new)
    }

    /// A piece of its HTML cleaned to go in the new message.
    fn clean(&self, html: &str) -> String {
        quote_html(&seen(html), &self.given, &self.shown.trackers.pictures)
    }

    /// Its pictures go into `c`, and its files that are among them into `used`.
    fn give(self, c: &mut Compose, used: &mut HashSet<usize>) {
        used.extend(self.used);
        for p in self.inline {
            if !c.inline.iter().any(|x| x.cid == p.cid) {
                c.inline.push(p);
            }
        }
    }
}

/// `html` as its reader sees it: its style sheet written into its tags, what it hides left out.
fn seen(html: &str) -> String {
    mime::without_hidden(&inline_css(html))
}

/// Whether `html` is laid out in columns, which the editor's text can't hold.
fn in_columns(html: &str) -> bool {
    mime::layout::html_layout(&inline_css(html)).iter().any(|b| matches!(b, Block::Table(_)))
}

/// `html` with each piece `f` gives in its place, the parts Quatrelle marks in what it sends (its
/// pasted tables, a signature in HTML) kept marked, each a piece of its own.
fn piecewise(html: &str, f: &mut dyn FnMut(&str, bool) -> String) -> String {
    let mut out = String::new();
    let mut rest = html.to_string();
    for _ in 0..MARKS_MAX {
        let first = [mime::TABLE_CLASS, mime::SIGNATURE_CLASS]
            .into_iter()
            .filter_map(|class| mime::split_marked(&rest, class).map(|parts| (class, parts)))
            .min_by_key(|(_, (before, _, _))| before.len());
        let Some((class, (before, inner, after))) = first else { break };
        out.push_str(&f(&before, false));
        out.push_str(&format!("<div class=\"{class}\">{}</div>", f(&inner, true)));
        rest = after;
    }
    out.push_str(&f(&rest, false));
    out
}

impl Session {
    /// Take message `key` (else the one open) up as one being written: sent again when it's the
    /// user's own, a new message started from it otherwise, or with `as_new`. Unless
    /// `confirmed`, what's to be known first is answered (`{"ask": [...]}`) and nothing opens.
    pub fn take_up_again(&mut self, key: Option<MessageKey>, as_new: bool, confirmed: bool) -> CmdResult {
        let failed = |m: &str| CmdError::Failed(m.into());
        let t = self.to_take_up(key)?;
        let p = mime::parse(&t.raw).ok_or_else(|| failed(UNREADABLE))?;
        if self.about_a_meeting(&p, &t.raw) {
            return Err(failed(MEETING));
        }
        if p.attachments.len() > AGAIN_FILES_MAX {
            return Err(failed(TOO_MANY_FILES));
        }
        let html = mime::html_body(&t.raw).filter(|h| p.had_html && !h.trim().is_empty());
        if html.as_ref().unwrap_or(&p.text).chars().nth(mime::HTML_MAX).is_some() {
            return Err(failed(TOO_BIG));
        }
        let own = self.own_sender(&t, &p);
        let mine = own.is_some();
        let (account, from) = match own {
            Some(from) => from,
            None => self.sender_for(&t, &p)?,
        };
        if self.send_block(&account).is_some() {
            return Err(failed(NO_SENDER));
        }
        // Its protection is put back as it goes, where the account can.
        let can = match t.came_as {
            Some(Scheme::Pgp) => self.pgp_active(&account),
            Some(_) => self.identity(&account).is_some(),
            None => false,
        };
        let (sign, encrypt) = (can && (t.encrypted || (mine && t.signed)), can && t.encrypted);
        let people = p.to.len().saturating_add(p.cc.len());
        let crowd = !mine && people > AGAIN_PEOPLE_MAX;
        let mut c = Compose { id: self.fresh_id(), account, from, came_as: t.came_as, sign, encrypt, ..Default::default() };
        let mut asks = Vec::new();
        if !mine {
            asks.push(AgainAsk::NotYours { author: p.from.to_string(), from: self.compose_from(&c).to_string() });
        }
        if t.encrypted && !encrypt {
            asks.push(AgainAsk::NotEncrypted);
        } else if t.signed && !sign {
            asks.push(AgainAsk::NotSigned);
        }
        if crowd {
            asks.push(AgainAsk::People { count: people });
        }
        if !confirmed && !asks.is_empty() {
            return Ok(serde_json::json!({ "ask": asks, "key": t.key.to_id() }));
        }
        let (importance, receipt, _) = mime::sending_options(&t.raw);
        c.importance = importance;
        c.subject = mime::clean_subject(&p.subject);
        if !crowd {
            (c.to, c.cc) = (addr::format_field(&p.to), addr::format_field(&p.cc));
        }
        c.read_receipt = if mine { receipt } else { self.read_receipt_from(&c.account) };
        if mine {
            (c.bcc, c.show_cc) = (addr::format_field(&p.bcc), !p.bcc.is_empty());
            (c.reply_to, c.show_reply_to) = (addr::format_field(&p.reply_to), !p.reply_to.is_empty());
            c.voting = self.summary(&t.key).map(|m| m.voting.join(";")).unwrap_or_default();
            // What it says of itself; when it stopped being worth reading isn't said of this one.
            let (sensitivity, expires) = mime::written_properties(&t.raw);
            c.options.sensitivity = sensitivity;
            // As its copy says ([`mime::note_delivery_receipt`]).
            c.options.send.delivery_receipt = mime::sent_says(&t.raw).is_some_and(|s| s.delivery_receipt);
            c.options.expires = if expires > self.clock.now { expires } else { 0 };
            if !as_new {
                // The same message again: in its conversation, where it was.
                (c.in_reply_to, c.references) = (p.in_reply_to.clone(), p.references.clone());
            }
        }
        // From a message's own window, in a window of its own, as Outlook opens it.
        c.window = self.prefs.new_mail_window || self.own_windows.acting.is_some() || t.folder.as_ref() != Some(&t.key);
        take_body(&mut c, &t, &p, html.as_deref(), mine);
        if mine {
            self.recognise_signature(&mut c);
        }
        let id = c.id;
        self.open_compose(c);
        if let Some(c) = self.compose.as_mut() {
            // Left as it came, there's nothing to keep, as a reply left so.
            c.started = Some(c.fingerprint());
        }
        if encrypt {
            self.notice("The message was encrypted: this one is set to be encrypted too", false);
        } else if sign {
            self.notice("The message was signed: this one is set to be signed again as it's sent", false);
        }
        Ok(serde_json::json!({ "compose": id }))
    }

    /// The message to take up, `key` or the one open: its source as it's read, or why it isn't.
    fn to_take_up(&self, key: Option<MessageKey>) -> Result<Taken, CmdError> {
        let failed = |m: &str| CmdError::Failed(m.into());
        let key = key.or_else(|| self.reading.as_ref().map(|r| r.key.clone())).ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        let apart = self.loose(&key);
        let stored = match apart {
            Some(l) => l.raw.to_vec(),
            None => {
                if key.folder == OUTBOX {
                    return Err(failed(WAITING));
                }
                let in_drafts = self.folder(&key.account, &key.folder).is_some_and(|f| f.role == FolderRole::Drafts);
                if in_drafts || self.summary(&key).is_some_and(|m| m.flags.draft) {
                    return Err(failed(DRAFT));
                }
                self.kept_or_held(&key).ok_or_else(|| self.why_not_here(&key))?
            }
        };
        if stored.len() > crate::HELD_SOURCE_MAX {
            return Err(failed(TOO_BIG));
        }
        let scheme = if mime::smime::is_protected(&stored) && matches!(mime::smime::protection(&stored), mime::smime::Protection::None) {
            Scheme::Pgp
        } else {
            Scheme::Smime
        };
        let (raw, signed, encrypted) = self.as_written(&key, stored);
        if is_encrypted(&raw) {
            return Err(failed(SEALED));
        }
        // An email that came inside another has that one's protection too.
        let outer = apart.map(|l| (l.encrypted, l.came_as)).unwrap_or_default();
        let came_as = if signed || encrypted { Some(scheme) } else { outer.1 };
        let folder = match apart {
            Some(l) => l.outer.clone(),
            None => Some(key.clone()),
        };
        Ok(Taken { key, raw, came_as, signed, encrypted: encrypted || outer.0, folder })
    }

    /// Why the source of `key` isn't here: on its way, or it won't come.
    fn why_not_here(&self, key: &MessageKey) -> CmdError {
        let open = self.reading.iter().chain(&self.windows).find(|r| &r.key == key);
        CmdError::Failed(match open {
            Some(r) if r.text_first => r.error.clone().unwrap_or_else(|| crate::STILL_COMING.into()),
            Some(r) if r.parsed.is_none() && r.error.is_none() => crate::STILL_DOWNLOADING.into(),
            _ => crate::NOT_DOWNLOADED.into(),
        })
    }

    /// Whether `raw` (`p` as parsed) is a meeting's message: an invitation, a change, an answer. Sent again as
    /// mail it would invite people to a meeting whose answers go nowhere.
    fn about_a_meeting(&self, p: &mime::Parsed, raw: &[u8]) -> bool {
        use quatrelle_model::MessageKind::{MeetingAccepted, MeetingCanceled, MeetingDeclined, MeetingRequest, MeetingTentative};
        if crate::session::invite::calendar_part(p).is_none() {
            return false;
        }
        matches!(mime::message_kind(raw), MeetingRequest | MeetingCanceled | MeetingAccepted | MeetingDeclined | MeetingTentative)
            || self
                .calendar_in(raw)
                .and_then(|(cal, _)| cal.method)
                .is_some_and(|m| !m.trim().is_empty() && !m.trim().eq_ignore_ascii_case("PUBLISH"))
    }

    /// Whether message `key` was sent by the user, as far as its row says: what the menus call
    /// what they'd do with it.
    pub fn sent_by_me(&self, key: &MessageKey) -> bool {
        match self.loose(key) {
            Some(_) => false,
            None => self.went_from_here(key) && self.summary(key).is_some_and(|m| self.sender_named(Some(key), &m.from.email).is_some()),
        }
    }

    /// The account and address (empty: its own) the message `t` of the user's own went from; none
    /// for someone else's, for one whose sender the receiving server didn't believe, and for one
    /// that isn't where what's sent is kept ([`Session::went_from_here`]).
    fn own_sender(&self, t: &Taken, p: &mime::Parsed) -> Option<(String, String)> {
        let here = self.loose(&t.key).is_none() && self.went_from_here(&t.key);
        if p.dmarc_failed || !here { None } else { self.sender_named(t.folder.as_ref(), &p.from.email) }
    }

    /// Whether message `key` is where what's sent from here is kept: Sent Items, or the Outbox of an
    /// account on this computer alone. Anywhere else the user's address in its From proves nothing:
    /// it's anyone's to write, and few servers note that they didn't believe it.
    fn went_from_here(&self, key: &MessageKey) -> bool {
        self.folder(&key.account, &key.folder).is_some_and(|f| match f.role {
            FolderRole::Sent => true,
            FolderRole::Outbox => self.account(&key.account).is_some_and(|a| a.is_local()),
            _ => false,
        })
    }

    /// The account and address the user sends from as `email`: the message's own account first.
    /// One with no address (Exchange's own, kept as a name) is theirs in their Sent Items.
    fn sender_named(&self, folder: Option<&MessageKey>, email: &str) -> Option<(String, String)> {
        let email = email.trim();
        if email.is_empty() {
            let k = folder.filter(|k| self.folder(&k.account, &k.folder).is_some_and(|f| f.role == FolderRole::Sent))?;
            let owner = self.account(&k.account).and_then(|a| a.folder_mailbox(&k.folder)).unwrap_or_default();
            return Some((self.sending_account(k.account.clone()), owner));
        }
        let mut found: Vec<Sender> = self.senders().into_iter().filter(|s| s.email.trim().eq_ignore_ascii_case(email)).collect();
        found.sort_by_key(|s| (self.send_block(&s.account).is_some(), folder.is_none_or(|k| k.account != s.account)));
        found.into_iter().next().map(|s| (s.account, s.from))
    }

    /// The account and address a new message started from someone else's goes from: as an answer
    /// to it would (from the shared mailbox it's in, when it's in one).
    fn sender_for(&self, t: &Taken, p: &mime::Parsed) -> Result<(String, String), CmdError> {
        let account = match &t.folder {
            Some(k) => k.account.clone(),
            None => self.current_account().map(|a| a.config.id.clone()).ok_or_else(|| CmdError::Failed(NO_SENDER.into()))?,
        };
        let from = t.folder.as_ref().map(|k| self.reply_from(k, p)).unwrap_or_default();
        Ok((self.sending_account(account), from))
    }
}

/// The text of message `t` into `c`, with its look, its pictures and its files: into the text being
/// written where it flows as one, kept as it came and changed where it stands where it's laid out
/// in columns. `mine`: the parts Quatrelle marks in what it sends are read as such.
fn take_body(c: &mut Compose, t: &Taken, p: &mime::Parsed, html: Option<&str>, mine: bool) {
    let mut used: HashSet<usize> = HashSet::new();
    match html {
        None => c.set_text(p.text.clone()),
        Some(html) => {
            c.html = true;
            // The original under a reply of one's own stays under it.
            let split = if mine { mime::split_marked(html, mime::QUOTE_CLASS) } else { None };
            let (text, under) = match split {
                Some((text, under, after)) if !under.trim().is_empty() && mime::html_to_text(&after).trim().is_empty() => (text, Some(under)),
                _ => (html.to_string(), None),
            };
            let part = Part::of(p, &t.raw, &text);
            let marked = mine && [mime::TABLE_CLASS, mime::SIGNATURE_CLASS].iter().any(|class| text.contains(class));
            let columns = if marked {
                let mut columns = false;
                piecewise(&text, &mut |piece, inner| {
                    columns |= !inner && in_columns(piece);
                    String::new()
                });
                columns
            } else {
                part.shown.layout.iter().any(|b| matches!(b, Block::Table(_)))
            };
            let under = under.map(|u| Part::of(p, &t.raw, &u));
            // Laid out in columns: all of it as it came, what was under it too.
            let whole = match (columns, &under) {
                (false, _) => None,
                (true, None) => Some(part.clone()),
                (true, Some(_)) => Some(Part::of(p, &t.raw, html)),
            };
            if let Some((part, q)) = whole.and_then(|w| w.kept(&t.key).map(|q| (w, q))) {
                c.quote = Some(q);
                part.give(c, &mut used);
            } else {
                let clean = if marked { piecewise(&text, &mut |piece, _| part.clean(piece)) } else { part.clean(&text) };
                own_text(c, &clean);
                part.give(c, &mut used);
                if let Some(under) = under {
                    c.quote = under.kept(&t.key);
                    under.give(c, &mut used);
                }
            }
        }
    }
    let files: Vec<usize> = p.attachments.iter().map(|a| a.index).filter(|i| !used.contains(i)).collect();
    c.attachments = mime::attachments_out(&t.raw, &files);
}
