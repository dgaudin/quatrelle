// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files in Teams, as the engine keeps them: the files and pictures a message sent takes, checked
//! here and shown at once by name (the worker reads them when their turn comes, sends them up and
//! says how far they went); and a file someone shared in the open chat, asked of the worker once
//! (`teams.openFile`) and handed to the window once saved ([`Session::take_teams_saved`]), to be
//! opened with the system's app, or shown in its folder when it could run code; removed since
//! (`teams.fileGone`), it is asked again.
//!
//! What is hostile here: the parts' paths (from the window or a script): at most [`PARTS_MAX`],
//! each absolute, at most [`PATH_MAX`] bytes, without a control character. The worker's word on
//! a file asked: taken only for a file of the open chat asked and not answered yet; a path saved
//! only inside the user's own folder of files handed to other apps (`scratch_dir("open")`), not
//! deeper, under a name that is its own `sanitize_filename`; Teams' code only in the client's
//! shape. A name that could run code, or of a type Quatrelle doesn't know, is never opened
//! ([`teams_could_run`]). A file the window finds gone is asked again only when an Open handed it,
//! once: nothing downloads by itself. What is kept is bounded: the files' states
//! ([`TEAMS_FILES_KEPT`], the oldest answered let go first), the files waiting for the window, the
//! paths handed again, the parts of the messages not answered for yet ([`OUTBOX_MAX`]), the paths of
//! those not sent yet ([`OUTBOX_MAX`]). A message's files are known by the paths given here when it was
//! sent, under its local id: the worker's word and the copy never say one.
//!
//! A file on another organisation's OneDrive isn't asked for: Graph refuses it, though the browser
//! opens it ([`assumed::FOREIGN_FILES`]).
//!
//! The image of a file is asked for without a click, for what the window shows (`teams.picture`): under the
//! same rules as the file ([`TeamsState::sharing`]), and only when it is named as an image on the user's own
//! organisation's drives ([`shown_image`]).

use std::path::Path;

use quatrelle_mime::{mime_from_name, runs_code, sanitize_filename, teams_write_parts};
use quatrelle_model::addr::trust::url_host;
use quatrelle_model::pim::teams::outside::assumed;
use quatrelle_model::pim::teams::{
    Attachment, ChatText, FileOutcome, FileWhy, Mention, OUTBOX_MAX, OutPart, PARTS_MAX, PATH_MAX, Part, foreign_drive, shown_image,
};

use super::*;

/// The refusal of `teams.send` with more parts than a message takes ([`PARTS_MAX`]).
pub const TEAMS_TOO_MANY_FILES: &str = "at most 10 files and pictures go with a message";
/// The most files of the open chat whose state is kept, and the most saved files waiting for the
/// window.
pub const TEAMS_FILES_KEPT: usize = 64;
/// The longest code of Teams' answer kept, in characters.
const CODE_MAX: usize = 64;
/// The longest extension a saved name keeps (the worker's).
const EXTENSION_MAX: usize = 16;
/// A file's place in a message is written with its GUID: one of the same length stands for it.
const GUID_PLACE: &str = "00000000-0000-0000-0000-000000000000";
/// Extensions of files that run code when opened, beyond those of mail's attachments
/// ([`runs_code`]): web pages and SVGs (their scripts), Office documents with macros, the Office
/// formats before 2007 and rich text, which carry them as well (documents, templates, sheets,
/// decks and shows), and OpenDocument files, whose macros run too.
const ALSO_RUNS: [&str; 28] = [
    "html", "htm", "xhtml", "shtml", "mht", "mhtml", "svg", "svgz", "docm", "dotm", "xlsm", "xltm", "xlsb", "pptm", "potm", "ppsm", "sldm", "doc",
    "dot", "xls", "xlt", "ppt", "pot", "pps", "rtf", "odt", "ods", "odp",
];

/// Where a file of the open chat asked for stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamsFileState {
    /// Asked of the worker, not answered yet.
    Asked,
    /// Saved at `path`, inside the user's own folder of files handed to other apps.
    Saved { path: String },
    /// Not saved; `code` is Teams' answer when it gave one (`HTTP 403 accessDenied`).
    Failed { why: FileWhy, code: Option<String> },
}

/// A saved file for the window: opened with the system's app when `open`, else shown in its
/// folder (its name could run code: [`teams_could_run`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamsSaved {
    pub path: String,
    pub name: String,
    pub open: bool,
}

/// The files and pictures of a message sent from here that isn't in Teams yet, by the paths they were
/// given by.
struct Attached {
    chat: String,
    local: String,
    parts: Vec<Part>,
    /// The outbox has said it: once it no longer does, the message went, or was let go.
    said: bool,
}

/// The files of Teams the engine keeps: the open chat's asked for, the saved ones waiting for the
/// window, the parts of the messages sent not answered for yet, and the paths of those not gone yet.
#[derive(Default)]
pub(super) struct Files {
    /// (message, attachment, state), oldest first, at most [`TEAMS_FILES_KEPT`]: they go with
    /// their chat when another opens.
    states: VecDeque<(String, String, TeamsFileState)>,
    /// Oldest first, each once, at most [`TEAMS_FILES_KEPT`].
    saved: VecDeque<TeamsSaved>,
    /// The paths of saved files an Open handed again, oldest first, each once, at most
    /// [`TEAMS_FILES_KEPT`]: one the window finds gone is asked again.
    again: VecDeque<String>,
    /// By local id, oldest first, at most [`OUTBOX_MAX`]: the outbox's refusal of a message
    /// carries nothing of its parts, which are put back from here.
    parts: VecDeque<(String, Vec<OutPart>)>,
    /// Oldest first, at most [`OUTBOX_MAX`].
    attached: VecDeque<Attached>,
}

impl Files {
    /// Another chat opened: the files asked go with the one left (their answers aren't taken).
    pub(super) fn chat_left(&mut self) {
        self.states.clear();
        self.again.clear();
    }

    fn at(&self, message: &str, attachment: &str) -> Option<usize> {
        self.states.iter().position(|(m, a, _)| m == message && a == attachment)
    }

    /// `message`'s file `attachment` asked, the newest kept; past [`TEAMS_FILES_KEPT`] the oldest
    /// not being downloaded goes, and none going, it isn't asked.
    fn ask(&mut self, message: &str, attachment: &str) -> Result<(), CmdError> {
        if let Some(i) = self.at(message, attachment) {
            self.states.remove(i);
        } else if self.states.len() >= TEAMS_FILES_KEPT {
            let oldest = self.states.iter().position(|(.., s)| *s != TeamsFileState::Asked);
            let oldest = oldest.ok_or_else(|| CmdError::Disabled(TEAMS_TOO_MANY_DOWNLOADS.into()))?;
            self.states.remove(oldest);
        }
        self.states.push_back((message.to_string(), attachment.to_string(), TeamsFileState::Asked));
        Ok(())
    }

    /// A saved file for the window, once while it waits; past [`TEAMS_FILES_KEPT`] the oldest goes.
    fn hand(&mut self, saved: TeamsSaved) {
        if self.saved.iter().any(|s| s.path == saved.path) {
            return;
        }
        self.saved.push_back(saved);
        while self.saved.len() > TEAMS_FILES_KEPT {
            self.saved.pop_front();
        }
    }

    /// The saved file at `path` handed again by an Open: noted once; past [`TEAMS_FILES_KEPT`]
    /// the oldest goes.
    fn handed_again(&mut self, path: &str) {
        if !self.again.iter().any(|p| p == path) {
            self.again.push_back(path.to_string());
        }
        while self.again.len() > TEAMS_FILES_KEPT {
            self.again.pop_front();
        }
    }

    /// The parts of the message `local` sent, until the outbox answers for it.
    pub(super) fn sent_with(&mut self, local: &str, parts: Vec<OutPart>) {
        if parts.is_empty() {
            return;
        }
        if self.parts.len() >= OUTBOX_MAX {
            self.parts.pop_front();
        }
        self.parts.push_back((local.to_string(), parts));
    }

    /// The files and pictures the message `local` of `chat` takes, by their paths, until it goes.
    pub(super) fn attached(&mut self, chat: &str, local: &str, parts: &[Part]) {
        if parts.is_empty() {
            return;
        }
        if self.attached.len() >= OUTBOX_MAX {
            self.attached.pop_front();
        }
        self.attached.push_back(Attached { chat: chat.to_string(), local: local.to_string(), parts: parts.to_vec(), said: false });
    }

    /// What the message `local` of `chat` was given here; nothing for one this run didn't send.
    pub(super) fn paths_of(&self, chat: &str, local: &str) -> &[Part] {
        self.attached.iter().find(|a| a.chat == chat && a.local == local).map_or(&[], |a| &a.parts)
    }

    /// The message `local` of `chat` was let go.
    pub(super) fn let_go(&mut self, chat: &str, local: &str) {
        self.attached.retain(|a| a.chat != chat || a.local != local);
    }

    /// The parts of the message `local`, now answered for: let go.
    pub(super) fn answered(&mut self, local: &str) -> Option<Vec<OutPart>> {
        let i = self.parts.iter().position(|(l, _)| l == local)?;
        self.parts.remove(i).map(|(_, parts)| parts)
    }
}

/// How a file someone shared in Teams is opened: by its program when Quatrelle knows its type
/// and it can't run code; else its folder is shown, with the reason said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamsOpen {
    /// Opened with the system's app.
    Opened,
    /// Its type runs code: shown in its folder.
    CouldRun,
    /// Quatrelle doesn't know its type: shown in its folder.
    Unknown,
}

/// How the file saved under `name` is opened (see [`TeamsOpen`]): what [`runs_code`] says of
/// mail's attachments, a web page, an SVG, a document with macros or one of the formats that
/// carry them ([`ALSO_RUNS`]) could run code; a name whose extension isn't of a type Quatrelle
/// knows (mime's table), or without one, is of an unknown kind. Either way its folder is shown
/// rather than the file opened: the system's opener would go by what the file holds (on Linux, a
/// web page saved as `report.pdfx` opens in the browser).
pub fn teams_open(name: &str) -> TeamsOpen {
    if runs_code(name) {
        return TeamsOpen::CouldRun;
    }
    let clean = sanitize_filename(name);
    let Some((stem, ext)) = clean.rsplit_once('.') else { return TeamsOpen::Unknown };
    let extension = !stem.trim().is_empty() && (1..=EXTENSION_MAX).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric());
    if !extension {
        return TeamsOpen::Unknown;
    }
    if ALSO_RUNS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        return TeamsOpen::CouldRun;
    }
    if mime_from_name(&clean) == "application/octet-stream" {
        return TeamsOpen::Unknown;
    }
    TeamsOpen::Opened
}

/// Whether opening a file saved under `name` could run code or is of a kind Quatrelle doesn't
/// know, so that it's shown in its folder instead ([`TeamsOpen`]).
pub fn teams_could_run(name: &str) -> bool {
    teams_open(name) != TeamsOpen::Opened
}

/// Whether the parts a message takes can be: at most [`PARTS_MAX`], each by a path that is
/// absolute, at most [`PATH_MAX`] bytes, without a control character, ending in a file's name (not
/// a root or a `..`: it would be shown without a name).
pub(in super::super) fn parts_ok(parts: &[Part]) -> Result<(), CmdError> {
    if parts.len() > PARTS_MAX {
        return Err(CmdError::Params(TEAMS_TOO_MANY_FILES.into()));
    }
    let usable = |path: &str| {
        !path.is_empty()
            && path.len() <= PATH_MAX
            && !path.chars().any(char::is_control)
            && Path::new(path).is_absolute()
            && Path::new(path).file_name().is_some()
    };
    if parts.iter().all(|(Part::File { path } | Part::Picture { path })| usable(path)) {
        Ok(())
    } else {
        Err(CmdError::Params(format!(
            "a file or picture is given by its full path, at most {PATH_MAX} bytes, without a control character, ending in its name"
        )))
    }
}

/// Whether a message's text and the places of its `parts` fit what Teams takes once written
/// ([`teams::SEND_MAX`]), each file's place as long as its GUID makes it.
pub(super) fn fits(body: &ChatText, mentions: &[Mention], parts: &[Part]) -> bool {
    let pictures = parts.iter().filter(|p| matches!(p, Part::Picture { .. })).count();
    let files = vec![GUID_PLACE; parts.len().saturating_sub(pictures)];
    teams_write_parts(body, mentions, pictures, &files).is_ok()
}

/// A part as the conversation shows it before the worker has it: by the last component of its
/// path, on one line; nothing gone up.
pub(in super::super) fn shown_part(part: &Part) -> OutPart {
    let (Part::File { path } | Part::Picture { path }) = part;
    let name = Path::new(path).file_name().map(|n| one_line(&n.to_string_lossy())).unwrap_or_default();
    OutPart { name, size: 0, picture: matches!(part, Part::Picture { .. }), sent: 0 }
}

/// Whether `code` is Teams' answer as the client says it: `HTTP`, a status of three digits, and
/// the error's code (letters, digits, `_`, `.` and `-`) when there was one; at most
/// [`CODE_MAX`] characters.
pub(in super::super) fn code_ok(code: &str) -> bool {
    let Some(rest) = code.strip_prefix("HTTP ") else { return false };
    let (status, word) = rest.split_once(' ').map_or((rest, None), |(s, w)| (s, Some(w)));
    code.len() <= CODE_MAX
        && status.len() == 3
        && status.bytes().all(|b| b.is_ascii_digit())
        && word.is_none_or(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')))
}

/// The worker's word on where a file was saved, taken when it's a file of the user's own folder of
/// files handed to other apps (not deeper, not elsewhere) under a name that is its own
/// `sanitize_filename`: its path, made again from that folder and the name.
pub(in super::super) fn in_open_folder(path: &str) -> Option<String> {
    let dir = crate::store::scratch_dir("open")?;
    let given = Path::new(path);
    let name = given.file_name()?.to_str()?;
    if given.parent() != Some(dir.as_path()) || sanitize_filename(name) != name {
        return None;
    }
    dir.join(name).into_os_string().into_string().ok()
}

/// A saved file at `path` for the window, by its name.
fn handed(path: &str) -> TeamsSaved {
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    TeamsSaved { open: !teams_could_run(&name), path: path.to_string(), name }
}

impl TeamsState {
    /// The outbox said `chat`'s messages, those whose local ids are `held` still going out or not sent: the
    /// paths of those it no longer says, and that aren't shown here, are let go.
    pub(super) fn files_still_out(&mut self, chat: &str, held: &HashSet<String>) {
        let shown: HashSet<&str> = self.outgoing.iter().chain(&self.refused).map(|o| o.local.as_str()).collect();
        self.files.attached.retain_mut(|a| {
            a.said |= held.contains(&a.local);
            a.chat != chat || !a.said || held.contains(&a.local) || shown.contains(a.local.as_str())
        });
    }

    /// How many paths are kept of the message `local` of `chat`.
    #[cfg(test)]
    pub(crate) fn paths_kept(&self, chat: &str, local: &str) -> usize {
        self.files.paths_of(chat, local).len()
    }

    /// The open chat's file `attachment` of its message `message`: where it stands, once asked.
    pub fn file_state(&self, message: &str, attachment: &str) -> Option<&TeamsFileState> {
        self.files.at(message, attachment).and_then(|i| self.files.states.get(i)).map(|(.., s)| s)
    }

    /// The message `message` of the chat `chat`, when what it shares may be fetched: the chat is open, Teams
    /// lets it be read here (a chat left is read only: its files still open), it isn't a stranger's, and the
    /// message is in the window, not deleted.
    fn sharing(&self, chat: &str, message: &str) -> Result<&ChatMessage, CmdError> {
        if self.open.as_deref() != Some(chat) {
            return Err(CmdError::Disabled("that conversation isn't open".into()));
        }
        if self.row(chat).is_none_or(|r| r.unreadable) {
            return Err(CmdError::Disabled("Teams doesn't let this conversation be read here".into()));
        }
        self.past_the_barrier(chat)?;
        let m = self.window.iter().find(|m| m.id == message && m.deleted.is_none());
        m.ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))
    }
}

impl Session {
    /// The host of the user's own OneDrive, as the worker or the settings last said it.
    pub(super) fn teams_drive(&self) -> Option<String> {
        self.teams.drive_host.clone().or_else(|| self.prefs.teams.drive_host.clone())
    }

    /// Whether files go to people outside the organisation (File › Options › Teams): the worker, which
    /// shares them, is told at once.
    pub(crate) fn teams_files_outside(&mut self, on: bool) {
        let changed = std::mem::replace(&mut self.prefs.teams.files_outside, on) != on;
        if changed && self.prefs.teams.on && self.prefs.teams.signed_in {
            self.push_job(Job::Teams { job: teams::Job::Start { settings: self.prefs.teams.clone() } });
        }
    }

    /// Whether the image of `a`, a file shared, is shown with its message, without a click ([`shown_image`]).
    pub fn teams_shows_image(&self, a: &Attachment) -> bool {
        let drive = self.teams.drive_host.as_deref().or(self.prefs.teams.drive_host.as_deref());
        shown_image(a, drive).is_some()
    }

    /// The image of the open chat's file `attachment` of its message `message`, to ask for: refused where the
    /// file couldn't be opened ([`TeamsState::sharing`]), and for one that isn't shown.
    pub(crate) fn teams_file_image(&self, chat: &str, message: &str, attachment: &str) -> Result<Picture, CmdError> {
        let m = self.teams.sharing(chat, message)?;
        let file = m.attachments.iter().find(|a| matches!(a, Attachment::File { id, .. } if id == attachment));
        if !file.is_some_and(|a| self.teams_shows_image(a)) {
            return Err(CmdError::Disabled("that isn't a file of the message".into()));
        }
        Ok(Picture::File { chat: chat.to_string(), message: message.to_string(), attachment: attachment.to_string() })
    }

    /// The open chat's file `attachment` of its message `message` opened: asked of the worker
    /// ([`teams::Job::File`]) unless it's being downloaded already, or handed to the window again
    /// when it was saved (never downloaded twice). Only a file with an address, of a message that shares
    /// here ([`TeamsState::sharing`]); not one of another organisation's OneDrive. Whether it was asked.
    pub fn teams_open_file(&mut self, chat: &str, message: &str, attachment: &str) -> Result<bool, CmdError> {
        let t = &self.teams;
        let m = t.sharing(chat, message)?;
        let file = m.attachments.iter().find_map(|a| match a {
            Attachment::File { id, url, .. } if id == attachment && !url.is_empty() => Some(url),
            _ => None,
        });
        let url = file.ok_or_else(|| CmdError::Disabled("that isn't a file of the message".into()))?;
        if !assumed::FOREIGN_FILES && url_host(url).is_some_and(|host| foreign_drive(&host, self.teams_drive().as_deref())) {
            return Err(CmdError::Disabled("this file is on another organization's OneDrive: open it in the browser".into()));
        }
        let created = m.created;
        match t.file_state(message, attachment) {
            Some(TeamsFileState::Asked) => return Ok(false),
            Some(TeamsFileState::Saved { path }) => {
                let saved = handed(path);
                self.teams.files.handed_again(&saved.path);
                self.teams.files.hand(saved);
                return Ok(false);
            }
            Some(TeamsFileState::Failed { .. }) | None => {}
        }
        self.teams.files.ask(message, attachment)?;
        let (chat, message, attachment) = (chat.to_string(), message.to_string(), attachment.to_string());
        self.push_job(Job::Teams { job: teams::Job::File { chat, message, created, attachment } });
        Ok(true)
    }

    /// The saved file at `path` the window was handed isn't there any more (removed since it was
    /// saved): its state forgotten, so that the next Open asks it again; when an Open had handed
    /// it again, it is asked again at once (once: gone again after that download, it is only
    /// forgotten, and nothing downloads by itself). Whether it was asked.
    pub fn teams_file_gone(&mut self, path: &str) -> Result<bool, CmdError> {
        let files = &mut self.teams.files;
        let Some(i) = files.states.iter().position(|(.., s)| matches!(s, TeamsFileState::Saved { path: p } if p == path)) else {
            return Ok(false);
        };
        let Some((message, attachment, _)) = files.states.remove(i) else { return Ok(false) };
        let again = files.again.iter().position(|p| p == path).and_then(|k| files.again.remove(k)).is_some();
        match self.teams.open.clone() {
            Some(chat) if again => self.teams_open_file(&chat, &message, &attachment),
            _ => Ok(false),
        }
    }

    /// The next saved file for the window to open (or show in its folder), once each, oldest
    /// first.
    pub fn take_teams_saved(&mut self) -> Option<TeamsSaved> {
        self.teams.files.saved.pop_front()
    }

    /// [`teams::Event::File`]: how a file asked ended, taken only for one of the open chat asked
    /// and not answered yet. Not saved: kept to say so (Teams' code only in the client's shape).
    /// Saved: taken only inside the folder of files handed to other apps, under a name of its own
    /// (else refused), and handed to the window. The worker marked it as come from the internet as
    /// it made it (on Windows), whether or not it's taken here.
    pub(super) fn teams_file(&mut self, chat: &str, message: &str, attachment: &str, outcome: FileOutcome) {
        if self.teams.open.as_deref() != Some(chat) || self.teams.file_state(message, attachment) != Some(&TeamsFileState::Asked) {
            return;
        }
        let state = match outcome {
            FileOutcome::Failed { why, code } => TeamsFileState::Failed { why, code: code.filter(|c| code_ok(c)) },
            FileOutcome::Saved { path } => match in_open_folder(&path) {
                Some(path) => {
                    self.teams.files.hand(handed(&path));
                    TeamsFileState::Saved { path }
                }
                None => {
                    log::warn!("teams: a file said saved outside the folder of files opened was passed over");
                    TeamsFileState::Failed { why: FileWhy::Refused, code: None }
                }
            },
        };
        if let Some(i) = self.teams.files.at(message, attachment)
            && let Some((.., s)) = self.teams.files.states.get_mut(i)
        {
            *s = state;
        }
    }
}
