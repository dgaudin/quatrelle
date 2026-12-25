// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: what the system hands Quatrelle as its mail app (`mailto:` links, and `.eml`,
//! `.ics`, `.vcf` and `.csv` files opened with it, and message files dropped on a folder).

use quatrelle_model::Job;

use crate::session::pim::{FromFile, MAX_CONTACTS_FILE};

use super::*;

mod contacts;

/// Largest message file read (`.eml`).
const MAX_MESSAGE: u64 = 64 << 20;
/// Largest calendar or contacts file read (`.ics`, `.csv`, and a `.vcf` picked in a browser; one on
/// the disk is read a card at a time: [`MAX_CONTACTS_FILE`]).
const MAX_PIM: u64 = 16 << 20;

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut commands = vec![
        CommandSpec::new("mail.mailto", "Write to a mailto: link", "Another app › mailto: link", |s, v| {
            let link = p::req_str(v, "url")?;
            let m = quatrelle_model::mailto::parse(link).ok_or_else(|| CmdError::Params("not a mailto: link".into()))?;
            s.mailto_compose(&m)
        })
        .params(r#"{"url": "mailto:…" (RFC 6068: to, cc, bcc, subject and body; nothing is attached)}"#),
        CommandSpec::new("file.open", "Open a mail file", "Another app › Open with Quatrelle", open_mail_file)
            .params(r#"{"path": string (.eml and .msg show the message; .ics, .vcf and .csv answer what the file holds, and add nothing), or "name": string with "data": [byte] (contacts picked in a browser, .csv or .vcf)}"#)
            .asks(),
        CommandSpec::new("file.add", "Add a calendar or contacts file", "Another app › Open with Quatrelle (once agreed to)", add_pim_file)
            .params(
                r#"{"path": string (.ics adds its events, .vcf and .csv its people; nobody is invited, nothing is replaced), or "name": string with "data": [byte] (contacts picked in a browser, .csv or .vcf)}"#,
            )
            .asks(),
        CommandSpec::new("file.addToFolder", "Add message files to a folder", "Folder pane (files dropped on a folder)", add_to_folder)
            .params(r#"{"paths": [string] (.eml and Outlook .msg files), "folder"?: string (the folder open), "account"?: string}"#)
            .asks(),
        // Messages read apart from the folders: an email attached, a message file opened.
        CommandSpec::new("message.openAttached", "Open an attached email", "Reading pane › an attached email (double-click)", |s, v| {
            let index = index_param(v)?;
            let from = if v.get("key").is_some() { Some(loose_key(v)?) } else { None };
            s.open_attached(from.as_ref(), index)
        })
        .params(r#"{"index": number, "key"?: string (an email open apart, whose attachment it is; else the message read)}"#)
        .asks(),
        CommandSpec::new("loose.reply", "Reply", LOOSE, |s, v| s.answer_loose(&loose_key(v)?, quatrelle_mime::ReplyMode::Reply)).params(LOOSE_KEY),
        CommandSpec::new("loose.replyAll", "Reply all", LOOSE, |s, v| s.answer_loose(&loose_key(v)?, quatrelle_mime::ReplyMode::ReplyAll))
            .params(LOOSE_KEY),
        CommandSpec::new("loose.forward", "Forward", LOOSE, |s, v| s.answer_loose(&loose_key(v)?, quatrelle_mime::ReplyMode::Forward))
            .params(LOOSE_KEY),
        CommandSpec::new("loose.save", "Save as email (.eml)", LOOSE, save_loose).params(r#"{"key": string, "path": string}"#).asks(),
        CommandSpec::new("loose.saveAttachment", "Save attachment", LOOSE, save_loose_attachment)
            .params(
                r#"{"key": string, "index": number, "path": string, "open"?: bool (saved to be opened by another app: never a file that runs code)}"#,
            )
            .asks(),
        CommandSpec::new("loose.showPictures", "Show pictures", LOOSE, |s, v| {
            let n = s.show_loose_pictures(&loose_key(v)?)?;
            Ok(json!({"pictures": n}))
        })
        .params(LOOSE_KEY)
        .asks(),
        CommandSpec::new("loose.close", "Close", LOOSE, |s, v| {
            s.close_loose(&loose_key(v)?);
            Ok(json!({}))
        })
        .params(LOOSE_KEY),
    ];
    commands.extend(contacts::commands());
    commands
}

/// Where the commands on a message read apart are.
const LOOSE: &str = "An email attached, or a message file, in its window";
const LOOSE_KEY: &str = r#"{"key": string (the message open apart, as `message.openAttached` or `file.open` answered)}"#;

/// The `key` of a message read apart.
fn loose_key(v: &Value) -> Result<quatrelle_model::MessageKey, CmdError> {
    parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (a message open apart)".into()))
}

/// The `index` of an attachment.
fn index_param(v: &Value) -> Result<usize, CmdError> {
    p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))
}

/// Save a message read apart as an `.eml`, as it came.
fn save_loose(s: &mut Session, v: &Value) -> CmdResult {
    let key = loose_key(v)?;
    let path = p::req_str(v, "path")?;
    let raw = s.loose(&key).map(|l| l.raw.clone()).ok_or_else(|| CmdError::Params("that message isn't open".into()))?;
    std::fs::write(path, &raw).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    super::compose::mark_from_internet(std::path::Path::new(path));
    Ok(json!({"saved": path, "bytes": raw.len()}))
}

/// Save a file of a message read apart (to be opened: never one that runs code).
fn save_loose_attachment(s: &mut Session, v: &Value) -> CmdResult {
    let key = loose_key(v)?;
    let index = index_param(v)?;
    let path = p::req_str(v, "path")?;
    if p::bool(v, "open").unwrap_or(false) {
        super::compose::refuse_runnable(path)?;
    }
    let data = s.loose_attachment(&key, index)?;
    super::compose::write_file(std::path::Path::new(path), &data, p::bool(v, "open").unwrap_or(false))
        .map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    Ok(json!({"saved": path, "bytes": data.len()}))
}

/// Whether a file is a message file by its name: what a folder takes when it's dropped there.
pub fn is_message_file(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "eml" | "msg")
}

/// Message files put into a folder: the open one unless another is named. The files are read and
/// filed by the network layer ([`Job::FileMessages`]); the folder shows them once it's read
/// again, and [`Session::take_filed`] says how many went in.
fn add_to_folder(s: &mut Session, v: &Value) -> CmdResult {
    let paths: Vec<String> = v
        .get("paths")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).take(500).collect())
        .unwrap_or_default();
    if paths.is_empty() {
        return Err(CmdError::Params("`paths` names no files".into()));
    }
    let (account, folder) = match (p::str(v, "account"), p::str(v, "folder")) {
        (a, Some(f)) => (a.map(str::to_string).or_else(|| s.current_account().map(|x| x.config.id.clone())), f.to_string()),
        (None, None) => match &s.view {
            View::Folder { account, folder } => (Some(account.clone()), folder.clone()),
            _ => return Err(CmdError::Params("open a folder to add them to".into())),
        },
        (Some(_), None) => return Err(CmdError::Params("`folder` is required with `account`".into())),
    };
    let account = account.ok_or_else(|| CmdError::Disabled("add an account first".into()))?;
    let Some(a) = s.account(&account) else { return Err(CmdError::Params(format!("no account `{account}`"))) };
    if !a.folders.iter().any(|f| f.path == folder && f.selectable) {
        return Err(CmdError::Params(format!("no folder `{folder}` to add them to")));
    }
    let n = paths.len();
    s.push_job(Job::FileMessages { account: account.clone(), folder: folder.clone(), paths });
    Ok(json!({"account": account, "folder": folder, "files": n}))
}

/// How much of a file tells what it is ([`Kind::of`]).
const HEAD: u64 = 64;

/// An Outlook message file says so itself, whatever it was renamed to.
const OUTLOOK_FILE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// What a file opened with Quatrelle holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Calendar,
    Contacts,
    ContactsCsv,
    Message,
    /// An Outlook message file (`.msg`), read by the network layer.
    Outlook,
}

impl Kind {
    /// What `path` holds, from its first bytes (`head`): by its extension, else by its first line.
    fn of(path: &str, head: &[u8]) -> Kind {
        if head.starts_with(&OUTLOOK_FILE) {
            return Kind::Outlook;
        }
        let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "ics" | "ical" | "icalendar" | "ifb" => Kind::Calendar,
            "vcf" | "vcard" => Kind::Contacts,
            "csv" => Kind::ContactsCsv,
            "eml" => Kind::Message,
            "msg" => Kind::Outlook,
            _ => Kind::sniff(head),
        }
    }

    /// A file with no telling extension: calendars and cards say what they are on their first
    /// line (after a byte-order mark and blank space, if any); anything else is taken for a
    /// message.
    fn sniff(head: &[u8]) -> Kind {
        let opening = String::from_utf8_lossy(head.get(..HEAD as usize).unwrap_or(head));
        let opening = opening.trim_start_matches('\u{feff}').trim_start();
        let opens_with = |tag: &str| opening.get(..tag.len()).is_some_and(|h| h.eq_ignore_ascii_case(tag));
        if opens_with("BEGIN:VCALENDAR") {
            Kind::Calendar
        } else if opens_with("BEGIN:VCARD") {
            Kind::Contacts
        } else {
            Kind::Message
        }
    }

    /// The most of such a file read (an Outlook one is read by the network layer, as a message).
    fn max(self) -> u64 {
        match self {
            Kind::Contacts => MAX_CONTACTS_FILE,
            Kind::Calendar | Kind::ContactsCsv => MAX_PIM,
            Kind::Message | Kind::Outlook => MAX_MESSAGE,
        }
    }

    /// The kind as the answer says it.
    fn label(self) -> &'static str {
        match self {
            Kind::Calendar => "calendar",
            Kind::Contacts | Kind::ContactsCsv => "contacts",
            Kind::Message => "message",
            Kind::Outlook => "outlook",
        }
    }
}

/// The file named by a command's `path`: the path as given, and the file's own name.
fn named(v: &Value) -> Result<(&str, String), CmdError> {
    let path = p::req_str(v, "path")?.trim();
    if path.is_empty() {
        return Err(CmdError::Params("`path` is required".into()));
    }
    Ok((path, path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()))
}

/// Contacts picked in a browser, whose bytes come with the command instead of a native path.
struct Picked {
    name: String,
    bytes: Vec<u8>,
}

fn picked(v: &Value) -> Result<Option<Picked>, CmdError> {
    let Some(data) = v.get("data") else { return Ok(None) };
    if v.get("path").is_some() {
        return Err(CmdError::Params("give either `path` or `name` and `data`, not both".into()));
    }
    if !data.is_array() {
        return Err(CmdError::Params("`data` must be a list of bytes".into()));
    }
    let name = p::req_str(v, "name")?.trim();
    if name.is_empty() {
        return Err(CmdError::Params("`name` is required with `data`".into()));
    }
    let bytes = p::bytes(v, "data", MAX_PIM as usize)?.ok_or_else(|| CmdError::Params("`data` must be a list of bytes".into()))?;
    Ok(Some(Picked { name: name.to_string(), bytes }))
}

/// The first few titles of what a file would add, each cut short: enough to tell what it is.
fn titles<'a>(all: impl Iterator<Item = &'a str>) -> Vec<String> {
    all.take(5).map(|t| t.trim().chars().take(80).collect()).collect()
}

/// What a calendar or contacts file would add, said before anything is added.
fn held<T>(kind: &str, name: &str, path: &str, held: &FromFile<T>, titles: Vec<String>, s: &Session) -> Value {
    let account = s.account(&held.account).map(|a| a.config.email.clone()).unwrap_or_default();
    json!({
        "kind": kind, "name": name, "path": path, "count": held.items.len(), "already": held.already,
        "unreadable": held.unreadable, "more": held.more, "ignored": held.ignored, "titles": titles, "into": held.place_name, "account": account,
    })
}

/// What a contacts CSV holds, from its original bytes.
fn open_csv(s: &mut Session, name: &str, path: &str, bytes: &[u8]) -> CmdResult {
    let cards = s.file_csv(bytes)?;
    let names: Vec<String> = cards.items.iter().map(quatrelle_model::vcard::Card::display).collect();
    let titles = titles(names.iter().map(String::as_str));
    Ok(held("contacts", name, path, &cards, titles, s))
}

/// A file of contact cards from its start, read as it goes: no longer than it may be, even when it
/// grew since.
fn card_file(head: Vec<u8>, rest: impl std::io::Read) -> impl std::io::BufRead {
    use std::io::Read as _;
    std::io::BufReader::with_capacity(1 << 16, std::io::Cursor::new(head).chain(rest).take(MAX_CONTACTS_FILE))
}

/// What a file of contact cards holds.
fn open_cards(s: &mut Session, name: &str, path: &str, file: &mut impl std::io::BufRead) -> CmdResult {
    let cards = s.file_cards(file)?;
    // A stranger's names, in the question that asks to add them: on one line, none turned around.
    let names: Vec<String> = cards.items.iter().take(5).map(|card| quatrelle_model::pim::plain_name(&card.display())).collect();
    let titles = titles(names.iter().map(String::as_str));
    Ok(held(Kind::Contacts.label(), name, path, &cards, titles, s))
}

/// Add a file's contact cards once the user agreed to what `file.open` said it holds.
fn add_cards(s: &mut Session, name: &str, file: &mut impl std::io::BufRead) -> CmdResult {
    let cards = s.file_cards(file)?;
    let (skipped, already, more) = (cards.unreadable, cards.already, cards.more);
    let added = s.add_file_cards(cards);
    let kind = Kind::Contacts.label();
    Ok(json!({"kind": kind, "name": name, "added": added, "skipped": skipped, "already": already, "more": more, "ignored": []}))
}

/// Add a contacts CSV once the user agreed to what `file.open` said it holds.
fn add_csv(s: &mut Session, name: &str, bytes: &[u8]) -> CmdResult {
    let mut cards = s.file_csv(bytes)?;
    let (skipped, already, more) = (cards.unreadable, cards.already, cards.more);
    let ignored = std::mem::take(&mut cards.ignored);
    let added = s.add_file_cards(cards);
    Ok(json!({"kind": "contacts", "name": name, "added": added, "skipped": skipped, "already": already, "more": more, "ignored": ignored}))
}

/// Open `path`: a message is answered with what to show (as `attachment.preview` answers). A
/// calendar or a contacts file is only read: the answer says what it holds and where it would
/// go, and `file.add` adds it once the user has said so.
fn open_mail_file(s: &mut Session, v: &Value) -> CmdResult {
    use std::io::Read;
    if let Some(picked) = picked(v)? {
        return match Kind::of(&picked.name, &picked.bytes) {
            Kind::ContactsCsv => open_csv(s, &picked.name, "", &picked.bytes),
            Kind::Contacts => open_cards(s, &picked.name, "", &mut picked.bytes.as_slice()),
            _ => Err(CmdError::Params(format!("{} is not a contacts file", picked.name))),
        };
    }
    let (path, name) = named(v)?;
    // Opened once: its first bytes say what it is, and the rest is read up to that kind's cap.
    let size = plain_file_size(path)?;
    let mut file = open_file(path)?;
    let mut head = Vec::new();
    (&mut file).take(HEAD).read_to_end(&mut head).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    let kind = Kind::of(path, &head);
    let too_big = || CmdError::Params(format!("{path} is too big"));
    // An Outlook message file is made a standard message by the network layer, and shown when
    // it comes ([`Session::message_file_read`]).
    if kind == Kind::Outlook {
        s.push_job(Job::ReadMessageFile { path: path.to_string() });
        return Ok(json!({"kind": "reading", "name": name}));
    }
    if size > kind.max() {
        return Err(too_big());
    }
    if kind == Kind::Contacts {
        return open_cards(s, &name, path, &mut card_file(head, file));
    }
    let bytes = read_more(path, file, head, kind.max(), too_big)?;
    match kind {
        Kind::Calendar => {
            let events = s.file_events(&String::from_utf8_lossy(&bytes))?;
            let titles = titles(events.items.iter().map(|e| e.summary.as_str()));
            Ok(held(kind.label(), &name, path, &events, titles, s))
        }
        Kind::ContactsCsv => open_csv(s, &name, path, &bytes),
        // (An Outlook one went to the network layer above.)
        _ => message_preview(s, &name, &bytes),
    }
}

/// Add a calendar file's events or a contacts file's people to the account on screen: what
/// `file.open` said the file holds, read again. Nobody is invited and nothing there is replaced.
fn add_pim_file(s: &mut Session, v: &Value) -> CmdResult {
    use std::io::Read;
    if let Some(picked) = picked(v)? {
        return match Kind::of(&picked.name, &picked.bytes) {
            Kind::ContactsCsv => add_csv(s, &picked.name, &picked.bytes),
            Kind::Contacts => add_cards(s, &picked.name, &mut picked.bytes.as_slice()),
            _ => Err(CmdError::Params(format!("{} is not a contacts file", picked.name))),
        };
    }
    let (path, name) = named(v)?;
    let size = plain_file_size(path)?;
    let mut file = open_file(path)?;
    let mut head = Vec::new();
    (&mut file).take(HEAD).read_to_end(&mut head).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    let kind = Kind::of(path, &head);
    let too_big = || CmdError::Params(format!("{path} is too big"));
    if size > kind.max() {
        return Err(too_big());
    }
    if kind == Kind::Contacts {
        return add_cards(s, &name, &mut card_file(head, file));
    }
    let bytes = read_more(path, file, head, kind.max(), too_big)?;
    match kind {
        kind @ Kind::Calendar => {
            let events = s.file_events(&String::from_utf8_lossy(&bytes))?;
            let (skipped, already, more) = (events.unreadable, events.already, events.more);
            let (added, first) = s.add_file_events(events);
            // The calendar goes to the first one's day, to show it.
            if let Some(start) = first {
                s.cal_day = Some(start.saturating_add(i64::from(s.clock.offset)).div_euclid(86_400));
            }
            Ok(json!({"kind": kind.label(), "name": name, "added": added, "skipped": skipped, "already": already, "more": more, "start": first}))
        }
        Kind::ContactsCsv => add_csv(s, &name, &bytes),
        _ => Err(CmdError::Params(format!("{name} is neither a calendar nor a contacts file"))),
    }
}

/// What to show of a message file.
pub(crate) fn message_preview(s: &mut Session, name: &str, bytes: &[u8]) -> CmdResult {
    let m = quatrelle_mime::parse(bytes).ok_or_else(|| CmdError::Failed(format!("{name} can't be read as a message")))?;
    let attachments: Vec<&str> = m.attachments.iter().map(|a| a.name.as_str()).collect();
    let warning = s.sender_warning(&m.from);
    // Read apart, in a window of its own, as Outlook opens a message file.
    let key = s.open_message_file(bytes, m.clone());
    Ok(json!({
        "kind": "message", "name": name, "subject": m.subject, "from": m.from.to_string(),
        "to": quatrelle_model::addr::format_list(&m.to), "cc": quatrelle_model::addr::format_list(&m.cc),
        "date": m.date, "text": m.text, "attachments": attachments, "warning": warning, "key": key.to_id(),
    }))
}
