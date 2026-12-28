// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The window's own state, beside the session's: what the panes, dialogs and windows keep
//! between frames.

use super::*;

/// UI-only state.
pub struct UiState {
    /// What AI agents asked of the window, and the commands waiting for the user (upstream #255).
    pub(crate) agents: crate::app::Agents,
    /// Where the main window, the last message window and the last compose window were.
    pub places: std::collections::BTreeMap<String, WindowPlace>,
    /// Closing was confirmed though it loses online-only accounts' unsent mail (issue #4); and
    /// the window is to close on the next frame.
    pub closing_anyway: bool,
    /// The question about closing named the voice messages that would be lost: confirmed, they
    /// aren't asked about again.
    pub(crate) voices_told: bool,
    /// Messages kept back for their Send to be undone went as the window was asked to close: the
    /// close goes on by itself once they have ([`MailApp::go_on_once_sent`]).
    pub(crate) held_went: bool,
    /// The question about closing said that messages are still being sent: confirmed, it isn't
    /// asked again.
    pub(crate) sends_told: bool,
    /// Every message kept back for its Send to be undone is shown, not only the last ones.
    pub(crate) held_all: bool,
    /// How many drafts had come back unsaved when the close was confirmed: one more since stops
    /// it ([`quatrelle_engine::Session::drafts_returned`]).
    pub(crate) returned_at_close: Option<u64>,
    /// The window's GPU device is gone: nothing is drawn any more, and Quatrelle closes
    /// ([`MailApp::graphics_lost`]).
    pub graphics_lost: bool,
    /// How the frames run under the guard have gone ([`MailApp::frame_part_ended`]).
    pub(crate) caught: app::FrameGuard,
    /// Where the drawing is made to panic (the guard's tests).
    #[cfg(test)]
    pub(crate) test_panic: Option<app::PanicAt>,
    pub close_now: bool,
    /// The window was closed while Compact Now had a data file to itself: it closes once that's
    /// done (stopped then, the file would be gone through whole at the next start).
    pub(crate) close_after_compact: bool,
    /// The close asked for quits (File › Exit, the icon's Exit, a script): it goes ahead rather
    /// than leaving Quatrelle in the notification area.
    pub quitting: bool,
    /// The main window was put away in the notification area (its close button): it comes back
    /// for a question as Quatrelle quits.
    pub(crate) put_away: bool,
    /// The mail the new-mail notifications still up announced, and when it was last looked at
    /// (once a second at most): they're taken back once none of it is unread.
    pub(crate) mail_noted: Vec<quatrelle_engine::model::MessageKey>,
    /// The accounts whose mail has shown a notification: one taken off takes its own back.
    pub(crate) mail_noted_of: std::collections::BTreeSet<String>,
    pub(crate) mail_checked: f64,
    /// The unread mail in every Inbox as last told to the desktop (a dock's count), if it was.
    pub(crate) unread_told: Option<u32>,
    /// The message read apart whose window comes to the front at its next frame (just opened).
    pub(crate) loose_raise: Option<quatrelle_engine::model::MessageKey>,
    /// Emails attached whose pictures on the web were asked for (Show pictures), by the key
    /// they're shown under: for this session only.
    pub(crate) attached_pictures: std::collections::HashSet<quatrelle_engine::model::MessageKey>,
    /// The sources of the emails attached previewed, by that key: their pictures are taken out
    /// of them (those read apart have theirs in the session).
    pub(crate) attached_sources: std::collections::HashMap<quatrelle_engine::model::MessageKey, std::sync::Arc<[u8]>>,
    /// When the close was last decided (the input's time): [`MailApp::logic`] decides it, and
    /// `ui` in the same pass doesn't again.
    pub(crate) close_checked: Option<f64>,
    /// Where the updater is, from [`Services::update_state`].
    pub update: UpdateState,
    /// Why the update asked for with File › About's Download couldn't be had.
    pub(crate) update_failed: Option<String>,
    /// How the install started as Quatrelle last closed ended, said once in the bar until put away.
    pub(crate) update_outcome: Option<crate::UpdateOutcome>,
    /// The ready version whose bar was put away (Later), and the one the system was told of.
    pub(crate) update_later: Option<String>,
    pub(crate) update_told: Option<String>,
    /// What to do with the update as Quatrelle closes was answered: closing asks no more.
    pub(crate) update_answered: bool,
    /// The answer was to put it off, done once nothing can call the close off.
    pub(crate) update_put_off: bool,
    /// Whether to empty Deleted Items as Quatrelle quits was answered for this close.
    pub(crate) deleted_answered: bool,
    /// Restart now was chosen: the new version opens once installed, if the close goes ahead.
    pub(crate) restart_wanted: bool,
    /// A question about closing is (or was) on screen; put away, the close is off.
    pub(crate) close_asked: bool,
    /// Calendar reminders come due ([`reminders`]).
    pub reminders: reminders::State,
    /// Send / Receive › Show progress, while its window is open.
    pub(crate) progress: Option<app::ProgressWindow>,
    pub tokens: Tokens,
    /// The platform has files (temporary ones for other apps): not in the browser.
    pub has_files: bool,
    /// This copy updates itself: File › Options › General has the setting for it.
    pub updates_itself: bool,
    /// The browsers Teams meetings can open in (shown name, program), asked of the system as the
    /// File page opens (its Options say which one), and forgotten as it closes.
    pub(crate) browsers: Option<Vec<(String, String)>>,
    /// The profiles of the browser chosen for meetings (its program, and them), read as the File
    /// page opens and again when another browser is chosen; forgotten as it closes.
    pub(crate) meeting_profiles: Option<(String, Vec<BrowserProfile>)>,
    /// Where the data is kept and whether it can be moved; where it moves at the next start.
    pub data_folder: Option<(PathBuf, bool)>,
    pub pending_move: Option<PathBuf>,
    /// `None` follows the system.
    pub dark: Option<bool>,
    /// The accent colour is the desktop's (when it has one) rather than Quatrelle's.
    pub system_accent: bool,
    /// High contrast, whatever the desktop asks for (it's followed when it does).
    pub high_contrast: bool,
    /// The desktop asks for more contrast now.
    pub contrast_asked: bool,
    /// The ribbon folded away to its tabs (Ctrl+F1, or its ⌃), as Outlook's.
    pub ribbon_collapsed: bool,
    pub tab: RibbonTab,
    pub search_text: String,
    pub(super) focus_search: bool,
    /// The search box has the keyboard focus (the Search tab stays while it does).
    pub(super) search_focused: bool,
    /// Put the search box's cursor at the end when it next takes the focus.
    pub(super) search_cursor_end: bool,
    /// When to search for what's typed (a moment after the last key, so typing stays quick).
    pub(super) search_due: Option<f64>,
    /// The search box's recent searches or advanced search, when open.
    pub(super) search_drop: SearchDrop,
    /// Why the message being written couldn't be sent or saved, shown over it until dismissed.
    pub compose_alert: Option<String>,
    /// The mail merge being written: where its fields go, and the message looked at.
    pub(crate) merge: crate::reading::MergeUi,
    /// Where the message being written beside the list was drawn, and in which pass: the keys
    /// that send it are its own only while the keyboard is in it (or nowhere), not in a box
    /// beside it. Set only for a message in the window (never one in a window of its own).
    pub compose_area: Option<(u64, egui::Rect)>,
    /// The message (its id) a key asked to send, and the pass it was asked in: the message's own
    /// drawing sends it, as its Send button does (names still being looked up, the encryption
    /// refused).
    pub send_asked: Option<(u64, u64)>,
    /// The message (its id) whose question "Send this message?" was answered Send: its drawing
    /// sends it, as Send does.
    pub send_confirmed: Option<u64>,
    /// The attachment shown in place of its message's text (a click on its chip), as Outlook
    /// previews attachments in the reading pane.
    pub attachment_view: Option<(MessageKey, usize)>,
    /// The messages shown formatted or as plain text for themselves, not by the setting.
    pub(crate) shown_as: crate::reading::ShownAs,
    /// The preview a plain click on a chip waits to show, and when: once the double-click time
    /// is out, as a double-click only opens the file (a click's preview showed behind it).
    pub attachment_click: Option<(MessageKey, usize, f64)>,
    /// The attachments selected in a message's strip (a click picks one, Ctrl+click adds or
    /// removes one, Ctrl+A takes them all), and whether the strip has the keyboard: it was the
    /// last thing clicked, so Ctrl+A selects attachments rather than mail.
    pub attachment_selected: Option<(MessageKey, Vec<usize>)>,
    pub attachments_active: bool,
    /// The pointer was over an attachment chip in the last frame drawn.
    pub attachment_hovered: bool,
    /// Where the ribbon was last drawn (a click on the Search tab's buttons takes the focus
    /// from the box, and mustn't close the tab).
    pub(super) ribbon_rect: Option<egui::Rect>,
    /// Where the top bar, the ribbon's panel and its row of tabs were drawn in the last frame
    /// (`None` for the ones not drawn then, as the ribbon on the File page): the rows of the
    /// window, kept for the tests that measure them.
    pub(super) top_bar_rect: Option<egui::Rect>,
    pub(super) ribbon_panel_rect: Option<egui::Rect>,
    pub(super) ribbon_tabs_rect: Option<egui::Rect>,
    /// The ribbon's buttons from this one on go without their labels: it didn't fit the window
    /// ([`widgets::RibbonFit`]).
    pub(super) ribbon_icons_from: usize,
    /// The ribbon's groups as they fit the window, per module and tab (`"Mail/Home"`): which
    /// are drawn compact, and their columns ([`widgets::GroupFit`]).
    pub(super) ribbon_groups: HashMap<String, RibbonGroups>,
    pub dialog: Option<Dialog>,
    /// The list the dialog open was opened from (Rules, for a rule of it), back once that one is
    /// done with (upstream #492).
    pub(crate) dialog_list: Option<Dialog>,
    /// The panes' sizes as the user has them, whatever the window has room for (upstream #488).
    pub(crate) pane_sizes: crate::app::PaneSizes,
    /// The pictures of the messages shown: attachment thumbnails, pictures in HTML, a picture or
    /// a PDF's pages at the pane's size ([`reading::Pictures`]).
    pub(crate) pictures: reading::Pictures,
    /// Video attachments' thumbnails, and the frame each was last shown in
    /// (`reading/attachments.rs`).
    pub(super) video_thumbs: HashMap<(MessageKey, usize), (Option<crate::look::portraits::Portrait>, u64)>,
    /// The PDF and video attachments the user asked to see (a click on the chip): only those
    /// are handed to a decoder for a thumbnail ([`UiState::ask_thumbnail`]).
    pub(crate) thumbs_asked: std::collections::HashSet<(MessageKey, usize)>,
    /// The heights of HTML messages' table cells as last drawn, for their rows' alignment.
    pub(super) cell_heights: reading::CellHeights,
    /// The notices on show or waiting their turn, the critical ones first.
    pub toasts: Vec<Toast>,
    pub(super) seen_notices: usize,
    pub(super) scroll_to_focus: bool,
    /// A text field on the File page had the keyboard at the end of the last frame: Esc leaves it
    /// rather than the page (egui takes the focus away on Esc before the shortcuts see it).
    pub(super) backstage_typing: bool,
    /// How many message rows the list shows at once: a page, for Page Up and Page Down.
    pub(super) list_page: u64,
    /// The user's own keyboard shortcuts (`keymap.json`, issue #348).
    pub(super) keymap: quatrelle_engine::store::keymap::Keymap,
    /// The first of two of the user's keys, pressed: it, and when (the input's time).
    pub(super) second_key: Option<(String, f64)>,
    /// A message source's window to bring to the front (asked for again while open).
    pub(super) raise_source: Option<MessageKey>,
    /// The message sources shown as their header only (by key).
    pub(super) source_headers: std::collections::HashSet<MessageKey>,
    /// The named font families the UI uses are registered (`install_fonts`).
    pub(super) fonts_ready: bool,
    /// [`MailApp::logic`] ran for this frame already (the app calls it before each `ui`; a
    /// caller that only draws, the tests', gets it from `ui`).
    pub(super) logic_ran: bool,
    /// When the textures were last told in the log (session clock, seconds).
    pub(crate) textures_told: i64,
    /// The messages being written that have been shown, to focus a new one's first field once.
    pub(crate) compose_shown: std::collections::HashSet<u64>,
    /// The editors of the messages being written other than the one acting now (`editor`).
    pub(crate) editors: HashMap<u64, rich_edit::Editor>,
    /// The message whose window a dialog for messages belongs to (Save changes, Address Book).
    pub(crate) dialog_for: Option<u64>,
    /// The dialog of a message's own window (Move to…, the Deleted Items question…): shown in that
    /// window, acting on its message ([`Dialog::for_message_window`]).
    pub(crate) window_dialog: Option<(MessageKey, Dialog)>,
    /// The message whose window's dialog holds an OK while its names are checked (Forward
    /// meeting): it goes on there once they are, not in the main window.
    pub(crate) held_in_window: Option<MessageKey>,
    /// The system's file dialog open, and what asked for it (`app/file_dialogs.rs`).
    pub(crate) files: app::FileDialogs,
    /// The appointments and meetings open in windows of their own, each with its number, and
    /// the last number given.
    pub(crate) event_windows: Vec<(u64, Box<pim_dialogs::EventForm>)>,
    pub(crate) event_window_ids: u64,
    /// The contacts, tasks and people's cards open in windows of their own, each with its number,
    /// and the last number given (`app/windows/item_windows.rs`).
    pub(crate) item_windows: Vec<app::ItemWindow>,
    pub(crate) item_window_ids: u64,
    /// The dialogs those windows asked for while the main window had one open: each shown there
    /// in turn, once the one before is closed, the form that asked left as it is.
    pub(crate) dialogs_waiting: std::collections::VecDeque<Dialog>,
    /// Windows of their own are drawn apart, not inside the main one (the browser, a system that
    /// draws one window): as the last frame found.
    pub(crate) own_windows: bool,
    /// The body's cursor (characters), where pictures go.
    /// The message editor's state (selection, undo, what's typed next).
    pub(crate) editor: Option<rich_edit::Editor>,
    /// The editors of the blocks of text of the originals under replies being written, and the
    /// one with the cursor (its message, its place): the ribbon and pictures go to it.
    pub(crate) quote_editors: reading::QuoteEditors,
    pub(crate) quote_focus: Option<(u64, usize)>,
    /// A selection that goes across the text being written and its original's blocks, and what
    /// it took out, to undo (`reading/compose/across.rs`).
    pub(crate) across: reading::Across,
    /// The Find and Replace box of each message being written (`reading/compose/find.rs`).
    pub(crate) compose_find: reading::ComposeFinds,
    /// The contacts fields on screen (To, Cc, Bcc, Replies to, Select Names' rows), by field, and
    /// the send held for the names still being resolved.
    pub(crate) people: dialogs::people_field::PeopleFields,
    /// Installed Craft apps (command, path), found at start-up.
    pub(crate) craft_apps: Vec<(&'static str, PathBuf)>,
    /// The interface language setting (`auto` or a language code).
    pub language: String,
    /// The language the meeting mail is written in (`i18n::mail_words`, issue #235).
    pub(crate) words_lang: Option<&'static str>,
    /// The fonts installed, kept to add a CJK fallback later (and for PDF thumbnails).
    pub(crate) fonts: thumbs::Fonts,
    /// A fallback font for Arabic and Hebrew (when the main font hasn't them).
    pub(super) rtl_font: Option<Vec<u8>>,
    /// The system was asked for its colour emoji font (`look/emoji.rs`), once.
    pub(super) emoji_asked: bool,
    /// The language whose CJK font is loaded, and the one replies quote their original in.
    pub(super) cjk_loaded: Option<&'static str>,
    pub(super) quoted_in: Option<&'static str>,
    /// Shown text has Chinese characters none of the fonts has (`reading::han_missing`).
    pub(crate) han_missing: bool,
    /// The app's name in the window title (`Quatrelle`, or `Quatrelle – Sample mailbox`).
    pub title_base: String,
    /// This page is a message's own window (the browser): only that message is shown.
    pub page_message: Option<MessageKey>,
    /// The window a message is shown in, by the message's key, where it isn't the window it was
    /// opened in: one gone on to the next message (issue #391), or that followed its message to
    /// the server's copy of it (its subject changed, issue #392), stays the same window.
    pub(crate) window_of: HashMap<String, egui::ViewportId>,
    pub(crate) title_shown: String,
    /// What the icon in the notification area was last shown as.
    pub(super) tray_shown: TrayIcon,
    /// Raise the main window on the next frame.
    pub(super) focus_main: bool,
    /// The Teams card is to be scrolled to as File › Options draws it (read once by the card).
    pub(crate) teams_scroll: std::cell::Cell<bool>,
    /// The box to get the keyboard ("Reply" on a notification), by its draft's key: a conversation's, or
    /// that of a thread of one.
    pub(crate) write_in: Option<String>,
    /// Whether the desktop hides the notifications (File › Options › Notifications).
    pub(crate) desktop_look: crate::app::DesktopLook,
    /// The sections of File › Info and File › Options last seen, for the next time the page opens.
    pub(crate) kept_sections: (Option<String>, Option<String>),
    /// Video attachments written out for the platform to take a frame from, and the frames.
    pub(crate) video_files: HashMap<(MessageKey, usize), PathBuf>,
    pub(crate) video_frames: HashMap<PathBuf, VideoFrame>,
    /// The work behind them, on the pictures lane: the files written, the frames decoded.
    pub(crate) videos: reading::Videos,
    /// The open message's body on its way back from the reading lane.
    pub(crate) bodies: reading::Bodies,
    /// Long message texts laid out by what's in view: their parts' heights.
    pub(crate) long_text: HashMap<egui::Id, reading::LongText>,
    /// What's selected of the message texts shown, and whether one has the keyboard.
    pub(crate) text_selection: reading::TextSelection,
    /// Find in the message: the reading pane's bar and the message windows'.
    pub(crate) find: reading::Finds,
    /// The File page, while it's open.
    pub backstage: Option<backstage::Backstage>,
    /// The print page open, in the main window, a message's or its own (`panes/print.rs`).
    pub(crate) print_page: Option<Box<crate::panes::print::PrintPage>>,
    /// The month the calendar's small month shows (`year * 12 + month - 1`; `None`: the day on
    /// screen's).
    pub(crate) mini_month: Option<i64>,
    /// The To-Do bar's shares (the calendar's, People's) while its line between two parts is
    /// dragged, before the preferences keep them.
    pub(crate) todo_bar_drag: Option<[f32; 2]>,
    /// The hours the Day view and the week views were last scrolled to the working day for (each
    /// has its own scroll): other hours (another time scale, the working hours only), scrolled
    /// there again.
    pub(crate) cal_scrolled: [Option<crate::calendar::Hours>; 2],
    pub(crate) people_query: String,
    /// What's typed in Mail's Home › Search contacts.
    pub(crate) contact_search: String,
    /// The address book People shows (account, book id); `None`: all of them.
    pub(crate) people_book: Option<(String, String)>,
    /// The contacts picked with the one shown (Ctrl or Shift).
    pub(crate) people_picked: crate::people::picking::Picked,
    /// The message list's rows and where each starts, kept while the list stays the same.
    pub(crate) list_rows: Option<list::ListRows>,
    /// What conditional formatting gives the rows drawn (`list::looks`).
    pub(crate) row_styles: list::RowStyles,
    /// The rows drawn whose preview is still to be worked out from their source.
    pub(crate) want_previews: Vec<MessageKey>,
    /// The rows drawn whose files may answer the search on screen.
    pub(crate) want_excerpts: Vec<std::sync::Arc<quatrelle_engine::model::Summary>>,
    /// The message table's column whose width is being dragged, and how wide it is so far.
    pub(crate) column_dragged: Option<(list::Col, f32)>,
    /// Notes: the search, the note selected in the grid, and the notes open in windows.
    pub(crate) notes_query: String,
    /// The calendar's search (issue #33): what's typed, the switches, what it found.
    pub(crate) cal_search: calendar::CalSearch,
    /// How far the calendar's month grip has been dragged since it last added or took a month.
    pub(crate) months_drag: f32,
    /// An appointment being dragged to another time ([`calendar::Drag`]).
    pub(crate) cal_drag: Option<calendar::Drag>,
    /// A stretch of half hours being dragged out in the calendar's grid ([`calendar::SlotDrag`]).
    pub(crate) cal_slot_drag: Option<calendar::SlotDrag>,
    /// Days being dragged out in the all-day strip of the Day and Week views ([`calendar::StripDrag`]).
    pub(crate) cal_strip_drag: Option<calendar::StripDrag>,
    /// Days being dragged out in the Month view ([`calendar::DayDrag`]).
    pub(crate) cal_day_drag: Option<calendar::DayDrag>,
    /// What the calendar last showed (its view, the days in it, the calendars side by side and
    /// the hours drawn): another view, week, day or time scale shown, a stretch of lines selected
    /// there goes.
    pub(crate) cal_slot_view: Option<(CalMode, i64, i64, usize, crate::calendar::Hours)>,
    /// The appointment, stretch of half hours or day selected in the calendar's grid ([`calendar::Pick`]).
    pub(crate) cal_pick: Option<calendar::Pick>,
    pub(crate) note_selected: Option<String>,
    /// Tasks: the search, the one picked and its form, the task being typed in.
    pub(crate) tasks: tasks::TasksUi,
    /// The To-Do lists computed for the frames that follow ([`tasks::TodoMemo`]).
    pub(crate) todo_memo: tasks::TodoMemo,
    pub(crate) note_windows: Vec<notes::NoteWindow>,
    /// The person whose card is shown, by what names them alone ([`quatrelle_engine::Person::who`]).
    pub(crate) person: Option<String>,
    /// The invitations of the messages shown (the reading pane's, those in windows), each worked out once per calendar change.
    pub(crate) invite: Vec<(MessageKey, u64, Option<quatrelle_engine::Invite>)>,
    /// A file to drag out of the window (the app starts the system drag).
    pub(super) drag_out: Option<PathBuf>,
    /// The platform can drag files out.
    pub(crate) can_drag_out: bool,
    /// Typefaces a message being written asked for, read from the system at the next frame.
    pub(crate) load_typefaces: Vec<String>,
    /// The look at the calendar, people or tasks open from the modules' bar.
    pub(crate) peek: crate::app::chrome::peek::Peek,
    /// Conversations: the search and the people last told as shown.
    pub conversations: conversations::ConversationsUi,
    /// The Teams worker's events, applied a few a frame (a first copy sends thousands).
    pub(crate) teams_queue: conversations::TeamsQueue,
    /// Talk: the last time (egui's) a key, a movement, a click or the focus came; the window is
    /// quiet from then on.
    pub(crate) talk_active_at: f64,
    /// Seconds since then.
    pub(crate) quiet: u64,
    /// Talk's status menu: the status is for all the accounts (back to false when the menu closes).
    pub(crate) talk_status_all: bool,
    /// Talk's status menu: the account picked in it (back to none when the menu closes).
    pub(crate) talk_status_account: Option<String>,
    /// Talk's search box: what is typed, the case, when it asks.
    pub(crate) talk_search: crate::panes::talk::search::SearchBox,
}

/// A notice in the window's corner ([`UiState::toasts`]).
#[derive(Clone, Debug)]
pub struct Toast {
    /// In the interface's language.
    pub text: String,
    pub error: bool,
    /// Shown before the others, and longer ([`quatrelle_engine::Notice::critical`]).
    pub critical: bool,
    /// Undo on offer while it shows (the newest move's notice only).
    pub undo: bool,
    /// The refused answer it tells of, its words to take back while it shows.
    pub answer: Option<Box<quatrelle_engine::RefusedAnswer>>,
    /// When it was first shown: its time runs from then.
    pub shown: Option<f64>,
}
