// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the network layer reports back to the engine.

use super::*;
use crate::Addressee;

/// The names of the files of some messages, a line each.
pub type FileNames = Vec<(MessageKey, String)>;

/// What the network layer reports back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    Status {
        account: String,
        status: SyncStatus,
    },
    /// The folder list (with counts) changed.
    Folders {
        account: String,
        folders: Vec<Folder>,
    },
    /// What [`Job::Archive`](crate::Job::Archive) did: `moved` pairs each message's key (now gone
    /// from the account, or on its way out through the journal) with its key in the Archives
    /// account; `kept` are those left where they were, with why (a message, in English).
    Archived {
        account: String,
        moved: Vec<(crate::MessageKey, crate::MessageKey)>,
        kept: Vec<(crate::MessageKey, String)>,
    },
    /// What [`Job::PutBack`](crate::Job::PutBack) did: `back` are the archived messages the server
    /// has again, with their UID there when it is known; `kept` stay in Archives, with why.
    PutBack {
        account: String,
        back: Vec<(crate::MessageKey, Option<u32>)>,
        kept: Vec<(crate::MessageKey, String)>,
    },
    /// A folder's cached contents changed on disk: reload it.
    FolderChanged {
        account: String,
        folder: String,
    },
    /// A sync changed a folder's list on disk, and what changed is told: the folder in memory
    /// and the list on screen take it as they are, rather than reading all of the folder again
    /// ([`Event::FolderChanged`] stays for what can't be told so: a first sync, a folder
    /// numbered anew, more changed than [`ListChange`] carries).
    FolderSynced {
        account: String,
        folder: String,
        change: Box<ListChange>,
    },
    /// A page of a folder's older mail read on the server ([`Job::Older`]), not kept; `more`
    /// when the server has more past it; `error` when it couldn't be asked.
    Older {
        account: String,
        folder: String,
        items: Vec<crate::Summary>,
        more: bool,
        error: Option<String>,
    },
    /// What the server found for a search (whole messages, ready to show), merged with what the
    /// local index found; `error` when it couldn't be asked (offline, a transport without one).
    Found {
        account: String,
        query: String,
        items: Vec<crate::Summary>,
        error: Option<String>,
    },
    /// The names of the files of messages a server's search was asked about (`attachment:`), told
    /// before what it found ([`Event::Found`], [`Event::ServerSearched`]).
    FileNames {
        names: FileNames,
    },
    /// The servers found more for a search by files' names than was checked, so an older message
    /// that answers may be missing: told before what was found ([`Event::Found`],
    /// [`Event::ServerSearched`]).
    SearchCut {
        account: String,
        query: String,
    },
    /// A message's source arrived (it is cached on disk too).
    Body {
        key: MessageKey,
        raw: Vec<u8>,
    },
    /// A message downloaded: its summary as the cached folder has it now, filled in from its
    /// source (its preview, files, conversation). The folder in memory takes it, rather than
    /// reading all of the folder again.
    Filled {
        summary: Box<crate::Summary>,
    },
    /// A big message's text arrived ahead of the whole message: `raw` is a source holding the
    /// text and the list of files to come, not kept on disk. [`Event::Body`] follows.
    TextFirst {
        key: MessageKey,
        raw: Vec<u8>,
    },
    BodyFailed {
        key: MessageKey,
        error: String,
    },
    Sent {
        account: String,
        id: u64,
    },
    SendFailed {
        account: String,
        id: u64,
        error: String,
        /// The server was handed the whole message and never said whether it took it: it may
        /// have gone, so it isn't said "Not sent", and nothing sends it again by itself.
        #[serde(default)]
        unconfirmed: bool,
    },
    /// A message sent with Delay Delivery is the server's to send now ([`crate::AccountConfig::server_holds_delayed`]):
    /// it waits in the account's Outbox on the server until `at` (Unix seconds), and was taken
    /// out of Quatrelle's own Outbox.
    ServerHolds {
        account: String,
        id: u64,
        at: i64,
    },
    /// A message asking for a delivery receipt wasn't handed to the outgoing server, which offers
    /// none: nothing went, and the user says whether it goes without.
    NoReceipts {
        account: String,
        id: u64,
    },
    /// The message couldn't be sent yet (offline, or the server asked to try later): it waits in
    /// the Outbox and goes out when the account is back online.
    Queued {
        account: String,
        id: u64,
        error: String,
    },
    /// The mail merge `mailing`'s messages left wait in the Outbox, or on the server they're asked
    /// back from: it asked for it, or couldn't be reached (`again`: worth trying again in a while;
    /// not a refused sign-in, nor a sender it takes nothing from).
    MailingWaits {
        account: String,
        mailing: u64,
        error: String,
        again: bool,
    },
    /// What's written down in `account`'s Outbox of its mail merges changed: what became of
    /// messages their server had.
    MailingsChanged {
        account: String,
    },
    /// What waited in account `from`'s Outbox is in `account`'s now ([`Job::HandOverOutbox`]):
    /// `moved` messages, once `from`'s connections had ended. `error`: some couldn't be moved
    /// yet; they stay in `from`'s files, to be moved when Quatrelle next starts.
    ///
    /// [`Job::HandOverOutbox`]: crate::Job::HandOverOutbox
    OutboxHandedOver {
        account: String,
        from: String,
        moved: usize,
        error: Option<String>,
    },
    /// A message the server can't change in place was replaced by a changed copy, checked on the
    /// server before the message was deleted ([`Op::SetSubject`], issue #392): it's `to` now,
    /// where it was `from`. `kept`: the message couldn't be deleted after its copy was put, so
    /// both are there (one too many, never none), and this says why. `to` the same as `from`:
    /// made with no copy (the message gone, or its subject the one asked already), so none is
    /// coming.
    Replaced {
        from: MessageKey,
        to: MessageKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<String>,
    },
    /// A mailbox change could not be applied on the server (it was rolled back locally). Never told to the user
    /// when it's Quatrelle's own tidying ([`Op::is_tidying`]).
    OpFailed {
        account: String,
        op: Op,
        error: String,
    },
    /// Changes waiting that couldn't be read were never sent: the first that couldn't, and every
    /// one made after it (`count` files), are kept aside, as they are, in the account's
    /// `ops-aside/`, never read as changes again. What they made here isn't the server's.
    OpsSetAside {
        account: String,
        count: usize,
    },
    /// The archive and retention policy tags the account's server offers (Exchange), read once a session; none
    /// when it has none or refuses.
    ArchiveTags {
        account: String,
        tags: Vec<crate::ArchiveTag>,
    },
    /// The archive policy tag a message carries (`None`: it follows its folder's) and the day the
    /// server plans to move it, its retention policy tag and the day the server plans to delete
    /// it, as `YYYY-MM-DD`, read when it was opened.
    ArchiveTagRead {
        key: MessageKey,
        tag: Option<String>,
        date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retention_tag: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retention_date: Option<String>,
    },
    /// Quatrelle's recent releases (newest first), or why they couldn't be had.
    Releases {
        releases: Vec<Release>,
        error: Option<String>,
    },
    /// A downloaded picture (`data`), or why it couldn't be fetched.
    Fetched {
        url: String,
        data: Option<Vec<u8>>,
        error: Option<String>,
    },
    /// What [`Job::FetchCalendar`] read: the calendar (`ics`) with the version the server named,
    /// unchanged since the one asked about, or why it couldn't be read.
    CalendarFetched {
        account: String,
        calendar: String,
        ics: Option<String>,
        etag: String,
        modified: String,
        unchanged: bool,
        error: Option<String>,
    },
    /// Server settings found for an address (`None`: nothing published; guess instead).
    /// `unverified`: the servers were named through DNS records nothing vouches for, off the
    /// address's own domain; they are shown and confirmed before a password goes to them.
    Discovered {
        email: String,
        config: Option<Box<AccountConfig>>,
        source: String,
        #[serde(default)]
        unverified: bool,
    },
    /// How an account's settings checked ([`Job::CheckAccount`] with this `check`): its incoming
    /// server (IMAP, POP, JMAP or Exchange) and its outgoing one (SMTP).
    AccountChecked {
        check: u64,
        incoming: Checked,
        outgoing: Checked,
    },
    /// What a Kerberos sign-in would need for the address ([`Job::FindKdcs`]): the realm proposed
    /// for it and the controllers the realm's DNS names, most preferred first; `None` when no
    /// candidate answered offering `Negotiate`. No credential was sent to get this.
    KdcsProposed {
        email: String,
        proposal: Option<crate::addr::kerberos::KerberosProposal>,
    },
    /// The page an address's organisation signs its accounts in on ([`Job::FindSignInPage`] with
    /// this `find`): the issuer its Exchange server announces, or `None` when it announces none
    /// that can be proposed. Nothing was sent to the issuer yet: the user confirms it first.
    /// `password`: that server takes a password too.
    SignInPageFound {
        find: u64,
        email: String,
        issuer: Option<String>,
        password: bool,
    },
    /// Show this page in the browser (an OAuth sign-in page).
    OpenUrl {
        url: String,
    },
    /// An OAuth account is signed in (its token is in the keychain): start it. `user` is who
    /// the provider says signed in, when it said.
    SignedIn {
        account: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
    /// How much of the account's space on the server is used and its limit, in bytes (`limit`
    /// 0: no limit published).
    Quota {
        account: String,
        used: u64,
        limit: u64,
    },
    /// What the connections to the account's servers showed in this run, every server joined so
    /// far (at most [`SERVERS_TOLD_MAX`](crate::job::SERVERS_TOLD_MAX)): it replaces the list before.
    Connections {
        account: String,
        servers: Vec<crate::job::ServerTls>,
    },
    /// The shared mailboxes added to an Exchange or Microsoft 365 account that its last folder
    /// listing couldn't open, by address, and why (none: every one opened).
    SharedRefused {
        account: String,
        refused: Vec<(String, SharedRefusal)>,
    },
    /// The account's automatic replies as the server has them; `None` with an error when it
    /// offers none (or they couldn't be read or changed).
    Vacation {
        account: String,
        vacation: Option<Vacation>,
        error: Option<String>,
    },
    /// The server's rules were read, or brought up to date: the id each of Quatrelle's rules has
    /// there (by name), the rules it didn't make (Outlook's own, the server's web page, a Sieve
    /// script) as the server keeps them, the ids of the rules removed, or why it couldn't be
    /// done.
    ServerRules {
        account: String,
        /// Answering a change, one for each rule it wrote, in its order: with no id (`""`), the
        /// rule waits (its folder isn't on the server) and is still to be sent.
        ids: Vec<(String, String)>,
        #[serde(default)]
        others: Vec<crate::organize::ForeignRule>,
        cleared: Vec<String>,
        error: Option<String>,
        /// Every rule the server listed, Quatrelle's own and nameless ones included, reduced
        /// for the audit (`rulewatch`): the watch never looks at a filtered list.
        #[serde(default)]
        watch: Vec<crate::organize::rulewatch::Rule>,
        /// It answers a read (the rule watch's, the one on connecting, the list read back after a
        /// change went through), not a change: its error changed nothing on the server, and isn't
        /// a change refused.
        #[serde(default)]
        read: bool,
        /// The change it answers, by the number its job gave ([`Job::rule_change`](super::Job::rule_change));
        /// `None`: a read. With `read` and an error, the change was made and the list couldn't be
        /// read back after it, or it was lost before it went (its connection stopped).
        #[serde(default)]
        change: Option<u64>,
        /// The rules the server has now, read again after it refused a change to Quatrelle's:
        /// some of the change may be done (Graph writes rule by rule). `None`: not read.
        #[serde(default)]
        now: Option<Vec<crate::organize::ForeignRule>>,
    },
    /// Whether Outlook keeps its own copy of an Exchange mailbox's rules, as the last read of them
    /// said (`OutlookRuleBlobExists`): Exchange changes them only once that copy is removed, which
    /// loses the rules Outlook keeps turned off or runs only on its computer, so a change is asked
    /// about first (issue #214).
    OutlookRulesCopy {
        account: String,
        kept: bool,
    },
    /// Whether the rules Quatrelle keeps in an IMAP account's Sieve script don't run, as the last
    /// read of the scripts said (issue #243): another program made its own script the one that
    /// runs (SOGo's "Manage everything in SOGo"), or none runs. They run again when asked, the
    /// other program's filters with them.
    RulesNotRunning {
        account: String,
        not_running: bool,
    },
    /// The watch's other signals, as the server gave them (each with its own error).
    SignalsFetched {
        account: String,
        signals: crate::organize::rulewatch::signals::Signals,
    },
    /// A person's photo: its bytes and type (`image/jpeg`), or why there is none. The one of a
    /// contact's own item (its id in `contact`, as it was asked for), or else the one the
    /// directory keeps for the address.
    Photo {
        email: String,
        contact: Option<String>,
        media: String,
        data: Vec<u8>,
        error: Option<String>,
    },
    /// One of an appointment's files fetched from the server ([`crate::Job::FetchEventFile`]): its
    /// bytes, or why it couldn't be.
    EventFile {
        ask: u64,
        data: Vec<u8>,
        error: Option<String>,
    },
    /// A CalDAV / CardDAV sync's result, to merge.
    DavSynced {
        account: String,
        sync: Box<crate::pim::DavSync>,
    },
    /// The account's calendar or address book server leads to a site (a registrable domain) the
    /// account doesn't trust: nothing was sent there, and the account's calendars and contacts
    /// wait until the user answers (the account starts again if the site is allowed).
    TrustAsked {
        account: String,
        site: String,
    },
    /// What [`Job::FileMessages`] did: how many went into the folder, and the files that
    /// couldn't (their names, and why).
    MessagesFiled {
        account: String,
        folder: String,
        added: usize,
        failed: Vec<(String, String)>,
    },
    /// A message file read ([`Job::ReadMessageFile`]): the message, or why it can't be read.
    MessageFileRead {
        path: String,
        raw: Result<Vec<u8>, String>,
    },
    /// Messages written as Outlook message files ([`Job::SaveMsg`](super::Job::SaveMsg)): the files
    /// there are, and what isn't and why (each a path, unless none could be tried).
    MsgSaved {
        ask: u64,
        saved: Vec<String>,
        failed: Vec<String>,
    },
    /// How a data file import is going (`done`: finished, stopped or failed with `error`). The
    /// folders come as [`Event::Folders`] first. `messages` of `total` (`None`: the file's counts
    /// couldn't be read) are in, the folder being read is `folder` (its path; empty before the
    /// first and at the end); `stopped`: it ended because it was asked to
    /// ([`Job::StopImport`](super::Job::StopImport)), and can be gone on with.
    Imported {
        account: String,
        messages: usize,
        skipped: usize,
        total: Option<usize>,
        folder: String,
        stopped: bool,
        done: bool,
        error: Option<String>,
    },
    /// How far Compact Now has come ([`Job::CompactDataFile`]): making smaller what an earlier
    /// version kept uncompressed (`done` of `total` files looked at; the window goes on as ever),
    /// then, `in_place`, compacting with the data file had to itself.
    CompactProgress {
        account: String,
        in_place: bool,
        done: u64,
        total: u64,
    },
    /// A data file compacted: its size before and after, what making attachments smaller saved
    /// first (`recompressed`, bytes as kept), whether the drive hadn't the room for that
    /// (`no_room`: only compacted), or why it couldn't be.
    Compacted {
        account: String,
        before: u64,
        after: u64,
        #[serde(default)]
        recompressed: u64,
        #[serde(default)]
        no_room: bool,
        error: Option<String>,
    },
    /// The size of each of an account's folders ([`Job::LocalFolderSizes`], or with `server`
    /// [`Job::ServerFolderSizes`]), from the top down, and the mailbox's limits where the
    /// server tells them; or why they couldn't be read.
    FolderSizes {
        account: String,
        server: bool,
        folders: Vec<FolderSize>,
        quota: Option<MailboxQuota>,
        error: Option<String>,
    },
    /// A page of Recoverable Items ([`Job::ListRecoverable`]): the items from `offset` on, whether
    /// the server has `more`, or why they couldn't be read.
    Recoverable {
        account: String,
        ask: u64,
        offset: u32,
        items: Vec<Recoverable>,
        more: bool,
        error: Option<String>,
    },
    /// What a step of [`Job::CopyFolder`] did, with its `ask` back: `copied` messages more
    /// (none counted for a whole copy), `last` the highest UID of `from` copied so far,
    /// `validity` how `from` is numbered, `made` whether `to` is there now, `more` when `from`
    /// has more to copy, `mark` where the server stands after the step (IMAP). `error`: why the
    /// step failed; `lost` when the connection went (the step is tried again once it's back),
    /// else a refusal (the copy stops there). Nothing is taken from `from` either way.
    FolderCopied {
        account: String,
        ask: u64,
        from: String,
        to: String,
        copied: u32,
        last: u32,
        validity: u32,
        made: bool,
        more: bool,
        error: Option<String>,
        lost: bool,
        #[serde(default)]
        mark: super::CopyMark,
    },
    /// The server's folders with their subscriptions ([`Job::Subscriptions`]): `None` when they
    /// couldn't be listed, and why; `done`, the changes the server took (some of those asked for,
    /// when one failed); `only`, as set now.
    Subscriptions {
        account: String,
        ask: u64,
        folders: Option<Vec<crate::addr::subscriptions::ServerFolder>>,
        done: Vec<(String, bool)>,
        only: Option<bool>,
        error: Option<String>,
    },
    /// A folder's permissions ([`Job::FolderPermissions`]): what the server lists now (after the
    /// write, when one was asked), whether the write was done, and why reading or writing failed.
    FolderPermissions {
        account: String,
        ask: u64,
        read: Option<PermissionSet>,
        wrote: bool,
        error: Option<String>,
    },
    /// The mailbox's delegates ([`Job::Delegates`]): what the server lists now, and what came of
    /// the changes when some were asked.
    Delegates {
        account: String,
        ask: u64,
        answer: Box<super::DelegatesAnswer>,
    },
    /// Whom meeting messages were received for ([`Job::ReceivedFor`]), each as its server says, or
    /// why it couldn't be asked.
    ReceivedFor {
        account: String,
        ask: u64,
        told: Vec<(MessageKey, Result<super::ReceivedFor, String>)>,
    },
    /// What came of an answer given in someone else's name ([`Job::AnswerFor`]), and how the
    /// meeting is in their calendar now, when it was looked at.
    AnsweredFor {
        account: String,
        ask: u64,
        key: MessageKey,
        outcome: super::AnsweredFor,
        now: Option<super::ReceivedFor>,
    },
    /// The calendars shared with the account's owner that wait for their answer
    /// ([`Job::ShareInvitations`]; `None` when they aren't known), whether an answer given was
    /// taken, and why reading or answering failed.
    ShareInvitations {
        account: String,
        ask: u64,
        read: Option<super::ShareInvitations>,
        done: bool,
        error: Option<String>,
    },
    /// Whom the server found to share a folder with ([`Job::FindSharees`]).
    Sharees {
        account: String,
        ask: u64,
        found: super::Sharees,
        error: Option<String>,
    },
    /// What [`Job::RestoreRecoverable`] did: the ids it dealt with (`purge`: deleted for good,
    /// else back in Deleted Items), or why it stopped (some may be done all the same).
    RecoverableDone {
        account: String,
        ask: u64,
        done: Vec<String>,
        purge: bool,
        error: Option<String>,
    },
    /// How an export to a data file is going (`done`: finished, or failed with `error`).
    Exported {
        account: String,
        messages: usize,
        skipped: usize,
        /// Messages a data file already there had (by `Message-ID`), not written again.
        #[serde(default)]
        already: usize,
        /// Occurrences of series whose rule Outlook can't keep, each written as an appointment
        /// of its own.
        #[serde(default)]
        occurrences: usize,
        /// Calendar items, contacts, notes and tasks changed since a data file added to had
        /// them, written in place of their earlier copies.
        #[serde(default)]
        replaced: usize,
        done: bool,
        error: Option<String>,
    },
    /// A vote went (`error` `None`), or why it didn't.
    Voted {
        key: MessageKey,
        choice: String,
        error: Option<String>,
    },
    /// A draft nothing could keep: the server refused it (or the account is offline) and this
    /// computer's disk refused its copy. It comes back whole, to be opened in a window again,
    /// `error` saying why: a draft is never gone without being on the server, on the disk or on
    /// the screen. `encrypt`: the message was to be encrypted, and its draft couldn't be
    /// ([`DRAFT_NOT_ENCRYPTED`](super::DRAFT_NOT_ENCRYPTED)): it opens again still to be.
    DraftReturned {
        account: String,
        raw: Vec<u8>,
        error: String,
        #[serde(default)]
        encrypt: bool,
    },
    /// Something the user should see in the status bar.
    Notice {
        account: String,
        message: String,
    },
    /// Where a draft whose save just ended went when not to Drafts (kept on this computer, and
    /// why): said as a notice, unless the session saved that draft on its own while it was being
    /// written, when the message says it was saved.
    DraftNotice {
        account: String,
        message: String,
    },
    /// The categories the account's server keeps, as Outlook made them (Exchange's master
    /// category list): each name, and its colour in Quatrelle's palette when it has one.
    Categories {
        account: String,
        categories: Vec<(String, Option<u8>)>,
    },
    /// What the server found for a [`Job::SearchServer`]: the messages, now in their folders'
    /// lists, or why it couldn't search. Sent as they're found (more to come until `done`).
    ServerSearched {
        account: String,
        query: String,
        keys: Vec<MessageKey>,
        error: Option<String>,
        done: bool,
    },
    /// The rooms the server offers ([`Job::GetRooms`]): its room lists and the rooms in them
    /// (none when the organisation set no lists up, which many on-premises servers haven't),
    /// or why they couldn't be read.
    Rooms {
        account: String,
        lists: Vec<crate::scheduling::RoomList>,
        rooms: Vec<crate::scheduling::Room>,
        error: Option<String>,
    },
    /// When people and rooms are busy over a window ([`Job::GetAvailability`]): one entry per
    /// address asked about, in that order, each with its own refusal when the server gave
    /// one; `error` when the whole request failed.
    Availability {
        account: String,
        from: i64,
        to: i64,
        people: Vec<crate::scheduling::Availability>,
        error: Option<String>,
    },
    /// What the server says about the recipients [`Job::GetMailTips`] asked about (Outlook's
    /// MailTips), with its `ask` back: one entry per recipient with something to tell, or why the
    /// whole request failed.
    MailTips {
        account: String,
        ask: u64,
        tips: Vec<crate::scheduling::MailTip>,
        error: Option<String>,
    },
    /// The work time an account's mailbox keeps ([`Job::WorkTime`]): `None` without an error
    /// when it has none (Outlook never set one); with one, it couldn't be read or changed (an
    /// account whose server keeps none says so). `written`: it's the mailbox's after Quatrelle's
    /// was written, as the server keeps it. `request`: the [`Job::WorkTime`]'s it answers.
    WorkTime {
        account: String,
        request: u64,
        work: Option<crate::pim::work_hours::WorkHours>,
        error: Option<String>,
        written: bool,
    },
    /// The language model's answer to [`Job::AskLlm`], or why there's none.
    LlmAnswered {
        id: u64,
        text: String,
        error: Option<String>,
    },
    /// The models the server at `url` offers ([`Job::ListLlmModels`]), or why they're not known.
    LlmModels {
        url: String,
        models: Vec<String>,
        error: Option<String>,
    },
    /// Webex's sign-in is done ([`Job::WebexSignIn`]): who signed in, when Webex said, or why
    /// it failed. `me`: who the chat is for, when its permissions were asked for and given.
    WebexSignedIn {
        user: Option<String>,
        #[serde(default)]
        me: Option<webex::chat::WebexMe>,
        error: Option<WebexError>,
    },
    /// The meeting [`Job::WebexCreate`] made, or why there's none.
    WebexCreated {
        ask: u64,
        meeting: Option<WebexMeeting>,
        error: Option<WebexError>,
    },
    /// The meeting [`Job::WebexUpdate`] changed, as Webex now has it, or why it couldn't.
    WebexUpdated {
        id: String,
        meeting: Option<WebexMeeting>,
        error: Option<WebexError>,
    },
    /// Whether [`Job::WebexDelete`] deleted its meeting.
    WebexDeleted {
        id: String,
        error: Option<WebexError>,
    },
    /// What the account's Nextcloud server offers ([`Job::NextcloudCheck`]), or why that's unknown.
    /// `token_user` is the user's id on the server when the account's own access token (OpenID
    /// Connect) signed the check.
    NextcloudChecked {
        account: String,
        caps: Option<NextcloudCaps>,
        error: Option<NextcloudError>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token_user: Option<String>,
    },
    /// A Nextcloud sign-in is done: who signed in (the server's name for them), or why not.
    /// `server` is the one it was made on, as the job's settings named it: a sign-in that ends
    /// after the account's server changed is undone there, never kept for another.
    NextcloudSignedIn {
        account: String,
        server: String,
        user: Option<String>,
        error: Option<NextcloudError>,
    },
    /// Whether [`Job::NextcloudSignOut`] forgot the sign-in.
    NextcloudSignedOut {
        account: String,
        error: Option<NextcloudError>,
    },
    /// The conversation [`Job::TalkCreate`] made, or why there's none.
    TalkCreated {
        ask: u64,
        meeting: Option<TalkMeeting>,
        error: Option<NextcloudError>,
    },
    /// Whether [`Job::TalkUpdate`] changed its conversation.
    TalkUpdated {
        link: String,
        error: Option<NextcloudError>,
    },
    /// Whether [`Job::TalkDelete`] deleted its conversation.
    TalkDeleted {
        link: String,
        error: Option<NextcloudError>,
    },
    /// What the address book keeps for each address asked about ([`Job::FindCertificates`]):
    /// its certificates (DER, none when it has none), or why it couldn't be asked.
    DirectoryCertificates {
        account: String,
        found: Vec<(String, Vec<Vec<u8>>)>,
        error: Option<String>,
    },
    /// Who the directory has for `query` ([`Job::SearchDirectory`]), `more` when it has others it
    /// didn't give; or why it couldn't be asked.
    DirectoryPeople {
        account: String,
        query: String,
        people: Vec<Addressee>,
        more: bool,
        error: Option<String>,
    },
    /// The members of the list [`Job::ExpandList`] asked about (its `address` or `item_id`, as
    /// asked), each with its kind (a list in it stays a list); `more` when the server gave only
    /// part of them, `total` how many it says the list has; or why it couldn't be asked.
    ListExpanded {
        account: String,
        address: String,
        item_id: Option<String>,
        members: Vec<Addressee>,
        more: bool,
        total: usize,
        error: Option<String>,
    },
    /// What the organisation's address book says to `ask` ([`Job::Directory`]), or why it doesn't.
    Directory {
        account: String,
        ask: crate::addr::directory::DirectoryAsk,
        answer: Result<crate::addr::directory::DirectorySaid, crate::addr::directory::DirectoryNo>,
    },
    /// What [`Job::ImportIdentity`] kept: the certificate that signs and encrypts and its issuers
    /// (DER), and the older ones kept only to read mail encrypted to them (each one's certificate);
    /// or why not. A certificate older than the one in use is kept for reading only.
    Identity {
        account: String,
        chain: Vec<Vec<u8>>,
        older: Vec<Vec<u8>>,
        /// The certificate just kept went among the older ones (it's older than the one in use).
        for_reading: bool,
        error: Option<String>,
    },
    /// A message [`Job::Protect`] signed and/or encrypted, ready to send, or why it couldn't be.
    Protected {
        account: String,
        id: u64,
        raw: Option<Private>,
        error: Option<String>,
    },
    /// What [`Job::Decrypt`] found inside (a MIME entity); `ask`: the asking's number;
    /// `authenticated`: it was encrypted with AES-GCM, so it can't have been changed on the way.
    Decrypted {
        key: MessageKey,
        #[serde(default)]
        ask: u64,
        content: Option<Private>,
        authenticated: bool,
        error: Option<String>,
    },
    /// What [`Job::FindHeldKeys`] found, or why it couldn't look.
    HeldKeys {
        keys: Vec<HeldKey>,
        error: Option<String>,
    },
    /// What [`Job::CheckRevocation`] heard about `cert` (DER, the chain's first).
    Revocation {
        cert: Vec<u8>,
        status: Revocation,
    },
    /// The account's own OpenPGP keys after [`Job::Pgp`] (imported, made, extended, used or
    /// forgotten): their public parts (binary), the one that signs and decrypts first; `changed`:
    /// what was just done; or why it couldn't be done (nothing was).
    PgpKeys {
        account: String,
        keys: Vec<Vec<u8>>,
        changed: Option<PgpChange>,
        error: Option<String>,
    },
    /// What [`PgpWork::Decrypt`] found inside (a MIME entity), what a signature in it says, and
    /// the public keys attached inside (binary, a few at most), to be learnt as those outside are;
    /// `ask`: the asking's number.
    PgpDecrypted {
        key: MessageKey,
        #[serde(default)]
        ask: u64,
        content: Option<Private>,
        signature: Option<PgpSignature>,
        keys: Vec<Vec<u8>>,
        error: Option<String>,
    },
    /// [`PgpWork::Backup`] wrote key `fingerprint`'s backup, or why it couldn't.
    PgpBackedUp {
        account: String,
        fingerprint: String,
        error: Option<String>,
    },
    /// What the Teams worker reports ([`Job::Teams`]). Its key in JSON is `teams`: `event` is
    /// this enum's tag.
    Teams {
        #[serde(rename = "teams")]
        event: teams::Event,
    },
    /// What the Talk worker reports ([`Job::Talk`]). Its key in JSON is `talk`.
    Talk {
        #[serde(rename = "talk")]
        event: talk::Event,
    },
    /// What the Webex worker reports ([`Job::WebexChat`]); `run`: the start it is of. Its key in JSON is
    /// `webex`.
    WebexChat {
        run: u64,
        #[serde(rename = "webex")]
        event: webex::chat::Event,
    },
    /// What a job on the user's Nextcloud files came to ([`Job::Cloud`]). Its key in JSON is
    /// `cloud`.
    Cloud {
        #[serde(rename = "cloud")]
        event: cloud::Event,
    },
    /// How a step of a transfer went ([`Job::Transfer`]). Its key in JSON is `transfer`.
    Transfer {
        #[serde(rename = "transfer")]
        event: transfer::Event,
    },
}

/// What saves of a folder's list changed in it ([`Event::FolderSynced`]): the messages come or
/// changed, as the list on disk has them now, and the numbers gone; with what the list holds
/// after, to check the folder in memory against (it reads the folder again when they differ).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListChange {
    /// The numbering the list is under.
    pub validity: u32,
    /// Messages come or changed, whole.
    pub upserts: Vec<crate::Summary>,
    /// Numbers gone from the list.
    pub removed: Vec<u32>,
    /// How many messages the list holds after.
    pub count: usize,
    /// [`ListChange::print`] of the numbers the list holds after.
    pub print: u64,
}

impl ListChange {
    /// A print of a set of message numbers that doesn't depend on their order: two lists with
    /// the same numbers have the same print (a list that lost a message and gained another
    /// has another one, but for one chance in 2⁶⁴).
    pub fn print(uids: impl IntoIterator<Item = u32>) -> u64 {
        uids.into_iter().fold(0u64, |sum, uid| {
            // SplitMix64's finalizer: each number spread over all 64 bits.
            let mut z = u64::from(uid).wrapping_add(0x9e37_79b9_7f4a_7c15);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            sum.wrapping_add(z ^ (z >> 31))
        })
    }
}

/// A certificate with its private key held where Quatrelle can't read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldKey {
    /// What it's called there (the card's label, the keychain's name).
    pub label: String,
    /// The certificate (DER).
    pub cert: Vec<u8>,
    /// Where the key is, for the network layer to find it again (opaque here).
    pub at: String,
}

/// Whether a certificate's authority withdrew it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Revocation {
    /// Not withdrawn; the answer holds until `until` (Unix seconds), when it says.
    Good { until: Option<i64> },
    /// Withdrawn at `at` (Unix seconds).
    Revoked { at: i64 },
    /// No answer to go by (none given, or none to trust), and why.
    Unknown { why: String },
}
