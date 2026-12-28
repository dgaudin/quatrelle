// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message being written: its text and look, its attachments, and its signature's place in it.

use super::*;
use mime::rich::mention::MentionIds;

mod cloud;
mod digest;
mod drafted;
mod links;
mod look;
mod merge;
mod options;
mod sent_links;
mod templates;
pub use cloud::{CLOUD_UNSHARES, CloudState, LISTINGS_MAX, Listed, PasswordReminder, PendingUnshare, new_link_password};
pub(in crate::session) use cloud::{is_first_view, lenient_view};
pub(in crate::session) use drafted::{Around, drafted};
pub use links::{LinkAttachment, LinkState, PATHS_MAX};
pub use look::{FONT_NAME_MAX, WritingLook, font_name};
pub(in crate::session) use merge::HIDDEN_ALREADY;
pub(crate) use merge::Merges;
pub use merge::{MERGE_REFUSALS, Merge, MergeNow, MergeSummary, MergeWork, UsedField};
pub use mime::rich::template::template_title;
pub use options::{COPY_BY_SERVER, MessageOptions};
pub use templates::{TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_FILE_MAX, TEMPLATES_MAX, Template};

/// A message being written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compose {
    pub id: u64,
    pub account: String,
    /// Who it's from when not the account's own address (`Name <address>`), as Outlook's From:
    /// a mailbox the account opens (a shared one), or another address it may send from.
    #[serde(default)]
    pub from: String,
    /// The signature in the text as it was put there (`-- ` and the signature): replaced when
    /// another goes in, while it's still there unchanged.
    #[serde(default)]
    pub signature: String,
    /// Which of the named signatures it is ([`super::NamedSignature`]), when it's known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_id: String,
    /// The signature written in HTML that stands where [`mime::rich::SIGNATURE`] is in the text
    /// (its pictures among [`Compose::inline`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_html: String,
    /// The tag this message's signature pictures carry in their `cid:`s
    /// ([`mime::rich::message_signature_cid`]), so switching signatures doesn't reuse one (#440).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_tag: String,
    /// Tables pasted into it (issue #268), in the order they stand in its text
    /// ([`Compose::table_places`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<mime::PastedTable>,
    /// Its text's size in points where none is set on it (issue #267).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    /// The typeface and colour of what's typed in it where nothing says otherwise
    /// ([`WritingLook`]).
    #[serde(default, skip_serializing_if = "is_unset")]
    pub typed: mime::rich::Style,
    /// Sent as HTML even with nothing in it formatted (upstream issue #305): as the preferences
    /// said when it was begun, or as a draft opened again was saved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub html: bool,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub attachments: Vec<OutAttachment>,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub mode: Option<ReplyMode>,
    /// The message replied to or forwarded (it gets `\Answered` / `$Forwarded` once sent).
    pub source: Option<MessageKey>,
    pub sending: bool,
    /// Sent, and kept back until then for its Send to be undone (`sending/held.rs`).
    #[serde(skip)]
    pub held_until: Option<i64>,
    /// A mail merge kept back so: what was agreed to ([`crate::MergeSummary::accept`]).
    #[serde(skip)]
    pub held_accept: Option<String>,
    pub error: Option<String>,
    /// [`Compose::error`] says the server never said whether it took the message: it may have
    /// gone, so it isn't said "Not sent", and only the user sends it again.
    #[serde(default)]
    pub maybe_sent: bool,
    /// The copy saved in Drafts, replaced on the next save.
    pub draft: Option<MessageKey>,
    /// The `Message-ID` every copy saved in Drafts goes by: a server account's copy is found
    /// there by it once it's listed (its key isn't known when it's saved), to be replaced at the
    /// next save and removed once the message is sent or discarded.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub saved_id: String,
    /// Its saving on its own every few minutes while it changes (issue #327).
    #[serde(skip)]
    pub autosave: AutoSave,
    /// When it was last saved as a draft, by the session's clock: said beside Save draft (#327).
    #[serde(skip)]
    pub saved_at: Option<i64>,
    /// Saved to a server, and Drafts not listed since: the copy the list shows may be one its
    /// save replaced, so copies are found by their `Message-ID` until the list is read again.
    #[serde(skip)]
    pub unlisted: bool,
    /// What it held as it was started ([`Compose::fingerprint`]): a reply left as it came isn't
    /// kept when another message is read.
    #[serde(skip)]
    pub started: Option<u64>,
    /// The Bcc row is shown.
    pub show_cc: bool,
    /// Send as plain text only (lists written out, the rest of the formatting dropped).
    #[serde(default)]
    pub plain: bool,
    /// The pictures placed in the text (each where a [`mime::rich::PICTURE`] stands).
    #[serde(default)]
    pub inline: Vec<mime::InlinePicture>,
    /// How the text looks: a style for each character and paragraph.
    #[serde(default)]
    pub styles: mime::rich::Styles,
    /// Written in a window of its own rather than the reading pane.
    #[serde(default)]
    pub window: bool,
    /// High (1) or low (-1) importance.
    #[serde(default)]
    pub importance: i8,
    /// Ask the recipients for a read receipt.
    #[serde(default)]
    pub read_receipt: bool,
    /// Voting buttons offered (Exchange accounts), `;`-separated: Outlook's Use Voting Buttons.
    #[serde(default)]
    pub voting: String,
    /// Where replies go, when not to the sender (Outlook's "Have replies sent to").
    #[serde(default)]
    pub reply_to: String,
    /// Hold it in the Outbox until then (Unix seconds): Outlook's Delay Delivery.
    #[serde(default)]
    pub send_after: Option<i64>,
    /// Its sensitivity and expiry, a delivery receipt, and where its copy goes.
    #[serde(default, skip_serializing_if = "MessageOptions::is_plain")]
    pub options: MessageOptions,
    /// Flagged to follow up once sent (Follow Up while writing, as Outlook's): its copy in Sent
    /// is flagged so, until a reply. Never written into the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<quatrelle_model::organize::sent_follow_up::SentFollowUp>,
    /// The Replies to row is shown.
    #[serde(default)]
    pub show_reply_to: bool,
    /// Signed, and encrypted to its recipients, as it's sent: with S/MIME or OpenPGP
    /// ([`Session::scheme_for`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sign: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encrypt: bool,
    /// Which of the two, when the account has both (Automatic: the one every recipient can
    /// receive; a reply, `came_as`).
    #[serde(default, skip_serializing_if = "Scheme::is_auto")]
    pub scheme: Scheme,
    /// A reply: the protection the message it answers came with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came_as: Option<Scheme>,
    /// Encryption follows the recipients (on while every one can receive it), until it's chosen
    /// (File › Options › Safety).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encrypt_auto: bool,
    /// The language its spelling is checked in (`fr`, `en`…, as the dictionaries are named;
    /// empty: the interface's, when there's a dictionary for it; `all`: every dictionary), as
    /// Outlook's Review › Language.
    #[serde(default)]
    pub language: String,
    /// The language model asked to rewrite the text written (not kept with the draft).
    #[serde(skip)]
    pub rewrite: Option<super::assistant::Rewrite>,
    /// The original of a reply or forward written in HTML, kept as it came ([`super::Quote`]):
    /// after the text, outside it, shown and changed where it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Arc<super::Quote>>,
    /// Files of the user's Nextcloud attached as public links.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkAttachment>,
    /// The copies attached from a Nextcloud while it's open: (the attachment's name, account,
    /// path), so one can become a link again.
    #[serde(skip)]
    pub from_cloud: Vec<(String, String, String)>,
    /// Sent to each of a list, a message of their own each ([`Merge`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<Merge>,
}

fn is_unset(style: &mime::rich::Style) -> bool {
    *style == mime::rich::Style::default()
}

impl Compose {
    /// What's been written, digested: the recipients, subject, text and attachments.
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (&self.to, &self.cc, &self.bcc, &self.subject, &self.body, &self.tables).hash(&mut h);
        for a in &self.attachments {
            (&a.name, a.data.len()).hash(&mut h);
        }
        // The follow-up flag chosen for it (none hashes nothing: the digest of a message without
        // one stays what it was).
        if let Some(f) = self.follow_up {
            f.hash(&mut h);
        }
        // What it asks of its sending, likewise.
        self.hash_options(&mut h);
        // A signature written in HTML, which its text doesn't tell from another (none: nothing).
        if !self.signature_html.is_empty() {
            self.signature_html.hash(&mut h);
        }
        // Its mail merge, likewise.
        self.hash_merge(&mut h);
        // The links attached (none hashes nothing).
        for l in &self.links {
            (&l.account, &l.path).hash(&mut h);
        }
        // What was changed in the original under it.
        if let Some(q) = &self.quote {
            for (n, (text, _)) in &q.edits {
                (n, text).hash(&mut h);
            }
        }
        h.finish()
    }

    /// Nothing changed since it was started (a reply as it came).
    pub fn untouched(&self) -> bool {
        self.started == Some(self.fingerprint())
    }

    /// The text, HTML and pictures to send: formatted when the text uses formatting or has
    /// pictures, or when it's written in HTML anyway ([`Compose::html`]), and the message isn't
    /// set to plain text; else plain text alone. A signature
    /// written in HTML goes as it was written where it stands, and as text in the text; the
    /// original of a reply kept as it came goes after it ([`super::Quote`]). Its mentions get
    /// ids from a fixed seed: what goes out takes them from the session's randomness
    /// ([`Compose::bodies_with`]).
    pub fn bodies(&self) -> (String, Option<String>, Vec<mime::InlinePicture>) {
        self.bodies_with(&mut MentionIds::new([self.id, 0]))
    }

    /// [`Compose::bodies`], the ids of its mentions drawn from `ids`.
    pub fn bodies_with(&self, ids: &mut MentionIds) -> (String, Option<String>, Vec<mime::InlinePicture>) {
        self.with_quote(self.own_bodies("", ids))
    }

    /// The message's size as it goes, near enough to compare with the largest a recipient
    /// accepts: its text, its pictures and files as base64 makes them, and room for the headers
    /// and the boundaries. The HTML version of the text isn't counted, so the estimate stays
    /// below the real message (save a picture taken out of the text but still kept).
    pub fn estimated_size(&self) -> u64 {
        let encoded = |n: usize| u64::try_from(n).unwrap_or(u64::MAX).saturating_mul(4).saturating_div(3).saturating_add(4);
        let text = u64::try_from(self.body.len()).unwrap_or(u64::MAX);
        let inline = self.inline.iter().fold(0u64, |n, p| n.saturating_add(encoded(p.data.len())));
        let files = self.attachments.iter().fold(0u64, |n, a| n.saturating_add(encoded(a.data.len())));
        text.saturating_add(inline).saturating_add(files).saturating_add(8 * 1024)
    }

    /// The size its text is in where none is set on it, in points (issue #267).
    pub fn base_size(&self) -> u8 {
        mime::rich::font_size(self.size).unwrap_or(mime::rich::DEFAULT_SIZE)
    }

    /// [`Compose::bodies`] of the text alone, without the original kept after it. With pasted
    /// tables, `signature_raw` (the account's signature HTML, empty when it has none) goes where
    /// the signature's text stands, around them. Its mentions go as Outlook writes them, their
    /// ids from `ids`.
    pub(super) fn own_bodies(&self, signature_raw: &str, ids: &mut MentionIds) -> (String, Option<String>, Vec<mime::InlinePicture>) {
        let mut styles = self.styles.clone();
        styles.fit(&self.body);
        let mut used = mime::rich::pictures(&self.body, &styles);
        let signed = self.body.contains(mime::rich::SIGNATURE);
        if signed {
            used.extend(self.inline.iter().filter(|p| self.signature_html.contains(&format!("cid:{}", p.cid))).map(|p| p.cid.clone()));
        }
        let pictures: Vec<mime::InlinePicture> = self.inline.iter().filter(|p| used.contains(&p.cid)).cloned().collect();
        let mut text = mime::rich::to_text(&self.body, &styles);
        if signed {
            text = text.replace(mime::rich::SIGNATURE, &signature_text(&self.signature_html));
        }
        // Tables pasted in (issue #268): none in a message sent as plain text.
        let mut places = if self.plain { Vec::new() } else { self.table_places() };
        if self.plain || (!self.html && places.is_empty() && styles.is_plain() && pictures.is_empty() && !signed && self.size.is_none()) {
            (text, None, Vec::new())
        } else if places.is_empty() {
            let mut html = mime::rich::to_html_mentioning(&self.body, &styles, self.size, ids);
            if signed {
                // Marked, so a draft opened again has it back as it was written.
                html = html.replace(mime::rich::SIGNATURE, &format!("<div class=\"{}\">{}</div>", mime::SIGNATURE_CLASS, self.signature_html));
            }
            (text, Some(html), pictures)
        } else {
            // The text between the tables as HTML, each table's code where its text stands.
            let mut body = self.body.clone();
            let mut st = styles.clone();
            // The account's raw HTML signature where the signature's text stands, as
            // with_html_signature puts it without tables: the text is spliced shorter, which moves
            // what follows it, so the tables' places are moved with it.
            let mut raw_sig = None;
            if !signature_raw.trim().is_empty()
                && !signed
                && !self.signature.is_empty()
                && let Some(b) = body.rfind(&self.signature)
            {
                let start = body.get(..b).map_or(0, |p| p.chars().count());
                let len = self.signature.chars().count();
                if !places.iter().any(|(_, r)| r.start < start + len && r.end > start) {
                    let mark = MARK.to_string();
                    mime::rich::splice(&mut body, &mut st, start..start + len, &mark, &mime::rich::Styles::plain(&mark));
                    let shift = len - 1;
                    for (_, r) in places.iter_mut() {
                        if r.start >= start + len {
                            r.start -= shift;
                            r.end -= shift;
                        }
                    }
                    raw_sig = Some((mark, signature_raw.to_string()));
                }
            }
            let n = body.chars().count();
            let mut out = String::new();
            let mut used: Vec<String> = Vec::new();
            let write = |range: std::ops::Range<usize>, out: &mut String, used: &mut Vec<String>, ids: &mut MentionIds| {
                let (part, part_styles) = mime::rich::slice(&body, &st, range);
                if !part.trim().is_empty() {
                    out.push_str(&mime::rich::to_html_mentioning(&part, &part_styles, self.size, ids));
                    used.extend(mime::rich::pictures(&part, &part_styles));
                }
            };
            let mut at = 0;
            for (i, range) in places {
                let Some(t) = self.tables.get(i) else { continue };
                // A table's lines are its own: the line breaks either side of it aren't empty lines.
                let gap = usize::from(range.start > at);
                write(at..range.start.saturating_sub(gap), &mut out, &mut used, ids);
                out.push_str(&format!("<div class=\"{}\">{}</div>", mime::TABLE_CLASS, t.code));
                at = (range.end + usize::from(range.end < n)).min(n);
            }
            write(at..n, &mut out, &mut used, ids);
            if let Some((mark, raw)) = &raw_sig {
                // Where the signature's text stood: its HTML as the account wrote it.
                out = out.replacen(mark.as_str(), &format!("<div>{raw}</div>"), 1);
            }
            if signed {
                // Marked, so a draft opened again has it back as it was written.
                out = out.replace(mime::rich::SIGNATURE, &format!("<div class=\"{}\">{}</div>", mime::SIGNATURE_CLASS, self.signature_html));
            }
            let pictures: Vec<mime::InlinePicture> = self
                .inline
                .iter()
                .filter(|p| used.contains(&p.cid) || (signed && self.signature_html.contains(&format!("cid:{}", p.cid))))
                .cloned()
                .collect();
            (text, Some(out), pictures)
        }
    }

    /// Set the text (and forget its formatting): what's written in it looks as typed there.
    pub fn set_text(&mut self, text: String) {
        self.styles = mime::rich::Styles::plain(&text);
        self.body = text;
        self.dress();
    }

    /// Replace a stretch of the text (byte offsets) with another, the look of the text it
    /// replaces kept: a misspelt word changed for a suggestion in the spelling dialog.
    pub fn replace_text(&mut self, from: usize, to: usize, with: &str) -> Result<(), CmdError> {
        if from > to || to > self.body.len() || !self.body.is_char_boundary(from) || !self.body.is_char_boundary(to) {
            return Err(CmdError::Params("that stretch of the text isn't there".into()));
        }
        let first = self.body[..from].chars().count();
        let was = self.body[from..to].chars().count();
        self.body.replace_range(from..to, with);
        let style = self.styles.chars.get(first).copied().unwrap_or(0);
        let end = (first + was).min(self.styles.chars.len());
        self.styles.chars.splice(first..end, std::iter::repeat_n(style, with.chars().count()));
        if self.styles.chars.len() != self.body.chars().count() {
            self.styles.fit(&self.body);
        }
        Ok(())
    }

    /// Replace the `@…` being typed at `at` (in characters) with `@name`, a `mailto:` link to
    /// `email`, and add the person to To when they are in neither To nor Cc (taking the mention
    /// back out later doesn't take them out of To). Returns where the cursor goes: just after
    /// the mention.
    pub fn insert_mention(&mut self, email: &str, name: &str, at: usize) -> Result<usize, CmdError> {
        let (email, name) = mention_checked(email, name)?;
        let n = self.body.chars().count();
        let at = at.min(n);
        let Some((start, _typed)) = mime::rich::mention::at_token(&self.body, at) else {
            return Err(CmdError::Params("no `@…` is being typed there".into()));
        };
        let mention = format!("@{name}");
        let byte = |i: usize| self.body.char_indices().nth(i).map_or(self.body.len(), |(b, _)| b);
        let (a, b) = (byte(start), byte(at));
        let old = self.body.clone();
        let base = self.styles.style(start);
        self.body.replace_range(a..b, &mention);
        let m = mention.chars().count();
        self.styles.edit_at(&old, &self.body, &base, Some(start + m));
        self.styles.restyle(&self.body, start..start + m, |s| mime::rich::Style { link: Some(mime::rich::mention::mailto(email)), ..s.clone() });
        self.add_mentioned(name, email);
        Ok(start + m)
    }

    /// [`Compose::insert_mention`] in the subject, as Outlook does: the `@…` being typed at
    /// `at` (in characters) becomes `@name` there, plain text (a subject has no links), and the
    /// person goes in To unless already in To or Cc. Returns where the cursor goes.
    pub fn insert_subject_mention(&mut self, email: &str, name: &str, at: usize) -> Result<usize, CmdError> {
        let (email, name) = mention_checked(email, name)?;
        let at = at.min(self.subject.chars().count());
        let Some((start, _typed)) = mime::rich::mention::at_token(&self.subject, at) else {
            return Err(CmdError::Params("no `@…` is being typed there".into()));
        };
        let byte = |i: usize| self.subject.char_indices().nth(i).map_or(self.subject.len(), |(b, _)| b);
        let (a, b) = (byte(start), byte(at));
        let mention = format!("@{name}");
        self.subject.replace_range(a..b, &mention);
        self.add_mentioned(name, email);
        Ok(start + mention.chars().count())
    }

    /// The person mentioned goes in To, unless they already are a recipient (To or Cc), or the
    /// message is a mail merge: whoever is in To gets a message of their own.
    fn add_mentioned(&mut self, name: &str, email: &str) {
        if self.merge.is_some() {
            return;
        }
        let to = quatrelle_model::addr::parse_valid(&self.to);
        let cc = quatrelle_model::addr::parse_valid(&self.cc);
        let there = to.iter().chain(cc.iter()).any(|r| r.email.trim().eq_ignore_ascii_case(email));
        if !there {
            let entry = quatrelle_model::addr::Addressee::new(name, email, quatrelle_model::AddresseeKind::Unknown).text();
            let t = self.to.trim_end();
            self.to = if t.is_empty() {
                entry
            } else if t.ends_with([';', ',']) {
                format!("{t} {entry}")
            } else {
                format!("{t}; {entry}")
            };
        }
    }

    /// Replace a stretch of the subject (byte offsets): a misspelt word changed for a suggestion.
    pub fn replace_subject(&mut self, from: usize, to: usize, with: &str) -> Result<(), CmdError> {
        if from > to || to > self.subject.len() || !self.subject.is_char_boundary(from) || !self.subject.is_char_boundary(to) {
            return Err(CmdError::Params("that stretch of the subject isn't there".into()));
        }
        self.subject.replace_range(from..to, with);
        Ok(())
    }
}

/// A signature written in HTML as plain text (for a message's text part): its words, without
/// its pictures.
pub fn signature_text(html: &str) -> String {
    let (text, styles) = mime::signature_html(html);
    let text = mime::rich::to_text(&text, &styles).replace("[picture]", "");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim().to_string()
}

/// The address and name of a mention, trimmed, once they are an address and a name on one line.
fn mention_checked<'a>(email: &'a str, name: &'a str) -> Result<(&'a str, &'a str), CmdError> {
    let (email, name) = (email.trim(), name.trim());
    if email.is_empty()
        || email.chars().count() > 320
        || !email.contains('@')
        || email.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '"' | ',' | ';'))
    {
        return Err(CmdError::Params("`email` is an email address".into()));
    }
    if name.is_empty() || name.chars().count() > 128 || name.contains(['\n', '\r']) {
        return Err(CmdError::Params("`name` is the person's name".into()));
    }
    Ok((email, name))
}

/// A signature as it goes into a message: after the `-- ` line (RFC 3676's delimiter) when the
/// writer wants one (`dashes`), as it is otherwise, which is how Outlook adds it.
pub fn signature_block(sig: &str, dashes: bool) -> String {
    if dashes { format!("-- \n{}", sig.trim_end()) } else { sig.trim_end().to_string() }
}

/// The mark a signature's text is spliced to while the message's HTML is written, to be replaced
/// by the signature's HTML after.
const MARK: char = '\u{E001}';

/// The message as HTML with its signature's HTML where the signature's text stands (`None`
/// when that text was taken out or changed: the message is sent as written then).
fn with_html_signature(c: &Compose, raw: &str, ids: &mut MentionIds) -> Option<String> {
    if c.signature.is_empty() || c.body.contains(MARK) {
        return None;
    }
    let b = c.body.rfind(&c.signature)?;
    let start = c.body.get(..b)?.chars().count();
    let n = c.signature.chars().count();
    let (mut text, mut styles) = (c.body.clone(), c.styles.clone());
    styles.fit(&text);
    let mark = MARK.to_string();
    mime::rich::splice(&mut text, &mut styles, start..start + n, &mark, &mime::rich::Styles::plain(&mark));
    let html = mime::rich::to_html_mentioning(&text, &styles, None, ids);
    html.contains(MARK).then(|| html.replace(MARK, &format!("<div>{raw}</div>")))
}

/// Pictures a message gets with its signature (those it hasn't already).
pub fn add_pictures(c: &mut Compose, pictures: Vec<mime::InlinePicture>) {
    for p in pictures {
        if !c.inline.iter().any(|x| x.cid == p.cid) {
            c.inline.push(p);
            c.plain = false;
        }
    }
}
