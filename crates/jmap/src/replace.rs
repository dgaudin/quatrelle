// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed (issue #392). JMAP keeps an Email as it came (RFC 8621 §4.1: its
//! headers can't change), so a copy with the new subject is imported where it is, with its
//! keywords and when it came (§4.8), read back and checked, and only then is it destroyed: there
//! is at least one copy on the server at every step, and a step asked again after an answer
//! that never came does it once.
//!
//! The copy is checked before the message goes: found by its Message-ID in the mailbox, and its
//! whole source, downloaded again, the one imported byte for byte but for its `Subject:` field
//! ([`mime::is_copy_of`]). Not found, not the same, the check refused, or the server answering
//! with the message itself: the copy imported is destroyed again, the message stays, and the
//! change is refused. A copy that may stay (not destroyed, or imported by a try before) is said
//! ([`COPY_STAYS`]), and the try noted kept, so none is imported twice.
//! The message not destroyed after its copy was checked: both stay (one too many, never none),
//! and that's said ([`Replacement::kept`]).
//!
//! A copy put by a try whose answer never came is found again only when that try noted it
//! ([`SubjectTry`]): not one of the messages alike there before (two copies of one message, one
//! changed after the other, are never taken for each other). The message gone and its source not
//! kept here, its copy is found by what the try noted, to follow it (nothing is destroyed then).

use super::*;
use quatrelle_model::job::COPY_STAYS;

mod tries;
pub use tries::{NOT_NOTED, SUBJECT_TRIES, SubjectTry, forget_subject_try, note_subject_try, subject_try};

/// The most messages looked at for a copy put before.
const COPIES_MAX: usize = 50;

/// The most of those, with the subject given, whose whole source is read to tell the copy.
const SOURCES_MAX: usize = 8;

/// What a message is as [`set_subject`] reads it from the server.
const PROPERTIES: &[&str] = &["id", "blobId", "mailboxIds", "keywords", "receivedAt", "size"];

/// The biggest copy imported: it's downloaded again whole to be checked, which a source past
/// [`MAX_BLOB`] can't be (room left for the server counting it otherwise).
const SOURCE_MAX: usize = MAX_BLOB - (1 << 20);

/// Why a message bigger than that keeps its subject.
const TOO_BIG: &str = "this message is too big for a copy of it to be read back and checked, so its subject wasn't changed";

/// A message replaced on its server by a copy with its new subject (issue #392).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// The copy's key.
    pub to: MessageKey,
    /// Why the message stayed beside its copy, checked: it couldn't be deleted after it.
    pub kept: Option<String>,
}

/// Why a change is refused when the copy put isn't the one checked: the message stays.
const NOT_CHECKED: &str = "the copy with the new subject couldn't be checked on the server, so the message was kept as it was";

/// Give message `key` the subject `subject`: its copy with it imported and checked, then the
/// message destroyed. `None`: it's gone from the server, nothing done. The copy is made from the
/// message's source as the server has it, the one destroyed, never from the one kept here (a
/// damaged file still read, an old write): that one only finds the copy of a message a try
/// before destroyed.
/// The try noted is let go once the change is made or refused; kept for one after when the
/// answer didn't come, or the copy may stay ([`COPY_STAYS`]).
/// What it writes here (the try, the copy's source) is written only while the account is kept
/// since [`Store::removals`] said `seen` ([`Store::while_kept`]): removed meanwhile, its files
/// don't come back.
pub async fn set_subject<H: Http>(
    c: &Client<H>,
    st: &mut State,
    store: &Store,
    key: &MessageKey,
    subject: &str,
    seen: u64,
) -> Result<Option<Replacement>> {
    let done = replaced_by_copy(c, st, store, key, subject, seen).await;
    if matches!(done, Ok(_) | Err(Error::No(_) | Error::Bad(_))) {
        store.while_kept(&key.account, seen, || forget_subject_try(store, key, subject));
    }
    done
}

/// [`set_subject`], the try noted kept as it is.
async fn replaced_by_copy<H: Http>(
    c: &Client<H>,
    st: &mut State,
    store: &Store,
    key: &MessageKey,
    subject: &str,
    seen: u64,
) -> Result<Option<Replacement>> {
    let tried = subject_try(store, key, subject);
    let Some(id) = st.id(key.uid).filter(|_| key.validity == VALIDITY) else { return Ok(None) };
    let mailbox = st.mailbox(&key.folder)?.to_string();
    let was = c.emails(std::slice::from_ref(&id), PROPERTIES).await?.into_iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()));
    // Too big to be downloaded, or its copy downloaded again: refused before anything is read.
    if was.as_ref().and_then(|e| e.get("size")).and_then(Value::as_u64).is_some_and(|n| usize::try_from(n).unwrap_or(usize::MAX) > SOURCE_MAX) {
        return Err(Error::No(TOO_BIG.into()));
    }
    let raw = match &was {
        Some(e) => match e.get("blobId").and_then(Value::as_str) {
            Some(blob) => c.download(blob).await?,
            None => return Err(Error::No("the server didn't say where the message's source is, so its subject wasn't changed".into())),
        },
        None => match store.read_body(key) {
            Some(raw) => raw,
            // Its source gone from here too: its copy, if a try put one, found by what it noted.
            None => {
                let Some(copy) = noted_copy(c, &mailbox, &id, subject, tried.as_ref()).await? else { return Ok(None) };
                let to = MessageKey { account: key.account.clone(), folder: key.folder.clone(), validity: VALIDITY, uid: st.number(&copy)? };
                return Ok(Some(Replacement { to, kept: None }));
            }
        },
    };
    let new = mime::with_subject(&raw, subject);
    if new.len() > SOURCE_MAX {
        return Err(Error::No(TOO_BIG.into()));
    }
    // Without a Message-ID the copy can't be found again and told from another message alike.
    if mime::written_message_id(&new).is_empty() || !mime::same_but_subject(&raw, &new) {
        return Err(Error::No("this message has no Message-ID, so a copy of it couldn't be checked: its subject wasn't changed".into()));
    }
    // The subject it has already: a copy would only be one more.
    if mime::same_source(&raw, &new) {
        return Ok(None);
    }
    // A copy put by a try whose answer never came: the same message with the new subject, not one
    // of those there before the try noted it. None noted and the message there: none was put.
    let message_id = mime::written_message_id(&new);
    let found: Vec<String> =
        c.search(&mailbox, &json!({"header": ["Message-ID", message_id]}), COPIES_MAX).await?.into_iter().filter(|f| *f != id).collect();
    let alike: Vec<String> = match (&tried, &was) {
        (None, Some(_)) => Vec::new(),
        (tried, _) => found.iter().filter(|f| tried.as_ref().is_none_or(|t| !t.before.contains(f))).cloned().collect(),
    };
    let (made, fresh) = match (copy_put(c, &alike, &new, subject).await?, &was) {
        (Some(copy), _) => (copy, false),
        (None, Some(was)) => {
            if tried.is_none() {
                let noted = SubjectTry { key: key.clone(), subject: subject.to_string(), message_id, since: 0, before: found };
                // Not to be read back: a try after wouldn't find this copy, and would put another.
                if !noted.sound() {
                    return Err(Error::No(NOT_NOTED.into()));
                }
                store.while_kept(&key.account, seen, || note_subject_try(store, noted));
            }
            c.import_as(&new, was).await?
        }
        // Gone from the server, by another program: nothing to change.
        (None, None) => return Ok(None),
    };
    // A server that keeps one message of a Message-ID may answer with the message itself:
    // destroying it would destroy the only one.
    if made == id {
        return Err(Error::No("this server keeps one copy of a message, so its subject can't change".into()));
    }
    // Refused before the message is destroyed, it as it was: the copy goes again, or is said to
    // stay.
    let refused = match checked(c, &mailbox, &made, &new, subject).await {
        Ok(true) => None,
        Ok(false) => Some(Error::No(NOT_CHECKED.into())),
        Err(e @ (Error::No(_) | Error::Bad(_))) => Some(e),
        Err(e) => return Err(e),
    };
    if let Some(e) = refused {
        return Err(taken_back(c, key, &made, fresh, e).await);
    }
    let to = MessageKey { account: key.account.clone(), folder: key.folder.clone(), validity: VALIDITY, uid: st.number(&made)? };
    let mut kept = None;
    if was.is_some() {
        match c.set_emails(Map::new(), vec![id]).await {
            // Gone already (another program took it away): the copy is the one left.
            Ok(()) => {}
            Err(Error::No(e)) if e.starts_with("notFound") => {}
            // Refused: the message stays beside its copy, checked; both are there.
            Err(e @ (Error::No(_) | Error::Bad(_))) => kept = Some(e.to_string()),
            // No answer: asked again, the copy is found and the message destroyed then.
            Err(e) => return Err(e),
        }
    }
    if let Some(Err(e)) = store.while_kept(&key.account, seen, || store.write_body(&to, &new)) {
        log::warn!("{}: the message's new source isn't kept here: {e}", key.account);
    }
    Ok(Some(Replacement { to, kept }))
}

/// A change refused (`e`) once copy `made` is on the server, the message as it was: the copy
/// destroyed again when this try imported it (one found was there before), and `e` said. One that
/// may stay (found, or not destroyed) is said ([`COPY_STAYS`]): the try noted is kept then, so
/// the next finds it rather than importing another, and the window never takes it for mail
/// arriving.
async fn taken_back<H: Http>(c: &Client<H>, key: &MessageKey, made: &str, fresh: bool, e: Error) -> Error {
    if fresh {
        match c.set_emails(Map::new(), vec![made.to_string()]).await {
            Ok(()) => return e,
            Err(Error::No(gone)) if gone.starts_with("notFound") => return e,
            Err(again) => log::warn!("{}: the copy with the new subject couldn't be taken away: {again}", key.account),
        }
    }
    log::warn!("{}: the copy with the new subject stays beside the message: {e}", key.account);
    Error::Refused(COPY_STAYS.into())
}

/// Whether `made` is the copy put, read back from the server: in `mailbox`, found there by its
/// Message-ID, its source downloaded `new` byte for byte but for its subject, which reads as
/// `subject`.
async fn checked<H: Http>(c: &Client<H>, mailbox: &str, made: &str, new: &[u8], subject: &str) -> Result<bool> {
    let message_id = mime::written_message_id(new);
    let found = c.search(mailbox, &json!({"header": ["Message-ID", message_id]}), COPIES_MAX).await?;
    if !found.iter().any(|f| f == made) {
        return Ok(false);
    }
    let read = c.emails(&[made.to_string()], &["id", "blobId", "mailboxIds"]).await?;
    let Some(e) = read.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(made)) else { return Ok(false) };
    if e.get("mailboxIds").and_then(|m| m.get(mailbox)).and_then(Value::as_bool) != Some(true) {
        return Ok(false);
    }
    let Some(blob) = e.get("blobId").and_then(Value::as_str) else { return Ok(false) };
    Ok(mime::is_copy_of(new, &c.download(blob).await?, subject))
}

/// The copy with source `new` and subject `subject` among `alike` (messages with its Message-ID):
/// one with the subject given whose source is `new` byte for byte (line ends aside).
async fn copy_put<H: Http>(c: &Client<H>, alike: &[String], new: &[u8], subject: &str) -> Result<Option<String>> {
    for (copy, blob) in named_alike(c, alike, subject).await?.into_iter().take(SOURCES_MAX) {
        if mime::same_source(&c.download(&blob).await?, new) {
            return Ok(Some(copy));
        }
    }
    Ok(None)
}

/// Which of `ids` have the subject `subject`: each with its source's blob.
async fn named_alike<H: Http>(c: &Client<H>, ids: &[String], subject: &str) -> Result<Vec<(String, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let want = mime::clean_subject(subject);
    Ok(c.emails(ids, &["id", "subject", "blobId"])
        .await?
        .into_iter()
        .filter(|e| e.get("subject").and_then(Value::as_str).unwrap_or_default().trim() == want)
        .filter_map(|e| Some((e.get("id")?.as_str()?.to_string(), e.get("blobId")?.as_str()?.to_string())))
        .collect())
}

/// The copy a try noted (`tried`) imported of message `id` into `mailbox`, the message gone from
/// the server and its source from here: one with the Message-ID noted and the subject asked, not
/// among those there before. Only to follow it: nothing is destroyed, so its source isn't read.
async fn noted_copy<H: Http>(c: &Client<H>, mailbox: &str, id: &str, subject: &str, tried: Option<&SubjectTry>) -> Result<Option<String>> {
    let Some(t) = tried else { return Ok(None) };
    let found: Vec<String> = c
        .search(mailbox, &json!({"header": ["Message-ID", t.message_id]}), COPIES_MAX)
        .await?
        .into_iter()
        .filter(|f| f != id && !t.before.contains(f))
        .collect();
    Ok(named_alike(c, &found, subject).await?.into_iter().next().map(|(copy, _)| copy))
}

impl<H: Http> Client<H> {
    /// Add a message from its source as another one is (issue #392): in its mailboxes, with its
    /// keywords and when it came (`receivedAt`, RFC 8621 §4.8). Its id, and whether this import
    /// made it (a server that keeps one message of each answers `alreadyExists` with the one it
    /// has, which isn't this try's to take away).
    async fn import_as(&self, raw: &[u8], like: &Value) -> Result<(String, bool)> {
        let blob = self.upload(raw).await?;
        let mut email = Map::new();
        email.insert("blobId".into(), Value::String(blob));
        for k in ["mailboxIds", "keywords", "receivedAt"] {
            if let Some(v) = like.get(k).filter(|v| !v.is_null()) {
                email.insert(k.into(), v.clone());
            }
        }
        let r = self.mail(vec![("Email/import", json!({"accountId": self.account, "emails": {"m": email}}))]).await?;
        let first = r.first();
        if let Some(id) = first.and_then(|v| v.get("notCreated")).and_then(|n| n.get("m")).and_then(|e| e.get("existingId")).and_then(Value::as_str) {
            return Ok((id.to_string(), false));
        }
        set_error(first, "notCreated")?;
        first
            .and_then(|v| v.get("created"))
            .and_then(|c| c.get("m"))
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
            .map(|id| (id.to_string(), true))
            .ok_or_else(|| Error::Protocol("JMAP: the import made no message".into()))
    }

    /// These messages' `properties` (`Email/get`); those the server hasn't left out.
    pub(crate) async fn emails(&self, ids: &[String], properties: &[&str]) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(self.max_get.clamp(1, 200)) {
            let r = self.mail(vec![("Email/get", json!({"accountId": self.account, "ids": chunk, "properties": properties}))]).await?;
            out.extend(list(r.first(), "list").iter().cloned());
        }
        Ok(out)
    }
}
