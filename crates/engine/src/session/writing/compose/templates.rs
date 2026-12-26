// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! My templates (upstream issue #327): pieces of text with a title, formatted as the message
//! editor formats them, kept for the person on this computer and put into a message being
//! written where its cursor is.
//!
//! Kept in `templates.json` at the top of the data folder (written whole, readable by the person
//! alone), as their text and, when formatted, their HTML, without pictures. The file is read as
//! hostile: no longer than [`TEMPLATES_FILE_MAX`] (a longer or damaged one is set aside and the
//! list starts empty), then within the bounds [`mime::rich::template`] keeps.

use mime::rich::template::{ReadTemplates, same_title, template_title};
pub use mime::rich::template::{TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_MAX, Template};
use mime::rich::{self, Style};

use super::*;

/// Where the person's templates are kept.
pub(crate) const TEMPLATES_DOC: &str = "templates.json";
/// The longest templates file read, and written: a longer one isn't read (it's set aside), and a
/// change that would make it longer is refused.
pub const TEMPLATES_FILE_MAX: u64 = 16 << 20;

impl Session {
    /// The person's templates, in their order (shared with the window, which lists them in each
    /// message's ribbon, without a copy a frame).
    pub fn templates(&self) -> Arc<Vec<Template>> {
        Arc::clone(&self.templates)
    }

    /// The template titled `title` (any case).
    pub fn template(&self, title: &str) -> Option<Template> {
        let title = template_title(title)?;
        self.templates.iter().find(|t| same_title(&t.title, &title)).cloned()
    }

    /// Where the template titled `title` (any case) is among the person's.
    fn template_at(&self, title: &str) -> Option<usize> {
        let title = template_title(title)?;
        self.templates.iter().position(|t| same_title(&t.title, &title))
    }

    /// Keep `t` among the person's templates: in the place of the one titled `was` (renamed), or
    /// of one with its title, else at the end. Renamed to another one's title, it's refused.
    pub fn set_template(&mut self, t: Template, was: Option<&str>) -> CmdResult {
        let mine = was.and_then(|w| self.template_at(w));
        let other = self.template_at(&t.title);
        if mine.is_some() && other.is_some_and(|o| Some(o) != mine) {
            return Err(CmdError::Params("another template has that title".into()));
        }
        let place = mine.or(other);
        if place.is_none() && self.templates.len() >= TEMPLATES_MAX {
            return Err(CmdError::Params(format!("there are {TEMPLATES_MAX} templates, the most kept: delete one first")));
        }
        let title = t.title.clone();
        let mut all = self.templates.as_ref().clone();
        match place.and_then(|i| all.get_mut(i)) {
            Some(slot) => *slot = t,
            None => all.push(t),
        }
        self.keep_templates(all)?;
        Ok(serde_json::json!({ "title": title }))
    }

    /// Delete the person's template titled `title`.
    pub fn remove_template(&mut self, title: &str) -> CmdResult {
        let at = self.template_at(title).ok_or_else(|| CmdError::Params("no template has that title".into()))?;
        let mut all = self.templates.as_ref().clone();
        let gone = all.remove(at);
        self.keep_templates(all)?;
        Ok(serde_json::json!({ "removed": gone.title }))
    }

    /// Put template `title` into the message being written at character `at` (default: its
    /// start, where a reply's words go): with its look, or, in a message sent as plain text or
    /// for a template with none, in the look of what's before it, as typing would. Where it ends.
    pub fn insert_template(&mut self, title: &str, at: Option<usize>) -> CmdResult {
        let t = self.template(title).ok_or_else(|| CmdError::Params("no template has that title".into()))?;
        let c = self.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let (text, styles) = t.parts();
        c.styles.fit(&c.body);
        let at = at.unwrap_or(0).min(c.body.chars().count());
        let end = at.saturating_add(text.chars().count());
        if c.plain || styles.is_plain() {
            let old = c.body.clone();
            let byte = old.char_indices().nth(at).map_or(old.len(), |(b, _)| b);
            c.body.insert_str(byte, &text);
            let around = match at.checked_sub(1) {
                Some(before) => Style { link: None, ..c.styles.style(before).for_typing() },
                None => c.typed.clone(),
            };
            let mut st = std::mem::take(&mut c.styles);
            st.edit_at(&old, &c.body, &around, Some(end));
            c.styles = st;
        } else {
            rich::splice(&mut c.body, &mut c.styles, at..at, &text, &styles);
        }
        Ok(serde_json::json!({ "end": end }))
    }

    /// The person's templates as `all`, written to the disk first: none written over what
    /// couldn't be read, nor a file past [`TEMPLATES_FILE_MAX`]; kept as they were when it can't
    /// be written.
    fn keep_templates(&mut self, all: Vec<Template>) -> Result<(), CmdError> {
        if self.docs_unread.contains(TEMPLATES_DOC) {
            return Err(CmdError::Failed("your templates couldn't be read, so changes to them can't be kept".into()));
        }
        if let Some(store) = &self.store {
            let bytes = serde_json::to_vec(&all).map_err(|e| CmdError::Failed(format!("your templates couldn't be kept: {e}")))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > TEMPLATES_FILE_MAX {
                let mb = TEMPLATES_FILE_MAX >> 20;
                return Err(CmdError::Params(format!("your templates would take more than {mb} MB: shorten or delete one first")));
            }
            store.save_doc(TEMPLATES_DOC, &all).map_err(|e| CmdError::Failed(format!("your templates couldn't be kept: {e}")))?;
        }
        self.templates = Arc::new(all);
        // A rule that answers with one that changed waits for the person to see it.
        if self.turn_off_unagreed() {
            self.save_rules();
        }
        Ok(())
    }

    /// The person's templates read as the session opens: a file damaged or too long is set aside
    /// and the list starts empty; one that can't be read is never written over.
    pub(in crate::session) fn load_templates(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<ReadTemplates>(TEMPLATES_DOC, TEMPLATES_FILE_MAX) {
            Ok(read) => self.templates = Arc::new(read.0),
            Err(e) => {
                log::warn!("the templates couldn't be read: {e}");
                self.docs_unread.insert(TEMPLATES_DOC);
            }
        }
    }
}
