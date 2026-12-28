// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An in-memory Exchange Web Services server on localhost, for tests: folders (distinguished
//! ids, a deep tree), messages (find, get with their MIME source, update, move with a new id,
//! delete), creating from MIME (drafts and sending), folder changes and automatic replies, signed
//! in with NTLM on a kept-open connection (or Basic, when set to).

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::Stop;

use crate::ews::{El, esc, parse, unb64};

pub const USER: &str = "riley";
pub const DOMAIN: &str = "CONTOSO";
pub const PASSWORD: &str = "pw";
/// A search for this meets a bug (it panics), once the server is being asked.
pub const PANICS: &str = "stumble";

#[derive(Clone, Debug)]
pub struct Fo {
    pub id: String,
    pub name: String,
    pub parent: String,
    pub class: String,
    /// The distinguished id (`inbox`, `sentitems`…).
    pub known: Option<String>,
    /// The other mailbox it belongs to (a shared one), or empty for the account's own.
    pub owner: String,
}

/// Another mailbox on the server (a shared one) and what the account may do with it.
#[derive(Clone, Debug)]
pub struct SharedBox {
    pub address: String,
    pub name: String,
    /// Autodiscover maps it to the account (full access with automapping), as Outlook opens it.
    pub automap: bool,
    /// Autodiscover names it by its Exchange address only (older servers): ResolveNames finds it.
    pub legacy: bool,
    /// The account has access to it.
    pub granted: bool,
}

#[derive(Clone, Debug)]
pub struct It {
    pub id: String,
    pub folder: String,
    pub raw: Vec<u8>,
    pub read: bool,
    pub flagged: bool,
    /// Its follow-up marked complete (`PidTagFlagStatus` 1; `flagged` is 2).
    pub complete: bool,
    /// When it was (`PidTagFlagCompleteTime`), as Exchange writes it.
    pub complete_time: Option<String>,
    /// Its follow-up's dates, reminder and title ([`fields::FollowUp`]).
    pub follow_up: fields::FollowUp,
    /// The last thing done with it: replied, forwarded (`PidTagLastVerbExecuted`…).
    pub verb: Verb,
    pub draft: bool,
    pub received: String,
    /// The voting buttons (`PidLidVerbStream`), when it has some.
    pub voting: Vec<u8>,
    /// The choice a vote carries (`PidLidVerbResponse`).
    pub vote: String,
    /// Its categories, by name (`item:Categories`).
    pub categories: Vec<String>,
    /// `item:ItemClass`.
    pub class: String,
}

/// The offline address book's folder on the fake server.
pub(crate) const OAB_PATH: &str = "/OAB/d4f244a8-a8ec-442a-87a3-5236f82cabdc/";

pub struct Data {
    pub folders: Vec<Fo>,
    pub items: Vec<It>,
    /// Appointments and contacts: (id, folder, the element as created).
    pub pim: Vec<(String, String, El)>,
    /// A repeating task marked complete stays as it is, no next made (a server that isn't
    /// Exchange); otherwise the server makes it, as Exchange does.
    pub leaves_series_done: bool,
    /// How a task repeats is taken without a word and not kept.
    pub drops_repeats: bool,
    /// MIME sources sent.
    pub sent: Vec<Vec<u8>>,
    /// The same as their recipients receive them (a server may take header fields off).
    pub delivered: Vec<Vec<u8>>,
    /// Votes sent: (subject, choice).
    pub votes: Vec<(String, String)>,
    /// (state, start, end, message)
    /// State, start, end, inside reply, outside reply, outside audience.
    pub oof: (String, String, String, String, String, String),
    /// Sign in with Basic instead of NTLM.
    pub basic: bool,
    /// The 401 offers only `NTLM` (no Negotiate): for the « Kerberos only » account's tests.
    pub ntlm_only: bool,
    /// The NTLM sign-in's account when it isn't the default one (domain, user): a Kerberos
    /// account falling back to NTLM signs in with its own name.
    pub ntlm_as: Option<(String, String)>,
    /// The NTLM sign-in's password when it isn't the default one.
    pub ntlm_password: Option<String>,
    /// Sign in with a bearer token instead (an OpenID Connect account): any `Bearer …` is
    /// taken, anything else (no header, Basic, NTLM) is refused with a `Bearer` challenge.
    /// The tokens seen and the refusals are counted, never written anywhere.
    pub bearer: bool,
    /// The one bearer token taken, as the fake issuer gave it out (grommunio's modes): a
    /// `Bearer` with another token is refused.
    pub bearer_expected: Option<String>,
    /// The EWS address the Autodiscover answer names, when it isn't this server's own.
    pub ews_url_said: Option<String>,
    /// The first bearer request is refused once with `error="invalid_token"`, then taken.
    pub bearer_refuse_once: bool,
    /// The first bearer request carrying this operation (its body has `<m:Op`) is refused once
    /// with `error="invalid_token"`, then taken.
    pub bearer_refuse_op: Option<String>,
    /// When set, `SyncFolderItems` is refused with this text as the `MessageText` — a hostile
    /// server's words, which must never reach a log.
    pub sync_refusal_text: Option<String>,
    /// When set, a refusal for a meeting's recipients says this as its `MessageText` — a hostile
    /// server's words, which must never reach a log or the saved error.
    pub recipient_refusal_text: Option<String>,
    /// When set, every EWS request is answered 302 with this `Location`, before any sign-in:
    /// a redirection the client must not carry a ticket to.
    pub redirect_302: Option<String>,
    /// When set, the server signs in with Kerberos only (plus NTLM when the mode offers it):
    /// a `Negotiate` token is checked against the fake KDC's tickets, and the 401 challenges
    /// are this mode's. The tokens are counted, never kept.
    pub kerberos: Option<server::KerberosOnly>,
    /// How many operation-named bearer requests were refused.
    pub bearer_op_refusals: usize,
    /// The bearer tokens each request carried, in order (test memory only).
    pub bearer_seen: Vec<String>,
    /// How many requests were refused 401 for want of the bearer token.
    pub bearer_refusals: usize,
    /// Answer every request with a chunked body, in pieces of seven bytes.
    pub chunked: bool,
    /// Operations asked for, in order.
    pub calls: Vec<String>,
    /// The messages whose files were asked about by their list alone (`item:Attachments`).
    pub files_listed: Vec<String>,
    /// Fields (`calendar:Recurrence`) it won't let be set on its appointments, as Exchange keeps
    /// some for itself on some items: a change setting one is refused (`ErrorInvalidPropertySet`,
    /// naming it). A changed occurrence's rule is refused so whatever this holds (issue #312).
    pub unsettable: Vec<String>,
    /// The fields each change of an appointment set or took off, in order.
    pub appointment_changes: Vec<Vec<String>>,
    /// The `UpdateItem` bodies asked for, as XML, in order.
    pub updates: Vec<String>,
    /// The `UpdateInboxRules` bodies asked for, as XML, in order.
    pub rule_updates: Vec<String>,
    /// Connections opened.
    pub connections: usize,
    /// NTLM handshakes done (one per connection).
    pub handshakes: usize,
    /// The next request on a signed-in connection is told to sign in again (a recycled
    /// connection), once.
    pub forget_sign_in: bool,
    /// The password was changed since: no sign-in succeeds any more (a connection already signed in
    /// goes on until `forget_sign_in`).
    pub password_changed: bool,
    /// The operation of each request whose sign-in was refused (the last step of an NTLM handshake
    /// whose password is wrong).
    pub refused_sign_ins: Vec<String>,
    /// Folders listed without their last change (as a server that doesn't keep it).
    pub no_commit_time: bool,
    /// The mailbox's limits in kilobytes (warning, sending, receiving), on its root folder.
    pub limits: Option<(u64, u64, u64)>,
    /// Outlook keeps its own copy of the rules: every change is refused until one removes it.
    pub outlook_rules: bool,
    /// Changes a `SyncFolderItems` answers at most (fewer than asked: to see the pages).
    pub sync_page: Option<usize>,
    /// The next request on a connection already used is met with the connection closed, unread
    /// (a connection the server closed for being idle), this many times.
    pub drop_kept: usize,
    /// A `FindItem` page never says it holds the last item (a server whose paging is cut short
    /// or inconsistent).
    pub wlinks_more: bool,
    /// A group made with `CreateItem` is stored but not given back by `FindItem` (a reread that
    /// diverges).
    pub hide_created_group: bool,
    /// The shortcuts hidden from `FindItem` by [`Data::hide_created_group`].
    pub hidden_wlinks: Vec<String>,
    /// The next requests are answered "busy" (`ErrorServerBusy`, back off 10 ms), this many times.
    pub busy: usize,
    /// What `GetItem` answers for these items: this error, or nothing at all when it's empty (an
    /// answer that leaves one out).
    pub unsaid: Vec<(String, &'static str)>,
    /// The next `FindFolder` requests are refused (`ErrorAccessDenied`), this many times.
    pub find_folder_fails: usize,
    /// The search for what messages are (`FindItem` on `item:ItemClass`): refused
    /// (`ErrorInvalidRestriction`), or met with the connection closed, unanswered, while set.
    pub kinds_refused: bool,
    pub kinds_cut: bool,
    /// The next messages sent (`CreateItem` sending, `SendItem`) are sent, then the connection
    /// closed before the answer (a laptop asleep, a VPN gone), this many times.
    pub sends_cut: usize,
    /// The EWS address, for Autodiscover's answer.
    pub url: String,
    /// People whose calendars this account may change (delegates with editor rights).
    pub editors: Vec<String>,
    /// People whose private items it may see, as the server says (`ViewPrivateItems`): it sends them
    /// whole to anyone all the same. Said to a request under Exchange 2013's version alone.
    /// `None`: a server that says nothing of it.
    pub sees_private: Option<Vec<String>>,
    /// The version the request being answered asks for.
    pub asked_version: String,
    /// Addresses this account may send from (Send As or Send on Behalf on them).
    pub send_as: Vec<String>,
    /// The address each message sent said it was from (`t:From`; empty: the account's own).
    pub sent_from: Vec<String>,
    /// The folder's rights say nothing of that (as some servers answer for another mailbox's
    /// calendar): only each item's rights do.
    pub item_rights_only: bool,
    /// Listing a mail folder's messages takes this long (a big mailbox's first sync).
    pub hold: Option<std::time::Duration>,
    /// Ids of folders listed with `PidTagAttributeHidden` true.
    pub flagged_hidden: Vec<String>,
    /// Messages whose source can't be had (the server fails on it).
    pub unreadable: Vec<String>,
    /// Folders of another mailbox the account may not read (none of its rights, or "folder
    /// visible" alone), by id: their rights say so (`Read` false), and reading them (their
    /// items, their changes, the folder itself but for a mailbox's root) is refused
    /// (`ErrorAccessDenied`), each refusal of their items or changes counted in `denied`. Exchange lists one only as a
    /// step on the way to a folder the account may read; grommunio lists them all
    /// ([`Grommunio::lists_unreadable_folders`]).
    pub no_read: Vec<String>,
    pub denied: usize,
    /// Folders are listed without their rights (`EffectiveRights`), as some servers do.
    pub rights_unsaid: bool,
    /// Appointments `GetItem` refuses (`ErrorAccessDenied`), by id: a colleague's occurrences
    /// Exchange wouldn't give, though their series came.
    pub refused: Vec<String>,
    /// Items `DeleteItem` refuses (`ErrorAccessDenied`), by id: they stay.
    pub undeletable: Vec<String>,
    /// Other mailboxes whose items `DeleteItem` won't put in their Deleted Items
    /// (`MoveToDeletedItems` refused, `ErrorAccessDenied`), by address; deleted for good, they go.
    pub trash_refused: Vec<String>,
    /// Moves between mailboxes, and the copies filed in their place ([`route::between::Between`]).
    pub between: route::between::Between,
    /// Items `DeleteItem` can't do now (`ErrorServerBusy`), by id, for as long as they are listed.
    pub delete_busy: Vec<String>,
    /// Mail deleted with `SoftDelete` (`deleting.rs`): in Recoverable Items, where Recover Deleted
    /// Items finds it. `HardDelete` leaves nothing the user can reach.
    pub recoverable: Vec<It>,
    /// Mail deleted with `HardDelete` (`deleting.rs`): purged, out of the user's reach.
    pub purged: Vec<It>,
    /// The server refuses to list Recoverable Items (`ErrorInvalidServerVersion`: Exchange 2007).
    pub refuse_recoverable: bool,
    /// People who stopped sharing their calendar with the account: every request naming their
    /// mailbox, or one of their items, is refused (`ErrorAccessDenied`).
    pub withdrawn: Vec<String>,
    /// Calendar folders the server refuses to read (`ErrorAccessDenied`), by id.
    pub refused_folders: Vec<String>,
    /// `SyncFolderItems` is refused in public folders (`ErrorInvalidOperation`), as Microsoft's
    /// reference of the operation says it isn't supported there.
    pub public_changes_refused: bool,
    /// How each `GetItem` asked for its items: `AllProperties`, `IdOnly`, `fields` (an
    /// appointment's fields named, `IdOnly` with them), or `MimeContent` (their whole sources).
    pub item_shapes: Vec<String>,
    /// Refuse a `GetItem` naming an appointment's fields, as a server whose schema doesn't know
    /// one of them does: the whole request (a SOAP fault, `ErrorSchemaValidation`), or (`each`)
    /// every item of it (`ErrorInvalidPropertyRequest`).
    pub refuse_fields: bool,
    pub refuse_fields_each: bool,
    /// Refuse a `GetItem` naming `item:Body` as a whole, the way `refuse_fields` does.
    pub refuse_text: bool,
    /// Refuse each item of a `GetItem` naming `item:Body`, the way `refuse_fields_each` does, with
    /// a `MessageText` saying so in words, as Exchange writes one.
    pub refuse_text_each: bool,
    /// What the server makes of `item:Preview`.
    pub previews: Previews,
    /// Refuse a sticky note made with its window's size (PidLidNoteWidth, PidLidNoteHeight), as a
    /// server whose schema won't take them might.
    pub refuse_note_size: bool,
    /// The public folder mailbox holding the public folders' content (Exchange 2013 and
    /// later): reading inside them is only answered when routed there.
    pub pf_mailbox: Option<String>,
    /// The public folder hierarchy mailbox (Exchange 2013 and later): listing public folders is
    /// only answered when routed there.
    pub pf_hierarchy: Option<String>,
    /// The Inbox rules Exchange keeps, as (id, name).
    pub rules: Vec<(String, String)>,
    /// The conditions of the rules made or set through `UpdateInboxRules`, by id, as written
    /// (`<t:Conditions>…</t:Conditions>`): listed with them.
    pub rule_conditions: Vec<(String, String)>,
    /// Whole rule elements, emitted as-is by GetInboxRules when any (tests of the raw parse).
    pub rules_raw: Vec<String>,
    /// GetInboxRules is refused with this message (EWS disabled, server down…).
    pub refuse_rules: Option<String>,
    /// The mailbox's delegates.
    pub delegation: route::permissions::delegates::Delegation,
    /// Meeting messages received for someone else, and the answers given in their name.
    pub answering: route::permissions::answering::Answering,
    /// The watch's signals: hidden folders (name, class), associated rule items (ids), and
    /// operations to refuse (the Inbox's permissions are `acl`'s).
    pub hidden_folders: Vec<(String, String)>,
    pub associated: Vec<String>,
    pub refuse_ops: Vec<String>,
    /// How many pages the watch's reads (hidden folders, associated items) asked for.
    pub watch_pages: usize,
    /// The request's `X-PublicFolderMailbox` header.
    routed: String,
    /// Other mailboxes on the server.
    pub shared: Vec<SharedBox>,
    /// The `X-AnchorMailbox` header of each request about a shared mailbox's folders.
    pub anchors: Vec<String>,
    /// The request's `X-AnchorMailbox` header.
    anchored: String,
    /// A shared mailbox's items are answered only when anchored to it, as a server in another
    /// database than the account's does.
    pub anchored_items: bool,
    /// Where each request for a whole source was sent: its `X-PublicFolderMailbox` header, else
    /// its `X-AnchorMailbox` one (empty: the account's own mailbox).
    pub source_routes: Vec<String>,
    /// Outlook's navigation shortcuts, as items of the Common Views folder (hidden ones).
    pub wlinks: Vec<String>,
    /// The name the server gives its Common Views folder, in the mailbox's language (empty:
    /// "Common Views", as [MS-OXOSFLD] 2.2.1 names it).
    pub common_views_name: String,
    /// The directory: (X.500 name, address).
    pub directory: Vec<(String, String)>,
    /// The Global Address List: (name, address), found by the start of a name or an address.
    pub people: Vec<(String, String)>,
    /// Each address's `MailboxType` (`PublicDL`, `GroupMailbox`…), as (address, type): `Mailbox`
    /// for one not listed.
    pub mailbox_types: Vec<(String, String)>,
    /// The account's contact groups (`PrivateDL`, no address of their own): (name, item id).
    pub contact_groups: Vec<(String, String)>,
    /// Items someone else changes just before the next change asked of each: by id, as they are
    /// then.
    pub changed_since: Vec<(String, El)>,
    /// A contact's or group's change is answered as made, and isn't.
    pub drops_members: bool,
    /// A new contact group is made without its members.
    pub makes_groups_empty: bool,
    /// A contact group read says nothing of its members, whether read or expanded.
    pub unsaid_members: bool,
    /// The members of each list, by the list's address or a contact group's item id: (name, address).
    pub list_members: Vec<(String, Vec<(String, String)>)>,
    /// The `SearchScope` of each `ResolveNames` asked.
    pub scopes: Vec<String>,
    /// How much of each person it asked for: its `ContactDataShape`, empty when none.
    pub shapes: Vec<String>,
    /// The `User-Agent` of each request.
    pub agents: Vec<String>,
    /// The scheme each request's `Authorization` named (`""`: none), in order: what went before
    /// the server's challenge.
    pub authorizations: Vec<String>,
    /// The request lines that came with no `Authorization`.
    pub no_auth: Vec<String>,
    /// Refuse (HTTP 403) every request naming another `User-Agent`: a server that lets in only
    /// the clients it knows.
    pub only_agent: Option<String>,
    /// Answer item searches (the mail sync) only after this long: a mailbox taking minutes.
    pub slow_sync: Option<std::time::Duration>,
    /// Hold every item search until a test sets this back to `None` (or this long has passed):
    /// a sync surely still running while something else is asked. How many are held now is in
    /// `held_searches`.
    pub sync_gate: Option<std::time::Duration>,
    pub held_searches: usize,
    /// Give messages' whole sources only after this long (a big attachment on a slow line).
    pub slow_sources: Option<std::time::Duration>,
    /// Answer `GetFolder` (a folder's counts, the first step of reading it) only after this long.
    pub slow_counts: Option<std::time::Duration>,
    /// Answer the `GetFolder` that begins reading one of the mailbox's own folders, its Inbox
    /// and the folders Exchange names aside, only after this long: a big mailbox's full sync, a
    /// minute and more (issue #145); and how many were answered so.
    pub slow_mail_folders: Option<std::time::Duration>,
    pub slow_mail_folders_done: usize,
    /// Answer the next item search in a calendar or a contact folder only after this long: the
    /// calendars' and contacts' sync of a big mailbox. Taken by that search.
    pub slow_pim: Option<std::time::Duration>,
    /// Answer `GetItem` asking for items' properties only after this long (a busy server); how
    /// many are being answered so, and the most at the same time.
    pub slow_items: Option<std::time::Duration>,
    pub items_in_flight: usize,
    pub most_items_in_flight: usize,
    /// A `GetItem` giving appointments or contacts takes this long for each one (the server
    /// working each out: 12 ms for a colleague's, 29/10), and how many it gave in all.
    pub pim_item_cost: Option<std::time::Duration>,
    pub pim_given: usize,
    /// Folders Exchange keeps hidden (PidTagAttributeHidden), by id.
    pub hidden: Vec<String>,
    /// How each appointment created or changed asked the guests to be told
    /// (`SendMeetingInvitations`, `SendMeetingInvitationsOrCancellations`), in order.
    pub meeting_sends: Vec<String>,
    /// How each appointment or occurrence deleted asked the guests to be told
    /// (`SendMeetingCancellations`), with its item, in order.
    pub cancellations: Vec<(String, String)>,
    /// Guests Exchange won't send a meeting to (`ErrorInvalidRecipients`), by address.
    pub refused_guests: Vec<String>,
    /// Meetings answered (Outlook's buttons): the item, how (`AcceptItem`…), and whether the
    /// organizer was sent the answer.
    pub answers: Vec<(String, String, bool)>,
    /// The words each of them carried (its `Body`, as text; empty for none), and the folder one
    /// kept unsent went to, in order.
    pub answer_notes: Vec<(String, String)>,
    /// Items whose copy isn't given (`ErrorInternalServerError`), once for each time they're listed.
    pub unread_copies: Vec<String>,
    /// Answers to meetings are refused with this code, text and `MessageXml` content, and not
    /// given.
    pub refuse_answers: Option<(String, String, String)>,
    /// The room lists the organisation set up (name, address) — none on most on-premises
    /// servers — and the rooms (name, address, the list's address).
    pub room_lists: Vec<(String, String)>,
    pub rooms: Vec<(String, String, String)>,
    /// `GetRoomLists` isn't available on this server (refused as an invalid operation).
    pub rooms_refused: bool,
    /// Mailboxes whose free/busy this account may not read (`ErrorNoFreeBusyAccess`).
    pub no_freebusy: Vec<String>,
    /// Busy stretches besides the calendars' items: (address, start, end, `BusyType`, subject).
    pub taken: Vec<(String, String, String, String, String)>,
    /// The `GetUserAvailability` requests seen: the addresses asked about and the window.
    pub availability_asked: Vec<(Vec<String>, String, String)>,
    pub work_time: route::work_time::WorkTime,
    /// What the server says about recipients (`GetMailTips`), by address.
    pub mail_tips: Vec<quatrelle_model::scheduling::MailTip>,
    /// The `GetMailTips` requests seen: the sender and the addresses asked about.
    pub mail_tips_asked: Vec<(String, Vec<String>)>,
    /// `GetMailTips` isn't available on this server (refused as an invalid operation).
    pub mail_tips_refused: bool,
    /// Addresses the server answers MailTips under another of the recipient's (asked, answered
    /// as): its main address rather than the one typed.
    pub mail_tips_known_as: Vec<(String, String)>,
    /// Questions answered with an automatic reply not ready yet (`PendingMailTips`) before it is.
    pub mail_tips_pending: u32,
    /// The server tells of changes as they happen (streaming notifications); without it
    /// `Subscribe` is refused, as by a server older than Exchange 2010 SP1.
    pub streaming: bool,
    /// The subscriptions it has: their ids and the folders each is for (`None`: all of the
    /// account's own). One taken away is forgotten, as by a server restarted.
    pub subscriptions: Vec<(String, Option<Vec<String>>)>,
    /// How long one answer of notifications stays open.
    pub stream_for: std::time::Duration,
    /// An answer of notifications says nothing, not even its status and headers, until it has
    /// something to tell or its time is up: EWS doesn't say when they come.
    pub stream_head_held: bool,
    /// The `Cookie` each answer of notifications was asked with.
    pub stream_cookies: Vec<String>,
    /// The `ConnectionTimeout` (minutes) each answer of notifications was asked with.
    pub stream_timeouts: Vec<String>,
    /// How long a change waits before it's told of, its time the change's (a server that sends
    /// its notifications in batches, late, in the middle of an answer).
    pub notify_late: std::time::Duration,
    /// Outlook's master category list (the `CategoryList` configuration's XML), when it made one.
    pub category_list: Option<String>,
    /// The `Host` each request named (`127.0.0.1:port`, `localhost:port`), as it came: two sites
    /// reaching this one server.
    pub hosts: Vec<String>,
    /// Autodiscover sends an address elsewhere (`RedirectAddr`): (asked, where to ask instead).
    pub redirect_addr: Vec<(String, String)>,
    /// What each subscription last told of: what changed since is told when it's next asked,
    /// as a subscription keeps its notifications between two answers.
    told: std::collections::HashMap<String, streaming::Seen>,
    /// Its reminders (issue #40), and whether it's older than Exchange 2013.
    pub reminders: reminders::Reminders,
    /// The attachments `GetAttachment` was asked for, by id, in order.
    pub attachments_given: Vec<String>,
    /// `CreateAttachment` is refused (`ErrorAttachmentSizeLimitExceeded`).
    pub refuses_attachments: bool,
    /// The account's online archive (`archive.rs`), when it has one: Autodiscover names it.
    pub archive: Option<archive::ArchiveBox>,
    /// The archive policy: the tags it offers and the tag each message and folder carries (`policy.rs`).
    pub policy: Policy,
    /// Each listing of a mail folder's items (`FindItem`): the folder, the offset and how many
    /// were asked for at most.
    pub found_in: Vec<(String, usize, usize)>,
    /// The folders whose items' properties or sources were given (`GetItem`), one for each item.
    pub given_from: Vec<String>,
    /// The folders asked for their changes (`SyncFolderItems`), one for each request.
    pub synced: Vec<String>,
    /// What a test scripts on the lists of shared mailboxes, public folders and the archive (`route/folders.rs`).
    pub zones: route::folders::ZoneScript,
    /// Folders' permissions, and what a test scripts on them (`route/permissions.rs`).
    pub acl: route::permissions::Acl,
    /// Where it answers as a grommunio server does rather than as Exchange (`route/grommunio.rs`).
    pub grommunio: Grommunio,
    /// A folder copied or moved into itself or a folder inside it is taken, not refused as
    /// Exchange refuses it: a server that leaves the check to its clients.
    pub takes_into_itself: bool,
    /// Such a copy or move was asked of it.
    pub took_into_itself: bool,
    /// Messages sent for later (Delay Delivery), held in the Outbox until their time, and what a
    /// test scripts on them (`route/deferred.rs`).
    pub deferred: route::deferred::Deferred,
    /// What each message sent asked for beside its source, in order (`route/options.rs`).
    pub asked: Vec<route::options::Asked>,
    /// Its MAPI over HTTP, which a message sent for later is submitted through (`route/mapi.rs`).
    pub mapi: route::mapi::Mapi,
    /// What the directory keeps of people besides their name: an address, and its `Contact`'s
    /// elements, given when it's asked for all of it (`directory.rs`).
    pub details: Vec<(String, String)>,
    /// The offline address book's folder ([`OAB_PATH`]): its files, by name; and those asked for.
    pub offline_book: Vec<(String, Vec<u8>)>,
    pub offline_asked: Vec<String>,
    next: u32,
}

/// An item's categories as Exchange lists them (nothing for none).
pub(super) fn categories_xml(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!("<t:Categories>{}</t:Categories>", names.iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect::<String>())
}

/// A mailbox's Exchange address (its LegacyDN), as older servers name it.
fn legacy_dn(address: &str) -> String {
    format!("/o=Contoso/ou=Exchange Administrative Group/cn=Recipients/cn={}", address.split('@').next().unwrap_or(address))
}

/// The public folder content mailbox's GUID, as `PR_REPLICA_LIST` names it.
pub const PF_GUID: &str = "1ec2a236-ed93-4f88-b9c6-33e63fa4aa44";

impl Default for Data {
    fn default() -> Data {
        let mut d = Data {
            leaves_series_done: false,
            drops_repeats: false,
            unread_copies: Vec::new(),
            folders: Vec::new(),
            items: Vec::new(),
            pim: Vec::new(),
            sent: Vec::new(),
            delivered: Vec::new(),
            votes: Vec::new(),
            oof: ("Disabled".into(), String::new(), String::new(), String::new(), String::new(), "All".into()),
            basic: false,
            ntlm_only: false,
            ntlm_as: None,
            ntlm_password: None,
            chunked: false,
            calls: Vec::new(),
            files_listed: Vec::new(),
            unsettable: Vec::new(),
            appointment_changes: Vec::new(),
            updates: Vec::new(),
            rule_updates: Vec::new(),
            connections: 0,
            handshakes: 0,
            forget_sign_in: false,
            password_changed: false,
            refused_sign_ins: Vec::new(),
            drop_kept: 0,
            wlinks_more: false,
            hide_created_group: false,
            hidden_wlinks: Vec::new(),
            no_commit_time: false,
            limits: None,
            outlook_rules: false,
            sync_page: None,
            busy: 0,
            unsaid: Vec::new(),
            find_folder_fails: 0,
            kinds_refused: false,
            kinds_cut: false,
            sends_cut: 0,
            url: String::new(),
            editors: Vec::new(),
            sees_private: Some(Vec::new()),
            asked_version: String::new(),
            send_as: Vec::new(),
            sent_from: Vec::new(),
            item_rights_only: false,
            hold: None,
            flagged_hidden: Vec::new(),
            unreadable: Vec::new(),
            no_read: Vec::new(),
            denied: 0,
            rights_unsaid: false,
            refused: Vec::new(),
            undeletable: Vec::new(),
            trash_refused: Vec::new(),
            between: Default::default(),
            delete_busy: Vec::new(),
            recoverable: Vec::new(),
            purged: Vec::new(),
            refuse_recoverable: false,
            withdrawn: Vec::new(),
            refused_folders: Vec::new(),
            public_changes_refused: false,
            item_shapes: Vec::new(),
            refuse_fields: false,
            refuse_fields_each: false,
            refuse_text: false,
            refuse_text_each: false,
            previews: Previews::default(),
            refuse_note_size: false,
            pf_mailbox: None,
            pf_hierarchy: None,
            rules: Vec::new(),
            rule_conditions: Vec::new(),
            rules_raw: Vec::new(),
            refuse_rules: None,
            delegation: Default::default(),
            answering: Default::default(),
            hidden_folders: Vec::new(),
            associated: Vec::new(),
            refuse_ops: Vec::new(),
            watch_pages: 0,
            routed: String::new(),
            shared: Vec::new(),
            anchors: Vec::new(),
            anchored: String::new(),
            anchored_items: false,
            source_routes: Vec::new(),
            wlinks: Vec::new(),
            common_views_name: String::new(),
            directory: Vec::new(),
            people: Vec::new(),
            mailbox_types: Vec::new(),
            contact_groups: Vec::new(),
            changed_since: Vec::new(),
            drops_members: false,
            makes_groups_empty: false,
            unsaid_members: false,
            list_members: Vec::new(),
            scopes: Vec::new(),
            shapes: Vec::new(),
            agents: Vec::new(),
            authorizations: Vec::new(),
            no_auth: Vec::new(),
            bearer: false,
            bearer_expected: None,
            ews_url_said: None,
            bearer_refuse_once: false,
            bearer_refuse_op: None,
            sync_refusal_text: None,
            recipient_refusal_text: None,
            bearer_op_refusals: 0,
            bearer_seen: Vec::new(),
            redirect_302: None,
            kerberos: None,
            bearer_refusals: 0,
            only_agent: None,
            slow_sync: None,
            sync_gate: None,
            held_searches: 0,
            slow_sources: None,
            slow_counts: None,
            slow_mail_folders: None,
            slow_mail_folders_done: 0,
            slow_pim: None,
            slow_items: None,
            items_in_flight: 0,
            most_items_in_flight: 0,
            pim_item_cost: None,
            pim_given: 0,
            hidden: Vec::new(),
            meeting_sends: Vec::new(),
            cancellations: Vec::new(),
            refused_guests: Vec::new(),
            answers: Vec::new(),
            answer_notes: Vec::new(),
            refuse_answers: None,
            room_lists: Vec::new(),
            rooms: Vec::new(),
            rooms_refused: false,
            no_freebusy: Vec::new(),
            taken: Vec::new(),
            availability_asked: Vec::new(),
            work_time: route::work_time::WorkTime::default(),
            mail_tips: Vec::new(),
            mail_tips_asked: Vec::new(),
            mail_tips_refused: false,
            mail_tips_known_as: Vec::new(),
            mail_tips_pending: 0,
            streaming: false,
            subscriptions: Vec::new(),
            stream_for: std::time::Duration::from_secs(2),
            stream_head_held: false,
            stream_cookies: Vec::new(),
            stream_timeouts: Vec::new(),
            notify_late: std::time::Duration::ZERO,
            category_list: None,
            hosts: Vec::new(),
            redirect_addr: Vec::new(),
            told: std::collections::HashMap::new(),
            reminders: Default::default(),
            attachments_given: Vec::new(),
            refuses_attachments: false,
            archive: None,
            policy: Policy::default(),
            found_in: Vec::new(),
            given_from: Vec::new(),
            synced: Vec::new(),
            zones: Default::default(),
            acl: Default::default(),
            grommunio: Default::default(),
            takes_into_itself: false,
            took_into_itself: false,
            deferred: Default::default(),
            asked: Vec::new(),
            mapi: Default::default(),
            details: Vec::new(),
            offline_book: Vec::new(),
            offline_asked: Vec::new(),
            next: 0,
        };
        d.folders.push(Fo {
            id: "ROOT".into(),
            name: "Top of Information Store".into(),
            parent: String::new(),
            class: "IPF.Note".into(),
            known: Some("msgfolderroot".into()),
            owner: String::new(),
        });
        d
    }
}

impl Data {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    pub fn folder(&mut self, name: &str, parent: Option<&str>, known: Option<&str>, class: &str) -> String {
        let id = self.id("F");
        self.folders.push(Fo {
            id: id.clone(),
            name: name.into(),
            parent: parent.unwrap_or("ROOT").into(),
            class: class.into(),
            known: known.map(str::to_string),
            owner: String::new(),
        });
        id
    }

    /// Another mailbox on the server with its root, Inbox and Outbox: its Inbox's id.
    pub fn shared_mailbox(&mut self, b: SharedBox) -> String {
        let owner = b.address.to_ascii_lowercase();
        let make = |d: &mut Data, name: &str, parent: &str, known: Option<&str>| {
            let id = d.id("S");
            d.folders.push(Fo {
                id: id.clone(),
                name: name.into(),
                parent: parent.into(),
                class: "IPF.Note".into(),
                known: known.map(str::to_string),
                owner: owner.clone(),
            });
            id
        };
        let root = make(self, "Top of Information Store", "", Some("msgfolderroot"));
        let inbox = make(self, "Inbox", &root, Some("inbox"));
        make(self, "Outbox", &root, Some("outbox"));
        self.shared.push(b);
        inbox
    }

    /// A folder in a shared mailbox, under `parent`.
    pub fn shared_folder(&mut self, owner: &str, name: &str, parent: &str) -> String {
        let id = self.id("S");
        self.folders.push(Fo {
            id: id.clone(),
            name: name.into(),
            parent: parent.into(),
            class: "IPF.Note".into(),
            known: None,
            owner: owner.to_ascii_lowercase(),
        });
        id
    }

    /// The shared mailbox an element names (`<t:Mailbox>`), if it's one; `Err` when the account
    /// has no access to it.
    fn shared_of(&self, el: &El) -> Option<Result<String, ()>> {
        let who = el.find("Mailbox").and_then(|m| m.text_of("EmailAddress"))?.to_ascii_lowercase();
        let b = self.shared.iter().find(|b| b.address.eq_ignore_ascii_case(&who))?;
        Some(if b.granted { Ok(who) } else { Err(()) })
    }

    pub fn deliver(&mut self, folder: &str, raw: &[u8], read: bool, received: &str) -> String {
        let id = self.id("I");
        self.items.push(It {
            id: id.clone(),
            folder: folder.into(),
            raw: raw.to_vec(),
            read,
            flagged: false,
            complete: false,
            complete_time: None,
            follow_up: Default::default(),
            verb: Verb::default(),
            draft: false,
            received: received.into(),
            voting: Vec::new(),
            vote: String::new(),
            categories: Vec::new(),
            class: "IPM.Note".into(),
        });
        id
    }

    pub fn by_name(&self, name: &str) -> Option<&Fo> {
        self.folders.iter().find(|f| f.name == name)
    }

    fn folder_id(&self, el: &El) -> Option<String> {
        match el.name.as_str() {
            "FolderId" => el.attr("Id").map(str::to_string),
            // Another mailbox's folder: its items are kept as `mailbox:<address>`.
            "DistinguishedFolderId" if el.child("Mailbox").is_some() && self.shared_of(el).is_some() => {
                let owner = self.shared_of(el)?.ok()?;
                let known = el.attr("Id")?;
                self.folders.iter().find(|f| f.owner == owner && f.known.as_deref() == Some(known)).map(|f| f.id.clone())
            }
            "DistinguishedFolderId" if el.child("Mailbox").is_some() => {
                let who = el.find("EmailAddress").map(|e| e.text.to_ascii_lowercase())?;
                // Its calendar's items as `mailbox:<address>`, its contacts' and tasks' with the name.
                let id = match el.attr("Id") {
                    Some(known @ ("contacts" | "tasks")) => format!("mailbox:{who}:{known}"),
                    _ => format!("mailbox:{who}"),
                };
                self.pim.iter().any(|(_, f, _)| *f == id).then_some(id)
            }
            "DistinguishedFolderId" => {
                let known = el.attr("Id")?;
                let owner = self.owner_of_known(known);
                self.folders.iter().find(|f| f.owner == owner && f.known.as_deref() == Some(known)).map(|f| f.id.clone())
            }
            _ => None,
        }
    }

    /// Whether listing under this folder goes unanswered: the public folders, asked without
    /// being routed to the hierarchy mailbox.
    fn unrouted_hierarchy(&self, folder: &str) -> bool {
        self.pf_hierarchy.as_ref().is_some_and(|m| *m != self.routed) && self.public_ids().iter().any(|p| p == folder)
    }

    /// Whether a request for this folder's content goes unanswered: a public folder, asked
    /// without being routed to the mailbox holding it.
    fn unrouted(&self, folder: &str) -> bool {
        self.pf_mailbox.as_ref().is_some_and(|m| *m != self.routed) && self.public_ids().iter().any(|p| p == folder)
    }

    /// Whether a request for this folder's content goes unanswered: a shared mailbox's, asked
    /// without being anchored to it.
    fn unanchored(&self, folder: &str) -> bool {
        self.anchored_items && self.folders.iter().any(|f| f.id == folder && !f.owner.is_empty() && !f.owner.eq_ignore_ascii_case(&self.anchored))
    }

    /// The public folders root and everything under it.
    fn public_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.folders.iter().filter(|f| f.known.as_deref() == Some("publicfoldersroot")).map(|f| f.id.clone()).collect();
        let mut i = 0;
        while let Some(id) = ids.get(i).cloned() {
            ids.extend(self.folders.iter().filter(|f| f.parent == id).map(|f| f.id.clone()));
            i += 1;
        }
        ids
    }

    /// Whether this account may change an item: anything of its own, and someone else's only where
    /// they made it an editor.
    fn may_change(&self, id: &str) -> bool {
        match self.pim.iter().find(|(i, _, _)| i == id).and_then(|(_, f, _)| f.strip_prefix("mailbox:")) {
            Some(who) => self.editors.iter().any(|e| e == who),
            None => true,
        }
    }

    fn pim_folder(&self, f: Option<&El>) -> bool {
        let Some(id) = f.and_then(|f| self.folder_id(f)) else { return false };
        id.starts_with("mailbox:") || self.folders.iter().any(|x| x.id == id && x.class != "IPF.Note")
    }
}

/// An element as XML again (for items kept as they were created).
fn xml(e: &El) -> String {
    let attrs: String = e.attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
    let inner: String = e.kids.iter().map(xml).collect();
    format!("<t:{0}{attrs}>{1}{inner}</t:{0}>", e.name, esc(&e.text))
}

mod archive;
mod attachments;
mod calendar_folders;
mod deleting;
mod directory;
mod fields;
use fields::field_uri_is_known;
mod meetings;
mod occurrences;
mod policy;
mod reminders;
mod route;
pub use route::permissions::answering::{Received, Taken};
pub use route::permissions::delegates::Delegation;
pub(crate) use route::{GromAuth, Grommunio, mapi};
mod server;
mod streaming;
mod syncing;
mod tasks;

pub use archive::ArchiveBox;
pub use fields::Previews;
pub use fields::{FollowUp, Verb};
use fields::{MICROSOFT_FIELDS, fields_named, flag_xml, take_flag_update};
pub use policy::{
    ARCHIVE_DAY, DELETE_DAY, Policy, TAG_DELETE, TAG_FIVE, TAG_HIDDEN, TAG_MARK, TAG_NEVER, TAG_OFF_ARCHIVE, TAG_OFF_DELETE, TAG_WEEK, TAG_YEAR,
};
pub use server::{FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, Server, accept, ap_options, authenticator_in, binding_md5, serve, serve_on};

#[cfg(test)]
mod tests;
