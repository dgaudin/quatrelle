// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The engine is sans-I/O: it never touches the network. It queues [`Job`]s, the network layer
//! runs them (one worker per account) and answers with [`Event`]s, which the engine applies.
//! The same split lets tests drive the engine with scripted events, and lets a web build plug in
//! a different transport.

use std::fmt;

use serde::{Deserialize, Serialize};
pub use zeroize::Zeroizing;

use crate::{
    AccountConfig, EmailAddress, Folder, MessageKey,
    organize::Rule,
    pim::{talk, teams},
};

/// A password in transit. Its `Debug` form and what it serializes to are redacted, so it never
/// reaches a log or a file: nothing writes a [`Job`] or an [`Event`] to read it back. The text is
/// wiped from memory when the secret is dropped.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub Zeroizing<String>);

impl Secret {
    /// An empty secret with room for a typed password, so typing never moves the text to a
    /// bigger buffer (which would leave a copy behind).
    pub fn field() -> Secret {
        Secret(Zeroizing::new(String::with_capacity(256)))
    }
}

impl Secret {
    /// Moves the text out as a plain `String`, with no copy, for the one caller that must hand a
    /// `String` to something else (a type not yet wiped on drop). The text is then that
    /// caller's to keep short-lived.
    pub fn into_string(mut self) -> String {
        std::mem::take(&mut *self.0)
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Secret {
        Secret(Zeroizing::new(text))
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Secret {
        Secret(Zeroizing::new(text.to_owned()))
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Secret, D::Error> {
        String::deserialize(from).map(Secret::from)
    }
}

impl Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(if self.0.is_empty() { "" } else { "<redacted>" })
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() { "Secret(<empty>)" } else { "Secret(<redacted>)" })
    }
}

/// What a protected message says in clear (a message about to be signed or encrypted, a decrypted
/// one), in transit between the engine and the network layer. Its `Debug` form gives only its
/// size, so it never reaches a log.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Private(pub Vec<u8>);

impl Private {
    /// Moves the bytes out with no copy, for the one caller that keeps them (a message to send, a
    /// decrypted text to show); what stays is empty, so the wipe at drop has nothing left to do.
    pub fn into_bytes(mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

/// Wiped from memory when let go (a draft, a key file, a message about to be signed): what was
/// handed on with [`Private::into_bytes`] is its new holder's to wipe.
impl Drop for Private {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl fmt::Debug for Private {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Private(<{} bytes>)", self.0.len())
    }
}

/// A folder's size, as Outlook's Folder Size lists it: its place (its names from the top down),
/// the bytes its own items take (its subfolders' not counted) and how many items it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSize {
    pub path: Vec<String>,
    pub size: u64,
    #[serde(default)]
    pub items: u32,
    /// The folder as the account lists it (its [`Folder::path`]), for one kept on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// A mailbox's limits on its server, in bytes, as Exchange sets them (0: none set): when its
/// owner is warned, when sending stops, and when mail stops coming in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxQuota {
    #[serde(default)]
    pub warning: u64,
    #[serde(default)]
    pub send: u64,
    #[serde(default)]
    pub receive: u64,
}

impl MailboxQuota {
    /// The limit the mailbox is measured against, as Outlook's bar shows it: where mail stops
    /// coming in, else where sending stops, else the warning (0: no limit at all).
    pub fn limit(&self) -> u64 {
        [self.receive, self.send, self.warning].into_iter().find(|n| *n > 0).unwrap_or(0)
    }
}

/// A published Quatrelle release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// As tagged (`v0.19.0-test.15`).
    pub tag: String,
    /// `0.19.0`, and its test build (15; 0 for none).
    pub version: String,
    pub build: u32,
    /// The commit it was built from (empty when not said).
    pub commit: String,
    /// Its page (release notes and every file).
    pub page: String,
    /// The installer for this system, when there is one to offer (else the page).
    pub download: String,
    /// That installer's SHA-256 (lowercase hex) as GitHub records it, when it does.
    #[serde(default)]
    pub sha256: String,
    /// That installer's size in bytes (0 when not said).
    #[serde(default)]
    pub size: u64,
    /// The release's `SHA256SUMS.txt`, for checking a download GitHub gives no digest for.
    #[serde(default)]
    pub sums: String,
    /// That file's minisign signature (`SHA256SUMS.txt.minisig`), when the release has one.
    #[serde(default)]
    pub sums_sig: String,
    /// GitHub's `prerelease` flag: a test build, never offered on the stable channel.
    #[serde(default)]
    pub pre: bool,
}

/// A message to write as an Outlook message file ([`Job::SaveMsg`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgFile {
    /// The message as its folder's list has it, and its folder's role: read, flagged, a draft…
    pub summary: crate::Summary,
    pub role: crate::FolderRole,
    /// Its source, when the cache doesn't keep it (one open that isn't kept here, one of the Outbox).
    pub raw: Option<Vec<u8>>,
    pub path: String,
    /// The name is Quatrelle's own: a file that has it stays, and this one gets a number. Else
    /// the user chose it, and said so if a file has it.
    pub numbered: bool,
}

/// Work for the network layer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "job", rename_all = "camelCase")]
pub enum Job {
    /// Start (or restart) the worker for an account. `password` is set when the user just typed
    /// it (the app stores it in the system keychain); otherwise the keychain is asked.
    Start { account: AccountConfig, password: Option<Secret> },
    /// Search the server itself (`folder`: that one only, else the account's own folders), for
    /// what the local index can't answer for: bodies that were never downloaded.
    Search { account: String, query: String, folder: Option<String> },
    /// Keep the outgoing server's own password (an account whose SMTP sign-in isn't the incoming
    /// server's: `smtp_username`), in the system keychain apart from the account's password.
    SmtpPassword { account: AccountConfig, password: Secret },
    /// Stop the worker and forget the stored password.
    Remove { account: String },
    /// Account `from` is gone, started again as `to` (Use Microsoft Graph): its worker stopped
    /// and its passwords forgotten, as [`Job::Remove`]; once its connections have ended (whatever
    /// they were sending has gone or come back to its Outbox), what waits in its Outbox moves to
    /// `to`'s, each message once, and its files go. [`Event::OutboxHandedOver`] says so.
    HandOverOutbox { from: String, to: String },
    /// IMAP: change the subscriptions to these folders (`true`: subscribe), then list the server's
    /// folders with their subscriptions; `only` sets whether the subscribed ones alone are shown.
    /// Answered by [`Event::Subscriptions`].
    Subscriptions { account: String, ask: u64, set: Vec<(String, bool)>, only: Option<bool> },
    /// Refresh the folder list and every folder.
    SyncAll { account: String },
    /// Refresh one folder (new mail, flag changes, deletions).
    SyncFolder { account: String, folder: String },
    /// Keep `more` of a folder's older messages than it keeps now, fetched from the server
    /// (mail past what's kept on this computer, shown when asked for).
    MoreMail { account: String, folder: String, more: u32 },
    /// A folder's mail older than what's kept on this computer, read on the server and held in
    /// memory only (Cached Exchange Mode's "more on the server"): the next page from `offset`,
    /// answered by [`Event::Older`].
    Older { account: String, folder: String, offset: u32 },
    /// A message's source read on the server for showing, not kept (mail older than what's
    /// kept): answered by [`Event::Body`] as any.
    ReadOnline { key: MessageKey },
    /// Search these folders on the server for `query` (the search box's words), for mail past
    /// what's kept here; the messages found come into their folders' lists, answered by
    /// [`Event::ServerSearched`], as they're found. `search` names the search: every account's
    /// share of one carries the same, and a newer one (or [`Job::StopSearch`]) stops it.
    SearchServer { account: String, folders: Vec<String>, query: String, search: u64 },
    /// Stop the servers' searches (the search box cleared, issue #4): what's found so far stays.
    StopSearch,
    /// Download a message's full source.
    FetchBody { key: MessageKey },
    /// A message's text first, for one over [`TEXT_FIRST_OVER`] bytes: answered by
    /// [`Event::TextFirst`] with a source holding the text, then by [`Event::Body`] with the
    /// whole message as any.
    FetchTextFirst { key: MessageKey },
    /// Apply a mailbox change on the server.
    Apply { account: String, op: Op },
    /// Submit a message over SMTP, then file a copy in the Sent folder (when the server doesn't
    /// already, which the worker can't know: so always when a Sent folder exists).
    Send { account: String, id: u64, raw: Vec<u8>, from: String, recipients: Vec<String>, sent_folder: Option<String>, options: SendOptions },
    /// Forward a meeting the user is invited to, kept on Microsoft 365 as `item` (Graph's event
    /// id: a series, one event, or one occurrence's instance), to `to`, by Graph's own request.
    /// Answered with [`Event::Sent`] or [`Event::SendFailed`] for `id`. Other servers (EWS
    /// included) are never asked: the engine mails the invitation itself (iMIP).
    ForwardEvent { account: String, id: u64, item: String, to: Vec<EmailAddress> },
    /// Store a draft (`APPEND` with `\Draft`), replacing an earlier copy.
    SaveDraft { account: String, raw: Vec<u8>, folder: String, replaces: Option<MessageKey> },
    /// A draft kept on this computer at once, filed in Drafts on the server at the next
    /// connection: Quatrelle is closing with the message being written.
    KeepDraft { account: String, raw: Vec<u8>, folder: String, replaces: Option<MessageKey> },
    /// Try to send what waits in the Outbox now.
    FlushOutbox { account: String },
    /// Download a picture a message links to (only after the user asked to see pictures).
    FetchUrl { url: String },
    /// Read a calendar subscribed to by its link (issue #7), unless it's unchanged since the
    /// version named by `etag` / `modified`; answered by [`Event::CalendarFetched`].
    FetchCalendar { account: String, calendar: String, url: String, etag: String, modified: String },
    /// Look up the server settings for an address (autoconfiguration).
    Discover { email: String },
    /// Look up what a Kerberos sign-in would need for an account — the realm proposed for the
    /// address and the domain controllers the realm's DNS names (`_kerberos._tcp.<realm>`) —
    /// asked of the Autodiscover candidates without any credential being sent. `account` is
    /// what the trust is built from (it needn't be saved yet). Answered by
    /// [`Event::KdcsProposed`].
    FindKdcs { email: String, user: String, account: Box<AccountConfig> },
    /// Look for the page an address's organisation signs its accounts in on (OpenID Connect), as
    /// its Exchange server announces it: asked of the hosts Autodiscover asks, with no credential
    /// and without the address. A search still under way for another address is left. Answered by
    /// [`Event::SignInPageFound`] with the same `find`.
    FindSignInPage { find: u64, email: String },
    /// Leave the search for a sign-in page under way: its address changed.
    StopFindingSignInPage,
    /// Leave the check `check` and those before it: a browser sign-in waited for isn't any more,
    /// and nothing it would open does.
    StopCheck { check: u64 },
    /// Check an account's settings before it's added or its servers change: its incoming server
    /// and its outgoing one each signed in to once, nothing read or written, then left. `password`
    /// is what was typed; `None` takes the one kept for `account.id` (its servers changed, the
    /// password not), and `smtp_password` the outgoing server's own likewise. Answered by
    /// [`Event::AccountChecked`] with the same `check`.
    CheckAccount { check: u64, account: AccountConfig, password: Option<Secret>, smtp_password: Option<Secret> },
    /// Sign an OAuth account in through the browser; it starts once signed in.
    SignIn { account: AccountConfig },
    /// Forget the sign-in kept for an account (its refresh token in the keychain), without
    /// stopping it: the account's organisation sign-in page or client id changed, and the one
    /// kept for the old one is no good for the new one.
    ForgetSignIn { account: AccountConfig },
    /// Give an account's sign-in back to its OpenID Connect issuer (RFC 7009) as the account is
    /// removed: queued before [`Job::Remove`], which wipes the token from the keychain, so it's
    /// read first; sent only to a revocation endpoint the issuer publishes on its own host over
    /// https, on a thread of its own, the removal never waiting for it.
    RevokeSignIn { account: AccountConfig },
    /// Work offline (every account's connection closed, changes and mail kept to send later), or
    /// connect again.
    WorkOffline { on: bool },
    /// How much mail is kept on this computer, as Outlook's Cached Exchange Mode: what came in
    /// the last `days` (0: all of it), at most the newest `messages` of each folder (0: as many
    /// as the server lists); `full`: every message kept is downloaded whole in the end.
    SetSync { days: u32, messages: u32, full: bool },
    /// Read the account's automatic replies from the server.
    GetVacation { account: String },
    /// Change them.
    SetVacation { account: String, vacation: Vacation },
    /// Put the rules the account keeps on its server (Exchange's inbox rules, an IMAP account's
    /// Sieve script), so mail is filed while Quatrelle is closed: the ones marked `server` (with
    /// their `remote_id` when the server already has them), the ids of the rules to remove there,
    /// and the account's categories by name with the keyword each is kept as.
    SetServerRules {
        account: String,
        rules: Vec<Rule>,
        delete: Vec<String>,
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
        /// All the account's own rules meant for its server, in the order they have here.
        #[serde(default)]
        order: Vec<crate::organize::RuleOrder>,
        /// This change's number, given back by its answer ([`Event::ServerRules`]).
        #[serde(default)]
        change: u64,
    },
    /// Read the rules the account's server keeps, with the ids Quatrelle's own rules have there
    /// (`ours`): those made elsewhere come back with them, to be listed.
    GetServerRules {
        account: String,
        ours: Vec<String>,
        /// The account's categories (name, keyword), so a foreign script's `addflag` of one of them is read as the category it is.
        #[serde(default)]
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
    },
    /// Read the rules the account's server keeps for the rule watch (the audit of them): as
    /// `GetServerRules`, but a failure is answered too — the watch must be able to say
    /// « unavailable », and must never look like « no rules ».
    AuditRules {
        account: String,
        ours: Vec<String>,
        /// As `GetServerRules`' own: the account's categories (name, keyword).
        #[serde(default)]
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
    },
    /// Read the watch's other signals (auto-replies, delegates, Inbox permissions, hidden
    /// folders, and the Inbox's associated rule items when the account's document says so).
    AuditSignals { account: String, associated_rules: bool },
    /// Turn one of the server's own rules on or off (one Quatrelle didn't make: its id is
    /// enough, everything else stays as the server keeps it).
    SetServerRuleEnabled {
        account: String,
        id: String,
        enabled: bool,
        ours: Vec<String>,
        #[serde(default)]
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
        /// This change's number, given back by its answer ([`Event::ServerRules`]).
        #[serde(default)]
        change: u64,
    },
    /// Change one of the server's own rules (its id at `rule.remote_id`): only that rule goes,
    /// with the place it has on the server, so the others keep theirs.
    SetServerRule {
        account: String,
        id: String,
        rule: Rule,
        ours: Vec<String>,
        #[serde(default)]
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
        /// This change's number, given back by its answer ([`Event::ServerRules`]).
        #[serde(default)]
        change: u64,
    },
    /// Remove one of the server's own rules.
    DeleteServerRule {
        account: String,
        id: String,
        ours: Vec<String>,
        #[serde(default)]
        #[allow(clippy::type_complexity)]
        categories: Vec<(String, String)>,
        /// This change's number, given back by its answer ([`Event::ServerRules`]).
        #[serde(default)]
        change: u64,
    },
    /// The user said so: the next change of the account's rules on Exchange removes the copy of
    /// them Outlook keeps in the mailbox, which makes Exchange refuse every change (the rules
    /// Outlook runs only on its computer go with it).
    ReplaceOutlookRules { account: String },
    /// Fetch a picture kept for a person: the one their contact item carries (its id in
    /// `contact`, as the address book keeps it; no address is needed), or without it the one the
    /// directory (Exchange, Microsoft 365) keeps for their address.
    FetchPhoto { account: String, email: String, contact: Option<String> },
    /// Fetch one of an appointment's files left on the account's server (an Exchange attachment's
    /// id, a Graph attachment's path: `reference`), as it's opened; answered by
    /// [`Event::EventFile`] with the same `ask`.
    FetchEventFile { account: String, reference: String, ask: u64 },
    /// Sync the account's calendars and address books with its CalDAV / CardDAV server (changes
    /// made here first).
    SyncDav { account: String },
    /// Read these calendars of other people alone (just ticked), not everything again: the sync
    /// says it looked at no more ([`DavSync::partial`](crate::pim::DavSync)). None named: every
    /// calendar ticked (the calendar just opened), without the address books, notes and tasks.
    SyncCalendars { account: String, calendars: Vec<String> },
    /// Ask where Quatrelle is published for its recent releases (File › About › Check for
    /// updates); answered by [`Event::Releases`].
    CheckUpdates,
    /// Put message files into a folder of the account, as mail received and read: `.eml` as they
    /// are, Outlook's `.msg` made standard messages. Answered by [`Event::MessagesFiled`].
    FileMessages { account: String, folder: String, paths: Vec<String> },
    /// Move IMAP mail of `account` into the Archives account `to_account` on this computer: each
    /// message copied, read back from there and compared, and only then deleted on the server
    /// (through the account's journal, so a lost connection only delays it). At most 500 keys of
    /// that one account; answered by [`Event::Archived`]. Each goes into the folder of Archives
    /// named after its account and its folder, or into `to_folder`, a folder of Archives (a
    /// rule's move into it).
    Archive {
        account: String,
        keys: Vec<MessageKey>,
        to_account: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_folder: Option<String>,
    },
    /// Put archived mail (`keys`, in the Archives account) back on `account`'s server, into its
    /// folder `to_folder`; each leaves Archives only once the server has it. Answered by
    /// [`Event::PutBack`].
    PutBack { account: String, keys: Vec<MessageKey>, to_folder: String },
    /// Read a message file (an Outlook `.msg`) as a standard message, to show it. Answered by
    /// [`Event::MessageFileRead`].
    ReadMessageFile { path: String },
    /// Read an Outlook data file (`.pst`) into an account with no server.
    ImportPst { account: String, path: String },
    /// Stop the account's import at its next item: what came in stays, and the end is told by
    /// [`Event::Imported`] with `stopped`.
    StopImport { account: String },
    /// Go on with an import that was stopped or cut short, from the data file at `path` (the
    /// journal's, or where the file is now), into the same account. A file that isn't the one
    /// the import began with ends it with [`IMPORT_FILE_CHANGED`] and nothing imported, unless
    /// `allow_changed`: then what the journal doesn't have comes in.
    ResumeImport { account: String, path: String, allow_changed: bool },
    /// Compact the account's data file (Outlook's Compact Now): attachments an earlier version kept
    /// uncompressed made smaller first, then compacted in place; told as it goes by
    /// [`Event::CompactProgress`], answered by [`Event::Compacted`].
    CompactDataFile { account: String },
    /// How much space each of the account's folders takes on this computer (Outlook's Folder
    /// Size, Local Data): the bytes its data file keeps for each. Answered by
    /// [`Event::FolderSizes`].
    LocalFolderSizes { account: String },
    /// The same on the server (Server Data), with the mailbox's limits where the server tells
    /// them. Exchange only; answered by [`Event::FolderSizes`].
    ServerFolderSizes { account: String },
    /// A page of what an Exchange server keeps of the items deleted for good (Recoverable Items:
    /// Outlook's Recover Deleted Items), from the `offset`th on. Answered by
    /// [`Event::Recoverable`], which carries `ask` back.
    ListRecoverable { account: String, ask: u64, offset: u32 },
    /// Bring items of Recoverable Items back into the Deleted Items folder, or with `purge` delete
    /// them for good (they can't be had again). Answered by [`Event::RecoverableDone`].
    RestoreRecoverable { account: String, ask: u64, ids: Vec<String>, purge: bool },
    /// A folder's permissions read on its server (Exchange, Microsoft 365, CalDAV or CardDAV);
    /// with `set`, that set written in place of the folder's whole (person by person where the
    /// server has [`Terms`]), then read again. `seen`: the set as read when the person was shown
    /// what changes; read again just before writing, nothing is written unless the server still
    /// has it ([`PERMISSIONS_CHANGED`]). Answered by [`Event::FolderPermissions`].
    FolderPermissions {
        account: String,
        ask: u64,
        folder: PermissionFolder,
        set: Option<Vec<Permission>>,
        #[serde(default)]
        seen: Option<PermissionSet>,
    },
    /// The mailbox's delegates read on its Exchange server; with `write`, the changes it holds
    /// made first, person by person, unless the server's list is no longer the one they were shown
    /// against ([`DELEGATES_CHANGED`]: nothing is written then). Answered by [`Event::Delegates`].
    Delegates { account: String, ask: u64, write: Option<Box<DelegatesWrite>> },
    /// Whom these meeting messages were received for, as their server says, each with the other
    /// mailbox it's in (a shared one's address) when it isn't in the account's own; with `look`,
    /// the meeting the first of them shows, how it is in the calendar of the person it came for.
    /// Answered by [`Event::ReceivedFor`].
    ReceivedFor { account: String, ask: u64, messages: Vec<(MessageKey, Option<String>)>, look: Option<Box<crate::ical::CalEvent>> },
    /// The meeting shown by message `key` (in another `mailbox`, when it's in a shared one)
    /// answered in the name of the person it was received for, on the meeting in their own
    /// calendar, never elsewhere; asked again of the server first, and nothing sent unless all is as the
    /// user was shown it. Answered by [`Event::AnsweredFor`].
    AnswerFor { account: String, ask: u64, key: MessageKey, mailbox: Option<String>, answer: Box<AnswerFor> },
    /// The people and groups of a CalDAV or CardDAV server that `text` finds, to share `folder`
    /// with. Answered by [`Event::Sharees`].
    FindSharees { account: String, ask: u64, folder: PermissionFolder, text: String },
    /// The calendars shared with the account's owner that its CalDAV server holds until they
    /// answer; with `answer`, that answer given first, once. Answered by
    /// [`Event::ShareInvitations`].
    ShareInvitations { account: String, ask: u64, answer: Option<ShareAnswer> },
    /// A step of copying a folder within the account (Folder › Copy folder): the engine drives
    /// the copy a step at a time, each answered by [`Event::FolderCopied`] with `ask` back.
    /// IMAP: `to` is made at the first step, and nothing else (`made` false; one that is there
    /// already is refused, unless the step is tried again, `retry`, and it's empty); then each
    /// step copies `from`'s next messages after UID `after` into it, [`COPY_BATCH`] at most
    /// (`UID COPY`), `from` numbered as when its copy began (`validity`). Each answer says where
    /// the server stands after it ([`CopyMark`]), which the next step carries (`mark`): tried
    /// again after the connection dropped, a step holds the server to it before copying. A
    /// folder that only holds folders (`messages` false) has its copy made, and nothing copied.
    /// Exchange (`whole`): `from` and every folder in it are copied at once (`CopyFolder`) into
    /// `to`'s parent. Nothing is ever taken from `from`.
    CopyFolder {
        account: String,
        ask: u64,
        from: String,
        to: String,
        after: u32,
        validity: u32,
        #[serde(default)]
        mark: CopyMark,
        made: bool,
        retry: bool,
        whole: bool,
        messages: bool,
    },
    /// Write messages as Outlook message files (`.msg`), wherever they come from; `marks`: as for
    /// [`Job::ExportPst`]. Answered once, for all of them, by [`Event::MsgSaved`].
    SaveMsg {
        ask: u64,
        files: Vec<MsgFile>,
        #[serde(default)]
        marks: crate::organize::ExportMarks,
    },
    /// Write the account's mail to an Outlook data file, which opens as `name`; `marks`: what only
    /// this computer keeps of it (when flagged messages are due, the categories' names).
    ExportPst {
        account: String,
        path: String,
        name: String,
        #[serde(default)]
        marks: crate::organize::ExportMarks,
    },
    /// Answer a message's voting buttons with `choice`: a reply to its sender that names it, as
    /// the sender's mail client counts votes.
    Vote { key: MessageKey, choice: String },
    /// The rooms the account's server offers for meetings (Outlook's Room Finder): its room
    /// lists and their rooms; answered by [`Event::Rooms`]. Exchange and Microsoft 365 only.
    GetRooms { account: String },
    /// When these people and rooms are busy between `from` and `to` (Unix seconds; a day or
    /// more, two months at most), as the server's free/busy has it; answered by
    /// [`Event::Availability`]. Exchange and Microsoft 365 only.
    GetAvailability { account: String, emails: Vec<String>, from: i64, to: i64 },
    /// What the server says about these recipients before a message from `from` goes (Outlook's
    /// MailTips: an automatic reply, a full mailbox, a restricted or moderated recipient, a list
    /// reaching outside the organisation), answered by [`Event::MailTips`] with `ask` back.
    /// Exchange and Microsoft 365 only.
    GetMailTips { account: String, from: String, recipients: Vec<String>, ask: u64 },
    /// Read the work time an Exchange mailbox keeps (the one Outlook set, which colleagues see),
    /// first changed to `set` when given: its days and hours in the mailbox's own zone, or for a
    /// mailbox that has none, in the zone it gives. Written only while the mailbox's is still
    /// `seen` (as the engine last read it; `None`: it had none), so a change made in Outlook
    /// meanwhile isn't written over. Answered by [`Event::WorkTime`] with the same `request`,
    /// which tells the engine's latest ask from an older one still on its way.
    WorkTime { account: String, request: u64, set: Option<crate::pim::work_hours::WorkHours>, seen: Option<crate::pim::work_hours::WorkHours> },
    /// Keep the certificate and private key in a `.p12` / `.pfx` file (opened with `password`)
    /// for signing and decrypting the account's mail (S/MIME): the key goes to the system's
    /// keychain only. Answered by [`Event::Identity`].
    ImportIdentity { account: AccountConfig, data: Vec<u8>, password: Secret },
    /// Look these people's certificates up in the organisation's address book (Exchange's), to
    /// encrypt to them as Outlook does; answered by [`Event::DirectoryCertificates`].
    FindCertificates { account: String, emails: Vec<String> },
    /// Look `query` up in the organisation's directory (Exchange's Global Address List), by name
    /// or address as Outlook's Check Names does; answered by [`Event::DirectoryPeople`].
    SearchDirectory { account: String, query: String },
    /// The members of a list: a distribution list by its `address`, or a contact group by its
    /// `item_id` (one of the two set), as Outlook's "+" before a list shows them; answered by
    /// [`Event::ListExpanded`]. Exchange only.
    ExpandList { account: String, address: String, item_id: Option<String> },
    /// Look in the organisation's address book: a page of it, a search, someone's card, or the
    /// copy kept on this computer; answered by [`Event::Directory`].
    Directory { account: String, ask: crate::addr::directory::DirectoryAsk },
    /// Ask the language model set in Options: an OpenAI-compatible `chat/completions` under
    /// `url`, with `model` (its key, when it needs one, is in the keychain); `messages` are
    /// (role, text). Answered by [`Event::LlmAnswered`] with the same `id`.
    AskLlm { id: u64, url: String, model: String, messages: Vec<(String, String)> },
    /// List the models the language model's server at `url` offers (with the keychain's key,
    /// when there's one); answered by [`Event::LlmModels`].
    ListLlmModels { url: String },
    /// Keep the language model's key in the keychain (empty: forget it).
    SetLlmKey { key: Secret },
    /// Sign in to Webex through the browser, with the integration `client_id`; `chat`: asking for the
    /// chat's permissions besides the meetings'. The sign-in kept stays until this one is done.
    /// Answered by [`Event::WebexSignedIn`].
    WebexSignIn {
        client_id: String,
        #[serde(default)]
        chat: bool,
    },
    /// Forget the Webex sign-in, once the Webex jobs before it are done.
    WebexSignOut,
    /// Keep the Webex integration's client secret in the keychain (empty: forget it).
    SetWebexSecret { secret: Secret },
    /// Make a Webex meeting on `site` from an appointment's `fields`; `quiet`: Webex mails no
    /// one. Answered by [`Event::WebexCreated`] with the same `ask`.
    WebexCreate { ask: u64, client_id: String, site: String, fields: WebexFields, quiet: bool },
    /// Send a Webex meeting what changed between `before` and `after`; answered by
    /// [`Event::WebexUpdated`].
    WebexUpdate { client_id: String, id: String, before: WebexFields, after: WebexFields, quiet: bool },
    /// Delete a Webex meeting; answered by [`Event::WebexDeleted`].
    WebexDelete { client_id: String, id: String, quiet: bool },
    /// Ask the account's Nextcloud server what it offers; answered by [`Event::NextcloudChecked`].
    NextcloudCheck { account: AccountConfig },
    /// Sign in to the account's Nextcloud server through the browser; answered by
    /// [`Event::NextcloudSignedIn`].
    NextcloudSignIn { account: AccountConfig },
    /// Give up a Nextcloud sign-in waiting for the browser.
    NextcloudCancelSignIn { account: String },
    /// Sign in to Nextcloud with a login and an app password; answered by [`Event::NextcloudSignedIn`].
    NextcloudSignInPassword { account: AccountConfig, login: String, password: Secret },
    /// Forget the account's Nextcloud sign-in; answered by [`Event::NextcloudSignedOut`].
    NextcloudSignOut { account: AccountConfig },
    /// Make a Talk conversation from an appointment's `fields`; answered by [`Event::TalkCreated`]
    /// with the same `ask`.
    TalkCreate { ask: u64, account: AccountConfig, fields: TalkFields, event_room: bool },
    /// Send a Talk conversation what changed between `before` and `after`; answered by
    /// [`Event::TalkUpdated`].
    TalkUpdate { account: AccountConfig, link: String, before: TalkFields, after: TalkFields },
    /// Delete a Talk conversation; answered by [`Event::TalkDeleted`].
    TalkDelete { account: AccountConfig, link: String },
    /// Forget the account's certificate and key (the keychain's copy goes). Older ones kept for
    /// reading stay.
    ForgetIdentity { account: AccountConfig },
    /// Forget an older certificate kept to read mail encrypted to it (`fingerprint`, its
    /// SHA-256 as `AB:CD:…` hex pairs), and its key.
    ForgetOlderIdentity { account: AccountConfig, fingerprint: String },
    /// Sign and encrypt with an older certificate again (`fingerprint`): the one used until now is
    /// kept for reading. Answered by [`Event::Identity`].
    UseOlderIdentity { account: AccountConfig, fingerprint: String },
    /// Sign (`sign`) and/or encrypt (to `encrypt_to`, certificates as DER, the account's own
    /// among them; empty: not encrypted) a message about to be sent, with the account's key;
    /// `gcm`: AES-GCM, every recipient reads it. Its header fields go inside too (RFC 9788);
    /// encrypted with `hide_subject`, the Subject outside is `[...]`. Answered by
    /// [`Event::Protected`].
    Protect { account: AccountConfig, id: u64, raw: Private, sign: bool, encrypt_to: Vec<Vec<u8>>, gcm: bool, hide_subject: bool },
    /// Decrypt an encrypted message (its `smime.p7m`, `cms`) with the account's key, or the older
    /// one it was encrypted to; `ask`: this asking's own number, given back with the answer.
    /// Answered by [`Event::Decrypted`].
    Decrypt {
        account: AccountConfig,
        key: MessageKey,
        cms: Vec<u8>,
        #[serde(default)]
        ask: u64,
    },
    /// A draft of a message to be encrypted: encrypted to the account's own certificate first, so
    /// the copy in Drafts is no more readable than what will be sent, then saved as
    /// [`Job::SaveDraft`] (or kept as [`Job::KeepDraft`], `keep`).
    SealDraft { account: AccountConfig, raw: Private, folder: String, replaces: Option<MessageKey>, keep: bool },
    /// Ask a signer's certificate's authority whether it withdrew it (OCSP, else its CRL, where
    /// the certificate says): `chain` is the certificate first, then each issuer. Only with File ›
    /// Options › Safety's switch on: the authority learns whose mail is read. Answered by
    /// [`Event::Revocation`].
    CheckRevocation { chain: Vec<Vec<u8>> },
    /// The certificates whose private keys are held where Quatrelle can't read them: on the smart
    /// cards the PKCS #11 module at `module` sees (logging in with `pin`), or with no module in
    /// the system's keychain (macOS). Answered by [`Event::HeldKeys`].
    FindHeldKeys { module: Option<String>, pin: Option<Secret> },
    /// Sign and decrypt the account's mail with a key [`Job::FindHeldKeys`] found (`at`, its
    /// [`HeldKey::at`]; `pin` kept in the system's keychain for it). Answered by
    /// [`Event::Identity`].
    UseHeldKey { account: AccountConfig, at: String, cert: Vec<u8>, pin: Option<Secret> },
    /// OpenPGP work with the account's own keys, whose secret parts the network layer keeps in
    /// the system's keychain (issue #36).
    Pgp { account: AccountConfig, work: PgpWork },
    /// Read the archive and retention policy tags a message carries and the days the server
    /// plans to move and delete it (Exchange), asked when it is opened: not part of a list's sync.
    ReadArchiveTag { key: MessageKey },
    /// Work for the Teams worker, which keeps the Teams copy apart from the accounts. Its key in
    /// JSON is `teams`: `job` is this enum's tag.
    Teams {
        #[serde(rename = "teams")]
        job: teams::Job,
    },
    /// Work for the Talk worker (Nextcloud Talk conversations). Its key in JSON is `talk`.
    Talk {
        #[serde(rename = "talk")]
        job: talk::Job,
    },
    /// Work for the Webex worker (Webex's spaces and messages). Its key in JSON is `webex`.
    WebexChat {
        #[serde(rename = "webex")]
        job: webex::chat::Job,
    },
    /// Work on the files of the user's own Nextcloud (links and copies for a message). Its key
    /// in JSON is `cloud`.
    Cloud {
        #[serde(rename = "cloud")]
        job: cloud::Job,
    },
    /// A step of mail moved or copied to another account. Its key in JSON is `transfer`.
    Transfer {
        #[serde(rename = "transfer")]
        job: transfer::Job,
    },
}

impl Job {
    /// The number of this change to a server's rules, which its answer gives back
    /// ([`Event::ServerRules`]); `None`: another kind of job.
    pub fn rule_change(&self) -> Option<u64> {
        match self {
            Job::SetServerRules { change, .. }
            | Job::SetServerRuleEnabled { change, .. }
            | Job::SetServerRule { change, .. }
            | Job::DeleteServerRule { change, .. } => Some(*change),
            _ => None,
        }
    }

    pub fn account(&self) -> &str {
        match self {
            Job::Start { account, .. } | Job::SmtpPassword { account, .. } => &account.id,
            Job::FetchBody { key } | Job::FetchTextFirst { key } | Job::ReadOnline { key } | Job::ReadArchiveTag { key } | Job::Vote { key, .. } => {
                &key.account
            }
            Job::Remove { account }
            | Job::HandOverOutbox { from: account, .. }
            | Job::SyncAll { account }
            | Job::SyncFolder { account, .. }
            | Job::MoreMail { account, .. }
            | Job::Older { account, .. }
            | Job::SearchServer { account, .. }
            | Job::Apply { account, .. }
            | Job::Send { account, .. }
            | Job::ForwardEvent { account, .. }
            | Job::SaveDraft { account, .. }
            | Job::KeepDraft { account, .. }
            | Job::FlushOutbox { account }
            | Job::GetVacation { account }
            | Job::SetVacation { account, .. }
            | Job::SetServerRules { account, .. }
            | Job::GetServerRules { account, .. }
            | Job::AuditRules { account, .. }
            | Job::AuditSignals { account, .. }
            | Job::SetServerRuleEnabled { account, .. }
            | Job::SetServerRule { account, .. }
            | Job::DeleteServerRule { account, .. }
            | Job::ReplaceOutlookRules { account }
            | Job::FetchPhoto { account, .. }
            | Job::FetchEventFile { account, .. }
            | Job::Search { account, .. }
            | Job::SyncDav { account }
            | Job::SyncCalendars { account, .. }
            | Job::ImportPst { account, .. }
            | Job::StopImport { account }
            | Job::ResumeImport { account, .. }
            | Job::FileMessages { account, .. }
            | Job::Archive { account, .. }
            | Job::PutBack { account, .. }
            | Job::CompactDataFile { account }
            | Job::LocalFolderSizes { account }
            | Job::ServerFolderSizes { account }
            | Job::ListRecoverable { account, .. }
            | Job::RestoreRecoverable { account, .. }
            | Job::FolderPermissions { account, .. }
            | Job::Delegates { account, .. }
            | Job::ReceivedFor { account, .. }
            | Job::AnswerFor { account, .. }
            | Job::FindSharees { account, .. }
            | Job::ShareInvitations { account, .. }
            | Job::Subscriptions { account, .. }
            | Job::CopyFolder { account, .. }
            | Job::ExportPst { account, .. }
            | Job::GetRooms { account }
            | Job::FindCertificates { account, .. }
            | Job::SearchDirectory { account, .. }
            | Job::ExpandList { account, .. }
            | Job::Directory { account, .. }
            | Job::FetchCalendar { account, .. }
            | Job::GetAvailability { account, .. }
            | Job::GetMailTips { account, .. }
            | Job::WorkTime { account, .. } => account,
            Job::FetchUrl { .. }
            | Job::Discover { .. }
            // Not an account's yet (or not as it is): asked on a thread of its own.
            | Job::FindKdcs { .. }
            | Job::FindSignInPage { .. }
            | Job::StopFindingSignInPage
            | Job::StopCheck { .. }
            | Job::CheckAccount { .. }
            | Job::WorkOffline { .. }
            | Job::SetSync { .. }
            | Job::CheckUpdates
            | Job::ReadMessageFile { .. }
            | Job::SaveMsg { .. }
            | Job::AskLlm { .. }
            | Job::ListLlmModels { .. }
            | Job::SetLlmKey { .. }
            | Job::WebexSignIn { .. }
            | Job::WebexSignOut
            | Job::SetWebexSecret { .. }
            | Job::WebexCreate { .. }
            | Job::WebexUpdate { .. }
            | Job::WebexDelete { .. }
            | Job::NextcloudCheck { .. }
            | Job::NextcloudSignIn { .. }
            | Job::NextcloudCancelSignIn { .. }
            | Job::NextcloudSignInPassword { .. }
            | Job::NextcloudSignOut { .. }
            | Job::TalkCreate { .. }
            | Job::TalkUpdate { .. }
            | Job::TalkDelete { .. }
            | Job::StopSearch
            | Job::CheckRevocation { .. }
            | Job::FindHeldKeys { .. }
            | Job::Teams { .. }
            | Job::Talk { .. }
            | Job::WebexChat { .. }
            | Job::Cloud { .. } => "",
            Job::Transfer { job } => job.account(),
            Job::SignIn { account }
            | Job::ForgetSignIn { account }
            | Job::RevokeSignIn { account }
            | Job::ImportIdentity { account, .. }
            | Job::ForgetIdentity { account }
            | Job::ForgetOlderIdentity { account, .. }
            | Job::UseOlderIdentity { account, .. }
            | Job::Protect { account, .. }
            | Job::SealDraft { account, .. }
            | Job::UseHeldKey { account, .. }
            | Job::Pgp { account, .. }
            | Job::Decrypt { account, .. } => &account.id,
        }
    }
}

/// The most people a meeting is forwarded to at once ([`Job::ForwardEvent`], and the
/// invitation the engine mails itself).
pub const MAX_FORWARD: usize = 100;

/// A message of more bytes than this is shown by its text first, the whole message following
/// ([`Job::FetchTextFirst`]).
pub const TEXT_FIRST_OVER: u32 = 1 << 20;

/// An IMAP message of more bytes than this is shown by its text first: its structure
/// (`BODYSTRUCTURE`) tells its text from its files, a round trip that's quick next to a file of a
/// few hundred kilobytes.
pub const IMAP_TEXT_FIRST_OVER: u32 = 256 << 10;

/// The folder Exchange's public folders are listed under. They are the organisation's, often
/// huge (years of automatic reports): as in Outlook, only the ones made Favorites are kept in
/// sync in the background; another is read from the server when it is opened.
pub const PUBLIC_FOLDERS: &str = "Public Folders";

/// The folder an Exchange online archive is listed under when the server gives it no name of
/// its own (Autodiscover's `DisplayName`): the interface shows it in its own language.
pub const ONLINE_ARCHIVE: &str = "Online Archive";

/// An account's public folders kept in sync ([`PUBLIC_FOLDERS`]): the Favorites among them, a
/// list of paths the session writes with the account for its sync to read.
pub const FOLLOWED_PUBLIC_DOC: &str = "public-followed.json";

/// Why a subject change is refused when the copy with the new subject was put on an IMAP or
/// JMAP server and couldn't be taken away again (or wasn't found to be): the message is as it
/// was, and the copy may be beside it. The session keeps looking for that copy, so it never
/// comes in as new mail.
pub const COPY_STAYS: &str =
    "the copy with the new subject couldn't be taken away again, so it may still be beside the message, which was kept as it was";

/// How the account's thread says it gave up a change after the connection was lost each time it
/// was sent (what was lost follows, in brackets): the change may have been made in part (a
/// subject's copy put).
pub const GIVEN_UP: &str = "the connection was lost each time this change was sent, so it was given up";

/// Whether a folder path is one of Exchange's public folders (or the folder they're under).
pub fn is_public_folder(path: &str) -> bool {
    path.strip_prefix(PUBLIC_FOLDERS).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// How an account's connection is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SyncStatus {
    #[default]
    Offline,
    Connecting,
    Syncing {
        folder: String,
    },
    /// Connected and up to date as of `at` (Unix seconds).
    Online {
        at: i64,
    },
    /// The server refused the login: the user must enter the password again.
    NeedsPassword {
        error: String,
    },
    /// An answer named a server on a site the account doesn't trust (`site`): nothing went
    /// there, and the user is asked whether to allow it. Like `NeedsPassword`, the account waits
    /// to be started again.
    NeedsTrust {
        site: String,
    },
    /// The last attempt failed; the worker retries with back-off.
    Error {
        error: String,
    },
}

impl SyncStatus {
    pub fn is_online(&self) -> bool {
        matches!(self, SyncStatus::Online { .. } | SyncStatus::Syncing { .. })
    }
}

mod op;
pub use op::{CopyAhead, FieldChange, Op};
mod events;
pub use events::{Event, FileNames, HeldKey, ListChange, Revocation};
mod importing;
pub use importing::{
    IMPORT_DOC, IMPORT_FILE_CHANGED, IMPORT_FOLDERS_UNREAD, IMPORT_NO_JOURNAL, IMPORT_PIM_DOC, ImportJournal, ImportedFolder, MAX_IMPORT_FOLDERS,
    MAX_IMPORT_IDS,
};

mod check;
pub use check::{Checked, CheckedAt};
mod connections;
pub use connections::{SERVERS_TOLD_MAX, ServerRole, ServerTls};
mod copying;
pub use copying::transfer;
pub use copying::{COPY_BATCH, COPY_MAX_DEPTH, COPY_MAX_FOLDERS, COPY_MAX_MESSAGES, CopyMark};
mod permissions;
pub use permissions::{
    AnswerFor, AnsweredFor, DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, DelegateLevels,
    DelegateRefusal, DelegateStill, Delegates, DelegatesAnswer, DelegatesWrite, INVITATION_CHANGED, ItemAccess, Level, MAX_ASKED_FOR, MAX_DELEGATES,
    MAX_PERMISSIONS, MAX_SHARE_INVITATIONS, MAX_SHAREES, MAX_UNKNOWN_ENTRIES, MeetingDelivery, NO_SHARING, NOT_AS_SHOWN, PERMISSION_ADDRESS_BYTES,
    PERMISSION_EXTERNAL_BYTES, PERMISSION_NAME_CHARS, PERMISSION_SID_BYTES, PERMISSIONS_CHANGED, PUBLIC_LINK_APPEARED, Permission, PermissionChange,
    PermissionFolder, PermissionGap, PermissionSet, Principal, ReadAccess, ReceivedFor, Rights, Role, SHAREE_TEXT_CHARS, ShareAnswer,
    ShareInvitation, ShareInvitations, ShareReply, Sharees, Terms, TheirMeeting, Who, Whose, delegate_changes, delegate_gaps, everyone_widened,
    permission_changes, permission_gaps, permission_steps, shows_the_same,
};
mod pgp;
mod policy;
mod recover;
pub use pgp::{
    DRAFT_KEY_NOT_READY, DRAFT_NO_KEY, DRAFT_NOT_ENCRYPTED, NO_KEYCHAIN, NOT_FOR_YOU, NOT_IN_BROWSER, PgpChange, PgpSignature, PgpWork, Unavailable,
    Weakness,
};
pub use policy::{ArchiveTag, MAX_ARCHIVE_TAGS, MAX_TAG_DAYS, MAX_TAG_NAME, PolicyKind, is_tag_id};
pub use recover::{RECOVERABLE_MAX, RECOVERABLE_PAGE, Recoverable, RecoverableKind};
mod shared;
pub use crate::thread::sending::{
    COPY_IN_SENT, COPY_STAYED, MAX_COPY_FOLDER, MERGE_LOST, MERGE_NOT_WRITTEN, SEND_CUT_SHORT, SENT_WITHOUT_RECEIPT, SendOptions, SentCopy,
};
pub use shared::{GRAPH_MOVE_BETWEEN_REFUSED, REFUSAL_LOG_CHARS, SharedRefusal, TRASH_REFUSED, refusal_for_log};

mod vacation;
pub use vacation::{Vacation, clock_string, clock_time, is_day, local_moment, local_parts, moment};
pub mod cloud;
mod nextcloud;
pub use nextcloud::{
    NEXTCLOUD_SECRET, NextcloudCaps, NextcloudError, TALK_FOLDER, TALK_MAX_LENGTH, TalkFields, TalkMeeting, attachments_folder_or_default,
    nextcloud_secret, same_origin, talk_link, talk_link_parts, valid_nextcloud_base, valid_talk_token,
};
pub(crate) mod webex;
pub use webex::{WEBEX_REDIRECT_PORT, WEBEX_REDIRECT_URI, WebexError, WebexFields, WebexMeeting};

#[cfg(test)]
mod tests;
