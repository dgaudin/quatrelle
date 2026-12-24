// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Named signatures: one list for every account, and for each account the one its new messages
//! get and the one its replies and forwards get, or none.
//!
//! The list is in `signatures.json` at the top of the data folder, read as hostile
//! ([`mime::rich::signatures`]); an account names its own by their ids. Its settings keep a copy
//! of its signature where they always had it ([`AccountConfig::signature`] and what follows): a
//! version that knows one signature per account still finds it, and the list is made again from
//! these copies when its file is damaged. An account that names none (kept by such a version, or
//! just added with a signature) has its own put in the list as the session opens, under the
//! account's name.
//!
//! What goes in a message and where it stands there is in `placing.rs`; the pictures on the web
//! of the ones written in HTML in `web.rs`.

use mime::rich::Styles;
pub use mime::rich::signatures::{NamedSignature, SIGNATURE_NAME_MAX, SIGNATURES_MAX, same_signature_name, signature_name};
use mime::rich::signatures::{ReadSignatures, SIGNATURE_HTML_MAX, SIGNATURE_PICTURE_BYTES, SIGNATURE_PICTURES_MAX, free_name, sound_id};

use super::*;

mod placing;
mod web;
pub use placing::SignatureState;
pub(crate) use placing::Spot;

/// Where the list is kept.
const SIGNATURES_DOC: &str = "signatures.json";
/// The longest list read, and written: a longer file isn't read (it's set aside), and a change
/// that would make it longer is refused.
pub const SIGNATURES_FILE_MAX: u64 = 64 << 20;

/// Pictures one made in the editor takes, and how large each: they go with every message.
const PICTURES: usize = 4;
const PICTURE_MAX: usize = 500 * 1024;

// Why signatures aren't kept, as the window says it: each has its line in the catalogs
// (`i18n/error_tests.rs`), so a value comes last, after ": ".
pub const SIGNATURE_NEEDS_WORDS: &str = "a signature needs some words";
pub const SIGNATURE_NAME_TAKEN: &str = "another signature has that name";
pub const SIGNATURE_HTML_EMPTY: &str = "the signature's HTML has no text";
pub const SIGNATURE_HTML_LONG: &str = "the signature's HTML is too long";
pub const SIGNATURE_PICTURES_LARGE: &str = "a signature takes 4 pictures of 500 KB at most";
pub const SIGNATURES_FULL: &str = "there are 500 signatures, the most kept";
pub const SIGNATURES_LARGE: &str = "your signatures would take more than 64 MB, the most kept";
pub const SIGNATURES_NOT_READ: &str = "your signatures couldn't be read, so changes to them can't be kept";
pub const SIGNATURES_NOT_KEPT: &str = "your signatures couldn't be kept";

/// A signature made in the editor: its text and look, with those of `pictures` it shows (a few,
/// small enough to go with every message). Without a name yet; `None` with no words.
pub fn signature_from_text(text: &str, styles: Styles, pictures: Vec<mime::InlinePicture>) -> Result<Option<NamedSignature>, CmdError> {
    let mut styles = styles;
    styles.fit(text);
    let shown = mime::rich::pictures(text, &styles);
    let pictures: Vec<mime::InlinePicture> = pictures.into_iter().filter(|p| shown.contains(&p.cid)).collect();
    let large = |(n, p): (usize, &mime::InlinePicture)| n >= PICTURES || p.data.len() > PICTURE_MAX || !p.mime.starts_with("image/");
    if let Some((_, p)) = pictures.iter().enumerate().find(|(n, p)| large((*n, p))) {
        return Err(CmdError::Params(format!("{SIGNATURE_PICTURES_LARGE}: {}", p.name)));
    }
    Ok(NamedSignature { name: UNNAMED.into(), text: text.to_string(), styles, pictures, ..Default::default() }.sound())
}

/// A signature written in HTML, as it's kept and sent: its style sheets written into its
/// elements first (Outlook's class-based styles would go with the sheet otherwise), then
/// cleaned; with those of `pictures` it names. Without a name yet.
pub fn signature_from_html(html: &str, pictures: Vec<mime::InlinePicture>) -> Result<NamedSignature, CmdError> {
    let raw_html = mime::layout::clean_html(&mime::layout::inline_css(html));
    if raw_html.len() > SIGNATURE_HTML_MAX {
        return Err(CmdError::Params(SIGNATURE_HTML_LONG.into()));
    }
    let named = |p: &mime::InlinePicture| raw_html.contains(&format!("cid:{}", p.cid));
    let pictures: Vec<mime::InlinePicture> = pictures.into_iter().filter(named).collect();
    let large = |(n, p): &(usize, &mime::InlinePicture)| *n >= SIGNATURE_PICTURES_MAX || p.data.len() > SIGNATURE_PICTURE_BYTES;
    if let Some((_, p)) = pictures.iter().enumerate().find(large) {
        return Err(CmdError::Params(format!("{SIGNATURE_PICTURES_LARGE}: {}", p.name)));
    }
    let no_words = || CmdError::Params(SIGNATURE_HTML_EMPTY.into());
    NamedSignature { name: UNNAMED.into(), raw_html, pictures, ..Default::default() }.sound().ok_or_else(no_words)
}

/// The name a signature has until it's given its own.
const UNNAMED: &str = "-";

/// Which signatures an account uses, by their ids: what its new messages get, and its replies
/// and forwards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureUse {
    pub new: Option<String>,
    pub replies: Option<String>,
}

/// What an account's settings say of its signatures: the one they copy, another for replies,
/// and where it's added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Kept {
    main: String,
    replies: String,
    not_new: bool,
    not_replies: bool,
}

impl Kept {
    fn of(c: &AccountConfig) -> Kept {
        Kept {
            main: c.signature_id.clone(),
            replies: c.signature_replies_id.clone(),
            not_new: c.signature_not_new,
            not_replies: c.signature_not_replies,
        }
    }

    /// The same without the signatures `list` hasn't: where one of those was added, none is.
    /// An account left with none adds its next one where it added that one.
    fn within(mut self, list: &[NamedSignature]) -> Kept {
        let there = |id: &str| by_id(list, id).is_some();
        let added = (self.not_new, self.not_replies);
        if !self.replies.is_empty() && !there(&self.replies) {
            self.replies.clear();
            self.not_replies = true;
        }
        if !self.main.is_empty() && !there(&self.main) {
            self.main = std::mem::take(&mut self.replies);
            self.not_new = true;
        }
        if self.main.is_empty() {
            (self.not_new, self.not_replies) = added;
        }
        if self.replies == self.main {
            self.replies.clear();
        }
        self
    }
}

fn by_id<'a>(list: &'a [NamedSignature], id: &str) -> Option<&'a NamedSignature> {
    list.iter().find(|s| !id.is_empty() && s.id == id)
}

/// `sig` copied into an account's settings, where a version that knows one signature per account
/// has it: its text, its look as its editor keeps it and as HTML (what one written in HTML
/// reads as), its code and its pictures.
fn copy_into(c: &mut AccountConfig, sig: Option<&NamedSignature>) {
    let none = NamedSignature::default();
    let sig = sig.unwrap_or(&none);
    let look = (!sig.styles.is_plain()).then_some(&sig.styles);
    c.signature = sig.text.clone();
    c.signature_raw_html = sig.raw_html.clone();
    c.signature_html = look.map(|l| mime::rich::to_html(&sig.text, l)).unwrap_or_default();
    c.signature_styles = look.filter(|_| !sig.is_html()).and_then(|l| serde_json::to_string(l).ok()).unwrap_or_default();
    let picture = |p: &mime::InlinePicture| quatrelle_model::SignaturePicture {
        cid: p.cid.clone(),
        name: p.name.clone(),
        mime: p.mime.clone(),
        data: p.data.clone(),
    };
    c.signature_pictures = sig.pictures.iter().map(picture).collect();
}

/// The signature an account's settings hold, under `name`.
fn copied_from(c: &AccountConfig, name: &str) -> Option<NamedSignature> {
    if c.signature.trim().is_empty() {
        return None;
    }
    let (text, styles) = own_look(c);
    let picture = |p: &quatrelle_model::SignaturePicture| mime::InlinePicture {
        cid: p.cid.clone(),
        name: p.name.clone(),
        mime: p.mime.clone(),
        data: p.data.clone(),
    };
    let pictures = c.signature_pictures.iter().map(picture).collect();
    NamedSignature { id: String::new(), name: name.to_string(), text, styles, raw_html: c.signature_raw_html.clone(), pictures }.sound()
}

/// The text and styles of the signature an account's settings hold: the styles its editor kept,
/// else (kept before those were) what its HTML says.
fn own_look(c: &AccountConfig) -> (String, Styles) {
    if !c.signature_styles.is_empty()
        && !c.signature.trim().is_empty()
        && let Ok(mut styles) = serde_json::from_str::<Styles>(&c.signature_styles)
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
    (c.signature.clone(), Styles::plain(&c.signature))
}

impl Session {
    /// The named signatures, in their order (shared with the window, which lists them in each
    /// message's ribbon, without a copy a frame).
    pub fn signatures(&self) -> Arc<Vec<NamedSignature>> {
        Arc::clone(&self.signatures)
    }

    /// The signature called `name` (any case).
    pub fn signature_named(&self, name: &str) -> Option<&NamedSignature> {
        let name = signature_name(name)?;
        self.signatures.iter().find(|s| same_signature_name(&s.name, &name))
    }

    /// The signature `account` adds to a new message, or to a reply or forward (`reply`): none
    /// when it adds none there, or has none.
    pub fn account_signature(&self, account: &str, reply: bool) -> Option<&NamedSignature> {
        let c = &self.account(account)?.config;
        if if reply { c.signature_not_replies } else { c.signature_not_new } {
            return None;
        }
        let other = if reply { by_id(&self.signatures, &c.signature_replies_id) } else { None };
        other.or_else(|| by_id(&self.signatures, &c.signature_id))
    }

    /// The signature put in a message from `account` when none is named: what it adds to such a
    /// message, else the one it has all the same (added nowhere by itself).
    pub(crate) fn signature_to_insert(&self, account: &str, reply: bool) -> Option<&NamedSignature> {
        let own = || by_id(&self.signatures, &self.account(account)?.config.signature_id);
        self.account_signature(account, reply).or_else(own)
    }

    /// Which signatures `account` uses.
    pub fn signature_use(&self, account: &str) -> SignatureUse {
        let of = |reply| self.account_signature(account, reply).map(|s| s.id.clone());
        SignatureUse { new: of(false), replies: of(true) }
    }

    /// An account's signature with its look: its text and styles (plain when it has none).
    pub fn signature_rich(&self, account: &str) -> (String, Styles) {
        self.account(account).map(|a| own_look(&a.config)).unwrap_or_default()
    }

    /// An account's signature pictures, as pictures of a message.
    pub fn signature_pictures(&self, account: &str) -> Vec<mime::InlinePicture> {
        self.account(account).and_then(|a| by_id(&self.signatures, &a.config.signature_id)).map(|s| s.pictures.clone()).unwrap_or_default()
    }

    /// Keep `list` as the named signatures, `uses` saying which ones the accounts it names use
    /// from now on; an account left without the one it used adds none there. All of it or none:
    /// refused, or not written, everything stays as it was. The list is written first, so an
    /// account never names one that wasn't kept.
    pub fn keep_signatures(&mut self, list: Vec<NamedSignature>, uses: &[(String, SignatureUse)]) -> Result<(), CmdError> {
        let kept = |(account, u): &(String, SignatureUse)| {
            let c = self.account(account).map(|a| &a.config).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
            let unknown = |id: &Option<String>| id.as_ref().is_some_and(|id| by_id(&list, id).is_none());
            if unknown(&u.new) || unknown(&u.replies) {
                return Err(CmdError::Params("no such signature".into()));
            }
            let main = u.new.clone().or_else(|| u.replies.clone()).unwrap_or_else(|| c.signature_id.clone());
            let replies = u.replies.clone().filter(|r| *r != main).unwrap_or_default();
            Ok((account.clone(), Kept { main, replies, not_new: u.new.is_none(), not_replies: u.replies.is_none() }))
        };
        let uses = uses.iter().map(kept).collect::<Result<Vec<_>, _>>()?;
        // One that's new or changed is made fit to be kept.
        let sound = |s: NamedSignature| {
            if self.signatures.contains(&s) { Ok(s) } else { s.sound().ok_or_else(|| CmdError::Params(SIGNATURE_NEEDS_WORDS.into())) }
        };
        let list = list.into_iter().map(sound).collect::<Result<Vec<_>, _>>()?;
        self.keep_with(list, &uses)
    }

    /// [`Session::keep_signatures`], then the pictures on the web of the ones written in HTML
    /// asked for, to be kept with them.
    pub fn save_signatures(&mut self, list: Vec<NamedSignature>, uses: &[(String, SignatureUse)]) -> Result<(), CmdError> {
        self.keep_signatures(list, uses)?;
        self.fetch_signature_pictures();
        Ok(())
    }

    fn keep_with(&mut self, list: Vec<NamedSignature>, uses: &[(String, Kept)]) -> Result<(), CmdError> {
        self.accounts_writable()?;
        if self.docs_unread.contains(SIGNATURES_DOC) {
            return Err(CmdError::Failed(SIGNATURES_NOT_READ.into()));
        }
        if list.len() > SIGNATURES_MAX && list.len() > self.signatures.len() {
            return Err(CmdError::Params(SIGNATURES_FULL.into()));
        }
        let mut names = HashSet::new();
        if !list.iter().all(|s| names.insert(s.name.to_lowercase())) {
            return Err(CmdError::Params(SIGNATURE_NAME_TAKEN.into()));
        }
        if *self.signatures != list {
            self.write_signatures(&list)?;
        }
        self.signatures = Arc::new(list);
        self.copy_signatures(uses);
        self.save_accounts()
    }

    fn write_signatures(&self, list: &[NamedSignature]) -> Result<(), CmdError> {
        let Some(store) = &self.store else { return Ok(()) };
        let failed = |e: &dyn std::fmt::Display| CmdError::Failed(format!("{SIGNATURES_NOT_KEPT}: {e}"));
        let bytes = serde_json::to_vec(list).map_err(|e| failed(&e))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > SIGNATURES_FILE_MAX {
            return Err(CmdError::Params(SIGNATURES_LARGE.into()));
        }
        store.save_doc(SIGNATURES_DOC, list).map_err(|e| failed(&e))
    }

    /// Each account's settings as `uses` says (the others as they are), with the copy of its
    /// signature. Whether any changed.
    fn copy_signatures(&mut self, uses: &[(String, Kept)]) -> bool {
        let list = Arc::clone(&self.signatures);
        let mut changed = false;
        for a in &mut self.accounts {
            let mut c = a.config.clone();
            let said = uses.iter().find(|(id, _)| *id == c.id).map(|(_, k)| k.clone());
            let kept = said.unwrap_or_else(|| Kept::of(&c)).within(&list);
            copy_into(&mut c, by_id(&list, &kept.main));
            (c.signature_id, c.signature_replies_id) = (kept.main, kept.replies);
            (c.signature_not_new, c.signature_not_replies) = (kept.not_new, kept.not_replies);
            if a.config != c {
                a.config = c;
                changed = true;
            }
        }
        changed
    }

    /// Give `account` the signature `sig` (`None`: none any more), as `account.setSignature`
    /// does: the one it had is changed, unless another account uses it too, which keeps it as
    /// it was; `new` and `replies` say where it's added from now on (`None`: as it was).
    pub(crate) fn set_account_signature(
        &mut self,
        account: &str,
        sig: Option<NamedSignature>,
        new: Option<bool>,
        replies: Option<bool>,
    ) -> Result<(), CmdError> {
        self.accounts_writable()?;
        let c = self.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        let mut list = self.signatures.as_ref().clone();
        let shared = self.accounts.iter().any(|a| {
            a.config.id != c.id && !c.signature_id.is_empty() && [&a.config.signature_id, &a.config.signature_replies_id].contains(&&c.signature_id)
        });
        let own = list.iter().position(|s| !c.signature_id.is_empty() && s.id == c.signature_id).filter(|_| !shared);
        let mut kept = Kept::of(&c);
        kept.not_new = new.map_or(kept.not_new, |on| !on);
        kept.not_replies = replies.map_or(kept.not_replies, |on| !on);
        if replies == Some(true) {
            kept.replies.clear();
        }
        kept.main = String::new();
        match (sig, own) {
            (Some(sig), Some(i)) => {
                if let Some(slot) = list.get_mut(i) {
                    kept.main = slot.id.clone();
                    *slot = NamedSignature { id: slot.id.clone(), name: slot.name.clone(), ..sig };
                }
            }
            (Some(sig), None) => {
                kept.main = self.signature_id(&list);
                let taken: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
                let name = free_name(&own_name(&c), &taken);
                list.push(NamedSignature { id: kept.main.clone(), name, ..sig });
            }
            (None, Some(i)) => {
                list.remove(i);
            }
            (None, None) => {}
        }
        self.keep_with(list, &[(c.id, kept)])
    }

    /// An id none of `list` has.
    pub fn signature_id(&mut self, list: &[NamedSignature]) -> String {
        loop {
            let id = format!("{:012x}", self.random() >> 16);
            if by_id(list, &id).is_none() {
                return id;
            }
        }
    }

    /// The named signatures read as the session opens: a file damaged or too long is set aside
    /// and the list made again from the accounts; one that can't be read is never written over.
    pub(in crate::session) fn load_signatures(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<ReadSignatures>(SIGNATURES_DOC, SIGNATURES_FILE_MAX) {
            Ok(read) => self.signatures = Arc::new(read.0),
            Err(e) => {
                log::warn!("the signatures couldn't be read: {e}");
                self.docs_unread.insert(SIGNATURES_DOC);
            }
        }
    }

    /// Each account's signature is one of the list: an account that names none of it (kept by a
    /// version without the list, just added, or the list's file lost) gets the one that is its
    /// own, else its own is put in the list, under the account's name. Kept when something
    /// changed and can be.
    pub(in crate::session) fn adopt_signatures(&mut self) {
        let mut list = self.signatures.as_ref().clone();
        while let Some(i) = list.iter().position(|s| s.id.is_empty()) {
            let id = self.signature_id(&list);
            if let Some(s) = list.get_mut(i) {
                s.id = id;
            }
        }
        // One each: two accounts whose signatures were alike each keep their own.
        let mut theirs: Vec<String> = self.accounts.iter().map(|a| a.config.signature_id.clone()).filter(|id| by_id(&list, id).is_some()).collect();
        let configs: Vec<AccountConfig> = self.accounts.iter().map(|a| a.config.clone()).collect();
        let mut uses = Vec::new();
        for c in configs {
            if by_id(&list, &c.signature_id).is_some() {
                continue;
            }
            let mut kept = Kept::of(&c);
            kept.main = String::new();
            if let Some(own) = copied_from(&c, &own_name(&c)) {
                let same = list.iter().find(|s| s.same_content(&own) && !theirs.contains(&s.id)).map(|s| s.id.clone());
                kept.main = same.unwrap_or_else(|| {
                    // The id it named, when that's only its list that was lost.
                    let id = if sound_id(&c.signature_id) { c.signature_id.clone() } else { self.signature_id(&list) };
                    let taken: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
                    let name = free_name(&own.name, &taken);
                    list.push(NamedSignature { id: id.clone(), name, ..own });
                    id
                });
                theirs.push(kept.main.clone());
            }
            // Another for replies, lost with the list: they get the account's own, as before.
            if by_id(&list, &kept.replies).is_none() {
                kept.replies.clear();
            }
            uses.push((c.id, kept));
        }
        let listed = *self.signatures != list;
        self.signatures = Arc::new(list);
        // The list couldn't be read: nothing is written over it, and what the accounts name in it
        // stays named; the ones made here serve until it can be.
        if self.docs_unread.contains(SIGNATURES_DOC) {
            for (id, kept) in uses {
                if let Some(a) = self.account_mut(&id).filter(|a| a.config.signature_id.is_empty()) {
                    a.config.signature_id = kept.main;
                }
            }
            return;
        }
        let changed = self.copy_signatures(&uses);
        if self.store.as_ref().is_some_and(|st| st.only_reads()) {
            return;
        }
        if listed && let Err(e) = self.write_signatures(&self.signatures) {
            // The accounts have theirs still, and it's put in the list again next time.
            log::warn!("{e}");
            return;
        }
        if changed && let Err(e) = self.save_accounts() {
            log::warn!("the accounts' signatures couldn't be kept: {e}");
        }
    }
}

/// The name an account's own signature goes by in the list: the account's.
fn own_name(c: &AccountConfig) -> String {
    [c.account_name.as_str(), c.email.as_str(), "Signature"].into_iter().find_map(signature_name).unwrap_or_default()
}
