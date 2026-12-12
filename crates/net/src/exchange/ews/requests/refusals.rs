// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: what an answer says when it isn't the one asked for — a busy server, a refusal in a
//! response message with the fields it names, a SOAP fault — and the response messages it carries.

use super::*;

/// Why a call didn't answer: the server asked to wait this long, or it failed.
pub(crate) enum Busy {
    Wait(std::time::Duration),
    Failed(NetError),
    /// The server doesn't know the operation asked ([`not_offered`]): failed, and for an
    /// operation Quatrelle can do without, one it doesn't offer.
    Unknown(NetError),
}

/// The codes of a SOAP fault that say the server doesn't know the request (or not under the
/// version asked for), rather than that it won't do it: Exchange 2010 answers an operation of
/// 2013 so.
const UNKNOWN_REQUEST: [&str; 3] = ["ErrorInvalidServerVersion", "ErrorSchemaValidation", "ErrorInvalidRequest"];

/// Whether a SOAP fault says the server doesn't know the operation: its code ([`UNKNOWN_REQUEST`],
/// in its detail or as its own `faultcode`), or no code of Exchange's at all (a server's own words,
/// as grommunio's "Unknown request 'GetReminders'.", with no detail).
pub(crate) fn not_offered(fault: &El, code: &str) -> bool {
    let faultcode = fault.text_of("faultcode").unwrap_or_default().trim();
    let own = faultcode.rsplit(':').next().unwrap_or_default();
    UNKNOWN_REQUEST.contains(&code) || UNKNOWN_REQUEST.contains(&own) || (code.is_empty() && fault.find("detail").is_none())
}

/// Refusals that say the server can't now, not that it won't: tried again later rather than
/// dropped.
pub(crate) const TRANSIENT: [&str; 7] = [
    "ErrorServerBusy",
    "ErrorInternalServerTransientError",
    "ErrorMailboxStoreUnavailable",
    "ErrorMailboxMoveInProgress",
    "ErrorConnectionFailed",
    "ErrorTimeoutExpired",
    "ErrorBatchProcessingStopped",
];

/// Whether Exchange said it's busy (`ErrorServerBusy`, as a fault or in a response message),
/// and for how long it asks to be left alone (its `BackOffMilliseconds`; a few seconds when it
/// doesn't say).
pub(crate) fn busy(doc: &El) -> Option<std::time::Duration> {
    let fault = doc.find("Fault").and_then(|f| f.find("detail")).filter(|d| d.text_of("ResponseCode").is_some_and(|c| c.trim() == "ErrorServerBusy"));
    let message = || messages(doc).into_iter().find(|m| m.text_of("ResponseCode").is_some_and(|c| c.trim() == "ErrorServerBusy"));
    let found = fault.or_else(message)?;
    let mut values = Vec::new();
    found.all("Value", &mut values);
    let ms = values.iter().find(|v| v.attr("Name") == Some("BackOffMilliseconds")).and_then(|v| v.text.trim().parse::<u64>().ok()).unwrap_or(5_000);
    Some(std::time::Duration::from_millis(ms.max(500)))
}

/// The most fields a refusal is said to name, and the longest name said.
const FIELDS_NAMED: usize = 3;
const FIELD_NAME_MAX: usize = 80;

/// The fields a refusal's `MessageXml` names (`FieldURI`, `IndexedFieldURI`, `ExtendedFieldURI`
/// as [`extended_name`] says it), the first few, in its order. The server's words: only what
/// looks like a name ([`plain_name`]).
fn fields_named(m: &El) -> Vec<String> {
    let mut names = Vec::new();
    // Depth first, without recursion (an answer's elements are capped in number and depth
    // already: see `parse`).
    let mut next: Vec<&El> = m.child("MessageXml").map(|x| x.kids.iter().rev().collect()).unwrap_or_default();
    while let Some(el) = next.pop()
        && names.len() < FIELDS_NAMED
    {
        let name = match el.name.as_str() {
            "FieldURI" | "IndexedFieldURI" => el.attr("FieldURI").filter(|n| plain_name(n)).map(str::to_string),
            "ExtendedFieldURI" => extended_name(el),
            _ => None,
        };
        names.extend(name.filter(|n| plain_name(n)));
        next.extend(el.kids.iter().rev());
    }
    names
}

/// An extended field's name: its tag, or its name, or its id — after its property set when one
/// is given (`Appointment:33315`), as calendar properties are named. Its parts are each a
/// [`plain_name`], or it has none.
fn extended_name(el: &El) -> Option<String> {
    if let Some(n) = el.attr("PropertyTag").or_else(|| el.attr("PropertyName")) {
        return plain_name(n).then(|| n.to_string());
    }
    let id = el.attr("PropertyId").filter(|i| plain_name(i))?;
    match el.attr("DistinguishedPropertySetId").or_else(|| el.attr("PropertySetId")) {
        Some(set) => plain_name(set).then(|| format!("{set}:{id}")),
        None => Some(id.to_string()),
    }
}

/// Not too long, and nothing but ASCII letters, digits and `:_-.`: what a refusal's text says of
/// the server's names, a field's (`calendar:Organizer`, `0x1090`) or the code's
/// (`ErrorInvalidPropertySet`).
fn plain_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= FIELD_NAME_MAX && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'))
}

/// What a refusal to set a field on an item says of itself: its code ([`check_message`] gives it
/// when the refusal names a field) and the server's own words for it.
const PROPERTY_REFUSED: [&str; 2] = ["ErrorInvalidPropertySet", "Set action is invalid for property"];

/// Whether a refusal was of a field that can't be set on that item (one the server keeps for
/// itself there, as a changed occurrence's rule): sent again, it's refused again (issue #312).
pub(crate) fn property_refused(e: &NetError) -> bool {
    matches!(e, NetError::No(m) if PROPERTY_REFUSED.iter().any(|p| m.contains(p)))
}

/// Whether a run of base64url/base64/JWT characters (`+` and `/` of the standard alphabet
/// included) could be a token, masked in the log where a hostile server could have reflected the
/// `Bearer` it was sent. A run needs a digit (which no message word — an Exchange error code like
/// `ErrorInvalidUserInfo`, a word of the refusal — carries) or, from 20 characters on, one of the
/// token alphabets' own punctuation; 40 and more is masked whatever it is. Left as it is: a run
/// shorter than 12 without a digit in it (a short `Basic …` value, say), and an all-letter run of
/// 20–39 (a rare JWT segment) — the accepted limits of the heuristic.
fn token_like(run: &str) -> bool {
    if run.len() >= 40 {
        return true;
    }
    let has_digit = run.bytes().any(|b| b.is_ascii_digit());
    let has_token_punct = run.bytes().any(|b| matches!(b, b'-' | b'_' | b'=' | b'.' | b'+' | b'/'));
    (run.len() >= 12 && has_digit) || (run.len() >= 20 && has_token_punct)
}

/// The server's words with any token-looking run masked, for the log. A run counts wherever it
/// sits — between quotes, followed by a comma or a semicolon — not only as a whole word. A
/// control or whitespace character (a newline, U+2028/U+2029, which a terminal or an editor
/// may show as a line break) becomes a space: the log line stays one line.
pub(crate) fn masked(said: &str) -> String {
    let mut out = String::with_capacity(said.len().min(320));
    let mut run = String::new();
    for c in said.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=' | '.' | '+' | '/') {
            run.push(c);
        } else {
            out.push_str(if token_like(&run) { "<redacted>" } else { &run });
            run.clear();
            out.push(if c.is_control() || c.is_whitespace() { ' ' } else { c });
        }
    }
    out.push_str(if token_like(&run) { "<redacted>" } else { &run });
    out.chars().take(300).collect()
}

/// A refusal's words as they're shown: without the error number a server may put before them
/// (grommunio's `E-3499: `, `E-` and four digits and a colon), which only its makers can read;
/// said in the log with any token-looking word masked (a server that reflects the Bearer it was
/// sent must not land it in the log).
pub(crate) fn plain_words(said: &str) -> &str {
    let rest = said
        .trim_start()
        .strip_prefix("E-")
        .and_then(|r| r.get(..4).filter(|n| n.bytes().all(|b| b.is_ascii_digit())).and_then(|_| r.get(4..)))
        .and_then(|r| r.strip_prefix(':'))
        .map(str::trim_start)
        .filter(|r| !r.trim().is_empty());
    match rest {
        Some(words) => {
            log::info!("ews: the server's words: {}", masked(said.trim()));
            words
        }
        None => said,
    }
}

/// What a `…ResponseMessage` said: a refusal in the server's words, with the fields it named
/// (Exchange names the field it refused in its `MessageXml`, which its text doesn't say), the
/// words masked as for the log — the error is logged as it is by callers, so nothing a hostile
/// server put in them (a reflected `Bearer`, a newline) survives in it. It reads the server's
/// answer, hostile like any: public for the fuzz target.
pub fn check_message(m: &El) -> Result<()> {
    match m.attr("ResponseClass") {
        Some("Error") => {
            let code = m.text_of("ResponseCode").unwrap_or("");
            // Masked before it goes in the error: the error is logged as it is by callers
            // (`changes since the last read refused ({e})`), so a token a hostile server
            // reflected in its words must not survive in it.
            let said = masked(plain_words(m.text_of("MessageText").unwrap_or(code)));
            let names = fields_named(m).join(", ");
            let text = match code.trim() {
                _ if names.is_empty() => said.clone(),
                c if plain_name(c) => format!("{said} ({c}: {names})"),
                _ => format!("{said} ({names})"),
            };
            Err(match code {
                "ErrorItemNotFound" | "ErrorFolderNotFound" => NetError::No(format!("not on the server any more ({text})")),
                c if TRANSIENT.contains(&c) => NetError::Later(text),
                // Outlook keeps a copy of the rules of its own in the mailbox, and Exchange won't
                // change them while it's there (`RemoveOutlookRuleBlob` would remove it, and the
                // rules Outlook runs only on its computer with it): said plainly.
                "ErrorOutlookRuleBlobExists" => NetError::No(
                    "Outlook keeps its own copy of this mailbox's rules, and Exchange won't change them while it's there. \
                     Change this rule in Outlook, or let Quatrelle replace Outlook's copy (Outlook's rules that run only on its computer would be lost)"
                        .into(),
                ),
                // A tenant can switch EWS off for an account: said plainly, so the rule watch
                // can show « unavailable » with the reason, never as « no rules ».
                "ErrorAccessDenied" if text.to_lowercase().contains("ews") => {
                    NetError::No(format!("EWS is disabled for this account, so its rules can't be read from here: {text}"))
                }
                "ErrorAccessDenied" => NetError::No(text),
                // From an address the account may not send from.
                "ErrorSendAsDenied" => NetError::No(
                    "this account isn't allowed to send from that address: Exchange's administrator gives Send As or Send on Behalf on it".into(),
                ),
                _ => NetError::No(text),
            })
        }
        _ => Ok(()),
    }
}

/// The response message of an operation: the one inside `ResponseMessages`, or — as some servers
/// (Exchange 2016 among them) answer — the response element itself, carrying `ResponseClass`.
pub(crate) fn operation<'a>(doc: &'a El, element: &str) -> Result<&'a El> {
    messages(doc).first().copied().or_else(|| doc.find(element)).ok_or_else(|| NetError::Protocol("an empty answer".into()))
}

/// The `…ResponseMessage` elements of an answer, as the server sent it (hostile like any): public
/// for the fuzz target.
pub fn messages(doc: &El) -> Vec<&El> {
    let mut out = Vec::new();
    if let Some(body) = doc.find("Body") {
        let mut all = Vec::new();
        body.all("ResponseMessages", &mut all);
        for rm in all {
            out.extend(rm.kids.iter());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log never takes a token-looking word of the server's text (a hostile server can
    /// reflect the `Bearer` it was sent); the words shown in the window are the server's own.
    #[test]
    fn the_log_masks_a_token_reflected_by_the_server() {
        let tap = crate::fakes::logs::tap(|line| line.contains("server's words"));
        let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let said = format!("E-3499: access refused for {token}");
        assert_eq!(plain_words(&said), format!("access refused for {token}"), "shown as the server said it");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("<redacted>")), "masked in the log: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains(token)), "the reflected token is nowhere in the log: {lines:?}");
        // Between quotes, followed by a comma: the run counts wherever it sits.
        plain_words(&format!("E-3499: denied for \"{token}\", try again"));
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("denied for \"<redacted>\", try again")), "punctuated token masked: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains(token)), "{lines:?}");
        // A shorter run with a digit in it (12+): no message word carries one.
        plain_words("E-3499: code Ab12Cd34Ef56Gh here");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("code <redacted> here")), "short token with a digit masked: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains("Ab12Cd34Ef56Gh")), "{lines:?}");
        // A plain sentence is logged whole.
        plain_words("E-3499: the folder is full");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("the folder is full")), "{lines:?}");
        // A newline in the server's words can't forge a second log line: it becomes a space.
        plain_words("E-3499: denied\nforged: ERROR something");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("denied forged: ERROR something")), "the newline became a space: {lines:?}");
        // Neither can U+2028/U+2029 (Zl/Zp, not control characters).
        plain_words("E-3499: denied\u{2028}forged\u{2029}again");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("denied forged again")), "the Unicode separators became spaces: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains('\u{2028}') || l.contains('\u{2029}')), "no separator in the log: {lines:?}");
        // Base64 standard (+ and /) is a token alphabet too.
        plain_words("E-3499: denied for abcdefghij+klmnop/qrst== end");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("denied for <redacted> end")), "a base64-standard run masked: {lines:?}");
        // The accepted limit: a short run without a digit stays (a 12-char Basic value).
        plain_words("E-3499: code dXNlcjpwYXNz here");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("code dXNlcjpwYXNz here")), "a short run without a digit stays, the documented limit: {lines:?}");
        // An Exchange error code is a word, not a token: it stays readable.
        plain_words("E-3499: ErrorInvalidUserInfo for that folder");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("ErrorInvalidUserInfo for that folder")), "an error code stays: {lines:?}");
    }

    /// A token a hostile server reflects in a refusal's `MessageText` never reaches a log, even
    /// through the error itself: `check_message` puts masked words in the `NetError`, so a
    /// caller logging the error (as `sync.rs` does with `changes since the last read refused
    /// ({e})`) can't leak it.
    #[test]
    fn a_reflected_token_in_an_ews_error_never_reaches_a_log() {
        let tap = crate::fakes::logs::tap(|line| line.contains("server's words") || line.contains("worker logs"));
        let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let doc = parse(&format!(
            r#"<SyncFolderItemsResponseMessage ResponseClass="Error"><ResponseCode>ErrorAccessDenied</ResponseCode><MessageText>E-3499: denied for {token}</MessageText></SyncFolderItemsResponseMessage>"#
        ));
        let err = check_message(&doc.kids[0]).unwrap_err();
        // What sync.rs does with the error:
        log::info!("the worker logs the error: changes since the last read refused ({err}); listed in full");
        let lines = tap.lines();
        assert!(!lines.iter().any(|l| l.contains(token)), "the reflected token is nowhere in the log: {lines:?}");
        assert!(lines.iter().any(|l| l.contains("<redacted>")), "masked in the error itself: {lines:?}");
    }
}
