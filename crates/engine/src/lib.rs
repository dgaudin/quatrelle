// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle engine: the session and its commands.
//!
//! **Everything is a command.** Each user-visible action is a [`CommandSpec`] with a stable id
//! (`mail.reply`, `folder.open`), a label, its place in the UI, a default shortcut, a params
//! description and a `run` function. The toolbar, menus, shortcuts, the CLI and agents all call
//! [`Session::run`].
//!
//! **Sans-I/O.** The session reads the local cache ([`Store`]) but never touches the network: it
//! queues [`Job`]s ([`Session::take_jobs`]) and applies the [`Event`]s that come back
//! ([`Session::apply`]). The desktop app connects the two to `quatrelle-net`'s worker pool; tests
//! script the events directly.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod agents;
pub mod cmd;
mod notice;
pub mod sample;
mod session;

use std::collections::HashMap;

use serde_json::Value;

pub use notice::{Notice, RefusedAnswer, fill};
pub use quatrelle_mime as mime;
pub use quatrelle_model as model;
pub use quatrelle_pgp as pgp;
pub use quatrelle_print as print;
/// The paper PDFs are laid out on ([`Session::print_paper`]).
pub use quatrelle_print::Paper;
pub use quatrelle_smime as smime;
pub use quatrelle_store as store;
pub use session::{
    ACCOUNTS_UNREAD, ADDED_COLUMNS, ARCHIVE_READ_ONLY, ARRANGE_HEADINGS, AccountCheck, AccountPgp, AccountState, AgreedWork, AlsoShared, Arrange,
    AssistKind, Assistant, BodyWork, CalendarLook, Cancel, CardSearch, CardState, ChatNotify, CompactPhase, Compacted, Compose, CopyState, CtrlEnter,
    DayHours, DelegatesView, DirectoryAnswer, DirectoryView, DraftWork, ElsewhereWork, Expansion, FIELD_NAMES, FILES_AFTER_IDLE, FIND_MAX,
    FOLDER_LISTS_MAX, FORMATTING_MAX, FieldId, Filed, FilesStep, FilesUnsearched, Filing, FindIn, Finding, FolderRef, FolderSizes, FormatLook,
    FormatRule, Found, FraudWork, HELD_SOURCE_MAX, HeldSource, INDEX_MAX, ImportState, IndexWork, InsideWork, InvitationsView, ItemChoice, ItemKind,
    KnownCert, LIST_COLUMNS, Learn, Learnt, ListFilter, ListLayout, ListLook, Lock, Look, Loose, MAX_LOOSE, MAX_SHOWN_MEMBERS, MAX_SUGGESTIONS,
    MAX_TOTAL, MEETINGS_PROFILE, MailButton, MailOf, MailState, MailTipsState, MarkWork, MessagePolicy, MoveTarget, NAMES_NOT_FOUND,
    NO_KEY_TO_ENCRYPT, NORMAL_TEXT, NOT_DOWNLOADED, NameChoice, NotesOrder, Notifying, Outcome, OwnKey, OwnView, PANICS_CAUGHT,
    PEOPLE_COLUMNS_AT_FIRST, PEOPLE_DOC, PEOPLE_MAX, PGP_DOC, PaneSection, PeopleColumn, PeopleKeys, PeopleList, PeopleView, PermissionsRefusal,
    PermissionsView, PersonActivity, PersonFile, PersonKey, PersonLink, PersonMeeting, PersonPeer, PersonThread, PgpCard, Picture, PictureLoading,
    Prefs, PreparedBody, PreviewWork, PreviewsRead, QuatrelleView, Quiet, Quote, QuotePoint, READING_ZOOM, RECENT_EMOJI, REPLACE_ALL_MAX,
    ROW_ACTIONS_MAX, Reach, ReadInPane, Reading, ReadingPane, RecoverBlock, Recovered, Recovering, RereadWork, Resolved, RevocationCheck, Rewrite,
    RewriteProblem, Row, RowAction, RowStyle, RuleAlert, RuleRead, RuleSends, RuleWork, RulesScope, RunAsk, SAVE_DRAFTS_MAX, SMIME_DOC, SOURCE_SHOWN,
    STILL_COMING, STILL_DOWNLOADING, SavedViews, ScamMiss, ScamTest, ScamToday, Scheme, Seal, SearchClock, SearchScope, Security, SendBlock,
    SendCheck, Sender, SenderAddresses, SenderMarks, ServerSearch, Session, ShareNotice, SharedFolder, SignedBy, Silence, SilenceFor, Sizes,
    SmimeSettings, Source, SourceView, SubscriptionsView, Suggestion, TABLE_COLUMNS, TEXT_SIZE_RANGE, TEXT_SIZES, TIME_SCALE, TIME_SCALES,
    TOLD_HAS_NO_TRASH, TOLD_IN_TRASH, TOLD_IS_GONE, Told, UNDO_SEND, UnfinishedImport, UpdateCheck, VIEW_NAME_MAX, VIEW_ROWS, VIEWS_MAX,
    VacationState, View, ViewItem, ViewModule, ViewRef, WEBEX_ROOM_LINE_MAX, WEBEX_ROOM_LINES_MAX, WEBEX_ROOM_NAME_MAX, WEBEX_ROOMS_MAX, WORK_HOURS,
    WORK_STEP, WebexRoom, WindowScope, WorkKind, WorkLine, Written, attached_key, column_bounds, column_width, directory_people, fill_name,
    find_text_problem, group_entry,
    invite::{
        ForSomeone, Invite, InviteProblem, MAX_FORWARD, MONTH_NAMES, MailWords, PRINT_WORDS, PrintWords, Proposal, Received, forwarding_allowed,
        proposals_allowed,
    },
    is_profile_dir,
    junk::{JunkLevel, JunkList, junk_entry},
    list_answers, mail_tips_recipients, newer_release, parse_key, parse_time_of_day,
    pim::{
        ACCOUNT_COLOR, ActionGroup, AgendaItem, AgentTalk, AgentTalkDoes, AgentTalkField, AgentTalkSaid, Announced, BookRefusal, BookServer,
        CALENDAR_COPY_MAX, CALENDAR_MAIL_DAYS, CALENDAR_MAIL_EVENTS, CATEGORY_HEADINGS_MAX, CONFLICTS, CalMode, CalendarRefusal, CalendarWay,
        ChatAction, ChatActionId, ChatMembers, ChatReminder, ChatService, ConflictWords, ContactsCsv, ContactsVcf, CopyRefusal, DAILY_TASKS_MAX,
        DAYS_ALONE, DueReminder, EVENT_HITS_MAX, EXCHANGE_SKIPS, EventHit, EventWhen, FileInto, FlagChange, FlaggedMail, GROUPS_BOOK, GroupChange,
        GroupNews, GroupPeople, GroupRefusal, GroupRow, Groups, IDLE_AWAY_SECS, KeptGroup, LIST_READ_ONLY, LinkWork, MAX_CONTACT_FLAGS,
        MAX_CONTACTS_FILE, MAX_FILE_CARDS, MAX_FILE_EVENTS, MAX_GROUP_NAME, MAX_GROUP_NOTE, Module, NextcloudAccount, NextcloudState, NoteRef,
        OpenThread, PALETTE_COLOR, PALETTE_COLORS, PICTURE_BYTES_MAX, PICTURES_MAX, PRESENCE_MAX, Person, PersonRef, PollMaking, Polls, PrivateReply,
        RemovalRefusal, RingChange, SEVERAL_CONTACTS, SEVERAL_GROUPS, SOMEONE_ELSES_ERRORS, STEP_DEPTH_MAX, SYNC_ISSUES, Settling, ShownReaction,
        TALK_ASKS_MAX, TALK_INVITATIONS_MAX, TALK_KNOWN_MAX, TALK_NEEDS_NETWORK, TALK_NO_CHAT, TALK_ONLY_ONE, TALK_SEARCH_AGAIN, TALK_TOO_LONG,
        TASK_FOLDS_MAX, TASK_HEADINGS, TASK_MESSAGE_GONE, TEAMS_ATTACH_AGAIN, TEAMS_FILES_KEPT, TEAMS_FILES_STAY, TEAMS_HITS_MAX,
        TEAMS_LEAVE_MISSING, TEAMS_LEAVE_NEEDS, TEAMS_LEFT, TEAMS_LOCAL_REFUSALS, TEAMS_MAY_BE_IN_TEAMS, TEAMS_MEETING_ASKS_MAX, TEAMS_NEEDS_NETWORK,
        TEAMS_NO_CALL, TEAMS_NOTHING_LEFT, TEAMS_PEOPLE_KEPT, TEAMS_RANGES_MAX, TEAMS_STRANGER, TEAMS_TOO_LONG, TEAMS_TOO_MANY,
        TEAMS_TOO_MANY_DOWNLOADS, TEAMS_TOO_MANY_FILES, TODO_COUNTS_FROM_DUE, TODO_DOESNT_KEEP, TalkAsk, TalkBegun, TalkChats, TalkEntering,
        TalkFollowed, TalkFoundPeople, TalkHeard, TalkLaterLeft, TalkLaters, TalkListed, TalkMembers, TalkNoted, TalkParcel, TalkParcelLeft,
        TalkRing, TalkSaved, TalkSavedHow, TalkSearch, TalkSearchGroup, TalkShared, TalkSharedList, TalkStarted, TalkStarting, TalkState, TalkUnsent,
        TalkVoiceSent, TaskAt, TaskChange, TaskHeading, TaskKeeps, TaskLine, TaskList, TaskListRefusal, TaskListServer, TaskRef, TeamsAnnouncement,
        TeamsAuto, TeamsAutoAsk, TeamsCreating, TeamsCreation, TeamsFileState, TeamsFound, TeamsMeetingAsk, TeamsMeetingPath, TeamsMeetingsState,
        TeamsOpen, TeamsOutsider, TeamsOutsiders, TeamsPage, TeamsPeople, TeamsSaved, TeamsSettling, TeamsState, TodoRef, WEBEX_MAY_BE_THERE,
        WEBEX_MODERATORS, WEBEX_NEEDS_NETWORK, WEBEX_TEN_EDITS, WEBEX_TOO_LONG, WebexAsk, WebexChats, WebexFound, WebexNewSend, WebexStarting,
        WebexState, bounded_status, chat_change_in, contacts_file_refusals, due_by_day, is_contact_ref, parse_local, side_by_side, teams_could_run,
        teams_open,
    },
    quatrelle_views,
    quick_steps::{QuickStep, StepWrite},
    same_name,
    scheduling::{
        Fetched, Lane, NEXT_FREE_DAYS, NextFree, RoomFinder, RowSource, SCHEDULE_DAYS_MAX, SCHEDULE_ROWS_MAX, SCHEDULE_WAIT, ScheduleRow, busy_kind,
    },
    search_folders::SearchFolder,
    share_levels, text_size_step, time_of_day_text, view_name, work_hours_valid,
};
// Files of the user's Nextcloud attached to a message.
pub use cmd::ATTACH_MAX;
pub use session::{
    CLOUD_UNSHARES, CloudState, LISTINGS_MAX, LinkAttachment, LinkState, Listed, PATHS_MAX, PasswordReminder, PendingUnshare, new_link_password,
};
// What is written and done unless it's said otherwise (File › Options).
pub use session::{
    ALL_DAY_REMINDER, Defaults, DeletedItems, FONT_NAME_MAX, Original, REMINDER, SecondZone, StartAt, WritingLook, ZONE_LABEL_MAX, ZoneColumn,
    ahead_on, font_name, time_in, zone_label,
};
// Calendar, People and Tasks on paper (upstream issue #329), the list of messages, and how each
// style's pages are set up.
pub use cmd::{
    CalStyle, FilesWork, MemosWork, MsgSave, MsgSaves, PdfAsked, PdfMaker, PrintFile, PrintFileIs, PrintPicture, PrintTypeface, all_there, save_pdf,
};
pub use session::{MARGIN_MAX, PAGE_TEXT_MAX, PRINT_STYLES, PageMark, PageMarks, PageSetup, PageSetups};
// A message sent again, or made the start of a new one.
pub use session::{AGAIN_FILES_MAX, AGAIN_PEOPLE_MAX, AGAIN_REFUSALS, AgainAsk};
// What a message asks of its sending, and the message a delivery report is about.
pub use session::{AboutSent, COPY_BY_SERVER, MessageOptions};
// A mail merge: a message of their own to each of a list.
pub use session::{MERGE_REFUSALS, Merge, MergeNow, MergeSummary, MergeWork, OutboxMerge, UsedField};
// What became of a message sent: its votes counted, and each recipient followed.
pub use session::{Aside, AsideWhat, Said, TrackWork, Tracked, Tracking, TracksRead};
// Named signatures, for every account.
pub use session::{
    NamedSignature, SIGNATURE_HTML_EMPTY, SIGNATURE_HTML_LONG, SIGNATURE_NAME_MAX, SIGNATURE_NAME_TAKEN, SIGNATURE_NEEDS_WORDS,
    SIGNATURE_PICTURES_LARGE, SIGNATURES_FILE_MAX, SIGNATURES_FULL, SIGNATURES_LARGE, SIGNATURES_MAX, SIGNATURES_NOT_KEPT, SIGNATURES_NOT_READ,
    SignatureState, SignatureUse, same_signature_name, signature_from_html, signature_from_text, signature_name,
};
// My templates (upstream issue #327).
pub use session::{TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_FILE_MAX, TEMPLATES_MAX, Template, template_title};

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum CmdError {
    #[error("unknown command `{0}`")]
    Unknown(String),
    #[error("bad parameters: {0}")]
    Params(String),
    #[error("not available: {0}")]
    Disabled(String),
    #[error("{0}")]
    Failed(String),
}

impl From<quatrelle_store::StoreError> for CmdError {
    fn from(e: quatrelle_store::StoreError) -> Self {
        CmdError::Failed(e.to_string())
    }
}

pub type CmdResult = Result<Value, CmdError>;

/// A registered command.
#[derive(Clone)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Where it lives in the UI: `Home › Respond`, `View › Layout`…
    pub location: &'static str,
    /// Default shortcut in a portable form (`Mod+R`, `Mod+Shift+R`, `F9`). `Mod` = Ctrl, or ⌘ on macOS.
    pub shortcut: &'static str,
    /// Parameter description for agents (`{"folder": string}`).
    pub params: &'static str,
    /// `None` = enabled; `Some(reason)` = disabled.
    pub enabled: fn(&Session) -> Option<&'static str>,
    pub run: fn(&mut Session, &Value) -> CmdResult,
    /// It acts on the selected messages, or on those `keys` names (messages in the list shown;
    /// issue #255: an agent couldn't name the messages to delete), the selection left as it is.
    pub on_selection: bool,
    /// Whether agents are still asked before it runs with these params, as things are, when they
    /// may run every other command without asking (issue #281): it sends mail or invitations to
    /// other people; it adds or changes an account, its servers, password or addresses; it reaches
    /// the web; it changes certificates, keys or how mail is encrypted; it lowers a protection or
    /// trusts a sender; it saves a file, or attaches one from disk; it shares a folder or sets a
    /// rule that forwards or redirects; it opens an attachment or a link, or launches a program;
    /// or it deletes for good, takes mail off its server or throws away what's being written.
    /// `None`: none of these. A command that does any of these is marked where it's written; one
    /// that doesn't is named in `tests/searching/asks/unasked.rs` with why.
    pub asks: Option<fn(&Session, &Value) -> bool>,
}

fn always(_: &Session) -> Option<&'static str> {
    None
}

impl CommandSpec {
    pub const fn new(id: &'static str, label: &'static str, location: &'static str, run: fn(&mut Session, &Value) -> CmdResult) -> Self {
        CommandSpec { id, label, location, shortcut: "", params: "{}", enabled: always, run, on_selection: false, asks: None }
    }
    pub const fn key(mut self, s: &'static str) -> Self {
        self.shortcut = s;
        self
    }
    pub const fn params(mut self, p: &'static str) -> Self {
        self.params = p;
        self
    }
    pub const fn when(mut self, f: fn(&Session) -> Option<&'static str>) -> Self {
        self.enabled = f;
        self
    }
    /// It acts on the selected messages ([`CommandSpec::on_selection`]), enabled as `f` says.
    pub const fn on_selection(mut self, f: fn(&Session) -> Option<&'static str>) -> Self {
        self.enabled = f;
        self.on_selection = true;
        self
    }
    /// Agents are always asked before it runs ([`CommandSpec::asks`]).
    pub const fn asks(self) -> Self {
        self.asks_when(|_, _| true)
    }
    /// Agents are asked before it runs when `f` says so ([`CommandSpec::asks`]).
    pub const fn asks_when(mut self, f: fn(&Session, &Value) -> bool) -> Self {
        self.asks = Some(f);
        self
    }
}

/// All commands by id.
pub struct Registry {
    specs: Vec<CommandSpec>,
    by_id: HashMap<&'static str, usize>,
}

impl Registry {
    pub fn new(specs: Vec<CommandSpec>) -> Self {
        let by_id = specs.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        Registry { specs, by_id }
    }
    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.by_id.get(id).and_then(|i| self.specs.get(*i))
    }
    pub fn all(&self) -> &[CommandSpec] {
        &self.specs
    }
    /// The command list as JSON (for agents and `quatrelle-cli commands`).
    pub fn describe(&self) -> Value {
        Value::Array(
            self.specs
                .iter()
                .map(|s| {
                    let mut d = serde_json::json!({"id": s.id, "label": s.label, "location": s.location, "shortcut": s.shortcut, "params": s.params});
                    if s.on_selection {
                        d["keys"] = serde_json::json!("the messages it acts on, in the list shown: [key]; else those selected");
                    }
                    d
                })
                .collect(),
        )
    }
    /// The command bound to a shortcut, if any.
    pub fn by_shortcut(&self, key: &str) -> Option<&CommandSpec> {
        self.specs.iter().find(|s| !s.shortcut.is_empty() && s.shortcut.split(" / ").any(|k| k.eq_ignore_ascii_case(key)))
    }
}

/// Parameter helpers.
pub mod p {
    use serde_json::Value;

    use crate::CmdError;

    pub fn str<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
        v.get(k).and_then(Value::as_str)
    }
    /// A secret given as `k` (a password, a passphrase, a PIN), moved into a wiped [`Secret`] at
    /// once: nothing that follows holds it as a plain `String`.
    pub fn secret(v: &Value, k: &str) -> Option<quatrelle_model::Secret> {
        str(v, k).map(quatrelle_model::Secret::from)
    }
    pub fn req_str<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
        str(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (string) is required")))
    }
    /// The contact a command is about: by its `ref`, which names it alone, or by its `uid`.
    pub(crate) fn contact(v: &Value) -> Result<String, CmdError> {
        crate::session::pim::named_in(v)?.ok_or_else(|| CmdError::Params("`uid` (string), or `ref`, is required".into()))
    }
    pub fn u64(v: &Value, k: &str) -> Option<u64> {
        v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_f64().filter(|f| *f >= 0.0 && f.is_finite()).map(|f| f as u64)))
    }
    pub fn bool(v: &Value, k: &str) -> Option<bool> {
        v.get(k).and_then(Value::as_bool)
    }
    pub fn i64(v: &Value, k: &str) -> Option<i64> {
        v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().filter(|f| f.is_finite() && f.abs() < 9.0e15).map(|f| f as i64)))
    }
    /// A file's bytes given as `k` (a list of numbers, 0 to 255), at most `max` of them: `None`
    /// when there's no list, "too big" as for a file named by its path (`read_capped`), and read
    /// where it is (each caller decoded its own way: one without the cap, two after a copy).
    pub fn bytes(v: &Value, k: &str, max: usize) -> Result<Option<Vec<u8>>, CmdError> {
        let Some(list) = v.get(k).and_then(Value::as_array) else { return Ok(None) };
        if list.len() > max {
            return Err(CmdError::Params(format!("`{k}` is too big")));
        }
        let not_bytes = || CmdError::Params(format!("`{k}` must be bytes"));
        list.iter().map(|b| b.as_u64().and_then(|x| u8::try_from(x).ok()).ok_or_else(not_bytes)).collect::<Result<_, _>>().map(Some)
    }
}

#[cfg(test)]
mod bench;
#[cfg(test)]
mod tests;
