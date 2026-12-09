// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the connections to an account's servers showed of their encryption in this run, for
//! File › Info: whether the key exchange was post-quantum, and whether an authority in the
//! chain the server sent has an ECDSA P-256 key. Kept in memory only: it changes with the
//! server.

use serde::{Deserialize, Serialize};

/// The most servers told of an account: its settings name a few (IMAP or POP, SMTP,
/// ManageSieve; or Exchange, Graph, JMAP), and Autodiscover and CalDAV find one or two more.
pub const SERVERS_TOLD_MAX: usize = 16;

/// What an account reaches one of its servers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerRole {
    Imap,
    Pop,
    Smtp,
    Sieve,
    Ews,
    Graph,
    Jmap,
    Dav,
}

impl ServerRole {
    /// Its protocol's name, as it's written in every language.
    pub fn protocol(self) -> &'static str {
        match self {
            ServerRole::Imap => "IMAP",
            ServerRole::Pop => "POP",
            ServerRole::Smtp => "SMTP",
            ServerRole::Sieve => "ManageSieve",
            ServerRole::Ews => "EWS",
            ServerRole::Graph => "Microsoft Graph",
            ServerRole::Jmap => "JMAP",
            ServerRole::Dav => "CalDAV/CardDAV",
        }
    }
}

/// What the last connection to one of an account's servers showed, in this run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerTls {
    pub role: ServerRole,
    /// The server's name as the account has it (its settings, or what Autodiscover or CalDAV
    /// found), never its certificate's; lower case.
    pub host: String,
    pub port: u16,
    /// The key exchange, as TLS names it (`X25519MLKEM768`, `X25519`, `P-256`, `P-384`); empty
    /// when it isn't known (an SMTP connection that took neither of the first two).
    #[serde(default)]
    pub exchange: String,
    /// The key exchange was the post-quantum hybrid X25519MLKEM768: what's recorded of the
    /// connection today can't be read once quantum computers break X25519.
    #[serde(default)]
    pub post_quantum: bool,
    /// An authority in the chain the server sent has an ECDSA P-256 key.
    #[serde(default)]
    pub p256_authority: bool,
}
