// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the connections to an account's own servers showed, for File › Info: whether the key
//! exchange was the post-quantum hybrid ([`super::kx`]), and whether an authority in the chain
//! the server sent has an ECDSA P-256 key, as Chrome stops trusting from 15 March 2027
//! (Quatrelle still trusts them). Nothing here changes a connection or decides anything.
//!
//! Only an account's servers are noted: those its settings name ([`start`]), and those found as
//! it runs (Exchange's by Autodiscover, CalDAV's home: [`watch_url`]), each by the name and port
//! the account has for it, never its certificate's. A picture's host, Autodiscover's own
//! requests, a sign-in page: none of them. What was noted lasts the run, in memory only: it
//! changes with the server. The account's worker tells it when it changed ([`news`]).
//!
//! Hostile here: the certificates, which come from the server before any trust. Only those past
//! the server's own are read, [`AUTHORITIES_READ_MAX`] at most, each of a bounded length
//! ([`quatrelle_smime::cert::p256_authority`]), behind a guard against the parser's panic; one
//! that can't be read says nothing. The verified chain isn't at hand (rustls's verifier keeps
//! it to itself), and the root isn't sent: the authorities the server sends are what's read,
//! the one that signed its certificate first.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use quatrelle_model::AccountConfig;
use quatrelle_model::job::{SERVERS_TOLD_MAX, ServerRole, ServerTls};
use rustls::{CommonState, NamedGroup};

/// The most accounts whose servers are noted in a run. More in the tests, whose accounts, each
/// with an id of its own, all live in one process.
const ACCOUNTS_MAX: usize = if cfg!(test) { 4096 } else { 64 };
/// The most servers whose connections are remembered: every account's, and a few more for
/// servers an account no longer names.
const SHOWN_MAX: usize = ACCOUNTS_MAX * SERVERS_TOLD_MAX;
/// The most certificates read past the server's own: more authorities than any chain has
/// (WebPKI follows six at most).
const AUTHORITIES_READ_MAX: usize = 8;
/// The longest host name kept.
const HOST_MAX: usize = 253;

/// A server: its name, as [`name`] writes it, and its port.
type Place = (String, u16);

/// What a connection showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The key exchange, as File › Info names it ([`exchange_name`]); empty when not known.
    pub(crate) exchange: String,
    pub(crate) post_quantum: bool,
    pub(crate) p256_authority: bool,
}

/// What's noted in a run.
struct Seen {
    /// Each account's servers, and what it reaches them for.
    servers: BTreeMap<String, BTreeSet<(ServerRole, String, u16)>>,
    /// What the last connection to each server showed.
    shown: BTreeMap<Place, Shown>,
    /// What each account was last told.
    told: BTreeMap<String, Vec<ServerTls>>,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { servers: BTreeMap::new(), shown: BTreeMap::new(), told: BTreeMap::new() });

fn seen() -> MutexGuard<'static, Seen> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An account starts, or starts again (its settings changed): its servers are those its
/// settings name, and nothing's been told of them yet. What its servers showed stays: it's of
/// the servers, not of the account.
pub(crate) fn start(acc: &AccountConfig, sieve_port: u16) {
    {
        let mut s = seen();
        s.servers.remove(&acc.id);
        s.told.remove(&acc.id);
    }
    for (role, host, port) in named(acc, sieve_port) {
        watch(&acc.id, role, &host, port);
    }
}

/// An account gone: its servers no longer count.
pub(crate) fn forget(account: &str) {
    let mut s = seen();
    s.servers.remove(account);
    s.told.remove(account);
}

/// The servers an account's settings name, with what for: the web address of an Exchange,
/// Graph or JMAP account (Exchange's when it's set, not found); otherwise the IMAP server, its
/// ManageSieve beside it, or the POP server, and the SMTP server.
fn named(acc: &AccountConfig, sieve_port: u16) -> Vec<(ServerRole, String, u16)> {
    let mut out = Vec::new();
    for (role, url) in [(ServerRole::Graph, &acc.graph), (ServerRole::Jmap, &acc.jmap), (ServerRole::Ews, &acc.ews)] {
        if let Some(u) = url.as_deref().and_then(|u| crate::http::Url::parse(u).ok()).filter(|u| u.https) {
            out.push((role, u.host, u.port));
        }
    }
    if acc.is_api() {
        return out;
    }
    match &acc.pop {
        Some(pop) => out.push((ServerRole::Pop, pop.host.clone(), pop.port)),
        None => {
            out.push((ServerRole::Imap, acc.imap.host.clone(), acc.imap.port));
            out.push((ServerRole::Sieve, acc.imap.host.clone(), sieve_port));
        }
    }
    out.push((ServerRole::Smtp, acc.smtp.host.clone(), acc.smtp.port));
    out
}

/// One more server of `account`'s, found as it runs at the web address `url`: Exchange's by
/// Autodiscover, CalDAV's or CardDAV's home. Its connections are noted from now on.
pub(crate) fn watch_url(account: &str, role: ServerRole, url: &str) {
    if let Ok(u) = crate::http::Url::parse(url)
        && u.https
    {
        watch(account, role, &u.host, u.port);
    }
}

/// `host` at `port` is one of `account`'s servers, reached for `role`: so many accounts, and so
/// many servers each, at most.
pub(crate) fn watch(account: &str, role: ServerRole, host: &str, port: u16) {
    let host = name(host);
    if host.is_empty() {
        return;
    }
    let mut s = seen();
    if !s.servers.contains_key(account) && s.servers.len() >= ACCOUNTS_MAX {
        return;
    }
    let servers = s.servers.entry(account.to_string()).or_default();
    if servers.len() < SERVERS_TOLD_MAX {
        servers.insert((role, host, port));
    }
}

/// A host name as it's noted: without spaces around or a final dot, in lower case, so long at
/// most.
fn name(host: &str) -> String {
    host.trim().trim_end_matches('.').chars().take(HOST_MAX).collect::<String>().to_ascii_lowercase()
}

/// Whether `place` is one of an account's servers.
fn watched(s: &Seen, place: &Place) -> bool {
    s.servers.values().any(|servers| servers.iter().any(|(_, host, port)| *host == place.0 && *port == place.1))
}

/// A connection to `host` was made at `port` (the address it reached; none known, nothing
/// noted): what it showed, noted when it's one of an account's servers. Called once the
/// handshake is done, its certificates checked.
pub(crate) fn note(host: &str, port: Option<u16>, conn: &CommonState) {
    let Some(port) = port else { return };
    let place = (name(host), port);
    if !watched(&seen(), &place) {
        return;
    }
    let group = conn.negotiated_key_exchange_group().map(|g| g.name());
    let authorities = conn.peer_certificates().unwrap_or_default().iter().skip(1).take(AUTHORITIES_READ_MAX).map(|c| c.to_vec()).collect();
    keep(place, shown(group, authorities));
}

/// The same for SMTP, whose connection lettre keeps: its certificates as lettre gives them
/// (`chain`, asked only for a server noted), and the key exchange as this thread's hybrid offer
/// ended ([`super::kx::taken`]), the handshake having run here.
pub(crate) fn note_smtp(host: &str, port: u16, chain: impl FnOnce() -> Vec<Vec<u8>>) {
    let place = (name(host), port);
    if !watched(&seen(), &place) {
        return;
    }
    let authorities = chain().into_iter().skip(1).take(AUTHORITIES_READ_MAX).collect();
    keep(place, shown(super::kx::taken(), authorities));
}

/// What a connection that took `group` showed, `authorities` being the certificates its
/// server sent past its own.
pub(crate) fn shown(group: Option<NamedGroup>, authorities: Vec<Vec<u8>>) -> Shown {
    Shown {
        exchange: group.map(exchange_name).unwrap_or_default(),
        post_quantum: group == Some(NamedGroup::X25519MLKEM768),
        p256_authority: p256_among(&authorities),
    }
}

/// A key exchange, as File › Info names it: the curves as P-256 and P-384, the others as TLS
/// does.
fn exchange_name(group: NamedGroup) -> String {
    match group {
        NamedGroup::secp256r1 => "P-256".into(),
        NamedGroup::secp384r1 => "P-384".into(),
        NamedGroup::secp521r1 => "P-521".into(),
        other => format!("{other:?}"),
    }
}

/// Whether one of `authorities` (DER) is an authority's whose key is on P-256. A panic of the
/// certificates' parser is read as no: the connection it's about is made, and goes on.
fn p256_among(authorities: &[Vec<u8>]) -> bool {
    std::panic::catch_unwind(|| authorities.iter().any(|c| quatrelle_smime::cert::p256_authority(c))).unwrap_or(false)
}

/// Keeps what the connection to `place` showed. Past [`SHOWN_MAX`], what's kept of servers no
/// account names any more goes first.
pub(crate) fn keep(place: Place, what: Shown) {
    let mut s = seen();
    if !s.shown.contains_key(&place) && s.shown.len() >= SHOWN_MAX {
        let named: BTreeSet<Place> = s.servers.values().flatten().map(|(_, host, port)| (host.clone(), *port)).collect();
        s.shown.retain(|p, _| named.contains(p));
        if s.shown.len() >= SHOWN_MAX {
            return;
        }
    }
    s.shown.insert(place, what);
}

/// What `account`'s servers showed, when it changed since it was last told: every one joined in
/// this run, by what it's reached for (a server reached for two things, once). `None` when
/// nothing changed.
pub(crate) fn news(account: &str) -> Option<Vec<ServerTls>> {
    let mut s = seen();
    let mut now: Vec<ServerTls> = Vec::new();
    for (role, host, port) in s.servers.get(account)? {
        let Some(shown) = s.shown.get(&(host.clone(), *port)) else { continue };
        if now.iter().any(|n| n.host == *host && n.port == *port) {
            continue;
        }
        now.push(ServerTls {
            role: *role,
            host: host.clone(),
            port: *port,
            exchange: shown.exchange.clone(),
            post_quantum: shown.post_quantum,
            p256_authority: shown.p256_authority,
        });
    }
    if s.told.get(account).map_or(now.is_empty(), |told| *told == now) {
        return None;
    }
    s.told.insert(account.to_string(), now.clone());
    Some(now)
}

#[cfg(test)]
pub(crate) mod test_chains;
#[cfg(test)]
mod tests;
