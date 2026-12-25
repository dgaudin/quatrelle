// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Contacts, contact groups, calendar items, tasks, notes and journal entries as they come in.
//! A repeating appointment's changed occurrences come in as events of their own, each replacing
//! its occurrence (`RECURRENCE-ID`); an exception item that is none of them is counted. The files
//! of a contact or calendar item come in on its card or event (`pst_pim::files`); a task, a note
//! and a journal entry have nowhere to keep one, and theirs are counted. The account's contacts
//! and calendar are one document, written whole at each change, and written as one `.ics` and one
//! `.vcf` that Quatrelle must read back (in full up to 16 MiB each), so the files kept there are
//! held to [`MAX_FILE`] each and [`MAX_FILES`] in all, and those past either are counted as too
//! big.
//!
//! That document is the session's to write, and the account may be in use: what comes in goes in the
//! import's own ([`quatrelle_model::IMPORT_PIM_DOC`]), which the session takes in at the end.

use std::collections::HashSet;

use quatrelle_model::IMPORT_PIM_DOC;

use super::super::item::{EXCEPTION, File};
use super::*;

/// A file of a contact or calendar item kept at most, as its line holds it (base64)…
const MAX_FILE: usize = 1 << 20;
/// …and all of them in the account's contacts and calendar: half what a calendar or address book
/// file is read to, leaving the rest to their text and the folding of their lines.
const MAX_FILES: usize = 8 << 20;

/// The contacts, calendar items, notes and tasks brought in, earlier runs' among them.
#[derive(Clone, Copy, Debug, Default)]
pub(in super::super) struct Counts {
    pub(in super::super) contacts: usize,
    pub(in super::super) events: usize,
    pub(in super::super) notes: usize,
    pub(in super::super) tasks: usize,
}

impl Counts {
    /// Those of `pim` too. A changed occurrence of a repeating appointment is an event of its own, not another item.
    pub(in super::super) fn add(&mut self, pim: &Pim) {
        self.contacts = self.contacts.saturating_add(pim.cards.len());
        self.events = self.events.saturating_add(pim.events.iter().filter(|e| e.event.recurrence_id.is_none()).count());
        self.notes = self.notes.saturating_add(pim.notes.len());
        self.tasks = self.tasks.saturating_add(pim.tasks.len());
    }

    pub(in super::super) fn none(&self) -> bool {
        self.contacts == 0 && self.events == 0 && self.notes == 0 && self.tasks == 0
    }
}

/// What the account had as the import began: one of these that comes in is there already. An earlier run cut
/// short brought it in, and its journal doesn't say so; or it's a meeting the account has.
#[derive(Default)]
pub(in super::super) struct There {
    /// By their ids (a calendar item's in this computer's calendar, where the file's go).
    ids: HashSet<String>,
    /// Those a run by 1.14 or before was cut short on, which gave ids by the order they came in: by what they
    /// are, without their id ([`unnamed`]), and how many are so.
    unnamed: HashMap<String, usize>,
}

impl There {
    pub(in super::super) fn add(&mut self, pim: &Pim) {
        self.ids.extend(pim.cards.iter().map(|c| format!("card {}", c.card.uid)));
        self.ids.extend(pim.events.iter().filter(|e| e.calendar == LOCAL).map(|e| format!("event {}", e.event.uid)));
        self.ids.extend(pim.notes.iter().map(|n| format!("note {}", n.note.uid)));
        self.ids.extend(pim.tasks.iter().map(|t| format!("task {}", t.task.uid)));
    }

    /// One brought in by 1.14 that its journal doesn't note.
    pub(in super::super) fn add_unnamed(&mut self, item: &Pim) {
        let n = self.unnamed.entry(unnamed(item)).or_default();
        *n = n.saturating_add(1);
    }

    /// Whether `item` (one item: a series with its changed occurrences) is there.
    fn has(&mut self, item: &Pim) -> bool {
        let mut own = There::default();
        own.add(item);
        if own.ids.iter().any(|id| self.ids.contains(id)) {
            return true;
        }
        if self.unnamed.is_empty() {
            return false;
        }
        match self.unnamed.get_mut(&unnamed(item)).filter(|n| **n > 0) {
            Some(n) => {
                *n = n.saturating_sub(1);
                true
            }
            None => false,
        }
    }
}

/// What an item is, whatever its id: its first event, card, note or task, written out without one.
fn unnamed(item: &Pim) -> String {
    let json = |v: serde_json::Result<String>| v.unwrap_or_default();
    if let Some(e) = item.events.first() {
        let mut e = quatrelle_model::ical::CalEvent { uid: String::new(), ..e.event.clone() };
        // As the session reads it.
        e.adopt_kept_conference();
        json(serde_json::to_string(&e))
    } else if let Some(c) = item.cards.first() {
        json(serde_json::to_string(&quatrelle_model::vcard::Card { uid: String::new(), ..c.card.clone() }))
    } else if let Some(n) = item.notes.first() {
        json(serde_json::to_string(&Note { uid: String::new(), ..n.note.clone() }))
    } else if let Some(t) = item.tasks.first() {
        json(serde_json::to_string(&quatrelle_model::pim::Task { uid: String::new(), ..t.task.clone() }))
    } else {
        String::new()
    }
}

impl Out<'_> {
    /// A contact, contact group, calendar item, task, note or journal entry (anything else in
    /// their folders is left out).
    pub(in super::super) fn add_pim(&mut self, it: Item) {
        let mut came = Pim::default();
        self.pim_item(it, &mut came);
        let mut count = Counts::default();
        count.add(&came);
        if count.none() {
            return;
        }
        self.brought.add(&came);
        if self.there.has(&came) {
            return;
        }
        self.pim.events.append(&mut came.events);
        self.pim.cards.append(&mut came.cards);
        self.pim.notes.append(&mut came.notes);
        self.pim.tasks.append(&mut came.tasks);
        self.pim_changed = true;
    }

    /// Keep what came in, in the import's document.
    pub(in super::super) fn save_pim(&mut self) -> Result<(), String> {
        self.pim.version = quatrelle_model::pim::PIM_VERSION;
        self.pim.ensure_defaults();
        self.store.save_account_doc(self.account, IMPORT_PIM_DOC, &self.pim).map_err(|e| e.to_string())?;
        self.pim_changed = false;
        Ok(())
    }

    fn pim_item(&mut self, mut it: Item, came: &mut Pim) {
        let Some(x) = it.extra.take() else { return };
        let x = &x;
        // Its files left out as they were read count, whatever becomes of it.
        for (reason, n) in std::mem::take(&mut it.left_out) {
            self.lose(reason, n);
        }
        let files = std::mem::take(&mut it.files);
        // The same in every run, so that one a run cut short brought in is known.
        let uid = format!("pst-{}-{}.{}@quatrelle.invalid", self.account, self.item_now.0, self.item_now.1);
        let class = it.class.to_ascii_lowercase();
        if class.starts_with("ipm.activity") {
            // Quatrelle has no journal: an entry is a note, saying when it was.
            let text = crate::pst_pim::journal_text(x, &it.subject, &it.body);
            if text.is_empty() {
                self.skipped += 1;
                return;
            }
            let note = Note { uid, text, color: NOTE_YELLOW, modified: x.modified.unwrap_or(it.date), ..Default::default() };
            came.notes.push(StoredNote { note, ..Default::default() });
            self.no_place(&files);
        } else if class.starts_with("ipm.distlist") {
            let mut card = crate::pst_pim::group_of(x, &it.subject, &it.body, uid.clone());
            card.extra.extend(self.card_files(files, &uid));
            came.cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
        } else if class.starts_with("ipm.stickynote") {
            // A note's text is its body (its subject is the first line of it).
            let text = if it.body.trim().is_empty() { it.subject.clone() } else { it.body.replace("\r\n", "\n") };
            if text.trim().is_empty() {
                self.skipped += 1;
                return;
            }
            let note = Note {
                uid,
                text: text.trim_end().to_string(),
                color: x.note_color.unwrap_or(NOTE_YELLOW),
                modified: x.modified.unwrap_or(it.date),
                width: x.note_width,
                height: x.note_height,
            };
            came.notes.push(StoredNote { note, ..Default::default() });
            self.no_place(&files);
        } else if class.starts_with("ipm.task") {
            let task = crate::pst_pim::task_of(x, &it.subject, &it.body, it.importance, it.date, uid);
            came.tasks.push(StoredTask { task, ..Default::default() });
            self.no_place(&files);
        } else if class.starts_with("ipm.contact") {
            let mut card = crate::pst_pim::card_of(x, &it.body, uid.clone());
            card.extra.extend(self.card_files(files, &uid));
            came.cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
        } else {
            let people: Vec<EmailAddress> = it.to.iter().chain(&it.cc).cloned().collect();
            let Some(mut event) = crate::pst_pim::event_of(x, &it.subject, &it.body, &it.from, &people, uid.clone()) else {
                self.skipped += 1;
                return;
            };
            // Its changed occurrences are attached to it as items of their own; its files besides.
            let (own, files): (Vec<File>, Vec<File>) =
                files.into_iter().partition(|f| matches!(f, File::Message(m) if m.class.eq_ignore_ascii_case(EXCEPTION)));
            let own: Vec<Item> = own.into_iter().filter_map(|f| if let File::Message(m) = f { Some(*m) } else { None }).collect();
            let lines = self.event_files(files, &uid);
            with_files(&mut event, lines);
            let changed = {
                let guests: Vec<Vec<EmailAddress>> = own.iter().map(|o| o.to.iter().chain(&o.cc).cloned().collect()).collect();
                let none = crate::pst_pim::Extra::default();
                let items: Vec<crate::pst_pim::Own<'_>> = own
                    .iter()
                    .zip(&guests)
                    .map(|(o, guests)| crate::pst_pim::Own { x: o.extra.as_ref().unwrap_or(&none), body: &o.body, people: guests })
                    .collect();
                crate::pst_pim::changed_events(x, &it.subject, &it.body, &it.from, &people, &uid, &items)
            };
            came.events.push(StoredEvent { calendar: LOCAL.into(), event, ..Default::default() });
            // Each with the files of its own item.
            let mut own: Vec<Option<Item>> = own.into_iter().map(Some).collect();
            for (mut e, found) in changed {
                if let Some(mut item) = found.and_then(|i| own.get_mut(i)).and_then(Option::take) {
                    for (reason, n) in std::mem::take(&mut item.left_out) {
                        self.lose(reason, n);
                    }
                    let lines = self.event_files(item.files, &uid);
                    with_files(&mut e, lines);
                }
                came.events.push(StoredEvent { calendar: LOCAL.into(), event: e, ..Default::default() });
            }
            // One that isn't any occurrence (no time of its own, or one taken already) is
            // counted, its files with it.
            let unused = own.iter().flatten().count();
            if unused > 0 {
                log::info!("{unused} changed occurrences of a repeating appointment could not be placed");
                self.skipped += unused;
            }
        }
    }

    /// `n` files left out for `reason`.
    pub(super) fn lose(&mut self, reason: FileLeftOut, n: usize) {
        let c = self.files_left_out.entry(reason).or_default();
        *c = c.saturating_add(n);
    }

    /// The files of an item that has nowhere to keep them, counted.
    fn no_place(&mut self, files: &[File]) {
        if !files.is_empty() {
            log::info!("{} files of a task, note or journal entry were left out: it has nowhere to keep them", files.len());
            self.lose(FileLeftOut::NoPlace, files.len());
        }
    }

    /// An event's files as its lines, those that fit.
    fn event_files(&mut self, files: Vec<File>, uid: &str) -> Vec<String> {
        let files: Vec<_> = files.into_iter().enumerate().filter_map(|(i, f)| self.file_of(f, &format!("{i}.{uid}"))).collect();
        files.into_iter().filter_map(|(name, mime, data)| self.keep_file(&data, || crate::pst_pim::event_file(&name, &mime, &data))).collect()
    }

    /// A card's files as its lines, those that fit (its picture is its own).
    fn card_files(&mut self, files: Vec<File>, uid: &str) -> Vec<String> {
        let files: Vec<_> = files.into_iter().enumerate().filter_map(|(i, f)| self.file_of(f, &format!("{i}.{uid}"))).collect();
        files.into_iter().filter_map(|(name, mime, data)| self.keep_file(&data, || crate::pst_pim::card_file(&name, &mime, &data))).collect()
    }

    /// A file's name, type and bytes; an attached message's are its `.eml` (made with
    /// `fallback_id` when it has no id of its own).
    fn file_of(&mut self, f: File, fallback_id: &str) -> Option<(String, String, Vec<u8>)> {
        match f {
            File::Data { name, mime, data, .. } => Some((name, mime, data)),
            File::Message(inner) => {
                let subject = if inner.subject.trim().is_empty() { "message".to_string() } else { inner.subject.trim().to_string() };
                match super::super::rebuild::to_raw(*inner, fallback_id) {
                    Ok(raw) => Some((format!("{subject}.eml"), "message/rfc822".to_string(), raw)),
                    Err(e) => {
                        log::info!("a message attached to a contact or calendar item could not be rebuilt: {e}");
                        self.lose(FileLeftOut::MessageUnreadable, 1);
                        None
                    }
                }
            }
        }
    }

    /// The line holding a file of bytes `data` (made by `line`, once it's known to fit in what the
    /// contacts and calendar keep of files); else it's counted as too big.
    fn keep_file(&mut self, data: &[u8], line: impl FnOnce() -> String) -> Option<String> {
        let kept = self.pim_files;
        let fits = |n: usize| n <= MAX_FILE && kept.saturating_add(n) <= MAX_FILES;
        // Its bytes in base64, before they're written out.
        let line = fits(data.len().div_ceil(3).saturating_mul(4)).then(line).filter(|l| fits(l.len()));
        match &line {
            Some(l) => self.pim_files = kept.saturating_add(l.len()),
            None => {
                log::info!("a file of {} bytes on a contact or calendar item was left out", data.len());
                self.lose(FileLeftOut::TooBig, 1);
            }
        }
        line
    }
}

/// `lines` (an event's files) into the event, before any part of it (an alarm).
fn with_files(e: &mut quatrelle_model::ical::CalEvent, lines: Vec<String>) {
    let at = e.extra.iter().position(|l| l.trim_start().get(..6).is_some_and(|b| b.eq_ignore_ascii_case("BEGIN:"))).unwrap_or(e.extra.len());
    e.extra.splice(at..at, lines);
}
