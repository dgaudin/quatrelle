// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's network layer (native builds only).
//!
//! * [`stream`]: TCP with timeouts, TLS through rustls (Mozilla's roots and the system's, less
//!   what the system distrusts; the post-quantum hybrid X25519MLKEM768 offered first), STARTTLS.
//! * [`imap`]: a small, strict IMAP4rev1 client (RFC 3501) on top of `imap-proto`'s parser,
//!   with the extensions sync relies on: UIDPLUS, MOVE, CONDSTORE, IDLE, SPECIAL-USE, SASL-IR.
//! * [`sync`]: the folder synchronisation algorithm (RFC 4549, RFC 7162).
//! * [`jmap`]: the second transport, JMAP (RFC 8620/8621) over HTTPS, synced into the same cache.
//! * [`graph`]: the third, Microsoft Graph, for Exchange Online accounts.
//! * [`dav`]: calendars and address books, CalDAV and CardDAV.
//! * [`pst`]: importing Outlook data files (`.pst`) into an account on this computer.
//! * [`sieve`]: automatic replies on IMAP servers, through ManageSieve (RFC 5804).
//! * [`teams`]: Microsoft Teams chats through Graph (the Teams worker's client).
//! * [`webex`]: Webex's scheduled meetings through its public REST API.
//! * [`nextcloud`]: a Nextcloud server's sign-in (an app password) and Talk's conversations.
//! * [`phone`]: whether a Cisco telephone exchange takes Quatrelle as an encrypted telephone (SIP
//!   over TLS): a check of the command line's, no calls.
//! * [`smtp`]: message submission through `lettre` (RFC 6409, implicit TLS per RFC 8314).
//! * [`worker`]: one thread per account that runs the engine's [`Job`](quatrelle_model::Job)s
//!   and reports [`Event`](quatrelle_model::Event)s, keeping a connection open, idling on the
//!   Inbox for new mail and replaying changes made offline.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod autoconfig;
mod data_files;
pub mod dns;
mod exchange;
#[cfg(any(test, feature = "fakes"))]
// Test servers: `cfg(any(…))` hides from clippy that they are test code, hence its allows. Built
// for other crates' tests, only the Teams sample is used: the rest isn't dead in net's own.
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
mod fakes;
pub mod http;
pub mod llm;
pub mod oauth;
mod protocols;
pub mod stream;
pub mod sync;
pub mod teams;
pub mod updates;
pub mod webex;
pub mod worker;

/// Largest directory picture kept (bytes): a contact photo, not a photograph album.
pub(crate) const MAX_PICTURE: usize = 512 * 1024;

/// Why a server refuses a calendar made, renamed or deleted from here: Quatrelle doesn't change
/// that server's calendars (the engine doesn't ask it to).
pub(crate) const CALENDARS_NOT_HERE: &str = "this server's calendars aren't made or changed from here";

/// The system's time zone, for times written without one (`UTC` when it can't say): a local
/// midnight as Exchange's `PidLidCommon*` keeps a follow-up date ([MS-OXOFLAG] 3.1.4.1.3).
pub(crate) fn system_zone() -> quatrelle_model::zone::Zone {
    iana_time_zone::get_timezone().ok().and_then(|z| quatrelle_model::zone::Zone::named(&z)).unwrap_or_default()
}

/// A picture's media type, read from its first bytes: a directory photo arrives without a name.
pub(crate) fn picture_media(data: &[u8]) -> &'static str {
    match data {
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        _ => "image/jpeg",
    }
}

// Each module by its own name, wherever its file sits (`quatrelle_net::ews`, `crate::imap`).
use data_files::pst_pim;
pub use data_files::{msg, pst, pst_export};
use exchange::ews_pim;
#[doc(hidden)]
pub use exchange::ews_pim::scheduling::{room_lists_read, rooms_read, work_in as ews_work_in};
#[doc(hidden)]
pub use exchange::ews_pim::{
    card_of, contact_folders_listed, event_of, exception_of, guests_kept, note_of, own_organizer, shortcuts_checked, task_folders_listed, task_of,
};
pub use exchange::kerberos::{
    KdcClient, KdcSeen, KerberosContext, KerberosFailure, KrbErrorSeen, channel_bindings_bytes, krb_error_code, server_answer_is_accepted,
    ticket_is_kept,
};
pub use exchange::{ews, ews_sharing, graph, graph_pim, ntlm, work_time};
#[doc(hidden)]
pub use exchange::{mapi, oab};
#[cfg(feature = "fakes")]
pub use fakes::{
    CucmSample, EwsSample, OutsideSample, TeamsSample, WebexSample, cucm_sample, ews_sample, outside_sample, teams_sample, webex_sample,
};
#[cfg(test)]
use fakes::{fake, fake_graph, fake_nextcloud, fake_webex, phones};
pub use protocols::{dav, imap, jmap, nextcloud, phone, pop, sieve, smtp, web_calendar};

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("network: {0}")]
    Io(#[from] io::Error),
    #[error("secure connection: {0}")]
    Tls(String),
    /// The server's response could not be understood.
    #[error("unexpected server response: {0}")]
    Protocol(String),
    /// The server refused a command (`NO`).
    #[error("the server refused: {0}")]
    No(String),
    /// The server rejected a command as malformed (`BAD`).
    #[error("the server rejected the command: {0}")]
    Bad(String),
    /// Login failed: wrong user name or password, or the method isn't allowed.
    #[error("sign-in failed: {0}")]
    Auth(String),
    /// The server closed the connection (`BYE` or end of stream).
    #[error("the server closed the connection: {0}")]
    Closed(String),
    #[error("sending failed: {0}")]
    Smtp(String),
    /// The server takes nothing from this sender, whoever it's for: in full, as [`NetError::Smtp`]
    /// or [`NetError::No`] would say it. Another message from them would be refused the same.
    #[error("{0}")]
    Sender(String),
    /// The server asked to try again later (SMTP 4xx).
    #[error("the server asked to try again later: {0}")]
    Later(String),
    #[error("{0}")]
    Store(#[from] quatrelle_store::StoreError),
    /// Can't go on, for a reason said in full (what to do included): not a server's words.
    #[error("{0}")]
    Refused(String),
    /// Kerberos couldn't sign the account in, for this reason
    /// ([`quatrelle_model::addr::kerberos::KerberosProblem`]); a refused password comes as
    /// [`NetError::Auth`], like any other.
    #[error("kerberos: {0:?}")]
    Kerberos(quatrelle_model::addr::kerberos::KerberosProblem),
    /// The Kerberos ticket of this computer's own session couldn't sign the account in, for this
    /// reason. Apart from [`NetError::Kerberos`]: such an account has no password to ask for, and
    /// what helps is done to the session. No ticket, no domain controller answering or the clocks
    /// apart is a passing trouble, tried again as a lost network is ([`NetError::is_fatal`]); the
    /// rest waits until the account is asked to connect again.
    #[error("session: {0:?}")]
    Session(quatrelle_model::addr::kerberos::KerberosProblem),
    /// A proxy passed the two halves of an NTLM sign-in to two of the server's machines (issue
    /// #372), which refuse it whatever the password: what to change there, in full
    /// ([`quatrelle_model::PROXY_SPLIT`]). Not the password's fault, so it isn't asked for, and
    /// not tried again by itself (each try sends the password); a message being sent stays in the
    /// Outbox, to go once the account is asked to connect again.
    #[error("{0}")]
    Split(String),
    /// Microsoft won't take mail to send from this account over SMTP: its organisation turned
    /// that off (issue #403), and signing in again never clears it. Said in full
    /// ([`quatrelle_model::MICROSOFT_SMTP_CLOSED`], Microsoft's words after it). Not the
    /// password's fault, so it isn't asked for; the message stays in the Outbox, to go once the
    /// account moves to Microsoft Graph (or the organisation turns SMTP back on).
    #[error("{0}")]
    SmtpClosed(String),
    /// The item a change went to update isn't on the server any more (deleted there meanwhile),
    /// as its answer's code says: the server wins, the change made here goes.
    #[error("not on the server any more ({0})")]
    Gone(String),
    /// A redirect or a server's own answer named a site the account doesn't trust: nothing was
    /// sent there.
    #[error("{site} isn't allowed for this account")]
    Untrusted { site: String },
    /// The whole message went to the server, which never said whether it took it. Never sent again
    /// unless the user says so.
    #[error("the server didn't say whether it took the message, which may have gone: {0}")]
    Unconfirmed(String),
    /// A delivery receipt was asked for, and the outgoing server doesn't offer any (RFC 3461's
    /// `DSN`): the message wasn't handed over, for the user to say whether it goes without.
    #[error("{NO_RECEIPTS}")]
    NoReceipts,
}

/// Said when a delivery receipt was asked of a server that offers none.
pub const NO_RECEIPTS: &str = "the outgoing server doesn't offer delivery receipts, so the message wasn't sent";

impl NetError {
    /// A message refused by a server with an API, in its words: for its sender when its code says
    /// so (Microsoft's; RFC 8621 section 7.5), else for itself.
    pub(crate) fn not_sent(why: String) -> NetError {
        const SENDER: [&str; 4] = ["ErrorSendAsDenied", "forbiddenFrom", "forbiddenMailFrom", "forbiddenToSend"];
        if SENDER.iter().any(|code| why.contains(code)) { NetError::Sender(format!("sending failed: {why}")) } else { NetError::Smtp(why) }
    }

    /// Whether the connection is unusable after this error (reconnect needed).
    pub fn is_fatal(&self) -> bool {
        use quatrelle_model::addr::kerberos::KerberosProblem::{NoKdc, NoTicket, Skew};
        matches!(self, NetError::Io(_) | NetError::Tls(_) | NetError::Closed(_) | NetError::Protocol(_) | NetError::Session(NoTicket | NoKdc | Skew))
    }

    /// Whether sending may work later (keep the message in the Outbox rather than give up): a
    /// refused sign-in, one a proxy split, or sending over SMTP turned off by the organisation, is
    /// the account's problem, not the message's, and clears once that's seen to. A message that may have gone already (`Unconfirmed`) never is: sent
    /// again unasked, it arrives twice.
    pub fn is_retryable(&self) -> bool {
        self.is_fatal()
            || matches!(
                self,
                NetError::Later(_)
                    | NetError::Auth(_)
                    | NetError::Session(_)
                    | NetError::Split(_)
                    | NetError::SmtpClosed(_)
                    | NetError::Untrusted { .. }
            )
    }

    /// Whether the server won't sign the account in: a refused password (`Auth`), a sign-in with
    /// the computer's session that didn't go (`Session`), or one a proxy split (`Split`). What was being done stops there, and the account's connection with
    /// it: going on would send the password again for each thing.
    pub fn is_refused_sign_in(&self) -> bool {
        matches!(self, NetError::Auth(_) | NetError::Session(_) | NetError::Split(_))
    }
}

pub type Result<T> = std::result::Result<T, NetError>;

/// Whether an error says the thing asked about isn't on the server (any more): `Gone`, or the
/// refusal EWS gives for an item or a folder it doesn't have. Only that lets a delete or an answer
/// count as done; any other (access denied, the server busy) didn't happen, and the change stays.
pub(crate) fn gone(e: &NetError) -> bool {
    match e {
        NetError::Gone(_) => true,
        NetError::No(why) => why.starts_with("not on the server"),
        _ => false,
    }
}

/// The smart cards' PKCS #11 modules installed here, the likeliest first (S/MIME with a card).
pub fn card_modules() -> Vec<String> {
    quatrelle_keys::pkcs11::known_modules()
}

/// The root certificates this computer trusts (DER): what a signed message's chain must reach
/// to be trusted (S/MIME). The system's own store, as the user and their organisation keep it:
/// Windows' and macOS' stores, Linux's and the BSDs' bundle. None found, none: signatures still
/// hold, they just don't reach a trusted root.
pub fn trust_roots() -> Vec<Vec<u8>> {
    let found = rustls_native_certs::load_native_certs();
    for e in found.errors.iter().take(3) {
        log::info!("S/MIME roots: {e}");
    }
    found.certs.into_iter().map(|c| c.as_ref().to_vec()).collect()
}
