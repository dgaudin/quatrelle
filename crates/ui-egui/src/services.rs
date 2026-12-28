// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the window needs from where it runs: the network side (`Backend`) and the platform's services.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use quatrelle_engine::model::{Event, Job};

use crate::VideoFrame;
use crate::theme;

pub(crate) mod audio;
mod notices;
mod printing;

pub use audio::{Audio, Playing, Recording, SPEEDS, Trouble};
pub use notices::{ChatButtons, ChatNoteAction, ChatSpot, MailNote, NoticesHidden};
pub use printing::{Abilities, COPIES_NOT_SAID, NO_DEFAULT_PRINTER, PrintJob, PrintOutcome, Printer, Printers, SENDING_BROKE, Sides};

/// The network side: the desktop app plugs in `quatrelle-net`'s worker pool.
pub trait Backend {
    fn submit(&mut self, job: Job);
    fn poll(&mut self) -> Vec<Event>;
}

/// No network (the sample mailbox, tests).
pub struct NullBackend;

impl Backend for NullBackend {
    fn submit(&mut self, _job: Job) {}
    fn poll(&mut self) -> Vec<Event> {
        Vec::new()
    }
}

/// What was done on a reminder's desktop notification ([`Services::notify_reminder`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderAction {
    /// Its "Snooze" button: five minutes more.
    Snooze,
    /// Its "Dismiss" button.
    Dismiss,
    /// The notification itself was clicked: bring the window forward, the reminder with it.
    Open,
}

/// What was done on a Talk call's desktop notification ([`Services::ring`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingAction {
    /// Its "Join" button: the call opens in the browser.
    Join,
    /// Its "Ignore" button: it stops ringing on this computer.
    Ignore,
    /// The notification itself was clicked: the window comes forward at the conversation.
    Open,
}

/// Quatrelle's icon in the notification area, as [`Services::show_tray`] is told to show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayIcon {
    /// Shown at all: always while closing the window leaves Quatrelle running, or while new mail
    /// is unread.
    pub shown: bool,
    /// New messages unread: the icon carries the red dot (the envelope).
    pub new: usize,
    /// What hovering it says under Quatrelle's name (empty: nothing more).
    pub tip: String,
    /// Its menu: bring the window back, and quit.
    pub open: String,
    pub quit: String,
}

/// A profile of a meeting browser ([`Services::browser_profiles`]): each keeps its own sign-ins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserProfile {
    /// Its folder in the browser's data (`Default`, `Profile 1`…): what the browser is told.
    pub dir: String,
    /// The name the browser shows for it.
    pub name: String,
    /// The Google account signed in to it (empty: none).
    pub account: String,
}

/// What was done with the icon in the notification area ([`Services::take_tray_action`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// Clicked, or its menu's Open: the window comes back (on the Inbox, for new mail).
    Open,
    /// Its menu's Exit: Quatrelle closes, asking first as File › Exit does.
    Quit,
}

/// Where a build that updates itself is with the next version (`apps/quatrelle/src/self_update.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    None,
    /// Being downloaded: the version (`0.25.0`), the bytes so far and the size (0 if unknown).
    Downloading { version: String, done: u64, total: u64 },
    /// Downloaded and checked: installed as Quatrelle closes. `admin`: Windows asks for an
    /// administrator (the MSI installs for everyone).
    Ready { version: String, admin: bool },
}

impl UpdateState {
    /// The version waiting to be installed.
    pub fn ready(&self) -> Option<&str> {
        match self {
            UpdateState::Ready { version, .. } => Some(version),
            _ => None,
        }
    }
}

/// How the install started as Quatrelle last closed ended, said once at the next start (adapted
/// from upstream 8fd65475c).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// This start is the version the update was for.
    Installed { version: String },
    /// It didn't go in: the version, and why in a few words (no path in it).
    NotInstalled { version: String, why: String },
}

/// A system file dialog the window asks for ([`Services::ask_file`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAsk {
    /// The file a mail merge's list is from (CSV).
    MergeList,
    /// Files to attach.
    Attach,
    /// Pictures to insert.
    Pictures,
    /// Where to save a file, under the name suggested.
    Save(String),
    /// Where to save a message, under the name suggested (`.eml`), or as an Outlook message file
    /// (`.msg`): the type chosen says which.
    SaveMessage(String),
    /// A folder to save into (attachments, messages; where the data files move).
    Folder,
    /// A certificate file (`.p12`, `.pfx`) to import.
    Certificate,
    /// An OpenPGP key file (`.asc`, `.gpg`, `.key`, `.pgp`) to import.
    PgpKey,
    /// A rules file to import.
    Rules,
    /// A contacts file to import: CSV, or cards.
    Contacts,
    /// An Outlook (or Quatrelle) data file to open.
    DataFile,
    /// An Outlook data file already there to add an account's mail to: the system's Open
    /// window, which doesn't ask whether to replace it as Save as does (the export adds to a
    /// file already there, and replaces nothing in it).
    AddToDataFile,
}

/// Where slow work runs without holding up the window ([`Services::background`]): each lane
/// does its work in order, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Decoding a message's pictures and PDF pages.
    Pictures,
    /// Laying out what's printed, and drawing its pages for the preview.
    Printing,
    /// Getting a message ready to read.
    Reading,
    /// Reading the sources of list rows that came without a preview or a kind.
    Previews,
    /// Writing a local account's marks to its cache, in order; building the copy of a message
    /// saved on its own; digesting the message an AI agent asks to send.
    Writing,
    /// Taking the folders' kept search indexes back, ahead of the search that joins them.
    Searching,
    /// Reading the mail that comes into the cache for the fraud watch.
    Watching,
    /// Looking through the folders' lists kept on the disk for one message (a task's), or for the
    /// open conversation's messages in other folders.
    Finding,
    /// Looking for what became of a message sent: seconds, the first time in a big mailbox, that
    /// nothing else waits for.
    Tracking,
    /// Reading the files attached for search, while nobody is at the window.
    Inside,
    /// Making a mail merge's messages, and reading the file its list is from.
    Merging,
}

/// Work handed to a lane.
pub struct Work {
    pub run: Box<dyn FnOnce() + Send + 'static>,
    /// Set when what it makes is no longer wanted (the work looks at it between its steps).
    /// Work that goes on 30 seconds after (a decoder caught in a loop) is left to finish alone,
    /// and the lane carries on in a new thread.
    pub cancelled: Arc<AtomicBool>,
    /// Goes before the lane's work waiting (a picture opened big, a PDF's pages on screen).
    pub first: bool,
}

/// Platform services the UI needs.
pub trait Services {
    /// Unix seconds and the local UTC offset in seconds.
    fn clock(&self) -> (i64, i32);
    /// Whether the window has no title bar of the system's and Quatrelle's top bar is its title
    /// bar, with the window's buttons, its drag and its resize edges. The default: no.
    fn own_title_bar(&self) -> bool {
        false
    }
    /// Once a frame while [`Services::own_title_bar`]: keep the window borderless.
    fn keep_frame(&mut self) {}
    /// Quatrelle's own title bar is about to maximize or restore the window, in this frame.
    fn before_zoom(&mut self) {}
    /// Where the system's cursor is on the screen, in physical pixels, while a pen or a finger
    /// drags the window by Quatrelle's own title bar (Windows): the window follows it where it
    /// follows the pen. `None`: not known.
    fn pointer_on_screen(&mut self) -> Option<[i32; 2]> {
        None
    }
    /// The local time zone's IANA name (`Europe/Berlin`), when the system says.
    fn zone(&self) -> Option<String> {
        None
    }
    /// Open the system's file dialog `ask` without waiting for it: the window keeps drawing (and
    /// answering the desktop) while it's open, and its answer comes later, through
    /// [`Services::take_file_answer`]. False when nothing opened: there are no such dialogs here,
    /// or one is open already. The default has none.
    fn ask_file(&mut self, _ask: FileAsk) -> bool {
        false
    }
    /// The open dialog's answer once it's given (asked every frame while one is open): the files
    /// or the folder picked, or where to save; an empty list when it was cancelled. `None` while
    /// it's still open, or when none is.
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        None
    }
    /// The files copied in the system's file manager, as the clipboard holds them now (none when it
    /// holds something else): asked when Ctrl+V is pressed in a box that takes files. The default has
    /// none.
    fn clipboard_files(&mut self) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Whether Ctrl+V was pressed since this was last asked, where the window is told nothing of it
    /// when the clipboard has neither text nor picture (Windows, where files copied are there
    /// alone). Asked every frame. The default: never.
    fn pasted_unseen(&mut self) -> bool {
        false
    }
    /// Open a file with the system's default app.
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String>;
    /// Fonts of the system's a PDF can carry (regular, and bold when there's one), when the
    /// window's own can't be. The default has none.
    fn print_fonts(&mut self) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        None
    }
    /// The printers there are, asked for as the print page opens and each frame until they're
    /// known; `again`, asked for anew (one just switched on). The default has no way to any.
    fn printers(&mut self, _again: bool) -> Printers {
        Printers::NoWay
    }
    /// What the printer `id` can do, asked for once it's chosen; `None` until it's known.
    fn printer_abilities(&mut self, _id: &str) -> Option<Abilities> {
        None
    }
    /// Send `job` to its printer, nothing asked and nothing saved where the user sees it: how it
    /// went comes later, through [`Services::take_printed`]. False when there's no way to a
    /// printer from here, or one is being sent already.
    fn print_on(&mut self, _job: PrintJob) -> bool {
        false
    }
    /// Give up the document being sent, as far as it can be.
    fn stop_printing(&mut self) {}
    /// Whether the system has a print window of its own to offer ([`Services::print`]).
    fn has_print_window(&mut self) -> bool {
        false
    }
    /// Print `pdf`, a PDF document called `title`, through the system's print window (printer,
    /// pages, copies) without waiting: nothing is saved first, and how it went comes later,
    /// through [`Services::take_printed`]. False when there's no print window to ask here. The
    /// default has none.
    fn print(&mut self, _title: &str, _pdf: Vec<u8>) -> bool {
        false
    }
    /// The paper PDFs are laid out on: the system's default, else its region's (Letter in the
    /// US, A4 in Germany); `None` while it isn't known, asked for again at the next PDF. Never
    /// waited for: the window asks. The default: none known (A4).
    fn paper(&mut self) -> Option<quatrelle_engine::Paper> {
        None
    }
    /// How the printing asked for went, once it's known (asked every frame meanwhile); `None`
    /// while it's being sent or the print window is open, or when nothing is being printed.
    fn take_printed(&mut self) -> Option<PrintOutcome> {
        None
    }
    /// Where a build that updates itself is with the next version. The default: nowhere.
    fn update_state(&mut self) -> UpdateState {
        UpdateState::None
    }
    /// Install the waiting version as Quatrelle closes, then open it. False when there's none.
    fn restart_to_update(&mut self) -> bool {
        false
    }
    /// Leave the waiting version for later: not installed as Quatrelle closes this time.
    fn keep_update_for_later(&mut self) {}
    /// Whether this copy updates itself (so File › Options › General offers the setting that
    /// turns the automatic updates off).
    fn updates_itself(&self) -> bool {
        false
    }
    /// File › About's Download: have the newer version looked for, downloaded and checked now,
    /// whatever the setting says. False when this copy can't update itself (the page opens then).
    fn update_now(&mut self) -> bool {
        false
    }
    /// Why the update asked for with [`Services::update_now`] couldn't be had, once.
    fn update_failed(&mut self) -> Option<String> {
        None
    }
    /// How the update installed as Quatrelle last closed ended, once, at the first start after it.
    fn take_update_outcome(&mut self) -> Option<UpdateOutcome> {
        None
    }
    /// Show a desktop notification (new mail, Teams' new messages): `body` is plain text. The
    /// default does nothing.
    fn notify(&mut self, _title: &str, _body: &str) {}
    /// A new-mail notification: clicked, the window comes forward at its message where the desktop
    /// says so (issue #273); a button pressed comes back through [`Services::take_mail_answers`].
    /// Kept so [`Services::withdraw_mail`] can take it back once the mail it announced is read (a
    /// dock counts the notifications left up). The default is a plain notification.
    fn notify_mail(&mut self, note: &MailNote) {
        self.notify(&note.title, &note.body);
    }
    /// The buttons pressed on new-mail notifications since the last call, oldest first: the
    /// message each was about, and what to do to it.
    fn take_mail_answers(&mut self) -> Vec<(quatrelle_engine::Told, quatrelle_engine::MailButton)> {
        Vec::new()
    }
    /// Take back the new-mail notifications still up: the mail they announced is read. The
    /// default does nothing.
    fn withdraw_mail(&mut self) {}
    /// Take back those about this account's mail: it was taken off, and its id can be given to
    /// another. The default does nothing.
    fn withdraw_mail_of(&mut self, _account: &str) {}
    /// A desktop notification clicked since the last frame (issue #273): the message it named,
    /// when it named one. `None`: nothing clicked.
    fn notification_clicked(&mut self) -> Option<Option<quatrelle_engine::Told>> {
        None
    }
    /// Tell of a calendar reminder (`key`: the reminder's, for answering it): a notification
    /// that stays until answered, with `snooze` and `dismiss` buttons where the desktop has
    /// them; what was pressed comes back through [`Services::take_reminder_actions`]. `sound`:
    /// with the system's reminder sound. The default is a plain notification.
    fn notify_reminder(&mut self, _key: &str, title: &str, body: &str, _snooze: &str, _dismiss: &str, _sound: bool) {
        self.notify(title, body);
    }
    /// What was done on reminder notifications since the last call: (the reminder's key, what).
    fn take_reminder_actions(&mut self) -> Vec<(String, ReminderAction)> {
        Vec::new()
    }
    /// Take back a reminder's notification: it was answered elsewhere (the Reminders window,
    /// another notification) or its time has passed, so its buttons have nothing left to do.
    /// The default does nothing.
    fn withdraw_reminder(&mut self, _key: &str) {}
    /// A Talk call rings (`chat`: the conversation's row id): a notification that stays up and is
    /// said again with the call sound every few seconds until [`Services::stop_ring`], where the
    /// desktop has the buttons `join` and `ignore`; what was pressed comes back through
    /// [`Services::take_ring_actions`]. `sound` false: no sound. The default does nothing.
    fn ring(&mut self, _chat: &str, _title: &str, _body: &str, _join: &str, _ignore: &str, _sound: bool) {}
    /// The ring of this conversation is over: its notification goes. The default does nothing.
    fn stop_ring(&mut self, _chat: &str) {}
    /// What was done on call notifications since the last call: (the conversation's row id, what).
    fn take_ring_actions(&mut self) -> Vec<(String, RingAction)> {
        Vec::new()
    }
    /// A notification about a conversation, Talk's or Teams'; `buttons` on it where the desktop
    /// has them. What is done on it comes back through [`Services::take_chat_answers`]. `sound`:
    /// with the new message sound. The default is a plain notification.
    fn notify_chat(&mut self, title: &str, body: &str, _about: &ChatSpot, _buttons: Option<&ChatButtons>, _sound: bool) {
        self.notify(title, body);
    }
    /// What was done on the conversations' notifications since the last call, oldest first.
    fn take_chat_answers(&mut self) -> Vec<(ChatSpot, ChatNoteAction)> {
        Vec::new()
    }
    /// Ask the desktop whether it hides the notifications it's given, away from the window; the
    /// answer is [`Services::notices_hidden`]'s when it comes. Its settings are only read, never
    /// changed nor worked around. The default asks nothing.
    fn ask_notices_hidden(&mut self) {}
    /// Why the desktop shows no notification, once it has said so; `None` when it shows them,
    /// hasn't answered, or can't be asked.
    fn notices_hidden(&self) -> Option<NoticesHidden> {
        None
    }
    /// The unread mail in every Inbox, for the count a dock puts on Quatrelle's icon (none at 0),
    /// told as it changes. The default does nothing.
    fn unread_count(&mut self, _n: u32) {}
    /// Show Quatrelle's icon in the notification area as `icon` says, or take it away. The
    /// default does nothing.
    fn show_tray(&mut self, _icon: &TrayIcon) {}
    /// What was done with the icon since the last call.
    fn take_tray_action(&mut self) -> Option<TrayAction> {
        None
    }
    /// Whether the icon is in a notification area now, there to bring the window back: closing
    /// the window then leaves Quatrelle running. The default: no.
    fn tray_shown(&self) -> bool {
        false
    }
    /// Where an installed Craft app is (`pdfcraft`, `wordcraft`…), if it is.
    fn craft_app(&mut self, _command: &str) -> Option<PathBuf> {
        None
    }
    /// Open a file with a given app.
    fn open_with(&mut self, _app: &std::path::Path, _file: &std::path::Path) -> Result<(), String> {
        Err("not available".into())
    }
    /// An installed font for a Chinese, Japanese or Korean interface language (`ja`, `ko`,
    /// `zh-hans`, `zh-hant`): its bytes and the index in a collection.
    fn cjk_font(&mut self, _lang: &str) -> Option<(Vec<u8>, u32)> {
        None
    }
    /// A Chinese, Japanese or Korean font is wanted now (the interface is in that language, or
    /// shown text has characters no font has): where fonts are downloaded (the browser), fetch it.
    fn want_font(&mut self, _lang: &str) {}
    /// A font asked for is still on its way ([`Services::cjk_font`] has it later).
    fn font_pending(&self) -> bool {
        false
    }
    /// An installed font with Arabic and Hebrew, for when the main font hasn't them.
    fn rtl_font(&mut self) -> Option<Vec<u8>> {
        None
    }
    /// The system's colour emoji font (Noto Color Emoji, Segoe UI Emoji, Apple Color Emoji):
    /// its bytes and the face index in a collection, for emoji drawn as the pictures they are
    /// (`look/emoji.rs`). Asked once. `None` when there's none: emoji stay line drawings.
    fn emoji_font(&mut self) -> Option<(Vec<u8>, u32)> {
        None
    }
    /// An installed typeface by name (`Arial`, `Calibri`), for the message editor to draw text
    /// set in it: its regular file, and its bold when there is one. `None` when the system
    /// hasn't it (nor, on Linux, a font standing in for it).
    fn typeface(&mut self, _family: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        None
    }
    /// A picture on the clipboard, as PNG bytes (`None` when there is none).
    fn clipboard_picture(&mut self) -> Option<Vec<u8>> {
        None
    }
    /// Open a web address in the browser. The default can't.
    fn open_url(&mut self, _url: &str) -> Result<(), String> {
        Err("not available".into())
    }
    /// The Chromium-family browsers installed, for meetings: (the name shown, the program).
    fn browsers(&mut self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The profiles of the browser `program` (one of [`Self::browsers`]), as it lists them. The
    /// default has none.
    fn browser_profiles(&mut self, _program: &str) -> Vec<BrowserProfile> {
        Vec::new()
    }
    /// Open a web address in a browser `program` as an app window of its own, in its `profile`
    /// folder (`None`: the one the browser used last). The default can't.
    fn open_app_window(&mut self, _program: &str, _profile: Option<&str>, _url: &str) -> Result<(), String> {
        Err("not available".into())
    }
    /// Open a message (its key) in a browser window of its own, as web mail does; `false` when windows are
    /// windows here.
    fn open_message_window(&mut self, _key: &str) -> bool {
        false
    }
    /// Close this page (a message's own window, when it's done).
    fn close_page(&mut self) {}
    /// The folder Quatrelle keeps its data in, and whether it can be moved from here (not when
    /// it was chosen at start, or in the browser).
    fn data_folder(&self) -> Option<(PathBuf, bool)> {
        None
    }
    /// How a move carried out at this start went: the new folder, or why nothing moved.
    fn take_data_moved(&mut self) -> Option<Result<PathBuf, String>> {
        None
    }
    /// Where the data moves when Quatrelle next starts, if a move was asked for.
    fn pending_data_move(&self) -> Option<PathBuf> {
        None
    }
    /// Ask for the data to move into `to` when Quatrelle next starts (`None` forgets the move);
    /// the folder it will be in.
    fn move_data_folder(&mut self, _to: Option<&std::path::Path>) -> Result<Option<PathBuf>, String> {
        Err("not available".into())
    }
    /// A frame of a video file for its thumbnail. Called each frame until it isn't
    /// [`VideoFrame::Pending`], so slow work belongs on another thread.
    fn video_frame(&mut self, _path: &std::path::Path) -> VideoFrame {
        VideoFrame::Unavailable
    }
    /// The computer's microphone and speakers; none where there is no way to them (the browser):
    /// nothing that needs them is offered then.
    fn audio(&mut self) -> Option<&mut dyn Audio> {
        None
    }
    /// Run `work` on `lane`'s thread. `Err` gives it back (no threads here: the browser, the
    /// tests, a thread that couldn't start), and the caller does it a step a frame instead.
    fn background(&mut self, _lane: Lane, work: Work) -> Result<(), Work> {
        Err(work)
    }
    /// Whether [`Services::background`] takes work. Asked each frame that work is out there,
    /// which is when a lane caught on cancelled work is given a new thread.
    fn has_background(&self) -> bool {
        false
    }
    /// Whether files can be dragged out of the window to other apps (see
    /// [`MailApp::take_drag_out`]).
    fn can_drag_out(&self) -> bool {
        false
    }
    /// Whether files are handed over as downloads (the browser, which has no files) instead of
    /// saved where a [`FileAsk::Save`] dialog says.
    fn downloads(&self) -> bool {
        false
    }
    /// Hand `bytes` to the user as a download named `name`.
    fn download(&mut self, _name: &str, _bytes: &[u8]) {}
    /// Start choosing files without waiting (the browser): `purpose` is `attach` or `picture`,
    /// and the files arrive through [`Services::take_picked`]. `false` (the default) means
    /// the system's dialog is asked for ([`Services::ask_file`]).
    fn pick_later(&mut self, _purpose: &str) -> bool {
        false
    }
    /// Files chosen since the last call: (purpose, name, bytes).
    fn take_picked(&mut self) -> Vec<(String, String, Vec<u8>)> {
        Vec::new()
    }
    /// The desktop's light or dark style, its accent colour and whether it asks for more contrast,
    /// as last read (called every frame, so reading them belongs on another thread). The default says nothing.
    fn system_style(&self) -> theme::SystemStyle {
        theme::SystemStyle::default()
    }
    /// How much larger the system asks text to be (issue #306): Windows' Accessibility › Text
    /// size, the desktop's interface font size on Linux and the BSDs; 1 for none. Quatrelle's
    /// own Text size scales it again.
    fn text_scale(&self) -> f32 {
        1.0
    }
}

/// Services for tests: a fixed clock, no dialogs.
pub struct NullServices(pub i64);

impl Services for NullServices {
    fn clock(&self) -> (i64, i32) {
        (self.0, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("not available".into())
    }
}
