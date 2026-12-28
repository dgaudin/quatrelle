// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: what an answer says when it isn't the one asked for — a busy server, a refusal in a
//! response message with the fields it names, a SOAP fault — and the response messages it carries;
//! and this session's own sign-in secrets cut out of every answer before it's read.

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

/// Errors that are the server's own trouble, not a refusal: whether it did what was asked isn't said.
pub(crate) const SAYS_NOTHING: [&str; 4] =
    ["ErrorInternalServerError", "ErrorInternalServerTransientError", "ErrorConnectionFailed", "ErrorTimeoutExpired"];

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
/// looks like a field's name ([`sayable_name`]).
fn fields_named(m: &El) -> Vec<String> {
    let mut names = Vec::new();
    // Depth first, without recursion (an answer's elements are capped in number and depth
    // already: see `parse`).
    let mut next: Vec<&El> = m.child("MessageXml").map(|x| x.kids.iter().rev().collect()).unwrap_or_default();
    while let Some(el) = next.pop()
        && names.len() < FIELDS_NAMED
    {
        let name = match el.name.as_str() {
            "FieldURI" | "IndexedFieldURI" => el.attr("FieldURI").filter(|n| sayable_name(n)).map(str::to_string),
            "ExtendedFieldURI" => extended_name(el),
            _ => None,
        };
        names.extend(name.filter(|n| sayable_name(n)));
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

/// Whether a name may be said: [`plain_name`], and a shape Exchange gives a field — a URI's
/// `set:name` (a colon is in no token alphabet), or a GUID — or, when it has no colon, a bare
/// name that doesn't look like a token. A server reflecting the `Bearer` it was sent in a
/// `MessageXml` attribute names a run of base64: that isn't said.
fn sayable_name(n: &str) -> bool {
    if !plain_name(n) {
        return false;
    }
    if n.contains(':') {
        let (set, name) = n.split_once(':').unwrap_or((n, ""));
        return !set.is_empty()
            && !name.is_empty()
            && !name.contains(':')
            && set.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    }
    guid_like(n) || !token_like(n)
}

/// A GUID as Exchange writes one, bare (a property set).
fn guid_like(n: &str) -> bool {
    let b = n.as_bytes();
    b.len() == 36 && b.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() })
}

/// Whether a refusal's code may be said: an Exchange code — ASCII letters and digits only — and
/// not shaped like a token. A token reflected in `ResponseCode` isn't said.
fn code_like(c: &str) -> bool {
    !c.is_empty() && c.len() <= FIELD_NAME_MAX && c.bytes().all(|b| b.is_ascii_alphanumeric()) && !token_like(c)
}

/// What a refusal to set a field on an item says of itself: its code ([`check_message`] gives it
/// when the refusal names a field) and the server's own words for it.
const PROPERTY_REFUSED: [&str; 2] = ["ErrorInvalidPropertySet", "Set action is invalid for property"];

/// Whether a refusal was of a field that can't be set on that item (one the server keeps for
/// itself there, as a changed occurrence's rule): sent again, it's refused again (issue #312).
pub(crate) fn property_refused(e: &NetError) -> bool {
    matches!(e, NetError::No(m) if PROPERTY_REFUSED.iter().any(|p| m.contains(p)))
}

/// Exchange's code for a refusal for want of rights, kept in the error's words (EWS's
/// `ResponseCode`, Graph's `error.code`).
pub(crate) const ACCESS_DENIED: &str = "ErrorAccessDenied";

/// Whether a refusal was for want of rights on that item (a colleague's appointment in a
/// calendar the user may only read): sent again, it's refused again, at every sync.
pub(crate) fn access_denied(e: &NetError) -> bool {
    matches!(e, NetError::No(m) if m.contains(ACCESS_DENIED))
}

/// Whether a run of base64url/base64/JWT characters (`+` and `/` of the standard alphabet
/// included) could be a token, masked in the log where a hostile server could have reflected the
/// `Bearer` it was sent. A run is masked when it is 40 characters or more; or from 12 when it
/// carries a digit (which no message word — an Exchange error code like `ErrorInvalidUserInfo`, a
/// word of the refusal — carries); or from 20 when it carries one of the token alphabets' own
/// punctuation (`- _ = . + /`). Left as they are, by design: a run shorter than 12; one of 12–19
/// without a digit (a short `Basic …` value, say); and one of 20–39 with neither a digit nor token
/// punctuation (a rare all-letter JWT segment). The session's own `Bearer` (and `Basic`
/// credential) is cut out exactly before an answer is read (`Client::redact`), so these limits
/// only concern text about a token that isn't this session's.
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
    mask_runs(said, token_like)
}

/// Whether a run is shaped like a secret, as the words shown mask it: a JWT (`eyJ…` and two
/// dots), or 32 characters or more mixing digits, capitals and small letters (random bytes in
/// base64). A file name, a domain or one of Exchange's long codes stays readable.
fn secret_shaped(run: &str) -> bool {
    let jwt = run.starts_with("eyJ") && run.matches('.').count() >= 2;
    let has = |f: fn(&u8) -> bool| run.as_bytes().iter().any(f);
    jwt || (run.len() >= 32 && has(u8::is_ascii_digit) && has(u8::is_ascii_uppercase) && has(u8::is_ascii_lowercase))
}

/// The server's words as a refusal shows them: [`masked`] for what is shaped like a secret only
/// ([`secret_shaped`]), so the words stay the server's. This session's own secret was cut out
/// exactly before ([`without_secret`]).
pub(crate) fn shown(said: &str) -> String {
    mask_runs(said, secret_shaped)
}

/// `said` with each run of token characters that `hide` takes for one masked, on one line, 300
/// characters at most.
fn mask_runs(said: &str, hide: fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(said.len().min(320));
    let mut run = String::new();
    for c in said.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=' | '.' | '+' | '/') {
            run.push(c);
        } else {
            out.push_str(if hide(&run) { "<redacted>" } else { &run });
            run.clear();
            out.push(if c.is_control() || c.is_whitespace() { ' ' } else { c });
        }
    }
    out.push_str(if hide(&run) { "<redacted>" } else { &run });
    out.chars().take(300).collect()
}

/// What a cut-out secret reads back as once the answer is parsed.
const REDACTED: &str = "<redacted>";

/// The server's text with this session's own secret (its `Bearer` value, its `Basic` credential)
/// cut out wherever it sits, before the text is read into an error or a refusal: whatever shape
/// the secret has, no heuristic has to recognise it. The replacement is XML-escaped, so a token
/// in text or in an attribute reads back as `<redacted>`. [`masked`] still catches token-shaped
/// words the server invents, or reflects from another session.
pub(crate) fn without_secret(said: &str, secret: Option<&str>) -> String {
    cut_out(said, secret, "&lt;redacted&gt;")
}

/// [`without_secret`] for an element's text or an attribute value, already parsed: the
/// placeholder is literal (a server may write a secret's character as an XML reference, which
/// the parser decodes).
pub(crate) fn without_secret_parsed(said: &str, secret: Option<&str>) -> String {
    cut_out(said, secret, REDACTED)
}

fn cut_out(said: &str, secret: Option<&str>, replacement: &str) -> String {
    match secret.filter(|s| !s.is_empty()) {
        Some(secret) => said.replace(secret, replacement),
        None => said.to_string(),
    }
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
/// (Exchange names the field it refused in its `MessageXml`, which its text doesn't say). The
/// error is shown, and logged as it is by callers: what is shaped like a secret (a reflected
/// `Bearer`) is masked and a newline becomes a space ([`shown`]), the rest stays the server's
/// words (a file name, a domain, a code). It reads the server's answer, hostile like any: public
/// for the fuzz target.
pub fn check_message(m: &El) -> Result<()> {
    match m.attr("ResponseClass") {
        Some("Error") => {
            let code = m.text_of("ResponseCode").unwrap_or("");
            // Masked before it goes in the error: the error is logged as it is by callers
            // (`changes since the last read refused ({e})`), so a token a hostile server
            // reflected in its words must not survive in it.
            let said = shown(plain_words(m.text_of("MessageText").unwrap_or(code)));
            let names = fields_named(m).join(", ");
            let text = match code.trim() {
                _ if names.is_empty() => said.clone(),
                c if code_like(c) => format!("{said} ({c}: {names})"),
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
                // The code kept in the words: a change refused for want of rights is refused
                // again at every sync, and is given up ([`access_denied`]).
                "ErrorAccessDenied" if text.contains(ACCESS_DENIED) => NetError::No(text),
                "ErrorAccessDenied" => NetError::No(format!("{text} ({ACCESS_DENIED})")),
                // From an address the account may not send from.
                "ErrorSendAsDenied" => {
                    let why = "this account isn't allowed to send from that address: Exchange's administrator gives Send As or Send on Behalf on it";
                    NetError::Sender(NetError::No(why.into()).to_string())
                }
                // The code kept: nothing more goes into a full mailbox ([`crate::worker`]'s transfers).
                c @ "ErrorQuotaExceeded" if !text.contains(c) => NetError::No(format!("{text} ({c})")),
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

impl Client {
    /// This session's sign-in secrets, cut out in this order: the whole `Basic` header (so it
    /// reads as one `<redacted>`), its base64 payload alone, then the `Bearer` token. A session
    /// without a password (signed in by a token) has no `Basic` secret: it would be the base64 of
    /// the user's name and a colon, which anyone can write, and cutting it would cut a sender's
    /// words out of the mail. In buffers wiped when dropped.
    fn secrets(&self) -> Vec<Zeroizing<String>> {
        let mut secrets = Vec::new();
        if !self.password.is_empty()
            && *self.scheme.borrow() != Scheme::Bearer
            && let Ok(basic) = self.basic()
        {
            let payload = Zeroizing::new(basic.strip_prefix("Basic ").unwrap_or_default().to_string());
            secrets.push(basic);
            secrets.push(payload);
        }
        if let Some(bearer) = self.bearer.borrow().as_ref().and_then(|t| t.open_str(|t| Zeroizing::new(t.to_string()))) {
            secrets.push(bearer);
        }
        secrets.retain(|s| !s.is_empty());
        secrets
    }

    /// The server's text with this session's own sign-in secrets cut out wherever they sit
    /// ([`without_secret`]), before it is parsed: whatever their shape, no heuristic has to
    /// recognise them. [`Client::scrub`] does the same once parsed. The text is copied only
    /// where a secret is found in it (an answer may be tens of megabytes).
    pub(crate) fn redact(&self, text: &str) -> String {
        let mut out: Option<String> = None;
        for secret in self.secrets() {
            let now = out.as_deref().unwrap_or(text);
            if now.contains(secret.as_str()) {
                out = Some(without_secret(now, Some(secret.as_str())));
            }
        }
        out.unwrap_or_else(|| text.to_string())
    }

    /// Cuts this session's sign-in secrets out of an answer's elements, after parsing: a server
    /// can write a character of a secret as an XML reference (`+` as `&#43;`), so the raw text
    /// doesn't match, while the parser gives the secret back. The walk is explicit (an answer's
    /// elements are capped in number and depth, but recursion on a tree from the network is
    /// avoided all the same).
    pub(crate) fn scrub(&self, doc: &mut El) {
        let secrets = self.secrets();
        if secrets.is_empty() {
            return;
        }
        let mut stack = vec![doc];
        while let Some(el) = stack.pop() {
            cut_all(&mut el.text, &secrets);
            for (_, value) in &mut el.attrs {
                cut_all(value, &secrets);
            }
            stack.extend(el.kids.iter_mut());
        }
    }
}

/// [`without_secret_parsed`] for each of this session's secrets, in order.
fn cut_all(text: &mut String, secrets: &[Zeroizing<String>]) {
    for secret in secrets {
        if text.contains(secret.as_str()) {
            *text = without_secret_parsed(text, Some(secret.as_str()));
        }
    }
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
        // The accepted limits: a 12-char run without a digit stays (a Basic value), and so does
        // a 14-char one with token punctuation but no digit.
        plain_words("E-3499: code dXNlcjpwYXNz here");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("code dXNlcjpwYXNz here")), "a short run without a digit stays, the documented limit: {lines:?}");
        plain_words("E-3499: code abcdefghij-klm here");
        let lines = tap.lines();
        assert!(lines.iter().any(|l| l.contains("code abcdefghij-klm here")), "a 14-char run without a digit stays, the documented limit: {lines:?}");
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

    /// The words shown keep a file name, a domain and a long Exchange code: only what is shaped
    /// like a secret (a JWT, a long run of mixed base64) is masked there, the log masking more.
    #[test]
    fn the_words_shown_keep_names_and_codes() {
        let words = "the file Rapport_trimestriel_2026.docx is too big for mail.example-company.com \
                     (ErrorCalendarOccurrenceIndexIsOutOfRecurrenceRange)";
        let doc = parse(&format!(
            r#"<GetItemResponseMessage ResponseClass="Error"><ResponseCode>ErrorItemSave</ResponseCode><MessageText>E-3499: {words}</MessageText></GetItemResponseMessage>"#
        ));
        let e = check_message(&doc.kids[0]).unwrap_err().to_string();
        for kept in ["Rapport_trimestriel_2026.docx", "mail.example-company.com", "ErrorCalendarOccurrenceIndexIsOutOfRecurrenceRange"] {
            assert!(e.contains(kept), "{kept} shown: {e}");
        }
        let jwt = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let opaque = "EwBwA8l6BAAUs5+HQn0N+h2FxWzLS31ZgQVuHsYAAQ3f9k2Bq0v7Lw==";
        let doc = parse(&format!(
            r#"<GetItemResponseMessage ResponseClass="Error"><ResponseCode>ErrorAccessDenied</ResponseCode><MessageText>denied for {jwt} and {opaque}</MessageText></GetItemResponseMessage>"#
        ));
        let e = check_message(&doc.kids[0]).unwrap_err().to_string();
        assert!(!e.contains(jwt) && !e.contains(opaque) && e.contains("denied for <redacted> and <redacted>"), "{e}");
    }

    /// This session's own secrets are cut out of the answer before it is even parsed, whatever
    /// their shape: the heuristic's accepted limits never apply to them. The Basic credential is
    /// a password in base64, and is cut out whole or alone.
    #[test]
    fn the_sessions_own_secrets_are_cut_out_before_the_answer_is_read() {
        let token = "dXNlcjpwYXNz";
        let c = crate::ews::Client::bearer_client("https://example.org/EWS/Exchange.asmx", "ana@example.org", token, "ana@example.org")
            .expect("a client");
        let body = format!(
            r#"<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass="Error"><m:MessageText>denied for {token}</m:MessageText><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:GetFolderResponseMessage></m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>"#
        );
        let resp = crate::http::Response { status: 200, headers: Vec::new(), body: body.into_bytes(), head_at: None, url: None };
        let doc = match c.answer(&resp) {
            Ok(doc) => doc,
            Err(_) => panic!("an answer is read"),
        };
        let m = messages(&doc)[0];
        assert_eq!(m.text_of("MessageText"), Some("denied for <redacted>"), "the session's token is cut out exactly");
        let e = check_message(m).unwrap_err();
        assert!(!e.to_string().contains(token), "{e}");
        // A server may write a character of the secret as an XML reference: the parser gives
        // the secret back, so the elements are scrubbed too.
        let secret = "abcdefghij+k";
        let c = crate::ews::Client::bearer_client("https://example.org/EWS/Exchange.asmx", "ana@example.org", secret, "ana@example.org")
            .expect("a client");
        let body = r#"<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass="Error"><m:MessageText>denied for abcdefghij&#43;k</m:MessageText><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:GetFolderResponseMessage></m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>"#;
        let resp = crate::http::Response { status: 200, headers: Vec::new(), body: body.as_bytes().to_vec(), head_at: None, url: None };
        let doc = match c.answer(&resp) {
            Ok(doc) => doc,
            Err(_) => panic!("an answer is read"),
        };
        assert_eq!(messages(&doc)[0].text_of("MessageText"), Some("denied for <redacted>"), "an entity-encoded secret is cut out once parsed");
        // The Basic credential is a secret too, the header or its base64 value alone.
        let c = crate::ews::Client::new("https://example.org/EWS/Exchange.asmx", "ana@example.org", "pw", "ana@example.org").expect("a client");
        let basic = c.basic().expect("the password opens");
        let payload = basic.strip_prefix("Basic ").expect("the Basic scheme");
        assert_eq!(c.redact(&format!("sent {}", basic.as_str())), "sent &lt;redacted&gt;");
        assert_eq!(c.redact(&format!("sent {payload}")), "sent &lt;redacted&gt;");
    }

    /// A session signed in with a token has no password: the base64 of `address:` is no secret
    /// (anyone writing to the account can compute it), and a message carrying it comes back
    /// whole, its MIME content unbroken.
    #[test]
    fn a_token_sessions_empty_basic_is_no_secret() {
        let c = crate::ews::Client::bearer_client(
            "https://example.org/EWS/Exchange.asmx",
            "ana@example.org",
            "a-long-token-value-123",
            "ana@example.org",
        )
        .expect("a client");
        let public = "YW5hQGV4YW1wbGUub3JnOg=="; // base64 of `ana@example.org:`
        let body = format!(
            r#"<s:Envelope><s:Body><m:GetItemResponse><m:ResponseMessages><m:GetItemResponseMessage ResponseClass="Success"><m:MessageText>see {public}</m:MessageText><m:ResponseCode>NoError</m:ResponseCode></m:GetItemResponseMessage></m:ResponseMessages></m:GetItemResponse></s:Body></s:Envelope>"#
        );
        let resp = crate::http::Response { status: 200, headers: Vec::new(), body: body.into_bytes(), head_at: None, url: None };
        let doc = match c.answer(&resp) {
            Ok(doc) => doc,
            Err(_) => panic!("an answer is read"),
        };
        let said = format!("see {public}");
        assert_eq!(messages(&doc)[0].text_of("MessageText"), Some(said.as_str()), "a public string isn't cut out");
        // Nor with no user name at all (an account check before the name is known).
        let c = crate::ews::Client::bearer_client("https://example.org/EWS/Exchange.asmx", "", "a-long-token-value-123", "").expect("a client");
        assert_eq!(c.redact("Og== stays"), "Og== stays");
    }

    /// The password and the bearer token are kept sealed, for the session and its siblings: they
    /// read back whole, and no `Debug` of what keeps them shows them.
    #[test]
    fn ews_client_keeps_its_password_sealed() {
        let (password, token) = ("a fabricated password 7781", "a-fabricated-token-5512");
        let url = "https://example.org/EWS/Exchange.asmx";
        let c = crate::ews::Client::new(url, "ana@example.org", password, "ana@example.org").expect("a client");
        for c in [&c, &c.sibling()] {
            assert_eq!(c.password.open_str(str::to_string).as_deref(), Some(password));
            let shown = format!("{:?}", c.password);
            assert!(!shown.contains(password) && shown.starts_with("Sealed("), "{shown}");
        }
        let c = crate::ews::Client::bearer_client(url, "ana@example.org", token, "ana@example.org").expect("a client");
        c.use_token(token);
        for c in [&c, &c.sibling()] {
            assert_eq!(c.bearer.borrow().as_ref().and_then(|t| t.open_str(str::to_string)).as_deref(), Some(token));
            let shown = format!("{:?}", c.bearer);
            assert!(!shown.contains(token) && shown.contains("Sealed("), "{shown}");
        }
    }
}
