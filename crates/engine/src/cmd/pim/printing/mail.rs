// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail on paper: a message as a memo, several one after the other, and the list as a table, its
//! columns and headings as the list has them.

use quatrelle_model::{MessageKey, Summary};

use super::*;
use crate::{NOT_DOWNLOADED, Row, mime};

/// Most messages printed whole at once, and most bytes of them read.
const MAX_MEMOS: usize = 200;
const MAX_MEMO_BYTES: usize = 64 << 20;

/// An attachment of the message read, to print with it ([`Session::print_files`]).
#[derive(Clone, Debug)]
pub struct PrintFile {
    pub name: String,
    pub what: PrintFileIs,
}

/// What it is, as far as it can be printed here.
#[derive(Clone, Debug)]
pub enum PrintFileIs {
    /// A picture's or a PDF's bytes, to be drawn.
    Picture(Vec<u8>),
    Pdf(Vec<u8>),
    /// A text file, read in its charset.
    Text(String),
    /// A message attached, as it prints by itself.
    Message(Box<print::Doc>),
    /// A kind only its own program prints.
    Other,
    /// It can't be taken out of the message, or is too big to print with it.
    Unreadable,
}

/// Most attachments printed with a message, most bytes of them, and of one's text.
const MAX_FILES: usize = 50;
const MAX_FILES_BYTES: usize = 96 << 20;
const MAX_TEXT: usize = 2 << 20;

impl Session {
    /// The attachments of the message read, to print with it: those shown in the text left out
    /// (they aren't files to the reader).
    pub fn print_files(&self) -> Result<Vec<PrintFile>, CmdError> {
        self.whole_here()?;
        let r = self.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        let m = r.parsed.as_ref().ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
        let raw = self.readable_raw(&r.key).ok_or_else(|| CmdError::Failed(NOT_DOWNLOADED.into()))?;
        let mut bytes = 0usize;
        let files = m.attachments.iter().filter(|a| !a.inline).take(MAX_FILES).map(|a| {
            // Its bytes, within what's left of the room for them all.
            let mut data = || {
                let data = mime::attachment_data(&raw, a.index).filter(|d| !d.is_empty() && bytes.saturating_add(d.len()) <= MAX_FILES_BYTES)?;
                bytes += data.len();
                Some(data)
            };
            let what = match (a.kind(), mime::text_preview_kind(&a.mime, &a.name)) {
                (mime::AttachmentKind::Image, _) => data().map(PrintFileIs::Picture),
                (mime::AttachmentKind::Pdf, _) => data().map(PrintFileIs::Pdf),
                (_, Some("message")) => data().and_then(|d| mime::parse(&d)).map(|m| PrintFileIs::Message(Box::new(self.memo(&m)))),
                // A web page isn't its source.
                _ if is_web_page(&a.mime, &a.name) => Some(PrintFileIs::Other),
                (_, Some(_)) => mime::attachment_text(&raw, a.index).map(|t| PrintFileIs::Text(print::cut(&t, MAX_TEXT).to_string())),
                _ => Some(PrintFileIs::Other),
            };
            PrintFile { name: a.name.clone(), what: what.unwrap_or(PrintFileIs::Unreadable) }
        });
        Ok(files.collect())
    }

    /// A message as it prints: subject, header, text and the names of its attachments.
    pub(crate) fn memo(&self, m: &mime::Parsed) -> print::Doc {
        // In the window's language, the date as Quatrelle writes it there (upstream issue #291).
        let w = &self.mail_words.print;
        let mut header = vec![(w.from.clone(), m.from.to_string())];
        if !m.to.is_empty() {
            header.push((w.to.clone(), quatrelle_model::addr::format_list(&m.to)));
        }
        if !m.cc.is_empty() {
            header.push((w.cc.clone(), quatrelle_model::addr::format_list(&m.cc)));
        }
        if m.date > 0 {
            header.push((w.date.clone(), self.mail_words.time(m.date, &self.clock)));
        }
        let files: Vec<String> = m.attachments.iter().filter(|a| !a.inline).map(|a| a.name.clone()).collect();
        if !files.is_empty() {
            header.push((w.attachments.clone(), files.join(", ")));
        }
        print::Doc {
            title: m.subject.clone(),
            header,
            body: m.text.clone(),
            cut: w.cut.clone(),
            setup: self.print_setup("memo", &m.subject),
            rtl: w.rtl,
            ..Default::default()
        }
    }

    /// Messages as `messages.exportPdf`'s params ask: the list, or each one whole.
    pub(super) fn messages_doc(&self, v: &Value) -> Result<print::Doc, CmdError> {
        let named: Option<Vec<MessageKey>> = match v.get("keys") {
            None => None,
            Some(k) => {
                let ids = k.as_array().ok_or_else(|| CmdError::Params("`keys` is a list of messages".into()))?;
                Some(ids.iter().take(MAX_ROWS).filter_map(Value::as_str).filter_map(MessageKey::from_id).collect())
            }
        };
        match p::str(v, "style").unwrap_or("table") {
            "table" => Ok(self.list_doc(named.as_deref())),
            "memo" => {
                let keys = named.unwrap_or_else(|| self.own_messages());
                let (doc, left) = self.memos(&keys)?;
                match left {
                    0 => Ok(doc),
                    // Said rather than left out: a command has no page to show it on.
                    n => Err(CmdError::Failed(format!("{n} of the messages: {NOT_DOWNLOADED}"))),
                }
            }
            x => Err(CmdError::Params(format!("`{x}` is not a style (table, memo)"))),
        }
    }

    /// These messages one after the other, each on pages of its own, and how many of them aren't
    /// in it: those whose text isn't on this computer, and those past [`MAX_MEMOS`].
    pub fn memos(&self, keys: &[MessageKey]) -> Result<(print::Doc, usize), CmdError> {
        let mut docs: Vec<print::Doc> = Vec::new();
        let mut bytes = 0usize;
        for key in keys.iter().take(MAX_MEMOS) {
            // The one read is as it's shown (its protection taken off, its time told).
            let read = self.reading.as_ref().filter(|r| r.key == *key && !r.text_first).and_then(|r| r.parsed.clone());
            let doc = match read {
                Some(m) => self.memo(&m),
                None => {
                    let Some(raw) = self.readable_raw(key).filter(|_| bytes < MAX_MEMO_BYTES) else { continue };
                    bytes = bytes.saturating_add(raw.len());
                    let Some(mut m) = mime::parse(&raw) else { continue };
                    if m.date <= 0 {
                        m.date = self.summary(key).map_or(0, |s| s.date);
                    }
                    self.memo(&m)
                }
            };
            docs.push(doc);
        }
        let left = keys.len() - docs.len();
        let mut docs = docs.into_iter();
        let first = docs.next().ok_or_else(|| CmdError::Disabled(if keys.is_empty() { "select a message first" } else { NOT_DOWNLOADED }.into()))?;
        Ok((print::Doc { next: docs.collect(), ..first }, left))
    }

    /// The list of messages as it's shown (`only`, these alone, in this order), a row to each,
    /// under its headings: the columns of the list, in their order.
    pub fn list_doc(&self, only: Option<&[MessageKey]>) -> print::Doc {
        let sent = matches!(self.view_role(), Some(FolderRole::Sent | FolderRole::Drafts | FolderRole::Outbox)) || self.view == crate::View::Outbox;
        let columns = self.printed_columns(sent);
        let mut rows: Vec<Vec<print::Cell>> = vec![columns.iter().map(|c| c.heading()).collect()];
        let row = |m: &Summary, count: usize, unread: usize| -> Vec<print::Cell> {
            let bold = if count > 1 { unread > 0 } else { !m.flags.seen };
            columns.iter().map(|c| c.cell(self.printed_field(c.code, m, sent, count), bold)).collect()
        };
        let mut left = 0usize;
        match only {
            Some(keys) => {
                rows.extend(keys.iter().take(MAX_ROWS).filter_map(|k| self.summary(k)).map(|m| row(m, 1, 0)));
                left = keys.len().saturating_sub(MAX_ROWS);
            }
            None => {
                for r in self.rows() {
                    let full = rows.len() > MAX_ROWS;
                    let heading = |text: String| vec![print::Cell { span: columns.len(), background: Some(SHADE), ..cell(vec![vec![bold(text)]]) }];
                    match r {
                        Row::Message { .. } if full => left += 1,
                        Row::Message { index, count, unread } => rows.extend(self.list.get(*index).map(|m| row(m, *count, *unread))),
                        _ if full => {}
                        Row::Header(name) => rows.push(heading(self.word(name))),
                        Row::Group(name) => rows.push(heading(short(name))),
                    }
                }
            }
        }
        if left > 0 {
            let more = MailWords::fill(&self.word("{n} more"), &[("n", &left.to_string())]);
            rows.push(vec![print::Cell { span: columns.len(), ..cell(vec![vec![print::Run { color: Some(DIM), ..run(more) }]]) }]);
        }
        let title = self.printed_view();
        self.print_doc("table", &title, Vec::new(), "", vec![table(rows, true)])
    }

    /// What the list shows, in the window's language: the folder's name, or what was searched.
    fn printed_view(&self) -> String {
        match (self.open_search_folder_name(), &self.search) {
            (Some(name), _) => name.to_string(),
            (None, Some((query, _))) => query.clone(),
            (None, None) => (self.mail_words.print.folder)(&self.view_title()),
        }
    }

    /// The list's columns as they're printed: those shown, in their order, without the
    /// checkboxes; the marks (importance, attachments, flag) narrow, the subject the widest.
    fn printed_columns(&self, sent: bool) -> Vec<Column> {
        let shown = |c: &&'static str| !matches!(*c, "checkboxes" | "icon") && !self.prefs.hidden_columns.contains(*c);
        self.prefs
            .table_columns()
            .into_iter()
            .filter(shown)
            .map(|code| {
                let (name, share) = match code {
                    "importance" => ("!".to_string(), 3.0),
                    "attachments" => (CLIP.to_string(), 4.5),
                    "from" => (self.word(if sent { "To" } else { "From" }), 21.0),
                    "subject" => (self.word("Subject"), 27.0),
                    "received" => (self.word("Received"), 21.0),
                    "size" => (self.word("Size"), 7.5),
                    "categories" => (self.word("Categories"), 12.0),
                    _ => (FLAG.to_string(), 4.0),
                };
                Column { code, name, share }
            })
            .collect()
    }

    /// What a message has in one of the list's columns.
    fn printed_field(&self, code: &str, m: &Summary, sent: bool, count: usize) -> String {
        match code {
            "importance" => match m.importance {
                i if i > 0 => "!".into(),
                i if i < 0 => "↓".into(),
                _ => String::new(),
            },
            "attachments" if m.has_attachments => CLIP.into(),
            "from" => {
                let who = if sent { quatrelle_model::addr::display_list(&m.to) } else { m.from.display().to_string() };
                if count > 1 { format!("{} ({count})", short(&who)) } else { short(&who) }
            }
            "subject" if m.subject.trim().is_empty() => self.word("(no subject)"),
            "subject" => short(&m.subject),
            "received" => self.mail_words.time(m.received_at(), &self.clock),
            "size" if m.size > 0 => (self.mail_words.print.size)(u64::from(m.size)),
            "categories" => {
                self.categories_of(m).iter().take(20).map(|c| short(&(self.mail_words.print.category)(&c.name))).collect::<Vec<_>>().join(", ")
            }
            "flag" if m.flags.follow_up_complete() => "✓".into(),
            "flag" if m.flags.flagged => FLAG.into(),
            _ => String::new(),
        }
    }
}

/// An attachment's mark and a flag's.
const CLIP: &str = "\u{1F4CE}";
const FLAG: &str = "⚑";

/// A column of the printed list.
struct Column {
    code: &'static str,
    name: String,
    /// Its share of the width, in hundredths.
    share: f32,
}

impl Column {
    fn cell(&self, text: String, bold: bool) -> print::Cell {
        print::Cell { width: Some(print::Width::Percent(self.share)), ..cell(vec![vec![print::Run { bold, size: Some(8.5), ..run(text) }]]) }
    }

    fn heading(&self) -> print::Cell {
        print::Cell { background: Some(SHADE), nowrap: true, ..self.cell(self.name.clone(), true) }
    }
}

/// An HTML file.
fn is_web_page(mime: &str, name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    mime.eq_ignore_ascii_case("text/html")
        || mime.eq_ignore_ascii_case("application/xhtml+xml")
        || ["html", "htm", "xhtml", "mht"].contains(&ext.as_str())
}
