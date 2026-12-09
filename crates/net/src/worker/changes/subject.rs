// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on its server (issue #392). An IMAP server keeps a message as it
//! came (RFC 3501 §2.3.1.1: a UID names one that never changes), so a copy with the new subject
//! is appended to its folder, marked and dated as it is (§6.3.11), its UID learnt from APPENDUID
//! (RFC 4315) or found among those numbered since; it's read back and checked; and only then is
//! the message deleted. There's at least one copy on the server at every step:
//!
//! - the copy is made from the message's source as the server has it, the one the delete takes,
//!   never from the one kept here (a damaged file still read, an old write): that one only finds
//!   the copy of a message a try before deleted;
//! - the copy is checked before anything is deleted: found by its Message-ID, and its whole
//!   source, read back, the one appended byte for byte but for its `Subject:` field
//!   ([`quatrelle_mime::is_copy_of`]); and its marks: one marked `\Deleted` (another program, a
//!   try cut while taking a copy away) would go with the next expunge, so the mark is taken off
//!   and seen off first, or the message stays;
//! - without UIDPLUS an EXPUNGE takes every message marked `\Deleted` in the folder: it's sent
//!   only when the one to delete is the only one marked ([`expunge_alone`]);
//! - not found, not the same, or the server answering with the message's own number, or any
//!   step refused before the delete: the copy appended goes again (only one this try numbered,
//!   never a message that was there before), the message stays, the change is refused; a copy
//!   that may stay (not taken away, not seen where it went, or put by a try before) is said
//!   ([`COPY_STAYS`]), the try noted kept so none is put twice, and the window doesn't take it
//!   for mail arriving;
//! - on Gmail (`X-GM-EXT-1`) the message is under labels its move to Trash takes it off: they're
//!   read first (none read, or one that can't be sent back as read: refused, nothing done), and
//!   the copy is given them, and read again under them, before the message goes; no folder seen
//!   as Trash (hidden from IMAP in Gmail's settings), refused before anything is put: an expunge
//!   in a label's folder only takes that label off, and the message would stay under the others
//!   beside its copy ([`GMAIL_NO_TRASH`]);
//! - the message not deleted after its copy was checked (or not given its labels, or not seen
//!   to be gone): both stay (one too many, never none), and that's said ([`Replacement::kept`]);
//! - an answer that never came: tried again from the start, the copy put before is found by its
//!   Message-ID and its source, and none is put twice; only one numbered since that try noted it
//!   ([`SubjectTry`]), never a message alike there before (two copies of one message, one
//!   changed after the other). The message gone and its source not kept here, its copy is found
//!   by what the try noted, to follow it (nothing is deleted then).
//!
//! Exchange and Microsoft 365 change it in place; a POP account's message and a data file's are
//! rewritten here ([`subject_locally`]).

use super::*;
use crate::sync::SearchArg;
pub(crate) use quatrelle_jmap::Replacement;
use quatrelle_jmap::{NOT_NOTED, SubjectTry, forget_subject_try, note_subject_try, subject_try};
use quatrelle_model::job::COPY_STAYS;
use std::io::{Read, Write};

/// The most messages looked at for a copy put before.
const COPIES_MAX: usize = 50;

/// The most of those, with the subject given, whose whole source is read to tell the copy.
const SOURCES_MAX: usize = 8;

/// The biggest copy put: it's read back whole to be checked, which a source past
/// [`crate::imap::MAX_LITERAL`] can't be (room left for the server counting it otherwise).
const SOURCE_MAX: usize = crate::imap::MAX_LITERAL - (1 << 20);

/// Why a message bigger than that keeps its subject.
pub(crate) const TOO_BIG: &str = "this message is too big for a copy of it to be read back and checked, so its subject wasn't changed";

/// Why a Gmail message keeps its subject when no folder is seen as Trash.
pub(crate) const GMAIL_NO_TRASH: &str =
    "Gmail's Trash isn't shown in IMAP, so the message couldn't be deleted after its copy: its subject wasn't changed";

/// Why a change is refused when the copy put isn't the one checked: the message stays.
const NOT_CHECKED: &str = "the copy with the new subject couldn't be checked on the server, so the message was kept as it was";

/// `raw` with each bare line feed given its carriage return: what IMAP sends (RFC 3501 §6.3.11),
/// so what's read back is what was sent.
fn crlf(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len().saturating_add(raw.len() / 32));
    for (i, b) in raw.iter().enumerate() {
        if *b == b'\n' && (i == 0 || raw.get(i - 1) != Some(&b'\r')) {
            out.push(b'\r');
        }
        out.push(*b);
    }
    out
}

/// The flags a copy is appended with: the message's own, but `\Recent`, which only a server sets,
/// and `\Deleted` (one marked deleted by another program meanwhile): the copy would go with the
/// next expunge.
fn append_flags(flags: &[String]) -> String {
    let own = |f: &&String| !f.eq_ignore_ascii_case("\\Recent") && !f.eq_ignore_ascii_case("\\Deleted") && !f.starts_with("\\*");
    flags.iter().filter(own).take(64).cloned().collect::<Vec<_>>().join(" ")
}

/// Give message `key` the subject `subject` on an IMAP server: its copy now, `None` when it's gone
/// from the server (nothing done then). Deleted with the account's `trash`, as any message is
/// (Gmail's). The try noted is let go once the change is made or refused; kept for one after
/// when the answer didn't come, or the copy may stay ([`COPY_STAYS`]). What it writes here (the
/// try, the copy's source) is written only while the account is kept since [`Store::removals`]
/// said `seen` ([`Store::while_kept`]): removed meanwhile, its files don't come back.
pub(crate) fn imap_set_subject<S: Read + Write>(
    c: &mut Client<S>,
    store: &Store,
    key: &MessageKey,
    subject: &str,
    trash: Option<&str>,
    seen: u64,
) -> Result<Option<Replacement>> {
    let done = replaced_by_copy(c, store, key, subject, trash, seen);
    if matches!(done, Ok(_) | Err(NetError::No(_) | NetError::Bad(_))) {
        store.while_kept(&key.account, seen, || forget_subject_try(store, key, subject));
    }
    done
}

/// [`imap_set_subject`], the try noted kept as it is.
fn replaced_by_copy<S: Read + Write>(
    c: &mut Client<S>,
    store: &Store,
    key: &MessageKey,
    subject: &str,
    trash: Option<&str>,
    seen: u64,
) -> Result<Option<Replacement>> {
    let tried = subject_try(store, key, subject);
    let info = c.select(&key.folder, false)?;
    // Numbered anew: the message as it was known is gone.
    if info.validity != key.validity {
        return Ok(None);
    }
    // A folder the user may read but not change (a shared one): its copy could be put, and
    // stay beside it.
    if info.read_only {
        return Err(NetError::No("this folder can only be read".into()));
    }
    let uid = key.uid.to_string();
    let was = c.uid_fetch(&uid, "UID FLAGS INTERNALDATE RFC822.SIZE", "")?.into_iter().find(|f| f.uid == key.uid);
    // Too big to be read, or its copy read back: refused before anything is read or put, rather
    // than cutting the connection each time it's tried.
    if was.as_ref().is_some_and(|w| usize::try_from(w.size).unwrap_or(usize::MAX) > SOURCE_MAX) {
        return Err(NetError::No(TOO_BIG.into()));
    }
    // The source the copy is made from and checked against: the server's, the message the delete
    // takes. The one kept here only when it's gone, to find its copy.
    let raw = match &was {
        Some(_) => c
            .uid_fetch(&uid, "UID BODY.PEEK[]", "")?
            .into_iter()
            .find(|f| f.uid == key.uid)
            .and_then(|f| f.body)
            .ok_or_else(|| NetError::No("the message is no longer on the server".into()))?,
        None => match store.read_body(key) {
            Some(raw) => raw,
            // Its source gone from here too (a sync took it away with the message): its copy,
            // if a try put one, found by what the try noted.
            None => return Ok(noted_copy(c, key, subject, tried.as_ref())?.map(|to| Replacement { to, kept: None })),
        },
    };
    let base = crlf(&raw);
    let new = crlf(&quatrelle_mime::with_subject(&base, subject));
    if new.len() > SOURCE_MAX {
        return Err(NetError::No(TOO_BIG.into()));
    }
    let message_id = quatrelle_mime::written_message_id(&new);
    // Without a Message-ID the copy can't be found again and told from another message alike.
    if message_id.is_empty() || !quatrelle_mime::same_but_subject(&base, &new) {
        return Err(NetError::No("this message has no Message-ID, so a copy of it couldn't be checked: its subject wasn't changed".into()));
    }
    // The subject it has already: a copy would only be one more.
    if quatrelle_mime::same_source(&base, &new) {
        return Ok(None);
    }
    // Gmail: the labels the copy is to be given, read before anything is put. No folder seen as
    // Trash, the message couldn't be deleted after its copy, only taken off this folder's label.
    let labels = match &was {
        Some(_) if c.has("X-GM-EXT-1") && trash.is_none() => return Err(NetError::No(GMAIL_NO_TRASH.into())),
        Some(_) if c.has("X-GM-EXT-1") => labels_to_give(c, key)?,
        _ => Vec::new(),
    };
    // A copy put by a try whose answer never came: numbered since the try noted it. None noted
    // and the message there: none was put (a message alike is another copy of it, not this one's).
    let alike = match (&tried, &was) {
        (None, Some(_)) => Vec::new(),
        (tried, _) => {
            let since = tried.as_ref().map_or(1, |t| t.since.max(1));
            let found = c.uid_search_args(&[
                SearchArg::Atom(format!("NOT UID {}", key.uid)),
                SearchArg::Atom(format!("UID {since}:*")),
                SearchArg::Atom("HEADER Message-ID".into()),
                SearchArg::Str(message_id.clone()),
            ])?;
            // `n:*` holds the folder's last message even when it's below n (RFC 3501 §6.4.8).
            found.into_iter().filter(|u| *u >= since).collect()
        }
    };
    let (made, fresh) = match (copy_among(c, key.uid, alike, &new, subject)?, &was) {
        (Some(copy), _) => (copy, false),
        (None, Some(was)) => {
            if tried.is_none() {
                let noted = SubjectTry {
                    key: key.clone(),
                    subject: subject.to_string(),
                    message_id: message_id.clone(),
                    since: info.uid_next,
                    before: Vec::new(),
                };
                // Not to be read back: a try after wouldn't find this copy, and would put another.
                if !noted.sound() {
                    return Err(NetError::No(NOT_NOTED.into()));
                }
                store.while_kept(&key.account, seen, || note_subject_try(store, noted));
            }
            let flags = append_flags(was.flags.as_deref().unwrap_or_default());
            match c.append_dated(&key.folder, &flags, was.internal_date, &new)? {
                Some(u) => (u, true),
                // No UIDPLUS: among those numbered since the folder was opened.
                None => {
                    let since = c.uid_search_args(&[SearchArg::Atom(format!("UID {}:*", info.uid_next.max(1)))])?;
                    match copy_among(c, key.uid, since, &new, subject)? {
                        Some(found) => (found, true),
                        // Put, and not seen (a server that shows it only later): it may be there,
                        // and isn't taken away unseen. The try noted is kept: the next finds it.
                        None => {
                            log::warn!("{}: the server didn't say where the copy with the new subject went", key.account);
                            return Err(NetError::Refused(COPY_STAYS.into()));
                        }
                    }
                }
            }
        }
        (None, None) => return Ok(None),
    };
    // A server that keeps one message of a Message-ID may answer with the message itself:
    // deleting it would delete the only one.
    if made == key.uid {
        return Err(NetError::No("this server keeps one copy of a message, so its subject can't change".into()));
    }
    // Refused from here to the delete, the message as it was: the copy goes again, or is said to
    // stay.
    let labels_kept = match copy_stands(c, &message_id, made, &new, subject, &labels) {
        Ok(said) => said,
        Err(e @ (NetError::No(_) | NetError::Bad(_))) => {
            let put = Put { since: info.uid_next, made, fresh, message_id: &message_id };
            return Err(taken_back(c, key, put, trash, e));
        }
        Err(e) => return Err(e),
    };
    let to = MessageKey { uid: made, ..key.clone() };
    let kept = match (was, labels_kept) {
        (Some(_), None) => delete_after_copy(c, key, trash)?,
        // Its labels not given to its copy: the message stays beside it, under them.
        (Some(_), said) => said,
        // Gone already: deleted by the try whose answer never came.
        (None, _) => None,
    };
    if let Some(Err(e)) = store.while_kept(&key.account, seen, || store.write_body(&to, &new)) {
        log::warn!("{}: the message's new source isn't kept here: {e}", key.account);
    }
    Ok(Some(Replacement { to, kept }))
}

/// The message deleted once its copy is checked: `None` when it's gone from its folder, else why
/// it stays beside its copy (refused, or let go by), its `\Deleted` taken off again so another
/// program's expunge doesn't take it later. No answer is an error: tried again, the copy's found.
fn delete_after_copy<S: Read + Write>(c: &mut Client<S>, key: &MessageKey, trash: Option<&str>) -> Result<Option<String>> {
    let said = match expunge_alone(c, key, trash) {
        Ok(()) => None,
        Err(e @ (NetError::No(_) | NetError::Bad(_))) => Some(e.to_string()),
        Err(e) => return Err(e),
    };
    // Deleted as the server said? One the user may add to but not delete from can let a delete
    // go by. Gmail moves a message to its Trash and expunges it there: with the second refused,
    // it's gone from its folder all the same. Not seen (the folder not opened again, the search
    // refused): taken for there still, beside its copy, one too many, never none. Never refused
    // from here: the copy, checked, stands for it whatever happened.
    let still = match still_in_folder(c, key) {
        Ok(true) => None,
        Ok(false) => {
            if let Some(e) = said {
                log::warn!("{}: the message with the old subject stays in Trash: {e}", key.account);
            }
            return Ok(None);
        }
        Err(e @ (NetError::No(_) | NetError::Bad(_))) => {
            log::warn!("{}: whether the message with the old subject is gone wasn't seen: {e}", key.account);
            Some(NOT_SEEN_GONE)
        }
        Err(e) => return Err(e),
    };
    if let Err(e) = c.uid_store(&key.uid.to_string(), false, "\\Deleted") {
        log::warn!("{}: the message kept beside its copy is still marked deleted: {e}", key.account);
    }
    Ok(Some(said.unwrap_or_else(|| still.unwrap_or("the server didn't delete it").into())))
}

/// Why the message may stay beside its copy when it wasn't seen whether the server deleted it.
const NOT_SEEN_GONE: &str = "the server didn't show whether it was deleted";

/// A copy put on the server for a subject change.
struct Put<'a> {
    /// The folder's next UID when it was opened: a copy this try put is numbered from it.
    since: u32,
    /// The copy's UID.
    made: u32,
    /// Whether this try put it (else it was found, put by a try before).
    fresh: bool,
    /// The message's Message-ID, the copy's.
    message_id: &'a str,
}

/// A change refused (`e`) once its copy is on the server, the message as it was: the copy taken
/// away again when this try put it, as a copy of this message (numbered since the folder was
/// opened, with its Message-ID), and `e` said. Never with another message marked deleted
/// (without UIDPLUS: the message itself, marked by another program), so the copy may be left
/// marked, to go with the next expunge. One that may stay (put by a try before, not taken away,
/// or not seen to be this message's) is said ([`COPY_STAYS`]): the try noted is kept then, so the
/// next finds it rather than putting another, and the window never takes it for mail arriving.
fn taken_back<S: Read + Write>(c: &mut Client<S>, key: &MessageKey, put: Put<'_>, trash: Option<&str>, e: NetError) -> NetError {
    if put.fresh && put.made >= put.since {
        match written_id(c, put.made) {
            // Nothing with this message's Message-ID there (not kept): nothing to take away.
            Ok(id) if id != put.message_id => return e,
            Ok(_) => match expunge_alone(c, &MessageKey { uid: put.made, ..key.clone() }, trash) {
                Ok(()) => return e,
                Err(again) => log::warn!("{}: the copy with the new subject couldn't be taken away: {again}", key.account),
            },
            Err(again) => log::warn!("{}: the copy with the new subject couldn't be read again: {again}", key.account),
        }
    }
    log::warn!("{}: the copy with the new subject stays beside the message: {e}", key.account);
    NetError::Refused(COPY_STAYS.into())
}

/// Message `key` deleted, and nothing else. With UIDPLUS (or on Gmail, through its Trash) as any
/// message is; without it an EXPUNGE takes every message marked `\Deleted` in the folder (RFC
/// 3501 §6.4.3), so it's marked, and the EXPUNGE sent only when it's the only one marked: one
/// another program marked (and may yet unmark), or a copy, is never taken with it. Else refused,
/// the mark left for the caller to take off.
fn expunge_alone<S: Read + Write>(c: &mut Client<S>, key: &MessageKey, trash: Option<&str>) -> Result<()> {
    if c.has("UIDPLUS") || (trash.is_some() && c.has("X-GM-EXT-1")) {
        return expunge_keys(c, std::slice::from_ref(key), trash);
    }
    let info = c.select(&key.folder, false)?;
    if info.validity != key.validity {
        return Ok(());
    }
    let uid = key.uid.to_string();
    c.uid_store(&uid, true, Flag::Deleted.imap())?;
    let marked = c.uid_search("DELETED")?;
    if marked.iter().any(|u| *u != key.uid) {
        return Err(NetError::No(OTHERS_MARKED.into()));
    }
    c.expunge(&uid)
}

/// Why a message stays when, without UIDPLUS, others in its folder are marked deleted.
const OTHERS_MARKED: &str = "other messages in its folder are marked deleted, and this server can only delete them all at once";

/// Why a change is refused when the copy found stays marked deleted: the message stays.
const STAYS_MARKED: &str =
    "the copy with the new subject is marked deleted and the server didn't take the mark off, so the message was kept as it was";

/// Gmail labels a copy isn't given: those its marks carry (`\Draft`, `\Starred`), and those a
/// folder decides (Trash, Spam), where it's put as the message is.
const LABELS_NOT_GIVEN: [&str; 4] = ["\\Draft", "\\Starred", "\\Trash", "\\Spam"];

/// Why a change is refused when the message's labels can't be read, or given back as read.
const LABELS_UNREAD: &str = "this message's labels couldn't all be read from the server, so its subject wasn't changed";

/// Why the message stays beside its copy when the copy isn't given its labels.
const LABELS_KEPT: &str = "the copy with the new subject couldn't be given the message's labels, so the message was kept beside it";

/// Message `key`'s Gmail labels its copy is to be given (`X-GM-LABELS`): all but its folder's
/// own (the copy is put there) and [`LABELS_NOT_GIVEN`]. Refused when the server doesn't say
/// them, says too many, or one can't be sent back as it was read: nothing is put then.
fn labels_to_give<S: Read + Write>(c: &mut Client<S>, key: &MessageKey) -> Result<Vec<String>> {
    let Some(all) = c.uid_labels(key.uid)? else { return Err(NetError::No(LABELS_UNREAD.into())) };
    if all.len() > crate::imap::LABELS_MAX {
        return Err(NetError::No(LABELS_UNREAD.into()));
    }
    let own = |l: &String| *l == key.folder || (key.folder.eq_ignore_ascii_case("INBOX") && l.eq_ignore_ascii_case("\\Inbox"));
    let give: Vec<String> = all.into_iter().filter(|l| !own(l) && !LABELS_NOT_GIVEN.iter().any(|n| l.eq_ignore_ascii_case(n))).collect();
    if give.iter().any(|l| crate::imap::label_arg(l).is_none()) {
        return Err(NetError::No(LABELS_UNREAD.into()));
    }
    Ok(give)
}

/// Copy `made` of the folder selected given `labels`, and read again under them: `None` when it
/// is, else why the message is kept beside it.
fn labels_given<S: Read + Write>(c: &mut Client<S>, made: u32, labels: &[String]) -> Result<Option<String>> {
    if labels.is_empty() {
        return Ok(None);
    }
    match c.uid_add_labels(made, labels) {
        Ok(()) => {}
        Err(NetError::No(e) | NetError::Bad(e)) => return Ok(Some(format!("{LABELS_KEPT}: {e}"))),
        Err(e) => return Err(e),
    }
    let now = c.uid_labels(made)?.unwrap_or_default();
    let given = labels.iter().all(|l| now.iter().any(|n| n.eq_ignore_ascii_case(l)));
    Ok((!given).then(|| LABELS_KEPT.to_string()))
}

/// Message `uid` of the folder selected unmarked `\Deleted`, and seen unmarked: whether it is.
fn unmarked<S: Read + Write>(c: &mut Client<S>, uid: u32) -> Result<bool> {
    match c.uid_store(&uid.to_string(), false, Flag::Deleted.imap()) {
        Ok(()) => {}
        Err(NetError::No(_) | NetError::Bad(_)) => return Ok(false),
        Err(e) => return Err(e),
    }
    let flags = c.uid_fetch(&uid.to_string(), "UID FLAGS", "")?.into_iter().find(|f| f.uid == uid).and_then(|f| f.flags);
    Ok(flags.is_some_and(|f| !marked_deleted(&f)))
}

/// Whether flags read from a server have `\Deleted`.
fn marked_deleted(flags: &[String]) -> bool {
    flags.iter().any(|f| f.eq_ignore_ascii_case("\\Deleted"))
}

/// What a message found in its folder is, read back for its copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    /// The copy put, byte for byte; `deleted`: marked `\Deleted`.
    Copy { deleted: bool },
    /// Not it (or not found).
    Other,
}

/// Whether copy `made`, in the folder selected, can stand for the message: checked
/// ([`checked`]), not marked `\Deleted` (taken off), and given `labels` (Gmail). `None` when it
/// can, else why the message stays beside it (the labels not given); refused when it isn't the
/// copy put, or keeps its mark.
fn copy_stands<S: Read + Write>(
    c: &mut Client<S>,
    message_id: &str,
    made: u32,
    new: &[u8],
    subject: &str,
    labels: &[String],
) -> Result<Option<String>> {
    match checked(c, message_id, made, new, subject)? {
        Check::Other => Err(NetError::No(NOT_CHECKED.into())),
        Check::Copy { deleted: true } if !unmarked(c, made)? => Err(NetError::No(STAYS_MARKED.into())),
        Check::Copy { .. } => labels_given(c, made, labels),
    }
}

/// Whether message `key` is still in its folder (selected again to see).
fn still_in_folder<S: Read + Write>(c: &mut Client<S>, key: &MessageKey) -> Result<bool> {
    c.select(&key.folder, false)?;
    Ok(c.uid_search_args(&[SearchArg::Atom(format!("UID {}", key.uid))])?.contains(&key.uid))
}

/// Whether `made`, in the folder selected, is the copy put: found by its Message-ID, its source
/// read back `new` byte for byte but for its subject, which reads as `subject`; and whether it's
/// marked `\Deleted`.
fn checked<S: Read + Write>(c: &mut Client<S>, message_id: &str, made: u32, new: &[u8], subject: &str) -> Result<Check> {
    let found = c.uid_search_args(&[SearchArg::Atom("HEADER Message-ID".into()), SearchArg::Str(message_id.to_string())])?;
    if !found.contains(&made) {
        return Ok(Check::Other);
    }
    let Some(read) = c.uid_fetch(&made.to_string(), "UID FLAGS BODY.PEEK[]", "")?.into_iter().find(|f| f.uid == made) else {
        return Ok(Check::Other);
    };
    if !read.body.as_deref().is_some_and(|body| quatrelle_mime::is_copy_of(new, body, subject)) {
        return Ok(Check::Other);
    }
    // Marks not said: taken for marked, and so unmarked and read again.
    Ok(Check::Copy { deleted: read.flags.as_deref().is_none_or(marked_deleted) })
}

/// The Message-ID message `uid` of the folder selected was written with (empty: none, or gone).
fn written_id<S: Read + Write>(c: &mut Client<S>, uid: u32) -> Result<String> {
    let head = c.uid_fetch(&uid.to_string(), "UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]", "")?.into_iter().find(|f| f.uid == uid);
    Ok(head.and_then(|f| f.header).map(|h| quatrelle_mime::written_message_id(&h)).unwrap_or_default())
}

/// Which of `uids`, in the folder selected, is the copy with source `new` and subject `subject`
/// (not message `uid` itself): the newest whose subject is that and whose source is `new` byte for
/// byte, line ends aside. Sizes aren't asked: some servers give them roughly.
fn copy_among<S: Read + Write>(c: &mut Client<S>, uid: u32, uids: Vec<u32>, new: &[u8], subject: &str) -> Result<Option<u32>> {
    for u in named_alike(c, uid, uids, subject)?.into_iter().take(SOURCES_MAX) {
        let body = c.uid_fetch(&u.to_string(), "UID BODY.PEEK[]", "")?.into_iter().find(|f| f.uid == u).and_then(|f| f.body);
        if body.is_some_and(|b| quatrelle_mime::same_source(&b, new)) {
            return Ok(Some(u));
        }
    }
    Ok(None)
}

/// Which of `uids`, in the folder selected (not message `uid` itself), have the subject `subject`:
/// the newest first, of the newest [`COPIES_MAX`].
fn named_alike<S: Read + Write>(c: &mut Client<S>, uid: u32, mut uids: Vec<u32>, subject: &str) -> Result<Vec<u32>> {
    uids.retain(|u| *u != uid);
    uids.sort_unstable_by(|a, b| b.cmp(a));
    uids.truncate(COPIES_MAX);
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let want = quatrelle_mime::clean_subject(subject);
    let mut named: Vec<u32> = c
        .uid_fetch(&crate::imap::uid_set(&uids), "UID BODY.PEEK[HEADER.FIELDS (SUBJECT)]", "")?
        .into_iter()
        .filter(|f| {
            let head = f.header.as_deref().unwrap_or_default();
            quatrelle_mime::summary_from_header(head, MessageKey::default(), quatrelle_model::Flags::default(), 0, 0).subject.trim() == want
        })
        .map(|f| f.uid)
        .collect();
    named.sort_unstable_by(|a, b| b.cmp(a));
    Ok(named)
}

/// The copy a try noted (`tried`) put of message `key`, gone from the server and its source from
/// here: the newest numbered since, with the Message-ID noted and the subject asked. Only to
/// follow it: nothing is deleted, so its source needn't be read.
fn noted_copy<S: Read + Write>(c: &mut Client<S>, key: &MessageKey, subject: &str, tried: Option<&SubjectTry>) -> Result<Option<MessageKey>> {
    let Some(t) = tried else { return Ok(None) };
    let since = t.since.max(1);
    let found = c.uid_search_args(&[
        SearchArg::Atom(format!("UID {since}:*")),
        SearchArg::Atom("HEADER Message-ID".into()),
        SearchArg::Str(t.message_id.clone()),
    ])?;
    let found = found.into_iter().filter(|u| *u >= since).collect();
    Ok(named_alike(c, key.uid, found, subject)?.first().map(|u| MessageKey { uid: *u, ..key.clone() }))
}

/// The most messages replaced by a copy an account's worker keeps, to make a change named as one
/// was on its copy.
const REPLACED_KEPT: usize = 256;

impl Worker {
    /// Give message `key` the subject `subject` on the server: IMAP and JMAP replace it by a
    /// checked copy (`Some`, the copy); Exchange and Microsoft 365 change it in place (`None`),
    /// the source kept here then changed the same way. `None` too when it's gone from the server,
    /// or for a POP account, whose message was changed here already.
    pub(super) fn set_subject(&mut self, key: &MessageKey, subject: &str, trash: Option<&str>) -> Result<Option<Replacement>> {
        let op = Op::SetSubject { key: key.clone(), subject: subject.to_string(), was: String::new() };
        let in_place = match self.conn.as_mut() {
            Some(Conn::Imap(c)) => return imap_set_subject(c, &self.store, key, subject, trash, self.removals),
            Some(Conn::Jmap(c)) => return jmap::set_subject(c, &mut self.jstate, &self.store, key, subject, self.removals),
            Some(Conn::Graph(c)) => crate::graph::apply_remote(c, &self.jstate, &op),
            Some(Conn::Ews(c)) => {
                crate::ews::find_lost(c, &mut self.jstate, &self.store, op.keys()).and_then(|()| crate::ews::apply_remote(c, &self.jstate, &op))
            }
            Some(Conn::Pop) => return Ok(None),
            None => return Err(NetError::Closed("not connected".into())),
        };
        in_place?;
        // The source kept here says it too, as the server keeps it: a sync reads again only the
        // sources it hasn't, and one opened, replied to or forwarded is read here.
        let said = crate::ews::exchange_subject(subject);
        let rewritten =
            self.store.while_kept(&self.acc.id, self.removals, || self.store.rewrite_body(key, |raw| quatrelle_mime::with_subject(raw, &said)));
        if let Some(Err(e)) = rewritten {
            log::warn!("{}: the message's source here keeps its old subject: {e}", key.account);
        }
        Ok(None)
    }

    /// The server replaced message `from` by its checked copy: the numbering kept (JMAP), the
    /// copy remembered for a change still to come named as it was, and the window told. Kept
    /// beside its copy, the message stays itself: a change naming it after (deleted, moved) acts
    /// on it, never on its copy.
    pub(super) fn followed(&mut self, from: MessageKey, r: Replacement) {
        if matches!(self.conn, Some(Conn::Jmap(_))) {
            self.save_jstate();
        }
        if r.kept.is_none() {
            if self.replaced.len() >= REPLACED_KEPT {
                self.replaced.remove(0);
            }
            self.replaced.push((from.clone(), r.to.clone()));
        }
        self.sink.emit(Event::Replaced { from, to: r.to, kept: r.kept });
    }

    /// A subject change the server refused: the subject it had back in the list kept here (its
    /// source wasn't changed), unless it's changed again after (that one is shown until made).
    pub(super) fn subject_refused(&mut self, op: &Op) {
        let Op::SetSubject { key, subject, was } = op else { return };
        let again = self.store.load_ops(&self.acc.id).is_ok_and(|ops| ops.iter().any(|o| matches!(o, Op::SetSubject { key: k, .. } if k == key)));
        if again {
            return;
        }
        let back = Op::SetSubject { key: key.clone(), subject: was.clone(), was: subject.clone() };
        if let Some(Err(e)) = self.store.while_kept(&self.acc.id, self.removals, || self.store.apply_op(&self.acc.id, &back)) {
            log::warn!("{}: the subject it had isn't back in the list: {e}", self.acc.id);
        }
    }
}

/// Give a message kept on this computer (a POP account's are only here) a new subject: in its
/// folder's list, and in its source, all or nothing. Returns the folders changed.
pub(crate) fn subject_locally(store: &Store, account: &str, op: &Op) -> Result<Vec<String>> {
    let changed = store.apply_op(account, op)?;
    if let Op::SetSubject { key, subject, was } = op
        && let Err(e) = store.rewrite_body(key, |raw| quatrelle_mime::with_subject(raw, subject))
    {
        // Its source not written: the list as it was too.
        let back = Op::SetSubject { key: key.clone(), subject: was.clone(), was: subject.clone() };
        if let Err(again) = store.apply_op(account, &back) {
            log::warn!("{account}: the list keeps a subject its message's source hasn't: {again}");
        }
        return Err(e.into());
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_and_flags_as_imap_takes_them() {
        assert_eq!(crlf(b"a\nb\r\nc\n"), b"a\r\nb\r\nc\r\n".to_vec());
        assert_eq!(crlf(b"\n"), b"\r\n".to_vec());
        let flags = ["\\Seen".to_string(), "\\Recent".into(), "$label1".into(), "\\Deleted".into(), "\\Flagged".into(), "\\*".into()];
        assert_eq!(append_flags(&flags), "\\Seen $label1 \\Flagged");
    }
}
