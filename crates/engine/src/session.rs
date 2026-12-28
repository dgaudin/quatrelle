// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: accounts, the current view and its message list, the open message, the message
//! being written, preferences, and the queue of jobs for the network layer.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use quatrelle_mime::{self as mime, OutAttachment, Parsed, ReplyMode};
use quatrelle_model::contacts::{Contact, ContactBook};
use quatrelle_model::dates::{Clock, DateGroup};
use quatrelle_model::job::{IMAP_TEXT_FIRST_OVER, Secret, TEXT_FIRST_OVER, Vacation};
use quatrelle_model::search::{Doc, Index, Query, summary_sum, summary_text};
use quatrelle_model::thread::{Thread, threads};
use quatrelle_model::{
    AccountConfig, EmailAddress, Event, FieldChange, Flag, Folder, FolderRole, Job, MessageKey, Op, Summary, SyncStatus, addr, sort_newest_first,
};
use quatrelle_store::{FolderState, OutboxItem, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{CmdError, CmdResult, Notice, Registry};
use quatrelle_model::search::FolderIndex;
use quatrelle_model::vcard::Photo;

mod accounts;
mod changing;
mod events;
pub mod invite;
mod listing;
mod mailboxes;
mod opening;
mod organize;
mod outbox;
pub use outbox::OutboxMerge;
mod pictures;
pub use pictures::Picture;
pub(crate) use pim::{DiskScan, LinkLook};
pub mod pim;
mod prefs;
pub mod scheduling;
mod searching;
mod security;
mod writing;
// The list's, the settings', the message being written's and organizing mail's own parts,
// named here as before.
use accounts::DownloadAll;
pub use accounts::{
    ACCOUNTS_UNREAD, AccountCheck, AccountState, Cancel, ImportState, UnfinishedImport, UpdateCheck, VacationState, WorkKind, WorkLine, newer_release,
};
use changing::UNDO_DEPTH;
pub use changing::{DeletedItems, MarkWork, Undo};
#[cfg(test)]
pub(crate) use listing::FOLDER_NAMES_LOOKED;
#[cfg(test)]
pub(crate) use listing::arrange_list;
pub(crate) use listing::sensitivity_group;
pub use listing::{ARRANGE_HEADINGS, Arrange, FolderRef, ListFilter, OUTBOX, PreviewWork, PreviewsRead, Row, View};
use listing::{
    ArrangeKeys, Preview, arrange_list_with, arranged, due_group, expiry_group, flag_rank, importance_group, person, size_group, type_rank,
};
pub use mailboxes::ElsewhereWork;
pub use mailboxes::{
    ARCHIVE_READ_ONLY, AlsoShared, CardState, CompactPhase, Compacted, CopyState, DelegatesView, DirectoryAnswer, DirectoryView, Expansion,
    FIELD_NAMES, FieldId, FolderSizes, INDEX_MAX, InvitationsView, MAX_SHOWN_MEMBERS, MAX_SUGGESTIONS, MAX_TOTAL, MessagePolicy, PermissionsRefusal,
    PermissionsView, ROW_ACTIONS_MAX, RecoverBlock, Recovered, Recovering, RowAction, ShareNotice, SharedFolder, Sizes, Source, SubscriptionsView,
    Suggestion, VIEW_ROWS, directory_people, fill_name, share_levels,
};
use mailboxes::{Contacts, Folded, Showing, bare_name, directory_key, heading_text};
pub(crate) use mailboxes::{HEADING_CHARS, none_offered, written_message_id};
pub use opening::SenderMarks;
pub use opening::WindowScope;
#[cfg(test)]
pub(crate) use opening::source_lines;
pub use opening::{AboutSent, Aside, AsideWhat, Said, TrackWork, Tracked, Tracking, TracksRead};
pub use opening::{
    BodyWork, HELD_SOURCE_MAX, HeldSource, Loose, MAX_LOOSE, NOT_DOWNLOADED, PreparedBody, SOURCE_SHOWN, STILL_DOWNLOADING, SourceView,
    TOLD_HAS_NO_TRASH, TOLD_IN_TRASH, TOLD_IS_GONE, Told, Toward, attached_key,
};
pub use organize::junk::JunkLevel;
pub use organize::{RuleAlert, RuleRead, RuleSends, RuleWork, RulesScope, RunAsk, junk, quick_steps, search_folders};
pub use prefs::{
    ADDED_COLUMNS, AGENTS_ALWAYS_MAX, ALL_DAY_REMINDER, AgreedWork, CalendarLook, ChatNotify, CtrlEnter, DayHours, Defaults, FOLDER_LISTS_MAX,
    FORMATTING_MAX, FormatLook, FormatRule, LIST_COLUMNS, ListLayout, ListLook, Look, MARGIN_MAX, MEETINGS_PROFILE, MailButton, MailOf, MailState,
    NORMAL_TEXT, NotesOrder, Notifying, Original, OwnView, PAGE_TEXT_MAX, PEOPLE_COLUMNS_AT_FIRST, PRINT_STYLES, PageMark, PageMarks, PageSetup,
    PageSetups, PeopleColumn, PeopleList, PeopleView, PictureLoading, Prefs, QuatrelleView, Quiet, READING_ZOOM, RECENT_EMOJI, REMINDER, ReadInPane,
    ReadingPane, RowStyle, SavedViews, SecondZone, SenderAddresses, Silence, SilenceFor, StartAt, TABLE_COLUMNS, TEXT_SIZE_RANGE, TEXT_SIZES,
    TIME_SCALE, TIME_SCALES, TodoBar, VIEW_NAME_MAX, VIEWS_MAX, ViewItem, ViewModule, ViewRef, WEBEX_ROOM_LINE_MAX, WEBEX_ROOM_LINES_MAX,
    WEBEX_ROOM_NAME_MAX, WEBEX_ROOMS_MAX, WORK_HOURS, WORK_STEP, WebexRoom, ZONE_LABEL_MAX, ZoneColumn, ahead_on, column_bounds, column_width,
    is_profile_dir, list_answers, parse_time_of_day, quatrelle_views, same_name, text_size_step, time_in, time_of_day_text, view_name,
    work_hours_valid, zone_label,
};
use searching::SearchIndex;
pub use searching::{
    FILES_AFTER_IDLE, FilesStep, FilesUnsearched, IndexWork, InsideWork, PersonActivity, PersonFile, PersonLink, PersonMeeting, PersonPeer,
    PersonThread, RereadWork, SearchClock, SearchScope, ServerSearch,
};
pub(crate) use security::Readable;
pub use security::{
    AccountPgp, CardSearch, DEFAULT_CAP, FraudWork, KnownCert, Learn, Learnt, Lock, NO_KEY_TO_ENCRYPT, OwnKey, PEOPLE_DOC, PEOPLE_MAX, PGP_DOC,
    PeopleKeys, PersonKey, PgpCard, Reach, RevocationCheck, SMIME_DOC, ScamMiss, ScamTest, ScamToday, Scheme, Seal, Security, SignedBy,
    SmimeSettings,
};
pub(crate) use writing::Answered;
pub use writing::DraftWork;
use writing::NameCheck;
pub use writing::{AGAIN_FILES_MAX, AGAIN_PEOPLE_MAX, AGAIN_REFUSALS, AgainAsk};
pub use writing::{
    AssistKind, Assistant, Compose, FIND_MAX, Filing, FindIn, Finding, Found, ItemChoice, ItemKind, LlmModels, MailTipsState, NAMES_NOT_FOUND,
    NameChoice, Outcome, Quote, QuotePoint, REPLACE_ALL_MAX, Resolved, Rewrite, RewriteProblem, SAVE_DRAFTS_MAX, SendBlock, SendCheck, Sender,
    UNDO_SEND, Written, find_text_problem, group_entry, mail_tips_recipients,
};
pub use writing::{
    CLOUD_UNSHARES, CloudState, LISTINGS_MAX, LinkAttachment, LinkState, Listed, PATHS_MAX, PasswordReminder, PendingUnshare, new_link_password,
};
pub use writing::{COPY_BY_SERVER, MessageOptions};
pub(crate) use writing::{Eyes, Spot};
pub use writing::{FONT_NAME_MAX, WritingLook, font_name};
pub use writing::{MERGE_REFUSALS, Merge, MergeNow, MergeSummary, MergeWork, UsedField};
pub use writing::{
    NamedSignature, SIGNATURE_HTML_EMPTY, SIGNATURE_HTML_LONG, SIGNATURE_NAME_MAX, SIGNATURE_NAME_TAKEN, SIGNATURE_NEEDS_WORDS,
    SIGNATURE_PICTURES_LARGE, SIGNATURES_FILE_MAX, SIGNATURES_FULL, SIGNATURES_LARGE, SIGNATURES_MAX, SIGNATURES_NOT_KEPT, SIGNATURES_NOT_READ,
    SignatureState, SignatureUse, same_signature_name, signature_from_html, signature_from_text, signature_name,
};
pub use writing::{TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_FILE_MAX, TEMPLATES_MAX, Template, template_title};

/// A mailbox in the folder pane: an account, or a shared mailbox one opens ([`Session::pane_sections`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneSection {
    /// The account's id, or `<account>|<address>` for a shared mailbox.
    pub key: String,
    pub account: String,
    /// A shared mailbox: its top folder's path.
    pub mailbox: Option<String>,
}

/// The most messages open in their own windows at once.
pub const MAX_WINDOWS: usize = 8;

/// The answer of what needs the whole message while only its text is here.
pub const STILL_COMING: &str = "its attachments are still downloading: a moment";

/// The message open in the reading pane (or in a window of its own).
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub key: MessageKey,
    /// Shared, so the pane and windows copy it each frame for nothing (a reply takes its own).
    pub parsed: Option<Arc<Parsed>>,
    pub error: Option<String>,
    /// The messages of its conversation in this list, and those found in the account's other
    /// folders ([`Session::is_elsewhere`]), oldest first.
    pub thread: Vec<MessageKey>,
    /// Who it says it's from doesn't add up: a lookalike of a domain the user deals with,
    /// another address shown in the sender's name, or a known person's name on an address that
    /// isn't theirs (said again each time the sender check is gathered).
    pub warning: Option<quatrelle_model::lookalike::SenderWarning>,
    /// Signed or encrypted (S/MIME), and how that went.
    pub security: Option<Security>,
    /// Only its text is here so far: `parsed` holds that, and the whole message is on its way.
    pub text_first: bool,
    /// Its source as it came, when it isn't kept on this computer (read on the server): held
    /// while it's open, for what needs the whole message ([`HeldSource`]).
    pub held: Option<HeldSource>,
}

/// File for the Replied/Forwarded flags still owed by replies and forwards in the Outbox.
const PENDING_MARKS: &str = "pending-marks.json";

/// A local account with more messages than this keeps the counts it saved when it opens, rather
/// than reading every folder to count them.
const RECOUNT_MAX: u64 = 50_000;

/// Message summaries kept in memory at most, besides the folders on screen. A summary takes about
/// 1.4 KB (its recipients, references and preview): a search of everything or the address book
/// reads every folder, and at 300,000 a 210,000-message Exchange mailbox stayed in memory whole
/// (300 MB) for the rest of the day. A folder read again comes from the cache file in milliseconds.
pub(crate) const CACHE_MESSAGES: usize = 50_000;

/// Body words kept for search at most (bytes): enough for the messages a search looks at again.
const BODY_WORDS_BYTES: usize = 48 << 20;

/// How many command panics [`Session::run`] has caught in this process: none is the only right
/// number, so tests that drive the whole window check it (a caught panic is otherwise only a
/// line in the log).
pub static PANICS_CAUGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What a drop of message files on a folder did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filed {
    pub account: String,
    pub folder: String,
    pub added: usize,
    /// The files that couldn't go in: their names, and why.
    pub failed: Vec<(String, String)>,
}

pub struct Session {
    pub store: Option<Store>,
    pub accounts: Vec<AccountState>,
    /// What the list shows; changed by [`Session::set_view`].
    pub view: View,
    /// Where its list keeps columns of its own ([`Prefs::folder_lists`]).
    list_place: Option<String>,
    pub filter: ListFilter,
    /// The message last opened: it stays in a filtered list (Unread) until another is opened or
    /// the filter or folder changes, as in Outlook — marked read as it opened, it used to vanish
    /// from under the pointer, the reading pane emptied with it.
    pub(crate) filter_keep: Option<MessageKey>,
    /// Mail of other mailboxes whose server wouldn't put it in their own Deleted Items
    /// ([`Op::MoveToDeletedItems`]), until its folder is read again: back where it was, the window
    /// asks whether to delete it for good ([`Session::take_refused_delete`]); not back, it's
    /// forgotten.
    pub(crate) refused_deletes: Vec<MessageKey>,
    /// Those of them found back in their folder, for the window to ask about, once.
    pub(crate) refused_back: Vec<MessageKey>,
    /// Mail moved into another mailbox than its own, by Message-ID (when, the account): its copy
    /// there isn't new mail ([`Session::not_moved_across`]).
    pub(crate) moved_across: std::collections::VecDeque<(i64, String, String)>,
    /// The message list's headings collapsed (View › Expand/Collapse), their mail hidden.
    pub(crate) folded: Folded,
    /// The active search (query text and scope).
    pub search: Option<(String, SearchScope)>,
    /// The search's index is still being built: the results so far are shown while it goes on, a
    /// slice per call, so the window stays responsive.
    pub search_pending: bool,
    /// How much of a call the search's work may take: units, and the window's clock.
    search_pace: searching::Pace,
    /// The messages waiting for a reply, worked out once for a search call and the list it
    /// shows (it walks every folder), forgotten when they're done.
    awaiting_memo: Option<HashSet<MessageKey>>,
    /// What the server found for the search on screen: Exchange's own index answers for the
    /// messages whose body was never downloaded, and those are merged with the local answer the
    /// way Outlook does.
    found: Option<(String, Vec<Summary>)>,
    /// A folder's mail older than what's kept here, read on the server (Cached Exchange Mode's
    /// "more on the server"): the account, the folder, the messages, and whether the server
    /// has more. Held in memory only, shown after the folder's own list.
    pub(crate) older: Option<(String, String, Vec<Summary>, bool)>,
    /// The query (and scope) the server was asked about: once per search, however many slices
    /// the local index takes.
    server_asked: Option<(String, SearchScope)>,
    /// The names of the files of messages the servers found for the search on screen, a line
    /// each ([`Event::FileNames`]).
    server_names: HashMap<MessageKey, String>,
    /// The servers found more for the search on screen than was checked ([`Event::SearchCut`]).
    search_cut: bool,
    /// The Search Folder last opened ([`Session::open_search_folder_name`]: while the search is
    /// still its own).
    pub search_folder: Option<String>,
    /// The search box's query asked of the servers at the user's request (Search the server, at
    /// the end of the results: mail past what's kept here), beyond what `ask_server`
    /// asks on its own.
    pub server_search: Option<ServerSearch>,
    /// Server searches asked so far (each one's id).
    searches: u64,
    /// The recent searches while an account is kept online only (issue #4): in memory only,
    /// since what's searched for can tell what the mail says.
    recent_in_memory: Vec<String>,
    /// Outlook's "Download all": the messages still to bring onto this computer.
    download_all: Option<DownloadAll>,
    /// A folder asked to show more of its older mail than it keeps (`folder.more`), until the
    /// sync it started ends.
    pub showing_more: Option<(String, String)>,
    /// Accounts whose password is to be asked for, one at a time (`NeedsPassword`), and those
    /// already asked while this runs.
    pub ask_password: Vec<String>,
    asked_password: HashSet<String>,
    /// Accounts to offer Microsoft Graph to, Microsoft having refused to take their mail over
    /// SMTP (`MICROSOFT_SMTP_CLOSED`, issue #403), and those offered it while this runs: once.
    pub ask_graph: Vec<String>,
    asked_graph: HashSet<String>,
    /// Accounts whose Outbox is being handed over to the account each became (from, to), until
    /// the network side says it's done ([`Event::OutboxHandedOver`]); kept on disk, so that a
    /// move cut short goes on at the next start. Neither id is given to a new account meanwhile.
    outbox_moves: Vec<(String, String)>,
    /// Other sites a server proposed for an account, one question each (account, site), waiting
    /// for the user's answer (`account.trustDomain`, `account.refuseDomain`).
    pub ask_trust: Vec<(String, String)>,
    /// The (account, site) pairs asked while this runs; one is forgotten when it is allowed or
    /// withdrawn, so a site withdrawn can be asked again.
    pub(crate) asked_trust: HashSet<(String, String)>,
    /// The pairs the user refused while this runs: not asked again until Quatrelle starts again.
    pub(crate) refused_trust: HashSet<(String, String)>,
    /// People's pictures read from their server: contacts' own, and the directory's.
    pub(crate) photos: pim::people::photos::Photos,
    /// The messages on screen, newest first: shared with the folders' cached lists (a message
    /// changed there is copied, this one staying as it was until the list is made again).
    pub list: Vec<Arc<Summary>>,
    /// Conversations over `list` (when [`Prefs::conversations`] is on).
    pub threads: Vec<Thread>,
    /// Where each message of `list` is (built with it).
    pub(crate) nav: mailboxes::ListNav,
    pub selection: Vec<MessageKey>,
    pub focus: Option<MessageKey>,
    /// Where a range of selected messages starts (Shift+click, Shift+Down): it stays put while
    /// `focus`, the other end, moves (issue #26).
    pub anchor: Option<MessageKey>,
    pub reading: Option<Reading>,
    /// The message in the reading pane to be scrolled (issue #414), for the window to do: which,
    /// and how many steps of a few lines and how many pages down (up, when less than 0).
    pub reading_scroll: Option<(MessageKey, i32, i32)>,
    /// Messages opened in their own windows (double-click), oldest first.
    pub windows: Vec<Reading>,
    /// What's kept of the windows: the one acting, each one's message and zoom ([`Session::enter_window`]).
    pub(crate) own_windows: opening::OwnWindows,
    /// What the user has chosen and reads, put aside while a command acts on messages it names
    /// ([`Session::on_named`]): what's taken off the list meanwhile shows no other.
    pub(crate) named: Vec<opening::Chosen>,
    /// The message selected, when it was chosen by itself and not by its row ([`Session::acted_on`]).
    pub(crate) chosen_alone: Option<MessageKey>,
    /// The message selected, when it was its row's own until a newer one joined its conversation:
    /// it still stands for the row ([`Session::acted_on`]).
    pub(crate) row_grown: Option<MessageKey>,
    /// Those selected among several that a newer message joined since, each by the key its row has now
    /// ([`Session::own_keys`]).
    pub(crate) rows_grown: HashMap<MessageKey, opening::GrownRow>,
    /// Messages' sources, each shown in a window of its own (issue #27), oldest first.
    pub sources: Vec<SourceView>,
    /// Messages read apart from the folders (an email attached, a message file), each in a window
    /// of its own, oldest first.
    pub loose: Vec<opening::Loose>,
    /// Message files opened so far: each one's key is numbered.
    loose_files: u32,
    /// The message being written that commands act on (`compose.*`).
    /// Run by a window, which reads the mail into the address book a slice a frame: nothing run
    /// between its frames reads a mailbox whole. A command run with no window (the CLI's) does.
    pub interactive: bool,
    pub compose: Option<Compose>,
    /// Other messages being written, each in a window of its own (Outlook keeps every one
    /// open): starting another sets the current one aside here rather than losing it.
    /// [`Session::activate_compose`] brings one back to act on.
    pub composes: Vec<Compose>,
    /// Messages closed or discarded while they were being sent, kept out of sight until word of
    /// the send comes: one that isn't sent after all opens again, being in neither Drafts nor
    /// the Outbox, and each counts as still being sent when Quatrelle closes (64 at most).
    pub(crate) sent_away: Vec<Compose>,
    /// Messages sent and kept back a few seconds, for their Send to be undone: still being
    /// written, only out of sight (`writing/sending/held.rs`).
    pub(crate) held_sends: Vec<Compose>,
    /// The accounts whose outgoing server said, since Quatrelle opened, that it offers no
    /// delivery receipts ([`Event::NoReceipts`]).
    pub(crate) no_receipts: HashSet<String>,
    /// The delivery reports shown, and the message sent each is about ([`AboutSent`]).
    pub(crate) reported: Vec<(MessageKey, AboutSent)>,
    /// The sent messages shown, and what became of them ([`Tracking`]).
    pub(crate) tracks: opening::Tracks,
    /// Replies written in the reading pane and left for another message, as Outlook leaves them:
    /// kept in Drafts, and back in the pane when their message is read again (oldest first).
    pub set_aside: Vec<Compose>,
    /// The messages a reply waits for, in Drafts or set aside, by `Message-ID`
    /// ([`Session::has_draft_reply`]).
    pub(crate) drafted: HashSet<String>,
    /// The messages a forward waits for, by place ([`Summary::forward_of`]).
    pub(crate) forwarded: HashSet<MessageKey>,
    /// The words the original's header is written with under a reply, in the interface's
    /// language (the app sets them; English without it).
    pub quote_words: mime::QuoteWords,
    /// The words of the copies kept in Sync Issues › Conflicts, in the interface's language (the
    /// app sets them; English without it).
    pub conflict_words: pim::ConflictWords,
    /// The interface's language, for what the language model writes for the user to read (a
    /// summary): its own name and code, `Français (fr)` (the app sets it; English without it).
    pub assistant_language: String,
    pub prefs: Prefs,
    pub clock: Clock,
    pub notices: Vec<Notice>,
    /// The accounts whose last draft save was one made on its own (issue #327): where that
    /// draft went ([`Event::DraftNotice`]) isn't said, as the message says it was saved.
    pub(crate) quiet_saves: HashSet<String>,
    /// The accounts whose certificate or OpenPGP key is being imported or made: the draft of a
    /// message to be encrypted waits for it, saved in a moment, never as it is meanwhile.
    pub(crate) keys_coming: HashSet<String>,
    /// How many drafts came back unsaved ([`Event::DraftReturned`]): a close under way stops on
    /// one, so that the message opened again isn't closed with the window.
    pub drafts_returned: u64,
    /// The copies of messages saved on their own, built on the window's lane
    /// ([`Session::take_draft_work`]).
    pub(crate) draft_builds: writing::DraftBuilds,
    /// The mail merges being written, and those on their way.
    pub(crate) merges: writing::Merges,
    /// Message files put into folders, for the window to say: what each drop did, taken as said
    /// ([`Session::take_filed`]).
    pub filed: Vec<Filed>,
    /// A message file the network layer read (an Outlook `.msg`) to show, as `file.open` answers
    /// one it reads itself; taken as shown.
    pub opened_file: Option<CmdResult>,
    /// What the last changes can be put back to, newest last (Undo, Ctrl+Z).
    pub undo: Vec<Undo>,
    /// Messages on their way into or out of the Archives account: out of the list until the
    /// network layer says how it went.
    pub(crate) leaving: HashMap<MessageKey, mailboxes::Leaving>,
    /// Bumped whenever `list` changes.
    pub revision: u64,
    /// Bumped whenever a calendar or address book changes.
    pub pim_revision: u64,
    /// Messages waiting in the Outbox, per account (oldest first).
    pub outbox: Vec<(String, OutboxItem)>,
    /// Held-back Outbox messages already asked to be sent when their time came.
    flushed: BTreeSet<u64>,
    /// Accounts whose server has been asked for its rules since it connected (once is enough).
    rules_asked: std::collections::BTreeSet<String>,
    /// Accounts whose rules were read on coming online: a look for new mail (every half minute)
    /// goes back to Syncing and then Online without reading them again.
    rules_online: std::collections::BTreeSet<String>,
    /// Archiving by age: what is being looked through, offered and run, per account.
    age: mailboxes::AgeState,
    /// Exchange's archive policy: the server's tags, those of the messages opened (`mailboxes/archive/policy.rs`).
    policy: mailboxes::PolicyState,
    /// The public folders each Exchange account's sync was last told to follow
    /// ([`Session::follow_public_favorites`]).
    followed_public: HashMap<String, Vec<String>>,
    /// The last reason each account's server gave for refusing its rules that was told this
    /// session: the same one isn't told again on every try.
    rules_refused_told: HashMap<String, String>,
    /// The changes to each account's own rules its server hasn't answered for good, and what it
    /// had before them ([`Session::send_own_rules`]).
    rules_unsent: HashMap<String, organize::Unsent>,
    /// What the rules run here have under way: mail waiting for its text, what they sent.
    rules_work: organize::RulesWork,
    /// The number of the last change to a server's rules, of any account.
    pub(crate) rule_changes: u64,
    /// The DAV (calendar/contacts/tasks) sync errors already told this session, per account:
    /// the same error isn't noticed again on every sync. Bounded: past 32 per account, the oldest
    /// fall out.
    dav_errors_said: HashMap<String, std::collections::VecDeque<String>>,
    /// The Exchange accounts whose last read of the rules said Outlook keeps its own copy of
    /// them (issue #214): a change of them is asked about first.
    outlook_rules_copy: HashSet<String>,
    /// Invitations whose answer the server refused once (account, UID), in memory only: sent
    /// again at the next sync before the refusal counts ([`Session::drop_refused_answers`]).
    refused_once: HashSet<(String, String)>,
    jobs: Vec<Job>,
    pub(crate) cache: HashMap<(String, String), FolderState<Arc<Summary>>>,
    /// The cached folders, the least recently used first.
    pub(crate) cache_order: Vec<(String, String)>,
    /// Flag and category changes sent for a server account's mail, their echo still to come (`mailboxes/echo.rs`).
    pub(crate) echoes: mailboxes::Echoes,
    /// The messages marked here as mentioning the account, the last few: made again when the
    /// network side writes their folder's list over the mark (`listing/mentions.rs`).
    pub(crate) mentions_kept: Vec<MessageKey>,
    /// Each folder's counts (unread, total) as the pool last reported them: a report with the
    /// same is no news, and what was counted here since (mail read, moved) stands.
    pub(crate) reported_counts: HashMap<(String, String), (u32, u32)>,
    /// Folders synced since their count was last reported: the next report is news, whatever it
    /// says (a mark undone on another device, refused by the server).
    pub(crate) counts_stale: HashSet<(String, String)>,
    /// Accounts whose other people's appointments are set aside (`pim/parking.rs`), and since
    /// when the calendar isn't shown.
    parked: HashSet<String>,
    away_from_calendar: Option<i64>,
    /// Other people's calendars read again while theirs were set aside, by account: what was read wins over what was set aside.
    read_aside: HashMap<String, HashSet<String>>,
    /// Appointments' files on their way from the server, and those written to be opened (R25).
    pub(crate) files_coming: pim::FilesComing,
    /// Accounts whose appointments brought back are still in their set-aside document, the
    /// calendar not saved with them since: the worker reads them there, and the document is
    /// emptied once the calendar is saved (`pim/parking.rs`).
    aside_on_disk: HashSet<String>,
    /// Accounts whose import's contacts, calendar items, notes and tasks are among the account's in memory, and
    /// in the import's own document still ([`quatrelle_model::IMPORT_PIM_DOC`]): it goes once the account's is
    /// saved with them.
    import_taken: HashSet<String>,
    /// Previews worked out from sources for list rows that came without one
    /// ([`Session::fill_previews`]).
    previews: HashMap<MessageKey, Preview>,
    /// The rows whose sources are being read for their previews (on a lane of their own).
    previews_pending: HashSet<MessageKey>,
    /// Flags owed to originals, keyed by the Outbox id of the reply or forward that earns them:
    /// set when the server accepts that message. Saved to disk so a restart keeps them.
    pending_marks: BTreeMap<u64, (MessageKey, Flag, bool)>,
    /// The messages sent or discarded whose saves may still come into Drafts (account, the
    /// `Message-ID` their copies go by): a copy of one listed there goes. Saved to disk, so a
    /// draft kept offline and filed after a restart goes too.
    pub(crate) drafts_done: Vec<(String, String)>,
    /// Those of these copies the server wouldn't take out of Drafts: left there, not asked for again while
    /// Quatrelle runs.
    drafts_kept_there: Vec<MessageKey>,
    /// Mail sent with a follow-up flag, waiting for its copy in Sent, then for a reply.
    pub(crate) reply_watches: Vec<quatrelle_model::organize::sent_follow_up::ReplyWatch>,
    /// The follow-up flag each draft goes with, by the Message-ID its copies share.
    pub(crate) draft_follow_ups: Vec<quatrelle_model::organize::sent_follow_up::DraftFollowUp>,
    /// Summaries kept cached at most ([`CACHE_MESSAGES`]; tests make it small).
    pub(crate) cache_limit: usize,
    /// Where the To-Do List's and the reminders' look through the folders kept on disk left
    /// off, on the web (no threads): round-robin, a few folders a call
    /// ([`pim::tasks::todo::TODO_DISK_SCAN`]).
    #[cfg(target_arch = "wasm32")]
    pub(crate) todo_scan: std::sync::atomic::AtomicUsize,
    /// The flagged or reminded messages of the folders read from the cache on disk for the
    /// To-Do List and the reminders, so a folder not opened this session is seen too, in
    /// time: filled off the interface thread, bounded, re-read when a change touches the
    /// folder ([`Session::disk_folder_changed`]).
    pub(crate) disk_lists: std::sync::Arc<std::sync::Mutex<DiskScan>>,
    /// The looks for tasks' messages through the folders' lists on the disk, on the window's
    /// lane ([`Session::take_link_work`]).
    pub(crate) link_look: LinkLook,
    /// The open message's conversation in other folders (`mailboxes/nav/elsewhere.rs`).
    pub(crate) elsewhere: mailboxes::Elsewhere,
    /// Each account's calendar groups as a move made here left them, and when: a read of the
    /// server still showing the order before the move is set aside until the move lands, or a
    /// while has passed ([`Session::take_calendar_groups`]).
    pub(crate) group_order_waiting: HashMap<String, (Vec<String>, i64)>,
    /// Counts the changes that can alter what the To-Do List and the reminders read (the
    /// content commands, the ops and events that touch mail): the interface rebuilds them only
    /// when it changed, not at every image or every status line.
    pub(crate) mail_stamp: u64,
    /// See [`Session::stamp`].
    moves: u64,
    /// The My Tasks pane's lists, computed for the mail stamp they were computed at: rebuilt
    /// only when accounts or folders changed, not at every call.
    pub(crate) task_lists_memo: std::sync::Mutex<Option<(u64, Vec<pim::TaskList>)>>,
    /// The address book by address (lower case), for the PIM revision it was built at: looked up
    /// in, not searched card by card at every image.
    pub(crate) people_index: std::sync::Mutex<Option<(u64, HashMap<String, pim::Person>)>>,
    /// Folders' lists read from the cache on disk, the messages read, and the pages of lists read
    /// alone ([`Session::lists_read`], [`Session::pages_read`]).
    lists_read: (u64, u64, u64),
    /// The address book (recipient suggestions, Select Names, the Focused Inbox): kept on disk,
    /// and only the mail new in a folder read into it (see `session/mailboxes/contacts.rs`).
    contacts: Contacts,
    /// What addresses stand for: each account's rooms, from its room lists (`mailboxes/people.rs`).
    pub(crate) people: mailboxes::People,
    /// The sender check ([`Session::keep_senders`]), gathered again when what it's made of changes.
    pub(crate) senders: Option<opening::Senders>,
    /// Mail that arrived before who the user knows could be told, for Junk Email's level
    /// (`organize/junk/level.rs`).
    junk_arriving: organize::junk::JunkArriving,
    /// S/MIME: each account's settings, the roots trusted for email, decrypted messages (in
    /// memory only: the MIME entity inside, and whether it was authenticated), the ones being
    /// decrypted and why others couldn't be, and messages waiting to be signed or encrypted.
    smime: HashMap<String, SmimeSettings>,
    trust_roots: Vec<Vec<u8>>,
    opened: security::Opened,
    /// The messages being decrypted, each with its asking's number.
    opening: HashMap<MessageKey, u64>,
    decrypt_errors: HashMap<MessageKey, String>,
    protecting: HashMap<u64, security::Protecting>,
    revocation: security::Revocations,
    cards: security::CardSearch,
    /// OpenPGP: each account's own keys.
    pgp: security::PgpState,
    /// The scam check: the language model reads external mail as it arrives.
    scam: security::ScamState,
    /// The rule watch: auditing the rules the accounts' servers keep.
    watch: security::WatchState,
    /// The fraud watch: bank account numbers in mail, messages vanishing on their own.
    fraud: security::FraudState,
    /// The highest UID seen per Inbox, so only mail that arrives later is announced.
    pub(crate) seen_uid: HashMap<(String, String), u32>,
    /// Subjects changed here whose copy is awaited or followed (IMAP, JMAP; upstream 8b0e7fa).
    pub(crate) subjects: changing::Subjects,
    /// New mail to announce (desktop notifications), oldest first.
    pub new_mail: Vec<Summary>,
    /// New mail still unread, for the envelope in the notification area.
    pub(crate) envelope: mailboxes::Envelope,
    /// Inbox rules, run on mail as it arrives (`rules.json`).
    pub rules: Vec<quatrelle_model::organize::Rule>,
    /// The rules the accounts' servers run that Quatrelle didn't make (Outlook's own, the
    /// server's web page, a Sieve script): listed, never changed from here. Read when an account
    /// connects, and after every change of ours.
    pub foreign_rules: Vec<quatrelle_model::organize::ForeignRule>,
    /// The IMAP accounts whose rules on the server don't run, as the last read of their Sieve
    /// scripts said (issue #243): another program made its own script the one that runs. They
    /// run again when asked (`rules.server.resume`), never on their own.
    pub rules_not_running: BTreeSet<String>,
    /// Snoozed messages and when they come back (`snoozes.json`).
    pub snoozes: Vec<quatrelle_model::organize::Snooze>,
    /// What the meeting mail Quatrelle writes says, in the window's language (issue #235).
    pub mail_words: invite::MailWords,
    /// The day the interface's language starts its weeks on (0 Monday … 6 Sunday), as the window
    /// says it each frame: the first day of the week when none is chosen.
    pub language_first_day: u8,
    /// The Other tab of a Focused/Other Inbox is showing.
    pub focus_other: bool,
    /// Pictures from the web, by address: downloaded only after the user asked.
    pub pictures: HashMap<String, Picture>,
    /// Messages whose pictures the user asked to see this time.
    pictures_for: BTreeSet<MessageKey>,
    /// Server settings looked up per address (lower case): `None` while looking.
    pub discovered: HashMap<String, Option<(Option<AccountConfig>, String)>>,
    /// The addresses whose settings were found through DNS records nothing vouches for
    /// (`Event::Discovered::unverified`): see `found_unconfirmed`.
    pub discovered_unverified: BTreeSet<String>,
    /// What a Kerberos sign-in would need, looked up per address (lower case) by
    /// `account.findKdcs` (`Event::KdcsProposed`): the realm proposed and the controllers, or
    /// none when no candidate took `Negotiate`. The latest `KDCS_PROPOSALS_MAX` addresses,
    /// oldest first; and how many lookups were asked, each one's number.
    pub kdcs_proposals: std::collections::VecDeque<(String, Option<quatrelle_model::addr::kerberos::KerberosProposal>)>,
    kdcs_asked: u64,
    /// The sign-in pages looked for as an account is set up (`account.findSignInPage`).
    pages: accounts::Pages,
    /// The latest check of an account's settings (Connect and Save in its windows), and the
    /// number the last one was asked with.
    account_check: Option<accounts::AccountCheck>,
    checks: u64,
    /// Accounts waiting for a data file to come in before they connect (their start).
    held: HashMap<String, Job>,
    /// The data files being imported, by account, and the imports left unfinished (read from
    /// their journals when the session opens; never started again by themselves).
    pub importing: HashMap<String, ImportState>,
    pub unfinished_imports: HashMap<String, UnfinishedImport>,
    /// Accounts whose data file has changed since their import began: the interface asks whether
    /// to bring in what is new (`account.resumeImport` with `allowChanged`).
    pub ask_import: Vec<String>,
    /// The account whose data file is being compacted (Compact Now), how far it has come, and
    /// the last one compacted here with its size before and after.
    pub compacting: Option<String>,
    pub compact_phase: CompactPhase,
    pub compacted: Option<Compacted>,
    /// Folder Size: each of an account's folders' sizes here and on its server.
    pub sizes: Option<FolderSizes>,
    /// Recover deleted items: the window listing what the server keeps of an account's deletions.
    pub recovering: Option<Recovering>,
    /// A folder's permissions on its Exchange server, as last read (`shared_mailboxes/permissions.rs`).
    pub permissions: Option<PermissionsView>,
    /// An Exchange mailbox's delegates, as last read (`shared_mailboxes/delegates.rs`).
    pub delegates: Option<DelegatesView>,
    /// Meeting messages received for someone else (`invite/exchange/for_someone.rs`).
    pub(crate) for_others: invite::ForOthers,
    /// The servers that said they don't share, since the program started: the account, the host,
    /// and whether it's of address books.
    pub(crate) unshared: std::collections::HashSet<(String, String, bool)>,
    /// The calendars shared with an account's owner that wait for their answer, while their window is open.
    pub invitations: Option<InvitationsView>,
    /// An IMAP server's folders and which are subscribed to (`folder_edits/subscriptions.rs`).
    pub subscriptions: Option<SubscriptionsView>,
    /// The work the engine drives itself, for Send / Receive › Show progress: folder copies on
    /// their way (`accounts/work.rs`).
    pub(crate) work: accounts::Work,
    /// What the language model was last asked about the message being read.
    pub assistant: Option<Assistant>,
    /// The models the language model's server offers (File › Options › Assistant).
    pub llm_models: Option<LlmModels>,
    /// OAuth providers this copy can sign in with (set by the app).
    pub oauth_available: Vec<String>,
    /// Running portable (set by the app): everything is kept beside it, passwords only in memory.
    pub portable: bool,
    /// Only JMAP accounts can be added (the browser, which can't open IMAP or SMTP connections).
    pub jmap_only: bool,
    /// The fonts PDFs embed (regular, bold): the system's, set by the app.
    pub print_fonts: Option<(std::sync::Arc<Vec<u8>>, Option<std::sync::Arc<Vec<u8>>>)>,
    /// The fonts a PDF draws what those don't have with, as the window does (upstream issue #291).
    pub print_fallbacks: Vec<std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>>,
    /// The typefaces messages are written in that this computer has (set by the app).
    pub print_typefaces: Vec<crate::PrintTypeface>,
    /// What makes a picture's bytes dots on paper (set by the app, which reads pictures): with none,
    /// a message's pictures print as their descriptions.
    pub print_pictures: Option<crate::PrintPicture>,
    /// Messages asked to be saved as PDFs that wait for the window to make them, oldest first; the
    /// number of the last one, and of the one the command run last asked for.
    pub pdfs_asked: Vec<crate::PdfAsked>,
    pub(crate) pdf_number: u64,
    pub pdf_asked: Option<u64>,
    /// Messages asked to be saved as Outlook message files.
    pub msgs: crate::MsgSaves,
    /// The paper PDFs are laid out on: the system's default, else its region's (set by the
    /// window as it makes its first PDF; A4 until then, and in the CLI).
    pub print_paper: quatrelle_print::Paper,
    /// Pages to show in the browser (OAuth sign-in), oldest first.
    pub open_urls: Vec<String>,
    /// The account the command running names (its `account`): whose copy of an event it acts on,
    /// when two of the user's accounts each have one (upstream #429; [`Session::find_event`]).
    pub(crate) event_account: Option<String>,
    /// The calendar the command running names (its `calendar`, an id or a name): whose copy of an
    /// event it acts on, when the user's and a colleague's both have one ([`Session::find_event`]).
    pub(crate) event_calendar: Option<String>,
    /// Mail come into an Inbox that may be a meeting's (its header says so, or leaves it open), to
    /// look at for its invitation once its source is here (bounded: `invite/arrival.rs`).
    pub(crate) arrived_invites: std::collections::VecDeque<MessageKey>,
    /// How many of them are looked at in a pass, and how many wait at most (the tests make them
    /// smaller).
    pub(crate) arrival_bounds: invite::ArrivalBounds,
    /// Invitations waiting for a sync of their account's calendars (not found yet, or on a server
    /// that may have put the meeting there itself), put there after it.
    pub(crate) waiting_calendars: Vec<MessageKey>,
    /// A vote on its way: the message and the choice.
    pub vote_sending: Option<(MessageKey, String)>,
    /// Each account's calendars and address books.
    pub pim: HashMap<String, quatrelle_model::pim::Pim>,
    /// The accounts whose calendars and contacts couldn't be read: never saved over.
    pub(crate) pim_unread: HashSet<String>,
    /// How many people were copied out of the address books ([`Session::find_person`]; debug
    /// stats): what's drawn each frame borrows them instead ([`Session::person_ref`]).
    pub(crate) person_copies: std::sync::atomic::AtomicU64,
    /// How many tasks were copied out of the accounts ([`Session::find_task`]; debug stats):
    /// what's drawn each frame borrows them instead ([`Session::task_ref`]).
    pub(crate) task_copies: std::sync::atomic::AtomicU64,
    /// The documents (`rules.json`, `snoozes.json`, `pending-marks.json`) that couldn't be read
    /// at start: never saved over with what's shown or kept in their place.
    pub(crate) docs_unread: HashSet<&'static str>,
    /// The person's templates, as kept (upstream issue #327): shared with the window, which lists
    /// them in each message's ribbon, without a copy a frame.
    pub(crate) templates: Arc<Vec<Template>>,
    /// The named signatures, as kept, for every account.
    pub(crate) signatures: Arc<Vec<NamedSignature>>,
    /// Why the list of accounts couldn't be read: while set, it is never saved.
    pub accounts_unread: Option<String>,
    /// Webex's sign-in and the meetings on their way.
    pub webex: pim::WebexState,
    /// Each account's Nextcloud server: its sign-in and what it offers.
    pub nextcloud: pim::NextcloudState,
    /// The Talk meetings on their way, made, changed and being deleted.
    pub talk: pim::TalkState,
    pub cloud: CloudState,
    pub teams: pim::TeamsState,
    /// Talk's conversations (the Talk module).
    pub talk_chats: pim::TalkChats,
    /// Webex's spaces and messages (the Webex module).
    pub webex_chats: pim::WebexChats,
    pub teams_meetings: pim::TeamsMeetingsState,
    /// The sample's made-up Talk and Teams, which answer their jobs here ([`crate::sample::give_chats`]).
    pub(crate) sample_chats: Option<Box<crate::sample::chats::SampleChats>>,
    /// The rooms each account offers for meetings, once asked for (Outlook's Room Finder).
    pub rooms: HashMap<String, scheduling::Fetched<scheduling::RoomFinder>>,
    /// When people and rooms are busy, by (account, address, from, to), once asked for (the
    /// Scheduling Assistant's free/busy).
    pub free_busy: HashMap<(String, String, i64, i64), scheduling::Fetched<quatrelle_model::scheduling::Availability>>,
    /// When each free/busy on its way was asked for (an answer long awaited is said late).
    pub(crate) free_busy_asked: HashMap<(String, String, i64, i64), i64>,
    /// What the server said about each message being written's recipients (Outlook's MailTips),
    /// by message id, once asked for.
    pub mail_tips: HashMap<u64, MailTipsState>,
    /// The number of the last MailTips question, so an answer to an older one is let go.
    pub(crate) mail_tips_ask: u64,
    /// The mailboxes' work time being kept in step with the one set here.
    pub(crate) work_sync: pim::WorkSync,
    /// Mail, Calendar or People.
    pub module: pim::Module,
    pub cal_mode: pim::CalMode,
    /// The local day the calendar shows (`None`: today).
    pub cal_day: Option<i64>,
    index: Option<SearchIndex>,
    /// The index of the summaries alone (no word of a message read), for the queries they answer.
    summary_index: Option<SearchIndex>,
    /// How many times a message was shown in the reading pane ([`Session::messages_shown`]).
    shown: u64,
    /// The open message's body, when it's got ready on another thread.
    pub(crate) body: opening::BodyLane,
    /// Local accounts' marks waiting to be written, when that's done on another thread.
    pub(crate) marks: changing::LocalMarks,
    /// The message in the reading pane to mark read, and when (`ReadInPane::Shown` with a wait).
    read_due: Option<(MessageKey, i64)>,
    /// The message to mark read once another is chosen (`ReadInPane::Left`).
    read_on_leave: Option<MessageKey>,
    /// Each downloaded message's words for search (its text and attachment names), read from
    /// the cache once: the index is rebuilt whenever mail changes, and parsing every message
    /// again each time made typing in the search box hang.
    body_words: HashMap<MessageKey, searching::BodyWords>,
    /// Their size, kept under [`BODY_WORDS_BYTES`].
    body_words_bytes: usize,
    /// What the files attached say, read for search (`searching/inside.rs`).
    files: searching::FilesReading,
    registry: Arc<Registry>,
    next_id: u64,
    seed: u64,
    /// The commit this build was made from (release builds: `QUATRELLE_BUILD_SHA`), for
    /// telling its test build from a later one of the same version.
    pub build_sha: Option<String>,
    /// File › About's update check.
    pub update: UpdateCheck,
    /// File › About's check offers releases only, never a test build (the stable channel).
    pub updates_stable_only: bool,
}

const ACCOUNT_COLORS: u8 = 8;

impl Session {
    pub fn registry(&self) -> Arc<Registry> {
        self.registry.clone()
    }

    /// Counts the changes made to what the To-Do List and the reminders read (commands, ops,
    /// events): the interface rebuilds them only when this changed, not at every image.
    pub fn mail_stamp(&self) -> u64 {
        self.mail_stamp
    }

    /// Counts what the session was told and asked to do (events, commands), and the clock's seconds: what
    /// was worked out of it holds while this is the same.
    pub fn stamp(&self) -> (u64, i64) {
        (self.moves, self.clock.now)
    }

    /// Something of the session may have changed ([`Session::stamp`]).
    pub(crate) fn stir(&mut self) {
        self.moves = self.moves.wrapping_add(1);
    }

    /// Run a command by id. Disabled commands fail with [`CmdError::Disabled`]. A panic inside a
    /// command is caught and reported as an error rather than taking the app down.
    pub fn run(&mut self, id: &str, params: &Value) -> CmdResult {
        self.stir();
        // The messages it acts on named (issue #255), from the list shown, as a click could: it
        // acts on them, and what's selected and read stays.
        if let Some(spec) = self.registry.get(id)
            && spec.on_selection
            && let Some(keys) = params.get("keys").and_then(Value::as_array)
        {
            let keys: Vec<MessageKey> = keys.iter().filter_map(Value::as_str).filter_map(MessageKey::from_id).collect();
            if keys.is_empty() || keys.iter().any(|k| self.index_of(k).is_none()) {
                return Err(CmdError::Params("`keys`: messages in the list shown (its folder opened first: folder.open)".into()));
            }
            return self.on_named(keys, |s| s.run_on_selection(id, params));
        }
        self.run_on_selection(id, params)
    }

    /// [`Session::run`], the messages it acts on selected.
    fn run_on_selection(&mut self, id: &str, params: &Value) -> CmdResult {
        // Only a command that can change the mail or the tasks moves the stamp the To-Do List
        // and the reminders are memoized on: selecting, looking and searching leave it alone.
        if crate::cmd::changes_mail(id) {
            self.mail_stamp = self.mail_stamp.wrapping_add(1);
        }
        let put_aside = self.named.len();
        let reg = self.registry.clone();
        let spec = reg.get(id).ok_or_else(|| CmdError::Unknown(id.to_string()))?;
        // What the command acts on is the message as shown: its body, still being got ready on
        // another thread, is got ready here first (moving about the list doesn't wait for it).
        if !crate::cmd::leaves_body_waiting(id) && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.finish_pending_body())).is_err() {
            log::error!("the open message couldn't be shown");
            PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        // So are the marks of local accounts still being written on another thread, before
        // anything else reads or writes the lists.
        if !crate::cmd::leaves_marks_waiting(id) {
            self.finish_local_marks();
        }
        if let Some(why) = (spec.enabled)(self) {
            return Err(CmdError::Disabled(why.to_string()));
        }
        let run = spec.run;
        let params = self.folders_as_kept(params);
        // What the views set, before: a change the command makes is the view shown's.
        let marks = (!crate::cmd::manages_views(id)).then(|| self.view_marks());
        // An event's copy in the account the command names (its `account`), for what it does; a
        // command it runs keeps it, unless it names its own.
        let named = params.get("account").and_then(Value::as_str).map(str::to_string).or_else(|| self.event_account.clone());
        let was = std::mem::replace(&mut self.event_account, named);
        let calendar = params
            .get("calendar")
            .and_then(Value::as_str)
            .filter(|c| !c.trim().is_empty())
            .map(str::to_string)
            .or_else(|| self.event_calendar.clone());
        let was_in = std::mem::replace(&mut self.event_calendar, calendar);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.bring_back_named(id, &params);
            run(self, &params)
        }));
        self.event_account = was;
        self.event_calendar = was_in;
        match result {
            Ok(r) => {
                if let Some(marks) = marks
                    && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.keep_views(marks))).is_err()
                {
                    log::error!("what {id} changed couldn't be kept in the view shown");
                    PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                r
            }
            Err(_) => {
                log::error!("command {id} panicked");
                PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.refresh_list();
                self.give_back_to(put_aside);
                Err(CmdError::Failed(format!("{id} failed unexpectedly")))
            }
        }
    }

    /// Jobs for the network layer, oldest first.
    pub fn take_jobs(&mut self) -> Vec<Job> {
        self.update_calendar_reading();
        self.step_age_scans();
        // What a server said about a message no longer being written goes with it (closed without
        // being kept, or set aside too long ago): only the current message and the ones still at
        // hand keep theirs.
        self.mail_tips.retain(|id, _| {
            self.compose.as_ref().is_some_and(|c| c.id == *id)
                || self.composes.iter().chain(&self.held_sends).any(|c| c.id == *id)
                || self.set_aside.iter().any(|c| c.id == *id)
        });
        let jobs = std::mem::take(&mut self.jobs);
        self.sample_answers(jobs)
    }

    /// The jobs asked for since they were last taken.
    pub(crate) fn jobs_asked(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.jobs)
    }

    pub fn push_job(&mut self, job: Job) {
        self.jobs.push(job);
    }

    pub fn set_clock(&mut self, now: i64, offset: i32) {
        self.clock = Clock::new(now, offset).in_zone(self.clock.zone).weeks_from(u32::from(self.first_day()));
    }

    /// The local time zone, by the name the system gives (`Europe/Berlin`): times then show
    /// with the offset of their own date. One it doesn't know, or that doesn't fit the clock's
    /// offset now, leaves today's offset for all dates.
    pub fn set_zone(&mut self, name: Option<&str>) {
        let (now, offset) = (self.clock.now, i64::from(self.clock.offset));
        self.clock.zone = name.and_then(quatrelle_model::zone::Zone::named).filter(|z| z.offset_at(now) == offset);
    }

    pub(crate) fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// A fresh `Content-ID` for a picture placed in a message.
    pub fn new_cid(&mut self) -> String {
        format!("{:016x}@quatrelle", self.random())
    }

    /// Add `bits` from the system's randomness to what Message-IDs are made from (a front end
    /// whose platform gives Rust none, as the browser).
    pub fn mix_random(&mut self, bits: u64) {
        self.seed ^= bits;
        if self.seed == 0 {
            self.seed = 0x9E37_79B9_7F4A_7C15;
        }
    }

    /// The ids of the mentions of a message going out, drawn from the session's randomness.
    pub(crate) fn mention_ids(&mut self) -> mime::rich::mention::MentionIds {
        mime::rich::mention::MentionIds::new([self.random(), self.random()])
    }

    pub(crate) fn random(&mut self) -> u64 {
        // xorshift64*: unique Message-IDs, not cryptography.
        let mut x = self.seed.max(1);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// Bits this run of Quatrelle draws at random (the system's, which hash maps are keyed with): the
/// clock alone, in seconds, gave two sessions started in the same second the same Message-IDs,
/// and a mail service that has seen one drops the other message as a copy. Where the system
/// gives Rust none (the browser), the front end adds its own ([`Session::mix_random`]).
/// Adapted from 77d1aac3.
fn process_random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(0x5DEE_CE66_D1CE_4E5B);
    h.finish()
}

/// Where a move goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveTarget {
    Role(FolderRole),
    Folder(String),
}

/// `{"key": "a1:7:42:INBOX"}` or `{"account":…,"folder":…,"validity":…,"uid":…}`.
pub fn parse_key(v: &Value) -> Option<MessageKey> {
    if let Some(s) = v.get("key").and_then(Value::as_str) {
        return MessageKey::from_id(s);
    }
    serde_json::from_value::<MessageKey>(v.clone()).ok().filter(|k| !k.account.is_empty())
}

/// What a follow-up date is kept under ([`Summary::follow_up_id`]).
fn follow_up_id(m: &Summary) -> String {
    m.follow_up_id()
}

/// The key a flagged message's reminder is answered under: by its Message-ID, so moving the
/// message to another folder doesn't make it ring again, and with the reminder's time, so a
/// reminder set anew — here or on the server, as Outlook does — rings again instead of finding
/// the answer given to the old one (and the old answers go with the years, as the key ends in
/// a time).
pub(crate) fn mail_reminder_key(account: &str, m: &Summary, reminder: i64) -> String {
    format!("{account}|mail|{}|{reminder}", m.follow_up_id())
}

/// Take off every answer given to a flagged message's reminders, whatever time they were for:
/// the reminder changed or the flag went, and the next one is to ring.
pub(crate) fn forget_mail_reminder_answers(prefs: &mut Prefs, account: &str, id: &str) {
    let prefix = format!("{account}|mail|{id}|");
    prefs.reminders.retain(|k, _| !k.starts_with(&prefix));
}
