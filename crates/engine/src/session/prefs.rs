// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The settings the user changes (View tab, File › Options), saved by the app.

use quatrelle_model::pim::teams::MeetingAccess;

use super::writing::{is_first_view, lenient_view};
use super::*;

mod calendar_look;
mod choices;
mod columns;
mod contact_flags;
mod defaults;
mod formatting;
mod notifying;
mod people_look;
mod printing;
mod quiet;
mod saved;
mod second_zone;
mod start;
mod views;
mod webex_rooms;
mod work_time;
pub use calendar_look::*;
pub use choices::*;
pub use columns::{ADDED_COLUMNS, FOLDER_LISTS_MAX, LIST_COLUMNS, ListLook, TABLE_COLUMNS, column_bounds, column_width};
pub use defaults::{ALL_DAY_REMINDER, Defaults, Original, REMINDER};
pub use formatting::{FORMATTING_MAX, FormatLook, FormatRule, MailState, RowStyle, list_answers};
pub use notifying::{ChatNotify, MailButton, MailOf, Notifying};
pub use people_look::*;
pub use printing::{MARGIN_MAX, PAGE_TEXT_MAX, PRINT_STYLES, PageMark, PageMarks, PageSetup, PageSetups};
pub use quiet::{Quiet, Silence, SilenceFor};
pub use second_zone::{SecondZone, ZONE_LABEL_MAX, ZoneColumn, ahead_on, time_in, zone_label};
pub use start::StartAt;
pub use views::*;
pub use webex_rooms::*;
pub use work_time::{AgreedWork, DayHours};

/// Mail kept on this computer by default: what came in the last two years (the owner's choice;
/// Outlook offers the same range).
pub const KEEP_DAYS: u32 = 730;

/// The most commands AI agents may run without asking (upstream #255).
pub const AGENTS_ALWAYS_MAX: usize = 200;

/// How far the message read can be zoomed, in percent.
pub const READING_ZOOM: std::ops::RangeInclusive<u16> = 50..=400;

/// The profile folder Quatrelle may have the meeting browser make (File › Options ›
/// Applications), kept for Teams meetings: the browser creates it when asked for it.
pub const MEETINGS_PROFILE: &str = "Quatrelle";

/// Whether `dir` can be a browser profile's folder: one name inside the browser's own folder
/// (1 to 255 bytes, no slash or backslash, no control character, not `.` or `..`, no space at
/// either end), never a way out of it.
/// Serde default for the watch switches: on unless the settings say otherwise.
pub fn default_true() -> bool {
    true
}

/// Serde skip for the watch switches: only « off » is saved.
pub fn is_true(b: &bool) -> bool {
    *b
}

pub fn is_profile_dir(dir: &str) -> bool {
    (1..=255).contains(&dir.len()) && dir != "." && dir != ".." && dir.trim() == dir && !dir.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Settings the user changes from the View tab (saved by the app).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub reading_pane: ReadingPane,
    /// Group the list by conversation.
    pub conversations: bool,
    /// Mark messages read in the reading pane at all (when off, only opening one in its own
    /// window does).
    pub mark_read_on_open: bool,
    pub read_in_pane: ReadInPane,
    pub notes_order: NotesOrder,
    /// Calendars left out of the calendar (`account/calendar id`), as Outlook's unticked ones.
    pub hidden_calendars: BTreeSet<String>,
    /// Calendars this computer has seen (`account/calendar id`): one seen for the first time
    /// that is someone else's in a group, or a public folder's, comes unticked.
    pub known_calendars: BTreeSet<String>,
    /// The colour chosen on this computer for a calendar (`account/calendar id`), before the
    /// server's: one of the 16 of the palette (0 to 15), or [`crate::ACCOUNT_COLOR`], the account's.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub calendar_colors: std::collections::BTreeMap<String, u8>,
    /// The order the user gave an account's calendars on this computer (their ids, by account);
    /// one not in it comes after, as the server lists it.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub calendar_order: std::collections::BTreeMap<String, Vec<String>>,
    /// The folder of each account's Nextcloud last browsed for a file to attach (`cloud.folder`).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cloud_folders: std::collections::BTreeMap<String, String>,
    /// How the window of Nextcloud's files opens: on the recent ones, the favorites or the
    /// folders, as last chosen (`cloud.view`).
    #[serde(skip_serializing_if = "is_first_view", deserialize_with = "lenient_view")]
    pub cloud_view: quatrelle_model::cloud::View,
    /// The folder of each account's Nextcloud big files are put up in, kept once made so it
    /// doesn't change with the interface's language.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cloud_upload_folders: std::collections::BTreeMap<String, String>,
    /// Calendars removed from the list on this computer (`account/calendar id`), never on the
    /// server: not in the side pane, not drawn, not offered, and no longer read.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub removed_calendars: BTreeSet<String>,
    /// Day and week show each calendar in a column of its own (Outlook's side-by-side view)
    /// rather than all of them together.
    pub calendars_side_by_side: bool,
    /// Calendar group headers folded on this computer, by the group's name (as Outlook remembers
    /// them).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub folded_calendar_groups: BTreeSet<String>,
    /// Months shown one under another in the calendar's side pane (1 to 6).
    pub calendar_months: u8,
    /// How the Day and Week views are drawn: the time scale, the working hours, the tasks due.
    pub calendar_look: CalendarLook,
    /// The address book Select Names opens with (Outlook's "Show this address list first"):
    /// `all` (everyone written to or heard from, and contacts), `people` (every contact), or
    /// one address book (`book:<account>:<book id>`).
    pub address_book: String,
    /// The Tasks module's view and arrangement, by My Tasks list (Outlook remembers them per
    /// list).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_views: BTreeMap<String, quatrelle_model::pim::tasks::TaskView>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_arranges: BTreeMap<String, quatrelle_model::pim::tasks::TaskArrange>,
    /// The My Tasks lists shown the other way round (View › Reverse Sort).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty", deserialize_with = "checked_lists")]
    pub task_reversed: BTreeSet<String>,
    /// The Tasks list's headings folded away, each as its arrangement and key (`task.foldGroup`):
    /// kept between runs, as Outlook keeps a view's groups.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty", deserialize_with = "checked_lists")]
    pub task_folded: BTreeSet<String>,
    /// The people in the To-Do bar's People part (Outlook's favorite people): their addresses,
    /// in the order shown. Kept on this computer (the contacts themselves are in the books).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "checked_people")]
    pub favorite_people: Vec<String>,
    /// Contacts flagged to follow up whose server keeps nowhere for a flag (all but Exchange's),
    /// by account and uid ([`crate::session::pim::FlagChange`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "contact_flags::checked_contact_flags")]
    pub contact_flags: BTreeMap<String, quatrelle_model::vcard::ContactFlag>,
    /// How People lays the contacts out (Home › Current view), and its List view's columns and
    /// sort ([`PeopleList`]).
    pub people_view: PeopleView,
    pub people_list: PeopleList,
    /// Saved views (View › Current view): the person's own by module, and the one each shows.
    #[serde(skip_serializing_if = "SavedViews::is_empty")]
    pub views: SavedViews,
    /// Mail received in the last this many days kept on this computer, whole (0: all of it), as
    /// Outlook's "Mail to keep offline" in Cached Exchange Mode; older mail is read on the server.
    pub keep_days: u32,
    /// With `ReadInPane::Shown`: after it's been shown this many seconds (0: at once).
    pub read_after_secs: u32,
    /// Minutes between saves of a message being written while it changes (issue #327), as
    /// Outlook's 3 by default; 0: never.
    pub save_drafts_minutes: u32,
    /// Seconds a message sent waits before it goes, for its Send to be undone
    /// ([`crate::UNDO_SEND`]); 0, as at first: it goes at once.
    pub undo_send: u32,
    /// A build that updates itself looks for a newer version, and downloads it, by itself (File
    /// › Options › General); off, it does so only when File › About's Download asks. On at first.
    pub update_automatically: bool,
    /// Show the first line of text under each message.
    pub show_preview: bool,
    /// Tighter rows.
    pub compact: bool,
    /// Every other message in the list on a light shade, as a table's rows, so a row is followed
    /// across the list (#352). Off at first, as Outlook's list has none.
    pub striped_list: bool,
    /// A message's categories written by name in the list, in a small label of their colour,
    /// where their dots were (#356). Off at first.
    pub category_names: bool,
    /// A tagged message's row on a pale wash of its first category's colour (#356); on a
    /// striped list it takes the place of that row's shade. Off at first.
    pub category_tint: bool,
    /// Cards, a table, or whichever suits where the reading pane is.
    pub list_layout: ListLayout,
    /// Whether the To-Do bar beside the mail shows at all, as the version before it had parts
    /// kept it — a bool, so an older Quatrelle reads what this one saved: any part on. (As a
    /// version with parts wrote it, the object, reads as any part on.)
    #[serde(default = "yes", deserialize_with = "bar_on")]
    pub todo_bar: bool,
    /// The To-Do bar's parts (`View › To-Do Bar`), each remembered even while the bar is off, so
    /// switching it back on restores them. None until set: the bool alone, as before.
    #[serde(default, rename = "todoBarParts", skip_serializing_if = "Option::is_none")]
    pub todo_bar_parts: Option<TodoBar>,
    /// The To-Do bar's parts' shares of its height as dragged, in percent: the calendar's and
    /// People's (the tasks take the rest). None until dragged.
    #[serde(default, rename = "todoBarShares", skip_serializing_if = "Option::is_none")]
    pub todo_bar_shares: Option<[u8; 2]>,
    /// Ask before deleting permanently.
    pub confirm_permanent_delete: bool,
    /// Desktop notifications for new mail in an Inbox.
    pub notify: bool,
    /// A new mail notification sounds the system's new mail sound (issue #308): Windows' toast
    /// sound for mail, the freedesktop theme's `message-new-email`, a Mac's default sound. On
    /// unless turned off.
    pub notify_sound: bool,
    /// File › Options › Notifications: the rest of what each source shows, and Do not disturb.
    #[serde(skip_serializing_if = "notifying::is_first", deserialize_with = "notifying::checked")]
    pub notifying: Notifying,
    /// An envelope in the notification area while mail that arrived in an Inbox is unread, as
    /// Outlook shows one.
    pub envelope: bool,
    /// Closing the main window leaves Quatrelle running, its icon in the notification area there
    /// to bring the window back (File › Exit quits). Where there's no notification area, closing
    /// quits.
    pub keep_running: bool,
    /// The Reminders window opens in a window of its own, over every other, when a reminder
    /// comes (the main window minimized or behind others too), as Outlook's does.
    pub reminders_on_top: bool,
    /// Windows, Linux and the BSDs: the desktop's title bar above Quatrelle's top bar, instead of
    /// the top bar being the window's title bar. Read as Quatrelle starts.
    pub system_title_bar: bool,
    /// The categories offered, in order.
    pub categories: Vec<quatrelle_model::organize::Category>,
    /// The categories deleted here (lower case): an account's server that still lists one doesn't
    /// bring it back.
    pub deleted_categories: BTreeSet<String>,
    /// Split the Inbox into Focused and Other.
    pub focused_inbox: bool,
    /// Senders the user moved: `true` always Focused, `false` always Other.
    pub focus_overrides: std::collections::BTreeMap<String, bool>,
    /// The Microsoft 365 accounts whose mailbox was seen to put mail in Other: Focused and Other
    /// are the mailbox's there.
    pub server_sorted: std::collections::BTreeSet<String>,
    /// Show HTML mail formatted (`false`: as plain text).
    pub show_html: bool,
    /// The message read shown bigger or smaller (Ctrl+wheel over it, or the status bar's zoom,
    /// as Outlook's), in percent: 100 as written ([`Prefs::reading_scale`]).
    pub reading_zoom: u16,
    /// Senders whose pictures from the web load without asking (lower-case addresses).
    pub trusted_senders: BTreeSet<String>,
    /// Servers whose network shares (`\\server\share` links) open without asking (lower
    /// case): a share on any other is opened only once the user says so, as one on a stranger's
    /// server can ask for their sign-in.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub trusted_share_servers: BTreeSet<String>,
    /// Junk Email: senders (a lower-case address, or `@domain`) whose mail goes to Junk as it
    /// arrives ([`junk`]).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub blocked_senders: BTreeSet<String>,
    /// Junk Email: senders whose mail is never junk (taken back out of Junk; pictures load).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub safe_senders: BTreeSet<String>,
    /// Junk Email: addresses mail is written to (a mailing list's) whose mail is never junk.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub safe_recipients: BTreeSet<String>,
    /// Junk Email: how much of the mail that arrives Quatrelle files there by itself.
    #[serde(skip_serializing_if = "JunkLevel::is_default", deserialize_with = "junk::lenient_level")]
    pub junk_level: JunkLevel,
    /// Folders the user pinned to Favorites, in order. `None` until the user changes them: the
    /// Inbox, Sent Items and Drafts of a single account are shown.
    pub favorites: Option<Vec<FolderRef>>,
    /// Folders whose mail the reading pane doesn't mark read, with the folders within them (issue
    /// #203: a shared mailbox, where unread mail is what nobody has dealt with yet).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread_folders: Vec<FolderRef>,
    /// Folders whose row in the folder pane counts all their items rather than those unread.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub total_folders: Vec<FolderRef>,
    /// New messages open in a window of their own (replies start in the reading pane).
    pub new_mail_window: bool,
    /// Replies and forwards open in a window of their own too, not in the reading pane (issue
    /// #11: Pop out each time).
    pub reply_window: bool,
    /// The interface's text size in percent (the comment on issue #267): everything in the
    /// window drawn larger or smaller, as a browser zooms; 100 is Quatrelle's own.
    #[serde(default = "normal_text", skip_serializing_if = "is_normal_text", deserialize_with = "checked_text_size")]
    pub text_size: u16,
    /// The size, in points, new messages are written in (issue #267), replies and forwards too
    /// unless they have a look of their own ([`Defaults::reply`]); `None`: Quatrelle's own ([`quatrelle_mime::rich::DEFAULT_SIZE`]).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "checked_size")]
    pub compose_size: Option<u8>,
    /// What is done unless it's said otherwise: the look of what's written ([`Defaults`]).
    #[serde(skip_serializing_if = "Defaults::is_first", deserialize_with = "defaults::checked")]
    pub defaults: Defaults,
    /// How each print style's pages are set up (File › Print).
    #[serde(skip_serializing_if = "PageSetups::is_empty", deserialize_with = "printing::checked")]
    pub print_setups: PageSetups,
    /// New messages, replies and forwards go as HTML, with their plain-text version, even with
    /// nothing formatted in them (upstream issue #305), as Outlook writes mail in HTML unless told
    /// otherwise: what the mail server adds on the way out (an Exchange signature or notice written
    /// in HTML) is then added as HTML, not flattened to plain text. Off: a message with nothing
    /// formatted goes as plain text alone. One set to Plain text always goes as text.
    pub compose_html: bool,
    /// A message whose text says something is attached ("see attached") but that has nothing
    /// attached is held before it's sent, to look at, as Outlook's attachment reminder. On by
    /// default; saved only when turned off.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub attachment_reminder: bool,
    /// What Ctrl+Enter does in a message being written.
    pub ctrl_enter: CtrlEnter,
    /// The folder pane shows Favorites at its top (issue #11: it could only be collapsed).
    pub show_favorites: bool,
    /// Show All Folders A to Z (Folder › Clean up): the folder pane keeps Inbox, Drafts, Sent
    /// Items and Deleted Items at the top and lists every other folder from A to Z by the name
    /// it shows (`quatrelle_model::a_to_z_order`); off, every special folder comes first.
    pub folders_a_to_z: bool,
    /// How the message list is arranged (View › Arrange by), and turned the other way round.
    pub arrange: Arrange,
    pub reverse_sort: bool,
    /// The message list's table leaves these columns out (View › Add columns), by their names
    /// in [`LIST_COLUMNS`]; read leniently (#345): a name this version doesn't know is left out.
    #[serde(deserialize_with = "columns::checked_hidden_columns")]
    pub hidden_columns: BTreeSet<String>,
    /// The table's columns in the order they were moved to (#358), by their names in
    /// [`TABLE_COLUMNS`] ([`ListLook::columns`] gives them all); empty while they stand in
    /// their own. Read leniently: unknown or repeated names are left out.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "columns::checked_column_order")]
    pub column_order: Vec<String>,
    /// The table's columns added to those it starts with, by their names in [`ADDED_COLUMNS`].
    #[serde(skip_serializing_if = "BTreeSet::is_empty", deserialize_with = "columns::checked_added_columns")]
    pub added_columns: BTreeSet<String>,
    /// The widths the table's columns were dragged to, in points, by their names in
    /// [`TABLE_COLUMNS`]; one not in it is as wide as the table sets it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "columns::checked_column_widths")]
    pub column_widths: BTreeMap<String, u16>,
    /// The folders whose list has columns and a sort of its own ([`Session::list_look`]); the
    /// others share those above.
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "columns::checked_folder_lists")]
    pub folder_lists: BTreeMap<String, ListLook>,
    /// Conditional formatting: the person's rules, in their order ([`Session::row_style`]).
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "formatting::checked")]
    pub formatting: Vec<FormatRule>,
    /// Quatrelle's own looks: unread mail in bold and in the accent's colour, a message that has
    /// expired dim and struck. On unless turned off.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub unread_look: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub expired_look: bool,
    /// The table shows a column of checkboxes (#358), a message's ticked while it's selected:
    /// off until it's chosen in the columns' menu, so no one's list changes unasked.
    pub checkbox_column: bool,
    /// The reading pane always shows the list of a conversation's messages above the one read
    /// (View › Conversation settings), rather than folded to one line.
    pub expand_conversation: bool,
    /// The conversation of the message read shows its messages in the account's other folders
    /// too (View › Conversation settings), Sent Items' first, as Outlook does.
    pub conversation_folders: bool,
    /// The buttons a message in the list shows under the pointer (issue #274), as chosen.
    #[serde(deserialize_with = "checked_row_actions")]
    pub row_actions: Vec<crate::RowAction>,
    /// Work offline (Send / Receive › Work Offline): no account connects; kept across starts.
    pub work_offline: bool,
    /// Ignored conversations (Delete › Ignore): their messages' Message-IDs; replies to any of
    /// them go to Deleted Items as they arrive.
    pub ignored: BTreeSet<String>,
    /// The folder pane minimized to a narrow strip (View › Folder pane, or its ‹ button).
    pub folder_pane_minimized: bool,
    /// What's collapsed in the folder pane, kept from one start to the next as Outlook keeps it:
    /// `favorites`, `account:<id>`, `folder:<account>/<path>`.
    #[serde(default)]
    pub collapsed: BTreeSet<String>,
    /// The folder pane's order of mailboxes, moved by the user ([`Session::pane_sections`]):
    /// account ids, and shared mailboxes as `<account>|<address>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pane_order: Vec<String>,
    /// When flagged messages are due (Follow Up › Today, Tomorrow…): Message-ID → local day.
    /// IMAP has nowhere for it, so it's kept here, as Outlook keeps it for IMAP accounts; a
    /// server that keeps it (Exchange, Graph) wins over it (`Session::follow_up_due`).
    #[serde(default, deserialize_with = "checked_days")]
    pub follow_up: BTreeMap<String, i64>,
    /// When a follow-up starts: Message-ID → local day. Kept here where the server has nowhere
    /// for it, as the due day is; Exchange's own wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "checked_days")]
    pub follow_up_start: BTreeMap<String, i64>,
    /// When a follow-up's reminder rings: Message-ID → Unix seconds. Exchange keeps it on the
    /// item and its own wins; Graph has no reminder on a flag, so it stays here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "checked_times")]
    pub follow_up_reminder: BTreeMap<String, i64>,
    /// When follow-ups were marked complete (Follow Up › Mark Complete): Message-ID → local day.
    /// The mark itself is the message's [`FOLLOW_UP_COMPLETE`](quatrelle_model::FOLLOW_UP_COMPLETE)
    /// keyword; Exchange keeps the day too, and its own wins (`Session::follow_up_done`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "checked_days")]
    pub follow_up_done: BTreeMap<String, i64>,
    /// A follow-up's title (the task's `PidLidToDoTitle` on Exchange): Message-ID → title. Kept
    /// here where the server has nowhere for it (IMAP, JMAP, POP, local accounts, and Graph);
    /// Exchange's own wins (`Session::follow_up_title`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub follow_up_title: BTreeMap<String, String>,
    /// Words the writer added to the dictionary (the spelling check keeps them).
    #[serde(default)]
    pub spelling: Vec<String>,
    /// Underline the words the dictionaries don't know as the message is written (Outlook's
    /// "Check spelling as you type").
    #[serde(default = "yes")]
    pub spell_check: bool,
    /// Put the `-- ` line (RFC 3676's signature delimiter) before the signature, as some mail
    /// apps mark it. Off: the signature goes in as Outlook adds it, with nothing before it.
    #[serde(default)]
    pub signature_dashes: bool,
    /// Move a meeting's invitations to Deleted Items once it's answered (Outlook's option is on
    /// from the start): the one answered and the meeting's earlier ones in the Inbox. On for
    /// settings saved before it came: it was always on.
    #[serde(default = "yes")]
    pub tidy_answered_invites: bool,
    /// Meeting invitations go into the calendar, unanswered, as they arrive (upstream #20; see
    /// `invite/arrival.rs`), as Outlook has them: on by default, and on for settings saved
    /// before it came. Exchange, Microsoft 365 and grommunio do it on their server.
    #[serde(default = "yes")]
    pub process_meetings: bool,
    /// An appointment the user organizes gets a Teams meeting with its first guest, in its window
    /// (File › Options › Calendar). Off unless chosen.
    #[serde(default)]
    pub teams_meeting_for_guests: bool,
    /// Who comes in to a new Teams meeting directly, and who presents in it (File › Options › Calendar):
    /// nothing chosen, the organization decides.
    #[serde(default, skip_serializing_if = "MeetingAccess::is_unset", deserialize_with = "choices::checked_access")]
    pub teams_meeting_access: MeetingAccess,
    /// The note that a Teams setting kept only on this computer isn't seen by Teams was read
    /// ("Got it"): it isn't shown again.
    #[serde(default)]
    pub teams_local_noted: bool,
    /// Quick Steps: actions done to the selection in one go ([`quick_steps`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quick_steps: Vec<quick_steps::QuickStep>,
    /// The ready-made Quick Steps were added (once; deleting them doesn't bring them back).
    #[serde(default)]
    pub quick_steps_seeded: bool,
    /// Play animations: hovers and selections easing, panes sliding, notices sliding in (off:
    /// everything changes at once).
    pub animations: bool,
    /// Search Folders: saved searches shown as folders ([`search_folders`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub search_folders: Vec<search_folders::SearchFolder>,
    /// Reminders answered ([`Session::due_reminders`]), by occurrence
    /// (`<account>|<uid>|<occurrence>`): 0 dismissed, else snoozed until that Unix time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "checked_times")]
    pub reminders: BTreeMap<String, i64>,
    /// Where the search box looks unless told (its menu, as Outlook's; Current Mailbox at first).
    pub search_scope: SearchScope,
    /// The last searches, newest first (the search box's list; cleared from it).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_searches: Vec<String>,
    /// The emoji put in a message last, newest first (Insert › Emoji's Recent row), at most
    /// [`RECENT_EMOJI`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_emoji: Vec<String>,
    /// Photos go with where they were taken (the place a phone writes into them). Off, as at
    /// first: it's taken out of every JPEG and PNG attached as the message is sent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_photo_location: bool,
    /// A new message is encrypted by itself while every recipient can receive it encrypted
    /// (S/MIME or OpenPGP), until Encrypt is chosen by hand. Off unless chosen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub encrypt_when_possible: bool,
    /// Links from a message open where they really go: out of redirect wrappers, without the
    /// tags that say who clicked ([`mime::clean_link`]). On at first.
    pub clean_links: bool,
    /// When a message's pictures from the web load without being asked for: from the people
    /// known at first (File › Options › Privacy).
    pub pictures: PictureLoading,
    /// The browser Teams meetings open in: none, the first Chrome, Chromium or Edge found; empty,
    /// the default browser; otherwise that program (File › Options › Applications).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting_browser: Option<String>,
    /// The browser profile Teams meetings open in: none, the one the browser used last;
    /// otherwise that profile's folder ([`MEETINGS_PROFILE`]: one the browser makes for them).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting_profile: Option<String>,
    /// Ask a signer's certificate's authority whether it was withdrawn (OCSP or its CRL), as
    /// signed mail is shown. Off at first: the authority learns whose mail is being read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub check_revocation: bool,
    /// When the message list shows a sender's address after their name (issue #29): never at
    /// first, as Outlook shows names only.
    pub sender_addresses: SenderAddresses,
    /// Tag mail from outside the organisation « Externe » (issue #29). Off at first: outside a
    /// company nearly every message is, and a tag on everything is a tag nobody reads.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub external_tag: bool,
    /// The organisation's domains, for the External tag (empty: those of the user's accounts,
    /// mail services left out).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub org_domains: Vec<String>,
    /// The Webex rooms the appointment window's Webex Meeting button offers, in order
    /// ([`WebexRoom`], at most [`WEBEX_ROOMS_MAX`]); none until one is added.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "webex_rooms::read_rooms")]
    pub webex_rooms: Vec<WebexRoom>,
    /// The single room of 1.0, carried over ([`Prefs::carry_over_webex_rooms`]): read, never
    /// written again.
    #[serde(skip_serializing, deserialize_with = "webex_rooms::read_text")]
    pub webex_room: String,
    /// The Webex site meetings are made on (`<org>.webex.com`), and the integration's client id
    /// (its client secret and the sign-in are in the keychain).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub webex_site: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub webex_client_id: String,
    /// Who signed in to Webex, when Webex said.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub webex_user: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub webex_signed_in: bool,
    /// Webex's chat: used or not, and who it is for.
    #[serde(skip_serializing_if = "quatrelle_model::pim::webex::WebexChatSettings::is_default")]
    pub webex_chat: quatrelle_model::pim::webex::WebexChatSettings,
    /// The language model asked about mail (File › Options › Assistant): an OpenAI-compatible
    /// server's address (`…/v1`; empty: none) and the model; its key is in the keychain.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub llm_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub llm_model: String,
    /// The scam check (File › Options › Assistant): external mail arriving in the Exchange
    /// accounts ticked in `scam_accounts` is read by that model; at most `scam_daily_cap`
    /// messages a day. Off until turned on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scam_check: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub scam_accounts: BTreeSet<String>,
    pub scam_daily_cap: u32,
    /// The mailbox watch (File › Info › Security): the account's server rules and the other
    /// signals are read and audited for signs of a compromised mailbox. On by default; saved
    /// only when turned off.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub watch_server_rules: bool,
    /// The fraud watch (File › Info › Security): bank account numbers in mail and messages
    /// vanishing on their own are watched on this computer. On by default.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub watch_fraud: bool,
    /// Search inside attachments (File › Options › Search): their text is read while nobody
    /// is at the window, and kept beside the mail. Off until turned on (they're strangers' files,
    /// that nobody opened), and always saved.
    pub search_in_files: bool,
    /// File › Options › Teams. Read from the settings as saved; at first (none saved), off with
    /// the ids of a local build. Always saved: ids the user erased stay erased.
    pub teams: quatrelle_model::pim::teams::TeamsSettings,
    /// AI agents may use Quatrelle through its MCP server (upstream #255): read the mail,
    /// calendar, tasks and people, and run the commands the user allows in the window. Off
    /// until turned on (File › Options › AI agents).
    pub agents: bool,
    /// Agents may ask to run commands, each asked about in the window first. Off, they only
    /// read.
    pub agents_run: bool,
    /// Agents run every command without the window asking first, but those still asked about
    /// ([`crate::CommandSpec::asks`]: sending to other people, accounts and security, the web,
    /// files, sharing, rules that forward, deleting for good), unless always allowed one by one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agents_always_all: bool,
    /// The commands agents may run without the window asking first (Always allow), by id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents_always: Vec<String>,
    /// The accounts kept from agents, by id: what agents read leaves them out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents_hidden: Vec<String>,
    /// The highest number an account added or removed had (`a5`: 5): none added later has the id of one
    /// removed, which rules and settings may still name.
    #[serde(skip_serializing_if = "is_zero")]
    pub accounts_gone: usize,
    /// The items of saved lists that this version couldn't read (written by a newer one), as
    /// they were, by list name and place: put back where they were when the settings are saved
    /// again ([`Prefs::to_saved`]), so what a newer version saved isn't lost. Never saved itself.
    #[serde(skip)]
    pub(crate) unread_items: BTreeMap<String, Vec<(usize, Value)>>,
}

/// Serde skip for a number nothing was counted in.
fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            reading_pane: ReadingPane::Right,
            conversations: false,
            mark_read_on_open: true,
            read_in_pane: ReadInPane::Shown,
            notes_order: NotesOrder::Modified,
            hidden_calendars: BTreeSet::new(),
            known_calendars: BTreeSet::new(),
            calendar_colors: std::collections::BTreeMap::new(),
            calendar_order: std::collections::BTreeMap::new(),
            cloud_folders: std::collections::BTreeMap::new(),
            cloud_view: Default::default(),
            cloud_upload_folders: std::collections::BTreeMap::new(),
            removed_calendars: BTreeSet::new(),
            calendars_side_by_side: false,
            folded_calendar_groups: BTreeSet::new(),
            calendar_months: 2,
            calendar_look: CalendarLook::default(),
            address_book: "all".into(),
            task_views: BTreeMap::new(),
            task_arranges: BTreeMap::new(),
            task_reversed: Default::default(),
            task_folded: BTreeSet::new(),
            favorite_people: Vec::new(),
            contact_flags: BTreeMap::new(),
            people_view: PeopleView::People,
            people_list: PeopleList::default(),
            views: SavedViews::default(),
            keep_days: KEEP_DAYS,
            read_after_secs: 0,
            save_drafts_minutes: 3,
            undo_send: 0,
            update_automatically: true,
            show_preview: true,
            compact: false,
            list_layout: ListLayout::Auto,
            todo_bar: true,
            agents: false,
            agents_run: false,
            agents_always_all: false,
            agents_always: Vec::new(),
            agents_hidden: Vec::new(),
            accounts_gone: 0,
            todo_bar_parts: None,
            todo_bar_shares: None,
            confirm_permanent_delete: true,
            favorites: None,
            unread_folders: Vec::new(),
            total_folders: Vec::new(),
            notify: true,
            notify_sound: true,
            notifying: Notifying::default(),
            envelope: true,
            keep_running: true,
            reminders_on_top: true,
            system_title_bar: false,
            categories: quatrelle_model::organize::default_categories(),
            deleted_categories: BTreeSet::new(),
            focused_inbox: false,
            server_sorted: Default::default(),
            focus_overrides: std::collections::BTreeMap::new(),
            show_html: true,
            reading_zoom: 100,
            trusted_senders: BTreeSet::new(),
            trusted_share_servers: BTreeSet::new(),
            blocked_senders: BTreeSet::new(),
            safe_recipients: BTreeSet::new(),
            junk_level: JunkLevel::default(),
            safe_senders: BTreeSet::new(),
            new_mail_window: true,
            reply_window: false,
            text_size: NORMAL_TEXT,
            compose_size: None,
            defaults: Defaults::default(),
            print_setups: PageSetups::default(),
            compose_html: true,
            attachment_reminder: true,
            ctrl_enter: CtrlEnter::Ask,
            show_favorites: true,
            folders_a_to_z: false,
            arrange: Arrange::Date,
            reverse_sort: false,
            hidden_columns: BTreeSet::new(),
            column_order: Vec::new(),
            added_columns: BTreeSet::new(),
            formatting: Vec::new(),
            unread_look: true,
            expired_look: true,
            column_widths: BTreeMap::new(),
            folder_lists: BTreeMap::new(),
            checkbox_column: false,
            striped_list: false,
            category_names: false,
            category_tint: false,
            expand_conversation: false,
            conversation_folders: true,
            row_actions: crate::RowAction::DEFAULT.to_vec(),
            work_offline: false,
            ignored: BTreeSet::new(),
            follow_up: BTreeMap::new(),
            follow_up_start: BTreeMap::new(),
            follow_up_reminder: BTreeMap::new(),
            follow_up_done: BTreeMap::new(),
            follow_up_title: BTreeMap::new(),
            reminders: BTreeMap::new(),
            search_folders: Vec::new(),
            animations: true,
            search_scope: SearchScope::Mailbox,
            recent_searches: Vec::new(),
            recent_emoji: Vec::new(),
            keep_photo_location: false,
            encrypt_when_possible: false,
            clean_links: true,
            pictures: PictureLoading::Known,
            meeting_browser: None,
            meeting_profile: None,
            check_revocation: false,
            sender_addresses: SenderAddresses::Never,
            external_tag: false,
            org_domains: Vec::new(),
            webex_rooms: Vec::new(),
            webex_room: String::new(),
            webex_site: String::new(),
            webex_client_id: String::new(),
            webex_user: String::new(),
            webex_signed_in: false,
            webex_chat: Default::default(),
            llm_url: String::new(),
            llm_model: String::new(),
            scam_check: false,
            scam_accounts: BTreeSet::new(),
            scam_daily_cap: crate::session::DEFAULT_CAP,
            watch_server_rules: true,
            watch_fraud: true,
            search_in_files: false,
            teams: super::pim::default_teams_settings(),
            unread_items: BTreeMap::new(),
            quick_steps: Vec::new(),
            quick_steps_seeded: false,
            folder_pane_minimized: false,
            collapsed: BTreeSet::new(),
            spelling: Vec::new(),
            spell_check: true,
            signature_dashes: false,
            tidy_answered_invites: true,
            process_meetings: true,
            teams_meeting_for_guests: false,
            teams_meeting_access: MeetingAccess::default(),
            teams_local_noted: false,
            pane_order: Vec::new(),
        }
    }
}

impl Prefs {
    /// The message read's zoom as a factor (1.0 as written), within [`READING_ZOOM`] whatever
    /// the settings file says.
    pub fn reading_scale(&self) -> f32 {
        f32::from(self.reading_zoom.clamp(*READING_ZOOM.start(), *READING_ZOOM.end())) / 100.0
    }
}

/// How many emoji Insert › Emoji keeps as recent.
pub const RECENT_EMOJI: usize = 24;

impl Prefs {
    /// `emoji` put in a message: first among the recent ones. Not one (empty, a space or a
    /// control character in it, longer than any emoji sequence): left out.
    pub fn emoji_used(&mut self, emoji: &str) -> bool {
        let e = emoji.trim();
        if e.is_empty() || e.len() > 64 || e.chars().count() > 12 || e.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return false;
        }
        self.recent_emoji.retain(|r| r != e);
        self.recent_emoji.insert(0, e.to_string());
        self.recent_emoji.truncate(RECENT_EMOJI);
        true
    }
}

/// The longest follow-up id kept (a Message-ID's line is at most 998 characters, RFC 5322).
const MAX_FOLLOW_UP_ID: usize = 998;

/// Follow-up days read from disk: only what are days (a key empty or too long, a day before
/// 1601 or after 9999, past [`MAX_FOLLOW_UP`](super::mailboxes::MAX_FOLLOW_UP) are left out), as
/// a damaged or hostile file may have them.
/// The interface's own text size, in percent.
pub const NORMAL_TEXT: u16 = 100;
/// The text sizes File › Options › General offers, in percent.
pub const TEXT_SIZES: [u16; 8] = [80, 90, NORMAL_TEXT, 110, 125, 150, 175, 200];
/// The least and most text size kept, in percent: the keys go no further.
pub const TEXT_SIZE_RANGE: std::ops::RangeInclusive<u16> = 80..=200;

/// The next text size up or down from `percent`, by tens, within [`TEXT_SIZE_RANGE`].
pub fn text_size_step(percent: u16, up: bool) -> u16 {
    let next = if up { (percent / 10).saturating_add(1).saturating_mul(10) } else { percent.saturating_sub(1) / 10 * 10 };
    next.clamp(*TEXT_SIZE_RANGE.start(), *TEXT_SIZE_RANGE.end())
}

fn normal_text() -> u16 {
    NORMAL_TEXT
}

fn is_normal_text(percent: &u16) -> bool {
    *percent == NORMAL_TEXT
}

/// The size for new messages read from disk: only one the size box offers
/// ([`quatrelle_mime::rich::SIZES`]).
fn checked_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let read = <Option<serde_json::Value> as serde::Deserialize>::deserialize(d)?;
    Ok(quatrelle_mime::rich::font_size(read.and_then(|v| v.as_u64()).and_then(|v| u8::try_from(v).ok())))
}

/// The text size read from disk: within [`TEXT_SIZE_RANGE`], else the interface's own.
/// A row's buttons read from disk: each once, as many as a row holds.
fn checked_row_actions<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<crate::RowAction>, D::Error> {
    Ok(crate::RowAction::tidy(<Vec<crate::RowAction> as serde::Deserialize>::deserialize(d)?))
}

fn checked_text_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let read = <Option<serde_json::Value> as serde::Deserialize>::deserialize(d)?;
    Ok(read.and_then(|v| v.as_u64()).and_then(|v| u16::try_from(v).ok()).filter(|v| TEXT_SIZE_RANGE.contains(v)).unwrap_or(NORMAL_TEXT))
}

fn checked_days<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, i64>, D::Error> {
    use quatrelle_model::dates::days_from_civil;
    let read = <BTreeMap<String, i64> as serde::Deserialize>::deserialize(d)?;
    let days = days_from_civil(1601, 1, 1)..=days_from_civil(9999, 12, 31);
    Ok(read
        .into_iter()
        .filter(|(id, day)| !id.trim().is_empty() && id.len() <= MAX_FOLLOW_UP_ID && days.contains(day))
        .take(super::mailboxes::MAX_FOLLOW_UP)
        .collect())
}

/// A setting that was on before it existed.
fn yes() -> bool {
    true
}

/// Favorite people read from disk: at most 200 of them, each a plausible address (not empty, not
/// over 254 bytes), as a damaged or hostile file may have more.
fn checked_people<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let read = <Vec<String> as serde::Deserialize>::deserialize(d)?;
    Ok(read.into_iter().filter(|a| !a.trim().is_empty() && a.len() <= 254).take(200).collect())
}

/// The My Tasks lists shown the other way round, or the headings folded, as saved: 500 at most, each id of at most 1,024
/// bytes (a damaged settings file may hold anything).
fn checked_lists<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    let read = <Vec<String> as serde::Deserialize>::deserialize(d)?;
    Ok(read.into_iter().filter(|l| !l.is_empty() && l.len() <= 1024).take(500).collect())
}

/// The To-Do bar's on/off as saved: a bool, or (as a version that gave it parts wrote it) the
/// parts object, read as any part on.
fn bar_on<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        On(bool),
        Parts {
            #[serde(default)]
            calendar: bool,
            #[serde(default)]
            people: bool,
            #[serde(default)]
            tasks: bool,
        },
    }
    Ok(match Raw::deserialize(d)? {
        Raw::On(on) => on,
        Raw::Parts { calendar, people, tasks } => calendar || people || tasks,
    })
}

impl Prefs {
    /// The To-Do bar's parts as they are drawn: off, none (the parts stay remembered in
    /// `todo_bar_parts`); on, those remembered, else the calendar alone as before it had parts.
    pub fn todo_bar(&self) -> TodoBar {
        if self.todo_bar { self.todo_bar_parts.unwrap_or_default() } else { TodoBar { calendar: false, people: false, tasks: false } }
    }

    /// Set the bar's parts (and the bool an older version reads: any part on).
    pub fn set_todo_bar(&mut self, bar: TodoBar) {
        self.todo_bar = bar.any();
        self.todo_bar_parts = Some(bar);
    }
}

/// Reminder times and answers read from disk: only what are Unix times (a key empty or too
/// long, a time before 1970 or past the end of 9999, past MAX_FOLLOW_UP are left out), as a
/// damaged or hostile file may have them. A day count would refuse every real reminder time.
fn checked_times<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, i64>, D::Error> {
    use quatrelle_model::dates::days_from_civil;
    let read = <BTreeMap<String, i64> as serde::Deserialize>::deserialize(d)?;
    let times = 0..=days_from_civil(9999, 12, 31).saturating_mul(86_400);
    Ok(read
        .into_iter()
        .filter(|(id, t)| !id.trim().is_empty() && id.len() <= MAX_FOLLOW_UP_ID && times.contains(t))
        .take(super::mailboxes::MAX_FOLLOW_UP)
        .collect())
}

impl ListLayout {
    pub const ALL: [ListLayout; 3] = [ListLayout::Auto, ListLayout::Cards, ListLayout::Table];

    pub fn code(self) -> &'static str {
        match self {
            ListLayout::Auto => "auto",
            ListLayout::Cards => "cards",
            ListLayout::Table => "table",
        }
    }

    pub fn from_code(s: &str) -> Option<ListLayout> {
        ListLayout::ALL.into_iter().find(|l| l.code() == s)
    }
}
