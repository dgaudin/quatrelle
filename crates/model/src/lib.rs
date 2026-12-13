// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle data model.
//!
//! Pure data and algorithms shared by every layer: accounts and servers, folders (with their
//! RFC 6154 special-use roles), message keys and summaries, flags, the jobs the engine asks the
//! network layer to run and the events it gets back, conversation threading (JWZ), search queries
//! and Outlook-style date grouping. Nothing here does I/O, so it builds for wasm.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod addr;
pub mod cleanup;
pub mod contacts;
pub mod dates;
mod folder;
pub mod ical;
pub mod job;
pub mod lookalike;
pub mod mailto;
pub mod organize;
pub mod pim;
pub use lookalike::scam;
pub mod search;
pub mod thread;
pub mod vcard;
pub mod zone;

pub use addr::providers::*;
pub use pim::scheduling;
pub use thread::kind::{ListIcon, MessageKind, REPLIED_ALL, Smime, list_icon, list_said};
pub use thread::voting;

use serde::{Deserialize, Serialize};

pub use addr::{Addressee, AddresseeKind, EmailAddress};
pub use folder::archive::{AccountRole, MAX_BATCH as MAX_ARCHIVE_BATCH, archive_folder};
pub use folder::{Folder, FolderRole, a_to_z_order, arrange_folders, child_path, inbox_root, is_within, mark_root, rebase_path, sort_folders, utf7};
pub use job::cloud;
pub use job::{
    ArchiveTag, Checked, CheckedAt, Event, FOLLOWED_PUBLIC_DOC, FieldChange, FolderSize, HeldKey, IMPORT_DOC, IMPORT_FILE_CHANGED, IMPORT_NO_JOURNAL,
    ImportJournal, ImportedFolder, Job, ListChange, MAX_ARCHIVE_TAGS, MAX_IMPORT_FOLDERS, MAX_IMPORT_IDS, MAX_TAG_DAYS, MAX_TAG_NAME, MailboxQuota,
    NEXTCLOUD_SECRET, NextcloudCaps, NextcloudError, ONLINE_ARCHIVE, Op, PUBLIC_FOLDERS, PolicyKind, Private, RECOVERABLE_MAX, RECOVERABLE_PAGE,
    Recoverable, RecoverableKind, Revocation, Secret, SyncStatus, TALK_FOLDER, TALK_MAX_LENGTH, TalkFields, TalkMeeting, WEBEX_REDIRECT_PORT,
    WEBEX_REDIRECT_URI, WebexError, WebexFields, WebexMeeting, attachments_folder_or_default, is_public_folder, is_tag_id, nextcloud_secret,
    same_origin, talk_link, talk_link_parts, valid_nextcloud_base, valid_talk_token,
};

/// How a connection to a server is secured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS from the first byte (IMAPS 993, SMTPS 465). The default: RFC 8314 prefers it.
    #[default]
    Tls,
    /// Plain text upgraded with STARTTLS (IMAP 143, submission 587).
    StartTls,
    /// No encryption. Only for local test servers; the UI warns.
    None,
}

impl Security {
    pub fn code(self) -> &'static str {
        match self {
            Security::Tls => "tls",
            Security::StartTls => "starttls",
            Security::None => "none",
        }
    }

    pub fn from_code(s: &str) -> Option<Security> {
        match s.trim().to_ascii_lowercase().as_str() {
            "tls" | "ssl" | "ssl/tls" => Some(Security::Tls),
            "starttls" => Some(Security::StartTls),
            "none" | "plain" => Some(Security::None),
            _ => None,
        }
    }
}

/// One server endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub security: Security,
}

/// A picture in a signature: its id in the signature's HTML, its file name and type, and the
/// picture itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignaturePicture {
    pub cid: String,
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

/// A mail account. Never holds the password: that lives in the system keychain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountConfig {
    /// Stable local id (`a1`, `a2`…), used in message keys and cache paths.
    pub id: String,
    /// The name shown on mail you send.
    pub name: String,
    pub email: String,
    /// Login name; usually the email address.
    pub username: String,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    /// The outgoing server's own user name, when it doesn't share the incoming server's sign-in
    /// (its password is kept apart in the keychain); otherwise SMTP signs in as IMAP or POP does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smtp_username: Option<String>,
    #[serde(default)]
    pub signature: String,
    /// The signature's look, as HTML (empty when it's plain text): bold, colours, sizes and
    /// links, as pasted from Outlook or set in the signature editor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_html: String,
    /// The signature's look as its editor keeps it: the message editor's own styles (as JSON),
    /// so every size, typeface, underline and alignment comes back exactly as set. Empty for a
    /// signature made before this was kept, whose HTML above is read instead.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_styles: String,
    /// The signature as HTML written by hand (cleaned): sent as it is, its layout kept (a logo
    /// beside the name); the text and look above are what the message shows while it's written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_raw_html: String,
    /// The signature's pictures (a company logo): kept here, and put into each message with it,
    /// where its HTML names them (`cid:`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signature_pictures: Vec<SignaturePicture>,
    /// The signature isn't added to new messages (Outlook's New messages: none).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signature_not_new: bool,
    /// The signature isn't added to replies and forwards (Outlook's Replies/forwards: none).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signature_not_replies: bool,
    /// Its new messages, replies and forwards start asking for a read receipt (issue #418),
    /// which each can still turn off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_receipt: bool,
    /// The colour index the UI uses for this account's marker.
    #[serde(default)]
    pub color: u8,
    /// Signs in with OAuth through this provider (`google`, `microsoft`) instead of a password;
    /// the keychain then holds the refresh token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<String>,
    /// Syncs and sends over JMAP (RFC 8620/8621) through this session URL instead of IMAP and
    /// SMTP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jmap: Option<String>,
    /// Syncs and sends through Microsoft Graph (Exchange Online) at this API address instead of
    /// IMAP and SMTP; signs in with the account's OAuth token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<String>,
    /// Syncs and sends through Exchange Web Services at this address
    /// (`https://mail.example.com/EWS/Exchange.asmx`, on-premises Exchange) instead of IMAP and
    /// SMTP; signs in with the user name (`DOMAIN\user` or an address) and password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ews: Option<String>,
    /// Downloads mail from this POP3 server (RFC 1939) into folders kept on this computer, instead
    /// of syncing over IMAP; sends over `smtp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop: Option<ServerConfig>,
    /// POP: remove mail from the server once it's downloaded (otherwise a copy stays there).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pop_delete: bool,
    /// POP, keeping a copy on the server: remove it this many days after it's downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop_keep_days: Option<u32>,
    /// POP, keeping a copy on the server: remove it once it's deleted here for good (from
    /// Deleted Items).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pop_delete_with_trash: bool,
    /// The address the OAuth provider says the browser signed in as (from its ID token), when it
    /// differs from `email`: an alias, or another account picked on the sign-in page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_user: Option<String>,
    /// Other mailboxes this account opens, added by hand (Exchange: Outlook's "Open these
    /// additional mailboxes"); those the server maps to it open by themselves. Each shows as a
    /// mailbox of its own, its folders under it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_mailboxes: Vec<String>,
    /// Other addresses mail was sent from through this account (Outlook's From list keeps those
    /// typed in Other E-mail Address), the last used first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub send_from: Vec<String>,
    /// The User-Agent its Exchange (EWS) requests name instead of Quatrelle's, for a server that
    /// lets in only the clients it knows. Checked by [`user_agent`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Online only (issue #4): none of the account's mail is kept on this computer. Its folders,
    /// messages, changes waiting for the server and Outbox are held in memory while Quatrelle
    /// runs, and a message is downloaded when it's opened. Not for POP, whose mail has no other
    /// home, nor an account with no server ([`AccountConfig::keeps_online`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub online_only: bool,
    /// Exchange: the shared mailboxes it opens are read on the server when one of their folders
    /// is opened, not kept on this computer (Outlook's Cached Exchange Mode keeps them unless
    /// its "Download shared folders" is turned off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_online: bool,
    /// Exchange: the public folders among the Favorites are kept on this computer (Outlook's
    /// "Download Public Folder Favorites", off unless chosen); otherwise every public folder is
    /// read on the server when it's opened.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public_favorites_kept: bool,
    /// Microsoft sign-in through an organisation's own app registration: its Application
    /// (client) ID, in place of the one built into this copy of Quatrelle (a single-tenant
    /// registration, say, whose administrator approved it for the organisation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
    /// Microsoft sign-in: the tenant the registration is for — a directory's id or domain
    /// (`contoso.onmicrosoft.com`), `organizations` or `consumers` — in place of `common` (any
    /// account).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_tenant: Option<String>,
    /// OpenID Connect: the issuer of the organisation's sign-in page
    /// (`https://auth.example.org/realms/demo`), in place of a password (with
    /// [`AccountConfig::oauth`] set to `oidc`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer: Option<String>,
    /// OpenID Connect: the public client (application) ID Quatrelle registers with at that issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_client_id: Option<String>,
    /// On-premises Exchange: Kerberos sign-in for EWS — the "logon security" choice, the
    /// Kerberos realm and the domain controllers the user confirmed
    /// ([`addr::kerberos::KerberosConfig`]). `None` (a file kept before this could hold it)
    /// keeps today's NTLM/Basic behaviour. Read through `checked()`: a forged file keeps only
    /// what validates.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_kerberos")]
    pub kerberos: Option<addr::kerberos::KerberosConfig>,
    /// Other domains whose servers get this account's password or sign-in, besides its own
    /// servers' and the address's: the user allowed them (a server proposed one, or File ›
    /// Account settings added it). Each is a site ([`addr::trust::site`]); the commands keep at
    /// most 20.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_domains: Vec<String>,
    /// Sites the user withdrew: what was found there and saved no longer counts
    /// ([`addr::trust::withdrawn`]), even if a sync already on its way when the site was removed
    /// saves it again afterwards. Allowing the site again takes it off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withdrawn_domains: Vec<String>,
    /// What this account on this computer is for (the Archives account); `None` for the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<AccountRole>,
    /// IMAP: the Archive button files mail into the Archives account on this computer instead
    /// of the server's Archive folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archive_local: bool,
    /// IMAP: offer to archive mail older than this many months (1 to 120); `None`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_after_months: Option<u32>,
    /// IMAP: the folder the server keeps the others in (issue #353, Outlook's Root folder path):
    /// `INBOX` on cPanel's and Courier's servers, whose Sent is `INBOX.Sent`. The folders under
    /// it are shown at the top, beside the Inbox, and a new top folder goes in it. `None`: INBOX
    /// when every folder is under it ([`inbox_root`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_folder: Option<String>,
    /// The account's Nextcloud server (`https://cloud.example.org`, [`valid_nextcloud_base`]),
    /// where its Talk meetings are made; `None`: none. A stored value that isn't one is dropped
    /// when read.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_nextcloud")]
    pub nextcloud: Option<String>,
    /// The login the Nextcloud server knows the account by (at most 255 characters).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_nextcloud_user")]
    pub nextcloud_user: Option<String>,
}

fn read_nextcloud<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.and_then(|s| valid_nextcloud_base(&s)))
}

fn read_kerberos<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<addr::kerberos::KerberosConfig>, D::Error> {
    Ok(Option::<addr::kerberos::KerberosConfig>::deserialize(d)?.map(|k| k.checked()))
}

/// A login name as Nextcloud's Basic sign-in can carry it: not empty, no `:` nor control
/// character, at most 255 characters (the worker's `usable_login`).
fn read_nextcloud_user<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.filter(|s| !s.is_empty() && s.chars().count() <= 255 && !s.chars().any(|c| c.is_control() || c == ':')))
}

/// Longest User-Agent an account can name.
pub const MAX_USER_AGENT: usize = 256;

/// A User-Agent as an account may name it (RFC 9110 10.1.5: visible ASCII and spaces), trimmed;
/// `None` when it's empty, too long or has anything else (a line break would end the header).
pub fn user_agent(s: &str) -> Option<String> {
    let s = s.trim();
    let ok = !s.is_empty() && s.len() <= MAX_USER_AGENT && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    ok.then(|| s.to_string())
}

/// Identifies one message: the account, the folder, and the folder's UIDVALIDITY and the message's
/// UID (RFC 3501 §2.3.1.1: the pair is unique and never reused).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MessageKey {
    pub account: String,
    pub folder: String,
    pub validity: u32,
    pub uid: u32,
}

impl MessageKey {
    /// `account/validity/uid/folder`: a compact string form for agents and the CLI.
    pub fn to_id(&self) -> String {
        format!("{}:{}:{}:{}", self.account, self.validity, self.uid, self.folder)
    }

    pub fn from_id(s: &str) -> Option<MessageKey> {
        let mut it = s.splitn(4, ':');
        let account = it.next()?.to_string();
        let validity = it.next()?.parse().ok()?;
        let uid = it.next()?.parse().ok()?;
        let folder = it.next()?.to_string();
        (!account.is_empty() && !folder.is_empty()).then_some(MessageKey { account, folder, validity, uid })
    }
}

/// A follow-up's start and due days, its reminder and its title, as Exchange and Graph keep
/// them (MS-OXOFLAG 2.2.1: `PidLidTaskStartDate`, `PidLidTaskDueDate`, `PidLidReminderSet`,
/// `PidLidReminderTime` and `PidLidReminderSignalTime`, and `PidLidFlagRequest` the title).
/// `start` and `due` are the day's floating midnight (`day * 86_400`, as `PidLidTask*Date` holds
/// a date — read with [`crate::dates::utc_day`], never in the local zone); `reminder` is Unix
/// seconds. 0 when the server says none. A server that keeps no follow-up dates (IMAP, JMAP,
/// POP) leaves all of it 0, and the preferences hold them instead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowUp {
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub start: i64,
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub due: i64,
    /// When the reminder rings (Exchange's signal time, else its reminder time).
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub reminder: i64,
    /// What the follow-up asks for (`Follow up`, or a title Outlook wrote).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

impl FollowUp {
    pub fn is_none(&self) -> bool {
        self.start == 0 && self.due == 0 && self.reminder == 0 && self.title.is_empty()
    }
}

/// System flags (RFC 3501 §2.3.2). Keywords other than these are kept as strings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flags {
    #[serde(default)]
    pub seen: bool,
    #[serde(default)]
    pub flagged: bool,
    #[serde(default)]
    pub answered: bool,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub deleted: bool,
    /// `$Forwarded` (RFC 5550).
    #[serde(default)]
    pub forwarded: bool,
    /// Other keywords (RFC 3501 §2.3.2): categories (`$label1`, `work`…), `$Pinned`, `$Junk`…
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// The follow-up's start and due days and its reminder, as the server keeps them
    /// ([`FollowUp`]); what a server that has nowhere for them (IMAP, POP) leaves out is kept
    /// in the preferences instead.
    #[serde(default, skip_serializing_if = "FollowUp::is_none")]
    pub follow_up: FollowUp,
    /// When the server says its follow-up was marked complete (Unix seconds; 0: not said):
    /// Exchange keeps the time (`PidTagFlagCompleteTime`, Graph's `completedDateTime`); IMAP and
    /// JMAP have nowhere for it, and the day is kept in the preferences. Setting or taking off
    /// [`FOLLOW_UP_COMPLETE`] here forgets it until the server says again.
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub completed: i64,
    /// When the server says it was last replied to or forwarded (Unix seconds; 0: not said):
    /// Exchange keeps the time of the last thing done with a message
    /// (`PidTagLastVerbExecutionTime`), and that thing only, so one of [`Flags::answered`] and
    /// [`Flags::forwarded`] comes from it; IMAP and JMAP have nowhere for it. Either set or
    /// taken off here forgets it until the server says again.
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub acted: i64,
}

/// The keyword that pins a message to the top of its folder.
pub const PINNED: &str = "$Pinned";
/// The keyword that marks a message's follow-up complete (Follow Up › Mark Complete): no longer
/// flagged, but done, as Outlook shows it with a tick.
pub const FOLLOW_UP_COMPLETE: &str = "$FollowUpComplete";

/// Whether `k` can be sent as an IMAP keyword: an atom (no spaces, brackets, wildcards, quotes or
/// controls), not a system flag, at most 64 characters.
pub fn is_keyword(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && !k.starts_with('\\') && k.chars().all(|c| c.is_ascii_graphic() && !"(){%*\"\\]".contains(c))
}

/// A keyword for a category name (`To do` → `to_do`), for categories made in Quatrelle.
pub fn keyword_for(name: &str) -> String {
    if !name.is_ascii() {
        // Keywords are ASCII atoms: other scripts get a stable hash of the name.
        let mut h: u32 = 2_166_136_261;
        for b in name.trim().to_lowercase().bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(16_777_619);
        }
        return format!("cat_{h:08x}");
    }
    let k: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .filter(|c| c.is_ascii_graphic() && !"(){%*\"\\]".contains(*c))
        .take(64)
        .collect();
    if k.is_empty() || k.starts_with('$') { format!("cat_{k}") } else { k }
}

impl Flags {
    pub fn from_imap<'a>(flags: impl IntoIterator<Item = &'a str>) -> Flags {
        let mut f = Flags::default();
        for fl in flags {
            match fl.to_ascii_lowercase().as_str() {
                "\\seen" => f.seen = true,
                "\\flagged" => f.flagged = true,
                "\\answered" => f.answered = true,
                "\\draft" => f.draft = true,
                "\\deleted" => f.deleted = true,
                "$forwarded" => f.forwarded = true,
                other
                    if !other.starts_with('\\')
                        && is_keyword(fl)
                        && f.keywords.len() < 32
                        && !f.keywords.iter().any(|k| k.eq_ignore_ascii_case(fl)) =>
                {
                    f.keywords.push(fl.to_string());
                }
                _ => {}
            }
        }
        f.keywords.sort_by_key(|k| k.to_ascii_lowercase());
        f
    }

    pub fn has(&self, keyword: &str) -> bool {
        self.keywords.iter().any(|k| k.eq_ignore_ascii_case(keyword))
    }

    /// Add or remove a keyword.
    pub fn set_keyword(&mut self, keyword: &str, on: bool) {
        if keyword.eq_ignore_ascii_case(FOLLOW_UP_COMPLETE) {
            self.completed = 0;
        }
        self.keywords.retain(|k| !k.eq_ignore_ascii_case(keyword));
        if on {
            self.keywords.push(keyword.to_string());
            self.keywords.sort_by_key(|k| k.to_ascii_lowercase());
        }
    }

    /// A category set or taken off; taken off, under its name's keyword too: Exchange keeps
    /// categories by name, and they're read back as [`keyword_for`] the name.
    pub fn set_category(&mut self, keyword: &str, name: Option<&str>, on: bool) {
        self.set_keyword(keyword, on);
        // Done is not flagged: Exchange's Mark Complete sends the keyword alone (the flag's own
        // text stays on the server), so the flag goes here, at once, as the server's state 1 does.
        if on && keyword.eq_ignore_ascii_case(FOLLOW_UP_COMPLETE) {
            self.flagged = false;
        }
        if !on && let Some(alias) = name.map(keyword_for).filter(|a| !a.eq_ignore_ascii_case(keyword)) {
            self.set_keyword(&alias, false);
        }
    }

    pub fn pinned(&self) -> bool {
        self.has(PINNED)
    }

    /// Its follow-up marked complete, and not flagged again since (a flag set again, here or by
    /// another program, is what counts).
    pub fn follow_up_complete(&self) -> bool {
        !self.flagged && self.has(FOLLOW_UP_COMPLETE)
    }

    /// The flags as an IMAP flag list (without parentheses).
    pub fn to_imap(&self) -> String {
        let mut v = Vec::new();
        for (on, name) in [
            (self.seen, "\\Seen"),
            (self.flagged, "\\Flagged"),
            (self.answered, "\\Answered"),
            (self.draft, "\\Draft"),
            (self.deleted, "\\Deleted"),
            (self.forwarded, "$Forwarded"),
        ] {
            if on {
                v.push(name);
            }
        }
        v.extend(self.keywords.iter().map(String::as_str));
        v.join(" ")
    }
}

/// A flag a command can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flag {
    Seen,
    Flagged,
    Answered,
    Forwarded,
    Deleted,
}

impl Flag {
    pub fn imap(self) -> &'static str {
        match self {
            Flag::Seen => "\\Seen",
            Flag::Flagged => "\\Flagged",
            Flag::Answered => "\\Answered",
            Flag::Forwarded => "$Forwarded",
            Flag::Deleted => "\\Deleted",
        }
    }

    pub fn set(self, flags: &mut Flags, on: bool) {
        match self {
            Flag::Seen => flags.seen = on,
            Flag::Flagged => flags.flagged = on,
            Flag::Answered => {
                flags.answered = on;
                flags.acted = 0;
            }
            Flag::Forwarded => {
                flags.forwarded = on;
                flags.acted = 0;
            }
            Flag::Deleted => flags.deleted = on,
        }
    }

    pub fn get(self, flags: &Flags) -> bool {
        match self {
            Flag::Seen => flags.seen,
            Flag::Flagged => flags.flagged,
            Flag::Answered => flags.answered,
            Flag::Forwarded => flags.forwarded,
            Flag::Deleted => flags.deleted,
        }
    }
}

/// What the message list shows for a message: everything from its header, its flags and size,
/// and a short preview of the text once the body has been fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub key: MessageKey,
    /// `Message-ID` without angle brackets.
    #[serde(default)]
    pub message_id: String,
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: EmailAddress,
    #[serde(default)]
    pub to: Vec<EmailAddress>,
    #[serde(default)]
    pub cc: Vec<EmailAddress>,
    /// Unix seconds (UTC) from the `Date` header, or the server's INTERNALDATE.
    #[serde(default)]
    pub date: i64,
    /// When the server received it (Unix seconds; 0: not known), what mail kept for so long is
    /// measured by, as the server measures it (a message's own date can be far older).
    #[serde(default)]
    pub received: i64,
    #[serde(default)]
    pub size: u32,
    #[serde(default)]
    pub flags: Flags,
    #[serde(default)]
    pub has_attachments: bool,
    #[serde(default)]
    pub preview: String,
    /// CONDSTORE modification sequence of the last flag change seen (RFC 7162).
    #[serde(default)]
    pub modseq: u64,
    /// Sent in bulk: a mailing list, newsletter or automatic message (`List-Id`,
    /// `List-Unsubscribe`, `Precedence: bulk`, `Auto-Submitted`, a `multipart/report`). Such mail
    /// goes to Other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bulk: bool,
    /// The message mentions the account's own address (`@…` as a `mailto:` link in its HTML
    /// body), worked out once, bounded, from its source when that came; false until then, and
    /// for mail whose source was never read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mentioned: bool,
    /// The mailing list it came through, as its `List-Id` says (RFC 2919: a name and the list's
    /// id, `Team news <news.example.org>`), for rules to tell lists apart (issue #288); empty
    /// for other mail, and for mail cached before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list_id: String,
    /// How important the sender marked it: 1 high, -1 low, 0 normal (`Importance`, `X-Priority`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub importance: i8,
    /// The voting buttons the sender put on it (Exchange's verb stream), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voting: Vec<String>,
    /// The choice this user sent from here, once the vote has gone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voted: String,
    /// Signed or encrypted with S/MIME, as its header says (a claim until the message is opened
    /// and checked; an encrypted one may be signed inside too).
    #[serde(default, skip_serializing_if = "Smime::is_none")]
    pub smime: Smime,
    /// What it is beyond mail (a report, a meeting message, an automatic reply, a recall), as its
    /// server or its source says; [`MessageKind::Unknown`] until one has, and then not written.
    /// Read leniently: a value another version wrote reads as not said yet.
    #[serde(default, skip_serializing_if = "MessageKind::is_unknown", deserialize_with = "thread::kind::lenient")]
    pub kind: MessageKind,
    /// A draft of a forward: the message it forwards ([`MessageKey::to_id`]), as the draft's
    /// copy names it, for the list to mark that message `[Draft]` as it marks one a reply was
    /// begun to; empty for other mail.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub forward_of: String,
}

fn is_zero(n: &i8) -> bool {
    *n == 0
}

fn is_zero_time(t: &i64) -> bool {
    *t == 0
}

impl Summary {
    /// When it came in: the server's time it was received, else its own date.
    pub fn received_at(&self) -> i64 {
        if self.received != 0 { self.received } else { self.date }
    }

    /// The subject with reply and forward prefixes removed, for conversation grouping.
    pub fn base_subject(&self) -> String {
        thread::base_subject(&self.subject)
    }
}

/// Sort newest first, with the key as a tie-breaker so the order is stable.
pub fn sort_newest_first<M: std::borrow::Borrow<Summary>>(list: &mut [M]) {
    list.sort_by(|a, b| {
        let (a, b) = (a.borrow(), b.borrow());
        b.received_at().cmp(&a.received_at()).then_with(|| b.key.cmp(&a.key))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_mailboxs_folders_stay_under_it() {
        let f = |path: &str, role: FolderRole| Folder {
            account: "a".into(),
            path: path.into(),
            delimiter: Some('/'),
            role,
            selectable: true,
            unread: 0,
            total: 0,
            name: None,
            mailbox: None,
            mailbox_role: FolderRole::Other,
            archive: false,
            archive_tag: None,
            retention_tag: None,
            root: 0,
        };
        let mut list = vec![
            f("support@contoso.example/Projects", FolderRole::Other),
            f("Archive", FolderRole::Archive),
            f("support@contoso.example/Sent Items", FolderRole::Sent),
            f("support@contoso.example/Inbox/Escalated", FolderRole::Other),
            f("support@contoso.example", FolderRole::Other),
            f("support@contoso.example/Inbox", FolderRole::Inbox),
            f("INBOX", FolderRole::Inbox),
            f("Projects", FolderRole::Other),
        ];
        sort_folders(&mut list);
        let paths: Vec<&str> = list.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "INBOX",
                "Archive",
                "Projects",
                "support@contoso.example",
                "support@contoso.example/Inbox",
                "support@contoso.example/Inbox/Escalated",
                "support@contoso.example/Sent Items",
                "support@contoso.example/Projects",
            ]
        );
        let config = AccountConfig { shared_mailboxes: vec!["support@contoso.example".into()], ..Default::default() };
        assert_eq!(config.folder_owner("support@contoso.example/Inbox"), Some("support@contoso.example"));
        assert_eq!(config.folder_owner("SUPPORT@contoso.example"), Some("support@contoso.example"));
        assert_eq!(config.folder_owner("support@contoso.examples/Inbox"), None);
        assert_eq!(config.folder_owner("INBOX"), None);
    }

    #[test]
    fn a_folder_made_in_another_follows_it() {
        let f = |path: &str, role: FolderRole| Folder {
            account: "a".into(),
            path: path.into(),
            delimiter: Some('/'),
            role,
            selectable: true,
            ..Default::default()
        };
        let mut list = vec![
            f("Projects", FolderRole::Other),
            f("Deleted Items", FolderRole::Trash),
            f("INBOX/gzamer", FolderRole::Other),
            f("Sent Items", FolderRole::Sent),
            f("INBOX", FolderRole::Inbox),
            f("Projects/Short film", FolderRole::Other),
            f("[Gmail]/Sent Mail", FolderRole::Sent),
            f("[Gmail]", FolderRole::Other),
        ];
        sort_folders(&mut list);
        let order: Vec<&str> = list.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            order,
            ["INBOX", "INBOX/gzamer", "[Gmail]/Sent Mail", "Sent Items", "Deleted Items", "[Gmail]", "Projects", "Projects/Short film"],
        );
    }

    #[test]
    fn guesses_servers_from_the_domain() {
        // An organisation's own Microsoft app registration goes with the account (read as
        // absent from a file kept before it could), and is checked for what it could be.
        let kept: AccountConfig = serde_json::from_str(r#"{"id":"a1","name":"Zoe","email":"zoe@contoso.example","username":"zoe@contoso.example","imap":{"host":"","port":0},"smtp":{"host":"","port":0}}"#).unwrap();
        assert_eq!((kept.oauth_client_id.as_deref(), kept.oauth_tenant.as_deref()), (None, None));
        assert!(!kept.own_oauth_app() && !microsoft_sign_in_possible(&kept, &[]) && microsoft_sign_in_possible(&kept, &["microsoft".to_string()]));
        let mut own = kept.clone();
        own.oauth_client_id = Some("11111111-2222-3333-4444-555555555555".into());
        own.oauth_tenant = Some("contoso.onmicrosoft.com".into());
        let back: AccountConfig = serde_json::from_str(&serde_json::to_string(&own).unwrap()).unwrap();
        assert_eq!(
            (back.oauth_client_id.as_deref(), back.oauth_tenant.as_deref()),
            (Some("11111111-2222-3333-4444-555555555555"), Some("contoso.onmicrosoft.com"))
        );
        assert!(back.own_oauth_app() && microsoft_sign_in_possible(&back, &[]));
        assert!(!serde_json::to_string(&kept).unwrap().contains("oauth_client_id"), "left out when there's none");
        for good in ["11111111-2222-3333-4444-555555555555", "quatrelle-test"] {
            assert!(valid_oauth_client_id(good), "{good}");
        }
        for bad in ["", "not a client id!", &"x".repeat(101)] {
            assert!(!valid_oauth_client_id(bad), "{bad}");
        }
        for good in ["common", "organizations", "consumers", "contoso.onmicrosoft.com", "11111111-2222-3333-4444-555555555555"] {
            assert!(valid_oauth_tenant(good), "{good}");
        }
        for bad in ["", "bad tenant", ".contoso", "contoso.", "a/b", "-x"] {
            assert!(!valid_oauth_tenant(bad), "{bad}");
        }
        let a = AccountConfig::guess("zoe@example.org");
        assert_eq!(a.imap.host, "mail.example.org");
        assert_eq!(a.imap.port, 993);
        assert_eq!(a.smtp.port, 465);
        assert_eq!(a.username, "zoe@example.org");
        let g = AccountConfig::guess("x@gmail.com");
        assert_eq!(g.imap.host, "imap.gmail.com");
        assert_eq!(AccountConfig::guess("nonsense").imap.host, "");
    }

    #[test]
    fn oidc_settings_from_a_file_are_hostile() {
        // Nothing set: no provider, and nothing written back out.
        let plain: AccountConfig = serde_json::from_str(r#"{"id":"a1","name":"Zoe","email":"zoe@example.org","username":"zoe@example.org","imap":{"host":"","port":0},"smtp":{"host":"","port":0}}"#).unwrap();
        assert_eq!(plain.oidc(), None);
        assert!(!serde_json::to_string(&plain).unwrap().contains("oidc_issuer"), "left out when there's none");
        // A password account is never an OIDC one, whatever the file says.
        let mut wrong_oauth = plain.clone();
        wrong_oauth.oidc_issuer = Some("https://auth.example.org/realms/demo".into());
        wrong_oauth.oidc_client_id = Some("quatrelle".into());
        assert_eq!(wrong_oauth.oidc(), None);
        // An OIDC account needs both values, and both must check: one that doesn't is read as absent.
        let mut a = plain.clone();
        a.oauth = Some("oidc".into());
        a.oidc_issuer = Some("https://auth.example.org/realms/demo".into());
        a.oidc_client_id = Some("quatrelle".into());
        assert_eq!(a.oidc(), Some(("https://auth.example.org/realms/demo", "quatrelle")));
        for bad in [
            "http://auth.example.org/realms/demo",
            "https://user:pass@auth.example.org/realms/demo",
            "https://auth.example.org/realms/demo?x=1",
            "https://auth.example.org/realms/demo#f",
            "https://",
            "ftp://auth.example.org",
            "",
        ] {
            a.oidc_issuer = Some(bad.into());
            assert_eq!(a.oidc(), None, "{bad}");
        }
        let long = format!("https://{}", "a".repeat(600));
        assert!(long.len() > 512);
        a.oidc_issuer = Some(long);
        assert_eq!(a.oidc(), None, "over 512 bytes");
        a.oidc_issuer = Some("https://auth.example.org/realms/demo".into());
        for bad_client in ["", "a b", "a/b", "aéb"] {
            a.oidc_client_id = Some(bad_client.into());
            assert_eq!(a.oidc(), None, "{bad_client}");
        }
        let too_long = "x".repeat(101);
        a.oidc_client_id = Some(too_long);
        assert_eq!(a.oidc(), None, "over 100 bytes");
        for good_client in ["quatrelle", "app_1.2-x"] {
            a.oidc_client_id = Some(good_client.into());
            assert!(a.oidc().is_some(), "{good_client}");
        }
        // One field only: not a provider.
        let mut half = plain.clone();
        half.oauth = Some("oidc".into());
        half.oidc_issuer = Some("https://auth.example.org/realms/demo".into());
        assert_eq!(half.oidc(), None);
        // Round trip: the keys are written only when set.
        a.oidc_client_id = Some("quatrelle".into());
        let back: AccountConfig = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back.oidc(), a.oidc());
    }

    #[test]
    fn a_typed_issuer_loses_one_trailing_slash() {
        assert_eq!(oidc_issuer_typed("  https://auth.example.org/realms/demo/ "), "https://auth.example.org/realms/demo");
        assert_eq!(oidc_issuer_typed("https://auth.example.org/realms/demo//"), "https://auth.example.org/realms/demo/");
        assert_eq!(oidc_issuer_typed("https://auth.example.org"), "https://auth.example.org");
        assert!(valid_oidc_issuer(&oidc_issuer_typed(" https://auth.example.org/realms/demo/ ")));
        // Two slashes keep one: discovery (not this check) refuses the issuer then.
        assert_eq!(oidc_issuer_typed("https://auth.example.org//").trim_end_matches('/'), "https://auth.example.org");
        // The loopback is the tests' allowance (a real issuer is never there); localhost by name
        // isn't. A port, when there is one, is a real one — in every build, tests included.
        assert!(valid_oidc_issuer("http://127.0.0.1:8080/realms/demo"));
        assert!(valid_oidc_issuer("https://auth.example.org:8443/realms/demo"));
        assert!(!valid_oidc_issuer("http://127.0.0.1:abc/realms/demo"));
        assert!(!valid_oidc_issuer("http://127.0.0.1:0/realms/demo"));
        assert!(!valid_oidc_issuer("https://auth.example.org:abc/realms/demo"));
        assert!(!valid_oidc_issuer("http://localhost/realms/demo"));
        assert!(!valid_oidc_issuer("http://127.0.0.1.evil.example/realms/demo"));
    }

    #[test]
    fn folder_roles_from_names_and_attributes() {
        assert_eq!(FolderRole::from_name("INBOX", Some('/')), FolderRole::Inbox);
        assert_eq!(FolderRole::from_name("INBOX.Sent", Some('.')), FolderRole::Sent);
        // In other languages (issue #19), as the server writes them (modified UTF-7) or as read.
        assert_eq!(FolderRole::from_name("INBOX.Gesendet", Some('.')), FolderRole::Sent);
        assert_eq!(FolderRole::from_name("Gesendete Elemente", None), FolderRole::Sent);
        assert_eq!(FolderRole::from_name("Envoy&AOk-s", Some('/')), FolderRole::Sent);
        assert_eq!(FolderRole::from_name("&BB4EQgQ,BEAEMAQyBDsENQQ9BD0ESwQ1-", Some('/')), FolderRole::Sent);
        assert_eq!(FolderRole::from_name("Elementos enviados", None), FolderRole::Sent);
        assert_eq!(FolderRole::from_name("Gesendet/Alt", Some('/')), FolderRole::Other, "a folder inside it is just a folder");
        // Further down, a folder of the user's own (issue #19).
        assert_eq!(FolderRole::from_name("INBOX.Clients.Sent", Some('.')), FolderRole::Other);
        assert_eq!(FolderRole::from_name("Clients/Sent", Some('/')), FolderRole::Other);
        assert_eq!(FolderRole::from_name("INBOX/Drafts", Some('/')), FolderRole::Drafts);
        assert_eq!(FolderRole::from_name("Deleted Items", None), FolderRole::Trash);
        assert_eq!(FolderRole::from_name("Projects", Some('/')), FolderRole::Other);
        assert_eq!(FolderRole::from_attribute("\\Junk"), Some(FolderRole::Junk));
        assert_eq!(FolderRole::from_attribute("\\HasChildren"), None);
    }

    #[test]
    fn folder_names_and_depth() {
        let f = Folder { path: "Projects/Caf&AOk-".into(), delimiter: Some('/'), ..Default::default() };
        assert_eq!(f.display_name(), "Café");
        assert_eq!(f.depth(), 1);
        let inbox = Folder { path: "INBOX".into(), delimiter: Some('.'), role: FolderRole::Inbox, ..Default::default() };
        assert_eq!(inbox.display_name(), "Inbox");
        assert_eq!(inbox.depth(), 0);
    }

    #[test]
    fn message_key_round_trips_through_its_id() {
        let k = MessageKey { account: "a1".into(), folder: "INBOX/Sub:folder".into(), validity: 7, uid: 42 };
        assert_eq!(MessageKey::from_id(&k.to_id()), Some(k));
        assert_eq!(MessageKey::from_id("junk"), None);
        assert_eq!(MessageKey::from_id("a:x:1:F"), None);
    }

    #[test]
    fn flags_round_trip() {
        let f = Flags::from_imap(["\\Seen", "\\FLAGGED", "$Forwarded", "$Junk", "\\Recent", "work", "WORK"]);
        assert!(f.seen && f.flagged && f.forwarded && !f.answered);
        assert_eq!(f.keywords, vec!["$Junk".to_string(), "work".to_string()]);
        assert_eq!(f.to_imap(), "\\Seen \\Flagged $Forwarded $Junk work");
        let mut f = Flags::default();
        f.set_keyword(PINNED, true);
        assert!(f.pinned() && f.has("$pinned"));
        f.set_keyword("$PINNED", false);
        assert!(!f.pinned());
        f.set_keyword(FOLLOW_UP_COMPLETE, true);
        assert!(f.follow_up_complete());
        f.flagged = true;
        assert!(!f.follow_up_complete(), "flagged again");
        // The server's time goes with a change made here.
        f.completed = 1_791_979_200;
        f.set_keyword("$followupcomplete", false);
        assert_eq!(f.completed, 0);
        // So does the time of the last reply or forward (Exchange's), unwritten when none.
        assert!(serde_json::to_value(&f).unwrap().get("acted").is_none());
        f.acted = 1_791_979_200;
        assert_eq!(serde_json::to_value(&f).unwrap()["acted"], 1_791_979_200);
        Flag::Forwarded.set(&mut f, true);
        assert!(f.forwarded && f.acted == 0);
    }

    #[test]
    fn keywords() {
        assert!(is_keyword("$label1") && is_keyword("to_do"));
        assert!(!is_keyword("two words") && !is_keyword("\\Seen") && !is_keyword("a(b") && !is_keyword(""));
        assert_eq!(keyword_for("To do"), "to_do");
        assert!(keyword_for("Café").starts_with("cat_") && is_keyword(&keyword_for("Café")));
        assert_eq!(keyword_for("Café"), keyword_for(" café "));
        assert_eq!(keyword_for("$x"), "cat_$x");
        assert!(is_keyword(&keyword_for("Projects: Film!")));
    }

    #[test]
    fn folder_paths() {
        assert!(is_within("A/B", "A", Some('/')));
        assert!(is_within("A", "A", Some('/')));
        assert!(!is_within("AB", "A", Some('/')));
        assert!(!is_within("A/B", "A", None));
        assert_eq!(rebase_path("A/B/C", "A/B", "X", Some('/')).as_deref(), Some("X/C"));
        assert_eq!(rebase_path("A/BC", "A/B", "X", Some('/')), None);
        assert_eq!(child_path(Some("Projects"), Some('/'), "Café").as_deref(), Ok("Projects/Caf&AOk-"));
        assert_eq!(child_path(None, Some('.'), " Plans ").as_deref(), Ok("Plans"));
        assert!(child_path(None, Some('/'), "a/b").is_err());
        assert!(child_path(Some("X"), None, "a").is_err());
        assert!(child_path(None, None, "  ").is_err());
        assert!(child_path(None, None, "*").is_err());
    }

    #[test]
    fn folders_sort_special_first() {
        let mk = |p: &str, r| Folder { path: p.into(), role: r, delimiter: Some('/'), ..Default::default() };
        let mut v =
            vec![mk("Zeta", FolderRole::Other), mk("Trash", FolderRole::Trash), mk("INBOX", FolderRole::Inbox), mk("Alpha", FolderRole::Other)];
        sort_folders(&mut v);
        let names: Vec<_> = v.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["INBOX", "Trash", "Alpha", "Zeta"]);
    }

    /// Issue #353: under the root folder INBOX, `INBOX.Projects` is a top folder (its own folders
    /// in it), in the user's order among the others; a folder elsewhere, a shared mailbox's and a
    /// name that only starts like the root's are left as they are.
    #[test]
    fn folders_under_the_root_are_top_folders() {
        let f = |path: &str, role| Folder { path: path.into(), delimiter: Some('.'), role, selectable: true, ..Default::default() };
        let mut folders = vec![
            f("INBOX.Projects.2026", FolderRole::Other),
            f("INBOX.Alpha", FolderRole::Other),
            f("INBOX.Projects", FolderRole::Other),
            f("INBOX", FolderRole::Inbox),
            f("INBOX.Sent", FolderRole::Sent),
            f("INBOXES", FolderRole::Other),
            Folder { mailbox: Some("desk@x".into()), ..f("INBOX.Desk", FolderRole::Other) },
        ];
        assert_eq!(inbox_root(&folders), None, "INBOXES isn't under it");
        assert_eq!(inbox_root(&folders[..5]).as_deref(), Some("INBOX"));
        let mut kept = folders[..5].to_vec();
        arrange_folders(&mut kept, None, false);
        assert!(kept.iter().all(|x| x.root == 0), "not guessed but for IMAP");
        arrange_folders(&mut kept, None, true);
        assert_eq!(kept.iter().find(|x| x.path == "INBOX.Sent").map(|x| x.root), Some(6), "guessed");
        arrange_folders(&mut folders, Some("inbox."), false);
        let root = |p: &str| folders.iter().find(|x| x.path == p).map(|x| (x.root, x.depth(), x.tree_path().to_string()));
        assert_eq!(root("INBOX.Projects.2026"), Some((6, 1, "Projects.2026".into())));
        assert_eq!(root("INBOX"), Some((0, 0, "INBOX".into())), "the root itself");
        assert_eq!(root("INBOXES"), Some((0, 0, "INBOXES".into())));
        assert_eq!(root("INBOX.Desk").map(|r| r.0), Some(0), "another mailbox's");
        let mut named = vec![f("Entr&AOk-e", FolderRole::Other), f("Entr&AOk-e.Plans", FolderRole::Other)];
        mark_root(&mut named, Some("Entrée"));
        assert_eq!(named.iter().map(Folder::depth).collect::<Vec<_>>(), [0, 0], "its name as it reads");
        mark_root(&mut folders, None);
        assert!(folders.iter().all(|x| x.root == 0));
    }
}
