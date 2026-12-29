// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange Web Services: the transport for Exchange servers run by an organisation itself
//! (on-premises Exchange 2010 SP2 and later) that don't offer IMAP, behind the same
//! [`Job`](quatrelle_model::Job)/[`Event`](quatrelle_model::Event) interface as the others.
//!
//! Every request is a SOAP call over HTTPS to the server's `/EWS/Exchange.asmx`, signed in with
//! NTLMv2 ([`crate::ntlm`], on a connection kept open, as NTLM signs in the connection) or Basic
//! authentication, whichever the server offers. Mail: folders (`FindFolder`), the newest
//! messages of a folder (`FindItem`), their details (`GetItem`), MIME sources, changes
//! (`UpdateItem`, `MoveItem`, `DeleteItem`, folder operations), drafts and sending
//! (`CreateItem` from MIME) and automatic replies (`Get`/`SetUserOofSettings`). Item ids are
//! numbered the JMAP transport's way ([`jmap::State`]); an item that moves gets a new id in
//! Exchange, so it's a new message in its new folder.
//!
//! Answers are hostile input: sizes, depth and counts are capped, nothing here panics.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use quatrelle_mime as mime;
use quatrelle_model::{
    FieldChange, Flag, Flags, FolderRole, MessageKey, Op, SendOptions, Sensitivity, SentCopy, Summary, expiry, sort_newest_first, utf7,
};
use quatrelle_store::{FolderState, Store};

use crate::http::{self, Conn, Request, Response};
use crate::jmap::{self, Mailbox, State, VALIDITY};
use crate::sync::{SyncOptions, SyncReport, WordQuery, fill_from_source};
use crate::{NetError, Result};
use quatrelle_model::job::SharedRefusal;
use quatrelle_model::organize::{Condition, Rule, RuleAction};
use quatrelle_model::voting;

/// The EWS address of an account whose server Autodiscover finds.
pub const AUTODISCOVER: &str = quatrelle_model::EWS_AUTODISCOVER;

/// Why a bearer client's 401 is final when the server offers no `Bearer` challenge: its words,
/// matched so the worker doesn't refresh and replay once for nothing.
pub(crate) const EWS_NO_BEARER: &str = "this server no longer takes your organisation's sign-in";

/// What an account that signs in with a password says when the server announces its
/// organisation's sign-in page alone.
pub const EWS_NO_PASSWORD: &str = "this server takes no password, only your organisation's own sign-in page (OpenID Connect)";
/// Largest answer accepted (message sources come base64-encoded inside).
const MAX_ANSWER: usize = 96 << 20;
/// Items asked about in one request.
const BATCH: usize = 50;
const MAX_FOLDERS: usize = 5000;
/// Public folders: how deep the tree is walked, and how many are listed.
const PUBLIC_DEPTH: usize = 6;
const MAX_PUBLIC: usize = 500;
/// The folder Exchange's public folders are listed under.
pub use quatrelle_model::PUBLIC_FOLDERS;

/// The follow-up fields' property ids in their property sets ([MS-OXPROPS] 1.3.2), named once
/// here and shared with the fake server, so an id written to the server can be checked against
/// the number written in clear in a test: PSETID_Task `PidLidTaskStartDate` 0x8104,
/// `PidLidTaskDueDate` 0x8105; PSETID_Common `PidLidReminderTime` 0x8502, `PidLidReminderSet`
/// 0x8503, `PidLidCommonStart` 0x8516, `PidLidCommonEnd` 0x8517, `PidLidFlagRequest` 0x8530,
/// `PidLidReminderSignalTime` 0x8560, `PidLidToDoTitle` 0x85A4.
pub(crate) const PID_LID_TASK_START_DATE: u32 = 0x8104;
pub(crate) const PID_LID_TASK_DUE_DATE: u32 = 0x8105;
pub(crate) const PID_LID_REMINDER_TIME: u32 = 0x8502;
pub(crate) const PID_LID_REMINDER_SET: u32 = 0x8503;
pub(crate) const PID_LID_COMMON_START: u32 = 0x8516;
pub(crate) const PID_LID_COMMON_END: u32 = 0x8517;
pub(crate) const PID_LID_FLAG_REQUEST: u32 = 0x8530;
pub(crate) const PID_LID_REMINDER_SIGNAL_TIME: u32 = 0x8560;
pub(crate) const PID_LID_TO_DO_TITLE: u32 = 0x85A4;

/// An `ExtendedFieldURI` for a property of a distinguished set, by its [MS-OXPROPS] id.
pub(crate) fn lid_uri(set: &str, id: u32, kind: &str) -> String {
    format!("<t:ExtendedFieldURI DistinguishedPropertySetId=\"{set}\" PropertyId=\"{id}\" PropertyType=\"{kind}\"/>")
}
/// Elements read from one answer at most, and how deep.
const MAX_ELEMENTS: usize = 500_000;
const MAX_DEPTH: usize = 64;

/// Messages kept of one folder at most, when all of them are asked for.
const MAX_KEPT: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scheme {
    /// Not known yet: the first answer says.
    Unknown,
    Basic,
    /// NTLM, under the name the server offered (`NTLM` or `Negotiate`).
    Ntlm(&'static str),
    /// Kerberos, under `Negotiate` (an account whose « logon security » is Négocier or Kerberos):
    /// one token with the AP-REQ, made through the confirmed KDCs, sent with the request whole.
    Kerberos,
    /// A bearer token (an OpenID Connect account's): every request carries it, no handshake,
    /// and Basic or NTLM is never tried for this client.
    Bearer,
}

/// A connection kept open, and whether NTLM signed it in. They go together: a sign-in noted
/// apart from its connection outlived it when the connection dropped (a timeout, a server that
/// closed it), and the next request went out unsigned on a new one, its 401 read as a wrong
/// password.
struct Kept {
    conn: Conn,
    signed_in: bool,
}

/// How long Exchange may ask to be left alone (`ErrorServerBusy`'s `BackOffMilliseconds`)
/// before the request is tried again here; longer, and it's left for later.
const MAX_BACK_OFF: std::time::Duration = std::time::Duration::from_secs(60);

/// What requests cost, added up: how many, the time waiting for the server (from asking to the
/// first line of its answer), receiving the answers, and reading them; and their size. Said in
/// the log for what takes long (a calendar read), to tell the server's part from Quatrelle's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Timing {
    pub requests: u32,
    pub server: std::time::Duration,
    pub receiving: std::time::Duration,
    pub reading: std::time::Duration,
    pub bytes: usize,
}

impl Timing {
    /// Both added up.
    #[must_use]
    pub fn and(self, o: Timing) -> Timing {
        Timing {
            requests: self.requests.saturating_add(o.requests),
            server: self.server.saturating_add(o.server),
            receiving: self.receiving.saturating_add(o.receiving),
            reading: self.reading.saturating_add(o.reading),
            bytes: self.bytes.saturating_add(o.bytes),
        }
    }

    /// What was spent since `before` (taken from the same session).
    #[must_use]
    pub fn since(self, before: Timing) -> Timing {
        Timing {
            requests: self.requests.saturating_sub(before.requests),
            server: self.server.saturating_sub(before.server),
            receiving: self.receiving.saturating_sub(before.receiving),
            reading: self.reading.saturating_sub(before.reading),
            bytes: self.bytes.saturating_sub(before.bytes),
        }
    }
}

/// An EWS session: the address, who signs in (the password sealed), and the connection (kept open for NTLM).
pub struct Client {
    url: String,
    /// The server's gate ([`requests::Gate`]), held while this session or a sibling lives: what
    /// it remembers (the passwords the server took) isn't let go with the gates no one holds.
    gate: std::sync::Arc<requests::Gate>,
    user: String,
    password: quatrelle_shield::Sealed,
    conn: RefCell<Option<Kept>>,
    scheme: RefCell<Scheme>,
    /// The bearer token (scheme [`Scheme::Bearer`]), sealed; never logged.
    bearer: RefCell<Option<quatrelle_shield::Sealed>>,
    /// The account's Kerberos settings (realm and confirmed controllers), when it has any:
    /// the « logon security » choice decides whether `Negotiate` tries Kerberos.
    kerberos: Option<quatrelle_model::addr::kerberos::KerberosConfig>,
    /// The account's own address (automatic replies are asked for by it).
    email: String,
    /// The public folder mailbox requests are routed to (`X-AnchorMailbox` and
    /// `X-PublicFolderMailbox`), while reading a public folder's content.
    route: RefCell<Option<String>>,
    /// Public folder mailboxes found by Autodiscover: GUID → address.
    pf_mailboxes: RefCell<HashMap<String, String>>,
    /// Other people's addresses as the directory has them (see [`Client::address_of`]).
    addresses: Box<RefCell<HashMap<String, String>>>,
    /// The directory's answer for an X.500 name, once asked: a calendar group's read and each of
    /// its moves ask for the same people again and again otherwise (`ews_pim`'s shortcuts).
    resolved_names: RefCell<HashMap<String, Option<String>>>,
    /// Who's in each address asked about as a group ([`Client::group_people`]), `None` for one
    /// that isn't a group's: a calendar that can't be read is asked about once on a connection,
    /// not at every sync.
    groups: RefCell<HashMap<String, Option<Vec<String>>>>,
    /// The account's public folder hierarchy mailbox (Autodiscover's PublicFolderInformation),
    /// once asked: `None` inside when there is none.
    pf_hierarchy: RefCell<Option<Option<String>>>,
    /// The public folder mailboxes holding the public folders' content (their GUIDs, from the
    /// folders' PR_REPLICA_LIST): a request one of their folders or items isn't found by is
    /// tried there.
    pf_replicas: RefCell<Vec<String>>,
    /// The mailbox requests are routed to (`X-AnchorMailbox`) while working in a shared mailbox.
    anchor: RefCell<Option<String>>,
    /// The version the requests made now go under, when it isn't the one theirs asks for
    /// ([`Client::under`]).
    version: Cell<Option<&'static str>>,
    /// Shared mailboxes added to the account by hand, and the names shared ones were listed under.
    shared_added: RefCell<shared::Added>,
    /// The shared mailboxes whose folders were listed: a request not found in this one is
    /// tried routed to them.
    shared_open: RefCell<Vec<String>>,
    /// The shared mailboxes added by hand the last listing couldn't open, and why (said with the
    /// folders it listed: [`crate::exchange::missed::Listed::refused`]).
    shared_refused: RefCell<Vec<(String, SharedRefusal)>>,
    /// The account's Autodiscover answer, once asked (`None` inside when there was none).
    discovered: RefCell<Option<Option<String>>>,
    /// The folders of the shared mailboxes listed: the mailbox each is in (its address) and the
    /// role it has there (`Other` for its top folder and the folders that aren't special).
    shared_roles: RefCell<HashMap<String, (String, FolderRole)>>,
    /// The folders of the shared mailboxes listed that the account may not read (their rights
    /// say so), kept only as steps on the way to one it may: never read (`shared.rs`).
    shared_unread: RefCell<Vec<String>>,
    /// The folders of the account's online archive, as last listed (`shared.rs`).
    archive: RefCell<shared::ArchiveListed>,
    /// The server's personal archive and retention tags, once asked (`shared/policy.rs`).
    tags: RefCell<Option<Vec<quatrelle_model::ArchiveTag>>>,
    /// The archive and retention tags each folder of the account carries of its own, by folder
    /// id, as last listed.
    folder_tags: RefCell<HashMap<String, (Option<String>, Option<String>)>>,
    /// The User-Agent every request names, instead of Quatrelle's (a server that lets in only the
    /// clients it knows).
    user_agent: Option<String>,
    /// The next change of the rules removes Outlook's own copy of them (the user said so).
    replace_outlook_rules: Cell<bool>,
    /// Whether Outlook keeps its own copy of the rules, as the last `GetInboxRules` said
    /// (`OutlookRuleBlobExists`); `None` before one is read.
    outlook_rules_copy: Cell<Option<bool>>,
    /// The shared mailboxes found without a calendar this session (their addresses): not asked
    /// again at each calendar read (three on a real account, 2.6 s of the 9 the calendar took to
    /// open, 29/10).
    no_calendar: RefCell<Vec<String>>,
    /// The Common Views folder's id, once found by its name or the shortcuts it holds; `None`
    /// inside when this mailbox has none this session (see `ews_pim/links.rs`).
    common_views: RefCell<Option<Option<String>>>,
    /// The folders whose changes the server won't give this session (`SyncFolderItems` refused
    /// from nothing: public folders, on some servers), by the element naming them: read whole, as
    /// before, without asking again.
    changes_refused: RefCell<Vec<String>>,
    /// The server refused an appointment's fields asked by name: all their properties are asked
    /// this session, as before (see `ews_pim`'s `get_items`).
    fields_refused: Cell<bool>,
    /// How far the server's clock is ahead of this computer's, in seconds (from its first
    /// answer's `Date`): the times it gives (a new mail's) set beside this computer's.
    clock: Cell<Option<i64>>,
    /// The server's major version, once an answer said it (`ServerVersionInfo`: 15 for Exchange
    /// 2013 and later, 14 for 2010).
    server_major: Cell<Option<u32>>,
    /// What this session's requests cost, added up.
    spent: Cell<Timing>,
    /// The request going carries a message to send ([`Client::send_mime`]): once it went out
    /// whole, it isn't sent again, whatever became of its answer.
    once: Cell<bool>,
    /// How long the server has to answer its first word, when it may not be there
    /// ([`Client::answering`]); `None` once it has, or for a server known.
    first_answer: Cell<Option<std::time::Duration>>,
    /// How long each of its connections may last, whatever comes on it ([`Client::lasting`]).
    lasts: Option<std::time::Duration>,
    /// The last request carrying a message went out whole and no answer of Exchange's came (the
    /// connection lost, a gateway's 502 or 504): it may have been sent.
    lost: Cell<bool>,
    /// The last answer was a SOAP fault of the server's own trouble (`SAYS_NOTHING`): what was
    /// asked may have been done.
    troubled: Cell<bool>,
    /// What this session learnt of how the server answers where it isn't Exchange's way.
    learnt: Learnt,
}

/// Another mailbox the account opens (Outlook's shared mailboxes): its address and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedMailbox {
    pub address: String,
    pub name: String,
}

/// Most shared mailboxes an account opens.
const MAX_SHARED: usize = 20;

/// A mailbox's special folders: their distinguished ids and roles.
const SPECIAL: [(&str, FolderRole); 6] = [
    ("inbox", FolderRole::Inbox),
    ("drafts", FolderRole::Drafts),
    ("sentitems", FolderRole::Sent),
    ("deleteditems", FolderRole::Trash),
    ("junkemail", FolderRole::Junk),
    ("archive", FolderRole::Archive),
];

/// A public folder in the tree.
pub(crate) struct PublicFolder {
    pub id: String,
    /// Its path under Public Folders.
    pub path: String,
    pub class: String,
    pub total: u32,
    /// The GUID of the public folder mailbox holding its content (`PR_REPLICA_LIST`).
    pub replica: Option<String>,
}

/// A folder found walking the public folders.
struct TreeFolder {
    mailbox: Mailbox,
    class: String,
    children: bool,
    replica: Option<String>,
}

/// `PR_REPLICA_LIST`, asked for with public folders.
const REPLICA_LIST: &str = "<t:ExtendedFieldURI PropertyTag=\"26264\" PropertyType=\"Binary\"/>";

/// The mailbox GUID in a `PR_REPLICA_LIST` value (base64 of the GUID as ASCII, NUL-ended).
fn replica_guid(value: &str) -> Option<String> {
    let bytes = unb64(value.trim())?;
    let guid = String::from_utf8(bytes.get(..36)?.to_vec()).ok()?;
    let ok = guid.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() });
    ok.then(|| guid.to_ascii_lowercase())
}

/// The picture a `GetUserPhoto` answer carries. Exchange 2016 answers with the response element
/// itself (`ResponseClass`, `PictureData` and all), not inside the `ResponseMessages` list every
/// other operation uses; a server that does wrap it is read too.
fn photo_of(doc: &El) -> Result<(String, Vec<u8>)> {
    let m =
        messages(doc).first().copied().or_else(|| doc.find("GetUserPhotoResponse")).ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
    check_message(m)?;
    let data = m.find("PictureData").map(|c| c.text.trim()).unwrap_or_default();
    if data.is_empty() {
        return Err(NetError::No("no picture for this person".into()));
    }
    let bytes = unb64(data).ok_or_else(|| NetError::Protocol("the picture isn't base64".into()))?;
    if bytes.is_empty() || bytes.len() > crate::MAX_PICTURE {
        return Err(NetError::No("no picture for this person".into()));
    }
    Ok((crate::picture_media(&bytes).to_string(), bytes))
}

impl Client {
    /// A session for `url` (checked with the first request).
    pub fn new(url: &str, user: &str, password: &str, email: &str) -> Result<Client> {
        let u = http::Url::parse(url)?;
        let local = matches!(u.host.as_str(), "127.0.0.1" | "localhost" | "::1");
        // The tests' servers under another name are on this computer too.
        #[cfg(test)]
        let local = local || crate::stream::in_test_loopback(&u.host);
        if !u.https && !local {
            return Err(NetError::Protocol("Exchange is reached over https only".into()));
        }
        Ok(Client {
            url: url.to_string(),
            gate: requests::Gate::of(url),
            user: user.to_string(),
            password: quatrelle_shield::Sealed::new(password.as_bytes()),
            conn: RefCell::new(None),
            scheme: RefCell::new(Scheme::Unknown),
            bearer: RefCell::new(None),
            kerberos: None,
            email: email.to_string(),
            route: RefCell::new(None),
            pf_mailboxes: RefCell::new(HashMap::new()),
            addresses: Box::new(RefCell::new(HashMap::new())),
            resolved_names: RefCell::new(HashMap::new()),
            groups: RefCell::new(HashMap::new()),
            pf_hierarchy: RefCell::new(None),
            pf_replicas: RefCell::new(Vec::new()),
            anchor: RefCell::new(None),
            version: Cell::new(None),
            shared_added: RefCell::default(),
            shared_open: RefCell::new(Vec::new()),
            shared_refused: RefCell::new(Vec::new()),
            discovered: RefCell::new(None),
            shared_roles: RefCell::new(HashMap::new()),
            shared_unread: RefCell::new(Vec::new()),
            archive: RefCell::default(),
            tags: RefCell::new(None),
            folder_tags: RefCell::new(HashMap::new()),
            replace_outlook_rules: Cell::new(false),
            outlook_rules_copy: Cell::new(None),
            user_agent: None,
            no_calendar: RefCell::new(Vec::new()),
            common_views: RefCell::new(None),
            changes_refused: RefCell::new(Vec::new()),
            fields_refused: Cell::new(false),
            clock: Cell::new(None),
            server_major: Cell::new(None),
            spent: Cell::new(Timing::default()),
            once: Cell::new(false),
            first_answer: Cell::new(None),
            lasts: None,
            lost: Cell::new(false),
            troubled: Cell::new(false),
            learnt: Learnt::default(),
        })
    }

    /// Another session like this one, on a connection of its own (NTLM signs in a connection),
    /// to ask several things of the server at once: what this one has learnt (how to sign in,
    /// other people's addresses, where shared mailboxes and public folders are, where requests
    /// are routed now) goes with it.
    pub(crate) fn sibling(&self) -> Client {
        Client {
            url: self.url.clone(),
            gate: self.gate.clone(),
            user: self.user.clone(),
            password: self.password.clone(),
            conn: RefCell::new(None),
            scheme: self.scheme.clone(),
            bearer: self.bearer.clone(),
            kerberos: self.kerberos.clone(),
            email: self.email.clone(),
            route: self.route.clone(),
            pf_mailboxes: self.pf_mailboxes.clone(),
            addresses: self.addresses.clone(),
            resolved_names: self.resolved_names.clone(),
            groups: self.groups.clone(),
            pf_hierarchy: self.pf_hierarchy.clone(),
            pf_replicas: self.pf_replicas.clone(),
            anchor: self.anchor.clone(),
            version: Cell::new(None),
            shared_added: self.shared_added.clone(),
            shared_open: self.shared_open.clone(),
            shared_refused: self.shared_refused.clone(),
            discovered: self.discovered.clone(),
            shared_roles: self.shared_roles.clone(),
            shared_unread: self.shared_unread.clone(),
            archive: self.archive.clone(),
            tags: self.tags.clone(),
            folder_tags: self.folder_tags.clone(),
            replace_outlook_rules: Cell::new(false),
            outlook_rules_copy: Cell::new(self.outlook_rules_copy.get()),
            user_agent: self.user_agent.clone(),
            no_calendar: self.no_calendar.clone(),
            common_views: self.common_views.clone(),
            changes_refused: self.changes_refused.clone(),
            fields_refused: self.fields_refused.clone(),
            clock: self.clock.clone(),
            server_major: self.server_major.clone(),
            spent: Cell::new(Timing::default()),
            once: Cell::new(false),
            first_answer: Cell::new(None),
            lasts: self.lasts,
            lost: Cell::new(false),
            troubled: Cell::new(false),
            learnt: self.learnt.clone(),
        }
    }

    /// The directory's answer for `dn`, when it was asked this session: `Some(None)` when it
    /// didn't know the name.
    pub(crate) fn resolved_name(&self, dn: &str) -> Option<Option<String>> {
        self.resolved_names.borrow().get(dn).cloned()
    }

    /// Keep the directory's answer for `dn` (a bounded number of names).
    pub(crate) fn keep_resolved_name(&self, dn: &str, email: Option<String>) {
        const MAX_RESOLVED_NAMES: usize = 1000;
        let mut names = self.resolved_names.borrow_mut();
        if names.len() < MAX_RESOLVED_NAMES {
            names.insert(dn.to_string(), email);
        }
    }

    /// The Common Views folder's id, once found (`None` inside when this mailbox has none).
    pub(crate) fn common_views(&self) -> Option<Option<String>> {
        self.common_views.borrow().clone()
    }

    /// Keep the Common Views folder's id (or that there is none) for this session.
    pub(crate) fn keep_common_views(&self, id: &Option<String>) {
        *self.common_views.borrow_mut() = Some(id.clone());
    }

    /// Whether the server refused an appointment's fields asked by name this session.
    pub(crate) fn fields_refused(&self) -> bool {
        self.fields_refused.get()
    }

    /// The server refused an appointment's fields asked by name: all their properties from now on.
    pub(crate) fn note_fields_refused(&self) {
        self.fields_refused.set(true);
    }

    /// How far the server's clock is ahead of this computer's, in seconds, once it answered.
    pub fn clock_ahead(&self) -> Option<i64> {
        self.clock.get()
    }

    /// What this session's requests have cost so far.
    pub(crate) fn spent(&self) -> Timing {
        self.spent.get()
    }

    /// Requests made elsewhere (a sibling's) counted as this session's.
    pub(crate) fn count_spent(&self, t: Timing) {
        self.spent.set(self.spent.get().and(t));
    }

    /// The same session naming itself `agent` to the server (`None`, or nothing usable: as
    /// Quatrelle).
    #[must_use]
    pub fn with_agent(mut self, agent: Option<&str>) -> Client {
        self.user_agent = agent.and_then(quatrelle_model::user_agent);
        self
    }

    /// The account's Kerberos settings: the realm and the confirmed domain controllers, for
    /// clients made otherwise than [`Client::connect_kerberos`] (Autodiscover's, the
    /// notifications').
    #[must_use]
    pub fn with_kerberos(mut self, kerberos: &quatrelle_model::addr::kerberos::KerberosConfig) -> Client {
        self.kerberos = Some(kerberos.clone());
        // Signed in with this computer's session: a password given (one left in the keychain) is
        // let go here, so none can be sent.
        if kerberos.session {
            self.password = quatrelle_shield::Sealed::new(b"");
        }
        self
    }

    /// The bearer token this session signs every request with ([`Scheme::Bearer`]), kept sealed;
    /// never logged, never sent anywhere but this session's URL.
    pub fn use_token(&self, token: &str) {
        *self.bearer.borrow_mut() = Some(quatrelle_shield::Sealed::new(token.as_bytes()));
    }
}

/// A well-known folder (`inbox`, `msgfolderroot`…) of this account's mailbox, or of another one
/// opened in it.
fn distinguished(name: &str, owner: Option<&str>) -> String {
    match owner {
        Some(o) => format!(
            "<t:DistinguishedFolderId Id=\"{name}\"><t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox></t:DistinguishedFolderId>",
            esc(o)
        ),
        None => format!("<t:DistinguishedFolderId Id=\"{name}\"/>"),
    }
}

/// Drop folders whose parent was dropped, repeating until every remaining parent is listed.
fn keep_rooted(out: &mut Vec<Mailbox>) {
    loop {
        let ids: std::collections::HashSet<String> = out.iter().map(|m| m.id.clone()).collect();
        let before = out.len();
        out.retain(|m| m.parent.as_ref().is_none_or(|p| ids.contains(p)));
        if out.len() == before {
            break;
        }
    }
}

/// The `PidTagAttributeHidden` property ([MS-OXPROPS]), asked for with each folder.
const HIDDEN: &str = "<t:ExtendedFieldURI PropertyTag=\"0x10f4\" PropertyType=\"Boolean\"/>";

/// Whether a listed folder carries that property set to true: Exchange's own bookkeeping
/// folders (Working Set, Yammer Root, Conversation Action Settings…), which Outlook hides.
fn is_hidden(f: &El) -> bool {
    f.children("ExtendedProperty").any(|p| {
        p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| is_tag(t, "0x10f4"))
            && p.text_of("Value").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    })
}

/// The read, flag and draft state, asked for with every item.
/// A change in a folder, as `SyncFolderItems` tells it.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Created(String, Flags),
    Updated(String, Flags),
    Deleted(String),
    Read(String, bool),
}

/// Changes asked for at a time (Exchange answers 512 at most).
const CHANGES_PAGE: usize = 512;

/// An item's marks: read, flagged or its follow-up complete (`PidTagFlagStatus`, and
/// `PidTagFlagCompleteTime` the time it was done), replied to or forwarded
/// (`PidTagLastVerbExecuted`, and `PidTagLastVerbExecutionTime` when), a draft, its categories.
/// Every answer whose marks are taken asks for all of them (a category missing from one would be
/// taken off).
const FLAG_FIELDS: &str = "<t:FieldURI FieldURI=\"message:IsRead\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x1091\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x1081\" PropertyType=\"Integer\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x1082\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Task\" PropertyId=\"33028\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Task\" PropertyId=\"33029\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34051\" PropertyType=\"Boolean\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34050\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34144\" PropertyType=\"SystemTime\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34096\" PropertyType=\"String\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34212\" PropertyType=\"String\"/>\
<t:FieldURI FieldURI=\"item:Categories\"/>";
/// Most categories taken from one item.
const ITEM_CATEGORIES: usize = 50;
/// What a message is, as Exchange says it: its class (`item:ItemClass`, [MS-OXCMSG] 2.2.1.3) and
/// the icon Outlook's list draws for it (`PidTagIconIndex`, [MS-OXOMSG] 2.2.1.10). Asked with every
/// message's details ([`HEADER_FIELDS`]) and by the pass reading what mail kept before is.
macro_rules! kind_fields {
    () => {
        "<t:FieldURI FieldURI=\"item:ItemClass\"/><t:ExtendedFieldURI PropertyTag=\"0x1080\" PropertyType=\"Integer\"/>"
    };
}
const KIND_FIELDS: &str = kind_fields!();
/// A message's details for the list, what it is with them ([`KIND_FIELDS`]). What it answers is
/// asked by its MAPI properties (`PidTagInReplyToId` 0x1042, `PidTagInternetReferences` 0x1039,
/// [MS-OXOMSG] 2.2.1.24, 2.2.1.26), which `FindItem` gives as well as `GetItem`: a reply to mail
/// sent to follow up is found by them.
const HEADER_FIELDS: &str = concat!(
    "<t:FieldURI FieldURI=\"item:Subject\"/><t:FieldURI FieldURI=\"message:From\"/>\
<t:FieldURI FieldURI=\"message:ToRecipients\"/><t:FieldURI FieldURI=\"message:CcRecipients\"/>\
<t:FieldURI FieldURI=\"message:ReplyTo\"/><t:FieldURI FieldURI=\"item:DateTimeReceived\"/>\
<t:FieldURI FieldURI=\"item:DateTimeSent\"/><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
<t:FieldURI FieldURI=\"item:HasAttachments\"/><t:FieldURI FieldURI=\"item:Size\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34080\" PropertyType=\"Binary\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34084\" PropertyType=\"String\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x5D01\" PropertyType=\"String\"/>\
<t:ExtendedFieldURI PropertyTag=\"0x1042\" PropertyType=\"String\"/><t:ExtendedFieldURI PropertyTag=\"0x1039\" PropertyType=\"String\"/>\
<t:FieldURI FieldURI=\"item:Sensitivity\"/><t:ExtendedFieldURI PropertyTag=\"0x0015\" PropertyType=\"SystemTime\"/>",
    kind_fields!()
);

/// When a message expires (`PidTagExpiryTime`, [MS-OXOMSG] 2.2.3.7).
pub(crate) const EXPIRY_TIME: &str = "0x0015";

/// Where Exchange is to put the copy of a message it sends.
#[derive(Clone, Copy, Debug)]
pub enum CopyTo<'a> {
    SentItems,
    /// The folder of this id.
    Folder(&'a str),
    Nowhere,
}

/// The voting buttons on an item (`PidLidVerbStream`, asked for with its details).
fn voting_choices(it: &El) -> Vec<String> {
    let id = u32::from(voting::VERB_STREAM);
    it.children("ExtendedProperty")
        .find(|p| {
            p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyId")).is_some_and(|v| {
                let v = v.trim();
                v.parse::<u32>().ok().or_else(|| v.strip_prefix("0x").and_then(|h| u32::from_str_radix(h, 16).ok())) == Some(id)
            })
        })
        .and_then(|p| p.text_of("Value"))
        .and_then(|v| unb64(v.trim()))
        .map(|b| voting::choices(&b))
        .unwrap_or_default()
}

/// The save stamp Quatrelle writes on a calendar group header it makes ([MS-OXOCFG] 2.2.9.4),
/// made from the header's own id: a header is ours when its stamp is the one its id gives, which
/// holds on any connection and at any launch, with nothing kept. Outlook writes its own stamp
/// (and rewrites ours when it changes the header), so its headers match only by a 1 in 2^31
/// chance. `PidTagWlinkSaveStamp` is a signed 32-bit integer: the top bit is clear, and zero is
/// never used.
pub(crate) fn group_stamp(header_id: &[u8]) -> u32 {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"quatrelle calendar group header");
    hash.update(header_id);
    let mut four = [0u8; 4];
    for (slot, byte) in four.iter_mut().zip(hash.finalize().iter()) {
        *slot = *byte;
    }
    (u32::from_le_bytes(four) & 0x7fff_ffff).max(1)
}

/// Whether a property tag as the server writes it is `tag`: Exchange answers in its own
/// spelling (`0xe08` for `0x0E08`, in hex for one asked in decimal).
pub(crate) fn is_tag(said: &str, tag: &str) -> bool {
    fn num(t: &str) -> Option<u32> {
        let t = t.trim();
        t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
    }
    match (num(said), num(tag)) {
        (Some(a), Some(b)) => a == b,
        _ => said.eq_ignore_ascii_case(tag),
    }
}

/// An extended property's value.
pub(crate) fn extended(it: &El, tag: &str) -> Option<i64> {
    it.children("ExtendedProperty")
        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| is_tag(t, tag)))
        .and_then(|p| p.text_of("Value"))
        .and_then(|v| v.trim().parse().ok())
}

/// An extended property's value as text.
pub(crate) fn extended_text<'a>(it: &'a El, tag: &str) -> Option<&'a str> {
    it.children("ExtendedProperty")
        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| is_tag(t, tag)))
        .and_then(|p| p.text_of("Value"))
}

/// The values of a named property of Exchange's own property sets (PSETID_Task, PSETID_Common),
/// by its `PropertyId` ([MS-OXPROPS] 1.3.2). Exchange may answer with the set's distinguished
/// name (`Task`, `Common`) or its GUID, so both count.
pub(crate) fn extended_lid<'a>(it: &'a El, set: &str, id: u32) -> Option<&'a str> {
    let guid = match set {
        "Task" => "00062003-0000-0000-C000-000000000046",
        "Common" => "00062008-0000-0000-C000-000000000046",
        _ => return None,
    };
    let id = id.to_string();
    it.children("ExtendedProperty")
        .find(|p| {
            p.child("ExtendedFieldURI").is_some_and(|u| {
                let this = u.attr("PropertyId").map(str::trim) == Some(id.as_str());
                this && (u.attr("DistinguishedPropertySetId").is_some_and(|s| s.trim().eq_ignore_ascii_case(set))
                    || u.attr("PropertySetId").is_some_and(|s| s.trim().eq_ignore_ascii_case(guid)))
            })
        })
        .and_then(|p| p.text_of("Value"))
}

/// A `SystemTime` property as Unix seconds: one that isn't a time, before 1970 or past MAPI's
/// "none" (4501) is none, as a follow-up date that isn't one is ignored.
pub(crate) fn lid_time(it: &El, set: &str, id: u32) -> i64 {
    let none = quatrelle_model::dates::days_from_civil(4501, 1, 1).saturating_mul(86_400);
    extended_lid(it, set, id).and_then(jmap::utc_date).filter(|t| *t > 0 && *t < none).unwrap_or(0)
}

/// An extended property's text, named as Quatrelle's own are: by its property set (a GUID, in
/// either case) and its `PropertyName`.
pub(crate) fn extended_named<'a>(it: &'a El, set: &str, name: &str) -> Option<&'a str> {
    it.children("ExtendedProperty")
        .find(|p| {
            p.child("ExtendedFieldURI")
                .is_some_and(|u| u.attr("PropertySetId").is_some_and(|s| s.trim().eq_ignore_ascii_case(set)) && u.attr("PropertyName") == Some(name))
        })
        .and_then(|p| p.text_of("Value"))
}

/// A mailbox element as an address (an Exchange-internal address keeps the name only).
fn address(m: &El) -> Option<String> {
    let name = m.text_of("Name").unwrap_or("").replace('"', "");
    let email = m.text_of("EmailAddress").filter(|_| m.text_of("RoutingType").is_none_or(|r| r.eq_ignore_ascii_case("SMTP"))).unwrap_or("");
    if email.contains('@') {
        Some(if name.is_empty() { email.to_string() } else { format!("\"{name}\" <{email}>") })
    } else if name.is_empty() {
        None
    } else {
        Some(format!("\"{name}\" <>"))
    }
}

fn addresses(it: &El, name: &str) -> String {
    it.child(name).map(|l| l.children("Mailbox").filter_map(address).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// Who an item is from, as an address. A colleague's mail comes from an Exchange-internal address,
/// kept as a name alone: the sender's SMTP address (`PidTagSenderSmtpAddress`) is theirs, so a
/// rule, a reply or the address book has an address to go by.
fn sender(it: &El) -> Option<String> {
    let f = it.child("From").and_then(|f| f.child("Mailbox")).and_then(address)?;
    if let Some(name) = f.strip_suffix(" <>")
        && let Some(smtp) = extended_text(it, "0x5D01").filter(|a| a.contains('@') && !a.contains(['<', '>', '"', '\r', '\n']))
    {
        return Some(format!("{name} <{}>", smtp.trim()));
    }
    Some(f)
}

/// The most characters of an item's `In-Reply-To` or `References` put in its header block.
const REFERENCES_CHARS: usize = 16 * 1024;

/// A header block for the list, from an item's details (its date is the received one).
fn header_block(it: &El) -> Vec<u8> {
    let mut h = String::new();
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    if let Some(f) = sender(it) {
        h.push_str(&format!("From: {}\r\n", clean(&f)));
    }
    for (field, name) in [("ToRecipients", "To"), ("CcRecipients", "Cc"), ("ReplyTo", "Reply-To")] {
        let list = addresses(it, field);
        if !list.is_empty() {
            h.push_str(&format!("{name}: {}\r\n", clean(&list)));
        }
    }
    if let Some(s) = it.text_of("Subject") {
        h.push_str(&format!("Subject: {}\r\n", mime_word(&clean(s))));
    }
    if let Some(id) = it.text_of("InternetMessageId") {
        h.push_str(&format!("Message-ID: {}\r\n", clean(id)));
    }
    // What it answers, as far as a header goes: the server's value is read like any other.
    for (tag, name) in [("0x1042", "In-Reply-To"), ("0x1039", "References")] {
        let v: String = extended_text(it, tag).map(|v| clean(v).chars().take(REFERENCES_CHARS).collect()).unwrap_or_default();
        if !v.trim().is_empty() {
            h.push_str(&format!("{name}: {}\r\n", v.trim()));
        }
    }
    h.push_str("\r\n");
    h.into_bytes()
}

/// A subject as an RFC 2047 word when it isn't ASCII.
fn mime_word(s: &str) -> String {
    if s.is_ascii() { s.to_string() } else { format!("=?UTF-8?B?{}?=", b64(s.as_bytes())) }
}

mod autodiscover;
mod changes;
mod directory;
mod listening;
mod mailbox;
mod marks;
mod recoverable;
mod reminders;
mod requests;
pub(crate) use requests::session::asked_again as session_asked_again;
#[cfg(test)]
pub(crate) use requests::session::fake_system as session_system;
mod shared;
mod sizes;
mod sync;
mod text_first;
mod watch;
mod xml;

#[doc(hidden)]
pub use directory::cards::{card_of, colleagues_of};
#[doc(hidden)]
pub use directory::{certificates_listed, group_listed, members_listed, people_listed, personas_listed};
#[doc(hidden)]
pub use mailbox::{changes_listed, items_listed, mailboxes_listed, summary_listed};

pub use super::ews_pim::mailtips::mail_tips_read;
#[cfg(test)]
pub(crate) use autodiscover::TEST_BASES;
pub(crate) use autodiscover::autodiscover_legacy_dn;
pub(crate) use autodiscover::owned as autodiscover_may_name;
pub(crate) use autodiscover::{FIRST_ANSWER, address_domain, asked_without_credentials, log_try, on_the_tests_computer};
use autodiscover::{
    alternative_mailboxes, any_address, archive_mailbox, autodiscover_public, autodiscover_smtp, autodiscover_urls, clean_name, patience,
};
pub use autodiscover::{archive_named, autodiscover, autodiscover_as, autodiscover_bearer, autodiscover_kerberos, kerberos_proposal};
pub use changes::{
    COPIES_LOOKED_AT, CopySource, HELD_LOOKED_AT, Held, append, apply_remote, copies_listed, copy_folder, copy_source_read, found_on_server,
    held_listed, send, time_kept, vote,
};
pub(crate) use changes::{
    alike, call_off, copy_messages, exchange_subject, file_transfer, filed_there, forget, like, looked_at, make_in_outbox, outbox_ids, recall,
    source_there, take_back, waits_there,
};
pub use listening::{Heard, LATE_AFTER_SECS, Listener};
pub use marks::marks_listed;
use marks::{Found, flags, kind_of, take_marks};
pub(crate) use marks::{VERB_FORWARD, VERB_REPLY, VERB_REPLY_ALL, replied_verb, verb_time};
pub use reminders::{Listed, MAX_REMINDERS, reminders_listed, server_major};
pub(crate) use requests::operation;
pub(crate) use requests::{ACCESS_DENIED, SAYS_NOTHING, access_denied, property_refused};
use requests::{Busy, Learnt, WHATEVER_IS_THERE};
pub use requests::{check_message, messages};
pub(crate) use requests::{masked, plain_words, shown};
#[cfg(test)]
pub(crate) use shared::tags_read;
pub use shared::{ItemPolicy, tags_listed};
pub(crate) use sync::bring_still_in;
pub use sync::{
    AheadTodo, Missed, PublicMissed, download_ahead, fetch_body, files_named, find_by_message_id, find_lost, find_on_server, list_folders, marks,
    older, read_archive_tag, read_online, search, server_id, sync_folder, sync_folder_then,
};
pub use text_first::{fetch_text, text_first};
pub(crate) use watch::rules::still_there;
pub use watch::rules::{rule_elements_listed, rule_read, rule_update_checked, rule_written, rule_written_over, rules_listed};
#[doc(hidden)]
pub use watch::{MAX_ASSOC, MAX_DELEGATES, MAX_HIDDEN, MAX_NAME, MAX_PERMS, Page, associated_listed, delegates_listed, hidden_listed, readers_of};
pub use xml::{El, esc, parse, unb64};
use xml::{b64, envelope, envelope_as};

#[cfg(test)]
mod tests;
