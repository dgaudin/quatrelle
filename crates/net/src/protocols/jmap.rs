// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! JMAP on the desktop: the portable transport in `quatrelle-jmap`, run over this crate's HTTP
//! client (each request waits for its answer, so the transport's futures are ready at once),
//! plus push over the session's EventSource (RFC 8620 §7.3).

use quatrelle_model::{Flags, Folder, MessageKey, Op};
use quatrelle_store::Store;
use zeroize::Zeroizing;

pub use quatrelle_jmap::{
    FOUND_MAX, FolderMark, Found, Imported, LookedFor, Mailbox, NUMBERING_UNREAD, Said, State, UNSAID, VALIDITY, block_on, folders, mark_of,
    name_special, session_url, utc_date,
};

use crate::sync::{SyncOptions, SyncReport};
use crate::{NetError, Result, http};

impl From<quatrelle_jmap::Error> for NetError {
    fn from(e: quatrelle_jmap::Error) -> NetError {
        use quatrelle_jmap::Error as E;
        match e {
            E::Io(m) => NetError::Io(std::io::Error::other(m)),
            E::Tls(m) => NetError::Tls(m),
            E::Protocol(m) => NetError::Protocol(m),
            E::No(m) => NetError::No(m),
            E::Bad(m) => NetError::Bad(m),
            E::Auth(m) => NetError::Auth(m),
            E::Closed(m) => NetError::Closed(m),
            E::Send(m) => NetError::not_sent(m),
            E::Store(e) => NetError::Store(e),
            E::Untrusted { site } => NetError::Untrusted { site },
            E::Unconfirmed(m) => NetError::Unconfirmed(m),
            E::NoReceipts => NetError::NoReceipts,
            E::Refused(m) => NetError::Refused(m),
        }
    }
}

impl From<NetError> for quatrelle_jmap::Error {
    fn from(e: NetError) -> quatrelle_jmap::Error {
        use quatrelle_jmap::Error as E;
        match e {
            NetError::Io(e) => E::Io(e.to_string()),
            NetError::Tls(m) => E::Tls(m),
            NetError::Protocol(m) => E::Protocol(m),
            NetError::No(m) | NetError::Refused(m) | NetError::Split(m) | NetError::Gone(m) => E::No(m),
            NetError::Sender(m) => E::Refused(m),
            NetError::Bad(m) => E::Bad(m),
            NetError::Auth(m) => E::Auth(m),
            NetError::Closed(m) => E::Closed(m),
            NetError::Smtp(m) | NetError::Later(m) | NetError::SmtpClosed(m) => E::Send(m),
            NetError::Unconfirmed(m) => E::Unconfirmed(m),
            NetError::NoReceipts => E::NoReceipts,
            NetError::Store(e) => E::Store(e),
            NetError::Untrusted { site } => E::Untrusted { site },
            k @ (NetError::Kerberos(_) | NetError::Session(_)) => E::No(k.to_string()),
        }
    }
}

/// This crate's HTTP client, for the portable transport.
pub struct Blocking;

/// The session's `Authorization` header, kept sealed.
struct Held(quatrelle_shield::Sealed);

impl quatrelle_jmap::Credential for Held {
    fn header(&self) -> Option<Zeroizing<String>> {
        // A header that can't be opened is none: nothing goes out with it.
        let mut out = Zeroizing::new(String::with_capacity(self.0.len()));
        self.0.open_str(|s| out.push_str(s))?;
        Some(out)
    }
}

impl quatrelle_jmap::Http for Blocking {
    fn keep(&self, header: Zeroizing<String>) -> Box<dyn quatrelle_jmap::Credential> {
        Box::new(Held(quatrelle_shield::Sealed::new(header.as_bytes())))
    }

    async fn send(&self, req: quatrelle_jmap::Request) -> quatrelle_jmap::Result<quatrelle_jmap::Response> {
        let once = req.once;
        // The header values move over (the credentials with them, wiped from the portable request).
        let mut req = req;
        let headers = req.headers.iter_mut().map(|(k, v)| (std::mem::take(k), Zeroizing::new(std::mem::take(&mut **v)))).collect();
        let body = Zeroizing::new(std::mem::take(&mut req.body));
        let r = http::Request { method: req.method, url: req.url, headers, body, max: req.max, trusted: req.trusted };
        let resp = if once { http::send_once(&r)? } else { http::send(&r)? };
        Ok(quatrelle_jmap::Response { status: resp.status, body: resp.body, url: resp.url })
    }
}

/// A signed-in JMAP session.
pub struct Client(quatrelle_jmap::Client<Blocking>);

impl Client {
    /// Fetch the session and check it offers mail. `bearer` signs in with an OAuth access token.
    pub fn connect(url: &str, user: &str, secret: &str, bearer: bool, trust: &quatrelle_model::addr::trust::Trust) -> Result<Client> {
        Ok(Client(block_on(quatrelle_jmap::Client::connect(Blocking, url, user, secret, bearer, trust))?))
    }

    /// Carry a new OAuth access token from now on.
    pub fn set_bearer(&mut self, token: &str) {
        self.0.set_bearer(token);
    }

    /// Listen for changes (`state` events, with `ping`s to keep the line open); `None` when the
    /// server doesn't push.
    pub fn events(&self) -> Result<Option<http::EventStream<crate::stream::Stream>>> {
        let Some(url) = self.0.events_url() else { return Ok(None) };
        let authorization = self.0.authorization()?;
        http::open_events(&url, &[("Authorization", authorization.as_str())]).map(Some)
    }

    /// The largest message's source the server takes, when it says so.
    pub fn max_upload(&self) -> Option<u64> {
        self.0.max_upload()
    }

    /// Space used and the limit in bytes for the whole account (RFC 9425); `None` without quotas.
    pub fn quota(&self) -> Result<Option<(u64, u64)>> {
        Ok(block_on(self.0.quota())?)
    }

    /// The automatic replies (RFC 8621 §8); an error when the server offers none.
    pub fn vacation(&self) -> Result<quatrelle_model::job::Vacation> {
        Ok(block_on(self.0.vacation())?)
    }

    pub fn set_vacation(&self, v: &quatrelle_model::job::Vacation) -> Result<()> {
        Ok(block_on(self.0.set_vacation(v))?)
    }
}

/// Refresh the folder list (and the mailbox ids behind it).
pub fn list_folders(c: &Client, st: &mut State, account: &str) -> Result<Vec<Folder>> {
    Ok(block_on(quatrelle_jmap::list_folders(&c.0, st, account))?)
}

/// Bring one folder's cache up to date.
pub fn sync_folder(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, opts: &SyncOptions) -> Result<SyncReport> {
    sync_folder_at(c, st, store, account, folder, opts, crate::worker::now())
}

/// [`sync_folder`] as of `now` (Unix seconds): what came in before the time kept leaves the cache.
pub fn sync_folder_at(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, opts: &SyncOptions, now: i64) -> Result<SyncReport> {
    Ok(block_on(quatrelle_jmap::sync_folder(&c.0, st, store, account, folder, opts, now))?)
}

/// Download, newest first, up to `budget` sources of a folder's kept messages that have none
/// yet (whatever their size when `opts.full`); how many are still to download.
pub fn download_ahead(c: &Client, st: &State, store: &Store, account: &str, folder: &str, opts: &SyncOptions, budget: usize) -> Result<usize> {
    Ok(block_on(quatrelle_jmap::download_ahead(&c.0, st, store, account, folder, opts, budget))?)
}

/// What the server finds in a folder for a search (issue #4), brought into its list.
pub fn find_on_server(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    filter: &serde_json::Value,
    cap: usize,
) -> Result<(Vec<MessageKey>, usize)> {
    Ok(block_on(quatrelle_jmap::find_on_server(&c.0, st, store, account, folder, filter, cap))?)
}

/// Of the messages `ids`, those still in `folder`, brought into its list past the window: their keys.
pub fn bring_still_in(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, ids: &[String]) -> Result<Vec<MessageKey>> {
    Ok(block_on(quatrelle_jmap::bring_still_in(&c.0, st, store, account, folder, ids))?)
}

/// Download one message's source (and cache it), with its summary filled from it.
pub fn fetch_body(c: &Client, st: &State, store: &Store, key: &MessageKey) -> Result<(Vec<u8>, Option<quatrelle_model::Summary>)> {
    Ok(block_on(quatrelle_jmap::fetch_body(&c.0, st, store, key))?)
}

/// What the server says these messages are ([`State::checked`]).
pub fn marks(c: &Client, ids: &[String]) -> Result<Said> {
    block_on(quatrelle_jmap::marks(&c.0, ids)).map_err(|e| if e.is_passing() { NetError::Later(e.to_string()) } else { e.into() })
}

/// Where each of these messages is now ([`quatrelle_jmap::whereabouts`]).
pub fn whereabouts(c: &Client, ids: &[String]) -> Result<Vec<(String, Option<Vec<String>>)>> {
    block_on(quatrelle_jmap::whereabouts(&c.0, ids)).map_err(|e| if e.is_passing() { NetError::Later(e.to_string()) } else { e.into() })
}

/// Of `ids`, those still in `folder`, with their flags.
pub fn still_in(c: &Client, st: &State, folder: &str, ids: &[String]) -> Result<Vec<(String, Flags)>> {
    let mailbox = st.mailbox(folder)?.to_string();
    Ok(block_on(quatrelle_jmap::still_in(&c.0, &mailbox, ids))?)
}

/// The messages of `folder` with the Message-ID `mid` (no angle brackets), with what tells them apart.
pub fn by_message_id(c: &Client, st: &State, folder: &str, mid: &str) -> Result<Vec<Found>> {
    Ok(block_on(quatrelle_jmap::by_message_id(&c.0, st.mailbox(folder)?, mid))?)
}

/// A message filed in `folder` from its source, with these keywords, as received then (Unix seconds).
pub fn import_dated(c: &Client, st: &State, folder: &str, raw: &[u8], keywords: &[String], received: Option<i64>) -> Result<Imported> {
    let at = received.filter(|t| *t > 0).map(quatrelle_jmap::utc_date_string);
    Ok(block_on(quatrelle_jmap::import_dated(&c.0, raw, st.mailbox(folder)?, keywords, at.as_deref()))?)
}

/// The size of the message `id` when `folder` has it.
pub fn filed_there(c: &Client, st: &State, folder: &str, id: &str) -> Result<Option<u64>> {
    let at = st.mailbox(folder)?;
    let found = block_on(quatrelle_jmap::brief(&c.0, id))?;
    Ok(found.filter(|m| m.mailboxes.iter().any(|b| b == at)).map(|m| m.size))
}

/// Copy messages to the folder `to`: which were seen to (copied, or gone from the server), and
/// why the others weren't.
pub fn copy_messages(c: &Client, st: &State, keys: &[MessageKey], to: &str) -> (Vec<bool>, Result<()>) {
    let refused = |why: NetError| (vec![false; keys.len()], Err(why));
    let to = match st.mailbox(to) {
        Ok(to) => to,
        Err(e) => return refused(e.into()),
    };
    let ids: Option<Vec<String>> = keys.iter().map(|k| st.id(k.uid).filter(|_| k.validity == VALIDITY)).collect();
    let Some(ids) = ids else { return refused(NetError::No("a message is no longer on the server".into())) };
    let (done, r) = block_on(quatrelle_jmap::copy_emails(&c.0, &ids, to));
    (done, r.map_err(NetError::from))
}

/// Apply one change on the server.
pub fn apply_remote(c: &Client, st: &State, op: &Op) -> Result<()> {
    Ok(block_on(quatrelle_jmap::apply_remote(&c.0, st, op))?)
}

/// Give a message a new subject: its copy imported and checked, then it destroyed (issue #392).
pub fn set_subject(
    c: &Client,
    st: &mut State,
    store: &Store,
    key: &MessageKey,
    subject: &str,
    seen: u64,
) -> Result<Option<quatrelle_jmap::Replacement>> {
    Ok(block_on(quatrelle_jmap::set_subject(&c.0, st, store, key, subject, seen))?)
}

/// Store a message in a folder (a draft, or the copy of a sent message).
pub fn append(c: &Client, st: &State, folder: &str, raw: &[u8], keywords: &[&str]) -> Result<String> {
    Ok(block_on(quatrelle_jmap::append(&c.0, st, folder, raw, keywords))?)
}

/// Send a message: stored in the Sent folder, then submitted.
pub fn send(
    c: &Client,
    st: &State,
    sent: Option<&str>,
    raw: &[u8],
    from: &str,
    recipients: &[String],
    options: &quatrelle_model::SendOptions,
) -> Result<bool> {
    Ok(block_on(quatrelle_jmap::send(&c.0, st, sent, raw, from, recipients, options))?)
}

#[cfg(test)]
mod tests {
    use quatrelle_jmap::{Credential, Http};

    use super::*;

    #[test]
    fn jmap_client_keeps_its_authorization_sealed() {
        let kept = Blocking.keep(Zeroizing::new("Basic bWU6cHc=".to_string()));
        assert_eq!(kept.header().unwrap().as_str(), "Basic bWU6cHc=");
        let held = Held(quatrelle_shield::Sealed::new(b"Bearer tok-1"));
        assert_eq!(held.header().unwrap().as_str(), "Bearer tok-1");
        // Its `Debug` says a length at most.
        let shown = format!("{:?}", held.0);
        assert!(!shown.contains("tok-1") && !shown.contains("Bearer"), "{shown}");
        // A header that can't be opened is none, not an empty one.
        assert!(Held(quatrelle_shield::Sealed::damaged(12)).header().is_none());
    }
}
