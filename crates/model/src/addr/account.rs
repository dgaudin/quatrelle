// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A mail account's settings, as they're kept: its addresses, servers, sign-in and signature.

use serde::{Deserialize, Serialize};

use crate::{AccountRole, ServerConfig, addr, valid_nextcloud_base};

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
    /// The name Quatrelle shows this account by, in the folder pane and where an account is
    /// picked (Outlook's Account name). Empty: its address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account_name: String,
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
    /// Which of the named signatures (`signatures.json`) the account's is: the fields above are
    /// its copy, which a version that knows one signature per account reads and writes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_id: String,
    /// The one its replies and forwards get, when it's another.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature_replies_id: String,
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
    /// IMAP: the folders unsubscribed from here, by their paths: not shown nor kept on this
    /// computer while the server says they aren't subscribed to (`addr/subscriptions.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_folders: Vec<String>,
    /// IMAP: only the folders subscribed to on the server are shown, whoever unsubscribed from
    /// the others.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subscribed_only: bool,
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
