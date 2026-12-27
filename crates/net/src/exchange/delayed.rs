// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delay Delivery left to the server, as Outlook leaves it to Exchange: a message sent with a
//! time before which it mustn't go is handed to Exchange (EWS) or Microsoft 365 (Graph) at once,
//! carrying that time as `PidTagDeferredSendTime` ([MS-OXOMSG], [MS-OXPROPS]: `PtypTime`, tag
//! `0x3FEF`). The server keeps it in the account's Outbox until then and sends it itself,
//! Quatrelle open or not; deleted from that Outbox before its time, it never goes. Through EWS
//! alone a server may keep the time and still send the message at once: there EWS makes it, and
//! MAPI over HTTP submits it ([`mapi`](super::mapi)).
//!
//! What can go wrong is told apart as the worker needs it to keep the rules: a message never goes
//! before its time, nor twice, nor is lost. An answer that never came, or one that can't be read,
//! after the message went out whole is [`NetError::Unconfirmed`]: the server may hold it, so it is
//! never handed over again by itself, only looked for ([`Found`]). What the server refused said
//! so; what couldn't go (offline, busy, the sign-in) went nowhere.
//!
//! Hostile: everything the server answers. The time it says it keeps is read back on Graph (where
//! it is set apart from the message, [`graph::send_at`](super::graph::send_at)) and a mismatch
//! stops the message before it is asked to go; a message said found is one whose Message-ID the
//! answer gives, the one looked for.

use crate::NetError;

/// `PidTagDeferredSendTime`'s tag: when the server is to send the message ([MS-OXOMSG]).
pub(crate) const DEFERRED_SEND_TIME: &str = "0x3FEF";

/// Said when the server didn't keep the time a message was given (read back, it said another, or
/// none): the message isn't asked to go, and it waits for its time in Quatrelle's Outbox.
pub(crate) const TIME_NOT_KEPT: &str = "the server didn't keep the time the message is to be sent at, so it wasn't asked to send it";

/// Said when a recipient's address can't be written for the server (a line break, a comma).
pub(crate) const UNREADABLE_RECIPIENT: &str = "a recipient's address can't be given to the server as it is written";

/// Whether `e` says the server didn't keep the time a message was given ([`TIME_NOT_KEPT`]).
pub(crate) fn time_not_kept(e: &NetError) -> bool {
    matches!(e, NetError::No(m) if m == TIME_NOT_KEPT)
}

/// Where a message handed to the server was found by its Message-ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// In the account's Outbox, submitted: the server holds it until its time.
    Waiting,
    /// In Sent Items: its time came, and the server sent it.
    Sent,
    /// In the account's Outbox, but never submitted (EWS): these copies, by their ids, which
    /// nothing sends (Quatrelle stopped before it submitted them, or the answer that says so was
    /// lost). Not the server's: they're taken back out.
    Unsent(Vec<String>),
}

/// The user's word on a message while it's being handed over, which may change until the server
/// has it (deleted, taken back to be changed, asked for now).
pub(crate) trait Word {
    /// Whether it's still to be handed over, as it was.
    fn still(&self) -> bool;
    /// It's about to be the server's: whether it's still to be, written down first when it is.
    fn going(&mut self) -> bool;
}

/// Said when the user had another word on a message being handed over: it wasn't submitted.
pub(crate) const NOT_ANY_MORE: &str = "the message isn't to be handed over any more";

/// Whether `e` says the message wasn't to be handed over any more ([`NOT_ANY_MORE`]).
pub(crate) fn not_any_more(e: &NetError) -> bool {
    matches!(e, NetError::No(m) if m == NOT_ANY_MORE)
}

/// What came of a message handed to the server, asked back from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Recalled {
    /// It was in the server's Outbox, and isn't any more: it never goes.
    Back,
    /// The server sent it already.
    Sent,
    /// It's in neither its Outbox nor Sent Items.
    Nowhere,
    /// It's in its Outbox still, taking it out refused: why.
    Still(String),
    /// It's in its Outbox still, taking it out refused, but the server said it won't send it.
    Left(String),
    /// It's out of there, but the server didn't say it won't send it.
    Unsure,
}

/// Take a message back from the server's Outbox. `waiting`: its copies there, by their ids;
/// `sent`: whether it's in Sent Items; `call_off`: ask the server not to send those copies, whether
/// it said it won't (`None`: there's no asking it, one out of its Outbox isn't sent; an error: it
/// can't be asked for now, and they're left there); `take_out`: take one out, whether it was there,
/// called off or not. The server is asked again once they're out: only what it says then tells.
pub(crate) fn recall(
    waiting: impl Fn() -> Result<Vec<String>, NetError>,
    sent: impl Fn() -> Result<bool, NetError>,
    call_off: impl FnOnce(&[String]) -> Result<Option<bool>, NetError>,
    take_out: impl Fn(&str) -> Result<bool, NetError>,
) -> Result<Recalled, NetError> {
    let copies = waiting()?;
    let mut all = !copies.is_empty();
    let mut refused = None;
    let off = if copies.is_empty() { None } else { call_off(&copies)? };
    for id in &copies {
        match take_out(id) {
            Ok(there) => all &= there,
            // The server can't be asked now, or the sign-in: nothing more is.
            Err(e) if e.is_retryable() => return Err(e),
            Err(e) => refused = Some(e.to_string()),
        }
    }
    if !copies.is_empty() && !waiting()?.is_empty() {
        let why = refused.unwrap_or_else(|| "it's still in the server's Outbox".into());
        return Ok(if off == Some(true) { Recalled::Left(why) } else { Recalled::Still(why) });
    }
    // One that left as it was taken out went.
    if sent()? {
        return Ok(Recalled::Sent);
    }
    Ok(match (all, off) {
        (true, Some(false)) => Recalled::Unsure,
        (true, _) => Recalled::Back,
        (false, _) => Recalled::Nowhere,
    })
}

/// The time as the servers take a `SystemTime` property: `2026-12-18T09:00:00Z`.
pub(crate) fn utc(at: i64) -> String {
    quatrelle_jmap::utc_date_string(at)
}

/// A message's source with anyone only on its envelope (Bcc) named in a `Bcc:` header, which
/// Exchange reads for the recipients and takes out before delivery. An envelope address that
/// would end the header line or name two (the Outbox's files are read as hostile) refuses the
/// message: left out, that recipient would silently not get it.
pub(crate) fn with_bcc(raw: &[u8], recipients: &[String]) -> Result<Vec<u8>, NetError> {
    let shown: Vec<String> =
        quatrelle_mime::parse(raw).map(|p| p.to.iter().chain(&p.cc).map(|a| a.email.to_ascii_lowercase()).collect()).unwrap_or_default();
    let mut bcc: Vec<&str> = Vec::new();
    for r in recipients.iter().map(String::as_str).filter(|r| !r.trim().is_empty()) {
        if r.chars().any(|c| c.is_control() || c == ',') {
            return Err(NetError::No(UNREADABLE_RECIPIENT.into()));
        }
        if !shown.contains(&r.to_ascii_lowercase()) {
            bcc.push(r);
        }
    }
    if bcc.is_empty() {
        return Ok(raw.to_vec());
    }
    // An address a line: many on one would make it longer than a server takes.
    let mut with = format!("Bcc: {}\r\n", bcc.join(",\r\n ")).into_bytes();
    with.extend_from_slice(raw);
    Ok(with)
}

/// A message's Message-ID, without its angle brackets (`None`: it has none to be found by).
pub(crate) fn message_id(raw: &[u8]) -> Option<String> {
    let id = quatrelle_mime::parse(raw)?.message_id;
    let id = id.trim().trim_start_matches('<').trim_end_matches('>').trim();
    (!id.is_empty() && id.len() <= 998).then(|| id.to_string())
}

/// Whether a Message-ID the server gave is `wanted` (without angle brackets), brackets or not.
pub(crate) fn same_id(given: &str, wanted: &str) -> bool {
    let given = given.trim();
    let given = given.strip_prefix('<').and_then(|g| g.strip_suffix('>')).unwrap_or(given).trim();
    !wanted.is_empty() && given == wanted
}

/// An error after the message went out whole that doesn't say the server refused it (an answer
/// that couldn't be read, a server error with no refusal in it): the server may hold it.
pub(crate) fn maybe_taken(e: NetError) -> NetError {
    match e {
        NetError::Protocol(why) => NetError::Unconfirmed(why),
        e => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcc_goes_in_a_header_and_others_dont() {
        let raw = b"From: a@x.example\r\nTo: B <b@x.example>\r\nSubject: s\r\n\r\nhi\r\n";
        assert_eq!(with_bcc(raw, &["B@x.example".into()]).ok(), Some(raw.to_vec()));
        let with = with_bcc(raw, &["b@x.example".into(), "c@x.example".into()]).unwrap_or_default();
        assert!(with.starts_with(b"Bcc: c@x.example\r\nFrom:"), "{}", String::from_utf8_lossy(&with));
        // An Outbox file's recipient that would end the header, or name two (hostile): the
        // message refused, never sent without them.
        for hostile in ["c@x.example\r\nX-Injected: yes", "c@x.example, e@x.example"] {
            let e = with_bcc(raw, &[hostile.into(), "d@x.example".into()]);
            assert!(matches!(&e, Err(NetError::No(m)) if m == UNREADABLE_RECIPIENT), "{hostile:?}: {e:?}");
        }
    }

    /// Many of them: no line past what a server takes (RFC 5322 2.1.1), and each read back.
    #[test]
    fn a_long_bcc_is_folded() {
        let raw = b"From: a@x.example\r\nTo: B <b@x.example>\r\nSubject: s\r\n\r\nhi\r\n";
        let many: Vec<String> = (0..100).map(|n| format!("person.number.{n}@department.x.example")).collect();
        let with = with_bcc(raw, &many).unwrap_or_default();
        assert!(with.split(|b| *b == b'\n').all(|l| l.len() < 998), "{}", String::from_utf8_lossy(&with));
        let back = quatrelle_mime::parse(&with).unwrap_or_default();
        assert_eq!(back.bcc.iter().map(|a| a.email.clone()).collect::<Vec<_>>(), many);
        assert_eq!((back.to.len(), back.subject.as_str()), (1, "s"));
    }

    #[test]
    fn message_ids_are_compared_without_brackets() {
        let raw = b"From: a@x.example\r\nMessage-ID: <m1@x.example>\r\n\r\nhi\r\n";
        let id = message_id(raw).unwrap_or_default();
        assert_eq!(id, "m1@x.example");
        assert!(same_id("<m1@x.example>", &id) && same_id(" m1@x.example ", &id));
        assert!(!same_id("<m2@x.example>", &id) && !same_id("", ""));
        assert_eq!(message_id(b"From: a@x.example\r\n\r\nno id\r\n"), None);
        assert_eq!(utc(1_797_584_400), "2026-12-18T09:00:00Z");
    }
}
