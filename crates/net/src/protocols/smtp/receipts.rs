// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delivery receipts asked of the outgoing server (RFC 3461): whether it offers them, and what
//! goes with the message and each of its recipients when one is wanted. The envelope is named by
//! the message's `Message-ID`, which the report gives back, so it's found again among what was
//! sent.

use lettre::address::Address;
use lettre::transport::smtp::client::SmtpConnection;
use lettre::transport::smtp::commands::Ehlo;
use lettre::transport::smtp::extension::{ClientId, MailParameter, RcptParameter};

/// The longest `ENVID` a server takes, as it's written (RFC 3461 section 5.4).
const ENVID_MAX: usize = 100;
/// The longest `ORCPT`, likewise (section 5.4).
const ORCPT_MAX: usize = 500;

/// Whether the server announces `DSN`. lettre keeps only the extensions it knows of its answer to
/// `EHLO`, so it's asked again.
pub(super) fn offered(conn: &mut SmtpConnection, hello: ClientId) -> Result<bool, lettre::transport::smtp::Error> {
    let answer = conn.command(Ehlo::new(hello))?;
    Ok(announced(answer.message()))
}

/// Whether the lines of an answer to `EHLO` name `DSN`: the first is the server's greeting.
fn announced<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    lines.skip(1).any(|l| l.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("DSN")))
}

/// How long `value` is as an `xtext` (RFC 3461 section 4), which lettre writes it as.
fn xtext_len(value: &str) -> usize {
    value.chars().map(|c| if c < '!' || matches!(c, '+' | '=' | '\x7f') { 3 } else { c.len_utf8() }).sum()
}

/// What goes with `MAIL`: the report returns the header, not the whole message, and names the
/// envelope by the message's id (left out when it's too long, or holds what an `ENVID` can't).
pub(super) fn of_message(raw: &[u8]) -> Vec<MailParameter> {
    let other = |keyword: &str, value: String| MailParameter::Other { keyword: keyword.into(), value: Some(value) };
    let id = quatrelle_mime::written_message_id(raw);
    let fits = !id.is_empty() && id.is_ascii() && !id.chars().any(char::is_control) && xtext_len(&id) <= ENVID_MAX;
    let mut out = vec![other("RET", "HDRS".into())];
    if fits {
        out.push(other("ENVID", id));
    }
    out
}

/// What goes with each `RCPT`: a report whatever becomes of it, naming the address as it was
/// written here.
pub(super) fn of_recipient(to: &Address) -> Vec<RcptParameter> {
    let other = |keyword: &str, value: String| RcptParameter::Other { keyword: keyword.into(), value: Some(value) };
    let mut out = vec![other("NOTIFY", "SUCCESS,FAILURE,DELAY".into())];
    let address = format!("rfc822;{to}");
    if address.is_ascii() && xtext_len(&address) <= ORCPT_MAX {
        out.push(other("ORCPT", address));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NetError;
    use crate::smtp::tests::scripted_heard;
    use quatrelle_model::{Security, ServerConfig};

    const RAW: &[u8] = b"Message-ID: <m1@studio.example>\r\nSubject: Plans\r\n\r\nHi\r\n";

    fn server(port: u16) -> ServerConfig {
        ServerConfig { security: Security::None, port, host: "127.0.0.1".into() }
    }

    fn with_dsn(command: &str) -> &'static str {
        match command.split(' ').next().unwrap_or_default() {
            "EHLO" => "250-scripted.example\r\n250-SIZE 1000000\r\n250-DSN\r\n250 AUTH PLAIN\r\n",
            "AUTH" => "235 2.7.0 welcome\r\n",
            "MAIL" | "RCPT" | "." => "250 2.0.0 fine\r\n",
            "DATA" => "354 go on\r\n",
            "QUIT" => "221 2.0.0 closing\r\n",
            _ => "",
        }
    }

    fn without_dsn(command: &str) -> &'static str {
        // Named only where it isn't an announcement: in the greeting, and as another word's end.
        if command.starts_with("EHLO") { "250-DSN scripted.example\r\n250-XDSN\r\n250 AUTH PLAIN DSN\r\n" } else { with_dsn(command) }
    }

    fn send(port: u16, receipt: bool) -> crate::Result<()> {
        crate::smtp::send_with(&server(port), "me", "pw", false, "me@studio.example", &["ana+news@contoso.example".into()], RAW, receipt)
    }

    #[test]
    fn a_receipt_is_asked_of_a_server_that_offers_them() {
        let (port, heard) = scripted_heard(with_dsn);
        send(port, true).unwrap();
        let said = heard.said().join("\n");
        assert!(said.contains("MAIL FROM:<ME@STUDIO.EXAMPLE> RET=HDRS ENVID=M1@STUDIO.EXAMPLE"), "{said}");
        assert!(said.contains("RCPT TO:<ANA+NEWS@CONTOSO.EXAMPLE> NOTIFY=SUCCESS,FAILURE,DELAY ORCPT=RFC822;ANA+2BNEWS@CONTOSO.EXAMPLE"), "{said}");
        // Not asked for, nothing is said of it.
        let (port, heard) = scripted_heard(with_dsn);
        send(port, false).unwrap();
        let said = heard.said().join("\n");
        assert!(!said.contains("NOTIFY") && !said.contains("ENVID"), "{said}");
    }

    /// The server is never given a message whose receipt it can't send: nothing of it left.
    #[test]
    fn a_server_without_receipts_isnt_given_the_message() {
        let (port, heard) = scripted_heard(without_dsn);
        let e = send(port, true).unwrap_err();
        assert!(matches!(e, NetError::NoReceipts) && !e.is_retryable(), "{e:?}");
        let said = heard.said().join("\n");
        assert!(!said.contains("MAIL FROM") && !said.contains("AUTH"), "{said}");
        send(port, false).unwrap();
        assert_eq!(heard.messages(), 1);
    }

    #[test]
    fn an_id_a_server_would_refuse_is_left_out() {
        let of = |id: &str| of_message(format!("Message-ID: <{id}>\r\n\r\n").as_bytes()).len();
        assert_eq!(of("a@b.example"), 2);
        assert_eq!(of(&format!("{}@b.example", "x".repeat(ENVID_MAX))), 1);
        assert_eq!(of(&format!("{}@b.example", "+".repeat(40))), 1, "its length as written, not as it is");
        assert_eq!(of("é@b.example"), 1);
        assert_eq!(of_message(b"Subject: no id\r\n\r\n").len(), 1);
    }
}
