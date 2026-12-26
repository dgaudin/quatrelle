// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail on paper: a message as a memo, several one after the other, and the list as a table, its
//! columns and headings as the list has them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::dates::Clock;
use quatrelle_model::{MessageKey, Summary};

use super::*;
use crate::session::Readable;
use crate::{NOT_DOWNLOADED, Row, mime};

pub(super) mod body;

use body::{How, Room, Source, Web};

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

/// The attachments of a message, to be read off the window's thread ([`Session::print_files`]).
pub struct FilesWork {
    source: Readable,
    message: Arc<mime::Parsed>,
    words: MailWords,
    clock: Clock,
    how: How,
}

impl FilesWork {
    /// Each attachment and what it is; given up (those read alone) once `stop`ped.
    pub fn read(&self, stop: &AtomicBool) -> Result<Vec<PrintFile>, CmdError> {
        let raw = self.source.raw().ok_or_else(|| CmdError::Failed(NOT_DOWNLOADED.into()))?;
        let mut bytes = 0usize;
        let mut room = Room::default();
        let files = self.message.attachments.iter().filter(|a| !a.inline).take(MAX_FILES).take_while(|_| !stop.load(Ordering::Relaxed)).map(|a| {
            // Its bytes, within what's left of the room for them all.
            let mut data = || {
                let data = mime::attachment_data(&raw, a.index).filter(|d| !d.is_empty() && bytes.saturating_add(d.len()) <= MAX_FILES_BYTES)?;
                bytes += data.len();
                Some(data)
            };
            let what = match (a.kind(), mime::text_preview_kind(&a.mime, &a.name)) {
                (mime::AttachmentKind::Image, _) => data().map(PrintFileIs::Picture),
                (mime::AttachmentKind::Pdf, _) => data().map(PrintFileIs::Pdf),
                (_, Some("message")) => {
                    let raw = data();
                    let read = raw.as_deref().and_then(|d| mime::parse(d).map(|m| (d, m)));
                    // (Its web pictures aren't those of the message read: none is had here.)
                    read.map(|(d, m)| {
                        PrintFileIs::Message(Box::new(memo(
                            &self.words,
                            &self.clock,
                            &m,
                            &self.how,
                            &Web::default(),
                            &Source::Here(d),
                            &mut room,
                            stop,
                        )))
                    })
                }
                // A web page isn't its source.
                _ if is_web_page(&a.mime, &a.name) => Some(PrintFileIs::Other),
                (_, Some(_)) => mime::attachment_text(&raw, a.index).map(|t| PrintFileIs::Text(print::cut(&t, MAX_TEXT).to_string())),
                _ => Some(PrintFileIs::Other),
            };
            PrintFile { name: a.name.clone(), what: what.unwrap_or(PrintFileIs::Unreadable) }
        });
        Ok(files.collect())
    }
}

/// Messages to print one after the other, to be read off the window's thread
/// ([`Session::memos_work`]).
#[derive(Clone)]
pub struct MemosWork {
    messages: Vec<ToPrint>,
    /// How many were asked for, those past [`MAX_MEMOS`] too.
    asked: usize,
    words: MailWords,
    clock: Clock,
    how: How,
    /// The pictures from the web that the message read shows.
    web: Web,
}

#[derive(Clone)]
enum ToPrint {
    /// Read already, and where its pictures are.
    Read(Arc<mime::Parsed>, Box<Readable>),
    /// To be read, and its time in the list.
    Kept(Box<Readable>, i64),
}

impl MemosWork {
    /// Its messages' bodies printed as `setup` says (their text alone, their links' addresses).
    pub fn set_up(&mut self, setup: &crate::PageSetup) {
        (self.how.text, self.how.links) = (setup.text, setup.links);
    }

    /// The document, its page setup still to be given, and how many of the messages aren't in it;
    /// given up (those read alone) once `stop`ped.
    pub fn make(&self, stop: &AtomicBool) -> Result<(print::Doc, usize), CmdError> {
        let mut docs: Vec<print::Doc> = Vec::new();
        let mut bytes = 0usize;
        let mut room = Room::default();
        for message in self.messages.iter().take_while(|_| !stop.load(Ordering::Relaxed)) {
            let doc = match message {
                ToPrint::Read(m, source) => memo(&self.words, &self.clock, m, &self.how, &self.web, &Source::Kept(source), &mut room, stop),
                ToPrint::Kept(source, date) => {
                    if bytes >= MAX_MEMO_BYTES {
                        continue;
                    }
                    let Some(raw) = source.raw() else { continue };
                    bytes = bytes.saturating_add(raw.len());
                    let Some(mut m) = mime::parse(&raw) else { continue };
                    if m.date <= 0 {
                        m.date = *date;
                    }
                    memo(&self.words, &self.clock, &m, &self.how, &Web::default(), &Source::Here(&raw), &mut room, stop)
                }
            };
            docs.push(doc);
        }
        let left = self.asked.saturating_sub(docs.len());
        let mut docs = docs.into_iter();
        let none = if self.asked == 0 { "select a message first" } else { NOT_DOWNLOADED };
        let first = docs.next().ok_or_else(|| CmdError::Disabled(none.into()))?;
        Ok((print::Doc { next: docs.collect(), ..first }, left))
    }
}

/// A message as it prints: subject, header, its body as it reads (or its text alone, when that's
/// `how`) and the names of its attachments, its page setup still to be given.
#[allow(clippy::too_many_arguments)]
fn memo(
    words: &MailWords,
    clock: &Clock,
    m: &mime::Parsed,
    how: &How,
    web: &Web,
    source: &Source<'_>,
    room: &mut Room,
    stop: &AtomicBool,
) -> print::Doc {
    // In the window's language, the date as Quatrelle writes it there (upstream issue #291).
    let w = &words.print;
    let mut header = vec![(w.from.clone(), m.from.to_string())];
    if !m.to.is_empty() {
        header.push((w.to.clone(), quatrelle_model::addr::format_list(&m.to)));
    }
    if !m.cc.is_empty() {
        header.push((w.cc.clone(), quatrelle_model::addr::format_list(&m.cc)));
    }
    if m.date > 0 {
        header.push((w.date.clone(), words.time(m.date, clock)));
    }
    let files: Vec<String> = m.attachments.iter().filter(|a| !a.inline).map(|a| a.name.clone()).collect();
    if !files.is_empty() {
        header.push((w.attachments.clone(), files.join(", ")));
    }
    // Mail in plain text is its text, as ever.
    let parts = body::parts(m, how, web, source, room, stop);
    let (body, blocks) = match () {
        () if parts.is_empty() => (m.text.clone(), Vec::new()),
        // The words the reading pane shows: not those the message hides.
        () if how.text => (print::text_alone(&parts), Vec::new()),
        () => (String::new(), vec![print::Block::Message(parts)]),
    };
    print::Doc { title: m.subject.clone(), header, body, blocks, cut: w.cut.clone(), alone: w.alone.clone(), rtl: w.rtl, ..Default::default() }
}

impl Session {
    /// The attachments of the message read, to print with it: those shown in the text left out
    /// (they aren't files to the reader). They're read by [`FilesWork::read`], on any thread.
    pub fn print_files(&self) -> Result<FilesWork, CmdError> {
        self.whole_here()?;
        let r = self.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
        let m = r.parsed.as_ref().ok_or_else(|| CmdError::Disabled(crate::STILL_DOWNLOADING.into()))?;
        Ok(FilesWork {
            source: self.readable(&r.key),
            message: m.clone(),
            words: self.mail_words.clone(),
            clock: self.clock,
            how: self.how_printed(),
        })
    }

    /// The message read, `m`, to be made a document off the window's thread.
    pub(crate) fn message_work(&self, key: &MessageKey, m: Arc<mime::Parsed>) -> MemosWork {
        MemosWork {
            messages: vec![ToPrint::Read(m, Box::new(self.readable(key)))],
            asked: 1,
            words: self.mail_words.clone(),
            clock: self.clock,
            how: self.how_printed(),
            web: self.web_printed(),
        }
    }

    /// How a message's body is printed: as its page setup says.
    fn how_printed(&self) -> How {
        let setup = self.prefs.print_setups.of("memo");
        How { text: setup.text, links: setup.links, clean: self.prefs.clean_links, read: self.print_pictures }
    }

    /// The pictures from the web the message read shows: those already here, and only when it may
    /// show them. None is asked for to print.
    fn web_printed(&self) -> Web {
        if !self.pictures_allowed() {
            return Web::default();
        }
        let here = |src: String| match self.pictures.get(&src) {
            Some(crate::Picture::Ready(bytes)) => Some((src, bytes.clone())),
            _ => None,
        };
        self.remote_pictures().into_iter().filter_map(here).collect()
    }

    /// Messages as `messages.exportPdf`'s params ask: the list, or each one whole.
    pub(super) fn messages_doc(&self, v: &Value) -> Result<print::Doc, CmdError> {
        let named = self.messages_named(v)?;
        match p::str(v, "style").unwrap_or("table") {
            "table" => Ok(self.list_doc(named.as_deref())),
            "memo" => {
                let (doc, left) = self.memos(&named.unwrap_or_else(|| self.own_messages()))?;
                making::all_there(left)?;
                Ok(doc)
            }
            x => Err(CmdError::Params(format!("`{x}` is not a style (table, memo)"))),
        }
    }

    /// The messages its params name (`keys`), when they do.
    pub(super) fn messages_named(&self, v: &Value) -> Result<Option<Vec<MessageKey>>, CmdError> {
        let Some(k) = v.get("keys") else { return Ok(None) };
        let ids = k.as_array().ok_or_else(|| CmdError::Params("`keys` is a list of messages".into()))?;
        Ok(Some(ids.iter().take(MAX_ROWS).filter_map(Value::as_str).filter_map(MessageKey::from_id).collect()))
    }

    /// These messages one after the other, each on pages of its own, and how many of them aren't
    /// in it: those whose text isn't on this computer, and those past [`MAX_MEMOS`].
    pub fn memos(&self, keys: &[MessageKey]) -> Result<(print::Doc, usize), CmdError> {
        let (mut doc, left) = self.memos_work(keys).make(&AtomicBool::new(false))?;
        doc.setup = self.print_setup("memo", &doc.title);
        Ok((doc, left))
    }

    /// [`Session::memos`] to be made on any thread: hundreds of messages are read for it.
    pub fn memos_work(&self, keys: &[MessageKey]) -> MemosWork {
        let one = |key: &MessageKey| {
            // The one read is as it's shown (its protection taken off, its time told).
            match self.reading.as_ref().filter(|r| r.key == *key && !r.text_first).and_then(|r| r.parsed.clone()) {
                Some(m) => ToPrint::Read(m, Box::new(self.readable(key))),
                None => ToPrint::Kept(Box::new(self.readable(key)), self.summary(key).map_or(0, |s| s.date)),
            }
        };
        let messages = keys.iter().take(MAX_MEMOS).map(one).collect();
        let web = if self.reading.as_ref().is_some_and(|r| keys.contains(&r.key)) { self.web_printed() } else { Web::default() };
        MemosWork { messages, asked: keys.len(), words: self.mail_words.clone(), clock: self.clock, how: self.how_printed(), web }
    }

    /// The list of messages as it's shown (`only`, these alone, in this order), a row to each,
    /// under its headings: the columns of the list, in their order.
    pub fn list_doc(&self, only: Option<&[MessageKey]>) -> print::Doc {
        let sent = matches!(self.view_role(), Some(FolderRole::Sent | FolderRole::Drafts | FolderRole::Outbox)) || self.view == crate::View::Outbox;
        // The recipients under the sender's heading, unless they've a column of their own.
        let sent = sent && !self.list_look().shows("to");
        let columns = self.printed_columns(sent);
        let mut rows: Vec<Vec<print::Cell>> = vec![columns.iter().map(|c| c.heading()).collect()];
        let row = |m: &Summary, count: usize, unread: usize| -> Vec<print::Cell> {
            let unread = if count > 1 { unread > 0 } else { !m.flags.seen };
            let look = self.row_style(m, unread).look;
            let bold = unread && self.prefs.unread_look || look.bold;
            columns.iter().map(|c| c.cell(self.printed_field(c.code, m, sent, count), bold, look.strike)).collect()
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
        let look = self.list_look();
        let mut columns: Vec<Column> = look
            .columns()
            .into_iter()
            .filter(|c| !matches!(*c, "checkboxes" | "icon") && look.shows(c))
            .map(|code| {
                let (name, share) = match code {
                    "importance" => ("!".to_string(), 3.0),
                    "attachments" => (CLIP.to_string(), 4.5),
                    "from" => (self.word(if sent { "To" } else { "From" }), 21.0),
                    "subject" => (self.word("Subject"), 27.0),
                    "received" => (self.word("Received"), 21.0),
                    "size" => (self.word("Size"), 7.5),
                    "categories" => (self.word("Categories"), 12.0),
                    "to" => (self.word("To"), 21.0),
                    "cc" => (self.word("Cc"), 21.0),
                    "sent" => (self.word("Sent on"), 21.0),
                    "folder" => (self.word("In folder"), 14.0),
                    "account" => (self.word("Account"), 16.0),
                    "sensitivity" => (self.word("Sensitivity"), 12.0),
                    "due" => (self.word("Due date"), 12.0),
                    "expires" => (self.word("Expires"), 21.0),
                    _ => (FLAG.to_string(), 4.0),
                };
                Column { code, name, share }
            })
            .collect();
        // Those added take their room from all of them.
        let all: f32 = columns.iter().map(|c| c.share).sum();
        if all > 100.0 {
            columns.iter_mut().for_each(|c| c.share *= 100.0 / all);
        }
        columns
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
            "to" => short(&quatrelle_model::addr::display_list(&m.to)),
            "cc" => short(&quatrelle_model::addr::display_list(&m.cc)),
            "sent" => self.mail_words.time(m.date, &self.clock),
            "folder" => {
                let name = self.folder(&m.key.account, &m.key.folder).map_or_else(|| m.key.folder.clone(), |f| f.display_name().to_string());
                short(&(self.mail_words.print.folder)(&name))
            }
            "account" => self.account(&m.key.account).map(|a| short(a.own_name().unwrap_or(&a.config.email))).unwrap_or_default(),
            "sensitivity" if !m.sensitivity.is_normal() => self.word(crate::session::sensitivity_group(m.sensitivity)),
            "due" => self.follow_up_due(m).map(|d| self.print_day(d)).unwrap_or_default(),
            "expires" if m.expires != 0 => self.mail_words.time(m.expires, &self.clock),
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
    fn cell(&self, text: String, bold: bool, strike: bool) -> print::Cell {
        print::Cell { width: Some(print::Width::Percent(self.share)), ..cell(vec![vec![print::Run { bold, strike, size: Some(8.5), ..run(text) }]]) }
    }

    fn heading(&self) -> print::Cell {
        print::Cell { background: Some(SHADE), nowrap: true, ..self.cell(self.name.clone(), true, false) }
    }
}

/// An HTML file.
fn is_web_page(mime: &str, name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    mime.eq_ignore_ascii_case("text/html")
        || mime.eq_ignore_ascii_case("application/xhtml+xml")
        || ["html", "htm", "xhtml", "mht"].contains(&ext.as_str())
}
